# Prompt — P2B: calibration box + still-frame check + cropped still frames

Status: ready to send. Written: 2026-12-04. Second half of phase 2 in `docs/planning/plan.md`
(done when: the app saves cropped still frames of the game window). P2A (window list + capture)
is merged. Heavy builds: yes (owner's OK each time). New dependency: probably `serde_json` for the
calibration file — the agent must ask the owner first and record it (D15). API change: new commands
`capture_preview`, `load_calibration`; `save_calibration` becomes real.

Reviewer notes:
- The owner's L2 screenshots (`recordings/2026-12-04-screens/`, git-ignored) show the HUD the crop
  must exclude: legend panel top-start, minimap top-end, coordinate bar and Village / Shelter
  buttons at the bottom. The game window was portrait-ish (about 900 x 980 client px).
- On the owner's PC (main, after P2A) the real game window is listed as title `DarkWar`,
  process `DarkWar.exe`, client 900 x 979 — not "Dark War Survival" as in the mock data.
- P2A-REV-1 (fixed by the lead): `.gitattributes` now forces LF, so plain `pnpm lint` must pass in a
  fresh worktree; no `--end-of-line auto` workaround and no `git checkout -- .` needed.
- P2A-REV-2 (release output folder next to the exe) is deferred to phase 6; P2A-REV-3 (keep one WGC
  session open between frames) goes to P3A. Not in this card.

```text
You are working on Map Stitcher: a Windows desktop app (Rust Cargo workspace + Tauri 2 +
React/TypeScript) that drags the world map of the game Dark War Survival, captures screenshots and
stitches them into a deep-zoom map. Main checkout:
D:\files\Contracted projects\IdeaProjects\DarkWar-map-in-onepohto

CARD P2B — let the owner draw the clean map area (crop box) on a live preview of the game window,
save it per zoom level, and make "Save test frame" save a cropped frame only after the view is still.
Branch feat/p2b-calibration, worktree ..\DarkWar-map-in-onepohto-wt\p2b-calibration, from main:
  git worktree add ..\DarkWar-map-in-onepohto-wt\p2b-calibration -b feat/p2b-calibration main
Work only inside that worktree. Run `pnpm install` in apps/desktop of the worktree first.

## 0. Rules (fixed, read before anything else)
1. Read in full, before any change: AGENTS.md (project rules), CLAUDE.md (it imports AGENTS.md),
   docs/planning/plan.md (§2 Owner notes first, then §3 User flow steps 2–3, §4 Architecture,
   §5 "Still-frame check"), docs/planning/decisions.md (D3, D8, D12, D13, D14), and
   docs/prompts/README.md. If any rule conflicts with this card, stop and ask the owner.
2. BUILDS NEED THE OWNER'S OK, EVERY TIME. Before any command that compiles Rust
   (cargo build / check / test / clippy / run, tauri dev / build) write to the owner in chat
   "may I build now?" and wait for a clear yes. One yes covers one batch. Run with
   CARGO_BUILD_JOBS=4, one build at a time. Reading, editing, cargo fmt, pnpm install / lint /
   test / build need no OK.
3. NEW DEPENDENCY NEEDS THE OWNER'S OK FIRST (crate or npm package): name, version, why; wait for
   a yes; then add a D15 line to docs/planning/decisions.md. A hand-written helper of < 60 lines
   (e.g. base64) is preferred over a new crate.
4. Viewing aid only (D3): read pixels of the chosen window, nothing else. No input to the game in
   this card (no SendInput, clicks, focus changes). Never start a capture run yourself.
5. Never: merge into main, push, commit on main, touch other worktrees or branches.
6. Boundaries (guard tests must keep passing, never weaken them):
   - mapstitch-core stays pure (tests/purity_guard.rs): calibration rules, still-frame logic and
     base64 go in core; Win32 stays in crates/mapstitch-win; file I/O in the Tauri shell.
   - One function decides where files live (src-tauri/src/paths.rs); add config_dir() there.
   - UI: screens call only src/lib/ipc.ts; only src/platform/ imports @tauri-apps; every UI text in
     src/lib/strings.ts in English and Arabic; logical CSS only — the guard rejects left/right in
     CSS and in style objects, so draw the crop box in an <svg> overlay (x / y / width / height).
7. Test first: write the failing test for each item, run it (after the build OK for Rust), keep the
   failing output for the hand-off, then the code. One commit per item id; commits in English.
8. Deleting files: only as AGENTS.md rule 7 says. Never rm / rmdir / del / rd.
9. Reply to the owner in Iraqi Arabic; code, comments, commits and docs in English.

## 1. Read first (code)
- crates/mapstitch-core/src/settings.rs — CaptureSettings, ZoomLevel, MIN_CROP_SIDE (64).
- crates/mapstitch-core/src/geometry.rs — Rect (contains_rect, intersect), Size.
- crates/mapstitch-core/src/frame.rs — Frame, to_grayscale, downscale (box average).
- crates/mapstitch-core/src/ports.rs — FrameSource, Clock (now_ms, sleep_ms).
- crates/mapstitch-win/src/lib.rs + capture.rs — WinFrameSource::client_size / grab(region).
- apps/desktop/src-tauri/src/commands.rs (save_test_frame, save_calibration stub), paths.rs.
- apps/desktop/src/features/window-picker/WindowPicker.tsx ("Continue to calibration" button only
  shows a notice today), src/lib/ipc.ts, src/platform/mock.ts, src/lib/strings.ts, src/styles.css.

## 2. Items (each has a measured target)

 P2B-CAL    Core type `Calibration { client_size: Size, level: ZoomLevel, crop: Rect }` with
            validate(): crop inside the client rect, each side >= MIN_CROP_SIDE; and
            fits(client_size) -> bool (false when the game window size changed: recalibrate).
            Targets: unit tests — crop inside / touching the edge OK; crop past any edge, too small,
            or empty -> Error::Invalid; fits() false for a different client size.

 P2B-STILL  Core still-frame check through the ports:
              pub fn frame_difference(a: &Frame, b: &Frame) -> Result<f32>
                (mean absolute grayscale difference 0..255, on a 4x-downscaled copy)
              pub fn wait_for_still(src: &mut dyn FrameSource, region: Rect, clock: &dyn Clock,
                                    opts: StillOptions) -> Result<StillFrame>
                (grab every opts.interval_ms; return the newest frame once two consecutive grabs
                 differ by <= opts.threshold; give up after opts.max_wait_ms with Error::Port;
                 StillFrame carries the frame and waited_ms)
            Defaults: interval 100 ms, threshold 1.5, max wait 3000 ms (plan §5).
            Targets: unit tests with a fake FrameSource and a fake Clock (no real sleeping):
            moving then still -> returns after the first still pair, waited_ms equals the fake
            clock; never still -> Port error at max wait; different sizes -> Invalid. Report the
            difference value of two identical frames (0) and of a 2-px-shifted synthetic frame.

 P2B-PREV   Command capture_preview({ windowId }) -> { dataUrl, width, height, scale, clientSize }:
            grabs the whole client area, downscales by an integer factor so width <= 1280, encodes
            BMP (encode_bmp exists) and base64 (pure core helper, hand-written) into
            "data:image/bmp;base64,...". `scale` = client px per preview px.
            Targets: core base64 tests with the RFC 4648 vectors ("", "f", "fo", "foo", "foob",
            "fooba", "foobar"); a 1920x1080 client gives a 960x540 preview with scale 2; the CSP
            in tauri.conf.json already allows img-src data: (do not loosen it further).

 P2B-UI     Calibration screen reached from "Continue to calibration" (the window must be selected):
            preview image, drag to draw the crop box (pointer events; the box can be redrawn), live
            label of the crop in client pixels, a level choice L1 / L2, Save, Back. Converting
            preview px -> client px lives in one pure TS function with tests.
            Targets: vitest for the conversion (scale 1, 2 and 3; boxes dragged in any direction
            give the same rect; result clamped inside the client area); in pnpm dev:web with a mock
            preview (an SVG data URL of a fake map is fine) the screen works in EN and AR (RTL) at
            1280x800 and at the app's minimum 720x520 with the whole preview visible (scaled to fit,
            no horizontal scrolling); guards pass.

 P2B-SAVE   save_calibration (real) and load_calibration({ windowTitle, level }) persist a list of
            calibrations in <config_dir>/calibration.json (config_dir() in paths.rs: the app config
            folder from Tauri's path resolver). Key: window title + level; store client_size so a
            size change is detected with fits(). Validate with Calibration::validate before saving.
            Targets: a pure (de)serialisation round-trip test in the shell or core; manual: save,
            restart the app, the box is shown again for the same window and level.
            Note: on the owner's PC the game window title is "DarkWar" (process DarkWar.exe,
            client 900 x 979). Make the first mock window in src/platform/mock.ts match that
            (title "DarkWar", process "DarkWar.exe", 900 x 979) and update the test expecting
            "Dark War Survival".

 P2B-TEST   "Save test frame" now: if a calibration fits the window, wait_for_still on the crop and
            save the cropped BMP; otherwise save the full client as today. The status line shows the
            saved size and the wait in ms (EN + AR strings).
            Targets: vitest for the mock path; manual check below.

 P2B-GAME   Owner decision (2026-12-04): the app is for one game, so the picker becomes a game
            status card instead of a list of every window.
            - A setting "game process name", default `DarkWar.exe`, stored with the calibration file
              (same config_dir, same JSON), editable in a small Settings panel (gear button in the
              top bar). Matching is case-insensitive on the exe file name.
            - Command find_game({ processName }) -> the game's WindowInfo or null (pure filter in
              mapstitch-win, unit tested: picks only that process; several windows of it -> the
              largest visible one).
            - The screen shows one card: "Game: online — DarkWar 900 × 979" with Save test frame and
              Continue to calibration, or "Game: offline — open Dark War Survival" with both buttons
              disabled. While offline (or after an error) it polls find_game every 2 s and goes
              online by itself; while online it re-checks every 3 s and switches to offline when the
              window closes. No Refresh button needed (keep one small "Check now" link).
            - A "Show all windows" link in Settings keeps the old list for debugging only.
            - Covers P2A-REV-4: after a game restart the HWND changes; the app always acts on the
              window find_game returned last, so the "window 0x... no longer exists" error the owner
              saw cannot appear; if it does, go offline and poll.
            Targets: vitest with fake timers and the mock: offline -> online within 2 s after the
            mock game appears; online -> offline within 3 s after it disappears; buttons disabled
            while offline; setting saved and used; EN + AR strings; guards pass. Manual: start the app
            with the game closed (offline), open the game (online by itself), close it (offline).

 P2B-DOCS   plan.md phase 2 row (done / pending), decisions.md D15 if a dependency was added,
            README only if run steps changed.

Out of scope: dragging the map, snake planner, matcher changes, stitching, release paths.

## 3. Manual check to give the owner (write it in Iraqi Arabic in the hand-off)
1. Open Dark War Survival on the world map (L2 zoom).
2. From the worktree: pnpm tauri dev (only after the owner's build OK).
3. Check the game card says online (close and reopen the game once: offline, then online by
   itself) -> Continue to calibration -> draw a box over the clean map only (no legend,
   minimap, coordinate bar or buttons) -> level L2 -> Save.
4. Back -> Save test frame while the map is still: the BMP is the cropped area, size = the box.
5. Close and reopen the app: the saved box appears again for L2.
6. Report: box size, BMP size, wait time shown, and whether the image is right.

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
  - the measured numbers: preview size and scale for the owner's window, difference values from
    P2B-STILL, the UI check at 1280x800 and 720x520 in EN and AR (screenshots)
  - any dependency added and its D15 line
  - the check lines with their result
  - the manual check steps above, and what you could not verify yourself
  - what is left
Then stop. Do not merge.
```
