# Performance & memory — measured, not promised

The owner's bar for this rebuild: *super memory-efficient and fast*.
Everything below is either a measured artifact size or a hard cap in
code you can point at. No synthetic benchmark numbers are claimed;
desktop RSS/startup have not been measured on a GUI machine yet and
this file will say so until they are.

## Measured artifact sizes (release rust-v0.2.0, read back from GitHub)

| Artifact | Bytes | Note |
|---|---:|---|
| `Chat.On.Steroids_0.2.0_amd64.deb` | 3,690,068 | the native install |
| `Chat.On.Steroids_0.2.0_amd64.AppImage` | 87,255,544 | self-contained, includes the webview runtime stack |

For scale: the upstream Electron app ships a full Chromium +
Node runtime per install (its repo alone is ~135 MB before
packaging). The Rust shell uses the **system webview** — no bundled
Chromium, no Node — and the MCP server is a single static Rust
binary spawned on demand.

## Memory discipline in code (caps, all enforced)

| Path | Cap / behaviour |
|---|---|
| `shell_run` output | truncated at 64 KB, with timeout (default 30 s) |
| `fs_search` | streamed line-by-line (Wave 14); stops at 200 hits; never loads a whole file |
| `fs_read_range` | streamed skip/take over a buffered reader (Wave 14) |
| `fs_read` | the one whole-file read left, by design (callers ask for a file); prefer `fs_read_range` for large files |
| Native messaging | messages over 1 MB rejected at the framing layer |
| HTTP transport | request bodies over 2 MB rejected |
| Worker pool | concurrency capped (default 2); workers are scoped threads, joined, never detached |
| Turn logs / usage | plain JSON on disk, loaded once at startup; no database, no background indexer |
| Notifications | title-only by default (privacy setting), so payloads stay tiny |

## Where the remaining weight is

- The AppImage size is the webview runtime stack, not app code —
  the .deb (system webview) shows the app's true footprint.
- The UI is static HTML/CSS/JS with zero dependencies and no build
  step: nothing to bundle, nothing to hydrate.

## Not yet measured (honest)

- Cold-start time and idle RSS on a real desktop (needs a GUI
  machine; CI is headless). To be added here when measured on the
  owner's PC, next to the Electron app's numbers for the same
  machine — same-to-same or it doesn't count.
