# Prompt — P3B: full capture run from the survey + keyframes + coverage map + stitch

Status: **ready to send after fix/survey-rectify is merged** (D22: Run does the survey itself) (keyframes are
rectified with the P1C perspective before they are stored and stitched). Written: 2026-12-04.
Phase 3b of `docs/planning/plan.md` (done when: the owner presses Run once and gets a complete
stitched L1 map that opens in Chrome with no seam > 2 px). Heavy builds: yes. New dependencies:
none expected. API change: start_capture / stop_capture become real; capture events flow; stitch
runs at the end.

The owner's design (D19): Run streams the crop and shows it live; the app moves the map column by
column (strokes that move the view down the column, one step sideways, strokes up the next column)
starting from the survey's top-left corner; from the stream it keeps **one keyframe per spot**
(every ~65 % of the crop, taken from a still moment between strokes), never several frames of the
same spot; the owner can press Stop at any time; the plan from the survey says where the map ends.

Owner decision D22 (read it first; it changes this card): **one Run button does everything.**
Run moves to the start corner, measures width and height itself (edge = the picture stops changing
after a stroke), then captures row by row and stitches. The perspective is fitted automatically
from Run's own frames. Record frames, Measure perspective and the separate Measure width / height
buttons go into an "Advanced" fold; the main screen shows only window status, calibration, Run,
Stop (F9), live preview, progress and the result. A new user must reach a finished map with:
pick window -> calibrate -> Run.

Reviewer notes carried in:
- FIX-SURVEY-1 (lead, merged before this card): the survey stopped after 1-3 strokes on the live
  game because raw tilted frames never matched over a full stroke. Now: edge = picture unchanged
  (DEFAULT_EDGE_UNCHANGED_THRESHOLD), unsure matches keep going (guessed step = last good step,
  total marked partial, gives up after DEFAULT_MAX_UNSURE_IN_ROW), and the survey rectifies when a
  saved perspective fits. P3B-RUN must use the same edge rule and the same rectification.
- FIX-SURVEY-2 (lead): the survey gave false "Zoom changed" stops: it compared the live frame
  with the reference frame of an older pass, taken at another spot of the tilted map. Survey
  passes no longer check zoom; a width pass replaces the reference. P3B-RUN does the zoom check
  only after it returns to the reference corner (same spot), and a game zoom step (D20) is far
  bigger than 3 %: treat "Inconclusive at the corner" as a zoom change too.
