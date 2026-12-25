//! Bounded session registry. Only agentd may start workloads.
mod breaker;
mod memory;
mod pid;
mod resources;
mod scheduler;
use crate::{Result, number, optional, required};
use breaker::{Breaker, Stream};
use memory::{Budget, Profile};
use resources::Resources;
use serde_json::{Value, json};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::fs;
use std::io::{Error, ErrorKind, PipeReader, Read};
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixDatagram;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const CAP: usize = 8192;
type Output = Arc<Mutex<Stream>>;
type Streams = [(PipeReader, Output); 2];

fn exit_event(child: &Child) -> Option<OwnedFd> {
    #[cfg(target_os = "linux")]
    // SAFETY: The registry still owns this unreaped child. pidfd_open returns
    // a new close-on-exec descriptor or a negative error on older kernels.
    unsafe {
        use std::os::fd::FromRawFd;
        let fd = libc::syscall(libc::SYS_pidfd_open, child.id(), 0);
        (fd >= 0).then(|| OwnedFd::from_raw_fd(fd as _))
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = child;
        None
    }
}

fn wait_for_exit(event: &OwnedFd, timeout_ms: i32) -> bool {
    let mut watch = libc::pollfd {
        fd: event.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: One valid pollfd. Check breakers and refresh the lease at
    // least twice per minimum 50 ms idle window, even on long commands.
    unsafe { libc::poll(&mut watch, 1, timeout_ms) >= 0 }
}

fn transient_kill_error(error: &Error) -> bool {
    // agentd removes the group just before exit. Removal before open gives
    // ENOENT, while removal between open and write can give ENODEV.
    error.kind() == ErrorKind::NotFound || error.raw_os_error() == Some(libc::ENODEV)
}

#[test]
fn only_retry_missing_or_removed_cgroups() {
    for code in [libc::ENOENT, libc::ENODEV, libc::EACCES, libc::EIO] {
        assert_eq!(
            transient_kill_error(&Error::from_raw_os_error(code)),
            matches!(code, libc::ENOENT | libc::ENODEV)
        );
    }
}

fn drain(mut streams: Streams, repeat: u64) {
    let mut watch = streams.each_ref().map(|(pipe, _)| libc::pollfd {
        fd: pipe.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    });
    let mut data = [0; 4096];
    while watch.iter().any(|fd| fd.fd >= 0) {
        // SAFETY: the reader owns both live pipes. Drain one chunk per ready
        // descriptor so heavy stdout cannot starve stderr or its breaker.
        if unsafe { libc::poll(watch.as_mut_ptr(), 2, -1) } < 0 {
            if Error::last_os_error().kind() == ErrorKind::Interrupted {
                continue;
            }
            return;
        }
        for (fd, (pipe, output)) in watch.iter_mut().zip(&mut streams) {
            if fd.revents != 0 {
                match pipe.read(&mut data) {
                    Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                    Ok(0) | Err(_) => fd.fd = -1,
                    Ok(n) => output.lock().unwrap().push(&data[..n], repeat),
                }
            }
        }
    }
}

// Cache only an idle thread, never a pipe, buffer, breaker or command.
// Concurrent sessions and commands that outlive their caller keep their reader.
thread_local! {
    static IDLE_READER: Cell<Option<Reader>> = const { Cell::new(None) };
}

struct Reader {
    input: SyncSender<(Streams, u64)>,
    done: Receiver<()>,
}

impl Reader {
    fn start(streams: Streams, repeat: u64) -> Result<Self> {
        let reader = if let Some(reader) = IDLE_READER.take() {
            reader
        } else {
            let (input, tasks) = sync_channel(1);
            let (complete, done) = sync_channel(1);
            thread::Builder::new()
                .stack_size(64 * 1024)
                .spawn(move || {
                    for (streams, repeat) in tasks {
                        drain(streams, repeat);
                        if complete.send(()).is_err() {
                            break;
                        }
                    }
                })?;
            Self { input, done }
        };
        reader
            .input
            .send((streams, repeat))
            .map_err(|_| Error::other("output reader unavailable"))?;
        Ok(reader)
    }

    fn finish(self) {
        if self.done.recv().is_ok() {
            IDLE_READER.set(Some(self));
        }
    }
}

#[test]
fn only_finished_readers_are_reused_with_fresh_output() {
    use std::io::Write;
    let start = || {
        let (out, write) = std::io::pipe().unwrap();
        let (err, _) = std::io::pipe().unwrap();
        let output = Output::default();
        let reader = Reader::start([(out, output.clone()), (err, Output::default())], 2).unwrap();
        assert!(IDLE_READER.take().is_none());
        (reader, write, output)
    };
    let (first, mut open, held) = start();
    for bytes in [b"old\nold\n".as_slice(), b"new", b""] {
        let (reader, mut pipe, output) = start();
        pipe.write_all(bytes).unwrap();
        drop(pipe);
        reader.finish();
        assert_eq!(output.lock().unwrap().tail, bytes);
        IDLE_READER.set(Some(IDLE_READER.take().unwrap()));
    }
    open.write_all(b"independent").unwrap();
    drop(open);
    first.finish();
    assert_eq!(held.lock().unwrap().tail, b"independent");
}

struct Job {
    // A synchronous caller can be asleep when another client reaps this job.
    // Keep its result available across registry unlocks until the caller returns.
    retained: Arc<()>,
    breaker: Breaker,
    child: Child,
    leader: Option<u32>,
    quota_file: Option<fs::File>,
    resources: Resources,
    budget: Budget,
    profile: Option<Profile>,
    output: Output,
    error: Output,
    reader: Option<Reader>,
    idle: Duration,
    last: Instant,
    status: Option<ExitStatus>,
    frozen: bool,
    freeze_error: Option<String>,
}

impl Job {
    fn monitor(&mut self, now: Instant) {
        if self.status.is_some() {
            return;
        }
        // The reader holds the only other reference until both streams close.
        // Avoid a waitpid syscall per active session on every monitor tick.
        if Arc::strong_count(&self.output) == 1 {
            let _ = self.update();
            // A failed pipe reader can finish before a still-running child.
            if self.status.is_some() {
                return;
            }
        }
        self.breaker.check(now, &self.output, &self.error);
        if self.frozen
            || (self.breaker.reason.is_none()
                && now.saturating_duration_since(self.last) < self.idle)
        {
            return;
        }
        let group = vm_freezer::group(self.child.id());
        match vm_freezer::set_frozen(&group, true) {
            Ok(_) => {
                self.frozen = true;
                self.freeze_error = None;
            }
            Err(error) => self.freeze_error = Some(error.to_string()),
        }
    }

    fn update(&mut self) -> Result<()> {
        if self.status.is_none() {
            self.status = self.child.try_wait()?;
            if self.status.is_some() {
                self.quota_file = None;
                if let Some(profile) = &mut self.profile {
                    profile.finish();
                }
                if let Some(reader) = self.reader.take() {
                    reader.finish();
                }
            }
        }
        Ok(())
    }

    fn memory_current(&self) -> Option<u64> {
        fs::read_to_string(vm_freezer::group(self.child.id()).join("memory.current"))
            .ok()
            .and_then(|v| v.trim().parse().ok())
    }

    fn summary(&self, id: u64) -> Value {
        let live = self.status.is_none();
        let mut fields = self.limits(id);
        fields["running"] = json!(live);
        fields["exit_code"] = json!(self.status.and_then(|s| s.code()));
        fields["stdout"] = json!(String::from_utf8_lossy(&self.output.lock().unwrap().tail));
        fields["stderr"] = json!(String::from_utf8_lossy(&self.error.lock().unwrap().tail));
        fields["freeze_error"] = json!(self.freeze_error);
        if let Some(reason) = self.breaker.reason {
            fields["breaker"] = json!(reason);
        }
        if let Some(profile) = &self.profile {
            fields["memory_profile"] = json!(profile.name);
            fields["memory_peak_bytes"] = json!(profile.peak);
            fields["memory_history_samples"] = json!(profile.samples);
        }
        if live {
            let group = vm_freezer::group(self.child.id());
            fields["cpu_us"] = json!(vm_freezer::cpu_us(&group).ok());
            fields["memory_bytes"] = json!(self.memory_current());
            fields["frozen"] = json!(vm_freezer::frozen(&group).ok());
            fields["cgroup"] = json!(fs::metadata(&group).ok().map(|m| m.ino()));
        }
        fields
    }
}

impl Jobs {
    fn start(
        &mut self,
        args: &Value,
        idle: Duration,
        budget: Budget,
        mut profile: Option<Profile>,
    ) -> Result<Job> {
        let mut cmd = Command::new("/sbin/agentd");
        cmd.arg("run");
        if let Some(id) = optional(args, "branch")? {
            cmd.args(["--branch", id]);
        }
        if args["egress"] == true {
            cmd.arg("--egress");
        }
        let program = required(args, "program")?;
        if !program.starts_with('/') {
            return Err(Error::other("program must be an absolute guest path"));
        }
        cmd.arg(program);
        if let Some(argv) = args.get("args") {
            for value in argv
                .as_array()
                .ok_or_else(|| Error::other("expected args array"))?
            {
                cmd.arg(
                    value
                        .as_str()
                        .ok_or_else(|| Error::other("expected string argument"))?,
                );
            }
        }
        cmd.env_clear();
        crate::shared::attach(&mut cmd, args)?;
        let resources = Resources::new(args)?;
        resources.configure(&mut cmd);
        if let Some(p) = &mut profile {
            let (sender, receiver) = UnixDatagram::pair()?;
            receiver.set_nonblocking(true)?;
            p.metrics = Some(receiver);
            cmd.env("AGENT_REPORT_PEAK", "1")
                .stdin(std::os::fd::OwnedFd::from(sender));
        } else {
            cmd.stdin(Stdio::null());
        }
        cmd.env("AGENT_MEMORY_BYTES", budget.limit.to_string());
        // Invalid requests must not take borrowed CPU away from running jobs.
        self.admit_cpu(resources.effective, resources.reserve > 0)?;
        let mut job = Job::track(cmd, idle, budget, resources, Breaker::new(args))?;
        job.profile = profile;
        Ok(job)
    }
}

impl Job {
    fn track(
        mut cmd: Command,
        idle: Duration,
        budget: Budget,
        resources: Resources,
        breaker: Breaker,
    ) -> Result<Self> {
        // Allocate the reader before spawning. A thread or descriptor limit
        // must never leave a live process outside the registry.
        let (out, stdout) = std::io::pipe()?;
        let (err, stderr) = std::io::pipe()?;
        let (output, error) = (Output::default(), Output::default());
        let streams = [(out, output.clone()), (err, error.clone())];
        let reader = Reader::start(streams, breaker.repeat)?;
        let child = cmd.stdout(stdout).stderr(stderr).spawn()?;
        Ok(Self {
            retained: Arc::new(()),
            breaker,
            child,
            leader: None,
            quota_file: None,
            resources,
            budget,
            profile: None,
            output,
            error,
            reader: Some(reader),
            idle,
            last: Instant::now(),
            status: None,
            frozen: false,
            freeze_error: None,
        })
    }
}

pub struct Jobs {
    jobs: BTreeMap<u64, Job>,
    pool: u64,
    next: u64,
    active_limit: usize,
    retained_limit: usize,
}

pub type Registry = Arc<Mutex<Jobs>>;

impl Jobs {
    fn eviction(&self) -> Result<Option<u64>> {
        if self.jobs.len() < self.retained_limit {
            return Ok(None);
        }
        self.jobs
            .iter()
            .find_map(|(&id, job)| {
                (job.status.is_some() && Arc::strong_count(&job.retained) == 1).then_some(Some(id))
            })
            .ok_or_else(|| Error::other("job results pending, retry after collection"))
    }
}

pub fn registry(setting: Option<&str>) -> Result<Registry> {
    let mut limits = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: limits points to an initialized, writable rlimit structure.
    if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limits) } != 0 {
        return Err(Error::last_os_error());
    }
    registry_with_limit(setting, limits.rlim_cur)
}

