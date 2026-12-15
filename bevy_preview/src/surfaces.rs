//! Convert XX material layers and RFX1 finishes to native Bevy PBR materials.
use bevy::prelude::*;
use image::RgbaImage;
use rgsn3::{
    rig::Part,
    scene::{Pass, Surface},
};
use std::{
    collections::HashMap,
    sync::{Arc, Weak},
};

mod maps;
use maps::Grain;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Finish {
    Matte,
    Wood,
    Plaster,
    Cloth,
    Stone,
    Metal,
    Glass,
    Leaves,
    Water,
    Sky,
    Clouds,
    Lamp,
    Ceramic,
    Studio,
    Ground,
    Panorama,
    Polished,
    Leather,
    Skin,
    Hair,
    Eye,
    Glint,
    Lash,
    Lip,
    Shadow,
    Light,
    Effect,
}

fn finish(part: Part, pass: Pass, name: &str, surface: Surface) -> Finish {
    use Finish::*;
    if matches!(surface.params[0], 3.0 | 4.0) {
        return Effect;
    }
    match pass {
        Pass::Shadow => return Shadow,
        Pass::Light => return Light,
        _ => {}
    }
    // RFX1 is per mesh. The same named material may have several finishes.
    if surface.params[1] < 0.0 {
        return match (-surface.params[1]) as u8 {
            2 => Wood,
            3 => Plaster,
            4 => Cloth,
            5 => Stone,
            6 => Metal,
            7 => Glass,
            8 | 18 => Leaves,
            9 => Water,
            10 => Sky,
            11 => Lamp,
            12 => Ceramic,
            13 => Studio,
            14 => Ground,
            15 => Panorama,
            16 | 17 => Clouds,
            19 => Polished,
            _ => Matte,
        };
    }
    // Stock XX files use a mixture of romaji and English, with arbitrary case.
    let has = |words: &[&str]| {
        words.iter().any(|s| {
            name.as_bytes()
                .windows(s.len())
                .any(|w| w.eq_ignore_ascii_case(s.as_bytes()))
        })
    };
    match part {
        Part::Body | Part::PlayerBody | Part::PlayerDetail => Skin,
        Part::Hair => Hair,
        Part::Head | Part::Player | Part::PlayerOutfit | Part::Clothing(_) => {
            if has(&["mehi", "glint"]) {
                Glint
            } else if has(&["mayu", "matuge", "lash", "brow"]) {
                Lash
            } else if has(&["hitomi", "mesiro", "iris", "eye"]) {
                Eye
            } else if has(&["kutibiru", "lip"]) {
                Lip
            } else if has(&["kami", "hair"]) {
                Hair
            } else if has(&["kao", "mimi", "hada", "karada", "skin"]) {
                Skin
            } else if has(&["glass", "lens"])
                || (part == Part::Clothing(402) && pass == Pass::Glass)
            {
                Glass
            } else if matches!(part, Part::Clothing(402 | 403))
                || has(&["metal", "silver", "ringu", "buckle", "zipper"])
            {
                Metal
            } else if matches!(part, Part::Clothing(302 | 303)) || has(&["leather"]) {
                Leather
            } else if matches!(part, Part::Clothing(_) | Part::PlayerOutfit) || has(&["huku"]) {
                Cloth
            } else {
                Matte
            }
        }
        Part::Scene | Part::Prop => {
            if has(&["cloud", "kumo", "nihtsky", "nightsky", "rainbow"]) {
                Clouds
            } else if has(&["sky", "sora"]) {
                Sky
            } else if has(&["water", "river", "_sea", "_umi", "_kawa", "kaimen"]) {
                Water
            } else if has(&["lamp", "light", "akari", "hikari", "lantern"]) {
                Lamp
            } else if has(&[
                "kinzoku", "metal", "steel", "tetu", "pipe", "_rail", "supun", "foku",
            ]) {
                Metal
            } else if has(&[
                "wood", "miki", "trunk", "desk", "chair", "table", "bench", "tana", "tukue",
                "madowaku", "door",
            ]) {
                Wood
            } else if has(&["windowwall", "kabe", "wall", "tenjo", "plaster"]) {
                Plaster
            } else if has(&["glass", "garas", "mirror", "kagami", "window", "_mado"]) {
                Glass
            } else if has(&[
                "ground",
                "grassland",
                "jimen",
                "zimen",
                "shibahu",
                "road",
                "douro",
                "suna",
                "sand",
            ]) {
                Ground
            } else if has(&[
                "leaf", "leaves", "happa", "kusa", "bush", "flower", "grass", "tree", "ueki",
                "sakura", "mori",
            ]) {
                Leaves
            } else if has(&["ceramic", "porcelain", "tile", "tairu"]) {
                Ceramic
            } else if has(&["stone", "_iwa", "rock", "brick", "floor", "yuka"]) {
                Stone
            } else if has(&[
                "cloth", "fabric", "carpet", "sofa", "cushion", "bedmat", "huton", "makura",
                "curtain", "carten", "katen", "huku", "a40_",
            ]) {
                Cloth
            } else {
                Matte
            }
        }
    }
}

