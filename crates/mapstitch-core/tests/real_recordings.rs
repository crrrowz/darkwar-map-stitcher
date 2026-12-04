//! Real-frame matcher verification and report generator (P1B-REAL, Stage B).
//!
//! Run in release mode after configuring `MAPSTITCH_RECORDINGS` (semicolon-separated folder names
//! or paths), for example:
//!   MAPSTITCH_RECORDINGS="20261204-153948_L2;20261204-153802_L1;20261204-153902_L2;20261204-153830_L1;hard/L2-top-edge" `
//!   cargo test -p mapstitch-core --release --test real_recordings -- --ignored --nocapture

use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use mapstitch_core::{
    Frame, Offset, OffsetMatch, Perspective, Size, decode_bmp, encode_bmp,
    fit_perspective_from_frames, frame_difference, measure_offset,
};

const STILL_THRESHOLD: f32 = 1.5;

#[derive(Clone, Copy, PartialEq, Eq)]
enum SetMode {
    PassTarget,
    ReportOnly,
}

fn default_mode_for_name(name: &str) -> SetMode {
    if name == "20261204-153948_L2" || name == "20261204-153802_L1" {
        SetMode::PassTarget
    } else {
        SetMode::ReportOnly
    }
}

fn candidate_recording_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    if let Some(repo_root) = manifest_dir.parent().and_then(Path::parent) {
        roots.push(repo_root.join("recordings"));
        if let Some(parent) = repo_root.parent() {
            roots.push(parent.join("DarkWar-map-in-onepohto").join("recordings"));
            if let Some(grand) = parent.parent() {
                roots.push(grand.join("DarkWar-map-in-onepohto").join("recordings"));
            }
        }
    }
    roots
}

fn resolve_recording_dir(spec: &str) -> Option<(String, PathBuf)> {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return None;
    }
    let direct = PathBuf::from(trimmed);
    if direct.is_dir() {
        let name = direct
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(trimmed)
            .to_string();
        return Some((name, direct));
    }
    for root in candidate_recording_roots() {
        let joined = root.join(trimmed);
        if joined.is_dir() {
            return Some((trimmed.replace(['\\', '/'], "_"), joined));
        }
    }
    None
}

fn recordings_out_dir() -> PathBuf {
    for root in candidate_recording_roots() {
        if root.is_dir() {
            return root.join("out");
        }
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("recordings")
        .join("out")
}

fn load_frames(dir: &Path) -> Vec<(String, Frame)> {
    let mut files: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("read recording dir {}: {e}", dir.display()))
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("bmp")))
        .collect();
    files.sort();
    files
        .into_iter()
        .map(|p| {
            let stem = p
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("frame")
                .to_string();
            let bytes = fs::read(&p).unwrap_or_else(|e| panic!("read {}: {e}", p.display()));
            let frame =
                decode_bmp(&bytes).unwrap_or_else(|e| panic!("decode {}: {e}", p.display()));
            (stem, frame)
        })
        .collect()
}

/// Counts strict pause-only still frames (`frame_difference <= 1.5` to both neighbors)
/// and returns deduplicated stream keyframes (`keep` first still/start + every moving step)
/// so continuous-pan recordings keep overlapping consecutive frames (~10-35% steps).
fn select_keyframes(dir: &Path, frames: &[(String, Frame)]) -> (usize, Vec<usize>) {
    if !dir.join("frames.csv").is_file() {
        return (frames.len(), (0..frames.len()).collect());
    }
    if frames.len() < 3 {
        return (0, Vec::new());
    }

    let mut strict_still_count = 0usize;
    for i in 1..(frames.len() - 1) {
        let d_prev =
            frame_difference(&frames[i - 1].1, &frames[i].1).expect("frame_difference prev");
        let d_next =
            frame_difference(&frames[i].1, &frames[i + 1].1).expect("frame_difference next");
        if d_prev <= STILL_THRESHOLD && d_next <= STILL_THRESHOLD {
            strict_still_count += 1;
        }
    }

    let mut keyframes = vec![0usize];
    for i in 1..frames.len() {
        let last = *keyframes.last().unwrap();
        let diff = frame_difference(&frames[last].1, &frames[i].1).expect("frame_difference");
        if diff > STILL_THRESHOLD {
            keyframes.push(i);
        }
    }
    (strict_still_count, keyframes)
}

