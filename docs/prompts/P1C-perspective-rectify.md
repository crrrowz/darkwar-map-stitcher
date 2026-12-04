# Prompt — P1C: perspective rectification + seam rule + honest confidence

Status: **ready to send.** Written: 2026-12-04. Phase 1 follow-up in `docs/planning/plan.md`
(done when: two overlapping real frames, rectified and placed at the measured offset, show no
doubling > 2 px anywhere in the overlap, and a stitched strip of a real recording opens in Chrome
with no visible seam). Heavy builds: yes. New dependency: none expected. API change: a perspective
record per level in the config file; a fit_perspective command.

Reviewer notes (from the P1B stage B review, 2026-12-04):
- P1B-REV-1 (the reason for this card): the lead opened the overlays in `recordings\out\`. The
  offsets are right at the frame centre, but away from it the frames double by 10–25 px: border
  lines appear twice and converge, icons appear twice (e.g. `20261204-153948_L2-0012-0014`,
  `-0000-0004`, `20261204-153802_L1-0007-0012`). The game camera is tilted: the ground is seen in
  perspective, so near rows (bottom) move more than far rows (top) for the same pan. No single
  shift aligns two whole frames, and stitching raw frames would leave seams and doubles. The P1B
  matcher models this only inside matching (block grid + `[1, u, v, v²]` fit at the centre);
  reverse / chain checks cannot see it.
- P1B-REV-2: on empty ground at the map edge (`20261204-153902_L2`, `recordings\hard\L2-top-edge`)
  the matcher returns wrong offsets (up to 409 px) marked confident. A wrong match must be marked
  unconfident instead.
- P1B-REV-3: matching.rs grew from 767 to 1721 lines. If matching on rectified frames works with
  plain translation, remove the compensation code that is no longer needed.
- P4A note: pyramid compose uses "newest tile wins" in overlaps (crates/mapstitch-core/src/
  pyramid.rs). Tall 3D icons (buildings, rocks) still differ slightly between views after
  rectification; taking each pixel from the tile whose centre is nearest hides that.

```text
You are working on Map Stitcher: a Windows desktop app (Rust Cargo workspace + Tauri 2 +
React/TypeScript) that drags the world map of the game Dark War Survival, captures screenshots and
stitches them into a deep-zoom map. Main checkout:
D:\files\Contracted projects\IdeaProjects\DarkWar-map-in-onepohto

CARD P1C — the game camera is tilted, so frames are in perspective. Measure that perspective once
per zoom level from the owner's recordings, rectify every frame to a top-down view, then match and
stitch by plain translation; take each map pixel from the nearest tile centre; make wrong matches
unconfident.
Branch feat/p1c-rectify, worktree ..\DarkWar-map-in-onepohto-wt\p1c-rectify, from main:
  git worktree add ..\DarkWar-map-in-onepohto-wt\p1c-rectify -b feat/p1c-rectify main
Work only inside that worktree. Run `pnpm install` in apps/desktop of the worktree first.

## 0. Rules (fixed, read before anything else)
1. Read in full, before any change: AGENTS.md, CLAUDE.md (it imports AGENTS.md),
   docs/planning/plan.md (§2 Owner notes, §5, §6 phase 1 row), docs/planning/decisions.md
   (D3, D5, D8, D10, D19, D20), docs/prompts/README.md and the reviewer notes at the top of
   docs/prompts/P1C-perspective-rectify.md. If any rule conflicts with this card, stop and ask.
2. BUILDS NEED THE OWNER'S OK, EVERY TIME ("may I build now?", wait for a clear yes; one yes = one
   batch; CARGO_BUILD_JOBS=4; one build at a time). Reading, editing, cargo fmt, pnpm need no OK.
3. No new dependency (D5: pure Rust, no OpenCV). If you think one is needed, stop and ask.
4. Never: merge into main, push, commit on main, touch other worktrees or branches, start any
   capture or drag, commit the owner's real frames (fixtures only as in P1C-FIX).
5. mapstitch-core stays pure (tests/purity_guard.rs): the perspective model, fitting, rectify,
   matching and the compose rule live in core; file I/O in tests and the shell only.
6. Test first: write the failing test for each item, run it (after the build OK), keep the failing
   output for the hand-off, then the code. One commit per item id; commits in English. All
   synthetic tests (tests/matching.rs, synth.rs, pyramid.rs) and the real fixture test stay green.
7. Deleting files: only as AGENTS.md rule 7 says. Never rm / rmdir / del / rd.
8. Reply to the owner in Iraqi Arabic; code, comments, commits and docs in English.

## 1. Read first (code and data)
- crates/mapstitch-core/src/matching.rs (block grid, `[1,u,v,v²]` fit, stationary-overlay
  suppression), tests/real_recordings.rs (still-frame selection, step / long pairs, overlays),
  tests/common/mod.rs (synthetic world), frame.rs, pyramid.rs, stitch.rs, calibration.rs.
