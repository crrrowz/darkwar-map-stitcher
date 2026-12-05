# Decisions

Owner decisions, newest last. Format: id — date — decision — why. A decision is
changed only by a new entry that names the one it replaces.

- **D1 — 2026-12-04 — Native Android app in Kotlin.** *Replaced by D12.*
- **D2 — 2026-12-04 — Pure core with no platform imports.** Originally a Kotlin
  `:core`; under D12 it is the Rust crate `mapstitch-core`. Guarded by a test.
- **D3 — 2026-12-04 — Viewing aid only.** No game-memory reads, no network
  interception, no game modification, no actions except panning the map.
- **D4 — 2026-12-04 — Auto mode is the product (owner).** The app pans the map
  itself row by row (snake path) until the area is covered, then stitches. Owner
  accepts the ToS risk of automated panning.
- **D5 — 2026-12-04 — No OpenCV at first.** Pure-Rust matching; revisit only if
  phase 1 measures it as too slow.
- **D6 — 2026-12-04 — Work through Android Studio's MCP server.** *Replaced by
  D12* (no Android app, Studio closed, MCP config removed).
- **D7 — 2026-12-04 — Owner's screen recording drives the panning design.** Frames
  are extracted with ffmpeg to measure fling, settle time, step size and edges.
- **D8 — 2026-12-04 — Capture two zoom levels: L1 (world) and L2 (loot, main
  target).** L3 (player names, animal levels) is skipped: its labels make the
  stitched map messy. Each level is a separate capture at a fixed zoom.
- **D9 — 2026-12-04 — Output = deep-zoom tile pyramid + offline HTML viewer
  (proposed).** Opens in Chrome, stays sharp when zoomed in, L1/L2 as layers; a
  single big PNG export is optional. Viewer library (OpenSeadragon, bundled
  offline) needs the owner's OK.
- **D10 — 2026-12-04 — Row ends and map ends come from measured offsets** (a drag
  that moves the map ≈0 means a border), never from a hard-coded map size.
- **D11 — 2026-12-04 — Windows first (owner).** The game runs on Windows; capture
  and measuring happen there.
- **D12 — 2026-12-04 — Windows desktop app in Rust + Tauri 2 + React/TS; Android
  dropped (owner).** Replaces D1 and D6. Follows the owner's one-core-many-shells
  rule: pure Rust core, Windows adapters crate, thin Tauri shell.
- **D13 — 2026-12-04 — Use the game's own coordinate label `#731 (x,y)` as a
  second position source.** Read by digit OCR of the bottom label; it verifies
  image-measured offsets, places tiles absolutely and gives the state size in
  game units. The app reads the `DarkWar` window's client size and derives crop
  and step sizes from it.
- **D18 — 2026-12-04 — Tooling that comes with the D12 stack (proposed, phase 0; was numbered
  D13 by mistake, renumbered 2026-12-04).**
  Besides the crates/packages D12 names, the scaffold uses their standard companions:
  `tauri-build` (Rust build script), `@tauri-apps/cli`, `@vitejs/plugin-react`,
  `typescript-eslint` + `@eslint/js`, `@types/react`, `@types/react-dom`, `@types/node`.
  TypeScript is pinned to 6.0 because `typescript-eslint` does not support 7 yet. DTO
  types are hand-written in `src/lib/ipc.ts` for now; generating them (ts-rs/specta)
  needs a new owner decision. Owner to confirm.
- **D14 — 2026-12-04 — Add `windows = "0.62"` (`0.62.2` in lockfile) to
  `crates/mapstitch-win` (owner approved).** Required for Win32 window
  enumeration (`EnumWindows`, `DwmGetWindowAttribute`), Windows Graphics Capture
  + D3D11 texture readback, `PrintWindow` fallback, and local timestamps.
  Features: `Win32_Foundation`, `Win32_Graphics_Direct3D`,
  `Win32_Graphics_Direct3D11`, `Win32_Graphics_Dwm`, `Win32_Graphics_Dxgi`,
  `Win32_Graphics_Dxgi_Common`, `Win32_Graphics_Gdi`, `Win32_Storage_Xps`,
  `Win32_System_Com`, `Win32_System_SystemInformation`,
  `Win32_System_Threading`, `Win32_System_WinRT`,
  `Win32_System_WinRT_Direct3D11`, `Win32_System_WinRT_Graphics_Capture`,
  `Win32_UI_Input_KeyboardAndMouse`, `Win32_UI_Shell`,
  `Win32_UI_WindowsAndMessaging`, `Graphics`, `Graphics_Capture`,
  `Graphics_DirectX`, `Graphics_DirectX_Direct3D11`
  (extended 2026-12-04 for P3A `SendInput`, `RegisterHotKey`, and `ShellExecuteW` from D16).
- **D15 — 2026-12-04 — Add `serde_json = "1"` (`1.0.154` in lockfile) to `apps/desktop/src-tauri` (owner approved) and `[dev-dependencies]` of `crates/mapstitch-core`.**
  Required for persisting calibrations and `gameProcessName` in `<config_dir>/calibration.json`
  and testing pure `AppConfig` JSON round-trip serialization.
- **D16 — 2026-12-04 — Add `jpeg-encoder = "0.7"` (`0.7.1`) and `Win32_UI_Shell`
  to `crates/mapstitch-win` (owner approved).** Pure-Rust JPEG encoder (license
  `(MIT OR Apache-2.0) AND IJG`) encodes DZI pyramid tiles at quality 90 inside
  `DiskTileStore`, keeping `mapstitch-core` pure and encoder-free. `Win32_UI_Shell`
  on `windows = "0.62"` enables `ShellExecuteW` for `open_output`.
