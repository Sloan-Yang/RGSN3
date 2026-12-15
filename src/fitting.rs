//! Shape the actor and garments together in bind space, then set garment
//! clearance from the actual skin triangles. Both run only at assembly.
use crate::{profile::Body, rig::Part, scene::{Batch, Point}};
use glam::{Mat3, Vec3};
use std::collections::HashMap;

// Smoothstep and its derivative, including descending ramps.
fn ramp(x: f32, start: f32, end: f32) -> (f32, f32) {
    let t = ((x - start) / (end - start)).clamp(0., 1.);
    (t*t*(3. - 2.*t), 6.*t*(1. - t) / (end - start))
}

// p' = p + weight * change * (p - pivot). Transform each authored normal
// by the cofactor of the Jacobian, including the slope of the falloff.
// Unlike averaging triangle normals this preserves creases and UV splits.
fn deform(v: &mut Point, offset: Vec3, change: Mat3, weight: f32, gradient: Vec3) {
    if weight == 0. && gradient == Vec3::ZERO { return; }
    let delta = change * offset;
    let dx = Vec3::X + change.x_axis * weight + delta * gradient.x;
    let dy = Vec3::Y + change.y_axis * weight + delta * gradient.y;
    let dz = Vec3::Z + change.z_axis * weight + delta * gradient.z;
    displace(v, delta * weight, dx, dy, dz);
}

fn displace(v: &mut Point, delta: Vec3, dx: Vec3, dy: Vec3, dz: Vec3) {
    let [x,y,z] = v.normal;
    let normal = dy.cross(dz)*x + dz.cross(dx)*y + dx.cross(dy)*z;
    v.normal = normal.normalize_or_zero().to_array();
    v.position = (Vec3::from_array(v.position) + delta).to_array();
}

// Upper arms lie behind Z=.63. Ease rotations in over a longer depth
// interval than scaling so the tilted base stays clear of the rib cage.
fn chest_field(p: Vec3, depth: f32) -> (f32, Vec3) {
    let (height, dy) = if p.y < 15.6 {
        ramp(p.y, 14.65, 15.3)
    } else {
        ramp(p.y, 16.8, 15.85)
    };
    let (front, dz) = ramp(p.z, 0.7, depth);
    let (side, dx) = ramp(p.x.abs(), 2.25, 1.5);
    (height*side*front, Vec3::new(dx*p.x.signum()*height*front, dy*side*front, dz*side*height))
}

// A local shape key and its neutral vertex must pass through the same field.
pub(crate) fn pelvis(v: &mut Point, hips: f32, waist: f32) {
    let p = Vec3::from_array(v.position);
    if p.y <= 8.4 || (hips == 0. && waist == 0.) { return; }
    // The pelvis and spine sit at Z=.31. Full hip width is at
    // Y=10.8–11.4, the natural waist at 13.7–13.9. Interpolate
    // ratios between them rather than stacking two scales.
    let offset = Vec3::new(p.x, 0., p.z - 0.31);
    // Fade in distance, not squared distance. The derivative of
    // the old short ramp folded loose skirts at larger hip sizes.
    let radius = offset.length();
    let (radial, dr) = ramp(radius, 5.2, 2.2);
    if radial == 0. { return; }
    let (start, end, from, to) = if p.y < 11.4 {
        (8.4, 10.8, 0., hips)
    } else if p.y < 13.7 {
        (11.4, 13.7, hips, waist)
    } else {
        (13.9, 14.65, waist, 0.)
    };
    let (t, dt) = ramp(p.y, start, end);
    let width = from + (to - from)*t;
    let gradient = offset*(dr*width/radius.max(0.001)) + Vec3::Y*(radial*(to - from)*dt);
    deform(v, offset, Mat3::from_diagonal(Vec3::new(1.,0.,1.)), radial*width, gradient);
}

// 302 includes waist-high hosiery; 501 includes fitted apron ties.
// Other attachment slots (including 204) can contain rigid props.
fn follows_body(b: &Batch) -> bool {
    match b.part {
        Part::Body | Part::Clothing(101..=104 | 201..=203 | 302) => true,
        Part::Clothing(501) => b.name.starts_with("a40_21_"),
        _ => false,
    }
}

