//! Streaming Deep Zoom (DZI) tile pyramid writer through [`TileStore`].

use std::collections::{HashMap, VecDeque};

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::frame::Frame;
use crate::geometry::{Point, Rect, Size};
use crate::manifest::Manifest;
use crate::ports::{CoreEvent, EventSink, TileId, TileStore};

/// DZI output tile edge size in pixels.
pub const PYRAMID_TILE_SIZE: u32 = 256;

/// Maximum number of decoded source frames held in memory at any moment while
/// composing the top-level pyramid tiles.
pub const MAX_CACHED_SOURCE_TILES: usize = 8;

/// Summary of a completed pyramid write.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PyramidReport {
    pub width: u32,
    pub height: u32,
    pub levels: u32,
    pub tiles_written: u32,
    pub peak_source_tiles_cached: usize,
}

/// Number of DZI levels for a canvas of `width x height`: `ceil(log2(max(w, h))) + 1`.
pub fn dzi_level_count(width: u32, height: u32) -> u32 {
    let max_side = width.max(height);
    if max_side <= 1 {
        1
    } else {
        (u32::BITS - (max_side - 1).leading_zeros()) + 1
    }
}

/// Formats the Deep Zoom Image (`.dzi`) XML descriptor for a `width x height` pyramid.
pub fn format_dzi_descriptor(width: u32, height: u32, format: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <Image xmlns=\"http://schemas.microsoft.com/deepzoom/2008\" \
         Format=\"{format}\" Overlap=\"0\" TileSize=\"{PYRAMID_TILE_SIZE}\">\n  \
           <Size Width=\"{width}\" Height=\"{height}\"/>\n\
         </Image>\n"
    )
}

