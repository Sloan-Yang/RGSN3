//! A shot leaves the posed pole once. It never follows an actor, camera or
//! later change of aim. Only the swept leading drop can transfer a skin mark.
use super::{skin_position, Mat4, Object, Part, Pass, Point, Renderer, Scene, Surface, Vec3};
use crate::{error, intimacy::Marks, scene::Batch, Result};
use bytemuck::Zeroable;
use std::{mem::size_of, sync::Arc};

const GRAVITY: Vec3 = Vec3::new(0., -44., 0.);
const FLIGHT: f32 = 0.64;
const SPLASH: f32 = 0.23;
const TURN: f32 = 2.3999631; // golden angle, so rapid clicks do not alternate between two lines

fn pole(sx: &Object) -> Option<(Vec3, Vec3)> {
    let mesh = sx.pick_meshes.iter().find(|m| sx.draws[m.draw].part == Part::PlayerDetail)?;
    // Contact::Sweep writes its terminal tangent into this rigid pole normal.
    let point = mesh.vertices.last()?;
    let root = sx.rig.matrices[point.indices[0] as usize];
    let axis = root.transform_vector3(point.normal.into()).try_normalize()?;
    Some((skin_position(point, &sx.rig.matrices), axis))
}

#[derive(Clone, Copy)]
struct ArcPath {
    origin: Vec3,
    velocity: Vec3,
}
impl ArcPath {
    fn at(self, t: f32) -> Vec3 {
        self.origin + (self.velocity + GRAVITY * (0.5 * t)) * t
    }
    fn tangent(self, t: f32) -> Vec3 {
        self.velocity + GRAVITY * t
    }
}

// Aim into a fan of different ranges and elevations in front of the pole.
// Sample sparse, posed triangle centers only on the click, not per frame.
// The chosen triangle is never used as evidence that anything actually hit.
fn aim(ax: &Object, origin: Vec3, axis: Vec3, phase: f32) -> Vec3 {
    let (x, y) = axis.any_orthonormal_pair();
    let (sin, cos) = phase.sin_cos();
    let reach = 3.4 + 1.9 * (phase * 1.7).sin();
    let preferred = (axis + (x * cos + y * sin) * (0.76 + 0.39 * (phase * 0.6).sin())).normalize();
    let speed = 17. + sin * 2.;
    let mut velocity = preferred * speed;
    let mut best = f32::NEG_INFINITY;
    for mesh in &ax.pick_meshes {
        if ax.draws[mesh.draw].part != Part::Body { continue; }
        let stride = (mesh.indices.len() / (3 * 256)).max(1);
        for tri in mesh.indices.chunks_exact(3).step_by(stride) {
            let [a,b,c] = [tri[0],tri[1],tri[2]].map(|i| skin_position(&mesh.vertices[i as usize], &ax.rig.matrices));
            let delta = (a + b + c) / 3. - origin;
            let distance = delta.length();
            if !(0.32..8.).contains(&distance) { continue; }
            let time = 0.095 + distance / speed;
            let launch = delta / time - GRAVITY * (0.5 * time);
            let dir = launch.normalize_or_zero();
            if dir.dot(axis) < 0.08 { continue; }
            let normal = (b - a).cross(c - a).normalize_or_zero();
            let facing = -normal.dot((launch + GRAVITY * time).normalize_or_zero());
            if facing < 0.12 { continue; }
            let score = dir.dot(preferred) + facing * 0.16 - 0.025 * (distance - reach).powi(2);
            if score > best {
                best = score;
                velocity = launch;
            }
        }
    }
    velocity
}

// Ignore garments here, but not in the depth pass. Use the same front-face,
// opacity, skinning, and current-pose acceleration cache as the scene picker.
fn sweep(ax: &Object, start: Vec3, end: Vec3) -> Option<(f32, Vec3)> {
    let step = end - start;
    let length = step.length();
    if length == 0. { return None; }
    let direction = step / length;
    let mut limit = length + 1e-6;
    let mut hit = None;
    for mesh in &ax.pick_meshes {
        let draw = &ax.draws[mesh.draw];
        if draw.part != Part::Body { continue; }
        if let Some((d, rest)) = mesh.pick(start, direction, limit, &ax.rig.matrices, None, draw.rendered_surface) {
            limit = d;
            hit = Some(((d / length).min(1.), rest));
        }
    }
    hit
}

