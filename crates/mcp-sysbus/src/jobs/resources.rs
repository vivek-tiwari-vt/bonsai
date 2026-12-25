//! Policy for one supervised process tree. Only the trusted registry writes it.
use super::{Job, pid};
use crate::{Result, number};
use serde_json::{Value, json};
use std::io::Error;
use std::path::Path;
use std::{fs, thread};

pub(super) struct Resources {
    cpu: u64,
    weight: u64,
    tasks: u64,
    locked: bool,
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
        Ok(Self {
            cpu: Self::cpu(args)?,
            weight: number(args, "cpu_weight", 100)?,
            tasks: number(args, "pids_limit", 64)?,
            locked: args["resources_locked"] == true,
        })
    }

    pub(super) fn configure(&self, cmd: &mut std::process::Command) {
        // cpu.max uses microseconds in a 100 ms period. agentd applies all
        // limits before moving the launcher into the session and executing it.
        cmd.env("AGENT_CPU_US", (self.cpu * 100).to_string())
            .env("AGENT_PIDS", self.tasks.to_string());
        if self.weight != 100 {
            cmd.env("AGENT_CPU_WEIGHT", self.weight.to_string());
        }
    }

    pub(super) fn change(&mut self, group: &Path, args: &Value) -> Result<()> {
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
        let lock = args["resources_locked"] == true;
        // One cgroup write per change so a failed second write cannot leave a
        // partial policy. Commit the record and optional lock only on success.
        match (args.get("cpu_millicores"), args.get("cpu_weight")) {
            (Some(_), None) => {
                let cpu = Self::cpu(args)?;
                fs::write(group.join("cpu.max"), format!("{} 100000", cpu * 100))?;
                self.cpu = cpu;
            }
            (None, Some(_)) => {
                let weight = number(args, "cpu_weight", 100)?;
                fs::write(group.join("cpu.weight"), weight.to_string())?;
                self.weight = weight;
            }
            (None, None) if lock => {}
            _ => return Err(Error::other("set one CPU field or lock the job")),
        }
        self.locked = lock;
        Ok(())
    }
}

impl Job {
    pub(super) fn limits(&self, id: u64) -> Value {
        json!({
            "id":id, "cpu_millicores":self.resources.cpu,
            "cpu_weight":self.resources.weight, "pids_limit":self.resources.tasks,
            "resources_locked":self.resources.locked,
            "memory_request_bytes":self.budget.request, "memory_limit_bytes":self.budget.limit,
        })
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
