//! Global tile position solver using weighted least squares over pairwise links.

use std::collections::{HashMap, VecDeque};

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::geometry::Point;
use crate::manifest::Link;
use crate::ports::TileId;

/// Links with Euclidean residual strictly above this threshold (in pixels) are flagged.
pub const RES_FLAG_THRESHOLD_PX: f64 = 3.0;

/// Residual for one input link after solving tile positions.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkResidual {
    pub a: TileId,
    pub b: TileId,
    pub residual_px: f64,
    pub dx_err: i32,
    pub dy_err: i32,
    pub flagged: bool,
}

/// Output of the global position solver.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SolveResult {
    pub positions: HashMap<TileId, Point>,
    pub residuals: Vec<LinkResidual>,
    pub flagged_links: Vec<LinkResidual>,
}

#[derive(Clone, Copy)]
struct Edge {
    a: usize,
    b: usize,
    dx: f64,
    dy: f64,
    base_weight: f64,
    weight: f64,
}

/// Solves global integer tile positions from pairwise links by weighted least squares.
///
/// Tile `(0, 0)` is fixed at `(0, 0)`. Confident links are weighted by `score`; unconfident
/// links are ignored during the solve. Outlier links with residual > 3 px are downweighted
/// via IRLS and flagged in the returned [`SolveResult`].
pub fn solve_positions(tiles: &[TileId], links: &[Link]) -> Result<SolveResult> {
    if tiles.is_empty() {
        return Err(Error::Invalid("no tiles to solve".into()));
    }

    let mut sorted = tiles.to_vec();
    sorted.sort_unstable_by_key(|t| (t.row, t.col));
    sorted.dedup();

    let n = sorted.len();
    let index_of: HashMap<TileId, usize> =
        sorted.iter().enumerate().map(|(i, &id)| (id, i)).collect();
    let anchor = index_of
        .get(&TileId { row: 0, col: 0 })
        .copied()
        .unwrap_or(0);

    let mut edges: Vec<Edge> = links
        .iter()
        .filter(|l| l.confident && l.score.is_finite() && l.score > 0.0)
        .filter_map(|l| {
            let &a = index_of.get(&l.a)?;
            let &b = index_of.get(&l.b)?;
            if a == b {
                return None;
            }
            let w = l.score as f64;
            Some(Edge {
                a,
                b,
                dx: l.offset.dx as f64,
                dy: l.offset.dy as f64,
                base_weight: w,
                weight: w,
            })
        })
        .collect();

    if !is_connected(n, anchor, &edges, |_| true) {
        return Err(Error::Invalid(
            "confident links do not form a connected graph from anchor".into(),
        ));
    }

    let (mut xs, mut ys) = bfs_initial_guess(n, anchor, &edges);
    if n > 1 {
        pcg_solve(n, anchor, &edges, true, &mut xs);
        pcg_solve(n, anchor, &edges, false, &mut ys);

        // If any confident link has an outlier residual (> threshold), run IRLS so a single
        // wrong link cannot pull neighbours away from the consensus grid.
        if edges
            .iter()
            .any(|e| edge_residual(e, &xs, &ys) > RES_FLAG_THRESHOLD_PX)
        {
            for _ in 0..6 {
                for e in &mut edges {
                    let r = edge_residual(e, &xs, &ys);
                    e.weight = if r <= RES_FLAG_THRESHOLD_PX {
                        e.base_weight
                    } else {
                        let ratio = RES_FLAG_THRESHOLD_PX / r;
                        e.base_weight * ratio.powi(4).max(1e-6)
                    };
                }
                pcg_solve(n, anchor, &edges, true, &mut xs);
                pcg_solve(n, anchor, &edges, false, &mut ys);
            }

            // Clean final L2 solve excluding persistent outliers if connectivity holds.
            let inliers: Vec<Edge> = edges
                .iter()
                .filter(|e| edge_residual(e, &xs, &ys) <= RES_FLAG_THRESHOLD_PX)
                .map(|e| Edge {
                    weight: e.base_weight,
                    ..*e
                })
                .collect();
            if is_connected(n, anchor, &inliers, |_| true) {
                pcg_solve(n, anchor, &inliers, true, &mut xs);
                pcg_solve(n, anchor, &inliers, false, &mut ys);
            }
        }
    }

    let mut positions = HashMap::with_capacity(n);
    for (i, &id) in sorted.iter().enumerate() {
        let p = if i == anchor {
            Point::new(0, 0)
        } else {
            Point::new(xs[i].round() as i32, ys[i].round() as i32)
        };
        positions.insert(id, p);
    }

    let mut residuals = Vec::with_capacity(links.len());
    let mut flagged_links = Vec::new();
    for l in links {
        if let (Some(&pa), Some(&pb)) = (positions.get(&l.a), positions.get(&l.b)) {
            let dx_err = (pb.x - pa.x) - l.offset.dx;
            let dy_err = (pb.y - pa.y) - l.offset.dy;
            let residual_px = (dx_err as f64).hypot(dy_err as f64);
            let flagged = residual_px > RES_FLAG_THRESHOLD_PX;
            let res = LinkResidual {
                a: l.a,
                b: l.b,
                residual_px,
                dx_err,
                dy_err,
                flagged,
            };
            if flagged {
                flagged_links.push(res);
            }
            residuals.push(res);
        }
    }

    Ok(SolveResult {
        positions,
        residuals,
        flagged_links,
    })
}