impl Finish {
    fn grain(self) -> Option<Grain> {
        use Finish::*;
        Some(match self {
            Skin => Grain::Skin,
            Hair => Grain::Hair,
            Wood => Grain::Wood,
            Cloth => Grain::Weave,
            Leather => Grain::Leather,
            Metal => Grain::Brushed,
            Plaster | Stone | Ground => Grain::Mineral,
            Water => Grain::Ripple,
            _ => return None,
        })
    }

    fn material(self) -> StandardMaterial {
        use Finish::*;
        // Perceptual roughness, dielectric reflectance, diffuse transmission.
        let (rough, reflectance, transmission) = match self {
            Wood => (0.44, 0.36, 0.0),
            Plaster | Studio => (0.86, 0.26, 0.0),
            Cloth => (0.79, 0.23, 0.05),
            Stone => (0.54, 0.36, 0.0),
            Metal => (0.32, 0.45, 0.0),
            Glass => (0.14, 0.47, 0.0),
            Leaves => (0.74, 0.23, 0.32),
            Water => (0.19, 0.35, 0.0),
            Ceramic => (0.27, 0.42, 0.04),
            Ground => (0.87, 0.26, 0.0),
            Panorama => (0.24, 0.38, 0.0),
            Polished => (0.43, 0.34, 0.0),
            Leather => (0.49, 0.34, 0.0),
            Skin => (0.64, 0.28, 0.085),
            Hair => (0.54, 0.23, 0.125),
            Eye => (0.32, 0.10, 0.0),
            Lash => (0.83, 0.06, 0.0),
            Lip => (0.42, 0.29, 0.0),
            _ => (0.72, 0.30, 0.0),
        };
        let unlit = matches!(self, Shadow | Light | Effect | Sky | Clouds | Glint);
        let thin = unlit
            || matches!(
                self,
                Leaves | Hair | Glass | Cloth | Lash | Lip | Eye | Water
            );
        let mut mat = StandardMaterial {
            perceptual_roughness: rough,
            reflectance,
            metallic: if self == Metal { 0.8 } else { 0.0 },
            diffuse_transmission: transmission,
            clearcoat: match self {
                Wood => 0.12,
                Ceramic => 0.22,
                Eye => 0.025,
                _ => 0.0,
            },
            clearcoat_perceptual_roughness: if self == Wood { 0.36 } else { 0.2 },
            double_sided: thin,
            unlit,
            fog_enabled: !matches!(self, Sky | Clouds | Light | Panorama),
            depth_bias: if matches!(self, Shadow | Light | Lash | Lip | Glint) {
                1.0
            } else {
                0.0
            },
            ..default()
        };
        if thin {
            mat.cull_mode = None;
        }
        mat
    }