- Real recordings (git-ignored, main checkout): recordings\20261204-153948_L2 (vertical, main L2),
  recordings\20261204-153802_L1 (horizontal, main L1), recordings\20261204-153902_L2 and
  recordings\20261204-153830_L1 (extra), recordings\hard\L2-top-edge (hard). Overlays from P1B in
  recordings\out\.

## 2. Items (each has a measured target)

 P1C-MODEL  Pure `Perspective` in core: the mapping between the ground plane and the crop for a
            camera tilted about the horizontal axis (a homography with few parameters: tilt,
            vertical position of the horizon / focal, optional small roll), with
            `to_ground(p)`, `to_screen(q)`, and `rectify(frame) -> Frame` (bilinear sampling,
            output size chosen so the frame centre keeps its scale). Identity = no change.
            Targets: round-trip to_screen(to_ground(p)) within 0.01 px; identity rectify equals
            the input; a synthetic world rendered through a known Perspective at 10 pans and then
            rectified matches the world pixel-for-pixel inside the view (mean abs error <= 1).

 P1C-FIT    Fit the Perspective from a recording: for still-frame pairs, measure block offsets
            across the overlap (reuse the P1B block grid), then fit the model so that after
            rectification every pair is a pure translation. Targets: synthetic (known parameters,
            +/-0.5 px noise) -> parameters recovered, residual <= 0.5 px; real main sets ->
            report the fitted parameters per level and the block residual before / after
            (expected: before 10–25 px at the edges, after <= 1.5 px rms, max <= 2 px).

 P1C-STORE  The fitted Perspective is saved per (level, client size) next to the calibration in the
            config file (with the date and the recording it came from); command
            fit_perspective({ folder, level }) runs P1C-FIT on a recording folder and saves it;
            the game card shows "Perspective: measured / not measured" per level and, after a
            recording finishes, a button "Measure perspective from this recording". EN + AR.
            Targets: (de)serialisation round-trip; vitest for the mock states.

 P1C-MATCH  Matching on rectified frames: measure_offset on rectified frames must pass the
            real_recordings targets of P1B on the main sets (all steps and long pairs confident,
            reverse <= 1 px, chain <= 2 px) using plain translation plus the stationary-overlay
            suppression. Then remove the perspective compensation that is no longer needed
            (P1B-REV-3). Targets: the P1B numbers on the main sets kept or better; report
            matching.rs line count before / after.

 P1C-EDGE   Honest confidence (P1B-REV-2): a match whose overlap is mostly flat ground, or whose
            best peak is not clearly better than the second, is unconfident. Targets: on
            20261204-153902_L2 and recordings\hard\L2-top-edge, no pair is confident with a reverse
            error > 3 px (wrong matches allowed, but never confident); main sets unchanged.

 P4A-REV-3  Compose rule in pyramid.rs: each output pixel comes from the source tile whose centre
            is nearest (in map coordinates), not from the newest tile. Targets: existing pyramid
            tests green; a new test with two overlapping tiles that differ in the overlap -> the
            seam lies on the midline between the centres (+/-1 px).

 P1C-DEMO   #[ignore] test `real_strip` that takes the still frames of the main L2 recording,
            rectifies them, chains their offsets, and writes a stitched map with the P4A pipeline
            (Stitcher + DiskTileStore + viewer) to <main checkout>\output\real-<set>-<date>\.
            Targets: solve residual <= 2 px; the owner opens index.html in Chrome and sees one
            continuous strip with no doubled lines or icons. Report the folder and its size.

 P1C-FIX    One small real regression fixture for rectification: a crop of one main-set pair
            (each <= 200 KB, no names or chat) with its fitted Perspective; a normal test checks the
            rectified pair aligns within 1 px at the top, centre and bottom of the overlap.

 P1C-DOCS   plan.md phase 1 row with the numbers; decisions.md D21 "frames are rectified before
            matching and stitching" with the measured parameters; README note.

Out of scope: survey, drag input, capture runs (P3A / P3B).

## 3. Checks and hand-off
After the owner's build OK:
  cargo fmt --check
  cargo clippy --workspace --all-targets -- -D warnings
  cargo test --workspace
  cargo test -p mapstitch-core --release -- --ignored --nocapture
  cd apps/desktop; pnpm lint; pnpm test; pnpm build
Hand-off to the owner (in Iraqi Arabic, code names in English):
  - worktree path + branch, `git log --oneline main..HEAD`
  - per item: done / deferred (with the reason)
  - the failing-test output you captured before each fix
  - fitted parameters per level; block residual before / after; P1B targets on rectified frames;
    hard-set confidence result; matching.rs lines before / after; real_strip folder, size, time
  - new overlays (rectified) for the same pairs as P1B, with their paths, for the owner to open
  - the check lines with their result
  - what the owner must open in Chrome, and what is left
Then stop. Do not merge.
```