/// One continuous field for every patch, including duplicate seam points
/// with different palettes. Never change the original joints or skinning.
pub(crate) fn shape(batches: &mut [Batch], body: &Body) {
    let (bust, waist, hips) = (body.bust - 1., body.waist - 1., body.hips - 1.);
    let turns = (body.bust_spread != 0. || body.bust_lift != 0.).then(|| {
        let lift = Mat3::from_rotation_x(-body.bust_lift.to_radians());
        [-1., 1.].map(|side| Mat3::from_rotation_y(side * body.bust_spread.to_radians()) * lift - Mat3::IDENTITY)
    });
    if turns.is_none() && bust == 0. && waist == 0. && hips == 0. { return; }

    for b in batches {
        if !follows_body(b) { continue; }
        for v in &mut b.vertices {
            let p = Vec3::from_array(v.position);
            if p.y < 14.65 {
                pelvis(v, hips, waist);
            } else if p.y < 16.8 && p.z > 0.7 && p.x.abs() < 2.25 {
                if let Some(turns) = &turns {
                    // A01_J_MuneL/R_01 in bind space. Fade both displacement
                    // and slope to zero at the midline, even on a single top
                    // spanning both sides. Rotate before enlarging the bust.
                    let side = p.x.signum();
                    let pivot = Vec3::new(side*0.70, 15.43, 1.);
                    let (w, grad) = chest_field(p, 1.60);
                    let (across, dx) = ramp(p.x.abs(), 0., 0.86);
                    deform(v, p-pivot, turns[usize::from(side > 0.)], w*across,
                        grad*across + Vec3::X*(w*dx*side));
                }
                if bust != 0. {
                    let q = Vec3::from_array(v.position);
                    let (w, grad) = chest_field(q, 1.42);
                    deform(v, q-Vec3::new(0.,15.56,0.7), Mat3::from_diagonal(Vec3::new(0.24,0.42,1.)*bust), w, grad);
                }
            }
        }
    }
}

// Bind-space dimensions after the resident's waist/hip adjustment. The navel
// is at Y=12.9; grow up from below it, stopping short of the upper torso.
#[derive(Clone, Copy)]
struct Abdomen {
    center: f32,
    radius: f32,
    projection: f32,
}

impl Abdomen {
    fn for_day(day: u8) -> Option<Self> {
        let (center, radius, projection) = match day {
            0 => return None,
            1 => (12.32, 1.35, 0.26),
            2 => (12.48, 1.60, 0.68),
            _ => (12.62, 1.76, 1.02),
        };
        Some(Self { center, radius, projection })
    }

    // Broad apex across a coarse belt mesh, zero slope at both rims.
    fn cap(x: f32, radius: f32) -> (f32, f32) {
        let t = x / radius;
        let q = t*t;
        ((1.-q)*(1.-q)*(1.+1.5*q), -t*(1.-q)*(1.+9.*q)/radius)
    }

    fn field(self, p: Vec3) -> Option<(f32, f32, f32)> {
        const HALF_WIDTH: f32 = 2.4;
        let y = p.y - self.center;
        if y.abs() >= self.radius || p.x.abs() >= HALF_WIDTH || p.z <= 0. { return None; }
        let (a, dx) = Self::cap(p.x, HALF_WIDTH);
        let (b, dy) = Self::cap(y, self.radius);
        Some((a*b, dx*b, a*dy))
    }

    fn shape(self, v: &mut Point) {
        let p = Vec3::from_array(v.position);
        let Some((w, wx, wy)) = self.field(p) else { return };
        // Widen the flanks a little earlier than the forward push. Never
        // taper back down with increasing Z: a loose layer must stay outside
        // a tight one, and both translate equally beyond the front ramp.
        let (side, ds) = ramp(p.z, 0., 0.55);
        let (front, df) = ramp(p.z, 0.18, 0.95);
        let scale = 0.18*self.projection;
        let delta = Vec3::new(p.x*scale*side, 0., self.projection*front);
        let dx = Vec3::X*(1. + w*scale*side) + delta*wx;
        let dy = Vec3::Y + delta*wy;
        let dz = Vec3::Z + Vec3::new(p.x*scale*ds, 0., self.projection*df)*w;
        displace(v, delta*w, dx, dy, dz);
    }
}