- **D17 — 2026-12-04 — Vendor OpenSeadragon `6.1.1` in `viewer/openseadragon.min.js`
  (owner approved, resolves D9).** `BSD-3-Clause`, single local minified file
  (352,735 bytes, ~353 KB) copied into each stitched output folder so `index.html`
  works completely offline from `file://` in Chrome with zero CDN or network requests.
- **D19 — 2026-12-04 — Capture works like a video, with a survey first (owner).** The app streams
  the calibrated crop with a live preview and moves the map only with mouse strokes. A survey
  measures the map at each level first: a width pass and a height pass; size = sum of the measured
  frame-to-frame offsets + crop size (not frame size x count). The full run then follows a column
  path planned from the survey and keeps one keyframe per spot (about every 65 % of the crop, from
  a still moment), never several frames of one spot. The owner can stop at any time; the planned
  end and D10 edge checks end it by themselves. Offsets always come from the images (D10). The
  survey is tied to the window client size and zoom: a new crop keeps it, a new client size or
  zoom invalidates it, with a warning. Cards P3A (survey) and P3B (full run).
- **D20 — 2026-12-04 — Zoom levels are repeatable steps (owner).** The game zooms in fixed steps.
  L1 = zoomed out as far as it goes; L2 = the farthest step that still shows the loot view (one
  more step out leaves it). Every run still checks the scale against the survey's reference frame.
- **D21 — 2026-12-04 — Frames are rectified onto a flat ground plane before matching and stitching (P1C).**
  The game camera is tilted vertically (~5400–5500 px above crop centre to the horizon). Each frame
  is warped by a per-level, per-crop `Perspective` homography (`to_ground` / `to_screen`) fitted via
  non-linear least squares / IRLS from recorded pans and saved per `(level, client_size)` in
  `calibration.json`: measured on main sets at `tilt_y = 1.822514e-4`, `tilt_x = -3.097067e-7`
  (`L2`, `611x862`, block residual `8.640->0.421 px` RMS) and `tilt_y = 1.830925e-4`,
  `tilt_x = 2.328862e-7` (`L1`, `869x672`, `7.403->0.562 px` RMS). Rectified frames match with plain
  2D translation and compose seams by nearest tile centre (`P4A-REV-3`).
- **D22 — 2026-12-04 — One Run button; the edge is where the picture stops changing (owner).**
  A new user sees one main button, Run. Run does everything by itself: moves to the start corner,
  sweeps one way until a stroke no longer changes the picture (that is the edge), measures the
  width, returns, measures the height the same way, then captures row by row from those numbers
  and stitches. An unsure match never stops a pass; only an unchanged picture (edge), Stop / F9 /
  focus loss / mouse moved, a zoom change or an error do. The camera tilt (D21) is fitted
  automatically from the frames Run already takes, with no separate step. Record frames, Measure
  perspective and the separate width / height buttons move to an "Advanced" fold (debug only).
  First part (edge rule, unsure matches keep going, optional saved perspective in the survey)
  landed in fix/survey-rectify; the rest is in P3B.
  2026-12-05 fix/run-holes (after the first real map): Run strokes are 0.45 of the crop so every
  spot is seen by two keyframes along a row; overlays are found after aligning each keyframe
  with its neighbours (all witnesses disagree, or the block sits where most keyframes flag a
  fixed screen overlay) and masked pixels stay as a last-resort fallback, never a hole; a
  stroke that only nudges the map at an edge replaces the previous keyframe; link search is
  +/- one frame so partial strokes are measured, not guessed.
- **D23 — 2026-12-05 — License the project under MIT (owner).** Add a root `LICENSE` (MIT) and
  update workspace crate metadata (`Cargo.toml`, `package.json`, `apps/desktop/package.json`) from
  `UNLICENSED` to `MIT`.
- **D24 — 2026-12-05 — Publish maps as-is without blurring player or alliance labels (owner).**
  `scripts/publish-map.ps1` copies JPEG deep-zoom pyramid tiles directly to `site/maps/<level>/`
  without modifying in-game name labels.
- **D25 — 2026-12-05 — Include game publisher screenshot attribution notice (owner).** Both
  `README.md` and the public maps site (`site/index.html`) include the notice: *"Map images are
  screenshots of Dark War Survival, owned by its publisher."*
- **D26 — 2026-12-05 — Public GitHub repository `crrrowz/darkwar-map-stitcher` and GitHub Pages
  site (owner).** Publish this repository as `https://github.com/crrrowz/darkwar-map-stitcher` and
  host the latest L1 and L2 maps on GitHub Pages at
  `https://crrrowz.github.io/darkwar-map-stitcher/`.
- **D27 — 2026-12-05 — Publish only the latest map per level on an orphan `gh-pages` branch, with
  3-day local backups (owner; updates D24/D26).** Maps are never committed to `main`
  (`site/maps/*/` and `/backups/` are git-ignored; `main` keeps only `site/` UI and an empty
  `site/maps/index.json`). Each `scripts/publish-map.ps1` run moves the previously published map of
  that level into local `backups\maps\<level>\<old_capture_id>\`, prunes backups older than 3 days,
  and rebuilds `gh-pages` as a single orphan commit (site files + latest map of each level, JPEG
  tiles + `.dzi` + `viewer.json` only). GitHub Pages deploys directly from branch `gh-pages` (`/`
  root) instead of a `main` workflow so pushing code never overwrites published maps.
  Auto mode (`.\scripts\publish-map.ps1` with no `-OutputDir`) scans `output\` for finished
  `YYYYMMDD-HHMMSS_L<n>` pyramids (`manifest.json` + `.dzi` + `viewer.json`), compares against
  `maps/index.json` on `gh-pages`, publishes all newer levels in one orphan commit, and supports
  `-Push` to run `git push -f origin gh-pages`.
