# Prompt — P2A: real window list + capture of the game window

Status: ready to send after P1A is merged (or in parallel only if the owner wants; both add one
line to crates/mapstitch-core/src/lib.rs, an easy merge). Written: 2026-12-04.
Phase 2 of `docs/planning/plan.md`, first half (calibration UI is P2B). Heavy builds: yes (owner's
OK each time). New dependency: the `windows` crate — the agent must get the owner's OK before adding
it and record it as D14 in decisions.md. API change: one new Tauri command `save_test_frame`.

```text
You are working on Map Stitcher: a Windows desktop app (Rust Cargo workspace + Tauri 2 +
React/TypeScript) that drags the world map of the game Dark War Survival, captures screenshots and
stitches them into a deep-zoom map. Main checkout:
D:\files\Contracted projects\IdeaProjects\DarkWar-map-in-onepohto

CARD P2A — make the window picker list real windows and capture one frame of the chosen window to
disk, so the owner can check that capture works with the game.
Branch feat/p2a-window-capture, worktree
..\DarkWar-map-in-onepohto-wt\p2a-window-capture, from main:
  git worktree add ..\DarkWar-map-in-onepohto-wt\p2a-window-capture -b feat/p2a-window-capture main
Work only inside that worktree.

## 0. Rules (fixed, read before anything else)
1. Read in full, before any change: AGENTS.md (project rules), CLAUDE.md (it imports AGENTS.md),
   docs/planning/plan.md (§2 Owner notes first, then §3 User flow, §4 Architecture, §5 Capture),
   docs/planning/decisions.md (D3 viewing aid only, D11, D12). If any rule conflicts with this card,
   stop and ask the owner.
2. BUILDS NEED THE OWNER'S OK, EVERY TIME. Before any command that compiles Rust
   (cargo build / check / test / clippy / run, tauri dev / build) write to the owner in chat
   "may I build now?" and wait for a clear yes. One yes covers one batch. Run with
   CARGO_BUILD_JOBS=4, one build at a time. Reading, editing, cargo fmt, pnpm install / lint / test
   need no OK.
3. NEW DEPENDENCY NEEDS THE OWNER'S OK FIRST. Before adding the `windows` crate, tell the owner the
   crate, version and feature list and wait for a yes; then add D14 to docs/planning/decisions.md.
   Any other crate or npm package: same rule.
4. Viewing aid only (D3): read pixels of the chosen window, nothing else. No input to the game in
   this card (no SendInput, no clicks, no focus changes), no memory reads, no hooks, no network.
   Never start a capture run yourself; the owner tests with the game open.
5. Never: merge into main, push, commit on main, touch other worktrees or branches.
6. Boundaries (guard tests must keep passing, do not weaken them):
   - mapstitch-core stays pure (tests/purity_guard.rs): pure helpers like BMP encoding go there,
     Win32 calls go in crates/mapstitch-win only.
   - UI: screens call only src/lib/ipc.ts; only src/platform/ imports @tauri-apps; every UI text
     in src/lib/strings.ts in English and Arabic; logical CSS (start/end), no left/right
     (apps/desktop/src/guards.test.ts).
7. Test first for everything testable without the game: write the failing test, run it (after the
   build OK), keep the output, then the code. Windows-only behaviour gets a step-by-step manual
   check for the owner instead. One commit per item id; commits in English.
8. Deleting files: only as AGENTS.md rule 7 says. Never rm / rmdir / del / rd.
9. Reply to the owner in Iraqi Arabic; code, comments, commits and docs in English.

## 1. Read first (code)
- crates/mapstitch-win/src/lib.rs — stubs: list_windows, WinFrameSource (grab -> NotImplemented).
- crates/mapstitch-core/src/window.rs — WindowInfo { id, title, process_name, client_size }.
- crates/mapstitch-core/src/frame.rs — Frame::new(size, stride, pixels), BGRA, padded rows.
- apps/desktop/src-tauri/src/commands.rs — list_windows command, CommandError { code, message }.
- apps/desktop/src-tauri/windows-app-manifest.xml — the process is PerMonitorV2 DPI aware, so
  GetClientRect / capture sizes are physical pixels. Keep it that way.
- apps/desktop/src/lib/ipc.ts, src/platform/mock.ts, src/features/window-picker/WindowPicker.tsx,
  src/lib/strings.ts.
- AGENTS.md "Known pitfalls": DPI, row padding (use the stride), crop in window client pixels.

## 2. Items (each has a measured target)

 P2A-LIST   Real list_windows in mapstitch-win: visible top-level windows with a non-empty title,
            not minimised, not cloaked (DWMWA_CLOAKED), not tool windows, not Map Stitcher itself;
            id = HWND as text; process_name = exe file name; client_size = client rect in physical
            pixels. Put the keep/drop rule in a pure function over a plain struct so it is unit
            tested without Win32.
            Targets: unit tests for the filter (empty title, cloaked, minimised, tool window, own
            process -> dropped; normal window -> kept). Manual: with the game open, the picker
            lists "Dark War Survival" with its real client size; the size matches the game's
            resolution setting (owner checks).

 P2A-CAP    WinFrameSource::grab(region) returns a Frame of `region` (window client pixels) of the
            chosen window, using Windows Graphics Capture; if that fails, fall back to PrintWindow
            with PW_RENDERFULLCONTENT. Copy rows using the real row pitch. Region outside the
            client area -> Error::Invalid. Do not bring the window to front or change it.
            Targets: unit test for the region check; manual check below shows a non-black image of
            the game map with correct colours (not blue/red swapped) and the right size.

 P2A-BMP    Pure core helper `encode_bmp(&Frame) -> Vec<u8>` (24- or 32-bit BMP, no crate). Lets
            the owner open a captured frame in any viewer.
            Targets: unit tests: header size fields and file length are right for 3x2 and for a
            padded-stride frame; pixel bytes of a 2x2 frame land in the right place (BMP rows are
            bottom-up); padding bytes of the source are never copied.

 P2A-TEST   New Tauri command save_test_frame({ windowId }) -> { path, width, height }: captures the
            whole client area once and writes output/debug/<yyyymmdd-hhmmss>.bmp. Build the output
            folder path in ONE function (e.g. src-tauri/src/paths.rs, `output_dir()`); in dev it is
            the repo's output/ folder (git-ignored). Add ipc.saveTestFrame, a mock in
            src/platform/mock.ts, and a "Save test frame" button on the window picker (enabled when
            a window is selected) that shows the saved path or a translated error.
            Targets: pnpm test passes, including a test that the mock returns the path shape;
            guards still pass; in pnpm dev:web the button shows a mock path in EN and AR (RTL).

 P2A-DOCS   plan.md phase 2 row: what works; decisions.md D14 (windows crate, features); README if
            the run steps changed.

Out of scope: calibration box UI (P2B), mouse input / dragging, still-frame check, stitching.

## 3. Manual check to give the owner (write it in Iraqi Arabic in the hand-off)
1. Open Dark War Survival on the world map.
2. In the worktree: cd apps/desktop; pnpm tauri dev (only after the owner's build OK).
3. In Map Stitcher: Refresh -> pick "Dark War Survival" -> Save test frame.
4. Open the BMP from the shown path: it should show the game map, right colours, size = the
   game's client size. Repeat once with Windows display scaling at 125 % or 150 % if the owner
   uses scaling.
5. Report: listed size, BMP size, and whether the image is correct, black, or cut off.

## 4. Checks and hand-off
Before the last commit (after the owner's build OK):
  cargo fmt --check
  cargo clippy --workspace --all-targets -- -D warnings
  cargo test --workspace
  cd apps/desktop; pnpm lint; pnpm test; pnpm build
Hand-off to the owner (in Iraqi Arabic, code names in English):
  - worktree path + branch, `git log --oneline main..HEAD`
  - per item: done / deferred (with the reason)
  - the failing-test output you captured before each fix
  - the windows crate version + features you added and the D14 line
  - the check lines with their result
  - the manual check steps above, and what you could not verify yourself
  - what is left
Then stop. Do not merge.
```
