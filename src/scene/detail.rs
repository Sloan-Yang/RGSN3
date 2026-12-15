//! Skin details on the neutral mesh. Optional XX overlay triangles are
//! often coincident with the skin, or from a different body.
use super::BodyLayers;
use crate::{profile::Body, xx::{Mesh, Model}};
use glam::Vec2;
use image::{Rgba, RgbaImage};
use std::sync::{Arc, LazyLock};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u32)]
pub(crate) enum Kind { Areola = 1, Hair = 2, Insert = 3 }

impl Kind {
    pub(super) fn on(frame: &str) -> Option<Self> {
        match frame {
            "a01_o_hadakal_01" | "a01_o_hadakar_01" => Some(Self::Areola),
            "a01_o_tanimat_000" => Some(Self::Hair),
            "a01_o_bodytn" | "a01_o_bodykn" => Some(Self::Insert),
            _ => None,
        }
    }

    pub(crate) fn tints(self, body: &Body) -> [[f32; 4]; 2] {
        let rgba = |[r,g,b]: [f32;3], a| [r,g,b,a];
        match self {
            Self::Areola => [rgba(body.nipple, body.areola), [0.;4]],
            Self::Hair => [rgba(body.pubic_tint, body.pubic_hair), [0.;4]],
            Self::Insert => [rgba(body.labia_tint, 1.), rgba(body.vulva_tint, 1.)],
        }
    }
}

pub(crate) struct Layer {
    pub kind: Kind,
    pub image: Option<Arc<RgbaImage>>,
    pub uv: Vec<[f32; 2]>,
    // Mask center and span, in texture coordinates.
    pub rect: [f32; 4],
}

fn overlay<'a>(model: &'a Model, body: &BodyLayers, name: &str) -> Option<&'a Mesh> {
    model.frames[*body.pieces.get(name)?].meshes.first()
}

// TN and KN have different central ridges and sometimes split materials,
// but share the same rim. Project before hip scaling or skinning. The
// unit ellipse stays inside the rim (Z=.053 to .966 at the midline).
fn insert_coord(p: glam::Vec3) -> [f32; 2] {
    [p.x / 0.19, (p.z - 0.53) / 0.42]
}

impl Layer {
    pub(super) fn new(kind: Kind, model: &Model, body: &BodyLayers) -> Self {
        let mask = |source| overlay(model, body, source)
            .and_then(|mesh| model.materials.get(mesh.material))
            .and_then(|m| model.textures.get(&m.textures[0]))
            .and_then(|t| t.decode().ok());
        let mut rect = [0.5, 0.5, 1., 1.];
        let image = match kind {
            Kind::Areola => Some(Arc::new(mask("a01_o_chikul_01").unwrap_or_else(|| {
                // A replacement may omit the optional CHIKU objects entirely.
                RgbaImage::from_fn(128, 128, |x, y| {
                    let r = (Vec2::new(x as f32, y as f32) - 63.5).length();
                    Rgba([240, 170, 170, (235. * ((19. - r) / 6.).clamp(0., 1.)) as u8])
                })
            }))),
            Kind::Hair => Some(match mask("a01_o_tanimat_01").and_then(|im| hair_bounds(&im).map(|bounds| (im, bounds))) {
                Some((im, bounds)) => { rect = bounds; Arc::new(im) }
                None => strands(),
            }),
            Kind::Insert => None,
        };
        Self { kind, image, uv: Vec::new(), rect }
    }

    pub(super) fn append(&mut self, name: &str, mesh: &Mesh, model: &Model, body: &BodyLayers) {
        let Some(image) = &self.image else {
            self.uv.extend(mesh.vertices.iter().map(|v| insert_coord(v.pos)));
            return;
        };
        let start = self.uv.len();
        self.uv.resize(start + mesh.vertices.len(), [0.; 2]);
        let uv = &mut self.uv[start..];
        if self.kind == Kind::Areola {
            let other = if name == "a01_o_hadakal_01" { "a01_o_chikul_01" } else { "a01_o_chikur_01" };
            if overlay(model, body, other).is_some_and(|src| transfer(mesh, src, uv)) { return; }
        }
        // TANIMAT_01 can be a low-res swatch, an atlas or a free-standing
        // replacement mesh extending into the TN/KN insert. Fit its alpha
        // island inside the complete neutral panel, never across its seam.
        let mut lo = Vec2::splat(f32::INFINITY);
        let mut hi = Vec2::splat(f32::NEG_INFINITY);
        for v in &mesh.vertices { lo = lo.min(v.uv); hi = hi.max(v.uv); }
        let center = (lo + hi) * 0.5;
        let scale = if self.kind == Kind::Areola {
            Vec2::splat(0.65)
        } else {
            let aspect = (self.rect[2] * image.width() as f32) / (self.rect[3] * image.height() as f32);
            Vec2::new(1. / (aspect * 0.56).clamp(0.30, 0.78), 1. / 0.88)
        } / (hi - lo).max(Vec2::splat(1e-6));
        for (dst, v) in uv.iter_mut().zip(&mesh.vertices) { *dst = ((v.uv - center) * scale).to_array(); }
    }
}

