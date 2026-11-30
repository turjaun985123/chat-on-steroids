# Measured parity audit — 2026-11-29 (line-counted, not estimated)

The owner challenged the rebuild's completeness ("near 1%"). This
audit counts lines in both trees. **The owner is right.**

## The totals

| Tree | Lines |
|---|---:|
| Upstream app code (`src/`, TS/TSX) | 143,575 |
| Upstream tests (`test/`, 543 files) | 218,003 |
| Upstream extension (`extension/`) | 52,263 |
| **Upstream total** | **413,841** |
| Rust rebuild (`rust/`, .rs) | 2,676 |
| Rust rebuild UI (html/js/css) | 342 |
| **Rebuild total** | **3,018** |

**Rebuild ÷ upstream app code = 2.1%. Rebuild ÷ whole upstream
codebase = 0.73% — i.e. near 1%, as the owner said.**
Test cases: upstream 8,831 `it/test` cases vs rebuild 40 → **0.45%**.

## Per-area depth

| Upstream area | Upstream lines | Rebuild | Depth |
|---|---:|---:|---:|
| `src/main/session` (chat lifecycle: continuation, handoff, recorder, resume-gate, summarize, turn-changes, usage, bookmarks, branch history, exports — 38 files) | 19,040 | 220 (`session.rs`) | ~1.2% |
| `src/main` loose files (telegram ×4, skills ×8, updates, tray, sound cues, toolchain, workspace terminal, turn rotation/notifications, setup profiles…) | 56,301 | fragments | ~1% |
| `src/main/mcp` (tools-core alone 2,603) | 8,309 | 554 (12 tools) | ~6.7% — deepest area |
| `src/main/codex` (ChatGPT web automation: send, model picker, turn tracking) | 5,913 | 0 | 0% |
| `src/main/computer` (screenshot/input, per-OS) | 4,640 | 0 | 0% |
| `src/main/cos-browser` | 2,173 | ~100 (framing only) | ~5% |
| `src/main/plugins` | 1,943 | catalog discovery only | ~8% |
| `src/main/tunnel` | 1,496 | 0 | 0% |
| `src/main/worktrees` | 1,356 | 0 | 0% |
| `src/main/remote` | 767 | parser only | ~10% |
| `src/main/checkpoints` | 580 | 165 | ~28% — closest to parity |
| `src/renderer` (340 files, incl. 12 locale files + setup imagery) | 31,513 | 342 | ~1.1% |
| `src/shared` | 8,682 | types re-modelled in core | ~3% |
| `extension/` | 52,263 | kept as-is (TS, talks to Rust bridge) | n/a |

## What the rebuild actually is

A working architectural skeleton with the core loop at demo depth:
sandbox, 12 MCP tools, a thin shell, worker/goal/compact models,
bridge framing, notifications, packaging. Every upstream *concept*
is represented; almost no upstream *depth* is: the session engine's
error recovery, the renderer's hundreds of surfaces, the codex web
automation, and the 8,831-case test suite are what make the original
a product, and they are ~99% of its mass.

## What real parity requires (in dependency order)

1. **Session engine** (19k lines): chat lifecycle, continuation,
   handoff, recorder, resume gates, summarisation, usage, recovery.
2. **MCP depth** (8.3k): the full tool surface of tools-core +
   browser/desktop/plugin tools, code-mode runtime.
3. **Renderer** (31.5k): the actual product UI — setup wizard,
   chat surfaces, docks, settings, 13 locales.
4. **Codex + cos-browser** (8.1k): ChatGPT web automation and the
   extension's full behaviour against the Rust host.
5. **Computer** (4.6k): per-OS backends (Linux first), verified on a
   machine with a display.
6. **Long tail of main** (56k loose + tunnel + worktrees + remote):
   telegram steering, skills engine, updates, tray, terminals.
7. **Test porting**: grow 40 tests toward the upstream suite's
   coverage area by area.

This is a multi-week wave program at the established cadence
(one consolidated push + CI verdict per wave), not a weekend.

## Re-measure after Waves 7–10 (2026-11-30, all CI-green)

The owner ordered the program executed empirically ("be empirical,
and complete this"). Stages 1–3 and the buildable parts of 4–6 ran
as Waves 7–10 (CI runs 46335349952, 46335619633, 46336003718,
46336324603 — all success, twice-checked):

| Measure | Before (W0–6) | After W10 | Upstream | Depth now |
|---|---:|---:|---:|---:|
| Rebuild total lines | 3,018 | **4,640** | 413,841 | 1.12% of codebase / 3.23% of app code |
| Tests | 40 | **58** | 8,831 cases | 0.66% |
| Session area lines | 220 | **930** | 19,040 | 4.9% |
| MCP lines / tools | 554 / 12 | **896 / 25** | 8,309 | 10.8% |
| UI lines | 342 | **601** | 31,513 | 1.9% |
| Tauri commands | 21 | **29** | — | — |

What Waves 7–10 added, functionally: turn recorder with branches,
bookmarks and markdown export; usage ledger with CSV export;
deterministic extractive summarizer; handoff prompt + resume gate;
13 more MCP tools (fs stat/mkdir/delete/copy/move/read-range,
durable terminal sessions, git branch + worktrees); streamable-HTTP
MCP transport (`cos-mcp --http`); a tabbed renderer (chat view with
turn bubbles + composer, terminal dock, usage panel) with i18n in
3 of 13 languages; skills engine (invoke + keyword match); Telegram
steering loop (getUpdates, exactly-once offset, `/allow` still
Forbidden); update checker against `rust-v*` releases; system tray.

**Still honestly open** (unchanged in kind, smaller in degree):
the ChatGPT web-automation depth of `codex` (5,913 lines, 0% —
needs a live ChatGPT session to verify against), `computer`
desktop control (needs a display machine), the renderer's remaining
~98% of surfaces, 10 more UI languages, and the test-porting mass.
Line parity with a 413k-line codebase remains a long program; what
changed is that every architectural stage now has working,
CI-verified depth instead of a stub.
