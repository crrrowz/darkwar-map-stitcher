//! Pure frame-recorder loop: grabs a region on a fixed cadence until stopped or capped.

use std::fmt::Write as _;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};

use crate::encode_bmp;
use crate::error::{Error, Result};
use crate::geometry::Rect;
use crate::ports::{Clock, CoreEvent, EventSink, FrameSource, RecordingStopReason, TileStore};

pub const DEFAULT_RECORDING_INTERVAL_MS: u64 = 250;
pub const DEFAULT_RECORDING_MAX_FRAMES: u32 = 300;
pub const DEFAULT_STOP_POLL_MS: u64 = 50;

/// Options controlling one recording stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordOptions {
    pub region: Rect,
    pub folder: String,
    pub interval_ms: u64,
    pub max_frames: u32,
    pub stop_poll_ms: u64,
}

impl RecordOptions {
    pub fn new(region: Rect, folder: impl Into<String>) -> Self {
        Self {
            region,
            folder: folder.into(),
            interval_ms: DEFAULT_RECORDING_INTERVAL_MS,
            max_frames: DEFAULT_RECORDING_MAX_FRAMES,
            stop_poll_ms: DEFAULT_STOP_POLL_MS,
        }
    }
}

/// Summary returned when [`record_frames`] ends.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordSummary {
    pub frames: u32,
    pub folder: String,
    pub reason: RecordingStopReason,
}

fn is_window_closed_error(err: &Error) -> bool {
    matches!(err, Error::Invalid(msg) if msg.contains("no longer exists"))
}