fn edge_residual(e: &Edge, xs: &[f64], ys: &[f64]) -> f64 {
    let rx = (xs[e.b] - xs[e.a]) - e.dx;
    let ry = (ys[e.b] - ys[e.a]) - e.dy;
    rx.hypot(ry)
}

fn is_connected(n: usize, anchor: usize, edges: &[Edge], keep: impl Fn(&Edge) -> bool) -> bool {
    if n <= 1 {
        return true;
    }
    let mut adj = vec![Vec::new(); n];
    for e in edges.iter().filter(|e| keep(e)) {
        adj[e.a].push(e.b);
        adj[e.b].push(e.a);
    }
    let mut seen = vec![false; n];
    let mut q = VecDeque::new();
    seen[anchor] = true;
    q.push_back(anchor);
    let mut count = 1usize;
    while let Some(u) = q.pop_front() {
        for &v in &adj[u] {
            if !seen[v] {
                seen[v] = true;
                count += 1;
                q.push_back(v);
            }
        }
    }
    count == n
}

fn bfs_initial_guess(n: usize, anchor: usize, edges: &[Edge]) -> (Vec<f64>, Vec<f64>) {
    let mut adj: Vec<Vec<(usize, f64, f64)>> = vec![Vec::new(); n];
    for e in edges {
        adj[e.a].push((e.b, e.dx, e.dy));
        adj[e.b].push((e.a, -e.dx, -e.dy));
    }
    let mut xs = vec![0.0f64; n];
    let mut ys = vec![0.0f64; n];
    let mut seen = vec![false; n];
    let mut q = VecDeque::new();
    seen[anchor] = true;
    q.push_back(anchor);
    while let Some(u) = q.pop_front() {
        for &(v, dx, dy) in &adj[u] {
            if !seen[v] {
                seen[v] = true;
                xs[v] = xs[u] + dx;
                ys[v] = ys[u] + dy;
                q.push_back(v);
            }
        }
    }
    (xs, ys)
}