struct Jet {
    path: ArcPath,
    phase: f32,
    age: f32,
    impact: Option<(f32, Vec3)>, // time and world position, never a future target
}
impl Jet {
    fn advance(&mut self, dt: f32, mut trace: impl FnMut(Vec3, Vec3) -> Option<(f32, Vec3)>) -> Option<Vec3> {
        let mut t = self.age;
        self.age += dt;
        if self.impact.is_some() { return None; }
        // Bound the chord error on a slow frame, without advancing the actor's
        // animation again. A ray to infinity would stain well before arrival.
        let end = self.age.min(FLIGHT);
        while t < end {
            let next = (t + 1. / 48.).min(end);
            let (a, b) = (self.path.at(t), self.path.at(next));
            if let Some((u, rest)) = trace(a, b) {
                self.impact = Some((t + (next - t) * u, a.lerp(b, u)));
                return Some(rest);
            }
            t = next;
        }
        None
    }

    fn append(&self, points: &mut Vec<Point>) {
        let end = self.impact.map_or(self.age, |(at, _)| at);
        let fade = if self.impact.is_some() { 1. } else { ((FLIGHT - self.age) * 9.).min(1.) };
        // The tail keeps travelling after the leading drop lands; it neither
        // punches through the surface nor hangs between the two moving actors.
        let start = (self.age - 0.135).max(0.);
        if start < end {
            tube(points, self.path, start, end, 0.095 * fade, &STREAM);
        }
        if let Some((at, origin)) = self.impact {
            let t = self.age - at;
            let back = -self.path.tangent(at).normalize_or_zero();
            let (x,y) = back.any_orthonormal_pair();
            for i in 0..5 {
                let (s,c) = (self.phase + i as f32 * 1.257).sin_cos();
                let velocity = back * (1.6 + 0.8 * c) + (x * c + y * s) * (3.1 + s) + Vec3::Y * 1.5;
                let r = (0.044 + 0.012 * s) * (1. - (t / SPLASH).powi(2));
                tube(points, ArcPath { origin, velocity }, (t - 0.023).max(0.), t, r, &BEAD);
            }
        } else {
            let (x,y) = self.path.velocity.normalize().any_orthonormal_pair();
            for i in 0..3 {
                let t = self.age - 0.025 - 0.035 * i as f32;
                if t <= 0. { break; }
                let (s,c) = (self.phase + i as f32 * TURN).sin_cos();
                let velocity = self.path.velocity * (0.88 + 0.08 * s) + (x * c + y * s) * 1.65;
                let path = ArcPath { origin: self.path.origin, velocity };
                tube(points, path, (t - 0.015).max(0.), t, (0.041 + c * 0.009) * fade, &BEAD);
            }
        }
    }
}

// One fixed topology for a rounded, necking stream and the separate beads.
// All active shots share one identity palette, one draw and one vertex write.
const STREAM: [f32; 9] = [0., 0.35, 0.46, 0.39, 0.62, 0.75, 0.89, 1., 0.];
const BEAD: [f32; 9] = [0., 0.58, 0.78, 0.92, 1., 0.98, 0.89, 0.67, 0.];
const D: f32 = std::f32::consts::FRAC_1_SQRT_2;
const RING: [(f32,f32); 8] = [(1.,0.),(D,D),(0.,1.),(-D,D),(-1.,0.),(-D,-D),(0.,-1.),(D,-D)];
const SIDES: usize = RING.len();
const POINTS: usize = SIDES * STREAM.len();
const INDICES: usize = (STREAM.len() - 1) * SIDES * 6;

