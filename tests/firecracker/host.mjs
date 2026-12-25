// Check the Linux layer that actually opens /dev/kvm, separately from the guest.
import {spawnSync} from "node:child_process";
import {readdirSync,readFileSync,statSync} from "node:fs";
import {release} from "node:os";
import {fileURLToPath} from "node:url";

export function requireMitigations(cpu, states, dedicated=false) {
  const required = ["spectre_v1","spectre_v2","spec_store_bypass"];
  if (cpu==="x64") required.push("retbleed");
  for (const name of required) {
    if (!Object.hasOwn(states,name)) throw Error("Missing CPU report for "+name);
  }
  for (const [name,value] of Object.entries(states)) {
    // A mitigation can still report an exposed SMT sibling in the suffix.
    if (!/^(Not affected$|Mitigation: \S)/.test(value) || /vulnerable/i.test(value) ||
        (dedicated && /unknown/i.test(value))) {
      throw Error("Unsafe or indeterminate host CPU state for "+name+" ("+value+")");
    }
  }
}

export function checkHost(dedicated=false) {
  if (process.platform!=="linux" || !["x64","arm64"].includes(process.arch) ||
      !statSync("/dev/kvm",{throwIfNoEntry:false})?.isCharacterDevice()) {
    throw Error("Expected a Linux ARM64 or x86_64 host with /dev/kvm");
  }
  const path="/sys/devices/system/cpu/vulnerabilities/";
  const states=Object.fromEntries(readdirSync(path).sort().map(name=>
    [name,readFileSync(path+name,"utf8").trim()]));
  requireMitigations(process.arch,states,dedicated);
  if (dedicated) {
    // Check both VM and container signals. This cannot establish tenancy.
    const detection=spawnSync("systemd-detect-virt",[],{encoding:"utf8"});
    if (detection.status!==1 || detection.stdout.trim()!=="none" ||
        /\bhypervisor\b/.test(readFileSync("/proc/cpuinfo","utf8"))) {
      throw Error("Dedicated KVM requires a non-virtualized host and systemd-detect-virt");
    }
  }
  return {arch:process.arch,kernel:release(),mode:dedicated?"no-virtualization-detected":"hardware-kvm",states};
}

if (process.argv[1]===fileURLToPath(import.meta.url)) {
  const args=process.argv.slice(2);
  if (args.length && (args.length!==1 || args[0]!=="--dedicated")) {
    throw Error("Usage: node tests/firecracker/host.mjs [--dedicated]");
  }
  console.log(JSON.stringify(checkHost(args.length===1)));
}
