// Exercise the Darwin file staging boundary independently of the timing gate.
import assert from "node:assert/strict";
import {execFileSync,spawnSync} from "node:child_process";
import {mkdtempSync,readFileSync,readlinkSync,rmSync,statSync,symlinkSync,writeFileSync} from "node:fs";
import {resolve} from "node:path";

for (const VMM_COPY of ["0","1"]) {
  const dir=mkdtempSync("build/stage-");
  try {
    const src={
      BONSAI_HVF:process.env.BONSAI_HVF || "build/direct-hvf",
      KERNEL:process.env.KERNEL || "build/ram-kernel",
      ROOTFS_IMAGE:process.env.ROOTFS_IMAGE || "build/rootfs.squashfs",
    };
    const env={PATH:process.env.PATH,BONSAI_TRUSTED_FIXTURE:process.env.BONSAI_TRUSTED_FIXTURE,ACCEL:"hvf",BONSAI_BOOT_TRACE:"1",VMM_COPY};
    for (const [key,path] of Object.entries(src)) {
      env["BONSAI_SOURCE_"+key]=resolve(path);
      env[key]=dir+"/"+key;
    }
    const run=()=>spawnSync("build/bench",[],{env,encoding:"utf8",timeout:15000});
    const boot=run();
    assert.equal(boot.status,0,boot.stderr);
    assert.match(boot.stdout,/AGENTOS_PROBE_OK/);
    assert.match(boot.stderr,/staged=3 stage_ms=/);
    assert.match(boot.stderr,/hvf_entry_ns=\d+ hvf_cpu_ns=\d+/);
    execFileSync("/usr/bin/codesign",["--verify","--strict",env.BONSAI_HVF]);
    for (const [key,path] of Object.entries(src)) {
      assert.notEqual(statSync(path).ino,statSync(env[key]).ino);
      assert.equal(statSync(path).mode,statSync(env[key]).mode);
      assert(readFileSync(path).equals(readFileSync(env[key])));
    }
    const sentinel=dir+"/existing";
    writeFileSync(sentinel,"untouched");
    symlinkSync(resolve(sentinel),dir+"/link");
    for (const target of [sentinel,dir+"/link"]) {
      env.BONSAI_HVF=target;
      const failure=run();
      assert.equal(failure.status,1);
      // Darwin CLONE_FORCE can turn a failed clone into ENOTSUP.
      assert.match(failure.stderr,/os error (17|45)\)/);
      assert.doesNotMatch(failure.stderr,/staged=/);
      assert.equal(readlinkSync(dir+"/link"),resolve(sentinel));
      assert.equal(readFileSync(sentinel,"utf8"),"untouched");
    }
    env.BONSAI_SOURCE_BONSAI_HVF=dir+"/link";
    assert.match(run().stderr,/expected a regular install source/);

    // A successful advisory read must never stand in for image validation.
    delete env.BONSAI_SOURCE_BONSAI_HVF;
    delete env.BONSAI_SOURCE_KERNEL;
    env.BONSAI_HVF=dir+"/BONSAI_HVF";
    env.BONSAI_SOURCE_ROOTFS_IMAGE=dir+"/invalid";
    env.ROOTFS_IMAGE=dir+"/new-root";
    writeFileSync(env.BONSAI_SOURCE_ROOTFS_IMAGE,"invalid");
    const corrupt=run();
    assert.equal(corrupt.status,1);
    assert.match(corrupt.stderr,/staged=1 .*\n[\s\S]*invalid root/);
    assert.doesNotMatch(corrupt.stdout,/AGENTOS_MCP_READY|agentos# /);
  } finally {
    rmSync(dir,{recursive:true,force:true});
  }
}
console.log("BONSAI_STAGE_OK");
