// Check the Linux layer that actually opens /dev/kvm, separately from the guest.
import {spawnSync} from "node:child_process";
import {accessSync,constants,readdirSync,readFileSync,statSync} from "node:fs";
import {release} from "node:os";
import {fileURLToPath} from "node:url";

export function requireMitigations(cpu, states, dedicated=false, layer="host") {
  if (!["x64","arm64"].includes(cpu)) throw Error("Unsupported CPU architecture");
  const required = ["spectre_v1","spectre_v2","spec_store_bypass"];
  if (cpu==="x64") required.push("retbleed");
  if (dedicated) {
    required.push("meltdown");
    if (cpu==="x64") required.push("gather_data_sampling","indirect_target_selection","itlb_multihit",
      "l1tf","mds","mmio_stale_data","reg_file_data_sampling","spec_rstack_overflow","srbds",
      "tsa","tsx_async_abort","vmscape");
  }
  for (const name of required) {
    if (!Object.hasOwn(states,name)) throw Error("Missing CPU report for "+name);
  }
  for (const [name,value] of Object.entries(states)) {
    // A mitigation can still report an exposed SMT sibling in the suffix.
    if (typeof value!=="string" || !/^(Not affected|Mitigation: \w[ -~]*)$/.test(value) ||
        /vulnerable|\bbut not BHB\b/i.test(value) ||
        (dedicated && /\b(unknown|unavailable|none|unmitigated|not mitigated)\b/i.test(value))) {
      throw Error("Unsafe or indeterminate "+layer+" CPU state for "+name+" ("+value+")");
    }
  }
}

export function checkGuest(log,cpu="x64",dedicated=false) {
  if (/BONSAI_(TRUSTED_FIXTURE|CPU_REJECTED)/.test(log)) {
    throw Error("Fixture or rejected guest cannot qualify");
  }
  const states=Object.create(null);
  // A nested serial console can add a second CR before each LF.
  for (const line of log.split(/\r{0,2}\n/)) {
    if (!/^\s*GUEST_CPU\b/.test(line)) continue;
    const row=/^GUEST_CPU ([a-z0-9_]+) (.+)$/.exec(line);
    if (!row || Object.hasOwn(states,row[1])) throw Error("Malformed or duplicate guest CPU report");
    states[row[1]]=row[2];
  }
  requireMitigations(cpu,states,dedicated,"guest");
}

function detect(option) {
  const {status,stdout,stderr,error,signal}=spawnSync("systemd-detect-virt",[option],{
    encoding:"utf8",timeout:5000,env:{PATH:"/usr/bin:/bin",LC_ALL:"C"}
  });
  if (error || signal) throw Error("Cannot run systemd-detect-virt "+option);
  return {status,stdout,stderr};
}

// Keep only the evidence needed to replay the check, never CPU serial numbers.
export function cpuEvidence(cpu,cpuinfo) {
  const processors=cpuinfo.split(/^processor[ \t]*:[ \t]*\d+$/m).slice(1);
  const features=cpu==="x64" ? /^flags\s*:.*\b(vmx|svm)\b/m : /^Features\s*:[ \t]*\w/m;
  return {processors:processors.length,features:processors.filter(row=>features.test(row)).length,
    hypervisor:/\bhypervisor\b/i.test(cpuinfo)};
}

export function requireDedicated(cpu,evidence) {
  for (const kind of ["vm","container"]) {
    const result=evidence?.[kind];
    if (result?.status!==1 || result.stdout!=="none\n" || result.stderr!=="") {
      throw Error("Dedicated KVM requires a negative systemd-detect-virt --"+kind+" result");
    }
  }
  if (!Number.isSafeInteger(evidence.processors) || evidence.processors<1 ||
      evidence.features!==evidence.processors || evidence.hypervisor!==false) {
    throw Error("Missing or virtualized dedicated CPU evidence");
  }
  if (evidence.smt!=="0" && !(cpu==="arm64" && evidence.smt==="absent")) {
    throw Error("Dedicated KVM requires inactive SMT");
  }
  if (evidence.ksm!=="absent" && (evidence.ksm?.run!=="0" || evidence.ksm.pagesShared!=="0")) {
    throw Error("Dedicated KVM requires inactive KSM with no merged pages");
  }
}

export function checkHost(dedicated=false) {
  if (process.env.BONSAI_TRUSTED_FIXTURE==="1") throw Error("Fixture mode cannot qualify KVM");
  if (process.platform!=="linux" || !["x64","arm64"].includes(process.arch) ||
      !statSync("/dev/kvm",{throwIfNoEntry:false})?.isCharacterDevice()) {
    throw Error("Expected a Linux ARM64 or x86_64 host with /dev/kvm");
  }
  const path="/sys/devices/system/cpu/vulnerabilities/";
  const states=Object.fromEntries(readdirSync(path).sort().map(name=>
    [name,readFileSync(path+name,"utf8").trim()]));
  requireMitigations(process.arch,states,dedicated);
  const host={arch:process.arch,kernel:release(),mode:dedicated?"no-virtualization-detected":"hardware-kvm",states};
  if (dedicated) {
    accessSync("/dev/kvm",constants.R_OK|constants.W_OK);
    host.evidence={vm:detect("--vm"),container:detect("--container"),
      ...cpuEvidence(host.arch,readFileSync("/proc/cpuinfo","utf8"))};
    const cpu="/sys/devices/system/cpu/",mm="/sys/kernel/mm/";
    host.evidence.smt=readdirSync(cpu).includes("smt") ? readFileSync(cpu+"smt/active","utf8").trim() : "absent";
    host.evidence.ksm=readdirSync(mm).includes("ksm") ? {
      run:readFileSync(mm+"ksm/run","utf8").trim(),
      pagesShared:readFileSync(mm+"ksm/pages_shared","utf8").trim()
    } : "absent";
    requireDedicated(host.arch,host.evidence);
  }
  return host;
}

if (process.argv[1]===fileURLToPath(import.meta.url)) {
  const args=process.argv.slice(2);
  const dedicated=args[0]==="--dedicated";
  if (dedicated) args.shift();
  if (args.length===2 && args[0]==="--guest-log") {
    checkGuest(readFileSync(args[1],"utf8"),process.arch,dedicated);
    console.log("BONSAI_GUEST_CPU_OK");
  } else if (args.length) {
    throw Error("Usage: node tests/firecracker/host.mjs [--dedicated] [--guest-log PATH]");
  } else console.log(JSON.stringify(checkHost(dedicated)));
}