fn registry_with_limit(setting: Option<&str>, descriptors: libc::rlim_t) -> Result<Registry> {
    let active_limit = setting
        .unwrap_or("8")
        .parse::<usize>()
        .ok()
        .filter(|n| (1..=512).contains(n))
        .ok_or_else(|| Error::other("BONSAI_MAX_JOBS must be between 1 and 512"))?;
    // Two readers and either telemetry or a quota file per job, 8 shared descriptors per
    // client, plus the listener, clients, spawn and workspace reads.
    let needed = 3 * active_limit + 128;
    if descriptors < needed as libc::rlim_t {
        return Err(Error::other(format!(
            "BONSAI_MAX_JOBS={active_limit} requires at least {needed} file descriptors"
        )));
    }
    Ok(Arc::new(Mutex::new(Jobs {
        jobs: BTreeMap::new(),
        pool: 0,
        next: 0,
        active_limit,
        retained_limit: (active_limit * 4).min(128).max(active_limit),
    })))
}

#[test]
fn cpu_samples_require_the_same_live_supervisor() {
    let registry = registry_with_limit(None, 512).unwrap();
    let mut jobs = registry.lock().unwrap();
    let mut cmd = Command::new("/bin/cat");
    cmd.stdin(Stdio::piped());
    // Fix the ceiling at the floor. No test sample can write host quotas.
    let policy = json!({"cpu_reserve_millicores":100, "cpu_millicores":100});
    let job = Job::track(
        cmd,
        Duration::from_secs(60),
        Budget {
            request: 8 * memory::MIB,
            limit: 64 * memory::MIB,
        },
        Resources::new(&policy).unwrap(),
        Breaker::new(&Value::Null),
    )
    .unwrap();
    let pid = job.child.id();
    jobs.jobs.insert(2, job);
    let now = Instant::now();
    jobs.tick(now, vec![(1, pid, Some(1)), (2, pid + 1, Some(2))]);
    assert_eq!(jobs.jobs[&2].resources.sample, None);
    jobs.tick(now, vec![(2, pid, Some(3))]);
    let job = jobs.jobs.get_mut(&2).unwrap();
    assert_eq!(job.resources.sample, Some((now, 3)));
    job.child.wait().unwrap();
    job.update().unwrap();
    jobs.tick(now, vec![(2, pid, Some(4))]);
    assert_eq!(jobs.jobs[&2].resources.sample, Some((now, 3)));
}