fn tube(points: &mut Vec<Point>, path: ArcPath, start: f32, end: f32, radius: f32, profile: &[f32; 9]) {
    let right = path.velocity.normalize().any_orthonormal_vector();
    for (i, &width) in profile.iter().enumerate() {
        let t = start + (end - start) * (i as f32 / (profile.len() - 1) as f32);
        let center = path.at(t);
        let tangent = path.tangent(t).normalize_or_zero();
        let up = tangent.cross(right).normalize_or_zero();
        let x = up.cross(tangent);
        for (c,s) in RING {
            let radial = x * c + up * s;
            let n = if i == 0 { -tangent } else if i + 1 == profile.len() { tangent } else { radial };
            points.push(Point {
                position: (center + radial * (width * radius)).to_array(), normal: n.to_array(),
                uv: [0.; 2], indices: [0; 4], weights: [1.,0.,0.,0.],
            });
        }
    }
}

fn mesh(gpu: &Renderer, count: usize) -> Result<Object> {
    let mut scene = Scene::default();
    scene.rig.matrices.push(Mat4::IDENTITY);
    let mut indices = Vec::with_capacity(count * INDICES);
    for i in 0..count {
        for row in 0..STREAM.len()-1 {
            let base = (i * POINTS + row * SIDES) as u32;
            for j in 0..SIDES {
                let a = base + j as u32;
                let b = base + ((j+1) % SIDES) as u32;
                indices.extend([a,b,a+SIDES as u32, b,b+SIDES as u32,a+SIDES as u32]);
            }
        }
    }
    scene.batches.push(Batch {
        part: Part::Prop, name: "paired jets".into(), pass: Pass::Opaque,
        surface: Surface { color: [0.99,0.94,0.87,1.], params: [4.,0.,0.,0.] },
        texture: Arc::new(image::RgbaImage::from_pixel(1,1,image::Rgba([255;4]))),
        vertices: vec![Point::zeroed(); count * POINTS], indices, facial: vec![],
    });
    gpu.upload(scene, None)
}

#[derive(Default)]
pub(crate) struct Jets {
    flights: Vec<Jet>,
    phase: f32,
    points: Vec<Point>,
    object: Option<Box<Object>>,
}
impl Jets {
    pub(crate) fn active(&self) -> bool { !self.flights.is_empty() }
    pub(crate) fn clear(&mut self) {
        self.flights.clear();
        self.points.clear();
    }
    pub(crate) fn visible(&mut self) -> Option<&mut Object> {
        if self.points.is_empty() { None } else { self.object.as_deref_mut() }
    }
    pub(crate) fn update(&mut self, gpu: &Renderer, ax: &Object, sx: &Object, dt: f32, shots: usize, marks: &mut Marks) -> Result<()> {
        if dt <= 0. || (shots == 0 && self.flights.is_empty()) { return Ok(()); }
        if shots != 0 {
            let (origin, axis) = pole(sx).ok_or_else(|| error("配对接触曲面缺少末端"))?;
            for _ in 0..shots {
                let velocity = aim(ax, origin, axis, self.phase);
                self.flights.push(Jet { path: ArcPath { origin, velocity }, phase: self.phase, age: 0., impact: None });
                self.phase = (self.phase + TURN) % std::f32::consts::TAU;
            }
        }
        self.points.clear();
        self.flights.retain_mut(|jet| {
            if let Some(rest) = jet.advance(dt, |a,b| sweep(ax,a,b)) { marks.deposit(rest); }
            if jet.age >= jet.impact.map_or(FLIGHT, |(at,_)| at + SPLASH) { return false; }
            jet.append(&mut self.points);
            true
        });
        let count = self.points.len() / POINTS;
        if count == 0 { return Ok(()); }
        if self.object.as_ref().is_none_or(|o| o.indices.size() < (count * INDICES * size_of::<u32>()) as u64) {
            self.object = Some(Box::new(mesh(gpu, count.max(8).next_power_of_two())?));
        }
        let object = self.object.as_mut().unwrap();
        object.draws[0].range.end = (count * INDICES) as u32;
        object.write_effect_points(&gpu.queue, &self.points);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        gpu::{contact::Contact, Camera, PickMesh},
        library::Library, link_effects::LinkEffects, links,
        rhythm::{Pulse, Route}, world::Appearance,
    };

    fn flight() -> Jet {
        Jet {
            path: ArcPath { origin: Vec3::ZERO, velocity: Vec3::new(0.,3.,12.) },
            age: 0., phase: 0., impact: None,
        }
    }

