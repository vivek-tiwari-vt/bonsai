// Direct SDK transport for disposable headless guests. The fourth descriptor
// is a private duplex socket, inherited only by the QEMU process.
import {spawn} from "node:child_process";
import {PassThrough} from "node:stream";
import {fileURLToPath} from "node:url";

export function directTransport({ReadBuffer,serializeMessage},settings={},captureConsole=false) {
  const env={PATH:process.env.PATH,QEMU_ARCH:process.arch==="x64"?"x86_64":process.arch};
  for (const [key,value] of Object.entries(settings)) {
    if (!["PATH","QEMU","ACCEL","KERNEL","BONSAI_TRUSTED_FIXTURE","QEMU_ARCH","GUEST_RAM","VCPUS","MAX_JOBS","ROOTFS_IMAGE"].includes(key)) {
      throw Error("Unsupported direct guest option "+key);
    }
    env[key]=value;
  }
  const decoder=new ReadBuffer();
  const diagnostic=captureConsole ? new PassThrough() : undefined;
  let vm,socket,done,deadline,ready=false;
  const stop=()=>{
    ready=false;
    if(!vm?.pid || deadline || vm.exitCode!==null || vm.signalCode) return;
    // No persistent disks in this profile. Bound teardown on every failure.
    deadline=setTimeout(()=>vm.kill("SIGKILL"),1000);
    deadline.unref();
    vm.kill();
  };
  return {
    stderr:diagnostic,
    async start() {
      if (vm) throw Error("Transport already started");
      vm=spawn("/bin/sh",["tests/boot_bench/qemu.sh"],{
        cwd:fileURLToPath(new URL("../",import.meta.url)),
        env:{...env,MCP_SOCKET:"@fd3"},stdio:["ignore","pipe","inherit","pipe"],
      });
      process.once("exit",stop);
      done=new Promise(resolve=>vm.once("close",()=>{
        process.off("exit",stop);
        clearTimeout(deadline);
        ready=false;
        decoder.clear();
        resolve();
        this.onclose?.();
      }));
      const failed=err=>{stop();this.onerror?.(err)};
      vm.on("error",failed);
      socket=vm.stdio?.[3];
      if(!socket) throw Error("Could not start VM socket");
      socket.on("error",failed);
      socket.on("close",stop);
      socket.on("data",data=>{
        try {
          decoder.append(data);
          for (let msg;(msg=decoder.readMessage())!==null;) this.onmessage?.(msg);
        } catch(err) {failed(err)}
      });
      let tail="";
      await new Promise((resolve,reject)=>{
        const timer=setTimeout(()=>{stop();reject(Error("Guest startup timed out"))},15000);
        done.then(()=>{clearTimeout(timer);reject(Error("Guest closed before MCP readiness"))});
        const marker=chunk=>{
          tail+=chunk.toString();
          if(!deadline && tail.includes("BONSAI_BRIDGE_READY")){
            vm.stdout.off("data",marker);
            ready=true;
            clearTimeout(timer);
            resolve();
          }
          tail=tail.slice(-64);
        };
        vm.stdout.on("data",marker);
        if(diagnostic) vm.stdout.pipe(diagnostic);
      });
    },
    async send(message) {
      if(!ready || !socket?.writable) throw Error("Guest closed");
      const frame=serializeMessage(message);
      if(Buffer.byteLength(frame)>65536) throw Error("MCP request exceeds 64 KiB");
      await new Promise((resolve,reject)=>socket.write(frame,err=>err?reject(err):resolve()));
    },
    async close() {
      if(!vm) return;
      socket?.destroy();
      stop();
      await done;
    },
  };
}
