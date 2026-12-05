# Map Stitcher

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Platform: Windows](https://img.shields.io/badge/Platform-Windows%2010%2F11-0078D6.svg)](#prerequisites)
[![Live Maps](https://img.shields.io/badge/Live%20Maps-GitHub%20Pages-2ea44f.svg)](https://crrrowz.github.io/darkwar-map-stitcher/)

![Map Stitcher — Game window to stitched deep-zoom map](docs/assets/banner.png)

**Map Stitcher** is an open-source Windows desktop app (Rust + Tauri 2 + React/TypeScript) that automatically pans the world map of *Dark War Survival* (PC client), captures clean frames, rectifies camera perspective tilt, and stitches them into a full-resolution **deep-zoom tile pyramid** viewable in Chrome or on the web.

Browse the latest published maps live: **[https://crrrowz.github.io/darkwar-map-stitcher/](https://crrrowz.github.io/darkwar-map-stitcher/)**

> **Viewing Aid Only ([D3](docs/planning/decisions.md)):** Map Stitcher reads pixels from the game window (via Windows Graphics Capture / `PrintWindow`) and drags the map with the mouse (`SendInput`). It **never** reads or patches game memory, intercepts network traffic, modifies game files, or performs any in-game action other than panning the map.
>
> **Notice:** Map images are screenshots of *Dark War Survival*, owned by its publisher.

---

## Features

- **Two capture zoom levels ([D8](docs/planning/decisions.md)):**
  - **L1 (World):** Zoomed all the way out — alliances, territories, villages, and landmarks.
  - **L2 (Loot):** Zoomed to the loot view — resource nodes, bases, and state terrain.
- **One-button Run workflow ([D22](docs/planning/decisions.md)):** Seeks the top-left border, sweeps row by row to measured edges, fits per-level camera perspective tilt automatically ([D21](docs/planning/decisions.md)), masks fixed HUD banners, solves global positions by least squares, and writes a streaming 256 px JPEG Deep Zoom Image (`DZI`) pyramid.
- **Built-in safety stops:** Immediately stops and releases the mouse button on global **F9**, the **Stop** button, game window focus loss, or manual mouse movement (`> 30 px`).
- **Offline & online deep-zoom viewer:** Uses bundled [OpenSeadragon 6.1.1](viewer/LICENSE-openseadragon.txt) (`BSD-3-Clause`) with `L1` / `L2` layer switching, 100 % native pixel zoom, and zero runtime external requests.
- **Clean layered architecture ([D2](docs/planning/decisions.md), [D12](docs/planning/decisions.md)):** Pure Rust core (`mapstitch-core`) separated by ports from Windows adapters (`mapstitch-win`) and the Tauri + React UI (`apps/desktop`), with English and Arabic (`RTL`) support.

---

## Architecture Layout

```text
crates/
  mapstitch-core/   Pure Rust core: geometry, ZNCC offset matching, perspective
                    rectification, snake planner, global solver, DZI builder
  mapstitch-win/    Windows adapters: WGC/PrintWindow capture, SendInput drag,
                    F9/focus/cursor safety monitor, DiskTileStore
apps/desktop/       Tauri 2 shell (src-tauri/) + React/TS UI (src/)
viewer/             Offline OpenSeadragon 6.1.1 viewer template copied to outputs
site/               Static map portal UI (deployed with latest pyramids on gh-pages)
scripts/            PowerShell helpers (publish-map.ps1 -> orphan gh-pages + 3-day backups)
docs/               Planning index, architecture decisions (D1–D26), assets
```

---

## Prerequisites

- **OS:** Windows 10 / 11 (x64)
- **Rust:** stable toolchain (`rustup`, `cargo`, `clippy`, `rustfmt`)
- **Node.js:** v20+ and **pnpm** (`corepack enable` or `npx pnpm@latest`)
- **Tauri prerequisites:** Microsoft Edge WebView2 + Visual Studio C++ Build Tools (Desktop development with C++)

---

## Install & Build

```powershell
# 1. Install frontend dependencies (from repo root)
pnpm --dir apps/desktop install

# 2. Preview the UI in a browser using mock data (no Rust build required)
pnpm dev:web

# 3. Run the desktop app in development mode
$env:CARGO_BUILD_JOBS = "4"
pnpm tauri dev

# 4. Build the release Windows installer (NSIS)
pnpm tauri build
```

---

## How to Capture a Map

Owner checklist (capture + publish, step by step): [docs/OWNER-STEPS.md](docs/OWNER-STEPS.md).

1. Open *Dark War Survival* (`DarkWar.exe`) on Windows and open the world map.
2. Set the game zoom to **L1** (fully zoomed out) or **L2** (farthest step showing loot/resources, [D20](docs/planning/decisions.md)), and collapse any optional side panels.
3. Launch **Map Stitcher**, confirm the game window is detected as online, and select **L1** or **L2**.
4. **Calibrate** once per window size and level by drawing the crop box over the clean map area (excluding HUD/chat/minimap).
5. Click **Run — make the map**. Do not move the mouse during capture; press **F9** (or move the mouse / switch windows) at any time to stop safely.
6. When stitching finishes, click **Open in Chrome** to explore `output/<date>_<level>/index.html`.

---

## How to Publish Maps to GitHub Pages

Published maps live on a **single-commit orphan `gh-pages` branch** (never on `main`), keeping repository history small ([D27](docs/planning/decisions.md)). Run one command with no folder name to auto-publish the latest finished `L1` and `L2` maps from `output\`:

```powershell
.\scripts\publish-map.ps1 -WhatIf   # preview what would publish or clean up
.\scripts\publish-map.ps1           # build local gh-pages commit for newer levels
.\scripts\publish-map.ps1 -Push     # publish and force-push origin/gh-pages live
```

To pick a specific folder manually:

```powershell
.\scripts\publish-map.ps1 -OutputDir "output\20261205-004313_L2" -Push
```

In auto mode, the script:
- Scans `output\` for folders named `YYYYMMDD-HHMMSS_L<n>` with a finished stitched pyramid (`manifest.json`, `map.dzi`, `viewer.json`, and `map_files/**/*.jpg`), ignoring `debug\`, `real-*`, `synthetic-*`, and incomplete runs.
- Compares each level against `maps/index.json` on `gh-pages` and publishes only newer captures together in one orphan commit (skipping levels already up to date).
- Moves any replaced map into local `backups\maps\<level>\<old_capture_id>\` (git-ignored) and deletes backups older than 3 days (`-KeepDays 3`).
- Prints a per-level summary and the live URL `https://crrrowz.github.io/darkwar-map-stitcher/` (pushes only when `-Push` is passed).

---

## Checks & Guard Tests

```powershell
$env:CARGO_BUILD_JOBS = "4"
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
pnpm --dir apps/desktop lint
pnpm --dir apps/desktop test
pnpm --dir apps/desktop build
```

Boundary tests automatically enforce the architecture:
- `crates/mapstitch-core/tests/purity_guard.rs` — ensures `mapstitch-core` has zero OS, filesystem, network, or real-clock imports.
- `apps/desktop/src/guards.test.ts` — ensures `@tauri-apps/*` stays in `src/platform/`, commands go through `src/lib/ipc.ts`, CSS uses logical RTL-safe properties, EN/AR strings match, and Per-Monitor DPI v2 is configured.

---

## Roadmap

See [`docs/planning/README.md`](docs/planning/README.md) for the phase checklist and [`docs/planning/plan.md`](docs/planning/plan.md) for full details:

- [x] **Phases 0–4:** Pure core, Windows capture/input/safety, perspective rectification, one-button Run, global solver, DZI pyramid & offline OpenSeadragon viewer
- [ ] **Phase 5:** Full-scale L2 capture & unified multi-level publishing workflow
- [ ] **Phase 6:** Resume after interruption, single-PNG export, user-folder release output (`Documents`/`Pictures`), Arabic UI polish

---

## Contributing & License

Contributions are welcome! Please read [`CONTRIBUTING.md`](CONTRIBUTING.md) and [`CODE_OF_CONDUCT.md`](CODE_OF_CONDUCT.md) before opening a pull request.

- **Code License:** [MIT](LICENSE)
- **Bundled Viewer:** [OpenSeadragon 6.1.1](viewer/LICENSE-openseadragon.txt) (`BSD-3-Clause`)
- **Game Assets:** Map images are screenshots of *Dark War Survival*, owned by its publisher ([D25](docs/planning/decisions.md)).
