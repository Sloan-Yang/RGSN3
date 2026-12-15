//! Bake a single XX garment into a rigid, independently pickable floor prop.
use super::{Batch, Library, Mat4, Model, Part, Rig, Scene, Vec3, Result, error};
use crate::world::Appearance;
use glam::Mat3;

impl Appearance {
    /// The same dye applies whether the piece is worn or on the floor.
    pub fn clothing_tint(&self, slot: u16) -> Option<[f32; 3]> {
        match slot {
            101 | 201 | 202 => Some(self.top),
            102 | 203 | 301..=303 => Some(self.bottom),
            _ => None,
        }
    }
}

// Several stock pieces use generic names like polySurface under state 04.
// States 02/03 are intermediate poses, not extra pieces of the dropped item.
fn removed(path: &str) -> bool {
    path.contains("all_st04") || path.contains("datui")
}

impl Scene {
    pub fn dropped_clothing(lib: &Library, look: &Appearance, slot: u16) -> Result<Self> {
        let (archive, name) = look.piece(lib, slot).ok_or_else(|| error("搭配中没有这个部件"))?;
        let model = Model::parse(&archive.read(name)?)?;
        Self::ground_model(model, look, slot)
    }

    pub fn dropped_player_outfit(lib:&Library)->Result<Self>{
        let model=lib.model(super::BASE,"s15_01.xx")?;
        let mut scene=Self::default();
        // The clothed player layer also includes cut-down skin. Only the
        // clothing subtree belongs on the floor, never the replacement limbs.
        scene.add_inner(&model,Part::PlayerOutfit,None,None,|_,name,path|{
            name.starts_with("s01_o_") && path.contains("/s01_n_huku_") && !name.starts_with("s01_o_hada_")
        })?;
        scene.bake_floor(model,None,false,true)
    }

    fn ground_model(mut model: Model, look: &Appearance, slot: u16) -> Result<Self> {
        // Some edited clothing archives include a skin patch (e.g. a leg
        // inside a boot). Never detach that patch along with the garment.
        for m in &mut model.materials {
            if m.name.eq_ignore_ascii_case("a01_m_karada_01") { m.diffuse.w = 0.; }
        }
        let mut scene = Self::default();
        let part = Part::Clothing(slot);
        if model.frames.iter().any(|f| removed(&f.name.to_ascii_lowercase())) {
            scene.add_inner(&model, part, None, None, |_, _, path| removed(path) && !path.contains("_atari"))?;
        }
        let authored = scene.batches.iter().any(|b| !b.indices.is_empty());
        if !authored {
            scene = Self::default();
            scene.add(&model, part, None)?;
        }
        // Use the wearable material path (including its alpha test), but bake
        // the bind pose once. No body, garment XA or cloth stream is attached.
        scene.bake_floor(model,look.clothing_tint(slot),authored,matches!(slot,101..=203|301..=302))
    }

    fn bake_floor(mut self,mut model:Model,tint:Option<[f32;3]>,authored:bool,soft:bool)->Result<Self>{
        // Some edited garments hide the entire wearable with an all-zero
        // alpha channel but keep the original RGB and folded geometry. Only
        // the detached copy needs its silhouette back; preserve real cutouts.
        let masked=self.batches.iter().all(|b|matches!(b.part,Part::Clothing(_)) && b.texture.pixels().all(|px|px[3]==0));
        for b in &mut self.batches {
            b.part = Part::Prop;
            if masked{
                for px in std::sync::Arc::make_mut(&mut b.texture).pixels_mut(){px[3]=255;}
            }
            if let Some(tint) = tint {
                for (c, k) in b.surface.color.iter_mut().zip(tint) { *c *= k.clamp(0., 4.); }
            }
            for v in &mut b.vertices {
                let mut p = Vec3::ZERO;
                let mut n = Vec3::ZERO;
                for (i, w) in v.indices.into_iter().zip(v.weights) {
                    if w == 0. { continue; }
                    let m = self.rig.matrices[i as usize];
                    p += m.transform_point3(Vec3::from(v.position)) * w;
                    n += m.transform_vector3(Vec3::from(v.normal)) * w;
                }
                v.position = p.to_array();
                v.normal = n.to_array();
                v.indices = [0; 4];
                v.weights = [1., 0., 0., 0.];
            }
        }
        lay_flat(&mut self.batches,authored,soft)?;
        // Retain just one identity joint for Object::world, not the XX skeleton.
        model.frames.truncate(1);
        model.frames[0].local = Mat4::IDENTITY;
        self.rig = Rig::default();
        self.rig.attach(&model, Part::Prop, None);
        self.rig.influence(0, Mat4::IDENTITY);
        Ok(self)
    }
}

