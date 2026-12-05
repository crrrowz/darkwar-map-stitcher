# Changelog

All notable changes to **Map Stitcher** are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added
- Open-source repository setup: `MIT` license, `CONTRIBUTING.md`, `CODE_OF_CONDUCT.md`, `SECURITY.md`, issue & PR templates, planning index (`docs/planning/README.md`), and project banner (`docs/assets/banner.png`).
- GitHub Pages map portal (`site/`) displaying the latest L1 (World) and L2 (Loot) deep-zoom maps using the offline OpenSeadragon viewer, deployed from the single-commit orphan `gh-pages` branch (D27).
- Owner publish script (`scripts/publish-map.ps1`) with zero-argument auto mode (`YYYYMMDD-HHMMSS_L<n>` scan for finished pyramids, skipping up-to-date levels and incomplete/debug/real-*/synthetic-* folders), `-OutputDir` manual mode, `-Push` switch, 3-day local `backups/maps/` retention, `-WhatIf`, and `scripts/test_publish.ps1`.

## [0.2.0-dev] - 2026-12-05

### Added
- **Phase 3b (One Run button, D22):** Automated top-left corner seek, row-by-row snake capture with 0.45-crop steps, automatic camera tilt fitting, fixed HUD banner masking, neighbor link solving, and streaming DZI stitch.
- **Phase 3a (Live stream, drag safety & survey, D19):** Persistent WGC capture stream, frame-to-frame motion tracker, `SendInput` drag with button-release guard, global **F9** / focus-loss / cursor-deviation stops, scale check, and Survey screen (EN/AR).
- **Phase 1c (Perspective rectification, D21):** Per-level `Perspective` homography fit/rectify (IRLS), nearest-tile-center seam composition, and zero-doubling verification on real L1/L2 strips.

## [0.1.0] - 2026-12-04

### Added
- **Phase 0 (Scaffold, D12):** Pure `mapstitch-core` crate (ports only), `mapstitch-win` Windows adapter crate, `apps/desktop` Tauri 2 + React/TypeScript shell, boundary guard tests (`purity_guard.rs`, `guards.test.ts`), and EN/AR strings.
- **Phase 1a–1b (Offset matching & recorder):** Coarse-to-fine ZNCC offset matcher with trimmed block refinement, synthetic world generator, and 250 ms BMP frame recorder.
- **Phase 2 (Windows capture & calibration):** Win32 game window detection (`DarkWar.exe`), WGC + `PrintWindow` capture, per-monitor DPI awareness, interactive calibration crop box, and still-frame detection.
- **Phase 4 (Solver, pyramid & offline viewer, D17):** Least-squares global position solver, streaming 256 px JPEG DZI pyramid writer, and bundled offline OpenSeadragon 6.1.1 viewer (`viewer/`).
