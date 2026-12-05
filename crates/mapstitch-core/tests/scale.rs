mod common;

use common::{SynthWorld, WorldKind};
use mapstitch_core::{Frame, ScaleStatus, Size, check_scale};

fn resample_zoom_around_center(frame: &Frame, zoom: f32) -> Frame {
    let size = frame.size();
    let w = size.width as usize;
    let h = size.height as usize;
    let cx = (w as f32 - 1.0) * 0.5;
    let cy = (h as f32 - 1.0) * 0.5;
    let mut out = vec![0u8; w * h * 4];

    for y in 0..h {
        let sy = (cy + (y as f32 - cy) / zoom).clamp(0.0, (h - 1) as f32);
        let y0 = sy.floor() as usize;
        let y1 = (y0 + 1).min(h - 1);
        let fy = sy - y0 as f32;
        let row0 = frame.row(y0 as u32).expect("row0");
        let row1 = frame.row(y1 as u32).expect("row1");
        for x in 0..w {
            let sx = (cx + (x as f32 - cx) / zoom).clamp(0.0, (w - 1) as f32);
            let x0 = sx.floor() as usize;
            let x1 = (x0 + 1).min(w - 1);
            let fx = sx - x0 as f32;

            let dst = (y * w + x) * 4;
            for ch in 0..4 {
                let p00 = row0[x0 * 4 + ch] as f32;
                let p10 = row0[x1 * 4 + ch] as f32;
                let p01 = row1[x0 * 4 + ch] as f32;
                let p11 = row1[x1 * 4 + ch] as f32;
                let top = p00 + (p10 - p00) * fx;
                let bot = p01 + (p11 - p01) * fx;
                out[dst + ch] = (top + (bot - top) * fy).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    Frame::new(size, w * 4, out).expect("resampled frame")
}

#[test]
fn same_zoom_is_ok_and_3_percent_zoom_detects_zoom_changed() {
    let world = SynthWorld::new(314, Size::new(1_200, 1_200), WorldKind::Plain);
    let view = Size::new(500, 500);
    let reference = world.cut_view(200, 200, view, 8);

    // Identical or slightly panned at same zoom -> Ok.
    let same = world.cut_view(212, 192, view, 8);
    let res_same = check_scale(&reference, &same).expect("scale check same");
    println!("P3A-SCALE same zoom: {res_same:?}");
    assert_eq!(res_same.status, ScaleStatus::Ok);
    assert!(res_same.score_1_00 > res_same.score_0_97);
    assert!(res_same.score_1_00 > res_same.score_1_03);

    // 3% zoomed in -> ZoomChanged.
    let zoomed_in = resample_zoom_around_center(&reference, 1.03);
    let res_in = check_scale(&reference, &zoomed_in).expect("scale check 1.03");
    println!("P3A-SCALE +3% zoom: {res_in:?}");
    assert_eq!(res_in.status, ScaleStatus::ZoomChanged);

    // 3% zoomed out -> ZoomChanged.
    let zoomed_out = resample_zoom_around_center(&reference, 0.97);
    let res_out = check_scale(&reference, &zoomed_out).expect("scale check 0.97");
    println!("P3A-SCALE -3% zoom: {res_out:?}");
    assert_eq!(res_out.status, ScaleStatus::ZoomChanged);

    // Unrelated view -> Inconclusive.
    let elsewhere = world.cut_view(680, 680, view, 8);
    let res_else = check_scale(&reference, &elsewhere).expect("scale check elsewhere");
    println!("P3A-SCALE unrelated view: {res_else:?}");
    assert_eq!(res_else.status, ScaleStatus::Inconclusive);
}
