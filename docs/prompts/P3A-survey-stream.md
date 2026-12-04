# Prompt — P3A: live frame stream + mouse drag + stop safety + map survey (width / height)

Status: **ready to send** (P1B is merged; it can run in parallel with P1C, which owns
matching.rs: P3A uses measure_offset as it is and must not edit matching.rs).
Written: 2026-12-04, rewritten the same day from the owner's design (D19, D20). Phase 3a of
`docs/planning/plan.md` (done when: the app measures the full width and height of the L1 map by
itself, twice in a row within 1 %, and the owner can stop it at any moment). Heavy builds: yes.
New dependencies: none expected — the `windows` features for input and the hotkey need the owner's
OK and a D14 update. API change: new commands start_survey / stop_survey, get_survey; stream and
survey events.

The owner's design (read it as the product, not as a suggestion):
- The app works like a video: it streams the calibrated crop continuously and shows it live.
- It moves the map with the mouse only: press inside the crop, move, release, repeat.
- Before a full capture, a **survey** measures the map: a width pass (left edge -> right edge) and
  a height pass (top edge -> bottom edge). The owner presses Stop when the end is reached; the
  app also stops by itself when the view stops moving (D10).
- Map width = sum of the measured frame-to-frame offsets along the pass + crop width (frames
  overlap, so "frame width x frame count" is wrong). Same for the height.
- The survey belongs to (window client size, zoom level). A new crop on the same window and zoom
  keeps the survey (only the plan changes); a different client size or zoom invalidates it and
  the app says so.
- Zoom (D20): the game zooms in fixed steps; L1 = farthest out, L2 = farthest step that still shows
  the loot view. Still, every run checks the scale against the survey's reference frame.
- Known numbers (plan.md §2): state 731 is about 0…999 game units square; L2 is roughly
  13–16 px per unit (~15 000 px square). Use them only as sanity checks in tests and reports.

Reviewer notes carried in:
- P1B-REV-2 (survey safety): on empty ground at the map edge the P1B matcher returned wrong offsets
  (up to 409 px) marked confident. P1C makes such matches unconfident. The survey must run its
  passes inside the map, a margin away from an empty edge, and treat an unconfident step as
  "edge reached or unsure": stop the pass and say so, never add a guessed step to the total.
- P1C (perspective): track and sum offsets at the frame centre (correct with or without
  rectification); use the rectified frames from P1C when they are available.
- P2A-REV-3: `capture_wgc` (crates/mapstitch-win/src/capture.rs) builds a new D3D device and capture
  session for every frame; a stream needs one session kept open.