/// Grabs `opts.region` every `opts.interval_ms` without waiting for a still frame,
/// writing `NNNN.bmp` and `frames.csv` (`index,elapsed_ms`) into `store`.
pub fn record_frames(
    frames: &mut dyn FrameSource,
    store: &mut dyn TileStore,
    clock: &dyn Clock,
    events: &dyn EventSink,
    stop_flag: &AtomicBool,
    opts: &RecordOptions,
) -> Result<RecordSummary> {
    if opts.region.is_empty() {
        return Err(Error::Invalid("recording region must not be empty".into()));
    }
    if opts.interval_ms == 0 {
        return Err(Error::Invalid("recording interval must be > 0".into()));
    }
    if opts.max_frames == 0 {
        return Err(Error::Invalid("recording max_frames must be > 0".into()));
    }

    let start_ms = clock.now_ms();
    let mut csv = String::new();
    let mut saved_frames: u32 = 0;
    let mut reason = RecordingStopReason::CapReached;
    let poll_step = opts.stop_poll_ms.max(1);

    for index in 0..opts.max_frames {
        if stop_flag.load(Ordering::Acquire) {
            reason = RecordingStopReason::Stopped;
            break;
        }

        let elapsed_ms = clock.now_ms().saturating_sub(start_ms);
        let frame = match frames.grab(opts.region) {
            Ok(frame) => frame,
            Err(err) => {
                reason = if is_window_closed_error(&err) {
                    RecordingStopReason::WindowClosed
                } else {
                    RecordingStopReason::Error
                };
                break;
            }
        };

        let name = format!("{index:04}.bmp");
        let bmp = encode_bmp(&frame);
        if store.write_file(&name, &bmp).is_err() {
            reason = RecordingStopReason::Error;
            break;
        }

        let _ = writeln!(csv, "{index},{elapsed_ms}");
        saved_frames += 1;
        events.emit(CoreEvent::RecordingProgress {
            frames: saved_frames,
            folder: opts.folder.clone(),
        });

        if saved_frames >= opts.max_frames {
            reason = RecordingStopReason::CapReached;
            break;
        }

        let next_target_ms =
            start_ms.saturating_add((index as u64 + 1).saturating_mul(opts.interval_ms));
        let mut stopped_during_wait = false;
        loop {
            if stop_flag.load(Ordering::Acquire) {
                stopped_during_wait = true;
                break;
            }
            let now = clock.now_ms();
            if now >= next_target_ms {
                break;
            }
            let step = (next_target_ms - now).min(poll_step);
            clock.sleep_ms(step);
        }
        if stopped_during_wait {
            reason = RecordingStopReason::Stopped;
            break;
        }
    }

    if store.write_file("frames.csv", csv.as_bytes()).is_err()
        && reason == RecordingStopReason::CapReached
    {
        reason = RecordingStopReason::Error;
    }

    events.emit(CoreEvent::RecordingFinished {
        frames: saved_frames,
        folder: opts.folder.clone(),
        reason,
    });

    Ok(RecordSummary {
        frames: saved_frames,
        folder: opts.folder.clone(),
        reason,
    })
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::collections::BTreeMap;
    use std::rc::Rc;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;
    use crate::decode_bmp;
    use crate::frame::Frame;
    use crate::geometry::Size;
    use crate::ports::{CoreEvent, TileId};

    struct FakeSource {
        width: u32,
        height: u32,
        calls: usize,
        fail_at_call: Option<(usize, Error)>,
        clock: Rc<FakeClock>,
        grab_cost_ms: u64,
    }

    impl FrameSource for FakeSource {
        fn grab(&mut self, region: Rect) -> Result<Frame> {
            assert_eq!(region.size, Size::new(self.width, self.height));
            let call = self.calls;
            self.calls += 1;
            if self.grab_cost_ms > 0 {
                self.clock.advance(self.grab_cost_ms);
            }
            if let Some((at, err)) = &self.fail_at_call
                && call == *at
            {
                return Err(err.clone());
            }
            let val = ((call * 29) & 0xFF) as u8;
            let mut px = Vec::with_capacity(self.width as usize * self.height as usize * 4);
            for _ in 0..(self.width * self.height) {
                px.extend_from_slice(&[val, 128, 255 - val, 255]);
            }
            Frame::new(
                Size::new(self.width, self.height),
                self.width as usize * 4,
                px,
            )
        }
    }

    struct FakeStore {
        files: BTreeMap<String, Vec<u8>>,
    }

    impl FakeStore {
        fn new() -> Self {
            Self {
                files: BTreeMap::new(),
            }
        }
    }

    impl TileStore for FakeStore {
        fn write_tile(&mut self, _: TileId, _: &Frame) -> Result<()> {
            unreachable!("recorder writes raw BMPs via write_file")
        }
        fn read_tile(&self, _: TileId) -> Result<Frame> {
            unreachable!("recorder does not read tiles")
        }
        fn write_pyramid_tile(&mut self, _: u32, _: u32, _: u32, _: &Frame) -> Result<()> {
            unreachable!("recorder does not write pyramid tiles")
        }
        fn write_file(&mut self, relative_path: &str, bytes: &[u8]) -> Result<()> {
            self.files.insert(relative_path.to_string(), bytes.to_vec());
            Ok(())
        }
    }

    struct FakeClock {
        now: Cell<u64>,
        stop_after_sleeps: Option<(usize, Arc<AtomicBool>)>,
        sleep_calls: Cell<usize>,
    }

    impl FakeClock {
        fn new(start_ms: u64) -> Rc<Self> {
            Rc::new(Self {
                now: Cell::new(start_ms),
                stop_after_sleeps: None,
                sleep_calls: Cell::new(0),
            })
        }

        fn with_stop(start_ms: u64, sleeps: usize, flag: Arc<AtomicBool>) -> Rc<Self> {
            Rc::new(Self {
                now: Cell::new(start_ms),
                stop_after_sleeps: Some((sleeps, flag)),
                sleep_calls: Cell::new(0),
            })
        }

        fn advance(&self, ms: u64) {
            self.now.set(self.now.get() + ms);
        }
    }

    impl Clock for FakeClock {
        fn now_ms(&self) -> u64 {
            self.now.get()
        }

        fn sleep_ms(&self, ms: u64) {
            self.advance(ms);
            let n = self.sleep_calls.get() + 1;
            self.sleep_calls.set(n);
            if let Some((target, flag)) = &self.stop_after_sleeps
                && n >= *target
            {
                flag.store(true, Ordering::SeqCst);
            }
        }
    }

    struct RecordingEvents {
        list: RefCell<Vec<CoreEvent>>,
    }

    impl RecordingEvents {
        fn new() -> Self {
            Self {
                list: RefCell::new(Vec::new()),
            }
        }
    }

    impl EventSink for RecordingEvents {
        fn emit(&self, event: CoreEvent) {
            self.list.borrow_mut().push(event);
        }
    }

    #[test]
    fn records_on_250ms_cadence_and_stops_at_frame_cap() {
        let clock = FakeClock::new(1000);
        let mut src = FakeSource {
            width: 32,
            height: 24,
            calls: 0,
            fail_at_call: None,
            clock: Rc::clone(&clock),
            grab_cost_ms: 30,
        };
        let mut store = FakeStore::new();
        let events = RecordingEvents::new();
        let stop = AtomicBool::new(false);
        let mut opts = RecordOptions::new(Rect::new(0, 0, 32, 24), "recordings/20261204-150000_L2");
        opts.max_frames = 3;

        let summary = record_frames(&mut src, &mut store, clock.as_ref(), &events, &stop, &opts)
            .expect("recording finishes");

        assert_eq!(summary.frames, 3);
        assert_eq!(summary.reason, RecordingStopReason::CapReached);
        assert!(store.files.contains_key("0000.bmp"));
        assert!(store.files.contains_key("0001.bmp"));
        assert!(store.files.contains_key("0002.bmp"));
        assert!(!store.files.contains_key("0003.bmp"));

        let decoded = decode_bmp(&store.files["0001.bmp"]).expect("valid bmp");
        assert_eq!(decoded.size(), Size::new(32, 24));

        let csv = String::from_utf8(store.files["frames.csv"].clone()).expect("utf8 csv");
        assert_eq!(csv, "0,0\n1,250\n2,500\n");

        let evs = events.list.borrow();
        assert_eq!(evs.len(), 4);
        assert_eq!(
            evs[3],
            CoreEvent::RecordingFinished {
                frames: 3,
                folder: "recordings/20261204-150000_L2".into(),
                reason: RecordingStopReason::CapReached,
            }
        );
    }

    #[test]
    fn stops_early_when_stop_flag_is_set_and_on_window_close() {
        let stop = Arc::new(AtomicBool::new(false));
        let clock = FakeClock::with_stop(0, 2, Arc::clone(&stop));
        let mut src = FakeSource {
            width: 16,
            height: 16,
            calls: 0,
            fail_at_call: None,
            clock: Rc::clone(&clock),
            grab_cost_ms: 0,
        };
        let mut store = FakeStore::new();
        let events = RecordingEvents::new();
        let mut opts = RecordOptions::new(Rect::new(0, 0, 16, 16), "recordings/stop");
        opts.max_frames = 300;

        let stopped = record_frames(
            &mut src,
            &mut store,
            clock.as_ref(),
            &events,
            stop.as_ref(),
            &opts,
        )
        .expect("stopped summary");
        assert_eq!(stopped.frames, 1);
        assert_eq!(stopped.reason, RecordingStopReason::Stopped);

        let clock2 = FakeClock::new(0);
        let mut src2 = FakeSource {
            width: 16,
            height: 16,
            calls: 0,
            fail_at_call: Some((2, Error::Invalid("window 0x1 no longer exists".into()))),
            clock: Rc::clone(&clock2),
            grab_cost_ms: 0,
        };
        let mut store2 = FakeStore::new();
        let events2 = RecordingEvents::new();
        let stop2 = AtomicBool::new(false);
        let closed = record_frames(
            &mut src2,
            &mut store2,
            clock2.as_ref(),
            &events2,
            &stop2,
            &opts,
        )
        .expect("closed summary");
        assert_eq!(closed.frames, 2);
        assert_eq!(closed.reason, RecordingStopReason::WindowClosed);

        let clock3 = FakeClock::new(0);
        let mut src3 = FakeSource {
            width: 16,
            height: 16,
            calls: 0,
            fail_at_call: Some((1, Error::Port("capture timed out".into()))),
            clock: Rc::clone(&clock3),
            grab_cost_ms: 0,
        };
        let mut store3 = FakeStore::new();
        let events3 = RecordingEvents::new();
        let stop3 = AtomicBool::new(false);
        let errored = record_frames(
            &mut src3,
            &mut store3,
            clock3.as_ref(),
            &events3,
            &stop3,
            &opts,
        )
        .expect("errored summary");
        assert_eq!(errored.frames, 1);
        assert_eq!(errored.reason, RecordingStopReason::Error);
        assert_eq!(
            String::from_utf8(store3.files["frames.csv"].clone()).unwrap(),
            "0,0\n"
        );
    }

    #[test]
    fn rejects_invalid_record_options() {
        let clock = FakeClock::new(0);
        let mut src = FakeSource {
            width: 16,
            height: 16,
            calls: 0,
            fail_at_call: None,
            clock: Rc::clone(&clock),
            grab_cost_ms: 0,
        };
        let mut store = FakeStore::new();
        let events = RecordingEvents::new();
        let stop = AtomicBool::new(false);

        let empty_region = RecordOptions::new(Rect::new(0, 0, 0, 16), "rec");
        assert!(matches!(
            record_frames(
                &mut src,
                &mut store,
                clock.as_ref(),
                &events,
                &stop,
                &empty_region
            ),
            Err(Error::Invalid(_))
        ));

        let mut zero_interval = RecordOptions::new(Rect::new(0, 0, 16, 16), "rec");
        zero_interval.interval_ms = 0;
        assert!(matches!(
            record_frames(
                &mut src,
                &mut store,
                clock.as_ref(),
                &events,
                &stop,
                &zero_interval
            ),
            Err(Error::Invalid(_))
        ));
    }
}
