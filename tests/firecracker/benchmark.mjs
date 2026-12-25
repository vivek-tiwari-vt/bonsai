// Native Linux KVM only. Never report emulated measurements as hardware timings.
import {execFile, spawn} from "node:child_process";
import {EventEmitter, once} from "node:events";
import {
  accessSync, chmodSync, closeSync, constants, copyFileSync, mkdtempSync, openSync, writeSync,
  realpathSync, rmSync, statSync,
} from "node:fs";
import {promisify} from "node:util";
import {checkHost} from "./host.mjs";
import {fileURLToPath} from "node:url";

const control = promisify(execFile);
// Request independent copy-on-write files on supporting Linux filesystems.
// COPYFILE_FICLONE falls back to a full copy, including across mounts.
const copyFlags = constants.COPYFILE_EXCL | constants.COPYFILE_FICLONE;
const prompt = "agentos# ";
const ready = "AGENTOS_MCP_READY";

// The socket file appears at bind(), before listen(). Wait for the server's
// startup announcement to avoid issuing the first command to a bound-only
// socket under CPU contention. No sleeps or replays of controller requests.
async function attempt({firecracker, freezer, kernel, image, fresh, ramRoot}, dir, row, capture) {
  if (ramRoot) row.ramRoot = true;
  const restore = row.kind === "firecracker-restore";
  const name = row.kind + row.round + ".sock";
  const socket = dir + "/" + name;
  const state = dir + "/state", ram = dir + "/ram", root = dir + "/root";
  const events = new EventEmitter();
  const timeout = new AbortController();
  const stop = error => timeout.abort(error);
  const options = {signal:timeout.signal};
  const timer = setTimeout(() => stop(Error("VM timed out")), 30000);
  // Match the clone test's RDWR serial FIFO on Linux. One private input per
  // restore keeps late bytes from a stopped VM out of the next measurement.
  const fifo = restore && process.platform === "linux" ? socket + ".in" : null;
  let input;
  const send = line => {
    if (input === undefined) vm.stdin.write(line);
    else if (writeSync(input, line) !== Buffer.byteLength(line)) throw Error("Short serial write");
  };
  const start = performance.now();
  const elapsed = () => performance.now() - start;
  let vm, closed, output = "", diagnostic = "";
  const wait = async predicate => {
    while (!predicate()) await once(events,"change",options);
  };
  const run = (...args) => control(freezer, [socket, ...args], options);
  try {
    // Stage a fresh, read-only disk *within* each cold timer. A snapshot binds
    // the absolute root path, so only the last source's copy survives.
    if (!restore) {
      rmSync(root, {force:true});
      copyFileSync(image, root, copyFlags);
      chmodSync(root, 0o444);
      row.diskMs = elapsed();
      if (fresh) {
        const stage = (source, name, mode) => {
          const destination = dir + "/" + name;
          rmSync(destination, {force:true});
          copyFileSync(source, destination, copyFlags);
          chmodSync(destination, mode);
          return destination;
        };
        firecracker = stage(firecracker, "firecracker", 0o500);
        kernel = stage(kernel, "kernel", 0o400);
        row.stagedMs = elapsed();
      }
    }
    if (fifo) {
      await control("mkfifo", [fifo], options);
      input = openSync(fifo, "r+");
    }
    vm = spawn(firecracker, ["--api-sock", socket], {stdio:[input ?? "pipe", "pipe", "pipe"]});
    closed = new Promise(resolve => vm.once("close", code => {
      stop(Error("Firecracker exited: " + code));
      resolve();
    }));
    vm.on("error", stop);
    vm.stdin?.on("error", stop);
    vm.stderr.on("data", data => {
      diagnostic = (diagnostic + data).slice(-1024);
      events.emit("change");
    });
    vm.stdout.on("data", data => {
      output += data;
      if (!restore) {
        if (output.includes("AGENTOS_INIT_US=")) row.initMarkerMs ??= elapsed();
        if (output.includes(ready)) row.mcpMs ??= elapsed();
        if (output.includes(prompt)) row.shellMs ??= elapsed();
      }
      if (output.length > 65536) stop(Error("Excessive console output"));
      events.emit("change");
    });
    await wait(() => diagnostic.includes("API server started") || output.includes("API server started"));
    if (!statSync(socket).isSocket()) throw Error("Missing Firecracker API socket");
    row.apiMs = elapsed();
    if (restore) {
      await run("restore", state, ram);
      row.loadedMs = elapsed();
      // A 204 only acknowledges the API call. Confirm the restored UART and
      // shell are consuming input before sending the state verification.
      output = "";
      send('echo FC_"ACTIVE"\n');
      await wait(() => output.includes("FC_ACTIVE") && output.includes(prompt));
      row.promptMs = elapsed();
      output = "";
      send('test "$claim" = retained && test "$(cat /workspace/probe)" = seed && ' +
        'test "$(agentd run id -u)" = 1000 && echo FC_"RESTORED"\n');
      await wait(() => output.includes("FC_RESTORED"));
      row.commandMs = elapsed();
      row.ok = true;
    } else {
      await run(ramRoot ? "start-ram" : "start", kernel, root);
      // Record the host command completion separately from the guest markers.
      // Under load the console may be serviced before the command exits.
      row.startAckMs = elapsed();
      await wait(() => output.includes(prompt));
      if (!row.mcpMs || output.indexOf(ready) > output.indexOf(prompt)) throw Error("Missing MCP readiness");
      row.ok = row.shellMs < 100;
      output = "";
      send('test -S /run/agentos/mcp.sock && test "$(agentd run id -u)" = 1000 && ' +
        'claim=retained && echo seed > /workspace/probe && echo FC_"SEEDED"\n');
      await wait(() => output.includes("FC_SEEDED") && output.includes(prompt));
      row.commandMs = elapsed();
    }
    if (ramRoot) {
      // Verify RAM disk 0 (major 1, minor 0) and a private job after the same timed command.
      output = "";
      send("grep -q ' 1:0 / / ro[ ,].* - squashfs ' /proc/self/mountinfo && " +
        "AGENT_PIDS=12 agentd run /bin/sh -ec 'test $$ = 1; test \"$(id -u)\" = 1000; " +
        "test \"$(cat /sys/fs/cgroup$(cut -d: -f3 /proc/self/cgroup)/pids.max)\" = 12' " +
        '&& echo FC_"RAM_OK" || echo FC_"RAM_FAIL"\n');
      await wait(() => output.includes("FC_RAM_FAIL") || output.includes("FC_RAM_OK") && output.endsWith(prompt));
      if (output.includes("FC_RAM_FAIL")) throw Error("RAM root or isolation check failed");
      row.ramRootVerified = true;
    }
    if (capture) {
      const before = performance.now();
      await run("full", state, ram);
      row.snapshotMs = performance.now() - before;
      row.memoryBytes = statSync(ram).size;
      if (row.memoryBytes !== 128 * 1024 * 1024 || !statSync(state).size) throw Error("Bad snapshot size");
    }
  } catch (e) {
    row.ok = false;
    row.error = (timeout.signal.reason ?? e).message.slice(0,512);
    // Retain boot diagnostics from the disposable test guest for early failures.
    if (diagnostic || output) row.diagnostic = (diagnostic + output).slice(-1024);
    return false;
  } finally {
    clearTimeout(timer);
    vm?.kill("SIGKILL");
    await closed;
    if (input !== undefined) closeSync(input);
  }
  return true;
}

