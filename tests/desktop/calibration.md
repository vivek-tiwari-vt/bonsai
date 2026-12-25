# Paired semantic payload calibration

Run `make ACCEL=hvf verify-calibration` on the ARM64 test host. The test
boots a new disposable guest, copies and attaches the read-only desktop
extension and starts nested Niri with a synthetic result. No host display,
workspace or egress broker is attached. The guest checks the PNG header and
end marker. The pixel data stays on guest tmpfs and disappears on detach.
The main desktop integration test continues to operate through MCP alone.

For an actual screenshot of the same synthetic guest, run
`make ACCEL=hvf desktop-preview`. This opt-in path exports the PNG over
the serial console to `build/bonsai-desktop.png`. See the
[captured desktop](../../docs/bonsai-desktop.png).

The script verifies that the full semantic tree did not change across
the screenshot and that the compact tree preserves the displayed control IDs,
associated labels or values and selected controls. It tokenizes both
serialized `structuredContent` payloads using o200k_base. Transport metadata,
the tool schema and any prompting instructions are excluded.

The comparison uses the [OpenAI image token formula](https://developers.openai.com/api/docs/guides/images-vision)
for GPT-4.1 at high detail. One image consumes an estimated 85 base tokens
plus 170 per 512-pixel tile after scaling. The 85% savings threshold applies
to the compact view of this synthetic screen only. Full trees preserve
additional context. Low-detail image costs, other model families and larger
or more complex UIs can change the result. No inference request is made,
so the image cost is an estimate and task accuracy remains unmeasured.
