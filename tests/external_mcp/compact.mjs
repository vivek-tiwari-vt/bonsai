// Drive the desktop from the compact map alone. Measure the actual SDK payload.
import assert from "node:assert/strict";
import { setTimeout as wait } from "node:timers/promises";
import { encode } from "gpt-tokenizer/encoding/o200k_base";
import { guest } from "./guest.mjs";

const { client, transport, call } = guest({
  GUEST_RAM:"768M", DESKTOP_IMAGE:"build/desktop.squashfs",
});
const tree = (widgets = false) => call("sys.ui.get_tree", {compact:true, widgets});
const act = (node_id, action, value) => call("sys.ui.act", {node_id, action, value});
const tokens = obj => encode(JSON.stringify(obj)).length;

try {
  await client.connect(transport, {timeout:15000});
  await call("sys.mode.set", {mode:"headful", backend:"virtual"});
  await wait(1000);
  const task = "Fix the total price for 3 items at 14 credits each and run the receipt tests";
  await act("search", "set_text", task);
  await act("search", "submit");
  await act("result", "set_text", "Total 42 credits");
  const full = await call("sys.ui.get_tree");
  const compact = await tree();
  assert.equal(compact.i.search, task);
  assert.equal(compact.l.result, "Total 42 credits");
  assert.deepEqual(compact.t, [full.task_request.id]);
  assert(compact.s.some(id => compact.w[id] === "Bonsai"));
  assert(tokens(compact) < 140 && tokens(compact) < tokens(full));
  await act("clear", "click");
  const catalog = await tree();
  assert.deepEqual(catalog.t, [full.task_request.id, task]);
  const editor = Object.keys(catalog.b).find(id => catalog.b[id] === "Editor");
  assert(editor);
  await act(editor, "click");
  let field;
  for (let i=0; i<50 && !field; i++) {
    await wait(100);
    field = Object.keys((await tree(true)).i).find(id => id.startsWith("atspi-"));
  }
  assert(field, "Missing focused GTK text field");
  await act(field, "set_text", "Bonsai\nGTK");
  assert.equal((await tree(true)).i[field], "Bonsai\nGTK");
  assert.equal((await tree()).i[field], undefined);
  console.log(JSON.stringify({fullTokens:tokens(full), compactTokens:tokens(compact), editorReadback:true}));
  await call("sys.mode.set", {mode:"headless"});
} finally {
  await client.close();
}
