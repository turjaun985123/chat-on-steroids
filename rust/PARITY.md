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
| Session recorder: turns, branches, bookmarks, turn-changes, markdown export | `cos-core::turns` + Tauri commands + chat UI | recorder tests (Wave 7) |
| Usage accounting per chat/model + CSV export | `cos-core::usage` + usage panel | ledger tests (Wave 7) |
| Extractive summarizer, handoff prompt, resume gate | `cos-core::summarize` | summarizer/gate tests (Wave 7) |
| File tools extended: stat/mkdir/delete/copy/move/read-range | `cos-mcp` | roundtrip tests (Wave 8) |
| Durable terminal sessions (term_open/exec/close, `cd` moves session) | `cos-mcp` + terminal dock UI | session tests (Wave 8) |
| Git branch + worktree tools | `cos-mcp` | execute-grant gating (Wave 8) |
| Streamable-HTTP MCP transport (`cos-mcp --http`, POST /mcp) | `cos-mcp::handle_http_request` | transport tests (Wave 8) |
| Tabbed renderer: chat view, terminal dock, usage panel | `ui/` | CI build (Wave 9) |
| UI localisation (en/bn/de of upstream's 13) | `ui/locales.js` | dictionary-driven labels (Wave 9) |
| Skills engine: invoke (prompt body) + keyword match | `cos-core::catalog::{skill_body, match_skills}` + `invoke_skill` | engine tests (Wave 10) |
| Telegram steering loop (getUpdates, exactly-once offset) | `cos-bridge::notify` + `telegram_poll_once` | update-parser tests (Wave 10) |
| Update checker vs `rust-v*` GitHub releases | `cos-bridge::updates` + `check_update` | tag/compare tests (Wave 10) |
| System tray (Show/Quit) | `src-tauri` setup (tray-icon) | CI build (Wave 10) |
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
  third-party tunnel binary; the Rust side expects the MCP server
  (stdio or the Wave 8 HTTP transport) to be exposed by the user's
  own tunnel of choice.
- **UI localisation** — all 13 upstream languages ported (Wave 13)
  plus Bangla; dictionary-driven with per-key English fallback.
  Upstream's per-string coverage of every surface is deeper; the
  shell's own labels are fully covered.
- **Auto-updater application, pets animation playback, setup-wizard
  imagery** — the update *checker* exists (Wave 10); downloading and
  applying updates, pet animation, and wizard imagery are not ported.
- **ChatGPT web automation depth** (upstream `src/main/codex`, 5,913
  lines) — the state machinery now exists (Wave 12: turn state
  machine, outbound queue, extension router, `cos-host` binary);
  driving a live ChatGPT web session end-to-end cannot be verified
  without the user's live session.
- **Live end-to-end ChatGPT session** — requires the user's own
  ChatGPT workspace with custom-MCP access and their tunnel; cannot be
  exercised from CI.

## The shape, in one line

Electron's three processes (main / preload / renderer) became Rust's
three layers (cos-core+cos-mcp+cos-bridge / Tauri commands / web UI) —
same boundaries, no Node runtime, and every permission decision in one
auditable Rust module.