fn write_blend_overlay(path: &Path, a: &Frame, b: &Frame, offset: Offset) {
    let w = a.size().width as i32;
    let h = a.size().height as i32;
    let min_x = 0.min(offset.dx);
    let min_y = 0.min(offset.dy);
    let max_x = w.max(offset.dx + w);
    let max_y = h.max(offset.dy + h);
    let out_w = (max_x - min_x) as u32;
    let out_h = (max_y - min_y) as u32;
    let stride = out_w as usize * 4;
    let mut px = vec![0u8; stride * out_h as usize];

    for cy in 0..out_h as i32 {
        let wy = cy + min_y;
        let row = &mut px[(cy as usize) * stride..((cy as usize) + 1) * stride];
        let in_a_y = wy >= 0 && wy < h;
        let by = wy - offset.dy;
        let in_b_y = by >= 0 && by < h;
        let a_row = if in_a_y { a.row(wy as u32) } else { None };
        let b_row = if in_b_y { b.row(by as u32) } else { None };

        for cx in 0..out_w as i32 {
            let wx = cx + min_x;
            let bx = wx - offset.dx;
            let pa = a_row.and_then(|r| {
                if wx >= 0 && wx < w {
                    let i = wx as usize * 4;
                    (r[i + 3] > 0).then_some(&r[i..i + 4])
                } else {
                    None
                }
            });
            let pb = b_row.and_then(|r| {
                if bx >= 0 && bx < w {
                    let i = bx as usize * 4;
                    (r[i + 3] > 0).then_some(&r[i..i + 4])
                } else {
                    None
                }
            });
            let out_i = cx as usize * 4;
            match (pa, pb) {
                (Some(sa), Some(sb)) => {
                    row[out_i] = ((sa[0] as u16 + sb[0] as u16) / 2) as u8;
                    row[out_i + 1] = ((sa[1] as u16 + sb[1] as u16) / 2) as u8;
                    row[out_i + 2] = ((sa[2] as u16 + sb[2] as u16) / 2) as u8;
                    row[out_i + 3] = 255;
                }
                (Some(s), None) | (None, Some(s)) => {
                    row[out_i] = s[0];
                    row[out_i + 1] = s[1];
                    row[out_i + 2] = s[2];
                    row[out_i + 3] = 255;
                }
                (None, None) => {
                    row[out_i] = 24;
                    row[out_i + 1] = 24;
                    row[out_i + 2] = 24;
                    row[out_i + 3] = 255;
                }
            }
        }
    }

    let canvas = Frame::new(Size::new(out_w, out_h), stride, px).expect("overlay frame");
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create out dir");
    }
    fs::write(path, encode_bmp(&canvas)).expect("write overlay bmp");
}

struct SetReport {
    name: String,
    total_frames: usize,
    strict_still_frames: usize,
    keyframes: usize,
    step_total: usize,
    step_confident: usize,
    long_total: usize,
    long_confident: usize,
    confident_bad_rev: usize,
    worst_rev_err: i32,
    worst_chain_err: i32,
    failures: Vec<String>,
    overlays: Vec<PathBuf>,
}