/// Composes the top-level canvas tile-by-tile from overlapping source tiles (newest wins)
/// and builds every lower level by 2x box-downscaling the four tiles above it.
pub fn write_pyramid(
    manifest: &Manifest,
    positions: &HashMap<TileId, Point>,
    store: &mut dyn TileStore,
    events: &dyn EventSink,
) -> Result<PyramidReport> {
    if manifest.tiles.is_empty() {
        return Err(Error::Invalid("manifest has no tiles".into()));
    }
    if manifest.crop_size.is_empty() {
        return Err(Error::Invalid("crop_size must not be empty".into()));
    }

    let cw = manifest.crop_size.width as i32;
    let ch = manifest.crop_size.height as i32;

    let mut min_x = i32::MAX;
    let mut min_y = i32::MAX;
    let mut max_x = i32::MIN;
    let mut max_y = i32::MIN;
    for entry in &manifest.tiles {
        let pos = positions.get(&entry.id).ok_or_else(|| {
            Error::Invalid(format!("missing solved position for tile {:?}", entry.id))
        })?;
        min_x = min_x.min(pos.x);
        min_y = min_y.min(pos.y);
        max_x = max_x.max(pos.x + cw);
        max_y = max_y.max(pos.y + ch);
    }

    let canvas_w =
        u32::try_from(max_x - min_x).map_err(|_| Error::Invalid("invalid canvas width".into()))?;
    let canvas_h =
        u32::try_from(max_y - min_y).map_err(|_| Error::Invalid("invalid canvas height".into()))?;

    // Preserve capture order from `manifest.tiles` (oldest first -> newest overwrites).
    let placed: Vec<(TileId, Rect)> = manifest
        .tiles
        .iter()
        .map(|entry| {
            let pos = positions[&entry.id];
            let rect = Rect::new(
                pos.x - min_x,
                pos.y - min_y,
                manifest.crop_size.width,
                manifest.crop_size.height,
            );
            (entry.id, rect)
        })
        .collect();

    let levels = dzi_level_count(canvas_w, canvas_h);
    let mut level_dims = vec![(0u32, 0u32); levels as usize];
    let (mut lw, mut lh) = (canvas_w, canvas_h);
    for l in (0..levels as usize).rev() {
        level_dims[l] = (lw, lh);
        lw = lw.div_ceil(2);
        lh = lh.div_ceil(2);
    }

    let total_tiles: u32 = level_dims
        .iter()
        .map(|&(w, h)| w.div_ceil(PYRAMID_TILE_SIZE) * h.div_ceil(PYRAMID_TILE_SIZE))
        .sum();
    let emit_every = (total_tiles / 100).max(1);

    events.emit(CoreEvent::StitchProgress {
        done: 0,
        total: total_tiles,
    });

    store.write_file(
        "map.dzi",
        format_dzi_descriptor(canvas_w, canvas_h, "jpg").as_bytes(),
    )?;

    let mut cache = SourceTileCache::new(MAX_CACHED_SOURCE_TILES);
    let mut pending_even_rows: Vec<Option<Vec<Frame>>> = vec![None; levels as usize];
    let mut tiles_written = 0u32;

    let top_level = levels - 1;
    let (top_w, top_h) = level_dims[top_level as usize];
    let top_cols = top_w.div_ceil(PYRAMID_TILE_SIZE);
    let top_rows = top_h.div_ceil(PYRAMID_TILE_SIZE);

    for ty in 0..top_rows {
        let out_y = (ty * PYRAMID_TILE_SIZE) as i32;
        let out_h = (top_h - ty * PYRAMID_TILE_SIZE).min(PYRAMID_TILE_SIZE);
        let mut row_tiles = Vec::with_capacity(top_cols as usize);

        for tx in 0..top_cols {
            let out_x = (tx * PYRAMID_TILE_SIZE) as i32;
            let out_w = (top_w - tx * PYRAMID_TILE_SIZE).min(PYRAMID_TILE_SIZE);
            let out_rect = Rect::new(out_x, out_y, out_w, out_h);

            let frame = compose_output_tile(out_rect, &placed, &mut cache, store)?;
            store.write_pyramid_tile(top_level, tx, ty, &frame)?;
            tiles_written += 1;
            if tiles_written.is_multiple_of(emit_every) || tiles_written == total_tiles {
                events.emit(CoreEvent::StitchProgress {
                    done: tiles_written,
                    total: total_tiles,
                });
            }
            if top_level > 0 {
                row_tiles.push(frame);
            }
        }

        if top_level > 0 {
            push_completed_row(
                top_level,
                ty,
                row_tiles,
                &level_dims,
                &mut pending_even_rows,
                store,
                events,
                &mut tiles_written,
                total_tiles,
                emit_every,
            )?;
        }
    }

    Ok(PyramidReport {
        width: canvas_w,
        height: canvas_h,
        levels,
        tiles_written,
        peak_source_tiles_cached: cache.peak,
    })
}

#[expect(clippy::too_many_arguments)]
fn push_completed_row(
    level: u32,
    ty: u32,
    row_tiles: Vec<Frame>,
    level_dims: &[(u32, u32)],
    pending_even_rows: &mut [Option<Vec<Frame>>],
    store: &mut dyn TileStore,
    events: &dyn EventSink,
    tiles_written: &mut u32,
    total_tiles: u32,
    emit_every: u32,
) -> Result<()> {
    let (_, hi_h) = level_dims[level as usize];
    let hi_rows = hi_h.div_ceil(PYRAMID_TILE_SIZE);

    let (top_row, bot_row) = if ty.is_multiple_of(2) {
        if ty + 1 < hi_rows {
            pending_even_rows[level as usize] = Some(row_tiles);
            return Ok(());
        }
        (row_tiles, None)
    } else {
        let top = pending_even_rows[level as usize]
            .take()
            .expect("even row buffered before odd row");
        (top, Some(row_tiles))
    };

    let child_level = level - 1;
    let child_ty = ty / 2;
    let (lo_w, lo_h) = level_dims[child_level as usize];
    let lo_cols = lo_w.div_ceil(PYRAMID_TILE_SIZE);
    let child_h = (lo_h - child_ty * PYRAMID_TILE_SIZE).min(PYRAMID_TILE_SIZE);

    let mut child_row = Vec::with_capacity(if child_level > 0 { lo_cols as usize } else { 0 });

    for child_tx in 0..lo_cols {
        let child_w = (lo_w - child_tx * PYRAMID_TILE_SIZE).min(PYRAMID_TILE_SIZE);
        let c0 = (child_tx * 2) as usize;
        let c1 = c0 + 1;

        let t00 = &top_row[c0];
        let t10 = top_row.get(c1);
        let t01 = bot_row.as_ref().and_then(|r| r.get(c0));
        let t11 = bot_row.as_ref().and_then(|r| r.get(c1));

        let down = downscale_2x_quad(t00, t10, t01, t11, child_w, child_h)?;
        store.write_pyramid_tile(child_level, child_tx, child_ty, &down)?;
        *tiles_written += 1;
        if (*tiles_written).is_multiple_of(emit_every) || *tiles_written == total_tiles {
            events.emit(CoreEvent::StitchProgress {
                done: *tiles_written,
                total: total_tiles,
            });
        }
        if child_level > 0 {
            child_row.push(down);
        }
    }

    if child_level > 0 {
        push_completed_row(
            child_level,
            child_ty,
            child_row,
            level_dims,
            pending_even_rows,
            store,
            events,
            tiles_written,
            total_tiles,
            emit_every,
        )?;
    }

    Ok(())
}