    #[test]
    fn flight_hits_the_current_skin_once_not_the_launch_pose_or_a_future_point() {
        let vertices = [[-2.,-2.,0.],[0.,2.,0.],[2.,-2.,0.]].map(|position| Point {
            position, normal: [0.,0.,-1.], uv: [0.;2], indices: [0;4], weights: [1.,0.,0.,0.],
        });
        let texture = image::RgbaImage::from_pixel(1, 1, image::Rgba([255;4]));
        let mesh = &PickMesh::new(0,0,vertices.into(),vec![0,1,2],Arc::new(texture),false);
        let surface = Surface { color: [1.;4], params: [0.;4] };
        let trace = |offset| move |a: Vec3, b: Vec3| {
            let len = a.distance(b);
            mesh.pick(a, (b-a)/len, len, &[Mat4::from_translation(offset)], None, surface)
                .map(|(d,rest)| (d/len,rest))
        };
        let mut jet = flight();
        assert!(jet.advance(0.11, trace(Vec3::Z * 4.)).is_none());
        assert!(jet.advance(0., |_,_| panic!("paused sweep")).is_none());
        let shift = Vec3::new(0.45,0.,2.4);
        let rest = jet.advance(0.21, trace(shift)).unwrap();
        let (t, point) = jet.impact.unwrap();
        assert!((t-0.2).abs() < 1e-5);
        assert!(point.distance(Vec3::new(0.,-0.28,2.4)) < 0.003);
        assert!(rest.distance(point-shift) < 1e-5);
        assert!(jet.advance(0.02, |_,_| panic!("tail deposited twice")).is_none());
    }

    #[test]
    fn a_missed_shot_falls_and_sheds_smaller_beads_without_an_impact() {
        let mut jet = flight();
        let mut last = Vec3::ZERO;
        let mut miss = |a: Vec3, b: Vec3| {
            assert!(last.distance(a) < 1e-5);
            last = b;
            None
        };
        assert!(jet.advance(0.18, &mut miss).is_none());
        let mut points = Vec::new();
        jet.append(&mut points);
        let width = |i: usize| {
            let ring = &points[i*POINTS + 6*SIDES..];
            Vec3::from(ring[0].position).distance(ring[SIDES/2].position.into())
        };
        assert!(width(0) > 0.15);
        for i in 1..4 { assert!((0.04..0.11).contains(&width(i))); }
        assert!(jet.advance(1., &mut miss).is_none());
        assert!(last.distance(jet.path.at(FLIGHT)) < 1e-5 && last.y < -6.);
        assert!(jet.impact.is_none());
    }