```text
You are working on Map Stitcher: a Windows desktop app (Rust Cargo workspace + Tauri 2 +
React/TypeScript) that drags the world map of the game Dark War Survival, captures screenshots and
stitches them into a deep-zoom map. Main checkout:
D:\files\Contracted projects\IdeaProjects\DarkWar-map-in-onepohto

CARD P3A — stream the calibrated crop live, drag the map with the mouse, track the offset frame to
frame, stop safely, and run the survey that measures the map's full width and height.
Branch feat/p3a-survey, worktree ..\DarkWar-map-in-onepohto-wt\p3a-survey, from main:
  git worktree add ..\DarkWar-map-in-onepohto-wt\p3a-survey -b feat/p3a-survey main
Work only inside that worktree. Run `pnpm install` in apps/desktop of the worktree first.

## 0. Rules (fixed, read before anything else)
1. Read in full, before any change: AGENTS.md (project rules, especially rule 4 and the Known
   pitfalls), CLAUDE.md (it imports AGENTS.md), docs/planning/plan.md (§2 Owner notes, §3 User flow,
   §5), docs/planning/decisions.md (D3, D4, D8, D10, D14, D19, D20), docs/prompts/README.md and the
   design notes at the top of docs/prompts/P3A-survey-stream.md. If any rule conflicts with this
   card, stop and ask the owner.
2. BUILDS NEED THE OWNER'S OK, EVERY TIME. Before any command that compiles Rust
   (cargo build / check / test / clippy / run, tauri dev / build) write to the owner in chat
   "may I build now?" and wait for a clear yes. One yes covers one batch. Run with
   CARGO_BUILD_JOBS=4, one build at a time. Reading, editing, cargo fmt, pnpm install / lint /
   test / build need no OK.
3. THE APP NOW DRIVES THE REAL MOUSE. You must NEVER start a survey or any drag yourself, not even
   "a short test". Only the owner starts them, with the game open. Every drag must stop on the
   global stop hotkey, when the game window loses focus, when the owner moves the mouse, and on
   any error — and always release the mouse button.
4. Input is limited to dragging the map inside the calibrated crop (D3): press, move, hold, release
   with the left button; bringing the game window to the front once at the start is allowed. No
   clicks without a drag, no keys sent to the game, no memory or network access.
5. New `windows` features (e.g. Win32_UI_Input_KeyboardAndMouse for SendInput / RegisterHotKey):
   ask the owner first, then extend D14 in decisions.md. Any other dependency: ask first.
6. Never: merge into main, push, commit on main, touch other worktrees or branches.
7. Boundaries (guard tests must keep passing, never weaken them): mapstitch-core stays pure
   (tests/purity_guard.rs) — tracker, keyframe rule, survey maths, scale check and grid estimate
   live in core and use only the ports plus a stop check passed in; SendInput / hotkey / focus /
   capture code in mapstitch-win; file I/O in the shell; UI only through src/lib/ipc.ts, strings in
   EN + AR, logical CSS.
8. Test first: write the failing test for each item, run it (after the build OK), keep the failing
   output for the hand-off, then the code. One commit per item id; commits in English.
9. Deleting files: only as AGENTS.md rule 7 says. Never rm / rmdir / del / rd.
10. Reply to the owner in Iraqi Arabic; code, comments, commits and docs in English.

## 1. Read first (code)
- crates/mapstitch-core/src/matching.rs (measure_offset, 25 % minimum overlap), still.rs
  (frame_difference), recorder.rs (P1B stream loop), calibration.rs, ports.rs (Pointer, Drag,
  Clock, EventSink), capture.rs (Capturer stub).
- crates/mapstitch-win/src/capture.rs (WGC per grab today), lib.rs (WinPointer stub).
- apps/desktop/src-tauri/src/commands.rs (recording commands from P1B), paths.rs, events.rs;
  apps/desktop/src/features/window-picker/ (game card, level choice, recorder UI).
- The P1B stage B report in docs/planning/plan.md (phase 1 row): real-frame accuracy and speed.

## 2. Items (each has a measured target)

 P2A-REV-3  One WGC session (device, frame pool, session) open for a whole stream; grab returns the
            newest frame. Targets: region unit test still passes; manual: average grab time over
            100 grabs (old vs new) and the sustained stream rate, expected >= 10 fps at the
            owner's crop.

 P3A-TRACK  Pure tracker in core: feed frames in order; it measures each frame against the last
            tracked frame (expected = the last motion, search wide enough for one stroke), keeps the
            running position, marks still frames (frame_difference <= 1.5 to the previous one), and
            reports unconfident steps (retry against the frame before; then flag and continue).
            Targets: synthetic world (tests/common) + a fake stream that moves a virtual camera in
            strokes with a +/-3 px fling: position error after 50 strokes <= 3 px; a stroke that
            moves 0 px gives step 0; a banner-like static overlay at the top of every frame does
            not pull the steps to 0.

 P3A-INPUT  WinPointer::drag with SendInput: absolute coordinates from client points
            (ClientToScreen, per-monitor DPI aware), press, move in small steps over move_ms, hold
            hold_ms, release; always release, also on error or stop. Strokes start and end inside
            the crop minus a margin, never on the HUD.
            Targets: unit tests for the pure step generator (point count, monotone path, last point
            = target, timing sums to move_ms, every point inside crop minus margin).

 P3A-STOP   Safety in mapstitch-win wired into one stop check: global hotkey (default F9, shown in
            the UI; RegisterHotKey on its own thread); game window not foreground; real cursor more
            than 30 px from where the app put it; any error. A stop always releases the button.
            Targets: unit tests for the pure decisions (cursor deviation, focus flags); manual check
            below.

 P3A-SURVEY Survey in core with fake-port tests, then the shell commands:
            - pass "width": optional first move to the left edge (drag right-to-left strokes until
              the step is ~0, D10), save that frame as the reference; then strokes that move the
              view right until Stop or a ~0 step (edge). Result width = sum of steps + crop width.
            - pass "height": same with the top edge and strokes that move the view down.
            - Survey record { level, client_size, crop, width_px, height_px, strokes, reference
              frame file, date } saved next to the calibration (config dir, JSON + the BMP).
            Targets: fake world 9000 x 6000 px, crop 600 x 700: width within 0.5 %, height within
            0.5 %, both passes end by themselves at the world edge, Stop mid-pass ends cleanly with
            a "partial" survey; strokes alternate press / release only (no clicks).

 P3A-SCALE  Pure scale check: compare a fresh frame with the survey's reference (best match score
            at scale 1 vs at 0.97 and 1.03 of the frame). Targets: synthetic frame at the same zoom
            -> ok; 3 % zoomed copy -> "zoom changed".

 P3A-PLAN   Pure grid estimate from a survey and the current crop (overlap 0.35): columns, rows,
            keyframes, expected minutes (from the measured stroke time) and disk size. A new crop
            on the same client size reuses the survey; a different client size marks it invalid.
            Targets: unit tests for both cases and the numbers for a 15 000 px square at a
            611 x 862 crop.

 P3A-UI     Survey screen: live preview of the stream (downscaled, about 5 fps to the UI), level,
            buttons "Measure width", "Measure height", Stop (and the F9 hint), live step / total in
            px, the result card (width x height px, grid estimate: columns x rows, keyframes,
            minutes, MB), a warning when the survey is invalid (client size changed) or the zoom
            check fails, and a confirm dialog before saving a calibration that invalidates a
            survey. EN + AR, logical CSS, guards pass.
            Targets: vitest with mock events for every state; dev:web check in EN and AR at
            1280x800 and 720x520.

 P3A-DOCS   plan.md phase 3 rows, D14 update for new windows features, README "Measure the map".

Out of scope: the full capture run, keyframe stitching and the coverage map (P3B).

## 3. Manual check to give the owner (write it in Iraqi Arabic in the hand-off)
Only the owner runs these, with the game open at L1:
1. Measure width; after 3 strokes press F9 -> stops, mouse released. Again: click another window
   -> stops. Again: move the mouse yourself -> stops.
2. Measure width and let it run to the right edge (or press Stop at the end). Then Measure height.
   Report both numbers and the time.
3. Repeat step 2 once: both numbers within 1 % of the first run.
4. Change the game zoom one step and start a pass: the app must warn that the zoom changed.

## 4. Checks and hand-off
After the owner's build OK:
  cargo fmt --check
  cargo clippy --workspace --all-targets -- -D warnings
  cargo test --workspace
  cd apps/desktop; pnpm lint; pnpm test; pnpm build
Hand-off to the owner (in Iraqi Arabic, code names in English):
  - worktree path + branch, `git log --oneline main..HEAD`
  - per item: done / deferred (with the reason)
  - the failing-test output you captured before each fix
  - numbers: grab time old / new and stream fps, tracker error, fake survey error, grid estimate
  - windows features added and the D14 update
  - the check lines with their result
  - the manual check steps above, and what you could not verify yourself
  - what is left
Then stop. Do not merge.
```