const SEARCH: f32 = 0.13;
type Cell = [i32; 3];
fn cell(p: Vec3) -> Cell { (p * 2.).floor().as_ivec3().to_array() }

struct Triangle {
    a: Vec3,
    ab: Vec3,
    ac: Vec3,
    normal: Vec3,
    normals: [Vec3; 3],
    inv_area: Vec3,
}

impl Triangle {
    fn new(points: [&Point; 3]) -> Option<Self> {
        let [a,b,c] = points.map(|p| Vec3::from_array(p.position));
        let (ab,ac) = (b-a,c-a);
        let cross = ab.cross(ac);
        let normals = points.map(|p| Vec3::from_array(p.normal));
        let mut normal = cross.try_normalize()?;
        if normal.dot(normals.iter().sum()) < 0. { normal = -normal; }
        Some(Self { a, ab, ac, normal, normals, inv_area: cross / cross.length_squared() })
    }

    fn sample(&self, p: Vec3) -> Option<(f32, Vec3)> {
        let q = p - self.a;
        let d = q.dot(self.normal);
        if d.abs() > SEARCH { return None; }
        let u = q.cross(self.ac).dot(self.inv_area);
        let v = self.ab.cross(q).dot(self.inv_area);
        let w = 1. - u - v;
        // Slight overlap between facets avoids creating new UV-island seams.
        if u.min(v).min(w) < -0.03 { return None; }
        let n = self.normals[0]*w + self.normals[1]*u + self.normals[2]*v;
        Some((d, n.try_normalize().unwrap_or(self.normal)))
    }
}

