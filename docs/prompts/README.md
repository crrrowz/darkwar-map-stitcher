# Prompts (task cards)

Each card is a self-contained prompt for a task agent (Antigravity / Gemini, Claude Code, Codex).
The owner pastes the text block of a card into the agent. The agent works in its own branch and
worktree, asks the owner before every Rust build and every new dependency, and ends with a
hand-off; the reviewer checks it before anything is merged. Fix rounds are `<ID>b`, `<ID>c`.
Finished cards are removed from this folder (they stay in git history).

## Order to the first full map

```
now:            P2B (calibration, game finder)  ||  P4A (stitch + viewer, synthetic)   <- two agents in parallel
after P2B:      owner captures frame pairs  ->  P1B (matcher on real frames)
after P2B+P1B:  P3A (auto drag + snake + stop)  ->  owner runs L1  ->  first stitched map
then:           phase 5 (L2 at scale, L1/L2 layers), phase 6 (polish)
```

## Open

| ID  | Card | Phase | Status |
|-----|------|-------|--------|
| P2B | [Calibration box + still frames + game finder (DarkWar.exe only, online/offline)](P2B-calibration-still-frame.md) | 2 | ready to send |
| P4A | [Stitch solver + tile pyramid + offline viewer](P4A-stitch-pyramid-viewer.md) | 4 | ready to send (parallel with P2B; asks for an encoder + OpenSeadragon OK) |
| P1B | [Offset matcher on real frames of the game](P1B-matcher-real-frames.md) | 1 | waits for P2B + the owner's frame pairs; carries P1A-REV-1, P1A-REV-2 |
| P3A | [Automatic drag + snake path + edge detection + emergency stop](P3A-auto-drag-snake.md) | 3 | waits for P2B + P1B; carries P2A-REV-3 |

## Planned (not written yet)

| ID  | Card | Carries review notes |
|-----|------|----------------------|
| P5A | L2 capture at scale, L1/L2 layers in the viewer | — |
| P6A | Polish: resume after interruption, PNG export, release output folder | **P2A-REV-2:** `paths::output_dir()` writes next to the exe in release builds, which fails under Program Files; move release output to a user folder (Pictures or Documents). |

## Owner decisions recorded in cards

- 2026-12-04: the app targets one game; the picker shows only the game window (process name
  setting, default `DarkWar.exe`), with online / offline status and automatic re-detection every
  2–3 s (P2B-GAME).

## Done

| ID  | Card | Merged |
|-----|------|--------|
| P1A | Offset matcher in the core (synthetic fixtures) | 2026-12-04, merge `27d34ee` (lead re-ran checks: max error 0 px, release 49.74 ms) |
| P2A | Real window list + capture of the game window | 2026-12-04, merge `e18d755` (lead re-ran checks: 49 Rust + 12 UI tests; owner confirmed a correct capture of the real game). P2A-REV-1 (CRLF breaks `pnpm lint` in fresh worktrees) fixed by the lead with `.gitattributes`. |
