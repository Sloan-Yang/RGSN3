//! Small swept surfaces in model space. Every closed loft has two single
//! poles; adjacent rings share vertices, including across the back seam.
use super::Part;
use crate::scene::{Batch, Pass, Point, Surface};
use glam::{vec3, Mat4, Quat, Vec3};
use image::{Rgba, RgbaImage};
use std::{f32::consts::{PI, TAU}, sync::Arc};

pub(super) const INK: u32 = 0x392535;
pub(super) const CREAM: u32 = 0xfff4da;
pub(super) const GOLD: u32 = 0xffc95c;
// The lower half of the atlas is a continuous swatch of printed fabric.
pub(super) const PRINT: u32 = 0x1000000;

fn rgb(c: u32) -> Vec3 {
    let [_, r, g, b] = c.to_be_bytes();
    vec3(r as f32, g as f32, b as f32)
}

fn pixel(c: Vec3) -> Rgba<u8> { Rgba([c.x as u8, c.y as u8, c.z as u8, 255]) }

fn eye(x: f32, y: f32, iris: Vec3) -> Vec3 {
    let ink = rgb(INK);
    if x*x + (y + 0.093).powi(2) > 0.88 { return ink; }
    let radius = ((x * 1.48).powi(2) + (y + 0.03).powi(2)).sqrt();
    if radius > 0.915 { return rgb(0xfffaf2).lerp(rgb(0xada5ba), y.max(0.)); }
    if (x - 0.25).powi(2) + (y - 0.31).powi(2) < 0.024 ||
       (x + 0.33).powi(2) + (y + 0.34).powi(2) < 0.005 { return Vec3::splat(255.); }
    if radius > 0.81 || (x * 1.4).powi(2) + (y - 0.12).powi(2) < 0.20 { return ink; }
    let light = (0.46 - 0.88*y).clamp(0., 1.);
    ink.lerp(iris, light).lerp(rgb(CREAM), (-y - 0.42).max(0.))
}

fn atlas(colors: &[u32], iris: u32, skin: u32, fabric: Option<u32>) -> RgbaImage {
    // Both eyes share the same catchlight direction. Keep the outer four
    // pixels of each disk's square as a gutter for filtered sampling.
    let (iris, skin) = (rgb(iris), rgb(skin));
    RgbaImage::from_fn(256, if fabric.is_some() { 256 } else { 128 }, |u, v| {
        if v >= 128 {
            let row = (v - 128) / 24;
            let x = ((u + (row % 2) * 12) % 24) as f32 - 12.;
            let y = ((v-128) % 24) as f32 - 12.;
            let star = (x.abs().sqrt() + y.abs().sqrt()) < 2.6;
            let dot = (x.abs()-9.).powi(2) + (y.abs()-10.).powi(2) <= 2.5;
            let base = rgb(fabric.unwrap());
            return pixel(if star { rgb(CREAM) } else if dot { rgb(GOLD) } else { base });
        }
        if u < 128 { return pixel(eye((u as f32-63.5)/59., (63.5-v as f32)/59., iris)); }
        if v < 64 {
            let x = (u as f32-191.5)/59.;
            let y = (31.5-v as f32)/29.;
            return pixel(skin.lerp(rgb(0xf16c70), 0.55*(1.-x*x-y*y).max(0.)));
        }
        let i = ((v-64)/16*8 + (u-128)/16) as usize;
        pixel(rgb(colors.get(i).copied().unwrap_or(CREAM)))
    })
}

pub(super) struct Mesh {
    points: Vec<Point>,
    triangles: Vec<u32>,
    colors: Vec<u32>,
    frame: Mat4,
    height: f32,
    atlas_height: f32,
}

impl Mesh {
    pub fn new(height: f32, baby: bool) -> Self {
        Self { points: Vec::with_capacity(4800), triangles: Vec::with_capacity(27000),
            colors: Vec::with_capacity(24), frame: Mat4::from_scale(Vec3::splat(height)),
            height, atlas_height: if baby { 256. } else { 128. } }
    }

    pub fn finish(mut self, iris: u32, skin: u32, fabric: Option<u32>) -> Batch {
        for point in &mut self.points {
            point.normal = Vec3::from(point.normal).normalize().to_array();
        }
        Batch { part: Part::Prop, name: "family".into(), pass: Pass::Opaque, facial: vec![],
            surface: Surface { color: [1.; 4], params: [0., 1., 0.065, 28.] },
            vertices: self.points, indices: self.triangles,
            texture: Arc::new(atlas(&self.colors, iris, skin, fabric)) }
    }

    pub fn local(&mut self, origin: Vec3, scale: f32, rotation: Quat, draw: impl FnOnce(&mut Self)) {
        let prev = self.frame;
        self.frame *= Mat4::from_scale_rotation_translation(Vec3::splat(scale), rotation, origin);
        draw(self);
        self.frame = prev;
    }

