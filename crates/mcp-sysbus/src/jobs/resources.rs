//! Policy for one supervised process tree. Only the trusted registry writes it.
use super::{Job, Jobs, pid};
use crate::{Result, number};
use serde_json::{Value, json};
use std::io::Error;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use std::{fs, thread};

#[derive(Clone, Copy)]
pub(super) struct Resources {
    pub(super) cpu: u64,
    pub(super) weight: u64,
    tasks: u64,
    locked: bool,
    pub(super) reserve: u64,
    pub(super) effective: u64,
    pub(super) sample: Option<(Instant, u64)>,
    pub(super) busy_until: Option<Instant>,
    wait_until: Option<Instant>,
}

impl Resources {
    // The MCP schema checks the fixed bounds. Capacity depends on the guest.
    fn cpu(args: &Value) -> Result<u64> {
        let cpu = number(args, "cpu_millicores", 500)?;
        if cpu > 1000 && cpu > thread::available_parallelism()?.get() as u64 * 1000 {
            return Err(Error::other("cpu_millicores exceeds guest capacity"));
        }
        Ok(cpu)
    }

    pub(super) fn new(args: &Value) -> Result<Self> {
        let cpu = Self::cpu(args)?;
        let reserve = number(args, "cpu_reserve_millicores", 0)?;
        let locked = args["resources_locked"] == true;
        if reserve > cpu || (reserve > 0 && locked) {
            return Err(Error::other(
                "CPU reservation requires an unlocked job and cannot exceed ceiling",
            ));
        }
        Ok(Self {
            cpu,
            weight: number(args, "cpu_weight", 100)?,
            tasks: number(args, "pids_limit", 64)?,
            locked,
            reserve,
            effective: if reserve == 0 { cpu } else { reserve },
            sample: None,
            busy_until: None,
            wait_until: None,
        })
    }

    pub(super) fn configure(&self, cmd: &mut std::process::Command) {
        // cpu.max uses microseconds in a 100 ms period. agentd applies all
        // limits before moving the launcher into the session and executing it.
        cmd.env("AGENT_CPU_US", (self.effective * 100).to_string())
            .env("AGENT_PIDS", self.tasks.to_string());
        if self.weight != 100 {
            cmd.env("AGENT_CPU_WEIGHT", self.weight.to_string());
        }
    }

    pub(super) fn quota(&mut self, group: &Path, target: u64) -> Result<()> {
        self.apply_quota(target, None, || group.join("cpu.max"))
    }

    pub(super) fn apply_quota(
        &mut self,
        target: u64,
        cache: Option<&mut Option<fs::File>>,
        path: impl FnOnce() -> PathBuf,
    ) -> Result<()> {
        if self.effective == target {
            return Ok(());
        }
        let value = format!("{} 100000", target * 100);
        if let Some(slot) = cache {
            let file = match slot {
                Some(file) => file,
                None => slot.insert(fs::File::options().write(true).open(path())?),
            };
            // A cgroup quota is one complete command, always at offset zero.
            if file.write_at(value.as_bytes(), 0)? != value.len() {
                return Err(Error::other("short CPU quota write"));
            }
        } else {
            fs::write(path(), value)?;
        }
        self.effective = target;
        Ok(())
    }

    pub(super) fn waiting(&self, now: Instant) -> bool {
        self.wait_until.is_some_and(|deadline| now < deadline)
    }

    fn check(&self, group: &Path, args: &Value) -> Result<()> {
        if self.locked {
            return Err(Error::other("job resources locked until exit"));
        }
        if args["resources_locked"] == false {
            return Err(Error::other("resources_locked can only be set to true"));
        }
        // Never derive a path from a caller's PID. The job ID selects a live
        // supervisor under the registry lock and the PID confirms its workload.
        if u64::from(pid::leader(group)?) != number(args, "pid", 0)? {
            return Err(Error::other("PID does not match job"));
        }
        Ok(())
    }

