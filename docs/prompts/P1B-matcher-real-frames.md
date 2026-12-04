# Prompt — P1B: offset matcher on real frames of the game

Status: **P2B is merged; waits for the owner's frame pairs** (see "Owner first" below).
Written: 2026-12-04. Phase 1 of `docs/planning/plan.md` (done when: offsets between real frames
are measured within ±2 px). Heavy builds: yes (owner's OK each time). New dependency: none expected.
API change: none (matcher internals, a pure BMP decoder for tests, a dev profile setting).

Reviewer notes:
- The owner's L2 screenshots show mostly flat olive ground with sparse small icons (rocks, trees,
  mines), many of them identical. Harder than the synthetic frames: low texture plus repeated
  icons. Expect to tune the matcher, not just to test it.
- P4A-REV-1: P4A added a private `decode_bmp` in crates/mapstitch-win/src/disk_store.rs; P1B-BMP
  adds the real one in core. Keep one decoder.
- P4A-REV-2: viewer/openseadragon.min.js is BSD-3 but its licence text is not shipped.
- P2B-REV-1: `save_test_frame` (apps/desktop/src-tauri/src/commands.rs, find_fitting_calibration)
  always tries the L2 calibration first, then L1; the app cannot know the game's zoom, so an L1
  frame is cut with the L2 box. Until this is fixed the owner captures only the L2 set.
- No ground truth exists for real pairs, so the targets are consistency checks (reverse and chain)
  plus a blended overlay the owner looks at.

## Owner first (before sending this card)
With P2B merged, in the main checkout: `pnpm tauri dev`, open the game, calibrate the crop for the
level. Capture the **L2 set only** now (Save test frame always uses the L2 box until P2B-REV-1
is fixed); the L1 set comes after this card is merged:
1. Save test frame. 2. Drag the map **by hand** about a quarter of the box to the left (the view
moves right), let it settle. 3. Save test frame. Repeat steps 2–3 five times (6 frames, one row).
4. Drag up a quarter of the box (the view moves down) and do one more Save.
Then create `recordings\pairs\L2-right\` in the main checkout and move the BMPs
there in capture order (`L1-right\` later), named `01.bmp`, `02.bmp`, … (recordings/ is git-ignored: other players'
names stay private).

```text
You are working on Map Stitcher: a Windows desktop app (Rust Cargo workspace + Tauri 2 +
React/TypeScript) that drags the world map of the game Dark War Survival, captures screenshots and
stitches them into a deep-zoom map. Main checkout:
D:\files\Contracted projects\IdeaProjects\DarkWar-map-in-onepohto

CARD P1B — prove and tune the offset matcher on real frames of the game captured by the owner.
Branch feat/p1b-real-frames, worktree ..\DarkWar-map-in-onepohto-wt\p1b-real-frames, from main:
  git worktree add ..\DarkWar-map-in-onepohto-wt\p1b-real-frames -b feat/p1b-real-frames main
Work only inside that worktree.

## 0. Rules (fixed, read before anything else)
1. Read in full, before any change: AGENTS.md (project rules), CLAUDE.md (it imports AGENTS.md),
   docs/planning/plan.md (§2 Owner notes first, then §5 "Offset" and "Global solve"),
   docs/planning/decisions.md (D5 no OpenCV, D8, D10), and docs/prompts/README.md. If any rule
   conflicts with this card, stop and ask the owner.
2. BUILDS NEED THE OWNER'S OK, EVERY TIME. Before any command that compiles Rust
   (cargo build / check / test / clippy / run, tauri dev / build) write to the owner in chat
   "may I build now?" and wait for a clear yes. One yes covers one batch. Run with
   CARGO_BUILD_JOBS=4, one build at a time. Reading, editing and cargo fmt need no OK.
3. No new dependency (D5: pure Rust). If you think one is needed, stop and ask the owner.
4. Never: merge into main, push, commit on main, touch other worktrees or branches, start a capture
   run, commit the owner's real frames (only the one small fixture allowed in P1B-FIX).
5. mapstitch-core stays pure (tests/purity_guard.rs); tests may read files, core src may not.
6. Test first: write the failing test for each item, run it (after the build OK), keep the failing
   output for the hand-off, then the code. One commit per item id; commits in English.
   The synthetic tests from P1A (tests/matching.rs) must stay green after every change.
7. Deleting files: only as AGENTS.md rule 7 says. Never rm / rmdir / del / rd.
8. Reply to the owner in Iraqi Arabic; code, comments, commits and docs in English.