// Turn the wearable's front (+Z) up, unless it would be edge-on or
// back-facing. A rotation, rather than an axis swap, preserves face culling.
fn broadside(batches: &[Batch]) -> Mat3 {
    let mut front = Vec3::ZERO;
    let mut back = Vec3::ZERO;
    for b in batches {
        let point = |i: u32| Vec3::from(b.vertices[i as usize].position);
        for tri in b.indices.chunks_exact(3) {
            let a = point(tri[0]);
            let area = (point(tri[1]) - a).cross(point(tri[2]) - a);
            front += area.max(Vec3::ZERO);
            back -= area.min(Vec3::ZERO);
        }
    }
    let mut up = Vec3::Z;
    let mut best = front.z * 1.6;
    for axis in [Vec3::Y, Vec3::X, Vec3::NEG_Y, Vec3::NEG_X, Vec3::NEG_Z] {
        let score = front.dot(axis.max(Vec3::ZERO)) - back.dot(axis.min(Vec3::ZERO));
        if score > best { up = axis; best = score; }
    }
    let right = if up.x == 0. { Vec3::X } else { Vec3::NEG_Z };
    Mat3::from_cols(right, up, right.cross(up)).transpose()
}

// Paired accessories may be mounted an arm span apart. Close only empty
// space: never pull a triangle across the midline or resize one side alone.
fn pair_offset(batches: &[Batch]) -> f32 {
    let mut left = f32::NEG_INFINITY;
    let mut right = f32::INFINITY;
    let mut span = 0.0_f32;
    for v in batches.iter().flat_map(|b| &b.vertices) {
        let x = v.position[0];
        span = span.max(x.abs());
        if x < 0. { left = left.max(x); } else { right = right.min(x); }
    }
    let gap = right - left;
    if !gap.is_finite() || gap < span * 0.6 { return 0.; }
    for b in batches {
        for t in b.indices.chunks_exact(3) {
            let side = |i: u32| b.vertices[i as usize].position[0] < 0.;
            if side(t[0]) != side(t[1]) || side(t[0]) != side(t[2]) { return 0.; }
        }
    }
    (gap - (2. * span - gap) * 0.15) * 0.5
}

