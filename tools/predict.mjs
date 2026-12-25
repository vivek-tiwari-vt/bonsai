// One predictor per trusted VM/image. Only retain program names, never arguments or output.
const programPath = /^\/(?:usr\/)?bin\/[A-Za-z0-9_][A-Za-z0-9_.+-]{0,127}$/;
const libraryPath = /^\/(?:usr\/)?lib\/(?:[A-Za-z0-9_][A-Za-z0-9_.+-]*\/){0,6}[A-Za-z0-9_][A-Za-z0-9_.+-]*$/;
const warm = `for input do
  file=$(/bin/readlink -f "$input")
  case "$file" in /bin/*|/usr/bin/*|/lib/*|/usr/lib/*) ;; *) exit 1;; esac
  test -f "$file"
  /bin/head -c 1048576 "$file" >/dev/null
done`;

/** Learn successful transitions and preload approved read-only files during idle time. */
export function predictor(call, manifest) {
  const approved = new Map();
  for (const [program,libs] of Object.entries(manifest)) {
    if (approved.size >= 32 || !programPath.test(program) ||
        !Array.isArray(libs) || libs.length > 7 ||
        !libs.every(p => typeof p === "string" && p.length <= 256 && libraryPath.test(p))) {
      throw Error("Invalid prefetch manifest");
    }
    approved.set(program,[program,...libs]);
  }
  const history = [];
  let last, pending;
  return {
    async run(args) {
      const program = args.program;
      const previous = last;
      last = pending = undefined;
      const job = await call("sys.proc.run",args);
      const next = job.exit_code === 0 && approved.has(program) ? program : undefined;
      if (previous && next) {
        history.push([previous,next]);
        if (history.length > 64) history.shift();
      }
      last = next;
      return job;
    },
    async prefetch() {
      if (!last || pending) return null;
      let total = 0;
      const counts = new Map();
      for (const [from,to] of history) if (from === last) {
        total++;
        counts.set(to,(counts.get(to) || 0)+1);
      }
      for (const [program,hits] of counts) {
        if (hits < 2 || hits*4 < total*3) continue;
        pending = program;
        // No workspace tools, egress or execution of the predicted binary.
        const job = await call("sys.proc.run",{program:"/bin/sh",
          args:["-ec",warm,"preload",...approved.get(program)],
          cpu_millicores:250,cpu_weight:1,memory_limit_bytes:16*1024*1024,
          pids_limit:8,wall_ms:2000});
        if (job.running) await call("sys.proc.stop",{id:job.id});
        if (job.exit_code !== 0) throw Error("Prefetch failed");
        return {program,hits,total,files:approved.get(program).length};
      }
      return null;
    },
  };
}
