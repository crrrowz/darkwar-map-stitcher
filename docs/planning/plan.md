# Plan — Map Stitcher (working name)

Status: **v0.2 (2026-12-04)** — Windows desktop app, Rust + Tauri 2. Android dropped (D12).

## 1. Goal

A Windows app that captures the world map of the game *Dark War Survival* (PC
client) by panning the map automatically and taking screenshots, then stitches
them into one map the owner can explore at full resolution.

Viewing aid only (D3): it reads pixels from the game window and drags the map
with the mouse. It never reads game memory, never touches network traffic, never
modifies the game, and never does anything in the game except panning the map.

## 2. Owner notes — read before designing anything

**Zoom levels (D8).** The map shows different content at different zoom levels:

| Level | Zoom | What is visible | Capture? |
|---|---|---|---|
| **L1 — world** | zoomed out fully | whole world, only important places (villages, landmarks) | **yes** |
| **L2 — loot** | zoomed in until loot appears (wood and other resources) | resources, bases — **the most important level** | **yes, main target** |
| L3 — detail | zoomed in further | player names, animal levels | **no** — labels make the stitched map messy |

- Each level is captured as its **own map** at a fixed zoom; the app never zooms
  during a capture. L2 output is far larger than L1.

**Movement is automatic (D4).** The owner does not pan. The app drags along X
until the map's end, steps down one row, drags back, and repeats until all is
captured (snake path).

**Edges are measured (D10).** After each drag the real offset is measured from
the images. If the map moved ≈0, it hit a border → end of row (or, when stepping
down, end of map). Map size is never hard-coded.

**Output must stay sharp when zoomed in (D9).** Deep-zoom tile pyramid + an
offline HTML viewer opened in Chrome, L1 and L2 as layers. A single big PNG
export stays optional.

**What the owner's screenshots show (2026-12-04, `recordings/2026-12-04-screens/`):**

- The PC client is a normal window titled **`DarkWar`**, portrait-shaped and
  **resizable** (seen ~490×1000 and ~900×1000). Owner wants width to count more
  than height. **The app reads the game window's client size itself** and plans
  the crop and drag steps from it — never fixed numbers.
- **Coordinates are on screen:** a label at the bottom shows `#731 (x,y)` (state
  731, map coordinates of the view). Moving right raised x (42 → 68 → 69, y = 920).
  → Read this label (OCR of digits) as a **second position source**: checks the
  image-measured offsets, gives absolute tile positions, and tells the map size
  in game units (D13).
- **Minimap** (top-right) shows the view rectangle inside the whole state → a
  coverage/edge hint.
- **State border** is a visible light line on the map (L3 screenshot) → edge
  detection can also look for it.
- **L1 overlays to mask:** minimap + "Instructions" (top-right), side arrow tab
  (left), coordinate bar (bottom-centre), Shelter button and purple star
  (bottom-right). Territory overlays (blue striped alliance land) and labels
  are map content — keep.
- **L2 overlays to mask:** the "State 731" legend panel (top-left, filters:
  Resources, Zombie, Iron Mine, Derelict Powerhouse, Mint, Forest) — collapse it
  before capture or mask it; minimap; coordinate bar; Shelter. Resource icons
  with level numbers are the content the owner wants.
- **L3 confirmed skipped:** full HUD, events, score and chat cover the map.

**State extent (corner screenshots, 2026-12-04):**

| Where | Level | Label | What is visible |
|---|---|---|---|
| top-left | L2 | `(11,985)` | state border corner (top + left lines) |
| bottom-right | L2 | `(987,13)` | state border corner (right + bottom lines) |
| top-left | L1 | `(73,918)` | minimap rectangle at top-left |
| bottom-right | L1 | `(930,75)` | edge of the alliance land; plain terrain beyond |

- State 731 spans about **x 0…999, y 0…999** game units: a square with an
  axis-aligned border (no rotation → pure translation stitching works).
- **x grows to the right, y grows upwards** (top has y ≈ 999). Tile placement
  must flip y.
- At L1 the land/territory area is smaller than the full state; outside it is
  plain terrain. Capture the full square anyway, unless the owner asks to stop at
  the land edge.
