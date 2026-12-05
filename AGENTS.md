# AGENTS.md

Rules for AI coding agents (Claude Code, Antigravity, Codex, …) working on
Map Stitcher. Read this file and [`docs/planning/plan.md`](docs/planning/plan.md)
(§2 Owner notes first) before changing anything. Reply to the owner in Iraqi
Arabic; code, commits and docs stay in English.

**Two kinds of session.** A _task agent_ gets one prompt card: follow it and the
Agent workflow below. A _reviewer_ (lead) session plans, writes cards, reviews
hand-offs, merges and pushes — only when the owner asks you to be the reviewer.

## Project facts

- **Map Stitcher** (working name) — a Windows desktop app that pans the world map
  of the game *Dark War Survival* (PC client) automatically, captures it, and
  stitches it into a deep-zoom map viewed in Chrome.
- **Stack (D12):** Rust Cargo workspace + Tauri 2 shell + React/TypeScript UI.
  Windows only for now; Android was dropped.
- **Viewing aid only (D3):** no game-memory reads, no network interception, no game
  modification, no input to the game except dragging the map. Anything beyond
  this needs a new owner decision.
- **Layers (one core, many shells):**
  - `crates/mapstitch-core` — pure: no `windows`, `tauri`, `std::fs`, network or
    real-clock use; talks to the world only through ports (`FrameSource`,
    `Pointer`, `TileStore`, `Clock`, `EventSink`).
  - `crates/mapstitch-win` — Windows adapters (capture, `SendInput`, disk, clock).
  - `apps/desktop` — Tauri shell + UI. Screens call only `src/lib/ipc.ts`;
    only `src/platform/` imports `@tauri-apps/*`.
  - `viewer/` — offline HTML viewer template copied into each output.
- Plan and phases: `docs/planning/plan.md`. Owner decisions:
  `docs/planning/decisions.md`. Update both when a hand-off changes them.
- Task cards for agents: `docs/prompts/` (index in its `README.md`).
- Captures and recordings go in `output/` and `recordings/` (git-ignored: large,
  and they show other players' names). Test fixtures are small cropped frames in
  `crates/mapstitch-core/tests/fixtures/`.

## Working rules

1. One branch per change; small, test-first commits; `main` only via merge.
2. Checks before every commit:
   - `cargo fmt --check`
   - `cargo clippy --workspace --all-targets -- -D warnings`
   - `cargo test --workspace`
   - `pnpm lint`, `pnpm test`, `pnpm build` (in `apps/desktop`)
3. **Rust builds need the owner's OK, every time.** Before any command that
   compiles Rust (`cargo build/check/test/clippy/run`, `tauri dev/build`), ask
   "may I build now?" and wait for a clear yes — the owner may be playing and a
   build can freeze the PC. One yes covers one batch. Run with
   `CARGO_BUILD_JOBS=4`, one build at a time. Reading, editing, `cargo fmt`,
   `pnpm lint` need no OK.
4. **The app drives the real mouse.** Never start a capture run yourself; the
   owner starts it with the game open. Every run must stop on the global stop
   hotkey and when the game window loses focus.
5. UI text through one strings module with English and Arabic; layout uses
   logical (start/end) properties.
6. A new dependency needs the owner's OK first and a line in `decisions.md`.
7. **Deleting files and folders (hard rule).** Never use `cmd` `rmdir`/`rd`/
   `del`/`erase`, `rm`, `rm -rf`, `unlink` or any recursive delete through a quoted
   shell string.
   - Remove a worktree only with `git worktree remove <path>`.
   - Anything else: `$p = (Resolve-Path -LiteralPath <path>).Path`, check that
     `$p` is inside this repo or `..\DarkWar-map-in-onepohto-wt\` and is not a drive
     root, home folder or the repo root, print it, then
     `Remove-Item -LiteralPath $p -Recurse`.
   - If the delete or the check fails, stop and ask the owner.
8. Windows machine: `pnpm` may need `npx pnpm@latest`; Git Bash heredocs with
   apostrophes break — write scripts to a file.

## Agent workflow (for every task card)

1. **Worktree per task:**
   `git worktree add ..\DarkWar-map-in-onepohto-wt\<name> -b <branch> main`;
   work only there; each worktree has its own `target` folder.
2. **Test first:** a failing test per feature/bug in `mapstitch-core` (fixture
   frames); keep its output for the hand-off. Windows-only code gets a manual
   check described step by step for the owner.
3. **Scope:** only what the card names.
4. **Never:** merge into `main`, push, touch other worktrees or branches.
5. **Hand-off, then stop:** worktree + branch, `git log --oneline main..HEAD`,
   per item done/deferred (with reason), test output, check lines, what is left.

## Known pitfalls (check before you code)

- **Never assume the drag distance is the map offset** — the map may fling or
  snap. Always measure the offset from the images (D10).
- **Wait for a still frame** before saving a tile.
- **Never zoom during a capture**; one capture = one zoom level (D8).
- **Do not hold the whole map in RAM**; write tiles and the pyramid from disk.
- **DPI:** the process must be per-monitor DPI aware, or capture pixels and
  `SendInput` coordinates will not match on scaled displays.
- **Capture buffers have row padding:** use the row pitch/stride, not `width * 4`.
- **Crop region is in window client pixels**; recalibrate if the game window
  size or resolution changes.
