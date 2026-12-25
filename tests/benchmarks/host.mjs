// Inventory the host once, before accepting boot requests. No guest is started.
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { arch, platform, totalmem } from "node:os";

const start = performance.now();
const machine = {arm64:"aarch64", x64:"x86_64"}[arch()];
if (!machine) throw Error("Unsupported architecture");
const qemu = process.env.QEMU || "qemu-system-" + machine;
const accel = process.env.ACCEL;
if (!["hvf", "kvm"].includes(accel)) throw Error("Select ACCEL=hvf or ACCEL=kvm");
const version = execFileSync(qemu, ["--version"], {encoding:"utf8"}).split("\n")[0];
const supported = execFileSync(qemu, ["-accel", "help"], {encoding:"utf8"});
if (!supported.split(/\s+/).includes(accel)) throw Error("Missing QEMU accelerator " + accel);
const sha256 = path => createHash("sha256").update(readFileSync(path)).digest("hex");
const kernel = sha256(process.env.KERNEL || "build/kernel");
const root = sha256(process.env.ROOTFS_IMAGE || "build/rootfs.squashfs");
console.log(JSON.stringify({machine, platform:platform(), hostBytes:totalmem(), version, accel,
  kernel, root, preparationMs:performance.now()-start}, null, 2));