#[test]
#[ignore = "starts 128 local cat processes, requires 512 open descriptors"]
fn full_registry_reaps_completed_jobs() {
    use std::io::Write;
    let registry = registry(Some("128")).unwrap();
    for id in 1..=128 {
        let mut cmd = Command::new("/bin/cat");
        cmd.stdin(Stdio::piped());
        let mut job = Job::track(
            cmd,
            Duration::from_secs(60),
            Budget {
                request: 8 * memory::MIB,
                limit: 64 * memory::MIB,
            },
            Resources::new(&Value::Null).unwrap(),
            Breaker::new(&Value::Null),
        )
        .unwrap();
        writeln!(job.child.stdin.as_mut().unwrap(), "{id}").unwrap();
        registry.lock().unwrap().jobs.insert(id, job);
    }
    assert_eq!(
        tool(&registry, "sys.proc.spawn", &json!({}))
            .unwrap_err()
            .to_string(),
        "too many active services"
    );
    let mut jobs = registry.lock().unwrap();
    for job in jobs.jobs.values_mut() {
        drop(job.child.stdin.take());
    }
    let start = Instant::now();
    while jobs.jobs.values().any(|job| job.status.is_none()) {
        assert!(start.elapsed() < Duration::from_secs(10));
        for job in jobs.jobs.values_mut() {
            job.monitor(Instant::now());
        }
        thread::sleep(Duration::from_millis(1));
    }
    for (id, job) in &jobs.jobs {
        assert!(job.status.unwrap().success());
        assert!(job.reader.is_none());
        assert_eq!(job.summary(*id)["stdout"], format!("{id}\n"));
    }
    let awaiting = jobs.jobs[&1].retained.clone();
    assert_eq!(jobs.eviction().unwrap(), Some(2));
    drop(awaiting);
    assert_eq!(jobs.eviction().unwrap(), Some(1));
}

