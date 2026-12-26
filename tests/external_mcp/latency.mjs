// All host times use a monotonic clock. Keep the raw samples, including slow starts.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { readFileSync, statSync } from "node:fs";
import { guest } from "./guest.mjs";

const samples = Number(process.env.SAMPLES || 30);
assert(Number.isSafeInteger(samples) && samples > 0);
const emit = data => console.log(JSON.stringify(data));
const now = () => performance.now();
const cpus = "1";
const ram = "128M";

async function boot(kind, round) {
  const image = "build/" + kind + ".squashfs";
  const bonsai = kind === "rootfs" || kind.startsWith("codec-");
  const env = { QEMU_ARCH:process.arch === "x64" ? "x86_64" : process.arch, ...process.env, ROOTFS_IMAGE:image, GUEST_RAM:ram, VCPUS:cpus,
    MAX_JOBS:"8", DESKTOP_IMAGE:"", MODELS_IMAGE:"", DEPS_SHA256:"", AUDIT_SOCKET:"", EGRESS_SOCKET:"", MCP_SOCKET:"" };
  const start = now();
  // Use the same qemu.sh-generated vector for every image in this comparison.
  const fixed = process.platform === "darwin" && ["arm64","aarch64"].includes(env.QEMU_ARCH)
    && env.QEMU?.includes("/qemu-small/") && env.ACCEL === "hvf"
    && (env.KERNEL || "build/kernel") === "build/kernel";
  const args = fixed
    ? readFileSync("tests/boot_bench/hvf.args","utf8").trimEnd().split("\n").map(a=>a.replace("@ROOT@",()=>image))
    : ["tests/boot_bench/qemu.sh"];
  if (fixed) {
    env.BONSAI_FOREGROUND = "1";
    if (env.BONSAI_TRUSTED_FIXTURE === "1") args[args.length-1] += " bonsai.trusted_fixture=1";
  }
  const vm = spawn(fixed ? env.QEMU : "/bin/sh", args, {env, stdio:["pipe","pipe","inherit"]});
  const exited = once(vm, "exit");
  try {
    const data = await new Promise((resolve,reject) => {
      let readyMs, commandMs, output = "";
      const timer = setTimeout(() => reject(Error(kind + " timeout " + output.slice(-500))), 15000);
      vm.once("exit", () => { clearTimeout(timer); reject(Error("Guest exited " + output.slice(-500))); });
      vm.stdout.on("data", chunk => {
        output = (output + chunk).slice(-4096);
        if (!readyMs && output.includes(bonsai ? "agentos# " : "BASELINE_READY")) {
          readyMs = now() - start;
          const program = bonsai ? "/sbin/agentd run /bin/true" : "/bin/true";
          vm.stdin.write(program + " && printf 'COMMAND_%s\\n' FINISHED && awk '/MemTotal:/{t=$2}/MemAvailable:/{print \"RAM_KIB=\" t-$2}' /proc/meminfo\n");
        }
        if (!commandMs && output.includes("COMMAND_FINISHED")) commandMs = now() - start;
        const match = output.match(/RAM_KIB=(\d+)\r?\n/);
        if (commandMs && match) {
          clearTimeout(timer);
          resolve({readyMs, commandMs, usedBytes:Number(match[1])*1024});
        }
      });
    });
    emit({kind, round, cpus, ram, imageBytes:statSync(image).size, ...data});
  } finally {
    vm.kill();
    await exited;
  }
}

const developer = {GUEST_RAM:"256M",VCPUS:cpus,ROOTFS_IMAGE:"build/developer.squashfs"};
const commands = {
  true: {program:"/bin/true"},
  python: {program:"/usr/bin/python3", args:["-c","pass"]},
  node: {program:"/usr/bin/node", args:["-e",""]},
};
async function mcp(round, warm) {
  const {client,transport,call} = guest(developer);
  async function run(args) {
    const job = await call("sys.proc.run", args);
    assert.equal(job.exit_code, 0, job.stderr);
    return job.stdout;
  }
  try {
    const start = now();
    await client.connect(transport, {timeout:15000});
    const connectedMs = now() - start;
    if (!warm) {
      await run(commands.python);
      emit({kind:"developer",round,cpus,ram:developer.GUEST_RAM,connectedMs,pythonMs:now()-start});
      return;
    }
    const versions = await run({program:"/bin/bash",args:["-ec",
      "python3 --version; node --version; git --version; git init -q; echo hello > greeting; git add greeting; git diff --cached --quiet || test $? = 1"]});
    emit({kind:"toolchain",versions:versions.trim().split("\n")});
    for (const [name,args] of Object.entries(commands)) {
      for (let i=1; i<=samples; i++) {
        const before = now();
        await run(args);
        emit({kind:"warm",name,round:i,commandMs:now()-before});
      }
    }
  } finally {
    await client.close();
  }
}

const groups = (process.env.GROUPS_TO_RUN || "boot,cold,warm").split(",");
if (groups.includes("boot") || groups.includes("compression")) {
  const images = groups.includes("compression")
    ? ["raw","gzip","lz4","lz4hc","lz4hc64"].map(name => "codec-"+name)
    : ["busybox","alpine","rootfs"];
  for (let i=1; i<=samples; i++) {
    for (const kind of images) await boot(kind,i);
    images.push(images.shift());
  }
}
if (groups.includes("cold")) for (let i=1; i<=samples; i++) await mcp(i, false);
if (groups.includes("warm")) await mcp(1, true);
