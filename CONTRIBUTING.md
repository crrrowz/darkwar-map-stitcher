# Contributing to Map Stitcher

Thanks for your interest in contributing to **Map Stitcher**!

## Core Principles

Before opening a PR, please read:
- [`docs/planning/README.md`](docs/planning/README.md) — quick overview of phases, architecture, and completed work.
- [`docs/planning/decisions.md`](docs/planning/decisions.md) — architectural and product decisions (especially **D2** pure core, **D3** viewing-aid boundary, **D12** stack).

In particular:
1. **Viewing aid only (D3):** Never add game memory reading, DLL injection, network interception, or game automation beyond panning the map.
2. **One core, many shells (D2, D12):**
   - `crates/mapstitch-core` must stay **100% pure** (no `windows`, `tauri`, `std::fs`, network, or real clock imports — only traits in `ports.rs`).
   - `crates/mapstitch-win` implements Windows adapters (`FrameSource`, `Pointer`, `TileStore`, `Clock`, `EventSink`).
   - `apps/desktop/src/` calls backend commands only through `src/lib/ipc.ts`; only `src/platform/` imports `@tauri-apps/*`.
   - UI copy lives in `apps/desktop/src/lib/strings.ts` with matching English and Arabic keys, and CSS uses logical properties (`margin-inline`, `padding-block`, etc.) for RTL support.
   - Enforced automatically by `crates/mapstitch-core/tests/purity_guard.rs` and `apps/desktop/src/guards.test.ts`.
3. **New dependencies:** Keep dependencies minimal; discuss any new crate or npm package in an issue before adding it (and document approved ones in `docs/planning/decisions.md`).

## Development Workflow

1. **Branch / worktree per change:** Create a feature or fix branch from `main` (or an isolated `git worktree` if working on multiple changes).
2. **Test first:**
   - Core logic belongs in `crates/mapstitch-core` with unit tests or small cropped fixture tests in `crates/mapstitch-core/tests/fixtures/`.
   - Never commit full captures (`output/`), raw recordings (`recordings/`), local map backups (`backups/`), published pyramids (`site/maps/*/`), or frames showing player names/chat in test fixtures.
   - Published maps live exclusively on the single-commit orphan `gh-pages` branch managed by `scripts/publish-map.ps1` ([D27](docs/planning/decisions.md)); `main` keeps only the static `site/` viewer UI and empty `site/maps/index.json`.
   - For Windows-only changes (`crates/mapstitch-win`), include clear manual verification steps in your PR description.
3. **Small, focused commits:** Keep PRs scoped to one bug or feature.

## Running Checks Locally

All checks below must pass before merging:

```powershell
# Rust (use -j 4 / CARGO_BUILD_JOBS=4 to keep CPU/RAM load reasonable on Windows)
$env:CARGO_BUILD_JOBS = "4"
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# Desktop UI (from apps/desktop or via root shortcuts)
pnpm --dir apps/desktop lint
pnpm --dir apps/desktop test
pnpm --dir apps/desktop build
```

> **Note for AI agents:** If you are an AI coding agent working in this repository, read [`AGENTS.md`](AGENTS.md) first and follow its session rules (including asking the owner before compiling Rust on their local machine).

## Pull Requests

1. Target `main` with a clear title and summary of what changed and why.
2. Include the output of the checks above (and any manual Windows test steps if applicable).
3. Update `CHANGELOG.md` under `[Unreleased]` for user-visible changes.