    #[test]
    #[ignore = "requires installed paired surfaces, paired banks and WGPU"]
    fn installed_paired_click_jets_hit_diverse_skin_and_pause() -> Result<()> {
        let root = std::env::var("RGSN3_ROOT").unwrap_or_else(|_| crate::DEFAULT_ROOT.into());
        let lib = Library::open(std::path::Path::new(&root))?;
        let table = links::table(&lib)?;
        let gpu = Renderer::offscreen([320,256])?;
        let mut look = Appearance { model: "sample_004".into(), outfit: "COS2".into(), ..Default::default() };
        for (code, clip) in [("p10",30), ("q40",27), ("p30",30), ("q41",26)] {
            if code == "p30" && lib.visuals.contains_key("liumengli2") {
                look.model = "liumengli2".into();
            }
            let banks = table[code].load(&lib)?;
            let scene = Scene::dressed_group(&lib, banks.ax.as_deref().unwrap(), &look, code)?;
            let mut ax = gpu.upload(scene, banks.ax.clone())?;
            ax.apply_style(&gpu.queue, &look);
            ax.preview_unclothed = code.starts_with('p');
            let mut player = Scene::player(&lib, banks.sx.as_deref().unwrap())?;
            let mut pair = Contact::load(&lib, &look, &mut ax, &mut player)?.expect("preview contact");
            let mut sx = gpu.upload(player, banks.sx.clone())?;
            sx.player_undressed = true;
            sx.player_detail_hidden = code == "q41";
            sx.world = Mat4::from_translation(Vec3::new(48.,1.8,-80.)) * Mat4::from_rotation_y(1.17);
            ax.world = sx.world;
            let mut jets = Jets::default();
            let mut marks = Marks::default();
            let mut landings = Vec::new();
            let mut fired = 0;
            let dt = 0.025;
            for frame in 0..88 {
                let progress = if clip == 30 { 0.25 + frame as f32 * 0.004 } else { (0.89 + frame as f32 * 0.005).min(1.) };
                let route = if clip == 26 || code == "p30" { Route::Anal } else { Route::Vaginal };
                let p = Pulse { code, clip, dt, external: true, progress, route: Some(route), ..Default::default() };
                for o in [&mut ax,&mut sx] {
                    let c = &o.bank.as_ref().unwrap().clips[clip];
                    o.motion.clip = clip;
                    o.motion.time_override = Some(c.start + (c.end-c.start)*progress);
                    o.sample();
                }
                pair.update(&gpu.queue, &mut ax, &mut sx, p, 1.);
                let shots = if frame == 0 { 2 } else { usize::from(frame <= 40 && frame % 4 == 0) };
                jets.update(&gpu, &ax, &sx, dt, shots, &mut marks)?;
                fired += shots;
                let (origin, axis) = pole(&sx).unwrap();
                for jet in jets.flights.iter().rev().take(shots) {
                    assert_eq!(jet.path.origin, origin);
                    assert!(jet.path.velocity.dot(axis) > 0., "{code}: reversed launch");
                }
                for jet in &jets.flights {
                    if let Some((t,point)) = jet.impact {
                        if jet.age - t < dt { landings.push(point); }
                    }
                }
                if frame == 2 {
                    assert_eq!(jets.flights.len(), 2);
                    let first = jets.flights[0].path;
                    let focus = first.at(0.05);
                    let side = first.velocity.cross(Vec3::Y).try_normalize().unwrap_or(Vec3::X);
                    let camera = Camera { eye: focus + side * 4., focus, fov: 45., hour: 12., inside: true };
                    gpu.draw_posed(&camera, &mut [jets.visible().unwrap()]);
                    let pic = gpu.snapshot()?;
                    assert!(pic.pixels().filter(|p| p[0] > 235 && p[1] > 235 && p[2] > 235).count() > 8);
                    let frozen = marks;
                    jets.update(&gpu, &ax, &sx, 0., 0, &mut marks)?;
                    gpu.draw_posed(&camera, &mut [jets.visible().unwrap()]);
                    assert_eq!(pic, gpu.snapshot()?);
                    assert!(marks == frozen);
                }
            }
            assert!(jets.visible().is_none(), "{code}: stale pooled geometry");
            let span = landings.iter().flat_map(|a| landings.iter().map(move |b| a.distance(*b))).fold(0., f32::max);
            println!("{} {code}: {fired} shots, {} hits, {} deposits, {span:.2} span", look.model, landings.len(), marks.deposits());
            assert!(span > 0.35 && marks.deposits() >= 2 && marks.deposits() <= fired, "{code}: insufficient hit diversity");
            // Running the public path on a peak without a shot must not revive
            // the stock sequence, even after the input window has closed.
            let mut effects = LinkEffects::default();
            let peak = Pulse { code, clip, dt, external: true, male_peak: true, ..Default::default() };
            effects.update_interactive(&lib, &gpu, &ax, &sx, peak, 0, &mut marks)?;
            assert!(effects.visible().next().is_none());
            let after = Pulse { male_peak: false, ..peak };
            effects.update_interactive(&lib, &gpu, &ax, &sx, after, 1, &mut marks)?;
            assert_eq!(effects.visible().count(), 1);
            assert!(effects.has_jets());
            for _ in 0..38 { effects.update_interactive(&lib, &gpu, &ax, &sx, after, 0, &mut marks)?; }
            assert!(!effects.has_jets(), "{code}: expired shot still blocks the next pose");
            assert!(effects.visible().next().is_none(), "{code}: unwanted follow-up burst");
        }
        Ok(())
    }
}