#[test]
fn job_limits_are_bounded() {
    for (value, active, retained) in [
        (None, 8, 32),
        (Some("1"), 1, 4),
        (Some("100"), 100, 128),
        (Some("128"), 128, 128),
        (Some("512"), 512, 512),
    ] {
        let registry = registry_with_limit(value, 1664).unwrap();
        let jobs = registry.lock().unwrap();
        assert_eq!(jobs.active_limit, active);
        assert_eq!(jobs.retained_limit, retained);
    }
    assert!(registry_with_limit(Some("128"), 511).is_err());
    assert!(registry_with_limit(Some("512"), 1663).is_err());
    for invalid in ["", "0", "-1", "1.5", "513", "unlimited"] {
        assert!(registry_with_limit(Some(invalid), 2000).is_err());
    }
}

pub fn start_monitor(jobs: &Registry) {
    let tracker = jobs.clone();
    thread::spawn(move || {
        let mut next = Instant::now();
        loop {
            thread::sleep(Duration::from_millis(25));
            let mut jobs = tracker.lock().unwrap();
            let now = Instant::now();
            for job in jobs.jobs.values_mut() {
                job.monitor(now);
            }
            if now >= next {
                // Reading every cpu.stat can take longer than a live quota
                // change. Only hold the registry for the snapshot and commit.
                let mut samples: Vec<_> = jobs
                    .jobs
                    .iter()
                    .filter(|(_, job)| job.status.is_none() && job.resources.reserve > 0)
                    .map(|(&id, job)| (id, job.child.id(), None))
                    .collect();
                drop(jobs);
                for (_, pid, usage) in &mut samples {
                    *usage = vm_freezer::cpu_us(&vm_freezer::group(*pid)).ok();
                }
                if !samples.is_empty() {
                    tracker.lock().unwrap().tick(now, samples);
                }
                next = now + scheduler::INTERVAL;
            }
        }
    });
}

