# Planning Index

Welcome! This folder holds the engineering plan and architectural decisions for **Map Stitcher**.

- [`plan.md`](plan.md) — Full product goal, owner notes from live game captures, user flow, architecture, and detailed phase metrics.
- [`decisions.md`](decisions.md) — Append-only decision log (`D1`–`D26`) recording every architectural, dependency, safety, and open-source decision.
- [`../prompts/README.md`](../prompts/README.md) — Task-card index used during milestone sprints.

## Phase Overview & Progress

| Phase | Scope | Status |
|---|---|---|
| **0 — Scaffold** | Cargo workspace (`mapstitch-core`, `mapstitch-win`), Tauri 2 + React/TS shell, ports, boundary guards | Done |
| **1 — Matching & Rectification** | Coarse-to-fine ZNCC offset matcher, 250 ms BMP frame recorder, per-level IRLS perspective homography rectification (D21) | Done |
| **2 — Capture & Calibration** | Win32 window picker (`DarkWar.exe`), WGC + `PrintWindow` capture, per-monitor DPI awareness, crop calibration, still-frame check | Done |
| **3a — Live Stream & Survey** | Persistent WGC stream, motion tracker, `SendInput` drag, F9 / focus / cursor safety stops, width/height survey (D19) | Done (live game edge verification ongoing) |
| **3b — One Run Button** | Automated top-left corner seek, snake capture, automatic tilt fit, fixed HUD banner masking, link solver, stitch (D22) | Done on synthetic + first live runs |
| **4 — Solver, Pyramid & Viewer** | Least-squares global position solver, streaming 256 px JPEG DZI pyramid, bundled offline OpenSeadragon 6.1.1 viewer (D17) | Done |
| **5 — L2 at Scale & Web Portal** | Full-state L2 capture at scale, L1/L2 layer switching, GitHub Pages portal (`site/`) & `scripts/publish-map.ps1` | In progress |
| **6 — Polish** | Resume after interruption, single-PNG export, release output directory (`Documents`/`Pictures`), full Arabic UI polish | Planned |

## Architecture Summary ("One Core, Many Shells")

1. **`crates/mapstitch-core`** — Pure Rust domain logic (geometry, perspective rectification, ZNCC offset matching, snake planner, global solver, DZI pyramid builder). Zero OS, filesystem, network, or real-clock imports.
2. **`crates/mapstitch-win`** — Windows adapters (`WinFrameSource`, `WinPointer`, `DiskTileStore`, safety monitor, offline viewer installer).
3. **`apps/desktop`** — Tauri 2 shell (`src-tauri`) + React/TypeScript UI (`src/`), isolated behind `src/lib/ipc.ts` and `src/platform/`.
4. **`viewer/`** — Zero-network OpenSeadragon 6.1.1 offline viewer copied into every output folder and reused by the GitHub Pages portal (`site/`).
