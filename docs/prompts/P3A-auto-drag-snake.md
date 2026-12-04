# Prompt — P3A: automatic drag + snake path + edge detection + emergency stop

Status: **send after P2B and P1B are merged** (it needs calibration, the still-frame check, the game
finder and a matcher proven on real frames). P4A may be merged before or after; if it is merged,
the run ends with a stitch. Written: 2026-12-04. Phase 3 of `docs/planning/plan.md` (done when:
the app covers a whole L1 map unattended and stops at the edges). Heavy builds: yes. New
dependencies: none expected — extra `windows` features (input, hotkey) need the owner's OK and an
update to D14. API change: start_capture / stop_capture become real; capture events flow.

Owner idea (2026-12-04, to settle with the owner and fold into the items before sending):
- Run works like a video: the app records a continuous stream of the crop (about 10–23 fps) with a
  live preview on screen showing what is captured and processed.
- The app moves the map with the mouse only: press, move, release, repeat. Columns first: drag
  the map up again and again so the view goes down; then move one column sideways (left to right
  or right to left) and continue.
- The owner presses Stop when the end is reached (manual stop is the main end; the D10 automatic
  edge check stays as a backup; F9 / focus / mouse-moved stops stay).
- From the stream, the app tracks the offset frame to frame (small steps, easy to match) and keeps
  one frame each time the view has moved about one frame (with the overlap), taken from a still
  moment between strokes; only those keyframes go to the stitcher.
- Zoom (owner, 2026-12-04): the game zooms in fixed steps. L1 = zoomed out as far as it goes.
  L2 = the farthest step that still shows the loot view (one more step out leaves it, then one
  step back in). So both levels are repeatable; still check scale against a saved reference frame
  before a run and stop with a clear message if it differs.
- Builds on the P1B recorder (same 250 ms stream, made faster, plus the live preview).

Reviewer notes carried in:
- P2A-REV-3: `capture_wgc` (crates/mapstitch-win/src/capture.rs) builds a new D3D device and capture
  session for every frame; a run grabs hundreds of frames, so keep one session open per run.