/// 2x box-downscales up to four adjacent tiles `(t00, t10, t01, t11)` into a `out_w x out_h` frame.
fn downscale_2x_quad(
    t00: &Frame,
    t10: Option<&Frame>,
    t01: Option<&Frame>,
    t11: Option<&Frame>,
    out_w: u32,
    out_h: u32,
) -> Result<Frame> {
    let ow = out_w as usize;
    let oh = out_h as usize;
    let out_stride = ow * Frame::BYTES_PER_PIXEL;
    let mut out = vec![0u8; out_stride * oh];

    let top_h = t00.size().height as usize;
    let bot_h = t01.map_or(0, |f| f.size().height as usize);
    let left_w = t00.size().width as usize;
    let right_w = t10.map_or(0, |f| f.size().width as usize);
    let su_w = left_w + right_w;
    let su_h = top_h + bot_h;

    let sample = |sx: usize, sy: usize| -> &[u8] {
        let (tile, lx, ly) = if sy < top_h {
            if sx < left_w {
                (t00, sx, sy)
            } else {
                (t10.expect("right tile"), sx - left_w, sy)
            }
        } else if sx < left_w {
            (t01.expect("bottom tile"), sx, sy - top_h)
        } else {
            (t11.expect("bottom-right tile"), sx - left_w, sy - top_h)
        };
        let row = tile.row(ly as u32).expect("ly within tile");
        &row[lx * 4..lx * 4 + 4]
    };

    for oy in 0..oh {
        let sy0 = oy * 2;
        let sy_end = (sy0 + 2).min(su_h);
        for ox in 0..ow {
            let sx0 = ox * 2;
            let sx_end = (sx0 + 2).min(su_w);
            let mut sum = [0u32; 4];
            let mut count = 0u32;
            for sy in sy0..sy_end {
                for sx in sx0..sx_end {
                    let px = sample(sx, sy);
                    sum[0] += px[0] as u32;
                    sum[1] += px[1] as u32;
                    sum[2] += px[2] as u32;
                    sum[3] += px[3] as u32;
                    count += 1;
                }
            }
            let half = count / 2;
            let dst = oy * out_stride + ox * 4;
            for ch in 0..4 {
                out[dst + ch] = ((sum[ch] + half) / count) as u8;
            }
        }
    }

    Frame::new(Size::new(out_w, out_h), out_stride, out)
}

/// Added to the squared centre distance of a partly transparent source pixel, larger than any
/// real squared distance, so such pixels lose to every opaque one.
const FALLBACK_PENALTY: u64 = 1 << 50;

