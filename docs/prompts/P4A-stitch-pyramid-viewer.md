# Prompt — P4A: stitch solver + tile pyramid + offline viewer

Status: ready to send (can run in parallel with P2B: different files except one line in
`crates/mapstitch-core/src/lib.rs`). Written: 2026-12-04. Phase 4 of `docs/planning/plan.md`
(done when: `index.html` shows the map with no seam > 2 px). Built and proven on synthetic tiles
first; P3A later feeds it real tiles. Heavy builds: yes. New dependencies: an image encoder for
pyramid tiles (JPEG or PNG) and the viewer library (OpenSeadragon, D9) — both need the owner's OK.

```text
You are working on Map Stitcher: a Windows desktop app (Rust Cargo workspace + Tauri 2 +
React/TypeScript) that drags the world map of the game Dark War Survival, captures screenshots and
stitches them into a deep-zoom map viewed offline in Chrome. Main checkout:
D:\files\Contracted projects\IdeaProjects\DarkWar-map-in-onepohto

CARD P4A — turn a grid of overlapping captured tiles plus measured offsets into one deep-zoom map:
solve tile positions, write a tile pyramid from disk, and ship an offline HTML viewer.
Branch feat/p4a-stitch, worktree ..\DarkWar-map-in-onepohto-wt\p4a-stitch, from main:
  git worktree add ..\DarkWar-map-in-onepohto-wt\p4a-stitch -b feat/p4a-stitch main
Work only inside that worktree.

## 0. Rules (fixed, read before anything else)
1. Read in full, before any change: AGENTS.md (project rules), CLAUDE.md (it imports AGENTS.md),
   docs/planning/plan.md (§2 Owner notes first, then §4 Architecture and §5 "Global solve",
   "Compose", "Viewer"), docs/planning/decisions.md (D5, D8, D9, D10), docs/prompts/README.md.
   If any rule conflicts with this card, stop and ask the owner.
2. BUILDS NEED THE OWNER'S OK, EVERY TIME. Before any command that compiles Rust
   (cargo build / check / test / clippy / run, tauri dev / build) write to the owner in chat
   "may I build now?" and wait for a clear yes. One yes covers one batch. Run with
   CARGO_BUILD_JOBS=4, one build at a time. Reading, editing, cargo fmt need no OK.
3. NEW DEPENDENCY NEEDS THE OWNER'S OK FIRST. Ask once, together, before adding:
   (a) a pure-Rust tile encoder for mapstitch-win (suggest `jpeg-encoder`, quality 90, or `png`)
   — the core produces raw pixels, only the adapter encodes; and (b) OpenSeadragon (BSD-3) as one
   vendored minified file in viewer/ (no CDN: the viewer must work offline). Give name, version,
   licence, size. After a yes, add D15/D16 lines to docs/planning/decisions.md (use the next free
   numbers; another card may have taken D15).
4. Never: merge into main, push, commit on main, touch other worktrees or branches, start a capture
   run.
5. mapstitch-core stays pure (tests/purity_guard.rs): solver, layout and pyramid planning go in
   core and talk to files only through the TileStore port; disk + encoding in mapstitch-win.
   Never hold the whole map in RAM (AGENTS.md pitfalls): compose output tiles one at a time from
   the source tiles that overlap them, and build each lower level from the level above it.
6. Test first: write the failing test for each item, run it (after the build OK), keep the failing
   output for the hand-off, then the code. One commit per item id; commits in English.
7. Deleting files: only as AGENTS.md rule 7 says. Never rm / rmdir / del / rd.
8. Reply to the owner in Iraqi Arabic; code, comments, commits and docs in English.

## 1. Read first (code)
- crates/mapstitch-core/src/stitch.rs — Stitcher stub (returns NotImplemented), StitchSummary.
- crates/mapstitch-core/src/ports.rs — TileStore (write_tile, read_tile, write_file), TileId,
  EventSink + CoreEvent::StitchProgress.
- crates/mapstitch-core/src/matching.rs — measure_offset (how far the view moved: next(x,y) shows
  prev(x+dx, y+dy)); OffsetMatch { offset, score, confident }.
- crates/mapstitch-core/src/frame.rs (Frame, downscale), bmp.rs (encode_bmp).
- crates/mapstitch-core/tests/common/mod.rs — synthetic world generator (reuse it).
- crates/mapstitch-win/src/lib.rs — DiskTileStore stub.

## 2. Items (each has a measured target)

 P4A-MANI   Core types for one capture: `Manifest { level, crop_size, tiles: Vec<TileEntry> }`,
            `TileEntry { id: TileId, file: String }`, and `Link { a: TileId, b: TileId,
            offset: Offset, score: f32, confident: bool }` (b relative to a). serde derive only;
            the JSON is written by the shell (it already has a JSON crate if P2B added one; if not,
            write a tiny hand-written JSON for these types in the adapter).
            Targets: unit test that links between left and up neighbours are listed for a 3x4 grid.

 P4A-SOLVE  Global solve: positions of all tiles from the links by least squares (tile (0,0)
            fixed at 0,0; weight = score, unconfident links ignored; iterative solver such as
            Gauss–Seidel or conjugate gradient, no crate). Returns integer positions and the
            residual per link; flag links with residual > 3 px.
            Targets (synthetic): 6x8 grid with exact offsets -> exact positions; with +/-1 px noise
            on every link -> max position error <= 2 px and no drift growing along rows (error of
            the last column <= error of the middle column + 1); one wrong link (+40 px) among
            correct ones -> its residual is flagged and positions stay within 2 px.

 P4A-PYR    Pyramid writer through TileStore (Deep Zoom / DZI layout, 256 px tiles, 1 px overlap
            not needed): plan the canvas from positions, compose each top-level output tile from the
            source tiles that overlap it (newest tile wins in overlaps), then each lower level by 2x
            box-downscaling the four tiles above it. Emits StitchProgress events. Never more than a
            bounded number of source tiles in memory (state the bound).
            Targets (synthetic world cut into a 6x8 grid with 35 % overlap, known positions): the
            composed top level equals the world pixel-for-pixel inside the covered area; level
            count = ceil(log2(max side)) + 1; a fake TileStore counts writes = expected tile count;
            peak source tiles held <= the stated bound.

 P4A-DISK   DiskTileStore real: tiles and pyramid under one capture folder (output_dir from the
            shell), source tiles as BMP, pyramid tiles encoded with the approved encoder, the .dzi
            descriptor written next to them. Paths only from the store's root (no ".." escapes:
            reject a relative_path that leaves the root).
            Targets: unit tests in a unique temp folder (deleted afterwards with the safe-delete
            rule): write / read round-trip; path escape -> Error::Invalid.

 P4A-VIEW   viewer/ template: index.html + OpenSeadragon (vendored) + a tiny script, works from
            file:// in Chrome with no network; one layer per level (L1, L2) with a switch when both
            exist; shows the capture date and tile count from a small viewer.json. The stitcher
            copies the template into the capture folder.
            Targets: an #[ignore] test `synthetic_end_to_end` that writes a synthetic world
            (about 6000 x 4000 px) as a full capture to <repo>/output/synthetic-<date>/ ;
            the owner opens its index.html in Chrome: zoom in to 100 % shows sharp pixels, no seams,
            no network requests (DevTools). Report the folder size and the time it took.

 P4A-CMD    Tauri command stitch({ captureId }) runs Stitcher in the background (spawn_blocking),
            forwards stitch-progress events (TauriEventSink exists), returns StitchSummary;
            open_output({ captureId }) opens the capture's index.html in the default browser
            (Tauri opener or ShellExecute — ask the owner if that needs a plugin).
            Targets: vitest for ipc shapes with the mock; manual run on the synthetic capture.

 P4A-DOCS   plan.md phase 4 row, decisions.md lines for the approved dependencies, README section
            "Open a map".

Out of scope: capture / drag (P3A), UI screens beyond the two commands, PNG export (phase 6).

## 3. Checks and hand-off
Before the last commit (after the owner's build OK):
  cargo fmt --check
  cargo clippy --workspace --all-targets -- -D warnings
  cargo test --workspace
  cargo test -p mapstitch-core --release -- --ignored --nocapture
  cd apps/desktop; pnpm lint; pnpm test; pnpm build
Hand-off to the owner (in Iraqi Arabic, code names in English):
  - worktree path + branch, `git log --oneline main..HEAD`
  - per item: done / deferred (with the reason)
  - the failing-test output you captured before each fix
  - solver numbers (max position error, drift, flagged link), pyramid numbers (levels, tiles,
    peak tiles in memory), synthetic end-to-end folder path, size and time
  - dependencies added with their decisions.md lines
  - the check lines with their result, and what the owner must open in Chrome to check
  - what is left
Then stop. Do not merge.
```