fn lay_flat(batches: &mut [Batch], authored: bool, soft: bool) -> Result<()> {
    let rotation = if authored { Mat3::IDENTITY } else { broadside(batches) };
    let offset = if authored { 0. } else { pair_offset(batches) };
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for v in batches.iter_mut().flat_map(|b| &mut b.vertices) {
        let mut p = Vec3::from(v.position);
        p.x -= offset.copysign(p.x);
        p = rotation * p;
        min = min.min(p);
        max = max.max(p);
        v.position = p.to_array();
    }
    let center = (min + max) * 0.5;
    let radius = batches.iter().flat_map(|b| &b.vertices).map(|v| {
        let p = Vec3::from(v.position) - center;
        p.x * p.x + p.z * p.z
    }).fold(0.0_f32, f32::max).sqrt();
    if !radius.is_finite() || radius <= 0. || batches.iter().all(|b| b.indices.is_empty()) {
        return Err(error("服装部件没有可放置的网格"));
    }
    let scale = (radius * 0.8).clamp(1.3, 2.05) / radius;
    let height = (scale * if authored { 1. } else { 0.32 }).min(0.6 / (max.y - min.y));
    let stretch = Vec3::new(scale, height, scale);
    let mut floor = f32::INFINITY;
    for v in batches.iter_mut().flat_map(|b| &mut b.vertices) {
        let mut p = (Vec3::from(v.position) - center) * stretch;
        let mut n = (rotation * Vec3::from(v.normal)) / stretch;
        if !authored && soft {
            // A shallow fold in soft fabric, with its inverse-transpose
            // applied to normals. The authored state already has its folds.
            let (wave, slope) = (4. * p.x + 2. * p.z).sin_cos();
            p.y += 0.045 * wave;
            n.x -= 0.18 * slope * n.y;
            n.z -= 0.09 * slope * n.y;
        }
        floor = floor.min(p.y);
        v.position = p.to_array();
        v.normal = n.normalize_or(Vec3::Y).to_array();
    }
    for v in batches.iter_mut().flat_map(|b| &mut b.vertices) {
        v.position[1] += 0.06 - floor;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{scene::Pass, xx::{Frame, Material, Mesh, Vertex}};
    use glam::{Vec2, Vec4};

    fn triangle(name: &str, parent: Option<usize>, points: [Vec3; 3]) -> Frame {
        let normal = (points[1] - points[0]).cross(points[2] - points[0]).normalize();
        let vertices = points.into_iter().map(|pos| Vertex {
            pos, normal, uv: Vec2::new(0.2, 0.7), index: 0, bones: [255; 4], weights: [0.; 4],
        }).collect();
        Frame { name: name.into(), parent, local: Mat4::IDENTITY, world: Mat4::IDENTITY,
            meshes: vec![Mesh { vertices, material: 0, flags: [0; 16], indices: vec![0, 1, 2], light_uv: vec![] }], bones: vec![] }
    }

    fn model(frames: Vec<Frame>) -> Model {
        let material = Material { name: "fabric".into(), diffuse: Vec4::new(1., 1., 1., 0.8),
            ambient: Vec4::ZERO, specular: Vec4::ZERO, emissive: Vec4::ZERO, power: 0.,
            textures: Default::default(), flags: [0; 88] };
        Model { frames, materials: vec![material], ..Default::default() }
    }

    fn check_shape(scene: &Scene) {
        assert_eq!(scene.rig.matrices, [Mat4::IDENTITY]);
        assert!(scene.rig.garment_banks.is_empty());
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = -min;
        let mut up = false;
        for b in &scene.batches {
            assert_eq!(b.part, Part::Prop);
            assert!(matches!(b.pass, Pass::Opaque | Pass::Glass));
            assert_eq!(b.surface.params[0], 0.);
            for v in &b.vertices {
                let p = Vec3::from(v.position);
                assert!(p.is_finite() && Vec3::from(v.normal).is_normalized());
                assert!(p.x.hypot(p.z) <= 2.051 && p.y < 0.76);
                min = min.min(p);
                max = max.max(p);
            }
            let pos = |i: u32| Vec3::from(b.vertices[i as usize].position);
            up |= b.indices.chunks_exact(3).any(|t| {
                let a = pos(t[0]);
                (pos(t[1]) - a).cross(pos(t[2]) - a).y > 1e-6
            });
        }
        assert!(up && (min.y - 0.06).abs() < 1e-5);
        assert!((min.x + max.x).abs() < 1e-4 && (min.z + max.z).abs() < 1e-4);
        assert!((max.x - min.x).max(max.z - min.z) >= 1.8);
    }

    #[test]
    fn removed_branch_replaces_wearable_and_retains_alpha() -> Result<()> {
        let wearable = triangle("st01", None, [Vec3::ZERO, Vec3::X, Vec3::Y]);
        let mut branch = triangle("a01_N_all_st04", Some(0), [Vec3::ZERO, Vec3::Z, Vec3::X]);
        branch.meshes.clear();
        let piece = triangle("polySurface", Some(1), [Vec3::ZERO, Vec3::Z, Vec3::X]);
        let collision = triangle("_atari", Some(1), [Vec3::ZERO, Vec3::Z, Vec3::X]);
        let look = Appearance { top: [0.7, 0.1, 0.2], ..Default::default() };
        let scene = Scene::ground_model(model(vec![wearable, branch, piece, collision]), &look, 201)?;
        check_shape(&scene);
        let b = &scene.batches[0];
        assert_eq!(b.indices, [0, 1, 2]);
        assert_eq!(b.surface.color, [0.7, 0.1, 0.2, 0.8]);
        assert_eq!(b.vertices[0].uv, [0.2, 0.7]);
        assert!(b.vertices.iter().all(|v| v.normal[1] > 0.999));
        Ok(())
    }

    #[test]
    fn wearable_only_closes_empty_gap_without_mirroring_pair() -> Result<()> {
        let frames = [-6., 6.].into_iter().map(|x| {
            let mut f = triangle("pair", None, [Vec3::ZERO, Vec3::X * 0.25, Vec3::Y * 0.25]);
            f.local = Mat4::from_translation(Vec3::new(x, 12., 1.));
            f
        }).collect();
        let look = Appearance { bottom: [0.1, 0.3, 0.5], ..Default::default() };
        let scene = Scene::ground_model(model(frames), &look, 301)?;
        check_shape(&scene);
        let b = &scene.batches[0];
        assert_eq!(b.surface.color, [0.1, 0.3, 0.5, 0.8]);
        assert!(b.vertices[1].position[0] < b.vertices[3].position[0]);
        assert!(b.vertices[1].position[0] - b.vertices[0].position[0] > 0.8);
        assert!(b.vertices.iter().all(|v| v.normal[1] > 0.9));
        Ok(())
    }

    #[test]
    #[cfg(feature = "native")]
    #[ignore = "requires the local JS3 installation and wgpu"]
    fn cos2_and_available_override_slots_are_pickable() -> Result<()> {
        let root = std::env::var("RGSN3_ROOT").unwrap_or_else(|_| crate::DEFAULT_ROOT.into());
        let lib = Library::open(std::path::Path::new(&root))?;
        let gpu = crate::gpu::Renderer::offscreen([64, 64])?;
        let player=Scene::dropped_player_outfit(&lib)?;
        check_shape(&player);
        assert!(player.batches.iter().all(|b|!b.name.to_ascii_lowercase().contains("karada")));
        let mut look = Appearance { outfit: "COS2".into(), ..Default::default() };
        assert!(look.piece(&lib, 201).is_some() && look.piece(&lib, 203).is_some());
        for &(slot, _) in crate::profile::PARTS {
            if look.piece(&lib, slot).is_none() {
                let Some((id, _)) = lib.outfits.iter().find(|(_, a)| crate::profile::slots(a).any(|s| s == slot)) else { continue };
                look.extras.insert(slot, id.clone());
            }
            look.removed_parts.insert(slot);
            let scene = Scene::dropped_clothing(&lib, &look, slot)?;
            check_shape(&scene);
            let mut object = gpu.upload(scene, None)?;
            object.world = Mat4::from_translation(Vec3::new(5., 2., 9.)) * Mat4::from_rotation_y(0.7);
            object.sample();
            let hit = (-24..=24).any(|x| (-24..=24).any(|z| {
                let origin = object.world.transform_point3(Vec3::new(x as f32 / 12., 3., z as f32 / 12.));
                matches!(object.pick_surface(origin, Vec3::NEG_Y), Some((Part::Prop, d)) if (2.2..3.).contains(&d))
            }));
            assert!(hit, "no visible pickup for slot {slot}: {:?}", look.piece(&lib, slot).unwrap().1);
        }
        Ok(())
    }
}