```text
You are working on Map Stitcher: a Windows desktop app (Rust Cargo workspace + Tauri 2 +
React/TypeScript) that drags the world map of the game Dark War Survival, captures screenshots and
stitches them into a deep-zoom map. Main checkout:
D:\files\Contracted projects\IdeaProjects\DarkWar-map-in-onepohto

CARD P3A — make the app pan the map by itself in a snake path (right to the end of the row, one
row down, back left, ...), capture a still cropped frame after every drag, measure the real offset,
detect row ends and the map end from the measured offsets, and stop instantly on the stop hotkey or
when the game loses focus.
Branch feat/p3a-auto-drag, worktree ..\DarkWar-map-in-onepohto-wt\p3a-auto-drag, from main:
  git worktree add ..\DarkWar-map-in-onepohto-wt\p3a-auto-drag -b feat/p3a-auto-drag main
Work only inside that worktree.

## 0. Rules (fixed, read before anything else)
1. Read in full, before any change: AGENTS.md (project rules, especially rule 4 and the Known
   pitfalls), CLAUDE.md (it imports AGENTS.md), docs/planning/plan.md (§2 Owner notes, §3 User flow
   step 4, §5 "Drag", "Offset", §7 Risks), docs/planning/decisions.md (D3, D4, D8, D10, D14),
   docs/prompts/README.md. If any rule conflicts with this card, stop and ask the owner.
2. BUILDS NEED THE OWNER'S OK, EVERY TIME. Before any command that compiles Rust
   (cargo build / check / test / clippy / run, tauri dev / build) write to the owner in chat
   "may I build now?" and wait for a clear yes. One yes covers one batch. Run with
   CARGO_BUILD_JOBS=4, one build at a time. Reading, editing, cargo fmt need no OK.
3. THE APP NOW DRIVES THE REAL MOUSE. You must NEVER start a capture run yourself, not even "a short
   test". Only the owner starts runs, with the game open. Every run must stop on the global stop
   hotkey, when the game window loses focus, when the owner moves the mouse, and on any error.
4. Input is limited to dragging the map inside the calibrated crop (D3): press, move, hold,
   release with the left button; bringing the game window to the front once at the start is
   allowed. No clicks without a drag, no keys sent to the game, no memory or network access.
5. New `windows` features (e.g. Win32_UI_Input_KeyboardAndMouse for SendInput / RegisterHotKey):
   ask the owner first, then extend D14 in decisions.md. Any other dependency: ask first.
6. Never: merge into main, push, commit on main, touch other worktrees or branches.
7. mapstitch-core stays pure (tests/purity_guard.rs). The snake planner and Capturer::run live in
   core and use only the ports (FrameSource, Pointer, TileStore, Clock, EventSink) plus a stop
   check passed in; SendInput / hotkey / focus code lives in mapstitch-win.
8. Test first: write the failing test for each item, run it (after the build OK), keep the failing
   output for the hand-off, then the code. One commit per item id; commits in English.
9. Deleting files: only as AGENTS.md rule 7 says. Never rm / rmdir / del / rd.
10. Reply to the owner in Iraqi Arabic; code, comments, commits and docs in English.

## 1. Read first (code)
- crates/mapstitch-core/src/capture.rs — Capturer::new / run (stub), Ports.
- crates/mapstitch-core/src/ports.rs — Pointer + Drag { from, to, move_ms, hold_ms }, Clock,
  EventSink, CoreEvent::CaptureProgress / CaptureFinished, TileStore.
- crates/mapstitch-core/src/matching.rs (measure_offset), the still-frame helpers and Calibration
  from P2B, Offset::is_near_zero (D10 edge rule).
- crates/mapstitch-win/src/capture.rs (WGC session per grab today), lib.rs (WinPointer stub).
- apps/desktop/src-tauri/src/commands.rs (start_capture / stop_capture stubs), events.rs
  (TauriEventSink), the P2B game finder and calibration screens.

## 2. Items (each has a measured target)

 P2A-REV-3  Keep one WGC session (device, frame pool, session) open for a whole run; grab returns
            the newest frame. Targets: unit test of the region logic still passes; manual: report
            the average grab time over 20 grabs (old per-grab vs new), expected well under 50 ms.

 P3A-PLAN   Pure snake planner in core: given the crop size and overlap (0.35 default -> step
            65 % of the crop), yields drags; after each step it is told the measured offset and
            decides: continue the row, row end (offset along the row near zero, D10, tolerance
            from settings), step down, or map end (step down moved near zero). Also handles a
            partial move (map moved less than asked: the edge is close — keep going until ~0).
            Drags start and end inside the crop with a margin, never on the HUD.
            Targets: unit tests on scripted offsets: full row then end; partial last move; map end
            after the last row; directions alternate right / left; every drag point inside the crop
            minus the margin.

 P3A-RUN    Capturer::run: focus check -> drag -> wait_for_still -> grab crop -> measure offset to
            the previous tile (expected = the drag, search +/- 30 %) -> save tile + link (P4A types
            if merged, else a local manifest) -> events -> repeat until the planner says done or the
            stop check is true. Never trusts the drag distance: positions come only from measured
            offsets (D10, AGENTS pitfall). Unconfident match -> retry the grab once, then mark the
            link unconfident and continue.
            Targets: an end-to-end test with fake ports: a synthetic world (tests/common) larger than
            the view, a FakePointer that moves a virtual camera (clamped at the world edges, with an
            optional +/-3 px fling), a FakeFrameSource that cuts the view, a fake clock. The run
            covers the whole world (union of tiles >= 99 % of the world), stops by itself at the
            map end, tile count matches the expected grid, and a stop check that turns true at
            tile 5 ends the run after tile 5 with a clean manifest. Runs in < 10 s (debug).

 P3A-INPUT  WinPointer::drag with SendInput: absolute coordinates from client points
            (ClientToScreen, per-monitor DPI aware), press, move in small steps over move_ms, hold
            hold_ms, release; always release the button, also on error or stop.
            Targets: unit tests for the pure step generator (point count, monotone path, last point
            = target, timing sums to move_ms); manual check below.

 P3A-STOP   Safety, all in mapstitch-win and wired into the run's stop check:
            global hotkey (default F9, shown in the UI; RegisterHotKey on its own thread);
            game window not foreground -> stop; the real cursor more than 30 px away from where the
            app put it (the owner grabbed the mouse) -> stop; any error -> stop and release the
            button. A stop always leaves the tiles and manifest written so far.
            Targets: unit tests for the pure decisions (cursor deviation, focus flags); manual
            check below (each of the three stops tried once by the owner).

 P3A-UI     Run screen: level (from the calibration), Start (disabled while the game is offline or
            not calibrated), live progress (row, tiles, last offset, coverage mini-preview of tile
            rectangles), Stop button, the hotkey shown, the result (folder, tiles, rows, why it
            stopped: map end / hotkey / focus lost / mouse moved / error). When P4A is merged,
            "Stitch" and "Open in Chrome" buttons. EN + AR, logical CSS, guards pass.
            Targets: vitest with mock events for every stop reason; dev:web check in EN and AR at
            1280x800 and 720x520.

 P3A-DOCS   plan.md phase 3 row, D14 update for new windows features, README "Capture a map".

Out of scope: stitching itself (P4A), L2 at scale and layers (phase 5), resume after
interruption (phase 6).

## 3. Manual check to give the owner (write it in Iraqi Arabic in the hand-off)
Only the owner runs these, with the game open, at L1 zoom (smallest map):
1. Calibrate L1 if needed. Press Start; after 3 tiles press F9 -> the run stops, mouse released.
2. Start again; after 3 tiles click another window -> stops (focus lost).
3. Start again; after 3 tiles move the mouse yourself -> stops (mouse moved).
4. Start and leave it: it must pan row by row and stop by itself at the map end. Report the time,
   rows, tiles, and whether it ever dragged outside the map area or clicked something.
5. If P4A is merged: Stitch -> Open in Chrome -> check the map for seams.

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
  - numbers: grab time before / after, end-to-end fake run (coverage %, tiles, time), stop test
  - windows features added and the D14 update
  - the check lines with their result
  - the manual check steps above, and what you could not verify yourself
  - what is left
Then stop. Do not merge.
```
