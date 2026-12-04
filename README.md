# Map Stitcher

A Windows desktop app that pans the world map of *Dark War Survival* (PC client)
automatically, captures it, and stitches it into a deep-zoom map you open in
Chrome. Viewing aid only: it reads pixels from the game window and drags the map
— nothing else (see `docs/planning/decisions.md`, D3).

Status: phase 1–2 (perspective rectification + Windows capture/calibration). Plan: [`docs/planning/plan.md`](docs/planning/plan.md).
Rules for AI agents: [`AGENTS.md`](AGENTS.md).

Frames are perspective-rectified per zoom level before matching and DZI stitching (D21), with
nearest-tile-centre seam composition and a fit action in the app's game card from recorded BMPs.

## Layout

```
crates/mapstitch-core   pure Rust core: geometry, settings, ports, Capturer/Stitcher
crates/mapstitch-win    Windows adapters (capture, mouse drag, disk, clock)
apps/desktop            Tauri 2 shell (src-tauri) + React/TypeScript UI (src)
viewer/                 offline OpenSeadragon viewer template copied into outputs
```

## Open a map

Each stitched capture under `output/<capture_id>/` is self-contained (`index.html`,
`openseadragon.min.js`, `viewer.js`, `viewer.json`, `viewer-config.js`, `map.dzi`,
and `map_files/<level>/<col>_<row>.jpg`).

- From the app, `open_output({ captureId })` opens `output/<capture_id>/index.html`
  in your default browser.
- Directly, double-click `output/<capture_id>/index.html` or open its `file://` URL
  in Chrome — it works offline with zero network requests, supports zooming to 100 %
  native pixels, and shows a level switch when both `L1` and `L2` layers exist.
- To generate a `6000 × 4000` synthetic test map in `output/synthetic-<date>/`:

```powershell
cargo test -p mapstitch-win --release -- --ignored --nocapture
```

## Record frames

Use **Record frames** on the Window & Calibration screen to capture real test sequences
from the game without driving the mouse:

1. Select the calibrated level (`L1` or `L2`) and make sure the game window is open.
2. Click **Record frames**; the app saves an uncompressed BMP of the calibrated crop
   region every `250 ms` into `recordings/<timestamp>_<level>/` (`git`-ignored).
3. Pan the game map by hand while recording, then click **Stop** (recording also stops
   automatically after `300` frames or if the game window closes).
4. To test the core offset matcher against recorded folders on disk:

```powershell
$env:MAPSTITCH_RECORDINGS = "<folder_a>;<folder_b>"
cargo test -p mapstitch-core --release -- --ignored --nocapture
```

## Run

Needs Rust (stable), Node 20+ and pnpm (`npx pnpm@latest` works too).

```powershell
pnpm --dir apps/desktop install   # once
pnpm dev:web      # UI only, in the browser, on mock data: http://localhost:1420
pnpm tauri dev    # the desktop app (compiles Rust)
```

These work from the repo root (the root `package.json` forwards them to `apps/desktop`) or
from inside `apps/desktop`.

## Checks

```powershell
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cd apps/desktop; pnpm lint; pnpm test; pnpm build
```

Guard tests keep the boundaries: `crates/mapstitch-core/tests/purity_guard.rs`
(core has no OS / file / network / clock access) and `apps/desktop/src/guards.test.ts`
(`@tauri-apps` only in `src/platform/`, backend calls only through `src/lib/ipc.ts`,
RTL-safe layout, English/Arabic strings in sync, per-monitor DPI manifest).
