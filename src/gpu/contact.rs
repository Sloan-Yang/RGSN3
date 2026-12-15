//! Optional paired surface from the resident's visual archive. Both actors
//! have already sampled the same XA frame, including seating and pose blends.
//! No independent clock: a held frame must give exactly the same geometry.
use super::{Bounds, Object, PickMesh};
use crate::{
    error, fitting,
    io::Reader,
    library::Library,
    profile::Body,
    rhythm::{Pulse, Route},
    rig::Part,
    scene::{Point, Scene},
    world::Appearance,
    Result,
};
use glam::{Mat4, Vec2, Vec3};
use super::{Queue,VertexBuffer,write_points};
use std::sync::Arc;

pub struct Contact {
    shapes: [Shape; 2],
    sweep: Sweep,
    applied: Option<(Route, f32, f32, f32)>,
}

#[derive(Clone, Copy)]
struct SurfacePoint {
    p: Vec3,
    n: Vec3,
}
struct Key {
    rest: SurfacePoint,
    goal: SurfacePoint,
    lift: f32,
}
struct Run {
    mesh: usize,
    start: usize,
    keys: Vec<Key>,
    // Local indices of the one-ring neighbourhood of the moving relief.
    faces: Vec<[usize; 3]>,
}
struct Shape {
    anchor: Point,
    runs: Vec<Run>,
}
struct Sweep {
    root: usize,
    tip: usize,
    start: usize,
    stride: usize,
    profile: Vec<SurfacePoint>,
    last: Option<Path>,
}

