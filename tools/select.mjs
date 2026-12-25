// The host owns the checks. Candidate data is never evaluated on the host.
import {setTimeout as delay} from "node:timers/promises";

function proposal(files, allowed) {
  if (!files || typeof files !== "object" || Array.isArray(files)) return null;
  const paths = Object.keys(files);
  if (!paths.length || paths.length > 64 || paths.some(path => !allowed.has(path))) return null;
  const contents = Object.values(files);
  if (contents.some(s => typeof s !== "string" || !s.isWellFormed() ||
      s.includes("\0") || Buffer.byteLength(s) > 32768)) return null;
  const payload = {paths, contents};
  return Buffer.byteLength(JSON.stringify(payload)) <= 60 * 1024 ? payload : null;
}

async function check(call, branch, payload, test, timeoutMs) {
  if (payload) await call("sys.fs.transfer", {branch, ...payload});
  const start = performance.now();
  let job = await call("sys.proc.spawn", {
    branch, program:test.program, args:test.args ?? [], idle_ms:60000,
  });
  const id = {id:job.id};
  while (job.running && performance.now() - start < timeoutMs) {
    await delay(10);
    job = await call("sys.proc.inspect", id);
  }
  const timedOut = performance.now() - start >= timeoutMs;
  if (job.running) await call("sys.proc.stop", id);
  return {exit:job.exit_code, timedOut,
    passed:!timedOut && job.exit_code === 0 && job.stdout === test.stdout};
}

/**
 * Test up to eight proposals from the same checkpoint. Use an exclusive MCP
 * operator session and a trusted host plan. Only the winning text edits persist.
 */
export async function select(call, {label, allowed, tests, timeoutMs=30000, requireRegression=false}, candidates) {
  if (!Array.isArray(candidates) || !candidates.length || candidates.length > 8 ||
      typeof requireRegression !== "boolean" ||
      !Number.isInteger(timeoutMs) || timeoutMs < 1 || timeoutMs > 30000 ||
      !Array.isArray(allowed) || !allowed.length || allowed.some(path =>
        typeof path !== "string" || path.split("/").some(p => !/^[A-Za-z0-9_][A-Za-z0-9_.-]*$/.test(p))) ||
      !Array.isArray(tests) || !tests.length || tests.length > 32 ||
      tests.some(t => !/^\/(usr\/)?bin\/[A-Za-z0-9_.+-]+$/.test(t.program) ||
        typeof t.stdout !== "string" || Buffer.byteLength(t.stdout) >= 8192 ||
        (t.args !== undefined && (!Array.isArray(t.args) || !t.args.every(arg => typeof arg === "string"))))) {
    throw Error("Invalid selection plan or candidate count");
  }
  const paths = new Set(allowed);
  const edits = candidates.map(files => proposal(files, paths));
  const results = edits.map((edit, index) => ({index, accepted:!!edit, checks:[]}));
  let eligible = results.filter(r => r.accepted);
  if (!eligible.length) return {winner:null, results};
  const {snapshot} = await call("sys.state.checkpoint", {label});
  const receipt = {snapshot, winner:null, results};
  if (requireRegression) {
    // A fix must change the outcome of a check that fails twice on clean copies.
    receipt.baseline = [];
    for (const test of tests) {
      const attempts = [];
      receipt.baseline.push(attempts);
      for (let i = 0; i < 2; i++) {
        const {branches:[branch]} = await call("sys.state.branch", {snapshot, count:1});
        try {
          attempts.push(await check(call, branch, null, test, timeoutMs));
        } finally {
          await call("sys.state.discard", {branch});
        }
        if (attempts.at(-1).timedOut) return {...receipt, reason:"baseline-timeout"};
        if (attempts.at(-1).passed) break;
      }
      if (!attempts[0].passed) {
        if (attempts[1].passed || attempts[0].exit !== attempts[1].exit)
          return {...receipt, reason:"unstable-baseline"};
        break;
      }
    }
    if (receipt.baseline.every(([first]) => first.passed))
      return {...receipt, reason:"already-passing"};
  }
  for (const test of tests) {
    // Start clean for every test. One candidate cannot seed the next test's output.
    const {branches} = await call("sys.state.branch", {snapshot, count:eligible.length});
    try {
      const settled = await Promise.allSettled(eligible.map((r,i) =>
        check(call, branches[i], edits[r.index], test, timeoutMs)));
      for (const [i, outcome] of settled.entries()) {
        if (outcome.status === "rejected") throw outcome.reason;
        eligible[i].checks.push(outcome.value);
      }
    } finally {
      // Metadata mutation needs the exclusive workspace lease.
      for (const branch of branches) await call("sys.state.discard", {branch});
    }
    eligible = eligible.filter(r => r.checks.at(-1).passed);
    if (!eligible.length) return receipt;
  }
  const winner = eligible[0].index;
  const {branches:[branch]} = await call("sys.state.branch", {snapshot, count:1});
  try {
    await call("sys.fs.transfer", {branch, ...edits[winner]});
  } catch (error) {
    await call("sys.state.discard", {branch});
    throw error;
  }
  // Don't retry or discard after a commit error. Publication may have succeeded.
  await call("sys.state.commit", {branch});
  return {...receipt, winner};
}