pub(crate) fn fit(batches: &mut [Batch], pregnancy_day: u8) {
    let abdomen = Abdomen::for_day(pregnancy_day);
    if let Some(curve) = abdomen {
        for b in batches.iter_mut().filter(|b| follows_body(b)) {
            for v in &mut b.vertices { curve.shape(v); }
        }
    }

    let mut triangles = Vec::new();
    let mut grid: HashMap<Cell, Vec<usize>> = HashMap::new();
    for b in batches.iter().filter(|b| b.part == Part::Body) {
        for indices in b.indices.chunks_exact(3) {
            let points = [0,1,2].map(|i| &b.vertices[indices[i] as usize]);
            let [a,b,c] = points.map(|p| Vec3::from_array(p.position));
            let lo = a.min(b).min(c) - SEARCH;
            let hi = a.max(b).max(c) + SEARCH;
            // Only torso, hips and upper limbs. Avoid borrowing a nearby
            // finger or a prop as a fitting surface on edited packages.
            if hi.y < 8. || lo.x > 4. || hi.x < -4. || (hi-lo).max_element() > 2.5 { continue; }
            let Some(triangle) = Triangle::new(points) else { continue };
            let (start, end) = (cell(lo),cell(hi));
            for x in start[0]..=end[0] {
                for y in start[1]..=end[1] {
                    for z in start[2]..=end[2] {
                        grid.entry([x,y,z]).or_default().push(triangles.len());
                    }
                }
            }
            triangles.push(triangle);
        }
    }
    for b in batches {
        let (clearance, local_only) = match b.part {
            Part::Clothing(101..=104) => (0.028, false),
            Part::Clothing(201..=204) => (0.066, false),
            Part::Clothing(302) if abdomen.is_some() => (0.012, true),
            Part::Clothing(501) if abdomen.is_some() && follows_body(b) => (0.080, true),
            _ => continue,
        };
        let curve = abdomen.filter(|_| follows_body(b));
        for v in &mut b.vertices {
            let p = Vec3::from_array(v.position);
            let Some(ids) = grid.get(&cell(p)) else { continue };
            let Some((distance, normal)) = ids.iter().filter_map(|&i| triangles[i].sample(p))
                .min_by(|a,b| a.0.abs().total_cmp(&b.0.abs())) else { continue };
            let mut amount = if local_only { 0. } else { (clearance - distance).clamp(0., 0.08) };
            if let Some((w, _, _)) = curve.and_then(|a| a.field(p)) {
                // Long cloth edges cut across the convex surface between
                // samples. Allow for the chord, retaining 20% of the authored
                // spacing instead of flattening nearby folds to one depth.
                let blend = w*ramp(p.z, 0., 0.95).0;
                let padded = 0.8*(clearance + 0.044 - distance).max(0.);
                amount += (padded - amount)*blend;
            }
            if amount > 0. { v.position = (p + amount * normal).to_array(); }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytemuck::Zeroable;

    fn batch(part: Part, positions: &[[f32;3]]) -> Batch {
        Batch {
            part, name: String::new(), pass: Default::default(), surface: crate::scene::Surface::zeroed(),
            texture: image::RgbaImage::new(0,0).into(), indices: vec![], facial: vec![],
            vertices: positions.iter().map(|&position| Point {
                position, normal: [0.,0.,1.], ..Point::zeroed()
            }).collect(),
        }
    }

    #[test]
    fn shape_preserves_seams_and_excludes_limbs_and_props() {
        let points = [[1.,15.6,1.85], [1.1,13.8,0.31], [-1.8,11.,0.31],
            [1.5,16.,0.4], [7.,16.4,0.], [0.,15.5,-0.8], [1.,5.,0.]];
        let mut batches = [Part::Body, Part::Clothing(201), Part::Clothing(102), Part::Head,
            Part::Clothing(504), Part::PlayerBody].map(|part| batch(part, &points));
        batches[1].vertices[0].normal = [1.,0.,0.];
        batches[1].vertices[0].weights = [0.6,0.4,0.,0.];
        let body = Body { bust: 1.35, waist: 0.8, hips: 1.25, ..Default::default() };
        shape(&mut batches, &body);
        let [chest, waist, hip] = [0,1,2].map(|i| batches[0].vertices[i].position);
        assert!(chest[2] > 2.15 && chest[0] < 1.15);
        assert!((waist[0] - 0.88).abs() < 1e-5);
        assert!((hip[0] + 2.25).abs() < 1e-5);
        for (i, b) in batches.iter().enumerate() {
            for (j, v) in b.vertices.iter().enumerate() {
                let expected = if i < 3 { batches[0].vertices[j].position } else { points[j] };
                assert_eq!(v.position, expected);
                if j >= 3 { assert_eq!(v.position, points[j]); }
            }
        }
        assert_eq!(batches[1].vertices[0].weights, [0.6,0.4,0.,0.]);
    }

    #[test]
    fn pregnancy_rises_from_the_lower_abdomen_and_tracks_every_fitted_layer() {
        let points = [[0.,12.35,1.2], [0.,12.85,1.2], [1.,12.85,0.8],
            [0.,12.8,-0.7], [3.4,12.8,0.6], [0.,15.1,1.5], [0.,10.5,1.1]];
        for day in 0..=3 {
            let mut batches = [Part::Body, Part::Clothing(102), Part::Clothing(201),
                Part::Clothing(202), Part::Clothing(203), Part::Clothing(302), Part::Clothing(501),
                Part::Clothing(501), Part::Clothing(204), Part::Head, Part::PlayerBody]
                .map(|part| batch(part, &points));
            batches[6].name = "a40_21_01".into();
            fit(&mut batches, day);
            let body = &batches[0].vertices;
            let low = body[0].position[2] - points[0][2];
            let high = body[1].position[2] - points[1][2];
            match day {
                0 => assert_eq!((low,high), (0.,0.)),
                1 => assert!((0.2..0.3).contains(&low) && low > high),
                2 => assert!((0.60..0.72).contains(&high) && low > high),
                _ => assert!((1.0..1.03).contains(&high) && high > low && body[2].position[0] > 1.1),
            }
            for (i,b) in batches.iter().enumerate() {
                for (j,v) in b.vertices.iter().enumerate() {
                    if day == 0 || i >= 7 || j >= 3 {
                        assert_eq!(v.position, points[j]);
                        assert_eq!(v.normal, [0.,0.,1.]);
                    } else {
                        assert_eq!(v.position, body[j].position);
                        assert_eq!(v.normal, body[j].normal);
                    }
                }
            }
        }
    }

    #[test]
    fn rounded_front_keeps_loose_layers_ordered_and_normals_perpendicular() {
        let dx = Vec3::new(0.002,0.,-0.001);
        let dy = Vec3::new(0.,0.002,0.0006);
        for waist in [*Body::WAIST.start(), *Body::WAIST.end()] {
            for hips in [*Body::HIPS.start(), *Body::HIPS.end()] {
                let body = Body { waist, hips, ..Default::default() };
                for p in [Vec3::new(1.15,13.42,0.45), Vec3::new(0.6,12.12,0.84)] {
                    let points = [p,p+dx,p-dx,p+dy,p-dy].map(|q| q.to_array());
                    let mut b = batch(Part::Body, &points);
                    b.vertices[0].normal = dx.cross(dy).normalize().to_array();
                    shape(std::slice::from_mut(&mut b), &body);
                    fit(std::slice::from_mut(&mut b), 3);
                    let [xp,xm,yp,ym] = [1,2,3,4].map(|i| Vec3::from_array(b.vertices[i].position));
                    let n = Vec3::from_array(b.vertices[0].normal);
                    assert!(n.distance((xp-xm).cross(yp-ym).normalize()) < 0.005);
                }
                let layers:Vec<_> = (0..=80).map(|i| [0.,12.6,0.3+i as f32*0.05]).collect();
                let mut cloth = batch(Part::Clothing(203), &layers);
                shape(std::slice::from_mut(&mut cloth), &body);
                fit(std::slice::from_mut(&mut cloth), 3);
                assert!(cloth.vertices.windows(2).all(|v| v[1].position[2] > v[0].position[2] + 0.02));
            }
        }
    }

    #[test]
    fn coarse_cloth_spans_the_belly_without_cutting_through_or_merging_folds() {
        // The cloth spans the center with a single edge; the body has an
        // extra vertex there, so matching the endpoints alone isn't enough.
        let points = [[-0.24,12.41,1.2], [0.24,12.41,1.2], [0.24,12.83,1.2],
            [-0.24,12.83,1.2], [0.,12.62,1.2]];
        let mut skin = batch(Part::Body, &points);
        skin.indices = vec![0,1,4, 1,2,4, 2,3,4, 3,0,4];
        let mut cloth = batch(Part::Clothing(201), &points[..4]);
        cloth.indices = vec![0,1,2, 2,3,0];
        cloth.vertices.push(Point { position: [0.,12.62,1.22], ..cloth.vertices[0] });
        cloth.vertices.push(Point { position: [0.,12.62,1.25], ..cloth.vertices[0] });
        let mut batches = [skin,cloth];
        fit(&mut batches, 3);
        let apex = batches[0].vertices[4].position[2];
        let fabric = &batches[1].vertices;
        assert!(fabric[..4].iter().all(|v| v.position[2] > apex));
        assert!(fabric[4].position[2] > apex && fabric[5].position[2] > fabric[4].position[2]);
    }

    #[test]
    fn chest_turns_are_mirrored_and_keep_the_sternum_fixed() {
        let points = [[1.086,15.757,1.858], [-1.086,15.757,1.858], [0.,15.5,1.65],
            [1.,15.6,0.65], [2.5,15.6,1.3], [1.,13.8,1.2]];
        for sign in [-1.,1.] {
            for axis in [0,1] {
                let mut body = Body::default();
                if axis == 0 { body.bust_spread = sign*15.; } else { body.bust_lift = sign*15.; }
                let mut b = batch(Part::Body, &points);
                shape(std::slice::from_mut(&mut b), &body);
                let left = Vec3::from_array(b.vertices[0].position);
                let right = Vec3::from_array(b.vertices[1].position);
                assert!((left[axis] - points[0][axis])*sign > 0.18);
                assert_eq!(left[1-axis], points[0][1-axis]);
                assert!((left - right*Vec3::new(-1.,1.,1.)).length() < 1e-5);
                assert!(b.vertices[0].normal[axis]*sign > 0.24);
                for (v,&before) in b.vertices[2..].iter().zip(&points[2..]) {
                    assert_eq!(v.position,before);
                    assert_eq!(v.normal,[0.,0.,1.]);
                }
            }
        }
    }

    #[test]
    fn extreme_turns_preserve_layer_order_and_shared_seams() {
        let points = [[1.086,15.757,1.858], [0.56,15.55,1.75], [-1.7,15.61,1.36]];
        for bust in [*Body::BUST.start(), *Body::BUST.end()] {
            for bust_spread in [-15.,15.] {
                for bust_lift in [-15.,15.] {
                    let body = Body { bust, bust_spread, bust_lift, ..Default::default() };
                    let mut batches = [Part::Body, Part::Clothing(101), Part::Clothing(201), Part::Clothing(504)]
                        .map(|part| batch(part,&points));
                    for v in &mut batches[2].vertices { v.position[2] += 0.07; }
                    shape(&mut batches, &body);
                    for (i,&p) in points.iter().enumerate() {
                        let [skin,inner,outer,prop] = batches.each_ref().map(|b| b.vertices[i]);
                        assert_eq!(skin.position,inner.position);
                        assert_eq!(skin.normal,inner.normal);
                        let n = Vec3::from_array(skin.normal);
                        assert!((n.length()-1.).abs() < 1e-5);
                        assert!(n.dot(Vec3::from_array(outer.position)-Vec3::from_array(skin.position)) > 0.);
                        assert_eq!(prop.position,p);
                    }
                }
            }
        }
    }

    #[test]
    fn wide_skirt_keeps_outer_rings_outside_the_body() {
        let points:Vec<_>=(0..=110).map(|i|[i as f32*0.05,11.,0.31]).collect();
        let mut b=batch(Part::Clothing(203),&points);
        shape(std::slice::from_mut(&mut b), &Body{hips:*Body::HIPS.end(),..Default::default()});
        assert!(b.vertices[40].position[0]>3.);
        assert!(b.vertices.windows(2).all(|v| v[1].position[0]>v[0].position[0]));
    }

    #[test]
    fn falloff_normals_remain_orthogonal_to_the_deformed_surface() {
        let body = Body { bust: 0.7, bust_spread: -15., bust_lift: 15., waist: 1.2, hips: 0.8, ..Default::default() };
        for p in [Vec3::new(-1.7,15.,1.23), Vec3::new(0.45,16.14,1.65),
            Vec3::new(1.,12.4,1.1), Vec3::new(2.4,10.,1.)] {
            let (x,y) = (Vec3::X*0.002,Vec3::Y*0.002);
            let points = [p, p+x, p-x, p+y, p-y].map(|q| q.to_array());
            let mut b = batch(Part::Body, &points);
            shape(std::slice::from_mut(&mut b), &body);
            let [xp,xm,yp,ym] = [1,2,3,4].map(|i| Vec3::from_array(b.vertices[i].position));
            let n = Vec3::from_array(b.vertices[0].normal);
            assert!((n - (xp-xm).cross(yp-ym).normalize()).length() < 0.005);
        }
    }

    #[test]
    #[ignore="requires the local JS3 installation"]
    fn fitted_layers_follow_the_stitched_actor() -> crate::Result<()> {
        use crate::{library::Library, scene::Scene, xx::Model};
        let root = std::env::var("RGSN3_ROOT").unwrap_or_else(|_| crate::DEFAULT_ROOT.into());
        let lib = Library::open(std::path::Path::new(&root))?;
        let mut scene = Scene::default();
        let look=crate::world::Appearance{model:lib.characters.keys().next().unwrap().clone(),..Default::default()};
        scene.add(&lib.body_model(&look)?, Part::Body, None)?;
        for slot in [101,102] {
            let suffix = format!("_{slot:04}.xx");
            let (pack, name) = lib.outfits.values().find_map(|a| a.entries.iter()
                .find(|(k,e)| k.ends_with(&suffix) && e.size > 0).map(|(k,_)| (a,k))).unwrap();
            scene.add(&Model::parse(&pack.read(name)?)?, Part::Clothing(slot), None)?;
        }
        let sections = |scene: &Scene, part: Part| {
            let mut extents = Vec3::ZERO;
            for p in scene.batches.iter().filter(|b| b.part == part)
                .flat_map(|b| &b.vertices).map(|v| Vec3::from_array(v.position)) {
                if (15.3..15.9).contains(&p.y) { extents.x = extents.x.max(p.z); }
                if (13.5..14.1).contains(&p.y) { extents.y = extents.y.max(p.x.abs()); }
                if (10.7..11.6).contains(&p.y) { extents.z = extents.z.max(p.x.abs()); }
            }
            extents
        };
        let skin = sections(&scene, Part::Body);
        let top = sections(&scene, Part::Clothing(101));
        let bottom = sections(&scene, Part::Clothing(102));
        let topology = scene.body_topology();
        let body = Body { bust: *Body::BUST.end(), bust_spread: -15., bust_lift: -15.,
            waist: 0.8, hips: *Body::HIPS.end(), ..Default::default() };
        shape(&mut scene.batches, &body);
        fit(&mut scene.batches, 0);
        assert!(topology.closed_below_neck());
        assert_eq!(scene.body_topology(), topology);
        let change = sections(&scene, Part::Body) - skin;
        assert!(change.x > 0.25 && change.y < -0.15 && change.z > 0.3);
        assert!(sections(&scene, Part::Clothing(101)).x > top.x + 0.25);
        assert!(sections(&scene, Part::Clothing(102)).z > bottom.z + 0.25);
        Ok(())
    }

    #[test]
    #[ignore="requires the local JS3 installation"]
    fn dressed_pregnancy_silhouette_grows_at_each_stage() -> crate::Result<()> {
        use crate::{library::{Library,has_outerwear}, scene::Scene, world::Appearance, xa::Animation};
        let root = std::env::var("RGSN3_ROOT").unwrap_or_else(|_| crate::DEFAULT_ROOT.into());
        let lib = Library::open(std::path::Path::new(&root))?;
        let bank = Animation::parse(lib.actor_resource("1",4,"ax01_01_01.xa")?)?;
        let mut look = lib.characters.keys().next().map(|model| Appearance {
            model: model.clone(), ..Default::default()
        }).expect("a character");
        look.outfit = lib.outfits.iter().find(|(_,a)| has_outerwear(a)).expect("a full outfit").0.clone();
        let mut previous = [0.;2];
        for day in 0..=3 {
            look.pregnancy_day = day;
            let scene = Scene::dressed(&lib, &bank, &look)?;
            assert!(scene.body_topology().closed_below_neck());
            let mut front = [0.0_f32;2];
            for b in &scene.batches {
                let layer = match b.part {
                    Part::Body => 0,
                    Part::Clothing(201..=203) => 1,
                    _ => continue,
                };
                for &i in &b.indices {
                    let [x,y,z] = b.vertices[i as usize].position;
                    if x.abs() < 0.45 && (12.2..13.1).contains(&y) {
                        front[layer] = front[layer].max(z);
                    }
                }
            }
            assert!(front[1] >= front[0] - 0.01, "day {day}: skin and outerwear {front:?}");
            let growth = [0.9,0.15,0.30,0.25][day as usize];
            for i in 0..2 {
                let delta = front[i] - previous[i];
                assert!(delta > growth && (day == 0 || delta < 0.5), "day {day}: {previous:?} -> {front:?}");
            }
            previous = front;
        }
        Ok(())
    }

    #[test]
    fn signed_garment_clearance_uses_skin_normals() {
        let make = |position| Point { position, normal: [0.,1.,0.], ..Point::zeroed() };
        let points = [make([0.,0.,0.]), make([1.,0.,0.]), make([0.,0.,1.])];
        let tri = Triangle::new(points.each_ref()).unwrap();
        assert_eq!(tri.sample(Vec3::new(0.2,-0.03,0.2)), Some((-0.03,Vec3::Y)));
        assert!(tri.sample(Vec3::new(0.2,0.2,0.2)).is_none());
        assert!(tri.sample(Vec3::new(1.,0.,1.)).is_none());
    }
}
