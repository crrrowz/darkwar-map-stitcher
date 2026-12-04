# Prompts (task cards)

Each card is a self-contained prompt for a task agent (Antigravity / Gemini, Claude Code, Codex).
The owner pastes the text block of a card into the agent. The agent works in its own branch and
worktree, asks the owner before every Rust build and every new dependency, and ends with a
hand-off; the reviewer checks it before anything is merged. Fix rounds are `<ID>b`, `<ID>c`.
Finished cards are removed from this folder (they stay in git history).

## Order to the first full map

```
now:        owner checks the survey on the live game (F9 / focus / mouse stops, L1 width + height
            twice within 1 %, zoom warning) and opens the real L2 strip in Chrome
then:       P3B (full run from the survey, rectified keyframes, coverage, stitch) -> first L1 map
then:       phase 5 (L2 at scale, L1/L2 layers), phase 6 (polish)
```

## Open

| ID  | Card | Phase | Status |
|-----|------|-------|--------|
| P3B | [Full run from the survey + keyframes + coverage + stitch](P3B-full-run.md) | 3b | ready after fix/survey-rectify; D22 one Run button does survey + capture; carries P1C-REV-1 (no banners) and FIX-SURVEY-1 |

## Planned (not written yet)

| ID  | Card | Carries review notes |
|-----|------|----------------------|
| P5A | L2 capture at scale, L1/L2 layers in the viewer | — |
| P6A | Polish: resume after interruption, PNG export, release output folder | **P2A-REV-2:** `paths::output_dir()` writes next to the exe in release builds, which fails under Program Files; move release output to a user folder (Pictures or Documents). |

## Owner decisions recorded in cards

- 2026-12-04: capture works like a video with a survey first (D19): width and height passes measure
  the map, then the full run plans columns from that size and keeps one keyframe per spot.
- 2026-12-04: zoom levels are repeatable steps (D20): L1 = farthest out; L2 = farthest step that
  still shows the loot view.
- 2026-12-04: real frames for the matcher come from a recorder in the app (a 250 ms stream of the
  calibrated crop while the owner moves the map by hand), not hand-saved pairs or a video file.
- 2026-12-04: the app targets one game; the picker shows only the game window (process name
  setting, default `DarkWar.exe`), with online / offline status and automatic re-detection.

## Done

| ID  | Card | Merged |
|-----|------|--------|
| P1A | Offset matcher in the core (synthetic fixtures) | 2026-12-04, merge `27d34ee` |
| P2A | Real window list + capture of the game window | 2026-12-04, merge `e18d755` (owner confirmed a correct capture) |
| P2B | Calibration box + still frames + game finder | 2026-12-04, merge `8737d3a` (owner checked crops and a cropped test frame on the live game) |
| P4A | Stitch solver + tile pyramid + offline viewer | 2026-12-04, merge `8737d3a`; viewer canvas-drawer fix `19d4d85` |
| P1B | Frame recorder + matcher on real recordings | stage A 2026-12-04 merge `ce19ea1`; stage B 2026-12-04 merge `4e9c15f` (main sets pass; lead found 10–25 px perspective doubling in the overlays -> P1C) |
| P1C | Perspective rectification, nearest-centre seams, honest confidence | 2026-12-04, merge `b3262bc` (lead checked rectified overlays and the real L2 strip by eye: no doubling) |
| P3A | Live stream, mouse drag with stop safety, map survey | 2026-12-04, merge `bd9b3c0` (conflicts with P1C resolved by the lead; after the merge: clippy 0 warnings, 119 Rust + 29 UI tests; owner's live checks pending) |