fn ease(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

// The route is chosen before the remaining half of the preparation swing.
// Likewise it is retained after separation until the next stable stop.
fn engagement(p: Pulse) -> f32 {
    if p.route.is_none() {
        return 0.;
    }
    match (p.code.as_bytes().first(), p.clip) {
        (Some(b'p' | b'q'), 3 | 4) => ease((p.progress - 0.035) / 0.72),
        (Some(b'p'), 20 | 21 | 40 | 43 | 51) | (Some(b'q'), 28 | 34) => 1. - ease(p.progress / 0.86),
        (Some(b'p'), 5..=19 | 22..=29 | 31..=39 | 48) => 1.,
        (Some(b'q'), 5..=24 | 31) => 1.,
        (Some(b'q'), 25) => 1. - 0.34 * ease(p.progress),
        (Some(b'q'), 26 | 27) => (if p.external { 1. } else { 0.66 }) * (1. - ease(p.progress)),
        _ => 0.,
    }
}

fn write(queue: &Queue, buffer: &VertexBuffer, mesh: &mut PickMesh, start: usize, len: usize) {
    // CPU picking uses the very same points. Invalidate even if only the
    // morph changed and the bone palette did not (e.g. a paused seek).
    mesh.cache.get_mut().bounds = Bounds::empty();
    write_points(queue,buffer,mesh.offset + start,&mesh.vertices[start..start + len]);
}

// AXM2 has two polar islands. Work in their intrinsic coordinates: distance
// from the centre in XYZ changes substantially as the artist's folds open.
// The last rows of both islands and their welded boundaries stay untouched.
fn relief(uv: Vec2, route: Route) -> f32 {
    let cy = if route == Route::Anal { 1536. } else { 512. };
    let q = (uv * Vec2::new(2688., 2048.) - Vec2::new(2368., cy)) / Vec2::new(240., -359.);
    let r = q.length();
    if r >= 0.75 { return 0.; }
    let band = |at: f32, width: f32| (-((r - at) / width).powi(2)).exp();
    let crest = match route {
        Route::Vaginal => {
            let side = q.x / r.max(0.1);
            let pad = side.abs() * (1. + 0.16 * side + 0.28 * q.y);
            let ridge = 0.405 + 0.019 * side + 0.028 * (q.y * 9.).sin();
            pad * (0.039 * band(ridge, 0.086) - 0.013 * band(0.522, 0.056)
                + 0.025 * band(0.651, 0.105)) + 0.012 * band(0.355, 0.089)
        }
        Route::Anal => {
            let phi = q.y.atan2(q.x);
            let folds = (13. * phi + 0.42 * (4. * phi).sin() + 3. * r).sin()
                + 0.43 * (19. * phi - 2.61 * r).sin();
            0.026 * band(0.432, 0.116) - 0.010 * folds * band(0.478, 0.157)
                - 0.007 * band(0.61, 0.065)
        }
    };
    let wall = ease((r - 0.19) / 0.14);
    (crest * wall - 0.048 * (1. - wall)) * ease((0.75 - r) / 0.11)
}

impl Run {
    fn prepare_faces(&mut self, mesh: &PickMesh) {
        if !self.keys.iter().any(|k| k.lift != 0.) { return; }
        let end = self.start + self.keys.len();
        for tri in mesh.indices.chunks_exact(3) {
            let face = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
            if face.iter().all(|&i| (self.start..end).contains(&i)) {
                let ids = face.map(|i| i - self.start);
                if ids.iter().any(|&i| self.keys[i].lift != 0.) { self.faces.push(ids); }
            }
        }
    }

    // Reconstruct normals from the posed patch itself. The input normals
    // remain intact at the UV split and are restored exactly on exit.
    fn shade(&self, dst: &mut [Point]) {
        for &ids in &self.faces {
            let [a,b,c] = ids.map(|i| Vec3::from(dst[i].position));
            let n = (b - a).cross(c - a);
            for i in ids {
                if self.keys[i].lift != 0. {
                    dst[i].normal = (Vec3::from(dst[i].normal) + n).to_array();
                }
            }
        }
        for (v,k) in dst.iter_mut().zip(&self.keys) {
            if k.lift != 0. {
                v.normal = Vec3::from(v.normal).try_normalize().unwrap_or(k.goal.n).to_array();
            }
        }
    }
}

impl Shape {
    fn read(r: &mut Reader<'_>, ax: &mut Object, body: &Body, groups: &[(usize, usize)], route: Route) -> Result<Self> {
        let locate = |id: usize| {
            let mut offset = 0;
            for &(mesh, len) in groups {
                if id < offset + len {
                    return Ok((mesh, id - offset));
                }
                offset += len;
            }
            Err(error("形态键顶点超出身体网格"))
        };
        let (m, i) = locate(r.u32()? as usize)?;
        let mut anchor = ax.pick_meshes[m].vertices[i];
        anchor.position = r.vec3()?.to_array();
        anchor.normal = Vec3::new(0., -1., r.f32()?).normalize().to_array();
        fitting::pelvis(&mut anchor, body.hips - 1., body.waist - 1.);
        let mut runs: Vec<Run> = Vec::new();
        let mut next = 0;
        for _ in 0..r.count(groups.iter().map(|g| g.1).sum(), "接触形态键")? {
            let id = r.u32()? as usize;
            if id < next {
                return Err(error("接触形态键顺序不符"));
            }
            next = id + 1;
            let (m, i) = locate(id)?;
            let mesh = &mut ax.pick_meshes[m];
            let v = mesh.vertices[i];
            let mut goal = Point { position: r.vec3()?.to_array(), normal: r.vec3()?.to_array(), ..v };
            fitting::pelvis(&mut goal, body.hips - 1., body.waist - 1.);
            let point = |v: Point| SurfacePoint { p: v.position.into(), n: v.normal.into() };
            let key = Key { rest: point(v), goal: point(goal), lift: relief(v.uv.into(), route) };
            // The axial turn has compact support and moves points only in YZ.
            let margin = Vec3::new(0., 0.5, 0.5);
            let bounds = &mut mesh.cache.get_mut().deformation;
            bounds.include(key.goal.p - key.rest.p - margin);
            bounds.include(key.goal.p - key.rest.p + margin);
            if !runs.last().is_some_and(|run| run.mesh == m && run.start + run.keys.len() == i) {
                runs.push(Run { mesh: m, start: i, keys: Vec::new(), faces: Vec::new() });
            }
            runs.last_mut().unwrap().keys.push(key);
        }
        for run in &mut runs { run.prepare_faces(&ax.pick_meshes[run.mesh]); }
        Ok(Self { anchor, runs })
    }

    fn apply(&self, queue: &Queue, ax: &mut Object, weight: f32, tilt: f32, roll: f32) {
        let pivot = Vec3::from(self.anchor.position);
        let lift = Vec3::from(self.anchor.normal) * roll;
        for run in &self.runs {
            let mesh = &mut ax.pick_meshes[run.mesh];
            let vertices = Arc::make_mut(&mut mesh.vertices);
            for (v, key) in vertices[run.start..].iter_mut().zip(&run.keys) {
                let (a, b) = (key.rest, key.goal);
                if weight == 0. {
                    v.position = a.p.to_array();
                    v.normal = a.n.to_array();
                    continue;
                }
                let mut p = a.p.lerp(b.p, weight) + lift * key.lift;
                let mut n = a.n.lerp(b.n, weight);
                // Rotate the wall toward the approaching surface. Fade the
                // rotation to zero before the surrounding skin leaves the key.
                // The gradient term is the inverse transpose of this twist.
                let d = p - pivot;
                let span = 0.61_f32.powi(2) - 0.235_f32.powi(2);
                let t = ((0.61_f32.powi(2) - d.length_squared()) / span).min(1.);
                if t > 0. && tilt != 0. {
                    let turn = glam::Mat3::from_rotation_x(tilt * ease(t));
                    let gradient = d * (-12. * tilt * t * (1. - t) / span);
                    n = turn * (n - gradient * n.dot(Vec3::X.cross(d)));
                    p = pivot + turn * d;
                }
                v.position = p.to_array();
                v.normal = if key.lift != 0. { [0.; 3] } else { n.normalize_or_zero().to_array() };
            }
            if weight > 0. && !run.faces.is_empty() { run.shade(&mut vertices[run.start..]); }
            write(queue, &ax.vertices, mesh, run.start, run.keys.len());
        }
    }

    fn frame(&self, ax: &Object, inverse: Mat4) -> (Vec3, Vec3, Vec3) {
        let mut skin = Mat4::ZERO;
        for (bone, w) in self.anchor.indices.into_iter().zip(self.anchor.weights) {
            skin += ax.rig.matrices[bone as usize] * w;
        }
        let local = inverse * skin;
        let x = local.transform_vector3(Vec3::X);
        let z = local.transform_vector3(Vec3::from(self.anchor.normal).cross(Vec3::X));
        let normal = x.cross(z).normalize_or_zero();
        (local.transform_point3(self.anchor.position.into()), normal, normal.cross(x).normalize_or_zero())
    }
}

impl Sweep {
    fn read(r: &mut Reader<'_>, player: &mut Scene) -> Result<Self> {
        let batch = player
            .batches
            .iter_mut()
            .find(|b| b.part == Part::PlayerDetail)
            .ok_or_else(|| error("配对模型缺少 S15 细节层"))?;
        // The upper atlas island is the chain, the lower one is the separate
        // skinned base. Retain the latter and the original material/mark UVs.
        let split = batch.vertices.partition_point(|v| v.uv[1] < 0.5);
        let chain = &batch.vertices[..split];
        let bone = |upper: bool| {
            chain
                .iter()
                .find(|v| if upper { v.uv[0] > 0.9 } else { v.uv[0] < 0.25 })
                .map(|v| v.indices[0])
                .ok_or_else(|| error("S15 接触骨骼缺失"))
        };
        let root = bone(true)?;
        let tip = bone(false)?;
        if root == tip
            || split == batch.vertices.len()
            || batch.vertices[split..].iter().any(|v| v.uv[1] < 0.5)
            || batch
                .indices
                .chunks_exact(3)
                .any(|tri| tri.iter().any(|&i| (i < split as u32) != (tri[0] < split as u32)))
        {
            return Err(error("S15 分区与接触曲面不匹配"));
        }
        batch.vertices.drain(..split);
        batch.indices.retain_mut(|i| {
            if *i >= split as u32 {
                *i -= split as u32;
                true
            } else {
                false
            }
        });
        let start = batch.vertices.len();
        let rings = r.count(256, "接触环数")?;
        let sides = r.count(256, "接触截面")?;
        if rings < 2 || sides < 3 {
            return Err(error("接触曲面不完整"));
        }
        let stride = sides + 1;
        let mut profile = Vec::with_capacity(stride * rings);
        batch.vertices.reserve(rings * stride + 1);
        batch.indices.reserve((rings * 2 - 1) * sides * 3);
        let vertex = |p: Vec3, n: Vec3, uv: Vec2| Point {
            position: p.to_array(),
            normal: n.to_array(),
            uv: uv.to_array(),
            indices: [root; 4],
            weights: [1., 0., 0., 0.],
        };
        for _ in 0..rings * stride {
            let (p, n, uv) = (r.vec3()?, r.vec3()?, r.vec2()?);
            profile.push(SurfacePoint { p, n });
            batch.vertices.push(vertex(p, n, uv));
        }
        let pole = batch.vertices.len() as u32;
        batch.vertices.push(vertex(Vec3::new(0., -0.016, 2.248), Vec3::Z, Vec2::new(0.15, 0.25)));
        for row in 0..rings {
            for j in 0..sides {
                let a = (start + row * stride + j) as u32;
                if row + 1 == rings {
                    batch.indices.extend([a, a + 1, pole]);
                } else {
                    let b = a + stride as u32;
                    batch.indices.extend([a, a + 1, b + 1, a, b + 1, b]);
                }
            }
        }
        Ok(Self { root: root as usize, tip: tip as usize, start, stride, profile, last: None })
    }

    fn update(&mut self, queue: &Queue, sx: &mut Object, path: Path) {
        if self.last.as_ref() == Some(&path) {
            return;
        }
        let Some(mesh) = sx.pick_meshes.iter_mut().find(|m| sx.draws[m.draw].part == Part::PlayerDetail) else {
            return;
        };
        let mut bounds = Bounds::empty();
        let mut x = Vec3::X;
        let mut pole = Vec3::ZERO;
        let mut tangent = Vec3::Z;
        let points = &mut Arc::make_mut(&mut mesh.vertices)[self.start..];
        for (dst, ring) in points.chunks_exact_mut(self.stride).zip(self.profile.chunks_exact(self.stride)) {
            let z = ring[0].p.z;
            let quarter = (self.stride - 1) / 4;
            let radius = (ring[quarter].p.x - ring[3 * quarter].p.x) * 0.5;
            let (center, axis, compression) = path.section(z, radius);
            // Parallel transport keeps each UV meridian continuous through a
            // bend. XA may collapse its last two links onto the same point.
            let next = axis.try_normalize().unwrap_or(tangent);
            x = glam::Quat::from_rotation_arc(tangent, next) * x;
            tangent = next;
            let y = tangent.cross(x).normalize_or_zero();
            x = y.cross(tangent);
            let mut low = Vec3::splat(f32::INFINITY);
            let mut high = Vec3::splat(f32::NEG_INFINITY);
            for (v, src) in dst.iter_mut().zip(ring) {
                let pos = center + (x * src.p.x + y * src.p.y) * compression;
                v.position = pos.to_array();
                v.normal = (x * src.n.x + y * src.n.y + tangent * src.n.z).to_array();
                low = low.min(pos);
                high = high.max(pos);
            }
            bounds.include(low);
            bounds.include(high);
            pole = center - y * (0.016 * compression) + tangent * 0.001;
        }
        let last = points.last_mut().unwrap();
        last.position = pole.to_array();
        last.normal = tangent.to_array();
        bounds.include(pole);
        // The transported normal alone misses the changing radius, taper
        // and curvature. Use adjacent meridians of the final sweep, wrapping
        // across the duplicated UV column. Keep the rounded pole normal.
        let stride = self.stride;
        let sides = stride - 1;
        for start in (stride..self.profile.len()-stride).step_by(stride) {
            for j in 0..sides {
                let i = start + j;
                let p = |k: usize| Vec3::from(points[k].position);
                let around = p(i + 1) - p(if j == 0 { i + sides - 1 } else { i - 1 });
                let along = p(i + stride) - p(i - stride);
                let authored = Vec3::from(points[i].normal);
                if let Some(n) = around.cross(along).try_normalize() {
                    if n.dot(authored) > 0. {
                        points[i].normal = authored.lerp(n, 0.82).normalize().to_array();
                    }
                }
            }
            points[start + sides].normal = points[start].normal;
        }
        if let Some(bone) = mesh.cache.get_mut().bones.iter_mut().find(|b| b.index == self.root) {
            bone.bounds = bounds;
        }
        write(queue, &sx.vertices, mesh, self.start, self.profile.len() + 1);
        self.last = Some(path);
    }
}

// A cubic from the shared root to the selected rim, followed by the portion
// inside the blind recess. Work in SX root space, never screen or camera axes.
#[derive(PartialEq)]
struct Path {
    mouth: Vec3,
    start: Vec3,
    end: Vec3,
    station: f32,
    depth: f32,
    seat: f32,
    width: f32,
}
impl Path {
    fn new(natural: Vec3, target: Vec3, outward: Vec3, amount: f32, width: f32) -> Self {
        let guide = ease(amount / 0.62);
        let seat = ease((amount - 0.23) / 0.77);
        let push = ease((2.48 - target.length()) / 1.96);
        let mouth = natural.lerp(target + outward * (0.18 * (1. - seat)), guide);
        let distance = mouth.length();
        let direction = mouth.normalize_or_zero();
        let entering = (direction * 0.32 - outward).normalize_or_zero();
        let start = (direction + Vec3::Z * 0.42 + outward * (0.36 * guide)).normalize_or_zero() * distance;
        let end = direction.lerp(entering, guide).normalize_or_zero() * distance;
        Self {
            mouth,
            start,
            end,
            station: 2.248 - seat * (0.32 + push * 0.68),
            depth: seat * (0.144 + 0.135 * push),
            seat,
            width,
        }
    }
    fn section(&self, z: f32, radius: f32) -> (Vec3, Vec3, f32) {
        if z <= 0. {
            let t = (z + 0.325) / 0.325;
            let turn = self.start.normalize_or_zero() - Vec3::Z;
            return ((Vec3::Z + turn * (t * t)) * z, Vec3::Z + turn * (t * (3. * t - 2.)), 1.);
        }
        let t = (z / self.station).min(1.);
        let a = self.start - self.mouth;
        let b = self.mouth - self.end;
        let delta = a.lerp(b, t);
        let mut center = self.mouth * t + delta * (t * (1. - t));
        let tangent = self.mouth + delta * (1. - 2. * t) + (b - a) * (t * (1. - t));
        if z > self.station {
            center += self.end.normalize_or_zero() * self.depth * ((z - self.station) / (2.248 - self.station));
        }
        // A local shoulder leads into the compression band. Retain a fraction
        // of the source profile instead of flattening it to one diameter.
        let offset = z - self.station;
        let seal = ease((offset + 0.39) / 0.35);
        let shoulder = ease((offset + 0.68) / 0.37) * (1. - seal);
        let scale = 1. + self.seat * (0.043 * shoulder + 0.87 * seal * (self.width / radius.max(0.223) - 1.));
        (center, tangent, scale)
    }
}

impl Contact {
    pub fn load(lib: &Library, look: &Appearance, ax: &mut Object, player: &mut Scene) -> Result<Option<Self>> {
        let Some(pack) = lib.contact_pack(look) else { return Ok(None) };
        let bytes = pack.read("contact.bin")?;
        let mut r = Reader::new(&bytes);
        let groups: Vec<_> = ax
            .pick_meshes
            .iter()
            .enumerate()
            .filter(|(_, m)| ax.draws[m.draw].part == Part::Body)
            .map(|(i, m)| (i, m.vertices.len()))
            .collect();
        if r.take(4)? != b"AXM2" || groups.len() != 4 {
            return Err(error("接触形态版本或分区不符"));
        }
        for &(_, len) in &groups {
            if r.u32()? as usize != len {
                return Err(error("接触形态与当前体型网格不符"));
            }
        }
        let shapes = [
            Shape::read(&mut r, ax, &look.body, &groups, Route::Vaginal)?,
            Shape::read(&mut r, ax, &look.body, &groups, Route::Anal)?,
        ];
        let sweep = Sweep::read(&mut r, player)?;
        if r.left() != 0 {
            return Err(error("接触形态数据长度不符"));
        }
        Ok(Some(Self { shapes, sweep, applied: None }))
    }

    pub fn update(&mut self, queue: &Queue, ax: &mut Object, sx: &mut Object, pulse: Pulse, blend: f32) {
        let amount = engagement(pulse) * blend;
        let route = pulse.route.unwrap_or(Route::Vaginal);
        let index = |r| usize::from(r == Route::Anal);
        let root = sx.rig.matrices[self.sweep.root];
        if root.determinant().abs() < 1e-6 {
            return;
        }
        let inverse = root.inverse();
        let natural = inverse.transform_point3(sx.rig.matrices[self.sweep.tip].w_axis.truncate());
        let (target, normal, along) = self.shapes[index(route)].frame(ax, inverse);
        let hips = ax.style.as_ref().map_or(1., |look| look.body.hips * look.width);
        let load = ease((2.48 - target.length()) / 1.96);
        let pressure = 0.93 + 0.07 * load;
        let weight = ease((amount - 0.23) / 0.77) * pressure / hips.max(1.);
        // Share the approach angle between the two surfaces, especially for
        // the nearly tangential P10/P31 banks. Never use the camera's axes.
        let tilt = (target.dot(along).atan2(-target.dot(normal)) * 0.46).clamp(-0.78, 0.78) * weight;
        // As the key seats, the inner wall deepens and the outer crest rolls
        // with axial load. No spring integrator: scrubbing and pause are exact.
        let roll = weight * (0.55 + 0.57 * load + 0.38 * (1. - weight));
        let next = (weight > 0.).then_some((route, weight, tilt, roll));
        if self.applied != next {
            if let Some((old, _, _, _)) = self.applied.filter(|&(old, _, _, _)| old != route || next.is_none()) {
                self.shapes[index(old)].apply(queue, ax, 0., 0., 0.);
            }
            if next.is_some() {
                self.shapes[index(route)].apply(queue, ax, weight, tilt, roll);
            }
            self.applied = next;
        }
        // Visibility is independent of simulation: the posed endpoint also
        // supplies the launch position when the player hides their model.
        let outward = normal * tilt.cos() - along * tilt.sin();
        let width = (if route == Route::Anal { 0.21 } else { 0.218 }) * hips.min(1.) * pressure;
        self.sweep.update(queue, sx, Path::new(natural, target, outward, amount, width));
        sx.contact_light = [
            root.transform_point3(target).extend(width).to_array(),
            root.transform_vector3(outward).normalize_or_zero().extend(weight).to_array(),
        ];
    }
}

#[cfg(all(test,feature = "native"))]
mod tests;