    fn tri(&mut self, a: u32, b: u32, c: u32) {
        let [p, q, r] = [a,b,c].map(|i| Vec3::from(self.points[i as usize].position));
        let n = (q-p).cross(r-p);
        for i in [a,b,c] {
            let normal = &mut self.points[i as usize].normal;
            *normal = (Vec3::from(*normal) + n).to_array();
        }
        self.triangles.extend([a,b,c]);
    }

    // First and last samples are poles. (c,s) goes round +X towards +Z
    // for an ascending Y profile; this gives the game's clockwise winding.
    fn surface(&mut self, bone: usize, n: u32, end: u32,
               sample: impl Fn(u32, f32, f32) -> (Vec3, [f32; 2])) {
        let mut last = self.points.len() as u32;
        for i in 0..=end {
            let start = self.points.len() as u32;
            let count = if i == 0 || i == end { 1 } else { n };
            for j in 0..count {
                let (s,c) = (TAU*j as f32/n as f32).sin_cos();
                let (p,uv) = sample(i,c,s);
                self.points.push(Point { position: self.frame.transform_point3(p).to_array(),
                    normal: [0.;3], uv, indices: [bone as u32;4], weights: [1.,0.,0.,0.] });
            }
            if i > 0 {
                for j in 0..n {
                    let k = (j+1)%n;
                    if i == 1 { self.tri(last, start+j, start+k); }
                    else if i == end { self.tri(last+j, start, last+k); }
                    else {
                        self.tri(last+j, start+j, last+k);
                        self.tri(last+k, start+j, start+k);
                    }
                }
            }
            last = start;
        }
    }

    pub fn loft(&mut self, bone: usize, color: u32, n: u32, end: u32,
                sample: impl Fn(u32, f32, f32) -> Vec3) {
        let i = self.colors.iter().position(|&c| c == color).unwrap_or_else(|| {
            self.colors.push(color);
            self.colors.len()-1
        });
        debug_assert!(i < 32);
        let uv = [(136.+16.*(i%8) as f32)/256., (72.+16.*(i/8) as f32)/self.atlas_height];
        self.surface(bone, n, end, |i,c,s| {
            let p = sample(i,c,s);
            let uv = if color == PRINT { [0.5 + 1.8*p.x, 0.984 - p.y*0.67] } else { uv };
            (p, uv)
        });
    }

    /// Bend the rings either side of a hinge with the two adjacent links.
    pub fn hinge(&mut self, top: usize, bottom: usize, pivot: f32, width: f32, draw: impl FnOnce(&mut Self)) {
        let start = self.points.len();
        draw(self);
        for v in &mut self.points[start..] {
            let t = (0.5 + (pivot - v.position[1]/self.height)/(2.*width)).clamp(0.,1.);
            v.indices[..2].copy_from_slice(&[top as u32, bottom as u32]);
            v.weights = [1.-t,t,0.,0.];
        }
    }

    /// Each row is (height, lateral radius, depth radius, forward offset).
    pub fn form(&mut self, bone: usize, color: u32, n: u32, rows: &[[f32;4]]) {
        self.loft(bone, color, n, rows.len() as u32-1, |i,c,s| {
            let [y,x,z,d] = rows[i as usize];
            vec3(x*c, y, z*s+d)
        });
    }

    pub fn ball(&mut self, bone: usize, color: u32, pos: Vec3, size: Vec3, n: u32) {
        self.loft(bone, color, n, n/2, |i,c,s| {
            let (r,y) = (PI*i as f32/(n/2) as f32).sin_cos();
            pos + size * vec3(r*c,-y,r*s)
        });
    }

    /// Curved facial patches share the underlying cheek curvature. Each
    /// has a narrow rolled edge and a closed back just inside the face.
    pub fn patch(&mut self, bone: usize, eyes: bool, sample: impl Fn(f32, f32, f32) -> Vec3) {
        let h = self.atlas_height;
        self.surface(bone, 20, 5, |i,c,s| {
            let t = [0.,1.,0.97,0.73,0.42,0.][i as usize];
            let (u,v) = (c*t, -s*t);
            let uv = if eyes { [(64.+59.*u)/256., (64.-59.*v)/h] }
                     else { [(192.+59.*u)/256., (32.-29.*v)/h] };
            let z = if i == 0 { -0.04 } else if i == 1 { -0.009 }
                else if eyes { 0.018+0.025*(1.-t*t) } else { 0.008 };
            (sample(u,v,z), uv)
        });
    }

    /// Short sewn seams, laces and facial lines with half-radius end caps.
    pub fn seam(&mut self, bone: usize, color: u32, radius: f32, path: &[Vec3]) {
        let end = path.len() as u32 + 1;
        self.loft(bone, color, 6, end, |i,c,s| {
            let j = i.clamp(1,end-1) as usize-1;
            let dir = (path[(j+1).min(path.len()-1)] - path[j.saturating_sub(1)]).normalize();
            let side = dir.cross(Vec3::Z).normalize();
            let axis = side.cross(dir);
            path[j] + radius * if i == 0 { -0.5*dir } else if i == end { 0.5*dir }
                else { side*c + axis*s }
        });
    }
}