fn compose_output_tile(
    out_rect: Rect,
    placed: &[(TileId, Rect)],
    cache: &mut SourceTileCache,
    store: &dyn TileStore,
) -> Result<Frame> {
    let ow = out_rect.size.width as usize;
    let oh = out_rect.size.height as usize;
    let stride = ow * Frame::BYTES_PER_PIXEL;
    let mut pixels = vec![0u8; stride * oh];
    // Fill opaque black background so uncovered canvas corners stay clean in JPEG.
    for px in pixels.as_chunks_mut::<4>().0 {
        px[3] = 255;
    }
    let mut best_d2 = vec![u64::MAX; ow * oh];

    for &(id, src_rect) in placed {
        let Some(ov) = out_rect.intersect(src_rect) else {
            continue;
        };
        let src_frame = cache.get(id, store)?;
        // Doubled coordinates avoid floating-point math for odd-sized tiles.
        let cx2 = 2 * src_rect.left() as i64 + src_rect.size.width as i64;
        let cy2 = 2 * src_rect.top() as i64 + src_rect.size.height as i64;
        let dst_x0 = (ov.left() - out_rect.left()) as usize;
        let src_x0 = (ov.left() - src_rect.left()) as usize;

        for ry in 0..ov.size.height as i32 {
            let gy = ov.top() + ry;
            let dy = (2 * gy as i64 + 1) - cy2;
            let dy2 = (dy * dy) as u64;
            let src_y = (gy - src_rect.top()) as u32;
            let dst_y = (gy - out_rect.top()) as usize;
            let src_row = src_frame.row(src_y).expect("src_y within crop");
            let row_idx = dst_y * ow;

            for rx in 0..ov.size.width as i32 {
                let src_px_off = (src_x0 + rx as usize) * Frame::BYTES_PER_PIXEL;
                let src_px = &src_row[src_px_off..src_px_off + Frame::BYTES_PER_PIXEL];
                if src_px[3] == 0 {
                    continue;
                }
                let gx = ov.left() + rx;
                let dx = (2 * gx as i64 + 1) - cx2;
                // Partly transparent pixels (masked overlays) are a last resort: any opaque
                // pixel from another keyframe wins, but they still beat an empty spot.
                let penalty = if src_px[3] == 255 {
                    0
                } else {
                    FALLBACK_PENALTY
                };
                let d2 = dy2 + (dx * dx) as u64 + penalty;
                let idx = row_idx + dst_x0 + rx as usize;
                // `<=` breaks exact center ties in favor of the newer tile.
                if d2 <= best_d2[idx] {
                    best_d2[idx] = d2;
                    let dst_px_off = idx * Frame::BYTES_PER_PIXEL;
                    pixels[dst_px_off..dst_px_off + 3].copy_from_slice(&src_px[..3]);
                    pixels[dst_px_off + 3] = 255;
                }
            }
        }
    }

    Frame::new(out_rect.size, stride, pixels)
}

struct SourceTileCache {
    capacity: usize,
    entries: VecDeque<(TileId, Frame)>,
    peak: usize,
}

impl SourceTileCache {
    fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            entries: VecDeque::with_capacity(capacity.max(1)),
            peak: 0,
        }
    }

    fn get(&mut self, id: TileId, store: &dyn TileStore) -> Result<&Frame> {
        if let Some(pos) = self.entries.iter().position(|(k, _)| *k == id) {
            if pos + 1 != self.entries.len() {
                let item = self.entries.remove(pos).expect("valid pos");
                self.entries.push_back(item);
            }
            return Ok(&self.entries.back().expect("non-empty").1);
        }

        if self.entries.len() >= self.capacity {
            self.entries.pop_front();
        }
        let frame = store.read_tile(id)?;
        self.entries.push_back((id, frame));
        self.peak = self.peak.max(self.entries.len());
        Ok(&self.entries.back().expect("just pushed").1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dzi_level_count_matches_ceil_log2_plus_one() {
        assert_eq!(dzi_level_count(1, 1), 1);
        assert_eq!(dzi_level_count(2, 1), 2);
        assert_eq!(dzi_level_count(256, 256), 9);
        assert_eq!(dzi_level_count(257, 100), 10);
        assert_eq!(dzi_level_count(6000, 4000), 14);
    }
}
