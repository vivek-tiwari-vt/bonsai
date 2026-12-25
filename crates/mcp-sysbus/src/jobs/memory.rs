//! Memory admission for jobs managed by this guest's MCP registry.
use super::Jobs;
use crate::{Result, number, optional};
use serde_json::{Value, json};
use std::os::unix::net::UnixDatagram;
use std::{fs, io::Error};

pub const MIB: u64 = 1024 * 1024;
const DEFAULT_LIMIT: u64 = 64 * MIB;
const DEFAULT_REQUEST: u64 = 8 * MIB;

pub struct Profile {
    pub name: String,
    pub samples: usize,
    pub metrics: Option<UnixDatagram>,
    pub peak: Option<u64>,
    high: u64,
}

impl Profile {
    pub fn finish(&mut self) {
        let mut buf = [0; 32];
        self.peak = self.metrics.take().and_then(|socket| {
            let n = socket.recv(&mut buf).ok()?;
            std::str::from_utf8(&buf[..n])
                .ok()?
                .trim()
                .parse::<u64>()
                .ok()
                .filter(|v| *v > 0)
        });
    }

    fn forecast(&self, limit: u64) -> u64 {
        if self.samples == 0 {
            return limit;
        }
        let padded = self.high.saturating_add(self.high / 4);
        padded.max(DEFAULT_REQUEST).min(limit)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Budget {
    pub request: u64,
    pub limit: u64,
}

pub struct Memory {
    total: u64,
    available: u64,
    headroom: u64,
    reserved: u64,
    outstanding: u64,
}

impl Memory {
    fn parse(meminfo: &str) -> Result<Self> {
        let bytes = |key: &str| {
            meminfo
                .lines()
                .find_map(|line| line.strip_prefix(key))
                .and_then(|value| value.trim().strip_suffix(" kB"))
                .and_then(|v| v.parse::<u64>().ok())
                .and_then(|v| v.checked_mul(1024))
                .ok_or_else(|| Error::other("invalid guest memory metrics"))
        };
        let total = bytes("MemTotal:")?;
        let available = bytes("MemAvailable:")?;
        if available > total || total == 0 {
            return Err(Error::other("inconsistent guest memory metrics"));
        }
        Ok(Self {
            total,
            available,
            headroom: (16 * MIB).max(total / 16),
            reserved: 0,
            outstanding: 0,
        })
    }

    fn charge(&mut self, request: u64, current: Option<u64>) {
        // MemAvailable already reflects memory in use. Charge the full request
        // while a new job's cgroup is being created or if metrics are unavailable.
        self.reserved = self.reserved.saturating_add(request);
        self.outstanding = self
            .outstanding
            .saturating_add(request.saturating_sub(current.unwrap_or(0)));
    }

    fn admissible(&self) -> u64 {
        self.available
            .saturating_sub(self.outstanding)
            .min(self.total.saturating_sub(self.reserved))
            .saturating_sub(self.headroom)
    }

    pub fn admit(&self, args: &Value, profile: Option<&Profile>) -> Result<Budget> {
        let usable = self.total.saturating_sub(self.headroom);
        let limit = number(args, "memory_limit_bytes", DEFAULT_LIMIT.min(usable))?;
        let default = if args.get("memory_limit_bytes").is_some() {
            limit
        } else if let Some(profile) = profile {
            profile.forecast(limit)
        } else {
            DEFAULT_REQUEST
        };
        let request = number(args, "memory_request_bytes", default)?;
        if request < MIB || request > limit {
            return Err(Error::other(
                "memory_request_bytes must be >= 1 MiB and <= memory_limit_bytes",
            ));
        }
        if limit > usable {
            return Err(Error::other(format!(
                "memory_limit_bytes exceeds guest budget of {usable} bytes"
            )));
        }
        let free = self.admissible();
        if request > free {
            return Err(Error::other(format!(
                "insufficient guest memory: requested {request} bytes, {free} admissible"
            )));
        }
        Ok(Budget { request, limit })
    }

    pub fn summary(&self, active: usize, limit: usize) -> Value {
        let free = self.admissible();
        json!({
            "used_bytes": self.total - self.available, "total_bytes":self.total,
            "available_bytes":self.available, "headroom_bytes":self.headroom,
            "reserved_bytes":self.reserved, "outstanding_bytes":self.outstanding,
            "admissible_bytes":free, "active_jobs":active, "max_jobs":limit,
            "default_jobs_available":(free / DEFAULT_REQUEST).min((limit - active) as u64)
        })
    }
}

impl Jobs {
    pub fn profile(&self, args: &Value) -> Result<Option<Profile>> {
        let Some(name) = optional(args, "memory_profile")? else {
            return Ok(None);
        };
        if name.is_empty()
            || name.len() > 64
            || !name
                .bytes()
                .all(|v| v.is_ascii_alphanumeric() || b"_.-".contains(&v))
        {
            return Err(Error::other("invalid memory_profile"));
        }
        // Reuse the bounded registry. Missing metrics or unsuccessful runs may
        // indicate an OOM, so keep the full reservation until they age out.
        let mut profile = Profile {
            name: name.to_owned(),
            samples: 0,
            high: 0,
            metrics: None,
            peak: None,
        };
        for job in self.jobs.values().rev() {
            if let (Some(previous), Some(status)) = (&job.profile, job.status)
                && previous.name == name
            {
                profile.high = profile.high.max(
                    previous
                        .peak
                        .filter(|_| status.success())
                        .unwrap_or(u64::MAX),
                );
                profile.samples += 1;
                if profile.samples == 8 {
                    break;
                }
            }
        }
        Ok(Some(profile))
    }

    pub fn admit_memory(&self, args: &Value, profile: Option<&Profile>) -> Result<Budget> {
        // If even full reservations fit, reading every live memory.current
        // cannot change admission. Recheck actual use before denying a job.
        let conservative = self.memory(false)?;
        match conservative.admit(args, profile) {
            Err(_) if conservative.reserved != 0 => self.memory(true)?.admit(args, profile),
            result => result,
        }
    }

    pub fn memory(&self, measure: bool) -> Result<Memory> {
        let mut memory = Memory::parse(&fs::read_to_string("/proc/meminfo")?)?;
        for job in self.jobs.values().filter(|job| job.status.is_none()) {
            memory.charge(
                job.budget.request,
                if measure { job.memory_current() } else { None },
            );
        }
        Ok(memory)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forecasts_pad_peaks_and_preserve_explicit_limits() {
        let mem = Memory::parse("MemTotal: 131072 kB\nMemAvailable: 100000 kB\n").unwrap();
        let mut p = Profile {
            name: "build".into(),
            samples: 0,
            high: 0,
            metrics: None,
            peak: None,
        };
        let reserve = |p: &Profile, args: Value| mem.admit(&args, Some(p)).unwrap().request;
        assert_eq!(reserve(&p, json!({})), 64 * MIB);
        p.samples = 1;
        assert_eq!(reserve(&p, json!({})), 8 * MIB);
        p.high = 16 * MIB;
        assert_eq!(reserve(&p, json!({})), 20 * MIB);
        assert_eq!(reserve(&p, json!({"memory_limit_bytes":32*MIB})), 32 * MIB);
        assert_eq!(
            reserve(&p, json!({"memory_request_bytes":12*MIB})),
            12 * MIB
        );
        p.high = u64::MAX;
        assert_eq!(reserve(&p, json!({})), 64 * MIB);
    }

    #[test]
    fn measures_guest_memory_in_bytes() {
        let memory =
            Memory::parse("MemTotal:  1024 kB\nMemFree: 4 kB\nMemAvailable:  1000 kB\n").unwrap();
        assert_eq!(memory.summary(0, 8)["used_bytes"], 24576);
        assert_eq!(memory.admissible(), 0);
        assert!(Memory::parse("MemTotal: 10 kB\nMemAvailable: 11 kB\n").is_err());
        assert!(Memory::parse("MemTotal: 1024 kB\n").is_err());
    }

    #[test]
    fn full_reservations_are_conservative_for_admission() {
        for current in [None, Some(0), Some(8 * MIB), Some(40 * MIB)] {
            let memory = |usage| {
                let mut m = Memory::parse("MemTotal: 131072 kB\nMemAvailable: 65536 kB\n").unwrap();
                m.charge(32 * MIB, usage);
                m
            };
            assert!(memory(None).admissible() <= memory(current).admissible());
            let args = json!({"memory_request_bytes":24*MIB});
            assert_eq!(
                memory(current).admit(&args, None).is_ok(),
                current >= Some(8 * MIB)
            );
        }
    }

    #[test]
    fn charges_only_unconsumed_reservations_and_keeps_headroom() {
        let mut mem = Memory::parse("MemTotal: 131072 kB\nMemAvailable: 65536 kB\n").unwrap();
        mem.charge(16 * MIB, None);
        mem.charge(16 * MIB, Some(8 * MIB));
        mem.charge(8 * MIB, Some(32 * MIB));
        assert_eq!(mem.admissible(), 24 * MIB);
        assert_eq!(mem.summary(3, 8)["default_jobs_available"], 3);
        assert_eq!(mem.summary(3, 4)["default_jobs_available"], 1);
        assert_eq!(
            mem.admit(&json!({}), None).unwrap(),
            Budget {
                request: 8 * MIB,
                limit: 64 * MIB
            }
        );
        assert_eq!(
            mem.admit(&json!({"memory_limit_bytes":24*MIB}), None)
                .unwrap()
                .request,
            24 * MIB
        );
        assert!(
            mem.admit(&json!({"memory_request_bytes":24*MIB+1}), None)
                .is_err()
        );
        assert!(
            mem.admit(
                &json!({"memory_request_bytes":8*MIB,"memory_limit_bytes":32*MIB}),
                None
            )
            .is_ok()
        );
        for args in [
            json!({"memory_request_bytes":1}),
            json!({"memory_request_bytes":16*MIB,"memory_limit_bytes":8*MIB}),
            json!({"memory_request_bytes":8*MIB,"memory_limit_bytes":u64::MAX}),
        ] {
            assert!(mem.admit(&args, None).is_err());
        }
    }

    #[test]
    fn bounds_reservations_even_if_charged_memory_is_reclaimable() {
        let mut mem = Memory::parse("MemTotal: 2097152 kB\nMemAvailable: 2000000 kB\n").unwrap();
        for _ in 0..128 {
            mem.admit(&json!({}), None).unwrap();
            mem.charge(DEFAULT_REQUEST, None);
        }
        assert_eq!(mem.headroom, 128 * MIB);
        mem.charge(896 * MIB, Some(896 * MIB));
        assert_eq!(mem.admissible(), 0);
    }
}
