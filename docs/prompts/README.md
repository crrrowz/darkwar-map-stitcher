# Prompts (task cards)

Each card is a self-contained prompt for a task agent (Antigravity / Gemini, Claude Code, Codex).
The owner pastes the text block of a card into the agent. The agent works in its own branch and
worktree, asks the owner before every Rust build and every new dependency, and ends with a
hand-off; the reviewer checks it before anything is merged. Fix rounds are `<ID>b`, `<ID>c`.
Finished cards are removed from this folder (they stay in git history).

## Open (send in this order)

| ID  | Card | Phase | Status |
|-----|------|-------|--------|
| P2B | [Calibration box + still-frame check + cropped still frames](P2B-calibration-still-frame.md) | 2 | ready to send |
| P1B | [Offset matcher on real frames of the game](P1B-matcher-real-frames.md) | 1 | waits for P2B merged + the owner's frame pairs (steps in the card); carries P1A-REV-1, P1A-REV-2 |

## Planned (not written yet)

| ID  | Card | Carries review notes |
|-----|------|----------------------|
| P3A | Drag (SendInput) + snake planner + edge detection + stop hotkey / focus loss | **P2A-REV-3:** `capture_wgc` builds a new D3D device and capture session for every frame (`crates/mapstitch-win/src/capture.rs`); a capture run must keep one session open between frames. |
| P6x | Polish | **P2A-REV-2:** `paths::output_dir()` writes next to the exe in release builds, which fails under Program Files; move release output to a user folder (Pictures or Documents). |

## Done

| ID  | Card | Merged |
|-----|------|--------|
| P1A | Offset matcher in the core (synthetic fixtures) | 2026-12-04, merge `27d34ee` (lead re-ran checks: max error 0 px, release 49.74 ms) |
| P2A | Real window list + capture of the game window | 2026-12-04, merge `e18d755` (lead re-ran checks: 49 Rust + 12 UI tests; owner confirmed a correct capture of the real game). P2A-REV-1 (CRLF breaks `pnpm lint` in fresh worktrees) fixed by the lead with `.gitattributes`. |
