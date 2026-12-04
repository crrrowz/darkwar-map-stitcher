# Prompts (task cards)

Each card is a self-contained prompt for a task agent (Antigravity / Gemini, Claude Code, Codex).
The owner pastes the text block of a card into the agent. The agent works in its own branch and
worktree, asks the owner before every Rust build and every new dependency, and ends with a
hand-off; the reviewer checks it before anything is merged. Fix rounds are `<ID>b`, `<ID>c`.
Finished cards are removed from this folder (they stay in git history).

## Order to the first full map

```
now:            P1B stage A (recorder)  ->  owner records frames  ->  P1B stage B
after P1B:      P3A (auto drag + snake + stop)  ->  owner runs L1  ->  first stitched map
then:           phase 5 (L2 at scale, L1/L2 layers), phase 6 (polish)
```

## Open

| ID  | Card | Phase | Status |
|-----|------|-------|--------|
| P1B | [Frame recorder + offset matcher on real frames](P1B-matcher-real-frames.md) | 1 | ready to send (stage A: recorder + fixes; owner records; stage B: matcher on the recordings); carries P1A-REV-1, P1A-REV-2, P2B-REV-1, P4A-REV-1, P4A-REV-2 |
| P3A | [Automatic drag + snake path + edge detection + emergency stop](P3A-auto-drag-snake.md) | 3 | waits for P1B; carries P2A-REV-3 |

## Planned (not written yet)

| ID  | Card | Carries review notes |
|-----|------|----------------------|
| P5A | L2 capture at scale, L1/L2 layers in the viewer | — |
| P6A | Polish: resume after interruption, PNG export, release output folder | **P2A-REV-2:** `paths::output_dir()` writes next to the exe in release builds, which fails under Program Files; move release output to a user folder (Pictures or Documents). |

## Owner decisions recorded in cards

- 2026-12-04: real frames for the matcher come from a recorder in the app (a 250 ms stream of the
  calibrated crop while the owner moves the map by hand), not hand-saved pairs or a video file (P1B-REC).
- 2026-12-04: the app targets one game; the picker shows only the game window (process name
  setting, default `DarkWar.exe`), with online / offline status and automatic re-detection every
  2–3 s (P2B-GAME).

## Done

| ID  | Card | Merged |
|-----|------|--------|
| P1A | Offset matcher in the core (synthetic fixtures) | 2026-12-04, merge `27d34ee` (lead re-ran checks: max error 0 px, release 49.74 ms) |
| P2A | Real window list + capture of the game window | 2026-12-04, merge `e18d755` (lead re-ran checks: 49 Rust + 12 UI tests; owner confirmed a correct capture of the real game). P2A-REV-1 (CRLF breaks `pnpm lint` in fresh worktrees) fixed by the lead with `.gitattributes`. |
| P2B | Calibration box + still frames + game finder | 2026-12-04, merge `8737d3a` via `feat/p2b-p4a-unified` (lead re-ran: clippy clean, 77 Rust + 20 UI tests; owner's manual game check pending) |
| P4A | Stitch solver + tile pyramid + offline viewer | 2026-12-04, same merge `8737d3a` (synthetic 6000x4000 end-to-end, 184 MiB, 6.45 s; owner's Chrome check pending) |