    fn update(self, mat: &mut StandardMaterial, pass: Pass, s: Surface) {
        use Finish::*;
        let [mut r, mut g, mut b, mut a] = s.color;
        match self {
            Shadow => {
                // The shadow texture's red channel was folded into alpha on upload.
                [r, g, b] = [0.095, 0.065, 0.105];
                a *= if s.params[1] < 0.0 { 0.44 } else { 0.74 };
            }
            Light => {
                // Stock additive layers overlap; preserve headroom for the live key.
                a *= match (-s.params[1]) as u8 {
                    1 => 0.35,
                    9 => 0.37,
                    11 => 0.23,
                    15 => 0.105,
                    _ => 0.62,
                };
            }
            Leaves => {
                // XA can key the diffuse term all the way to black on leaf cards.
                r = r.max(0.67);
                g = g.max(0.72);
                b = b.max(0.72);
            }
            Skin => {
                // Recompute from the original response, never the previous wet frame.
                let sheen = ((s.params[2] - 0.45) / 0.47).clamp(0.0, 1.0);
                mat.perceptual_roughness = 0.64 - 0.26 * sheen;
                mat.reflectance = 0.28 + 0.13 * sheen;
            }
            Water => {
                r *= 0.86;
                b *= 1.04;
            }
            Studio => [r, g, b] = [0.92, 0.94, 0.97],
            _ => {}
        }
        mat.base_color = Color::srgba(r, g, b, a.clamp(0.0, 1.0));
        if matches!(self, Eye | Lamp | Panorama) {
            let c = mat.base_color.to_linear();
            let [red, green, blue] = match self {
                Lamp => [1.18, 0.84, 0.49],
                Panorama => [0.73, 0.79, 0.88],
                _ => [0.07; 3],
            };
            mat.emissive = LinearRgba::rgb(c.red * red, c.green * green, c.blue * blue);
        }
        mat.alpha_mode = match pass {
            Pass::Light => AlphaMode::Add,
            Pass::Shadow | Pass::Glass => AlphaMode::Blend,
            Pass::Opaque if matches!(self, Clouds | Effect | Glint | Lash | Lip) || a < 0.96 => {
                AlphaMode::Blend
            }
            // A fully opaque texture needs no discard. After an XA fade, restore
            // depth writes with the original cutout rule even for a masked atlas.
            Pass::Opaque if mat.alpha_mode == AlphaMode::Opaque => AlphaMode::Opaque,
            Pass::Opaque => AlphaMode::Mask(match self {
                Leaves => 0.34,
                Skin | Eye => 0.035,
                _ => 0.43,
            }),
        };
    }
}

pub(crate) fn needs_tangents(part: Part, pass: Pass, name: &str, surface: Surface) -> bool {
    finish(part, pass, name, surface).grain().is_some()
}

pub(crate) fn tint(
    mat: &mut StandardMaterial,
    part: Part,
    pass: Pass,
    name: &str,
    surface: Surface,
) {
    finish(part, pass, name, surface).update(mat, pass, surface);
}

// Authored domes, cloud layers, night city windows and fixtures need to track
// the clock even when a map doesn't supply separate XA colour keys for them.
pub(crate) fn time_of_day(
    mat: &mut StandardMaterial,
    part: Part,
    pass: Pass,
    name: &str,
    surface: Surface,
    level: u8,
) -> bool {
    if part != Part::Scene {
        return false;
    }
    let day = f32::from(level) / 64.;
    match finish(part, pass, name, surface) {
        Finish::Sky | Finish::Clouds | Finish::Panorama => {
            let [r, g, b, a] = surface.color;
            let c = Vec3::new(0.16, 0.25, 0.46).lerp(Vec3::ONE, day);
            mat.base_color = Color::srgba(r * c.x, g * c.y, b * c.z, a.clamp(0., 1.));
        }
        Finish::Lamp => {
            mat.emissive = LinearRgba::rgb(1., 0.67, 0.34) * (150. + 220. * (1. - day));
        }
        _ => return false,
    }
    true
}

