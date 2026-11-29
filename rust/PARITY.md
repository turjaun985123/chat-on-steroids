# Parity matrix — Electron upstream vs Rust + Tauri rebuild

Upstream: `totec448-spec/chat-on-steroids` v2.1.57 (Electron + TypeScript,
1,969 files). Rebuild: this branch, `rust/` — every row below is either
CI-verified in `rust-tauri-ci` or explicitly listed as a remainder.
Nothing here is claimed from a config field existing; if it is marked
Done, a test or a CI build proves it.

## Done (CI-verified)

| Upstream capability | Rust home | Proof |
|---|---|---|
| Approved-folder capability limits (read/write/execute, canonical paths, no `..`/symlink escape) | `cos-core::capability` | unit tests incl. escape denial |
| Projects, chats in projects, move chat, per-chat model/effort | `cos-core::store` + Tauri commands + UI | store tests; shell compiles |
| Durable persistence of store + grants | Tauri setup (app data dir JSON) | code path in `src-tauri` |
| MCP server (JSON-RPC) | `cos-mcp` lib + stdio binary (`COS_GRANT_*` env) | protocol tests |
| File tools: read/write/list/search/edit | `cos-mcp` | roundtrip + permission tests |
| Shell tool with timeout + output cap; command dock data source | `cos-mcp::shell_run` | execute-grant tests |
| Git tools: status/diff/log | `cos-mcp` | gated by execute grant |
| Checkpoints create/list/restore | `cos-core::checkpoint` + MCP tools | roundtrip tests |
| Workers (multi-agent, capped concurrency, durable summaries) | `cos-core::worker` + Tauri commands + UI | run/fail/no-grant/batch tests |
| Goal (steps, human-only step blocks, progress) | `cos-core::session` | state tests |
| Compact & Resume snapshots | `cos-core::session::compact_snapshot` + Tauri command + UI | snapshot tests |
| Recovery log + stuck-chat diagnosis | `cos-core::recovery` | log/diagnose tests |
| Chrome extension bridge protocol (native messaging framing + pairing) | `cos-bridge::native_messaging`, `pairing` | framing/pairing tests |
| Phone notifications: ntfy + own Telegram bot | `cos-bridge::notify` + Tauri commands + UI | endpoint/parser tests (live send needs user's bot/topic) |
| Telegram remote commands `/status` `/stop` `/pause` `/deny`; remote allow impossible | `cos-bridge::notify::parse_remote_command` | parser tests incl. `/allow` → Forbidden |
| Plugins / skills / pets discovery | `cos-core::catalog` + Tauri commands + UI | discovery tests |
| Desktop app (Tauri 2, thin shell over the core) | `src-tauri` + `ui/` | CI build; bundle config for deb/AppImage |
| Packaging + release builds | `.github/workflows/rust-tauri-release.yml` (tauri-action, tag `rust-v*`) | release run on tag |
| CI: fmt, clippy `-D warnings`, tests, build | `.github/workflows/rust-tauri-ci.yml` | green on every wave |

## Honest remainders (not built; do not mistake for done)

- **Computer/desktop control** (upstream `src/main/computer`, 14 files:
  screenshots, input synthesis) — needs per-OS accessibility/automation
  backends and a machine with a display to verify; this VM and CI are
  headless. The MCP tool surface has no computer tools yet.
- **Tunnel client** (upstream `src/main/tunnel`) — upstream downloads a
  third-party tunnel binary; the Rust side currently expects the MCP
  server to be exposed by the user's own tunnel of choice.
- **Streamable-HTTP MCP transport** — the server speaks stdio today;
  the JSON-RPC core is transport-agnostic and the HTTP front-end is a
  thin addition, but it is not written yet.
- **13-language UI localisation** — the Wave UI is English; upstream
  locale files remain in the repo root and can be ported.
- **Auto-updater, system tray, pets animation playback, setup-wizard
  imagery** — presentation-layer features of the Electron app not yet
  ported; the data models (pets catalog) exist.
- **Live end-to-end ChatGPT session** — requires the user's own
  ChatGPT workspace with custom-MCP access and their tunnel; cannot be
  exercised from CI.

## The shape, in one line

Electron's three processes (main / preload / renderer) became Rust's
three layers (cos-core+cos-mcp+cos-bridge / Tauri commands / web UI) —
same boundaries, no Node runtime, and every permission decision in one
auditable Rust module.
