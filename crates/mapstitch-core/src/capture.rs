//! Capture entry point: runs one snake-path capture session through the ports.
//! Phase 0 stub; the planner, still-frame check and edge detection come in phases 1–3.

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::ports::{Clock, EventSink, FrameSource, Pointer, TileStore};
use crate::settings::CaptureSettings;

/// The adapters one capture run uses. The shell builds this and hands it over.
pub struct Ports<'a> {
    pub frames: &'a mut dyn FrameSource,
    pub pointer: &'a mut dyn Pointer,
    pub store: &'a mut dyn TileStore,
    pub clock: &'a dyn Clock,
    pub events: &'a dyn EventSink,
}

/// Result of a finished (or stopped) capture run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureSummary {
    pub capture_id: String,
    pub rows: u32,
    pub tiles: u32,
}

#[derive(Debug, Clone)]
pub struct Capturer {
    settings: CaptureSettings,
}

impl Capturer {
    /// Rejects settings that break a rule before anything touches the game.
    pub fn new(settings: CaptureSettings) -> Result<Self> {
        settings.validate()?;
        Ok(Self { settings })
    }

    pub fn settings(&self) -> &CaptureSettings {
        &self.settings
    }

    pub fn run(&self, _ports: Ports<'_>) -> Result<CaptureSummary> {
        Err(Error::NotImplemented("capture"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::Frame;
    use crate::geometry::Rect;
    use crate::ports::{CoreEvent, Drag, TileId};
    use crate::settings::ZoomLevel;

    struct Fake;
    impl FrameSource for Fake {
        fn grab(&mut self, _: Rect) -> Result<Frame> {
            Err(Error::Port("fake".into()))
        }
    }
    impl Pointer for Fake {
        fn drag(&mut self, _: &Drag) -> Result<()> {
            Ok(())
        }
    }
    impl TileStore for Fake {
        fn write_tile(&mut self, _: TileId, _: &Frame) -> Result<()> {
            Ok(())
        }
        fn read_tile(&self, _: TileId) -> Result<Frame> {
            Err(Error::Port("fake".into()))
        }
        fn write_pyramid_tile(&mut self, _: u32, _: u32, _: u32, _: &Frame) -> Result<()> {
            Ok(())
        }
        fn write_file(&mut self, _: &str, _: &[u8]) -> Result<()> {
            Ok(())
        }
    }
    impl Clock for Fake {
        fn now_ms(&self) -> u64 {
            0
        }
        fn sleep_ms(&self, _: u64) {}
    }
    impl EventSink for Fake {
        fn emit(&self, _: CoreEvent) {}
    }

    fn valid() -> CaptureSettings {
        CaptureSettings {
            crop: Rect::new(0, 0, 800, 600),
            level: ZoomLevel::L1,
            overlap: 0.35,
        }
    }

    #[test]
    fn new_rejects_invalid_settings() {
        let bad = CaptureSettings {
            overlap: 0.0,
            ..valid()
        };
        assert!(matches!(Capturer::new(bad), Err(Error::Invalid(_))));
    }

    #[test]
    fn run_reports_not_implemented() {
        let (mut f, mut p, mut s) = (Fake, Fake, Fake);
        let ports = Ports {
            frames: &mut f,
            pointer: &mut p,
            store: &mut s,
            clock: &Fake,
            events: &Fake,
        };
        let capturer = Capturer::new(valid()).expect("valid settings");
        assert_eq!(capturer.run(ports), Err(Error::NotImplemented("capture")));
    }
}
