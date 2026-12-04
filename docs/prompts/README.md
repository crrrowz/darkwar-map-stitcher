# Prompts (task cards)

Each card is a self-contained prompt for a task agent (Antigravity / Gemini, Claude Code, Codex).
The owner pastes the text block of a card into the agent. The agent works in its own branch and
worktree, asks the owner before every Rust build and every new dependency, and ends with a
hand-off; the reviewer checks it before anything is merged. Fix rounds are `<ID>b`, `<ID>c`.
Finished cards are removed from this folder (they stay in git history).

## Open

| ID  | Card | Phase | Status |
|-----|------|-------|--------|
| P2A | [Real window list + capture of the game window](P2A-window-list-capture.md) | 2 | ready (needs `windows` crate OK) |

## Planned (not written yet)

| ID  | Card | Carries review notes |
|-----|------|----------------------|
| P1B | Matcher on real frames from the owner's recordings (fixtures in `crates/mapstitch-core/tests/fixtures/`) | **P1A-REV-1:** minimum overlap in `measure_offset` is only 10 % of the frame at the coarse levels and 16 px at full size (`matching.rs`, `min_ov4` / `min_ov2` / `min_ov1`); a thin edge overlap can win falsely on real maps. Require about 25 % overlap and test it on real frames. **P1A-REV-2:** `tests/matching.rs` takes ~44 s in a debug build; add `[profile.dev.package.mapstitch-core] opt-level = 2` (or similar) to the root `Cargo.toml` so the test loop is fast. |
| P2B | Calibration box (crop rect) on a captured frame | — |
| P3A | Drag + snake planner + edge detection + stop hotkey / focus loss | — |

## Done

| ID  | Card | Merged |
|-----|------|--------|
| P1A | Offset matcher in the core (synthetic fixtures) | 2026-12-04, merge `27d34ee` (lead re-ran checks: max error 0 px, release 49.74 ms) |