/// Jacobi-preconditioned conjugate gradient on the reduced weighted graph Laplacian.
fn pcg_solve(n: usize, anchor: usize, edges: &[Edge], solve_x: bool, x: &mut [f64]) {
    x[anchor] = 0.0;

    let mut diag = vec![0.0f64; n];
    let mut rhs = vec![0.0f64; n];
    for e in edges {
        let d = if solve_x { e.dx } else { e.dy };
        diag[e.a] += e.weight;
        diag[e.b] += e.weight;
        rhs[e.a] -= e.weight * d;
        rhs[e.b] += e.weight * d;
    }
    rhs[anchor] = 0.0;

    let mut ax = vec![0.0f64; n];
    apply_laplacian(n, anchor, edges, x, &mut ax);

    let mut r = vec![0.0f64; n];
    let mut z = vec![0.0f64; n];
    let mut p = vec![0.0f64; n];
    let mut rz_old = 0.0f64;

    for i in 0..n {
        if i == anchor || diag[i] <= 0.0 {
            continue;
        }
        r[i] = rhs[i] - ax[i];
        z[i] = r[i] / diag[i];
        p[i] = z[i];
        rz_old += r[i] * z[i];
    }

    if rz_old <= 1e-24 {
        return;
    }

    let mut ap = vec![0.0f64; n];
    let max_iters = (n * 4).max(200);
    for _ in 0..max_iters {
        apply_laplacian(n, anchor, edges, &p, &mut ap);
        let mut p_ap = 0.0f64;
        for i in 0..n {
            p_ap += p[i] * ap[i];
        }
        if p_ap.abs() <= 1e-30 {
            break;
        }
        let alpha = rz_old / p_ap;

        let mut max_r = 0.0f64;
        let mut rz_new = 0.0f64;
        for i in 0..n {
            if i == anchor || diag[i] <= 0.0 {
                continue;
            }
            x[i] += alpha * p[i];
            r[i] -= alpha * ap[i];
            max_r = max_r.max(r[i].abs());
            z[i] = r[i] / diag[i];
            rz_new += r[i] * z[i];
        }

        if max_r < 1e-9 || rz_new <= 1e-24 {
            break;
        }
        let beta = rz_new / rz_old;
        for i in 0..n {
            if i != anchor {
                p[i] = z[i] + beta * p[i];
            }
        }
        rz_old = rz_new;
    }
}

