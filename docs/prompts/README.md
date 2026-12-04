# Prompts (task cards)

Each card is a self-contained prompt for a task agent (Antigravity / Gemini, Claude Code, Codex).
The owner pastes the text block of a card into the agent. The agent works in its own branch and
worktree, asks the owner before every Rust build and every new dependency, and ends with a
hand-off; the reviewer checks it before anything is merged. Fix rounds are `<ID>b`, `<ID>c`.

| ID  | Card | Phase | Status |
|-----|------|-------|--------|
| P1A | [Offset matcher in the core (synthetic fixtures)](P1A-offset-matcher.md) | 1 | ready (needs phase 0 committed on main) |
| P2A | [Real window list + capture of the game window](P2A-window-list-capture.md) | 2 | ready after P1A (needs `windows` crate OK) |

Next cards (not written yet): P2B calibration box, P3A drag + snake planner + stop hotkey,
P1B matcher on real frames from the owner's recordings.
