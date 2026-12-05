//! Stitch entry point: tiles + measured offsets → positions → deep-zoom pyramid.

use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::manifest::{Link, Manifest};
use crate::ports::{EventSink, TileId, TileStore};
use crate::pyramid::{PyramidReport, write_pyramid};
use crate::solver::{SolveResult, solve_positions};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StitchSummary {
    pub width: u32,
    pub height: u32,
    pub pyramid_levels: u32,
}

/// Detailed stitch output including solver residuals and pyramid statistics.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StitchReport {
    pub summary: StitchSummary,
    pub solve: SolveResult,
    pub pyramid: PyramidReport,
}

#[derive(Debug, Clone, Default)]
pub struct Stitcher;

impl Stitcher {
    pub fn new() -> Self {
        Self
    }

    pub fn stitch(
        &self,
        manifest: &Manifest,
        links: &[Link],
        store: &mut dyn TileStore,
        events: &dyn EventSink,
    ) -> Result<StitchSummary> {
        Ok(self
            .stitch_detailed(manifest, links, store, events)?
            .summary)
    }

    pub fn stitch_detailed(
        &self,
        manifest: &Manifest,
        links: &[Link],
        store: &mut dyn TileStore,
        events: &dyn EventSink,
    ) -> Result<StitchReport> {
        let tile_ids: Vec<TileId> = manifest.tiles.iter().map(|t| t.id).collect();
        let solve = solve_positions(&tile_ids, links)?;
        let pyramid = write_pyramid(manifest, &solve.positions, store, events)?;
        let summary = StitchSummary {
            width: pyramid.width,
            height: pyramid.height,
            pyramid_levels: pyramid.levels,
        };
        Ok(StitchReport {
            summary,
            solve,
            pyramid,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::error::Error;
    use crate::frame::Frame;
    use crate::geometry::{Offset, Size};
    use crate::manifest::TileEntry;
    use crate::ports::CoreEvent;
    use crate::settings::ZoomLevel;

    struct Fake {
        tiles: HashMap<TileId, Frame>,
        pyramid_count: u32,
    }

    impl Fake {
        fn new() -> Self {
            Self {
                tiles: HashMap::new(),
                pyramid_count: 0,
            }
        }
    }

    impl TileStore for Fake {
        fn write_tile(&mut self, id: TileId, frame: &Frame) -> Result<()> {
            self.tiles.insert(id, frame.clone());
            Ok(())
        }
        fn read_tile(&self, id: TileId) -> Result<Frame> {
            self.tiles
                .get(&id)
                .cloned()
                .ok_or_else(|| Error::Port(format!("missing tile {id:?}")))
        }
        fn write_pyramid_tile(&mut self, _: u32, _: u32, _: u32, _: &Frame) -> Result<()> {
            self.pyramid_count += 1;
            Ok(())
        }
        fn write_file(&mut self, _: &str, _: &[u8]) -> Result<()> {
            Ok(())
        }
    }

    struct NoopEvents;
    impl EventSink for NoopEvents {
        fn emit(&self, _: CoreEvent) {}
    }

    #[test]
    fn stitcher_solves_and_writes_pyramid() {
        let mut store = Fake::new();
        let px = vec![42u8; 64 * 64 * 4];
        let frame = Frame::new(Size::new(64, 64), 64 * 4, px).unwrap();
        let id0 = TileId { row: 0, col: 0 };
        let id1 = TileId { row: 0, col: 1 };
        store.write_tile(id0, &frame).unwrap();
        store.write_tile(id1, &frame).unwrap();

        let manifest = Manifest {
            level: ZoomLevel::L1,
            crop_size: Size::new(64, 64),
            tiles: vec![
                TileEntry {
                    id: id0,
                    file: "tiles/r000_c000.bmp".into(),
                },
                TileEntry {
                    id: id1,
                    file: "tiles/r000_c001.bmp".into(),
                },
            ],
        };
        let links = vec![Link {
            a: id0,
            b: id1,
            offset: Offset::new(40, 0),
            score: 0.99,
            confident: true,
        }];

        let summary = Stitcher::new()
            .stitch(&manifest, &links, &mut store, &NoopEvents)
            .expect("stitch succeeds");
        assert_eq!(summary.width, 104);
        assert_eq!(summary.height, 64);
        assert_eq!(summary.pyramid_levels, 8);
        assert_eq!(store.pyramid_count, 8);
    }
}