fn apply_laplacian(n: usize, anchor: usize, edges: &[Edge], v: &[f64], out: &mut [f64]) {
    out[..n].fill(0.0);
    for e in edges {
        let diff = e.weight * (v[e.a] - v[e.b]);
        out[e.a] += diff;
        out[e.b] -= diff;
    }
    out[anchor] = 0.0;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Offset;

    fn grid_tiles(rows: u32, cols: u32) -> Vec<TileId> {
        let mut tiles = Vec::with_capacity((rows * cols) as usize);
        for row in 0..rows {
            for col in 0..cols {
                tiles.push(TileId { row, col });
            }
        }
        tiles
    }

    fn true_pos(id: TileId, step_x: i32, step_y: i32) -> Point {
        Point::new(id.col as i32 * step_x, id.row as i32 * step_y)
    }

    fn build_links(rows: u32, cols: u32, step_x: i32, step_y: i32) -> Vec<Link> {
        let mut links = Vec::new();
        for row in 0..rows {
            for col in 0..cols {
                let b = TileId { row, col };
                if col > 0 {
                    let a = TileId { row, col: col - 1 };
                    links.push(Link {
                        a,
                        b,
                        offset: Offset::new(step_x, 0),
                        score: 0.95,
                        confident: true,
                    });
                }
                if row > 0 {
                    let a = TileId { row: row - 1, col };
                    links.push(Link {
                        a,
                        b,
                        offset: Offset::new(0, step_y),
                        score: 0.95,
                        confident: true,
                    });
                }
            }
        }
        links
    }

    fn max_pos_error(positions: &HashMap<TileId, Point>, step_x: i32, step_y: i32) -> i32 {
        positions
            .iter()
            .map(|(&id, &pos)| {
                let expected = true_pos(id, step_x, step_y);
                (pos.x - expected.x).abs().max((pos.y - expected.y).abs())
            })
            .max()
            .unwrap_or(0)
    }

    #[test]
    fn exact_6x8_grid_gives_exact_positions() {
        let tiles = grid_tiles(6, 8);
        let links = build_links(6, 8, 520, 390);
        let solved = solve_positions(&tiles, &links).expect("solve exact 6x8");

        assert_eq!(
            solved.positions[&TileId { row: 0, col: 0 }],
            Point::new(0, 0)
        );
        assert_eq!(max_pos_error(&solved.positions, 520, 390), 0);
        assert!(solved.flagged_links.is_empty());
    }

    #[test]
    fn noisy_6x8_grid_stays_within_2px_without_row_drift() {
        let tiles = grid_tiles(6, 8);
        let mut links = build_links(6, 8, 520, 390);
        for (i, link) in links.iter_mut().enumerate() {
            // Deterministic +/-1 px noise on every link.
            let nx = if i % 2 == 0 { 1 } else { -1 };
            let ny = if (i / 2) % 2 == 0 { -1 } else { 1 };
            link.offset = link.offset + Offset::new(nx, ny);
        }

        let solved = solve_positions(&tiles, &links).expect("solve noisy 6x8");
        let max_err = max_pos_error(&solved.positions, 520, 390);

        let mid_col_err = (0..6u32)
            .map(|r| {
                let id = TileId { row: r, col: 3 };
                let p = solved.positions[&id];
                let e = true_pos(id, 520, 390);
                (p.x - e.x).abs().max((p.y - e.y).abs())
            })
            .max()
            .unwrap();
        let last_col_err = (0..6u32)
            .map(|r| {
                let id = TileId { row: r, col: 7 };
                let p = solved.positions[&id];
                let e = true_pos(id, 520, 390);
                (p.x - e.x).abs().max((p.y - e.y).abs())
            })
            .max()
            .unwrap();

        eprintln!(
            "noisy 6x8 solver: max_err={max_err}, mid_col_err={mid_col_err}, last_col_err={last_col_err}"
        );
        assert!(max_err <= 2, "max_err {max_err} > 2");
        assert!(
            last_col_err <= mid_col_err + 1,
            "row drift detected: last={last_col_err} > mid={mid_col_err} + 1"
        );
        assert!(solved.flagged_links.is_empty());
    }

    #[test]
    fn wrong_link_plus_40px_is_flagged_and_positions_stay_within_2px() {
        let tiles = grid_tiles(6, 8);
        let mut links = build_links(6, 8, 520, 390);
        let bad_a = TileId { row: 2, col: 3 };
        let bad_b = TileId { row: 2, col: 4 };
        let bad_link = links
            .iter_mut()
            .find(|l| l.a == bad_a && l.b == bad_b)
            .expect("target link exists");
        bad_link.offset.dx += 40;

        let solved = solve_positions(&tiles, &links).expect("solve with 40px outlier");
        let max_err = max_pos_error(&solved.positions, 520, 390);

        eprintln!(
            "outlier 6x8 solver: max_err={max_err}, flagged={:?}",
            solved.flagged_links
        );
        assert!(max_err <= 2, "max_err {max_err} > 2");
        assert_eq!(solved.flagged_links.len(), 1);
        assert_eq!(solved.flagged_links[0].a, bad_a);
        assert_eq!(solved.flagged_links[0].b, bad_b);
        assert!(solved.flagged_links[0].residual_px > RES_FLAG_THRESHOLD_PX);
    }

    #[test]
    fn unconfident_links_are_ignored_during_solve() {
        let tiles = grid_tiles(2, 2);
        let mut links = build_links(2, 2, 100, 100);
        links.push(Link {
            a: TileId { row: 0, col: 0 },
            b: TileId { row: 0, col: 1 },
            offset: Offset::new(900, 900),
            score: 0.99,
            confident: false,
        });
        let solved = solve_positions(&tiles, &links).expect("solve ignoring unconfident");
        assert_eq!(max_pos_error(&solved.positions, 100, 100), 0);
        assert_eq!(solved.flagged_links.len(), 1);
    }
}
