//! Memory admission for jobs managed by this guest's MCP registry.
use super::Jobs;
use crate::{Result, number};
use serde_json::{Value, json};
use std::{fs, io::Error};

pub const MIB: u64 = 1024 * 1024;
const DEFAULT_LIMIT: u64 = 64 * MIB;
const DEFAULT_REQUEST: u64 = 8 * MIB;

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

    pub fn admit(&self, args: &Value) -> Result<Budget> {
        let usable = self.total.saturating_sub(self.headroom);
        let limit = number(args, "memory_limit_bytes", DEFAULT_LIMIT.min(usable))?;
        let default = if args.get("memory_limit_bytes").is_some() {
            limit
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
    pub fn memory(&self) -> Result<Memory> {
        let mut memory = Memory::parse(&fs::read_to_string("/proc/meminfo")?)?;
        for job in self.jobs.values().filter(|job| job.status.is_none()) {
            memory.charge(job.budget.request, job.memory_current());
        }
        Ok(memory)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn charges_only_unconsumed_reservations_and_keeps_headroom() {
        let mut mem = Memory::parse("MemTotal: 131072 kB\nMemAvailable: 65536 kB\n").unwrap();
        mem.charge(16 * MIB, None);
        mem.charge(16 * MIB, Some(8 * MIB));
        mem.charge(8 * MIB, Some(32 * MIB));
        assert_eq!(mem.admissible(), 24 * MIB);
        assert_eq!(mem.summary(3, 8)["default_jobs_available"], 3);
        assert_eq!(mem.summary(3, 4)["default_jobs_available"], 1);
        assert_eq!(
            mem.admit(&json!({})).unwrap(),
            Budget {
                request: 8 * MIB,
                limit: 64 * MIB
            }
        );
        assert_eq!(
            mem.admit(&json!({"memory_limit_bytes":24*MIB}))
                .unwrap()
                .request,
            24 * MIB
        );
        assert!(
            mem.admit(&json!({"memory_request_bytes":24*MIB+1}))
                .is_err()
        );
        assert!(
            mem.admit(&json!({"memory_request_bytes":8*MIB,"memory_limit_bytes":32*MIB}))
                .is_ok()
        );
        for args in [
            json!({"memory_request_bytes":1}),
            json!({"memory_request_bytes":16*MIB,"memory_limit_bytes":8*MIB}),
            json!({"memory_request_bytes":8*MIB,"memory_limit_bytes":u64::MAX}),
        ] {
            assert!(mem.admit(&args).is_err());
        }
    }

    #[test]
    fn bounds_reservations_even_if_charged_memory_is_reclaimable() {
        let mut mem = Memory::parse("MemTotal: 2097152 kB\nMemAvailable: 2000000 kB\n").unwrap();
        for _ in 0..128 {
            mem.admit(&json!({})).unwrap();
            mem.charge(DEFAULT_REQUEST, None);
        }
        assert_eq!(mem.headroom, 128 * MIB);
        mem.charge(896 * MIB, Some(896 * MIB));
        assert_eq!(mem.admissible(), 0);
    }
}