export async function benchmark(config, emit) {
  const {boots, restores} = config;
  if (![boots,restores].every(n => Number.isInteger(n) && n >= 1 && n <= 10000)) {
    throw Error("Expected 1–10000 boot and restore attempts");
  }
  const dir = realpathSync(mkdtempSync("/tmp/bonsai-kvm-"));
  try {
    let captured = false;
    for (let round = 1; round <= boots; round++) {
      const row = {kind:"firecracker-cold", round};
      if (config.fresh) row.freshInstall = true;
      captured = await attempt(config, dir, row, round === boots);
      emit(row);
    }
    if (!captured) throw Error("Final source snapshot unavailable, restore series blocked");
    for (let round = 1; round <= restores; round++) {
      const row = {kind:"firecracker-restore", round};
      await attempt(config, dir, row, false);
      emit(row);
    }
  } finally {
    rmSync(dir,{recursive:true,force:true});
  }
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  checkHost();
  accessSync("/dev/kvm", constants.R_OK | constants.W_OK);
  const env = process.env;
  if (env.FRESH_INSTALL !== undefined &&
      (env.FRESH_INSTALL !== "1" || !env.FIRECRACKER?.startsWith("/"))) {
    throw Error("Use FRESH_INSTALL=1 with an absolute FIRECRACKER path");
  }
  await benchmark({
    fresh:env.FRESH_INSTALL === "1",
    ramRoot:env.FC_RAM_ROOT === "1",
    firecracker:env.FIRECRACKER || "firecracker",
    freezer:env.VM_FREEZER || "build/host-target/release/vm-freezer",
    kernel:realpathSync(env.KERNEL || (process.arch === "x64" ? "build/vmlinux" : "build/kernel")),
    image:realpathSync(env.ROOTFS_IMAGE || "build/rootfs.squashfs"),
    boots:Number(env.BOOT_RUNS ?? 100), restores:Number(env.RESTORE_RUNS ?? 20),
  }, row => {
    if (!row.ok) process.exitCode = 1;
    console.log(JSON.stringify(row));
    if (row.error) throw Error("Guest verification failed, stopping series");
  });
}