struct Albedo {
    // Pin the Arc identity while allowing the decoded pixels to be released.
    _identity: Weak<RgbaImage>,
    handle: Handle<Image>,
    cutout: bool,
}

#[derive(Default)]
pub(crate) struct PbrLibrary {
    colors: HashMap<(usize, bool), Albedo>,
    details: HashMap<(usize, Grain), (Handle<Image>, Handle<Image>)>,
    color_texels: usize,
    detail_texels: usize,
}

impl PbrLibrary {
    pub fn build(
        &mut self,
        images: &mut Assets<Image>,
        part: Part,
        pass: Pass,
        name: &str,
        surface: Surface,
        texture: &Arc<RgbaImage>,
        has_tangents: bool,
    ) -> StandardMaterial {
        let kind = finish(part, pass, name, surface);
        let mut mat = kind.material();
        let id = Arc::as_ptr(texture) as usize;
        let shadow = kind == Finish::Shadow;
        let color = self.colors.entry((id, shadow)).or_insert_with(|| {
            // One XX may reference hundreds of large, unrelated atlases. Step
            // down later uploads instead of duplicating full-size decoded data.
            let limit = match self.color_texels >> 20 {
                0..=11 => 2048,
                12..=23 => 1024,
                24..=31 => 512,
                32..=39 => 256,
                _ => 128,
            };
            let (image, cutout) = maps::albedo(texture, limit, shadow);
            self.color_texels += (image.width() * image.height()) as usize;
            Albedo {
                _identity: Arc::downgrade(texture),
                handle: images.add(image),
                cutout,
            }
        });
        mat.base_color_texture = Some(color.handle.clone());
        if color.cutout {
            mat.alpha_mode = AlphaMode::Mask(0.43);
        }
        if matches!(kind, Finish::Eye | Finish::Lamp | Finish::Panorama) {
            mat.emissive_texture = mat.base_color_texture.clone();
        }
        if has_tangents && let Some(grain) = kind.grain() {
            // Pores and waves are independent of albedo. After two megapixels
            // of custom relief, keep sharing a periodic tile per remaining finish.
            let custom = grain.uses_color() && texture.width().max(texture.height()) > 1;
            let key = if custom
                && (self.detail_texels < 2 << 20 || self.details.contains_key(&(id, grain)))
            {
                id
            } else {
                0
            };
            let (normal, packed) = self.details.entry((key, grain)).or_insert_with(|| {
                let (normal, packed) = maps::detail(grain, (key != 0).then_some(texture.as_ref()));
                self.detail_texels += (normal.width() * normal.height()) as usize;
                (images.add(normal), images.add(packed))
            });
            mat.normal_map_texture = Some(normal.clone());
            mat.metallic_roughness_texture = Some(packed.clone());
            // The XX hair shells already contain a strand highlight. Mirrored
            // tangents on their backs make a second anisotropic lobe unstable.
            if kind == Finish::Metal {
                mat.anisotropy_strength = 0.23;
            }
        }
        kind.update(&mut mat, pass, surface);
        mat
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::render::render_resource::TextureFormat;
    use image::Rgba;

    fn source(code: f32) -> Surface {
        Surface {
            color: [1.0; 4],
            params: [0.0, code, 0.0, 0.0],
        }
    }

    #[test]
    fn thin_atlas_mips_keep_the_odd_edge_and_ignore_invisible_paint() {
        let atlas = RgbaImage::from_fn(1, 3, |_, y| {
            Rgba(match y {
                0 => [0, 0, 0, 255],
                1 => [255, 0, 0, 0],
                _ => [255, 255, 255, 255],
            })
        });
        let (image, _) = maps::albedo(&atlas, 3, false);
        // Equal visible parts black and white give linear 0.5, not sRGB 0.5.
        assert_eq!(&image.data.unwrap()[12..], &[188, 188, 188, 170]);
    }

    #[test]
    fn shadow_mask_does_not_replace_a_shared_albedo() {
        let mut library = PbrLibrary::default();
        let mut images = Assets::default();
        let atlas = Arc::new(RgbaImage::from_pixel(1, 1, Rgba([128, 32, 16, 128])));
        let mut build = |pass| {
            library.build(
                &mut images,
                Part::Scene,
                pass,
                "floor",
                source(-1.0),
                &atlas,
                false,
            )
        };
        let shadow = build(Pass::Shadow);
        let color = build(Pass::Opaque);
        let light = build(Pass::Light);
        assert_eq!(color.base_color_texture, light.base_color_texture);
        assert_eq!(light.alpha_mode, AlphaMode::Add);
        assert_eq!(shadow.alpha_mode, AlphaMode::Blend);
        let pixel = |mat: &StandardMaterial| {
            let tex = images
                .get(mat.base_color_texture.as_ref().unwrap())
                .unwrap();
            tex.data.as_ref().unwrap().as_slice()
        };
        assert_eq!(pixel(&shadow), &[255, 255, 255, 64]);
        assert_eq!(pixel(&color), &[128, 32, 16, 128]);
    }

    #[test]
    fn daylight_restores_masked_leaves_without_erasing_their_painted_light() {
        let mut images = Assets::default();
        let atlas = Arc::new(RgbaImage::from_pixel(1, 1, Rgba([255, 255, 255, 0])));
        let mut s = source(-18.0);
        let mut leaves = PbrLibrary::default().build(
            &mut images,
            Part::Scene,
            Pass::Opaque,
            "garden",
            s,
            &atlas,
            false,
        );
        s.color = [0.0; 4];
        tint(&mut leaves, Part::Scene, Pass::Opaque, "garden", s);
        assert_eq!(leaves.alpha_mode, AlphaMode::Blend);
        s.color[3] = 1.0;
        tint(&mut leaves, Part::Scene, Pass::Opaque, "garden", s);
        assert!(matches!(leaves.alpha_mode, AlphaMode::Mask(_)));
        assert_eq!(leaves.base_color, Color::srgba(0.67, 0.72, 0.72, 1.0));
    }

    #[test]
    fn same_atlas_can_have_multiple_finishes_and_an_unsuitable_tangent_basis() {
        let mut library = PbrLibrary::default();
        let mut images = Assets::default();
        let atlas = Arc::new(RgbaImage::from_fn(4, 2, |x, _| {
            Rgba([(60 * x) as u8, 64, 0, 255])
        }));
        let mut build = |code, tangents| {
            library.build(
                &mut images,
                Part::Scene,
                Pass::Opaque,
                "wood",
                source(code),
                &atlas,
                tangents,
            )
        };
        let flat = build(-6.0, false);
        let metal = build(-6.0, true);
        let wood = build(-2.0, true);
        let repeat = build(-6.0, true);
        assert!(flat.normal_map_texture.is_none());
        assert_eq!(metal.base_color_texture, wood.base_color_texture);
        assert_eq!(repeat.normal_map_texture, metal.normal_map_texture);
        assert_ne!(wood.normal_map_texture, metal.normal_map_texture);
        assert!(metal.metallic > wood.metallic);
        let packed = images
            .get(metal.metallic_roughness_texture.unwrap().id())
            .unwrap();
        assert_eq!(packed.texture_descriptor.format, TextureFormat::Rg8Unorm);
        let data = packed.data.as_ref().unwrap();
        assert!(data.chunks_exact(2).all(|p| p[1] > 0));
        assert!(data.chunks_exact(2).any(|p| p[0] != data[0]));
    }
}
