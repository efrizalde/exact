<!-- Published on exact.expo.dev. Keep contributor notes, LLPs, and checklists in README.md or issues/. -->

# Retrying game inputs

To retry a refused input, give the send a string ID such as `sendGameMessage("world", "edit", patch, revision.toString())`. Keep the value in app state. The canvas’s `message=` action receives these JSON messages for tagged sends.

- `{"type":"inputBlocked","topic":"edit","requestId":"3","limit":"messages"}` identifies a send that would exceed 64 outstanding messages. The limit is `"bytes"` when the outstanding payloads would exceed 65,536 bytes.
- `{"type":"inputReady"}` arrives once when the worker frees space. Retry the values you retained. A large send can still block again. A closed canvas cannot wake its replacement.
- `{"type":"inputRefused","topic":"edit","requestId":"3"}` accompanies a non-capacity error. Check the canvas error before sending a corrected value.

The host never replays messages automatically. A preview can retain just the newest revision per file. A command log can keep each refused command in order. Three-argument sends keep the ordinary canvas error path.

## Waiting for acceptance

Set `"input_outcomes": true` on a surface in `app.json`, for example
`{"web_worlds":{"world":{"dir":"preview","input_outcomes":true}}}`.
Give each attempt a distinct fourth argument. While the mount stays live, each
tagged send produces one of `inputAccepted`, `inputBlocked` or `inputRefused`.
A mounted canvas still waiting for its handle reports `inputRefused` and the
usual world status. With no canvas, only the world status is available.
Closing or replacing the canvas drops outstanding notifications.

For example, on `{"type":"inputAccepted","topic":"edit","requestId":"3"}`,
remove row 3 from your queue and send the next row. On `inputBlocked`, retain
the row and retry it after `inputReady` with a fresh ID. On `inputRefused`,
check readiness or correct the input before retrying.

The generated embed resolves `send` when the worker queues the input. A tick,
a rendered frame and free capacity can all come later. Custom mounts must
return a promise that resolves only on acceptance and rejects on refusal.
Returning synchronously signals immediate acceptance. Without the option,
successful sends stay silent.