- Rough scale from the L2 corner shot: **~13–16 px per game unit** → the full L2
  map is roughly **15 000 × 15 000 px**, about 600 captures with a ~900×950
  window and 35 % overlap. Phase 1 measures the exact px/unit per level
  automatically: drag, measure the image offset, read the label change.
- The owner says the label sometimes differs from what is expected: treat the
  label as a check and a coarse position, **image offsets stay the primary
  measure** (D13).

## 3. User flow

1. Owner starts the game, opens the world map, sets the zoom for L1 or L2 (fixed steps, D20).
2. Opens Map Stitcher: the game card shows online / offline by itself (DarkWar.exe).
3. **Calibrate** (once per window size and level): draws the box over the clean map area
   (no HUD). Saved.
4. **Survey** (once per window size and level, D19): "Measure width" and "Measure height". The app
   drags the map with the mouse while streaming the crop live, tracks the offset frame to frame,
   and ends at the edge or on Stop. Result: the map size in px and a plan (columns x rows,
   keyframes, minutes, MB).
5. **Run**: the app checks the zoom, goes to the start corner, moves column by column, keeps one
   keyframe per spot, and shows the live preview and a coverage mini-map. **F9 / Stop / focus
   loss / mouse moved = stop** (the mouse is being driven).
6. When the plan is done (or Stop), the app stitches and writes output/<date>_<level>/ with the
   keyframes, manifest.json, the tile pyramid and index.html. Button: "Open in Chrome".
## 4. Architecture (one core, many shells)

```
crates/
  mapstitch-core/   pure Rust: geometry, offset matching, snake planner, edge
                    detection, stitch solver, pyramid tiler, manifest.
                    No windows/tauri/fs/clock imports — only ports.
  mapstitch-win/    adapters for Windows: window list + capture
                    (Windows Graphics Capture), mouse drag (SendInput),
                    tile store on disk, system clock.
apps/desktop/       Tauri 2 shell + React/TS UI (window picker, calibrate,
                    run/progress, results). UI calls only src/lib/ipc.ts.
viewer/             static HTML/JS viewer template copied into each output.
```

**Ports (traits in core):** `FrameSource` (grab a frame of the crop region),
`Pointer` (drag from A to B with given speed, release), `TileStore` (write/read
tiles and pyramid files), `Clock` (now, sleep), `EventSink` (progress events).

**Entry point:** `Capturer` (run a capture session with given ports and settings)
and `Stitcher` (tiles + offsets → positions → pyramid). Tauri commands only build
these with adapters and call them.

**Commands (src/lib/ipc.ts):** `listWindows()`, `saveTestFrame(windowId)`, `saveCalibration(input)`,
`startCapture(settings)`, `stopCapture()`, `stitch(captureId)`,
`openOutput(captureId)`. Events: `capture-progress`, `capture-finished`,
`stitch-progress`.

**Not applicable here:** database, sync, multi-user data shape (rule 9) — the app
stores plain files. A web shell is not planned; the UI still runs in `dev:web`
with mocks for design work (rule 11).

## 5. Capture & stitching details

- **Capture:** Windows Graphics Capture of the game window (works with DirectX
  games, windowed/borderless). Fallback: `BitBlt` of the window. Process is
  per-monitor DPI aware so pixel coordinates match the screen.
- **Still-frame check:** grab frames every ~100 ms after a drag; save when two
  consecutive frames differ less than a threshold.
- **Drag:** `SendInput` press → move in small steps over ~300–500 ms → hold
  ~150 ms → release (no fling). Step = ~65 % of the crop → ~35 % overlap.
- **Offset:** downscale ×4, grayscale, normalized cross-correlation in a window
  around the expected offset; refine at full size ±8 px. Moving things (troops,
  water, clouds) handled by robust scoring.
- **Global solve:** pairwise offsets (left + up neighbours) → least squares
  positions, so errors don't add up along long rows.
- **Compose:** never the whole map in RAM; write pyramid tiles (256 px) level by
  level from the source tiles; overlap uses median/newest pixel.
