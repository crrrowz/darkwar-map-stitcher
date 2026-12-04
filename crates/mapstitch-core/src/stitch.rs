//! Stitch entry point: tiles + measured offsets → positions → deep-zoom pyramid.
//! Phase 0 stub; the solver and tiler come in phase 4.

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::ports::{EventSink, TileStore};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StitchSummary {
    pub width: u32,
    pub height: u32,
    pub pyramid_levels: u32,
}

#[derive(Debug, Clone, Default)]
pub struct Stitcher;

impl Stitcher {
    pub fn new() -> Self {
        Self
    }

    pub fn stitch(
        &self,
        _store: &mut dyn TileStore,
        _events: &dyn EventSink,
    ) -> Result<StitchSummary> {
        Err(Error::NotImplemented("stitch"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::Frame;
    use crate::ports::{CoreEvent, TileId};

    struct Fake;
    impl TileStore for Fake {
        fn write_tile(&mut self, _: TileId, _: &Frame) -> Result<()> {
            Ok(())
        }
        fn read_tile(&self, _: TileId) -> Result<Frame> {
            Err(Error::Port("fake".into()))
        }
        fn write_file(&mut self, _: &str, _: &[u8]) -> Result<()> {
            Ok(())
        }
    }
    impl EventSink for Fake {
        fn emit(&self, _: CoreEvent) {}
    }

    #[test]
    fn stitch_reports_not_implemented() {
        assert_eq!(
            Stitcher::new().stitch(&mut Fake, &Fake),
            Err(Error::NotImplemented("stitch"))
        );
    }
}