fn evaluate_set(
    name: &str,
    dir: &Path,
    mode: SetMode,
    out_dir: &Path,
    persp_cache: &mut HashMap<Size, Perspective>,
) -> SetReport {
    let raw_frames = load_frames(dir);
    let (strict_still_frames, keyframes) = select_keyframes(dir, &raw_frames);
    let mut report = SetReport {
        name: name.to_string(),
        total_frames: raw_frames.len(),
        strict_still_frames,
        keyframes: keyframes.len(),
        step_total: 0,
        step_confident: 0,
        long_total: 0,
        long_confident: 0,
        confident_bad_rev: 0,
        worst_rev_err: 0,
        worst_chain_err: 0,
        failures: Vec::new(),
        overlays: Vec::new(),
    };
    if keyframes.len() < 2 {
        report
            .failures
            .push(format!("{name}: too few keyframes ({})", keyframes.len()));
        return report;
    }

    let raw_size = raw_frames[keyframes[0]].1.size();
    let persp = if let Some(&cached) = persp_cache.get(&raw_size) {
        cached
    } else {
        let just_frames: Vec<Frame> = raw_frames.iter().map(|(_, f)| f.clone()).collect();
        let fit = fit_perspective_from_frames(&just_frames).unwrap_or_else(|e| {
            panic!("fit_perspective_from_frames failed for {name}: {e}");
        });
        println!(
            "  fitted perspective for {name} ({}x{}): tilt_y={:.6e}, tilt_x={:.6e}, rms={:.3}->{:.3} px, max={:.3}->{:.3} px",
            raw_size.width,
            raw_size.height,
            fit.perspective.tilt_y,
            fit.perspective.tilt_x,
            fit.rms_before_px,
            fit.rms_after_px,
            fit.max_before_px,
            fit.max_after_px,
        );
        persp_cache.insert(raw_size, fit.perspective);
        fit.perspective
    };

    let frames: Vec<(String, Frame)> = raw_frames
        .into_iter()
        .enumerate()
        .map(|(idx, (stem, f))| {
            if keyframes.contains(&idx) {
                let rect = persp.rectify(&f).expect("rectify keyframe");
                (stem, rect)
            } else {
                (stem, f)
            }
        })
        .collect();

    let size = frames[keyframes[0]].1.size();
    let search40 = Size::new(
        (size.width as f32 * 0.95).round() as u32,
        (size.height as f32 * 0.95).round() as u32,
    );
    let search30 = Size::new(
        (size.width as f32 * 0.60).round() as u32,
        (size.height as f32 * 0.60).round() as u32,
    );

    println!(
        "=== SET {name} ({} total, {} strict-still, {} keyframes, raw {}x{} -> rect {}x{}, mode={}) ===",
        frames.len(),
        strict_still_frames,
        keyframes.len(),
        raw_size.width,
        raw_size.height,
        size.width,
        size.height,
        if mode == SetMode::PassTarget {
            "PASS_TARGET"
        } else {
            "REPORT_ONLY"
        }
    );

    let mut cum_offsets = Vec::with_capacity(keyframes.len());
    cum_offsets.push(Offset::ZERO);

    for k in 0..(keyframes.len() - 1) {
        let a = keyframes[k];
        let b = keyframes[k + 1];
        let fwd: OffsetMatch = measure_offset(&frames[a].1, &frames[b].1, Offset::ZERO, search40)
            .expect("step forward");
        let rev: OffsetMatch = measure_offset(
            &frames[b].1,
            &frames[a].1,
            Offset::new(-fwd.offset.dx, -fwd.offset.dy),
            search40,
        )
        .expect("step reverse");
        let rev_err = (fwd.offset.dx + rev.offset.dx)
            .abs()
            .max((fwd.offset.dy + rev.offset.dy).abs());

        report.step_total += 1;
        if fwd.confident {
            report.step_confident += 1;
            if rev_err > 3 {
                report.confident_bad_rev += 1;
            }
        } else {
            report.failures.push(format!(
                "{name} step {}->{}: not confident (score={:.4})",
                frames[a].0, frames[b].0, fwd.score
            ));
        }
        report.worst_rev_err = report.worst_rev_err.max(rev_err);
        if rev_err > 1 {
            report.failures.push(format!(
                "{name} step {}->{} reverse err={rev_err} (fwd={:?}, rev={:?})",
                frames[a].0, frames[b].0, fwd.offset, rev.offset
            ));
        }

        println!(
            "  step | {name} | {}->{} | {:?} | score={:.4} | confident={} | rev_err={rev_err}",
            frames[a].0, frames[b].0, fwd.offset, fwd.score, fwd.confident
        );

        let prev_cum = *cum_offsets.last().unwrap();
        cum_offsets.push(prev_cum + fwd.offset);
    }

    let span = *cum_offsets.last().unwrap();
    let x_dominant = span.dx.abs() >= span.dy.abs();
    let axis_len = if x_dominant { size.width } else { size.height } as f32;

    let mut overlay_count = 0usize;
    let mut last_i = 0usize;
    for i in 0..keyframes.len() {
        if i > 0 && i < last_i + 2 {
            continue;
        }
        for j in (i + 2)..keyframes.len() {
            let expected = cum_offsets[j] - cum_offsets[i];
            let frac = (if x_dominant {
                expected.dx.abs()
            } else {
                expected.dy.abs()
            }) as f32
                / axis_len;
            if !(0.25..=0.40).contains(&frac) {
                continue;
            }

            let mid_b = ((i + 1)..j).find(|&b| {
                let d1 = cum_offsets[b] - cum_offsets[i];
                let d2 = cum_offsets[j] - cum_offsets[b];
                !d1.is_near_zero(12) && !d2.is_near_zero(12)
            });

            let a = keyframes[i];
            let c = keyframes[j];
            let fwd = measure_offset(&frames[a].1, &frames[c].1, expected, search30)
                .expect("long forward");
            let rev = measure_offset(
                &frames[c].1,
                &frames[a].1,
                Offset::new(-fwd.offset.dx, -fwd.offset.dy),
                search30,
            )
            .expect("long reverse");
            let rev_err = (fwd.offset.dx + rev.offset.dx)
                .abs()
                .max((fwd.offset.dy + rev.offset.dy).abs());

            let mut chain_err = None;
            if let Some(b_idx) = mid_b {
                let b = keyframes[b_idx];
                let exp_ab = cum_offsets[b_idx] - cum_offsets[i];
                let exp_bc = cum_offsets[j] - cum_offsets[b_idx];
                let mab =
                    measure_offset(&frames[a].1, &frames[b].1, exp_ab, search30).expect("chain ab");
                let mbc =
                    measure_offset(&frames[b].1, &frames[c].1, exp_bc, search30).expect("chain bc");
                if !mab.confident || !mbc.confident {
                    report.failures.push(format!(
                        "{name} chain {}->{}->{}: submatch not confident ({}, {})",
                        frames[a].0, frames[b].0, frames[c].0, mab.confident, mbc.confident
                    ));
                }
                let summed = mab.offset + mbc.offset;
                let cerr = (fwd.offset.dx - summed.dx)
                    .abs()
                    .max((fwd.offset.dy - summed.dy).abs());
                chain_err = Some(cerr);
                report.worst_chain_err = report.worst_chain_err.max(cerr);
                if cerr > 2 {
                    report.failures.push(format!(
                        "{name} chain {}->{}->{}: A->C={:?} vs AB+BC={:?} (err={cerr})",
                        frames[a].0, frames[b].0, frames[c].0, fwd.offset, summed
                    ));
                }
            }

            report.long_total += 1;
            if fwd.confident {
                report.long_confident += 1;
                if rev_err > 3 {
                    report.confident_bad_rev += 1;
                }
            } else {
                report.failures.push(format!(
                    "{name} long {}->{}: not confident (score={:.4})",
                    frames[a].0, frames[c].0, fwd.score
                ));
            }
            report.worst_rev_err = report.worst_rev_err.max(rev_err);
            if rev_err > 1 {
                report.failures.push(format!(
                    "{name} long {}->{} reverse err={rev_err} (fwd={:?}, rev={:?})",
                    frames[a].0, frames[c].0, fwd.offset, rev.offset
                ));
            }

            println!(
                "  long | {name} | {}->{} | {:?} (exp={:?}) | score={:.4} | confident={} | rev_err={rev_err} | chain_err={chain_err:?}",
                frames[a].0, frames[c].0, fwd.offset, expected, fwd.score, fwd.confident
            );

            if overlay_count < 5 {
                let overlay_path = out_dir.join(format!(
                    "{name}-{}-{}-rect-overlay.bmp",
                    frames[a].0, frames[c].0
                ));
                write_blend_overlay(&overlay_path, &frames[a].1, &frames[c].1, fwd.offset);
                report.overlays.push(overlay_path);
                overlay_count += 1;
            }
            last_i = i;
            break;
        }
    }

    report
}