- **Viewer:** OpenSeadragon (bundled offline, BSD) reading the pyramid
  (pending owner OK on the dependency, D9).

## 6. Phases

| # | Phase | Done when |
|---|---|---|
| 0 | Scaffold: Cargo workspace, Tauri 2 + React app, ports, guard tests, CI checks | app window opens with the window-picker screen on mock data; checks green |
| 1 | In-app frame recorder + offset matcher on real frames | recorder, level choice, BMP decoder, 25 % minimum overlap (P1B stage A), perspective homography fit/rectify + pure-translation matching + nearest-centre pyramid compose (P1C, D21, 2026-12-04): L2 (`611x862`) `tilt_y=1.822514e-4`, `tilt_x=-3.097067e-7` (block residual `8.640->0.421 px` RMS, `20.497->1.422 px` max) and L1 (`869x672`) `tilt_y=1.830925e-4`, `tilt_x=2.328862e-7` (`7.403->0.562 px` RMS, `24.453->1.709 px` max); main sets `20261204-153948_L2` 85/85 steps + 28/28 long pairs, `20261204-153802_L1` 21/21 + 9/9, `worst_rev=0 px`, `worst_chain=1 px`; extra/hard sets `20261204-153902_L2`, `20261204-153830_L1`, and `hard/L2-top-edge` all have `0` false-confident matches; `real_strip` stitched 86 rectified L2 keyframes to `output/real-20261204-153948_L2-*` (`776x11620`, `max_res=1.414 px`, `rms_res=0.637 px`) |
| 2 | Windows capture + window picker + calibration | real window list, single-frame WGC/PrintWindow capture, game status card (online/offline auto-polling, process setting), calibration crop box + persistence, preview data URL, and still-frame check implemented (unit/UI tests passing); owner checked on the live game 2026-12-04 (online card, L1 / L2 crops, cropped still test frame 611 x 862); offline -> online re-detection not reported yet |
| 3a | Live stream + mouse drag + stop safety + survey (P3A, D19) | persistent WGC stream session (`P2A-REV-3`), pure tracker, `SendInput` drag + button-release guard, F9/focus/cursor-deviation safety, scale check, grid estimate, survey runner, and Survey UI (EN/AR) implemented and passing unit/fake-port/Vitest checks; owner live-game checks pending (100-grab fps, F9/focus/mouse stops, L1 width + height twice within 1 %, zoom-change warning) |
| 3b | One Run button (D22): corner, rows to the edges, keyframes, tilt fit, banner mask, links, stitch (P3B, built by the lead) | fake tilted 3000x2200 map: 36 keyframes, canvas error 0.03 %, seams 0 px, 0 banner pixels, tilt fitted within 1 %; **owner's live L1 run pending** |
| 4 | Stitch solver + pyramid + viewer | solver + streaming DZI pyramid + offline OpenSeadragon viewer done on synthetic 6000×4000 map (0 px solve error, 14 levels, 521 tiles; viewer uses the canvas drawer for `file://`; real P3B keyframes pending) |
| 5 | L2 capture at scale + both levels as viewer layers | full L2 map viewable in Chrome |
| 6 | Polish: resume after interruption, PNG export, Arabic UI | — |

## 7. Risks

| Risk | Mitigation |
|---|---|
| Game ToS vs automated panning (owner accepted) | panning only; no memory/network access |
| Game ignores synthetic mouse input | test day one of phase 3; fallback: drag via `PostMessage` to the window, or keyboard/edge scrolling if the game has it |
| Game window blocks capture | test day one of phase 2; fallback to BitBlt |
| Fling/snap after drag | slow drag + hold; offsets always measured |
| Huge L2 map | tiles on disk, pyramid written streaming |
| Owner uses mouse during a run | global hotkey stop; pause when the game loses focus |

## 8. Owner inputs needed

1. Screen recording on Windows (OBS) at L1 and at L2: slow and fast drags right,
   one row down, back left, reaching a map edge if possible.
2. One still screenshot per level (to plan the crop).
3. Screen resolution; game fullscreen, borderless or windowed?
