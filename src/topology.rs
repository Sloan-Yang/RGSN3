//! Diagnose the assembled rest mesh. Material batches and UV islands split
//! indices, so weld by position for this check, without changing the vertex data.
use crate::{rig::Part, scene::Scene};
use serde::Serialize;
use std::collections::HashMap;

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize)]
pub struct BodyTopology {
    pub triangles: usize,
    pub neck_edges: usize,
    pub open_edges: usize,
    pub non_manifold: usize,
    pub degenerate: usize,
}

impl BodyTopology {
    pub fn closed_below_neck(&self) -> bool {
        self.triangles > 0 && self.open_edges == 0 && self.non_manifold == 0
            && self.degenerate == 0
    }
}

type Key = [u32; 3];
type Edge = [Key; 2];

fn key(p: &crate::scene::Point) -> Key {
    p.position.map(|x| if x == 0. { 0 } else { x.to_bits() })
}

fn pos(k: Key) -> glam::Vec3 {
    glam::Vec3::from_array(k.map(f32::from_bits))
}

fn edges(batches: &[crate::scene::Batch]) -> (HashMap<Edge, (u32, bool)>, BodyTopology) {
    let mut edges = HashMap::new();
    let mut report = BodyTopology::default();
    for batch in batches.iter().filter(|b| b.part == Part::Body) {
        for tri in batch.indices.chunks_exact(3) {
            let at = |i: u32| key(&batch.vertices[i as usize]);
            let [a, b, c] = [at(tri[0]), at(tri[1]), at(tri[2])];
            report.triangles += 1;
            if a == b || b == c || a == c {
                report.degenerate += 1;
                continue;
            }
            for (u, v) in [(a, b), (b, c), (c, a)] {
                edges.entry([u.min(v), u.max(v)]).or_insert((0, u > v)).0 += 1;
            }
        }
    }
    (edges, report)
}

/// Weld only mutually closest, oppositely wound boundary edges. A few
/// edited bodies have gaps of up to 0.056 units. The two ends must match
/// independently. Preserve per-island UVs and normals, share skin weights.
pub(crate) fn stitch(batches: &mut [crate::scene::Batch]) {
    let (counts, _) = edges(batches);
    let mut open: Vec<_> = counts.into_iter().filter(|(_, (n, _))| *n == 1)
        .map(|([a, b], (_, reverse))| if reverse { [b, a] } else { [a, b] })
        .collect();
    open.sort_unstable();
    let mut remap = HashMap::new();
    let mut closest = vec![(0.06_f32.powi(2), None); open.len()];
    // Sort the reverse endpoints by X to avoid a quadratic scan on damaged models.
    let mut by_end: Vec<_> = (0..open.len()).collect();
    by_end.sort_by(|&i, &j| pos(open[i][1]).x.total_cmp(&pos(open[j][1]).x));
    for (i, &[a, b]) in open.iter().enumerate() {
        let start = by_end.partition_point(|&j| pos(open[j][1]).x < pos(a).x - 0.06);
        for &j in &by_end[start..] {
            let [d, c] = open[j];
            if pos(c).x > pos(a).x + 0.06 { break; }
            if i == j || a == d || b == c { continue; }
            let dist = pos(a).distance_squared(pos(c)).max(pos(b).distance_squared(pos(d)));
            if dist < closest[i].0 { closest[i] = (dist, Some(j)); }
        }
    }
    for (i, &(_, other)) in closest.iter().enumerate() {
        let Some(j) = other else { continue };
        if i >= j || closest[j].1 != Some(i) { continue; }
        for (x, y) in open[i].into_iter().zip(open[j].into_iter().rev()) {
            if x != y { remap.insert(x.max(y), x.min(y)); }
        }
    }
    let mut shared = HashMap::new();
    for batch in batches {
        for v in &mut batch.vertices {
            let mut k = key(v);
            while let Some(&to) = remap.get(&k) { k = to; }
            v.position = k.map(f32::from_bits);
            (v.indices, v.weights) = *shared.entry(k).or_insert((v.indices, v.weights));
        }
        let vertex = |i: u32| key(&batch.vertices[i as usize]);
        let mut used = 0;
        for i in (0..batch.indices.len()).step_by(3) {
            let [a, b, c] = [vertex(batch.indices[i]), vertex(batch.indices[i+1]), vertex(batch.indices[i+2])];
            if a != b && b != c && a != c {
                if i != used { batch.indices.copy_within(i..i+3, used); }
                used += 3;
            }
        }
        batch.indices.truncate(used);
    }
}

impl Scene {
    pub fn body_topology(&self) -> BodyTopology {
        let (counts, mut report) = edges(&self.batches);
        for (edge, (count, _)) in counts {
            match count {
                2 => (),
                // The head attaches separately along the neck rim.
                1 if edge.map(pos).iter().all(|p| p.y >= 17. && p.x.abs() < 0.8 && p.z.abs() < 0.8)
                    => report.neck_edges += 1,
                1 => report.open_edges += 1,
                _ => report.non_manifold += 1,
            }
        }
        report
    }
}
