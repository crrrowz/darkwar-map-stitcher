//! Capture manifest and pairwise neighbour link descriptors.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::geometry::{Offset, Size};
use crate::ports::TileId;
use crate::settings::ZoomLevel;

/// One captured tile entry in a capture manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TileEntry {
    pub id: TileId,
    pub file: String,
}

/// Measured offset of tile `b` relative to tile `a` (`pos[b] - pos[a] == offset`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Link {
    pub a: TileId,
    pub b: TileId,
    pub offset: Offset,
    pub score: f32,
    pub confident: bool,
}

/// Description of one captured tile grid at a fixed zoom level.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub level: ZoomLevel,
    pub crop_size: Size,
    pub tiles: Vec<TileEntry>,
}

impl Manifest {
    /// Lists `(neighbour, tile)` pairs for every tile's left `(row, col - 1)` and
    /// up `(row - 1, col)` neighbours present in `self.tiles`, sorted by `(row, col)`.
    pub fn neighbor_pairs(&self) -> Vec<(TileId, TileId)> {
        let present: HashSet<TileId> = self.tiles.iter().map(|t| t.id).collect();
        let mut ids: Vec<TileId> = present.iter().copied().collect();
        ids.sort_unstable_by_key(|id| (id.row, id.col));

        let mut pairs = Vec::with_capacity(ids.len() * 2);
        for id in ids {
            if id.col > 0 {
                let left = TileId {
                    row: id.row,
                    col: id.col - 1,
                };
                if present.contains(&left) {
                    pairs.push((left, id));
                }
            }
            if id.row > 0 {
                let up = TileId {
                    row: id.row - 1,
                    col: id.col,
                };
                if present.contains(&up) {
                    pairs.push((up, id));
                }
            }
        }
        pairs
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    fn tile(row: u32, col: u32) -> TileEntry {
        TileEntry {
            id: TileId { row, col },
            file: format!("tiles/r{row:03}_c{col:03}.bmp"),
        }
    }

    fn grid_manifest(rows: u32, cols: u32, snake: bool) -> Manifest {
        let mut tiles = Vec::new();
        for row in 0..rows {
            if snake && row % 2 == 1 {
                for col in (0..cols).rev() {
                    tiles.push(tile(row, col));
                }
            } else {
                for col in 0..cols {
                    tiles.push(tile(row, col));
                }
            }
        }
        Manifest {
            level: ZoomLevel::L1,
            crop_size: Size::new(800, 600),
            tiles,
        }
    }

    #[test]
    fn lists_left_and_up_neighbor_links_for_3x4_grid() {
        let manifest = grid_manifest(3, 4, true);
        let pairs = manifest.neighbor_pairs();

        let mut expected = BTreeSet::new();
        for row in 0..3u32 {
            for col in 0..4u32 {
                let b = (row, col);
                if col > 0 {
                    expected.insert(((row, col - 1), b));
                }
                if row > 0 {
                    expected.insert(((row - 1, col), b));
                }
            }
        }

        // 3 rows * 3 horizontal + 2 rows * 4 vertical = 17 links.
        assert_eq!(expected.len(), 17);
        assert_eq!(pairs.len(), expected.len());

        let actual: BTreeSet<((u32, u32), (u32, u32))> = pairs
            .into_iter()
            .map(|(a, b)| ((a.row, a.col), (b.row, b.col)))
            .collect();
        assert_eq!(actual, expected);
    }

    #[test]
    fn single_tile_has_no_neighbor_links() {
        let manifest = grid_manifest(1, 1, false);
        assert!(manifest.neighbor_pairs().is_empty());
    }
}
