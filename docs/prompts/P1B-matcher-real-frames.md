# Prompt — P1B: frame recorder + offset matcher on real frames of the game

Status: **ready to send** (stage A). Stage B starts in the same worktree after the owner has
recorded frames with the stage A build. Written: 2026-12-04, reworked the same day (owner decision:
record a stream of frames instead of saving pairs by hand). Phase 1 of `docs/planning/plan.md`
(done when: offsets between real frames are measured within ±2 px). Heavy builds: yes (owner's OK
each time). New dependency: none expected. API change: save_test_frame takes a level; new commands
start_recording / stop_recording and a recording-progress event.

Reviewer notes:
- The owner's L2 screenshots show mostly flat olive ground with sparse small icons (rocks, trees,
  mines), many of them identical. Harder than the synthetic frames: low texture plus repeated
  icons. Expect to tune the matcher, not just to test it.
- A first hand-captured L2 set (19 frames, git-ignored, `recordings\hard\L2-top-edge\`) was taken
  on the map's top edge: about half of every frame is empty ground outside the map, the drags were
  large and uneven, and a game banner ("... launched an alliance rally") crossed frames 13–14. A
  quick 8x-downscaled ZNCC gave no consistent offsets. Keep it as a hard case (report only).
- Game notification banners appear near the top of the view at any time and do not move with the
  map; the matcher must not lock onto them.
- P4A-REV-1: P4A added a private `decode_bmp` in crates/mapstitch-win/src/disk_store.rs; P1B-BMP
  adds the real one in core. Keep one decoder.
- P4A-REV-2: viewer/openseadragon.min.js is BSD-3 but its licence text is not shipped.
- P2B-REV-1: `save_test_frame` (apps/desktop/src-tauri/src/commands.rs, find_fitting_calibration)
  always tries the L2 calibration first, then L1; the app cannot know the game's zoom, so an L1
  frame is cut with the L2 box.
- No ground truth exists for real frames, so the targets are consistency checks (reverse and chain)
  plus a blended overlay the owner looks at.

## Owner, between stage A and stage B
With stage A built in the agent's worktree (`pnpm tauri dev` there, after your build OK), open the
game on the world map. For each set: pick the level next to the buttons, press **Record frames**,
then move the map **by hand** in short steps — drag about an eighth of the box, release without a
fling, wait about one second, repeat — and press **Stop**. Sets to record:
1. `L2` in the middle of the map, an area with borders / villages / roads: 8 steps left, 1 step
   up, 8 steps right.
2. `L2` over plain olive ground (the hard case): same pattern.
3. `L1`, middle of the map: same pattern (after calibrating L1 if not done).
Each recording lands in its own folder under `recordings\` (git-ignored). Tell the agent the
folder names and which set each one is, then say "continue with stage B".

```text
You are working on Map Stitcher: a Windows desktop app (Rust Cargo workspace + Tauri 2 +
React/TypeScript) that drags the world map of the game Dark War Survival, captures screenshots and
stitches them into a deep-zoom map. Main checkout:
D:\files\Contracted projects\IdeaProjects\DarkWar-map-in-onepohto

CARD P1B — (stage A) let the owner record a stream of cropped frames while moving the map by hand,
plus small fixes; (stage B, after the owner has recorded) prove and tune the offset matcher on
those real frames.
Branch feat/p1b-real-frames, worktree ..\DarkWar-map-in-onepohto-wt\p1b-real-frames, from main:
  git worktree add ..\DarkWar-map-in-onepohto-wt\p1b-real-frames -b feat/p1b-real-frames main
Work only inside that worktree. Run `pnpm install` in apps/desktop of the worktree first.

## 0. Rules (fixed, read before anything else)
1. Read in full, before any change: AGENTS.md (project rules), CLAUDE.md (it imports AGENTS.md),
   docs/planning/plan.md (§2 Owner notes first, then §5 "Offset", "Still-frame check" and
   "Global solve"), docs/planning/decisions.md (D3, D5 no OpenCV, D8, D10), and
   docs/prompts/README.md. If any rule conflicts with this card, stop and ask the owner.
2. BUILDS NEED THE OWNER'S OK, EVERY TIME. Before any command that compiles Rust
   (cargo build / check / test / clippy / run, tauri dev / build) write to the owner in chat
   "may I build now?" and wait for a clear yes. One yes covers one batch. Run with
   CARGO_BUILD_JOBS=4, one build at a time. Reading, editing, cargo fmt, pnpm install / lint /
   test / build need no OK.
3. No new dependency (D5: pure Rust). If you think one is needed, stop and ask the owner.
4. Viewing aid only (D3): the recorder only reads pixels of the game window. It never sends input
   to the game (no SendInput, clicks, keys, focus changes). Never start a capture run.
5. Never: merge into main, push, commit on main, touch other worktrees or branches, commit the
   owner's real frames (only the one small fixture allowed in P1B-FIX).
6. Boundaries (guard tests must keep passing, never weaken them): mapstitch-core stays pure
   (tests/purity_guard.rs; tests may read files, core src may not); Win32 in mapstitch-win; file
   I/O in the Tauri shell; one function decides where files live (src-tauri/src/paths.rs);
   UI: screens call only src/lib/ipc.ts, only src/platform/ imports @tauri-apps, every UI text in
   src/lib/strings.ts in English and Arabic, logical CSS only.
7. Test first: write the failing test for each item, run it (after the build OK), keep the failing
   output for the hand-off, then the code. One commit per item id; commits in English.
   The synthetic tests from P1A (tests/matching.rs) must stay green after every change.
8. Deleting files: only as AGENTS.md rule 7 says. Never rm / rmdir / del / rd.
9. Reply to the owner in Iraqi Arabic; code, comments, commits and docs in English.

## 1. Read first (code)
- crates/mapstitch-core/src/matching.rs — measure_offset: pyramid 8x -> 4x -> 2x with
  integral-image ZNCC, full-size refine; min overlap: min_ov4 / min_ov2 (10 % of the frame at that
  level) and min_ov1 / min_oh1 (16 px); MIN_CONTRAST_STD, MIN_CONFIDENT_SCORE.
- crates/mapstitch-core/src/still.rs — frame_difference (use it to pick still frames).
- crates/mapstitch-core/tests/matching.rs, tests/common/mod.rs — synthetic cases.
- crates/mapstitch-core/src/bmp.rs — encode_bmp (24-bit, bottom-up).
- apps/desktop/src-tauri/src/commands.rs (save_test_frame, find_fitting_calibration), paths.rs,
  events.rs; apps/desktop/src/features/window-picker/ (game card), src/lib/ipc.ts,
  src/platform/mock.ts, src/lib/strings.ts.

## 2. Stage A items (no real frames needed)

 P2B-REV-1  Save test frame uses the level the owner picks: an L1 / L2 choice next to the buttons on
            the game card (default: the last level calibrated for this window), passed as
            save_test_frame({ windowId, level }); the shell looks up only that level's calibration
            (full client if none fits, as today). The choice is remembered in the config file.
            Targets: vitest with the mock: L1 picked -> L1 crop size, L2 picked -> L2 crop size, no
            calibration for the level -> full client; the Rust lookup unit-tested per level.

 P1B-REC    "Record frames" on the game card (same level choice; disabled while offline or when the
            level has no fitting calibration). start_recording({ windowId, level }) starts a
            background thread that grabs the calibrated crop every 250 ms (no still wait) and
            writes NNNN.bmp plus one line per frame in frames.csv (index, elapsed ms) into
            <recordings_dir>/<yyyymmdd-hhmmss>_<level>/ (recordings_dir() in paths.rs: the repo's
            recordings/ in debug builds, like output_dir). stop_recording() ends it; it also ends
            by itself at 300 frames, when the game window closes, or on an error. Events
            recording-progress { frames, folder } and recording-finished { frames, folder, reason }.
            The card shows "Recording — 42 frames", a Stop button, and the folder when done.
            Targets: core/shell unit test of the loop with a fake FrameSource and fake clock
            (interval, frame cap, stop flag, file names); vitest for the mock events and button
            states (offline, not calibrated, recording); EN + AR; guards pass. Report the measured
            grab time per frame and the folder size of a 300-frame L2 recording (expected about
            1.6 MB per frame).

 P1A-REV-1  Minimum overlap is too small: a thin edge overlap can win falsely on real maps.
            Fix: require an overlap of at least 25 % of the frame width and height (as a
            parameter with that default) at every level. Targets: a new synthetic test where a
            thin-overlap false peak exists and the true offset (overlap >= 35 %) wins; all P1A
            tests still green.

 P1A-REV-2  tests/matching.rs takes ~44 s in a debug build. Add
            [profile.dev.package.mapstitch-core] opt-level = 2 (and the same for test if needed) to
            the root Cargo.toml. Target: report the debug run time before / after (expected < 10 s).

 P1B-BMP    Pure `decode_bmp(&[u8]) -> Result<Frame>` in core (24- and 32-bit, uncompressed,
            bottom-up and top-down); used by tests to read real frames.
            Targets: round-trip with encode_bmp for odd widths (row padding) and a padded-stride
            frame; truncated / wrong-magic / compressed input -> Error::Invalid.

 P4A-REV-1  One BMP decoder: DiskTileStore (crates/mapstitch-win/src/disk_store.rs) uses the core
            decode_bmp; delete its private copy. Target: `git grep "fn decode_bmp"` finds one;
            disk_store tests still pass.

 P4A-REV-2  Add viewer/LICENSE-openseadragon.txt (full BSD-3 text of the 6.1.1 release) and make
            install_viewer (crates/mapstitch-win/src/viewer.rs) copy it. Target: the viewer test
            checks the file exists in the installed folder.

End of stage A: run the checks (section 4), write the stage A hand-off, give the owner the
"Owner, between stage A and stage B" steps in Iraqi Arabic (they are in the card file
docs/prompts/P1B-matcher-real-frames.md above the text block), and stop. Wait for the owner to say
"continue with stage B" with the recording folders.

## 3. Stage B items (on the owner's recordings)

 P1B-REAL   #[ignore] test `real_recordings` that reads every recording folder listed in env var
            MAPSTITCH_RECORDINGS (semicolon-separated; the owner gives the names):
            - keep only still frames (frame_difference to both neighbours <= 1.5);
            - step pairs: consecutive still frames, expected offset 0, search +/- 40 % of the frame;
            - long pairs: frames whose summed step offset is 25–40 % of the frame on the moving
              axis, expected = that sum, search +/- 30 %;
            - prints one line per pair: set, frames, offset, score, confident.
            Targets (L2 middle set first, then L1):
            - every step pair and every long pair confident;
            - reverse check: offset(A->B) + offset(B->A) within +/-1 px on both axes;
            - chain check: a long pair A->C equals A->B + B->C (B a still frame between them, both
              matched directly) within +/-2 px;
            - writes recordings\out\<set>-<a>-<b>-overlay.bmp (50 % blend of the two frames placed
              at the measured offset) for 5 long pairs per set — no visible doubling.
            The plain-ground L2 set and recordings\hard\L2-top-edge\ are reported (confident rate,
            worst errors) but have no pass target. If the matcher fails on the middle sets (flat
            ground, repeated icons, banners), improve it (for example score on gradients / edges
            instead of raw intensity, weight high-detail blocks, or reject matches driven by a
            region that is identical in both frames at offset 0) and keep every synthetic target
            green.

 P1B-FIX    Commit ONE small regression fixture: a crop of one real L2 long pair (each image
            <= 200 KB, no player names or chat visible) in crates/mapstitch-core/tests/fixtures/
            with its measured offset, and a normal (not ignored) test that checks it within +/-1 px.
            Update tests/fixtures/README.md (source, crop, offset).

 P1B-DOCS   plan.md phase 1 row with the measured numbers; README section "Record frames".

Out of scope: snake planner, drag input, global solve, stitching, capture runs.

## 4. Checks and hand-off (end of each stage)
After the owner's build OK:
  cargo fmt --check
  cargo clippy --workspace --all-targets -- -D warnings
  cargo test --workspace
  cargo test -p mapstitch-core --release -- --ignored --nocapture   (stage B: real recordings + speed)
  cd apps/desktop; pnpm lint; pnpm test; pnpm build
Hand-off to the owner (in Iraqi Arabic, code names in English):
  - worktree path + branch, `git log --oneline main..HEAD`
  - per item: done / deferred (with the reason)
  - the failing-test output you captured before each fix
  - stage A: grab time per frame, recording folder size, debug test time before / after,
    dev:web check of the game card (EN + AR, 1280x800 and 720x520)
  - stage B: the pairs table per set, the worst reverse and chain errors per level, confident
    rates of the hard sets, the overlay file paths for the owner to open, release speed of the
    synthetic benchmark
  - the check lines with their result
  - what is left
Then stop. Do not merge.
```