#[test]
#[ignore = "reads owner's captured BMP folders from MAPSTITCH_RECORDINGS"]
fn real_recordings() {
    let raw = env::var("MAPSTITCH_RECORDINGS").unwrap_or_else(|_| {
        "20261204-153948_L2;20261204-153802_L1;20261204-153902_L2;20261204-153830_L1;hard/L2-top-edge".to_string()
    });
    let out_dir = recordings_out_dir();
    let mut reports = Vec::new();
    let mut hard_failures = Vec::new();
    let mut persp_cache: HashMap<Size, Perspective> = HashMap::new();

    for spec in raw.split(';') {
        let Some((name, path)) = resolve_recording_dir(spec) else {
            println!(
                "SKIPPED recording '{}': folder not found on disk",
                spec.trim()
            );
            continue;
        };
        let mode = default_mode_for_name(&name);
        let rep = evaluate_set(&name, &path, mode, &out_dir, &mut persp_cache);
        if mode == SetMode::PassTarget && !rep.failures.is_empty() {
            hard_failures.extend(rep.failures.clone());
        }
        if (name == "20261204-153902_L2" || name == "hard_L2-top-edge") && rep.confident_bad_rev > 0
        {
            hard_failures.push(format!(
                "{name}: {} pairs marked confident=true with reverse error > 3 px",
                rep.confident_bad_rev
            ));
        }
        reports.push(rep);
    }

    if reports.is_empty() {
        println!("SKIPPED real_recordings: no recording folders resolved");
        return;
    }

    println!("\n=== SUMMARY ===");
    for r in &reports {
        println!(
            "{}: total={}, strict_still={}, keyframes={}, steps={}/{} conf, long={}/{} conf, confident_bad_rev={}, worst_rev={} px, worst_chain={} px, failures={}, overlays={}",
            r.name,
            r.total_frames,
            r.strict_still_frames,
            r.keyframes,
            r.step_confident,
            r.step_total,
            r.long_confident,
            r.long_total,
            r.confident_bad_rev,
            r.worst_rev_err,
            r.worst_chain_err,
            r.failures.len(),
            r.overlays.len()
        );
        for ov in &r.overlays {
            println!("  overlay: {}", ov.display());
        }
        for f in &r.failures {
            println!("  note/fail: {f}");
        }
    }

    assert!(
        hard_failures.is_empty(),
        "Pass-target recording checks failed ({} failures):\n{}",
        hard_failures.len(),
        hard_failures.join("\n")
    );
}

