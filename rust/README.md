# Chat On Steroids — Rust + Tauri rebuild

End-to-end Rust rebuild of Chat On Steroids (upstream `main` is the
Electron + TypeScript original, kept untouched as the reference).
This branch: `rust-tauri`.

## Layout

- `crates/cos-core` — pure Rust core: capability sandbox (approved
  folders, canonical-path enforcement), project/chat store with JSON
  persistence, Goal/Loop state machine, Compact & Resume snapshots.
- `crates/cos-mcp` — MCP server (JSON-RPC 2.0) whose tools are all
  gated by the cos-core sandbox. Wave 1: `fs_read`, `fs_write`,
  `fs_list`.
- `src-tauri` — Tauri 2 shell. Thin commands over cos-core; no
  business logic in the shell.
- `ui` — Vite-less static frontend for Wave 0/1 (plain HTML/CSS/JS
  talking to Tauri commands), replaced by the full UI in Wave 3.

## Rules

- **No local builds.** Verification is GitHub Actions CI only
  (`.github/workflows/rust-tauri-ci.yml`): fmt, clippy `-D warnings`,
  tests, workspace build, on every push to this branch.
- Upstream semantics are law: approvals are never remotely
  allow-able, context folders never widen access, Goal/Compact
  organise work but grant no extra quota.

## Parity waves

See the goal workspace parity matrix: Wave 0 scaffold + CI,
Wave 1 core + MCP fs tools (this push), Wave 2 shell/git/checkpoint
tools, Wave 3 full UI, Wave 4 workers/Goal/Compact runners,
Wave 5 extension bridge + notifications, Wave 6 computer control,
plugins, packaging and release.
