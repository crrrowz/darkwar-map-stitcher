# Test Fixtures

Real cropped map frames extracted from the owner's screen recordings will go here.

Rules for fixtures committed here:
- Keep frames small and cropped to the clean map region.
- Never include player names or sensitive UI overlays (raw full recordings stay in git-ignored `recordings/`).

## `l2_long_a.bmp` & `l2_long_b.bmp`

- **Source:** owner's `20261204-153948_L2` recording (`0000.bmp` -> `0004.bmp`, captured at `611×862`), vertical pass along the state border (L2 zoom).
- **Crop:** `x = 80, y = 260, width = 168, height = 390` (24-bit uncompressed BMP, `196,614` bytes each; clean state border corner, olive terrain, and neutral resource icons only — no player names or chat).
- **Measured offset (`l2_long_a` -> `l2_long_b`):** `Offset { dx: -6, dy: 230 }` (~`41 %` vertical overlap; ~`6 px` horizontal perspective convergence toward the horizon on the left side of the 2.5D viewport).

## `rect_l2_a.bmp` and `rect_l2_b.bmp`

- Source: `recordings/20261204-153948_L2/0004.bmp` and `0005.bmp` (`611x862` raw crop).
- Sub-crop: `x=110, y=100, width=160, height=400` (24-bit BMP, 192,054 bytes each, map terrain + resource nodes + alliance border only; no player names or chat).
- Fitted L2 `Perspective` on `611x862`: `tilt_y = 1.822514e-4`, `tilt_x = -3.097067e-7`, `shear_x = 0.0` (shifted via `Perspective::for_subcrop(110, 100)`).
