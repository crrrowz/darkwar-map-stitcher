# Prompt — P1A: offset matcher in the core (synthetic fixtures)

Status: ready to send once phase 0 is committed on `main`. Written: 2026-12-04.
Phase 1 of `docs/planning/plan.md`. The owner's recordings are analysed separately later; this card
builds and proves the matcher on synthetic frames generated in tests, so it does not wait for them.
Pure core only. Heavy builds: yes (cargo, owner's OK each time). New dependencies: none allowed
(D5: pure Rust, no OpenCV; no image crates). Public API change: new core module only.

```text
You are working on Map Stitcher: a Windows desktop app (Rust Cargo workspace + Tauri 2 +
React/TypeScript) that drags the world map of the game Dark War Survival, captures screenshots and
stitches them into a deep-zoom map. Main checkout:
D:\files\Contracted projects\IdeaProjects\DarkWar-map-in-onepohto

CARD P1A — build the offset matcher in mapstitch-core: given two frames of the map, measure how far
the view moved, with tests on synthetic frames.
Branch feat/p1a-offset-matcher, worktree
..\DarkWar-map-in-onepohto-wt\p1a-offset-matcher, from main:
  git worktree add ..\DarkWar-map-in-onepohto-wt\p1a-offset-matcher -b feat/p1a-offset-matcher main
Work only inside that worktree.

## 0. Rules (fixed, read before anything else)
1. Read in full, before any change: AGENTS.md (project rules), CLAUDE.md (it imports AGENTS.md),
   docs/planning/plan.md (§2 Owner notes first, then §4 Architecture and §5 Capture & stitching
   details), docs/planning/decisions.md. If any rule conflicts with this card, stop and ask the owner.
2. BUILDS NEED THE OWNER'S OK, EVERY TIME. Before any command that compiles Rust
   (cargo build / check / test / clippy / run, tauri dev / build) write to the owner in chat
   "may I build now?" and wait for a clear yes. One yes covers one batch. Run with
   CARGO_BUILD_JOBS=4, one build at a time. The owner may be playing; a build can freeze the PC.
   Reading files, editing, cargo fmt and pnpm lint need no OK.
3. Never: merge into main, push, commit on main, touch other worktrees or branches, start a capture
   run, add a dependency (ask the owner first; a new dependency also needs a line in decisions.md).
4. mapstitch-core stays pure: no windows / tauri crates, no std::fs, std::net, std::env,
   SystemTime::now, Instant::now, thread::sleep in core src. tests/purity_guard.rs enforces this and
   must keep passing. Do not weaken the guard.
5. Test first: write the failing test for each item, run it (after the owner's OK), keep the failing
   output for the hand-off, then write the code. One commit per item id; commit messages in English.
6. Deleting files: only as AGENTS.md rule 7 says (Resolve-Path, check, Remove-Item -LiteralPath).
   Never rm / rmdir / del / rd.
7. Reply to the owner in Iraqi Arabic; code, comments, commits and docs in English.

## 1. Read first (code)
- crates/mapstitch-core/src/frame.rs — Frame: BGRA, 4 bytes/pixel, rows padded; step rows by
  stride(), never width*4.
- crates/mapstitch-core/src/geometry.rs — Offset { dx, dy }, Offset::is_near_zero (edge detection, D10).
- crates/mapstitch-core/src/error.rs — the one Error type (NotImplemented / Invalid / Port).
- crates/mapstitch-core/src/lib.rs — module list and re-exports.
- plan.md §5 "Offset": downscale, grayscale, normalized cross-correlation in a window around the
  expected offset, refine at full size; moving things (troops, water, clouds) handled by robust
  scoring.

## 2. Items (each has a measured target)

 P1A-GRAY   Frame helpers in core: to grayscale (one byte or f32 per pixel, your choice) and
            downscale by an integer factor (box average), both stride-aware.
            Targets: unit tests with a padded-stride frame (stride > width*4) prove padding bytes
            are never read; downscale of a 1600x800 frame by 4 gives 400x200; a frame of one
            colour stays one value.

 P1A-SYNTH  Test-only generator of synthetic map frames (in tests/ or #[cfg(test)], not in the
            public API): a large deterministic "world" image (seeded noise + sharp shapes:
            rectangles, lines, dots) and a function that cuts a W x H view at (x, y), returning a
            Frame with padded stride. Variants: (a) plain; (b) "moving things": 5 % of the view area
            changed between the two views in random patches; (c) periodic texture with period
            64 px (repetitive grass); (d) near-flat (very low contrast).
            Target: same seed -> byte-identical frames (test).

 P1A-MATCH  New core module `matching` with
              pub fn measure_offset(prev: &Frame, next: &Frame, expected: Offset, search: Size)
                  -> Result<OffsetMatch>
              pub struct OffsetMatch { pub offset: Offset, pub score: f32, pub confident: bool }
            Meaning of offset (write it in the doc comment): the pixel at (x, y) in `next` shows
            the same map point as the pixel at (x + dx, y + dy) in `prev`; i.e. how far the view
            moved over the map. The true offset lies within expected +/- search/2 on each axis.
            Errors: different frame sizes or empty search -> Error::Invalid.
            Approach is yours (coarse-to-fine on downscaled grayscale, then refine at full size;
            score only the overlapping area; zero-mean normalised score). No new crates.
            Targets, all on 1600x800 views from P1A-SYNTH:
            - plain: >= 30 known offsets (right, left, down, up, diagonal, small, and up to 65 %
              of the view width / height) -> |error| <= 1 px on both axes, every case.
            - moving things (b): |error| <= 2 px, every case.
            - periodic (c) with `expected` within +/-20 px of the truth: |error| <= 1 px.
            - zero move (same view twice, and with (b) noise): offset.is_near_zero(2) is true —
              this is how map edges are detected (D10).
            - near-flat (d): confident == false.
            - speed: one 1600x800 pair with search 960x480 in a release build measured by an
              #[ignore] test that prints the time; target <= 200 ms. Report the number (it needs
              `cargo test --release -- --ignored`, so ask for the build OK first).

 P1A-DOCS   plan.md: mark phase 1 "matcher on synthetic frames done; real fixtures from the
            owner's recordings pending". Add crates/mapstitch-core/tests/fixtures/README.md that
            says real cropped frames from the recordings will go here (small, cropped, no player
            names).

Out of scope: snake planner, stitching, capture, UI, Tauri commands, real recording frames.

## 3. Checks and hand-off
Before the last commit (after the owner's build OK):
  cargo fmt --check
  cargo clippy --workspace --all-targets -- -D warnings
  cargo test --workspace
UI untouched, so pnpm checks are not needed unless you changed apps/desktop.
Hand-off to the owner (in Iraqi Arabic, code names in English):
  - worktree path + branch, `git log --oneline main..HEAD`
  - per item: done / deferred (with the reason)
  - the failing-test output you captured before each fix
  - the measured numbers: max error per variant (a/b/c), zero-move result, near-flat
    confident value, release timing in ms
  - the three check lines with their result
  - what is left
Then stop. Do not merge.
```
