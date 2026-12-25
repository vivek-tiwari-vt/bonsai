//! CPU admission and elastic bandwidth within the trusted MCP registry.
use super::{Jobs, Resources};
use crate::{Result, number};
use serde_json::{Value, json};
use std::fs::File;
use std::io::Error;
use std::thread;
use std::time::{Duration, Instant};

struct Loan<'a> {
    policy: &'a mut Resources,
    supervisor: u32,
    quota_file: Option<&'a mut Option<File>>,
    target: u64,
}

fn distribute(loans: &mut [Loan], mut remaining: u64) {
    // Fulfil small requests first. Each saturated borrower leaves the rest of
    // its weighted share for those still below their ceiling.
    loans.sort_unstable_by(|a, b| {
        let headroom = |l: &Loan| l.policy.cpu - l.policy.reserve;
        (headroom(a) * b.policy.weight).cmp(&(headroom(b) * a.policy.weight))
    });
    let mut weight: u64 = loans.iter().map(|l| l.policy.weight).sum();
    for l in loans {
        let r = &l.policy;
        let extra = (remaining * r.weight / weight).min(r.cpu - r.reserve);
        l.target += extra;
        remaining -= extra;
        weight -= r.weight;
    }
}

impl Jobs {
    pub(super) fn tick(&mut self, now: Instant, samples: Vec<(u64, u32, Option<u64>)>) {
        let mut active = false;
        for (id, supervisor, usage) in samples {
            // A job can exit and its PID be reused while cpu.stat is read.
            // Resolve by monotonic job ID and recheck liveness before applying.
            let Some(job) = self.jobs.get_mut(&id) else {
                continue;
            };
            let r = &mut job.resources;
            if job.status.is_some() || job.child.id() != supervisor || r.reserve == 0 {
                continue;
            }
            active = true;
            // Use the floor for both decisions to avoid oscillation when
            // changing the ceiling. Missing samples never qualify for loans.
            match (r.sample, usage) {
                (Some((when, old)), Some(current)) => {
                    let elapsed = now.saturating_duration_since(when).as_micros();
                    if u128::from(current.saturating_sub(old)) * 2000
                        >= elapsed * u128::from(r.reserve)
                    {
                        // Keep a short grace period for tasks that missed one
                        // sample due to vCPU contention or quota boundaries.
                        r.busy_until = Some(now + 3 * INTERVAL);
                    }
                }
                _ => r.busy_until = None,
            };
            r.sample = usage.map(|v| (now, v));
        }
        if active {
            // A departing session may lose its cgroup during this pass.
            // Keep the last successful quotas and retry on the next tick.
            let _ = self.balance(self.pool, 0);
        }
    }

    pub(super) fn admit_cpu(&mut self, additional: u64, adaptive: bool) -> Result<()> {
        // Ordinary workloads retain the existing overcommit semantics until
        // a reservation or a managed pool explicitly opts in.
        if adaptive
            || self.pool != 0
            || self
                .jobs
                .values()
                .any(|j| j.status.is_none() && j.resources.reserve > 0)
        {
            self.balance(self.pool, additional)?;
        }
        Ok(())
    }

    pub(super) fn rebalance(&mut self, args: &Value) -> Result<Value> {
        let start = Instant::now();
        let pool = number(args, "pool_millicores", self.pool)?;
        let (capacity, charged, changed) = self.balance(pool, 0)?;
        Ok(
            json!({"pool_millicores":capacity, "committed_millicores":charged,
            "changed_jobs":changed,"elapsed_us":start.elapsed().as_micros()}),
        )
    }

    fn balance(&mut self, pool: u64, additional: u64) -> Result<(u64, u64, usize)> {
        let capacity = thread::available_parallelism()?.get() as u64 * 1000;
        if pool > capacity {
            return Err(Error::other("CPU pool exceeds guest capacity"));
        }
        let capacity = if pool == 0 { capacity } else { pool };
        let now = Instant::now();
        let mut charged = additional;
        let mut loans = Vec::with_capacity(self.jobs.len());
        let mut eligible = 0;
        for job in self.jobs.values_mut().filter(|j| j.status.is_none()) {
            let r = &mut job.resources;
            if r.reserve == 0 {
                charged += r.cpu;
                continue;
            }
            charged += r.reserve;
            let borrow = r.busy_until.is_some_and(|end| now < end)
                && !r.waiting(now)
                && !job.frozen
                && job.breaker.reason.is_none();
            loans.push(Loan {
                supervisor: job.child.id(),
                // Use only the descriptor slot left free by unprofiled jobs.
                quota_file: job.profile.is_none().then_some(&mut job.quota_file),
                target: r.reserve,
                policy: r,
            });
            if borrow {
                let i = loans.len() - 1;
                loans.swap(i, eligible);
                eligible += 1;
            }
        }
        if charged > capacity && (pool != 0 || additional > 0 || !loans.is_empty()) {
            return Err(Error::other(
                "insufficient CPU for reservations and fixed ceilings",
            ));
        }
        distribute(&mut loans[..eligible], capacity.saturating_sub(charged));
        let mut changed = 0;
        // Never grant a loan against an unconfirmed reduction. Partial failures
        // leave a conservative set of quotas, retried by the monitor.
        for grow in [false, true] {
            if grow {
                self.pool = pool;
            }
            for loan in &mut loans {
                let current = loan.policy.effective;
                if loan.target != current && (loan.target > current) == grow {
                    loan.policy
                        .apply_quota(loan.target, loan.quota_file.as_deref_mut(), || {
                            vm_freezer::group(loan.supervisor).join("cpu.max")
                        })?;
                    changed += 1;
                }
            }
        }
        Ok((capacity, charged, changed))
    }
}

pub(super) const INTERVAL: Duration = Duration::from_millis(200);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weighted_slack_is_bounded_and_redistributed_after_saturation() {
        let mut jobs = [(120, 1), (500, 1), (600, 3)].map(|(cpu, weight)| {
            Resources::new(&json!({"cpu_reserve_millicores":100,"cpu_millicores":cpu,
                "cpu_weight":weight}))
            .unwrap()
        });
        for spare in 0..=1200 {
            let mut loans: Vec<_> = jobs
                .iter_mut()
                .map(|policy| Loan {
                    target: policy.reserve,
                    supervisor: 0,
                    quota_file: None,
                    policy,
                })
                .collect();
            distribute(&mut loans, spare);
            let sum: u64 = loans.iter().map(|l| l.target - l.policy.reserve).sum();
            assert_eq!(sum, spare.min(920));
            assert!(
                loans
                    .iter()
                    .all(|l| (l.policy.reserve..=l.policy.cpu).contains(&l.target))
            );
            if spare == 420 {
                assert_eq!(
                    loans.iter().find(|l| l.policy.weight == 3).unwrap().target,
                    400
                );
            }
        }
    }
}