#[test]
#[ignore = "fits Perspective on the owner's main L1 and L2 recordings"]
fn fit_real_perspective() {
    for set_name in ["20261204-153948_L2", "20261204-153802_L1"] {
        let Some((name, path)) = resolve_recording_dir(set_name) else {
            println!("SKIPPED {set_name}: not found");
            continue;
        };
        let frames: Vec<Frame> = load_frames(&path).into_iter().map(|(_, f)| f).collect();
        let fit = fit_perspective_from_frames(&frames).expect("fit real perspective");
        println!(
            "FIT {name}: center=({:.2}, {:.2}), tilt_y={:.6e}, tilt_x={:.6e}, shear_x={:.6e}, horizon_px={:?}, pairs={}, blocks={}, rms_before={:.3} px, max_before={:.3} px, rms_after={:.3} px, max_after={:.3} px",
            fit.perspective.center_x,
            fit.perspective.center_y,
            fit.perspective.tilt_y,
            fit.perspective.tilt_x,
            fit.perspective.shear_x,
            fit.perspective.horizon_offset_px(),
            fit.pairs_used,
            fit.blocks_used,
            fit.rms_before_px,
            fit.max_before_px,
            fit.rms_after_px,
            fit.max_after_px,
        );
        assert!(
            fit.rms_after_px <= 1.5,
            "{name}: rms_after {:.3} > 1.5",
            fit.rms_after_px
        );
        assert!(
            fit.max_after_px <= 2.0,
            "{name}: max_after {:.3} > 2.0",
            fit.max_after_px
        );
    }
}