// L/R have the same corner order as their skin islands, but NOT the same
// vertex numbering. The original -1..0 texture tile is centered on -0.5.
fn transfer(skin: &Mesh, patch: &Mesh, dst: &mut [[f32; 2]]) -> bool {
    if skin.indices.len() != patch.indices.len() { return false; }
    for (&i, &j) in skin.indices.iter().zip(&patch.indices) {
        let src = &patch.vertices[j as usize];
        if skin.vertices[i as usize].pos.distance_squared(src.pos) > 0.001 { return false; }
        dst[i as usize] = (src.uv - src.uv.floor() - 0.5).to_array();
    }
    true
}

fn hair_bounds(mask: &RgbaImage) -> Option<[f32; 4]> {
    let (w, h) = mask.dimensions();
    if w.min(h) < 32 { return None; }
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    let mut clear = false;
    for (x, y, p) in mask.enumerate_pixels() {
        if p[3] < 12 { clear = true; continue; }
        x0 = x0.min(x); y0 = y0.min(y); x1 = x1.max(x + 1); y1 = y1.max(y + 1);
    }
    if !clear || x1 <= x0 || y1 <= y0 { return None; }
    let (w, h) = (w as f32, h as f32);
    Some([(x0+x1) as f32 / (2.*w), (y0+y1) as f32 / (2.*h),
          (x1-x0) as f32 * 1.08 / w, (y1-y0) as f32 * 1.08 / h])
}

// Small solid placeholder swatches do not contain strands. Build this mask
// just once, with curved, tapered strokes rather than a filled silhouette.
fn strands() -> Arc<RgbaImage> {
    static MASK: LazyLock<Arc<RgbaImage>> = LazyLock::new(|| {
        let mut im = RgbaImage::new(256, 256);
        let mut state = 0x8765_4321_u32;
        let mut rand = || {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            (state >> 8) as f32 / 16777216.
        };
        for _ in 0..950 {
            let y = rand();
            let x = (rand() - 0.5) * (193. - 160. * y);
            let length = 16. + 21. * rand();
            let slope = 25. * (rand() - 0.5) - 0.19 * x;
            let bend = 15. * (rand() - 0.5);
            for i in 0..=48 {
                let t = i as f32 / 48.;
                let px = 128. + x + slope * t + bend * (t * 4.8).sin();
                let py = 20. + y * 171. + length * t;
                let p = im.get_pixel_mut(px as u32, py as u32);
                p[3] = p[3].max((225. * (1. - t * t)) as u8);
            }
        }
        Arc::new(im)
    });
    Arc::clone(&MASK)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xx::Vertex;

    #[test]
    fn skin_detail_maps_negative_tile_by_corner_not_vertex_number() {
        let vertex = |x, u| Vertex {
            index: 0, pos: glam::Vec3::X * x, uv: Vec2::new(u, -0.5),
            bones: [0; 4], weights: [0.; 4], normal: glam::Vec3::Z,
        };
        let mut mesh = Mesh { material: 0, flags: [0; 16], indices: vec![0,1,2], light_uv: vec![],
            vertices: vec![vertex(0., 0.), vertex(1., 0.), vertex(2., 0.)] };
        let patch = Mesh { material: 1, flags: [0; 16], indices: vec![1,2,0], light_uv: vec![],
            vertices: vec![vertex(2., -0.25), vertex(0., -0.75), vertex(1., -0.5)] };
        let mut uv = [[0.; 2]; 3];
        assert!(transfer(&mesh, &patch, &mut uv));
        assert_eq!(uv, [[-0.25, 0.], [0., 0.], [0.25, 0.]]);
        mesh.vertices[0].pos.x = 1.;
        assert!(!transfer(&mesh, &patch, &mut uv));
    }

    #[test]
    fn insert_mask_stays_inside_the_shared_tn_kn_rim() {
        use glam::Vec3;
        let radius = |p| Vec2::from_array(insert_coord(p)).length();
        for side in [-1.,1.] {
            // The KN and TN center folds, then the outer ring and seam.
            assert!(radius(Vec3::new(side*0.018,10.767,0.549)) < 0.25);
            assert!(radius(Vec3::new(side*0.046,10.742,0.549)) < 0.25);
            assert!((0.5..0.75).contains(&radius(Vec3::new(side*0.123,10.726,0.523))));
            for (x,z) in [(0.,0.053),(0.145,0.211),(0.222,0.466),(0.182,0.918),(0.,0.966)] {
                assert!(radius(Vec3::new(side*x,10.8,z)) > 1.);
            }
        }
        for neighbor in ["a01_o_tanimat_000", "a01_o_momol_01", "a01_o_hadaka_01"] {
            assert_ne!(Kind::on(neighbor), Some(Kind::Insert));
        }
    }

    #[test]
    fn skin_detail_distinguishes_offset_atlas_from_unusable_hair_swatches() {
        let mut atlas = RgbaImage::new(128, 128);
        for y in 16..48 { for x in 64..96 { atlas.get_pixel_mut(x, y)[3] = 200; } }
        let [x, y, w, h] = hair_bounds(&atlas).unwrap();
        assert_eq!([x, y], [0.625, 0.25]);
        assert!(w > 0.25 && w < 0.30 && w == h);
        for size in [16, 128] {
            assert_eq!(hair_bounds(&RgbaImage::from_pixel(size, size, Rgba([255; 4]))), None);
        }
        let mask = strands();
        let coverage = |row| mask.rows().nth(row).unwrap().filter(|p| p[3] > 0).count();
        assert_eq!(coverage(0), 0);
        assert!(coverage(85) > coverage(185));
        assert!(coverage(185) > 0);
    }
}
