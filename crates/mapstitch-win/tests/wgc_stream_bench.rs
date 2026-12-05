//! Manual benchmark for P2A-REV-3: measures 100 WGC grabs (reused session vs new session)
//! on the live `DarkWar.exe` window (read-only pixels, zero mouse/keyboard input).
//!
//! Run manually with the game open:
//!   cargo test -p mapstitch-win --release --test wgc_stream_bench -- --ignored --nocapture

use std::time::Instant;

use mapstitch_core::{FrameSource, Rect};
use mapstitch_win::{WinFrameSource, find_game};

#[test]
#[ignore = "requires live DarkWar.exe window; run manually by the owner"]
fn measure_100_wgc_grabs_and_sustained_fps() {
    let win = find_game("DarkWar.exe")
        .expect("enumerate windows")
        .expect("DarkWar.exe must be open and non-minimized");

    let region = Rect::new(
        (win.client_size.width / 10) as i32,
        (win.client_size.height / 10) as i32,
        (win.client_size.width * 7 / 10).max(64),
        (win.client_size.height * 7 / 10).max(64),
    );

    // Warm up & check single-shot (10 grabs with fresh session per grab for comparison).
    let mut old_total_ms = 0.0f64;
    for _ in 0..10 {
        let mut src = WinFrameSource::new(win.id.clone());
        let t0 = Instant::now();
        let f = src.grab(region).expect("single-shot grab");
        old_total_ms += t0.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(f.size(), region.size);
    }
    let old_avg_ms = old_total_ms / 10.0;

    // Reused session: 100 consecutive grabs.
    let mut stream = WinFrameSource::new(win.id);
    let _warmup = stream.grab(region).expect("warmup grab");
    let t_start = Instant::now();
    for _ in 0..100 {
        let f = stream.grab(region).expect("stream grab");
        assert_eq!(f.size(), region.size);
    }
    let elapsed_s = t_start.elapsed().as_secs_f64();
    let new_avg_ms = (elapsed_s * 1000.0) / 100.0;
    let fps = 100.0 / elapsed_s;

    println!(
        "WGC 100-grab stream bench ({}x{} crop): old avg = {:.2} ms/grab, new avg = {:.2} ms/grab, sustained = {:.1} fps",
        region.size.width, region.size.height, old_avg_ms, new_avg_ms, fps
    );
    assert!(
        fps >= 10.0,
        "expected >= 10 fps sustained stream rate, got {fps:.1} fps"
    );
}
