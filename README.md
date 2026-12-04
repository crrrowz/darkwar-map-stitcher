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

## Capture a map

Pick the game window, calibrate the zoom level once, then press **Run — make the map** (D22):

1. The app moves the map to its top-left corner (strokes until the picture stops changing).
2. It sweeps row by row (right, down, left, down, ...) and keeps one keyframe per stroke; a row
   ends, and the run ends at the bottom, where a stroke no longer changes the picture.
3. Keyframes are rectified with the camera tilt (saved, or fitted from the first row and saved),
   game banners that stay fixed on screen are masked out, and neighbour links are measured from
   the images.
4. The run writes `output/<date>_<level>/` (tiles + `manifest.json` after every row), stitches it,
   and shows **Open in Chrome**. F9, moving the mouse, or the game losing focus stops it; the
   pictures taken so far are still stitched.

The survey below is optional (it only gives the "picture N of about M" estimate); its tools sit
under **Advanced** on the main screen.

## Measure the map

Before running a full capture, open **Measure map** from the game card (or Calibration) to run a survey for the calibrated zoom level (`L1` or `L2`):

1. The Survey screen streams a downscaled live preview (~5 fps) of the calibrated crop over one persistent WGC session.
2. Click **Measure width** (and then **Measure height**) to seek the start edge, capture a reference frame, and drag across the map using `SendInput` clamped inside the crop margin while tracking frame-to-frame offsets.
3. Any run stops immediately and releases the mouse button on **Stop**, global **F9**, game window focus loss, manual mouse movement (> 30 px), zoom change, or an edge / unconfident step.
4. Results (`survey_<level>.json` + `survey_<level>_ref.bmp` in the app config directory) feed the 35 %-overlap grid estimate (`columns × rows`, keyframes, expected minutes, disk MB). Re-calibrating the crop on the same window client size reuses the survey; changing client size invalidates it with a confirmation warning.
5. To benchmark 100 consecutive WGC grabs on the live `DarkWar.exe` window (read-only pixels, no mouse input):

```powershell
cargo test -p mapstitch-win --release --test wgc_stream_bench -- --ignored --nocapture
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
