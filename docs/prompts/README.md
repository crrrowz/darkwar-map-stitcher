# Prompts (task cards)

Each card is a self-contained prompt for a task agent (Antigravity / Gemini, Claude Code, Codex).
The owner pastes the text block of a card into the agent. The agent works in its own branch and
worktree, asks the owner before every Rust build and every new dependency, and ends with a
hand-off; the reviewer checks it before anything is merged. Fix rounds are `<ID>b`, `<ID>c`.
Finished cards are removed from this folder (they stay in git history).

## Order to the first full map

```
now:        P1C (perspective rectify, seam rule, honest confidence)  ||  P3A (stream, drag, survey)
            -> owner opens the real stitched strip (P1C) and measures L1 width + height (P3A)
then:       P3B (full run from the survey, rectified keyframes, coverage, stitch) -> first L1 map
then:       phase 5 (L2 at scale, L1/L2 layers), phase 6 (polish)
```

## Open

| ID  | Card | Phase | Status |
|-----|------|-------|--------|
| P1C | [Perspective rectification + nearest-centre seams + honest confidence](P1C-perspective-rectify.md) | 1 | ready to send; carries P1B-REV-1..3, P4A-REV-3; owns matching.rs |
| P3A | [Live stream + mouse drag + stop safety + map survey](P3A-survey-stream.md) | 3a | ready to send (parallel with P1C; must not edit matching.rs); carries P2A-REV-3, P1B-REV-2 |
| P3B | [Full run from the survey + keyframes + coverage + stitch](P3B-full-run.md) | 3b | waits for P3A + P1C and a good L1 survey |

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