    pub(super) fn wait_model(&mut self, group: &Path, args: &Value) -> Result<()> {
        self.check(group, args)?;
        if self.reserve == 0 {
            return Err(Error::other("model wait requires a CPU reservation"));
        }
        let ms = number(args, "wait_ms", 0)?;
        if ms == 0 {
            self.wait_until = None;
        } else {
            if self.waiting(Instant::now()) {
                return Err(Error::other("model wait already active"));
            }
            self.quota(group, self.reserve)?;
            self.wait_until = Some(Instant::now() + Duration::from_millis(ms));
        }
        Ok(())
    }
}

impl Jobs {
    pub(super) fn change(&mut self, id: u64, group: &Path, args: &Value) -> Result<()> {
        let mut policy = self.jobs[&id].resources;
        policy.check(group, args)?;
        let lock = args["resources_locked"] == true;
        if lock && policy.reserve > 0 {
            return Err(Error::other("cannot lock adaptive job"));
        }
        // One cgroup write per change so a failed second write cannot leave a
        // partial policy. Commit the record and optional lock only on success.
        match (args.get("cpu_millicores"), args.get("cpu_weight")) {
            (Some(_), None) => {
                let cpu = Resources::cpu(args)?;
                if cpu < policy.reserve {
                    return Err(Error::other("CPU ceiling below reservation"));
                }
                if policy.reserve == 0 && cpu > policy.cpu {
                    self.admit_cpu(cpu - policy.cpu, false)?;
                }
                policy.quota(
                    group,
                    if policy.reserve == 0 {
                        cpu
                    } else {
                        cpu.min(policy.effective)
                    },
                )?;
                policy.cpu = cpu;
            }
            (None, Some(_)) => {
                let weight = number(args, "cpu_weight", 100)?;
                fs::write(group.join("cpu.weight"), weight.to_string())?;
                policy.weight = weight;
            }
            (None, None) if lock => {}
            _ => return Err(Error::other("set one CPU field or lock the job")),
        }
        policy.locked = lock;
        self.jobs.get_mut(&id).unwrap().resources = policy;
        Ok(())
    }
}

impl Job {
    pub(super) fn limits(&self, id: u64) -> Value {
        let mut fields = json!({
            "id":id, "cpu_millicores":self.resources.cpu,
            "cpu_weight":self.resources.weight, "pids_limit":self.resources.tasks,
            "resources_locked":self.resources.locked,
            "memory_request_bytes":self.budget.request, "memory_limit_bytes":self.budget.limit,
        });
        if self.resources.reserve > 0 {
            fields["cpu_reserve_millicores"] = json!(self.resources.reserve);
            fields["cpu_effective_millicores"] = json!(self.resources.effective);
            fields["waiting_model"] =
                json!(self.status.is_none() && self.resources.waiting(Instant::now()));
        }
        fields
    }

    pub(super) fn pid(&mut self) -> Option<u32> {
        // The namespace leader cannot change within this job. Mutations always
        // make a fresh lookup. Startup can precede creation of the namespace.
        if self.status.is_some() {
            return None;
        }
        if self.leader.is_none() {
            self.leader = pid::leader(&vm_freezer::group(self.child.id())).ok();
        }
        self.leader
    }
}

#[test]
fn quota_cache_reuses_one_handle_and_requires_complete_writes() {
    let mut policy = Resources::new(&json!({})).unwrap();
    let path = std::env::temp_dir().join(format!("bonsai-quota-{}", std::process::id()));
    let fixture = fs::File::create_new(&path).unwrap();
    let mut slot = None;
    policy
        .apply_quota(150, Some(&mut slot), || path.clone())
        .unwrap();
    fs::remove_file(&path).unwrap();
    policy
        .apply_quota(200, Some(&mut slot), || panic!("reopened"))
        .unwrap();
    let mut data = [0; 12];
    fixture.read_exact_at(&mut data, 0).unwrap();
    assert_eq!(&data, b"20000 100000");
    assert_eq!(fixture.metadata().unwrap().len(), 12);
    slot = Some(fs::File::open("/dev/null").unwrap());
    assert!(
        policy
            .apply_quota(300, Some(&mut slot), || panic!("reopened"))
            .is_err()
    );
    assert_eq!(policy.effective, 200);
}