- P1C-REV-1: in the real stitched L2 strip (`output\real-20261204-153948_L2-20261204-222641`) game
  banners ("You got Lv.9 Boomer Spoils!") are baked into the map, once as a cut half banner. A
  keyframe must not contain a banner: detect the banner band (a dark horizontal strip that stays
  in place while the map moves; P1B's stationary-overlay detection finds it) and wait for a later
  still frame, or mask the band so compose takes those pixels from a neighbour keyframe.
  Target: a fake run with a synthetic banner shown on 3 keyframes -> no banner pixels in the
  composed map.

```text
You are working on Map Stitcher: a Windows desktop app (Rust Cargo workspace + Tauri 2 +
React/TypeScript) that drags the world map of the game Dark War Survival, captures screenshots and
stitches them into a deep-zoom map. Main checkout:
D:\files\Contracted projects\IdeaProjects\DarkWar-map-in-onepohto

CARD P3B — the full capture: plan a column-by-column path from the survey, stream and track,
keep one keyframe per spot, show live coverage, stop safely, then stitch and open the map.
Branch feat/p3b-full-run, worktree ..\DarkWar-map-in-onepohto-wt\p3b-full-run, from main:
  git worktree add ..\DarkWar-map-in-onepohto-wt\p3b-full-run -b feat/p3b-full-run main
Work only inside that worktree. Run `pnpm install` in apps/desktop of the worktree first.

## 0. Rules (fixed, read before anything else)
1. Read in full, before any change: AGENTS.md, CLAUDE.md, docs/planning/plan.md (§2, §3, §5),
   docs/planning/decisions.md (D3, D4, D8, D10, D14, D19, D20, D21), docs/prompts/README.md, and
   the notes at the top of docs/prompts/P3B-full-run.md. The finished P3A card is in git history:
   `git show bd9b3c0^2:docs/prompts/P3A-survey-stream.md`. If any rule conflicts with this card,
   stop and ask the owner.
2. BUILDS NEED THE OWNER'S OK, EVERY TIME ("may I build now?", wait for a clear yes; one yes = one
   batch; CARGO_BUILD_JOBS=4; one build at a time). Reading, editing, cargo fmt, pnpm need no OK.
3. THE APP DRIVES THE REAL MOUSE. Never start a run or any drag yourself. Every run stops on F9,
   focus loss, the owner moving the mouse, and any error, and always releases the button.
4. Input only as in D3 / P3A: drags inside the crop. No new dependency without the owner's OK.
5. Never: merge into main, push, commit on main, touch other worktrees or branches.
6. Boundaries as in P3A (core pure, adapters in mapstitch-win, I/O in the shell, UI via ipc.ts,
   EN + AR, logical CSS). Never hold the whole map in RAM: keyframes go to disk as they are taken.
7. Test first, one commit per item id, commits in English. Delete files only as AGENTS.md rule 7.
8. Reply to the owner in Iraqi Arabic; code, comments, commits and docs in English.

## 1. Read first (code)
- Everything P3A added: tracker, survey record, scale check, grid estimate, WinPointer, stop check,
  stream session, survey screen.
- crates/mapstitch-core/src/manifest.rs (Manifest, TileEntry, Link), solver.rs, pyramid.rs,
  stitch.rs; crates/mapstitch-win/src/disk_store.rs, viewer.rs; commands stitch / open_output.

## 2. Items (each has a measured target)

 P3B-PATH   Pure column path from the survey + crop: start at the reference corner, strokes down a
            column, one sideways step of ~65 % of the crop width, strokes up the next column, ...;
            the plan knows the column count and where each column ends. Targets: unit tests on a
            15 000 px square at 611 x 862: column count, every keyframe spot covered with >= 30 %
            overlap to its neighbours, directions alternate, every stroke inside crop minus margin.

 P3B-KEY    Pure keyframe rule on the tracker output: keep a frame when the tracked position has
            moved >= 65 % of the crop since the last keyframe of that column (or at a column start
            / end), choosing the nearest still frame; never two keyframes for the same spot.
            Links: each keyframe to the previous one in its column, and to the nearest keyframe of
            the previous column, each measured directly with measure_offset (expected from the
            tracked positions, search +/- 30 %).
            Targets: fake run over a synthetic world: keyframe count = the grid estimate +/- 1 per
            column; no two keyframes closer than 50 % of the crop; all links confident.

 P3B-RUN    Capturer::run: scale check -> go to the corner (match the reference frame) -> path ->
            stream + track -> keyframes to the TileStore (BMP) + links to the manifest -> events ->
            ends at the planned end, on Stop, or on any stop reason; the manifest is valid after
            every keyframe (a stop keeps what was taken).
            Targets: end-to-end test with fake ports (synthetic world 6000 x 4000, FakePointer with
            clamping and +/-3 px fling, fake clock): union of keyframes >= 99 % of the world, ends
            by itself, a stop at keyframe 5 leaves a clean manifest with 5 tiles; runs < 10 s debug.

 P3B-STITCH After the run (or on "Stitch" for a stopped run): Stitcher on the manifest -> pyramid ->
            viewer; StitchSummary shown. Target: the fake run's output folder opens with
            synthetic_end_to_end's checks (solve error <= 2 px).

 P3B-AUTO   Run without any prior step: if no survey fits, Run does the width and height passes
            first (D22), then the capture. If no perspective fits, fit it from the survey's settled
            frames (fit_perspective_from_frames) and save it, then rectify. Target: fake run from a
            fresh config (no survey, no perspective, tilted fake camera as in
            tests/survey_tilted.rs) ends with a stitched map, >= 99 % coverage, one Run call.

 P3B-UI     Run screen (one main button, D22; advanced tools folded away): live preview, a coverage mini-map (keyframe rectangles on the planned
            grid), "keyframe 120 / 252", column, elapsed / remaining minutes, Stop (F9 hint), the
            result (folder, keyframes, why it stopped: done / Stop / hotkey / focus lost / mouse
            moved / zoom changed / error), Stitch and Open in Chrome. Start disabled while offline,
            not calibrated, without a valid survey, or when the scale check fails. EN + AR.
            Targets: vitest with mock events for every stop reason; dev:web EN + AR at 1280x800 and
            720x520.

 P3B-DOCS   plan.md phase 3 row, README "Capture a map".

Out of scope: L2 at full scale and layers (phase 5), resume after interruption (phase 6).

## 3. Manual check to give the owner (write it in Iraqi Arabic in the hand-off)
At L1, with a fresh survey:
1. Run; after a few keyframes press F9 -> stops, mouse released, the folder has those keyframes.
2. Run and leave it: it covers the map column by column and ends by itself. Report the time,
   keyframes, columns, and whether it ever dragged outside the map area or clicked something.
3. Stitch -> Open in Chrome -> check the whole map for seams and missing patches.

## 4. Checks and hand-off
Same checks and hand-off shape as P3A (cargo fmt / clippy / test, pnpm lint / test / build), with
the numbers: keyframes vs estimate, coverage %, fake run time, real run time if the owner ran it.
Then stop. Do not merge.
```