## 1. Read first (code)
- crates/mapstitch-core/src/matching.rs — measure_offset: pyramid 8x -> 4x -> 2x with
  integral-image ZNCC, full-size refine; min overlap: min_ov4 / min_ov2 (10 % of the frame at that
  level) and min_ov1 / min_oh1 (16 px); MIN_CONTRAST_STD, MIN_CONFIDENT_SCORE.
- crates/mapstitch-core/tests/matching.rs, tests/common/mod.rs — synthetic cases.
- crates/mapstitch-core/src/bmp.rs — encode_bmp (24-bit, bottom-up).
- Real pairs (git-ignored, outside your worktree):
  D:\files\Contracted projects\IdeaProjects\DarkWar-map-in-onepohto\recordings\pairs\<set>\NN.bmp
  Each set is one row captured in order; the view moved about a quarter of the frame between
  frames: "-right" sets move the view right (offset dx > 0), the last frame of a set moved down.

## 2. Items (each has a measured target)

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

 P1B-REAL   #[ignore] test `real_pairs` that reads every set under the folder in env var
            MAPSTITCH_REAL_PAIRS (default: the main checkout's recordings\pairs), matches each
            consecutive pair with an expected offset of a quarter of the frame in the set's
            direction and a search of +/- 30 % of the frame, and prints one line per pair: set,
            pair, offset, score, confident.
            Targets (L2 sets first, then L1):
            - every pair confident;
            - reverse check: offset(A->B) + offset(B->A) within +/-1 px on both axes;
            - chain check: offset(A->C) equals offset(A->B) + offset(B->C) within +/-2 px for every
              three consecutive frames;
            - writes recordings\pairs\out\<set>-<nn>-overlay.bmp (50 % blend of the two frames
              placed at the measured offset) for the owner to look at — no visible doubling.
            If the matcher fails on L2 (flat ground, repeated icons), improve it (for example score
            on gradients / edges instead of raw intensity, or weight high-detail blocks) and keep
            every synthetic target green.

 P1B-FIX    Commit ONE small regression fixture: a crop of one real L2 pair (each image <= 200 KB,
            no player names or chat visible) in crates/mapstitch-core/tests/fixtures/ with its
            measured offset, and a normal (not ignored) test that checks it within +/-1 px.
            Update tests/fixtures/README.md (source, crop, offset).

 P4A-REV-1  One BMP decoder: DiskTileStore (crates/mapstitch-win/src/disk_store.rs) uses the core
            decode_bmp from P1B-BMP; delete its private copy. Target: `git grep "fn decode_bmp"`
            finds one; disk_store tests still pass.

 P4A-REV-2  Add viewer/LICENSE-openseadragon.txt (full BSD-3 text of the 6.1.1 release) and make
            install_viewer (crates/mapstitch-win/src/viewer.rs) copy it. Target: the viewer test
            checks the file exists in the installed folder.

 P2B-REV-1  Save test frame uses the level the owner picks: an L1 / L2 choice next to the button on
            the game card (default: the last level calibrated for this window), passed as
            save_test_frame({ windowId, level }); the shell looks up only that level's calibration
            (full client if none fits, as today). Remembered in the config file. EN + AR strings.
            Targets: vitest with the mock: L1 picked -> L1 crop size, L2 picked -> L2 crop size,
            no calibration for the level -> full client; the Rust lookup unit-tested per level.
            This is the one UI change allowed in this card.

 P1B-DOCS   plan.md phase 1 row; note the measured numbers. After the merge the owner captures the
            L1 set; the real_pairs test then covers L1 too.

Out of scope: snake planner, global solve, stitching, capture or UI changes (except P2B-REV-1).

## 3. Checks and hand-off
Before the last commit (after the owner's build OK):
  cargo fmt --check
  cargo clippy --workspace --all-targets -- -D warnings
  cargo test --workspace
  cargo test -p mapstitch-core --release -- --ignored --nocapture   (real pairs + speed)
  cd apps/desktop; pnpm lint; pnpm test; pnpm build
Hand-off to the owner (in Iraqi Arabic, code names in English):
  - worktree path + branch, `git log --oneline main..HEAD`
  - per item: done / deferred (with the reason)
  - the failing-test output you captured before each fix
  - the real-pairs table (every pair: offset, score, confident), the worst reverse and chain
    errors per level, the overlay file paths for the owner to open, debug test time before /
    after, release speed of the synthetic benchmark
  - the check lines with their result
  - what is left
Then stop. Do not merge.
```