pub fn tool(registry: &Registry, name: &str, args: &Value) -> Result<Value> {
    if name == "sys.proc.rebalance" {
        return registry.lock().unwrap().rebalance(args);
    }
    if name == "sys.proc.list" {
        let mut jobs = registry.lock().unwrap();
        let mut live = Vec::new();
        for (&id, job) in &mut jobs.jobs {
            job.update()?;
            if job.status.is_none() {
                let mut row = job.limits(id);
                row["pid"] = json!(job.pid());
                row["frozen"] = json!(job.frozen);
                live.push(row);
            }
        }
        return Ok(json!({"jobs":live}));
    }
    if matches!(name, "sys.proc.spawn" | "sys.proc.run" | "sys.proc.memory") {
        let synchronous = name.ends_with(".run");
        // Admission and registration share one lock across all MCP clients.
        let mut jobs = registry.lock().unwrap();
        let mut active = 0;
        for job in jobs.jobs.values_mut() {
            job.update()?;
            active += usize::from(job.status.is_none());
        }
        if name == "sys.proc.memory" {
            return Ok(jobs.memory(true)?.summary(active, jobs.active_limit));
        }
        if active >= jobs.active_limit {
            return Err(Error::other("too many active services"));
        }
        let ms = number(args, "idle_ms", 500)?;
        if !(50..=60_000).contains(&ms) {
            return Err(Error::other("idle_ms must be between 50 and 60000"));
        }
        let profile = jobs.profile(args)?;
        let budget = jobs.admit_memory(args, profile.as_ref())?;
        let evict = jobs.eviction()?;
        let job = jobs.start(args, Duration::from_millis(ms), budget, profile)?;
        if let Some(id) = evict {
            jobs.jobs.remove(&id);
        }
        jobs.next += 1;
        let id = jobs.next;
        let answer = (!synchronous).then(|| job.summary(id));
        let _retained = synchronous.then(|| job.retained.clone());
        let event = if synchronous {
            exit_event(&job.child)
        } else {
            None
        };
        jobs.jobs.insert(id, job);
        drop(jobs);
        if let Some(answer) = answer {
            return Ok(answer);
        }
        let start = Instant::now();
        let mut delay = Duration::from_micros(200);
        loop {
            if !event.as_ref().is_some_and(|fd| wait_for_exit(fd, 20)) {
                thread::sleep(delay);
                delay = (delay * 2).min(Duration::from_millis(5));
            }
            let mut jobs = registry.lock().unwrap();
            let job = jobs
                .jobs
                .get_mut(&id)
                .ok_or_else(|| Error::other("expired job"))?;
            job.update()?;
            job.last = Instant::now();
            if job.status.is_some()
                || job.breaker.reason.is_some()
                || start.elapsed() > Duration::from_secs(5)
            {
                return Ok(job.summary(id));
            }
        }
    }
    let id = number(args, "id", 0)?;
    let mut jobs = registry.lock().unwrap();
    let mut job = jobs
        .jobs
        .get_mut(&id)
        .ok_or_else(|| Error::other("unknown job"))?;
    job.update()?;
    let group = vm_freezer::group(job.child.id());
    let mut elapsed = None;
    if name != "sys.proc.inspect" {
        if job.status.is_some() {
            return Err(Error::other("job has exited"));
        }
        match name {
            "sys.proc.resources" => {
                jobs.change(id, &group, args)?;
                job = jobs.jobs.get_mut(&id).unwrap();
            }
            "sys.proc.wait_model" => job.resources.wait_model(&group, args)?,
            "sys.proc.wake" | "sys.proc.freeze" => {
                let freeze = name.ends_with(".freeze");
                let tripped = job.breaker.reason.is_some();
                if !freeze && tripped && args["acknowledge"] != true {
                    return Err(Error::other("circuit breaker tripped, acknowledge or stop"));
                }
                if !freeze && tripped {
                    job.output.lock().unwrap().reset();
                    job.error.lock().unwrap().reset();
                }
                elapsed = Some(vm_freezer::set_frozen(&group, freeze)?.as_micros());
                if !freeze && tripped {
                    job.breaker.reset();
                }
                job.frozen = freeze;
                job.last = Instant::now();
                job.freeze_error = None;
            }
            "sys.proc.stop" => {
                // A newly spawned agentd can still be creating the cgroup, or
                // moving its first task into it. Killing an empty cgroup succeeds.
                // Retry until the same unreaped supervisor releases its lease.
                let kill = group.join("cgroup.kill");
                let _retained = job.retained.clone();
                let event = exit_event(&job.child);
                let start = Instant::now();
                loop {
                    if let Err(error) = fs::write(&kill, "1")
                        && !transient_kill_error(&error)
                    {
                        return Err(error);
                    }
                    drop(jobs);
                    if !event.as_ref().is_some_and(|fd| wait_for_exit(fd, 1)) {
                        thread::sleep(Duration::from_millis(1));
                    }
                    jobs = registry.lock().unwrap();
                    job = jobs
                        .jobs
                        .get_mut(&id)
                        .ok_or_else(|| Error::other("expired job"))?;
                    job.update()?;
                    if job.status.is_some() {
                        return Ok(job.summary(id));
                    }
                    if start.elapsed() > Duration::from_secs(1) {
                        return Err(Error::other("session termination pending"));
                    }
                }
            }
            _ => return Err(Error::other("unsupported process tool")),
        }
    }
    let mut summary = job.summary(id);
    if matches!(
        name,
        "sys.proc.inspect" | "sys.proc.resources" | "sys.proc.wait_model"
    ) {
        summary["pid"] = json!(job.pid());
    }
    if let Some(us) = elapsed {
        summary["transition_us"] = json!(us);
    }
    Ok(summary)
}
