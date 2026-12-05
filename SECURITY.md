# Security Policy

## Scope & Safety Boundaries

Map Stitcher is a **viewing aid only** ([D3](docs/planning/decisions.md)):

- It captures pixels from the game window using Windows Graphics Capture (with `PrintWindow` fallback) and simulates mouse drags via `SendInput`.
- It **never** reads or patches game memory, injects DLLs, intercepts network traffic, or automates any gameplay outside panning the map.
- Every automated capture run enforces safety stops on the global **F9** hotkey, **Stop** button, game window focus loss, or manual cursor deviation (`> 30 px`).

Contributions that bypass these safety stops or cross the D3 viewing-aid boundary will not be accepted.

## Supported Versions

| Version | Supported |
|---|---|
| `main` (v0.1.x / v0.2 dev) | Yes |

## Reporting a Vulnerability

If you discover a security or safety issue (for example: path traversal in tile storage, unsafe Win32 handle handling, or a failure in the mouse-release / stop safety guards):

1. **Do not open a public issue with exploit details.**
2. Use **GitHub Private Vulnerability Reporting** (`Security` -> `Advisories` -> `Report a vulnerability` on https://github.com/crrrowz/darkwar-map-stitcher) if enabled.
3. If private reporting is unavailable, open a minimal issue asking a maintainer to coordinate a private report without posting sensitive details.

Please include steps to reproduce, affected crate/file, and expected vs actual behavior.
