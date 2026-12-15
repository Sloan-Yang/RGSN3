use bevy::{
    asset::RenderAssetUsages,
    color::Srgba,
    image::{ImageAddressMode, ImageSampler, ImageSamplerDescriptor},
    prelude::{Image, Vec3},
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};
use image::RgbaImage;
use std::sync::LazyLock;

// Keep all levels in upload order in one allocation. The source XX UVs also
// tile outside [0, 1], including on floors viewed at very shallow angles.
fn texture(width: u32, height: u32, format: TextureFormat) -> Image {
    let mut image = Image::new_uninit(
        Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        format,
        RenderAssetUsages::RENDER_WORLD,
    );
    let levels = width.max(height).ilog2() + 1;
    let pixels: u32 = (0..levels)
        .map(|i| (width >> i).max(1) * (height >> i).max(1))
        .sum();
    let channels = if format == TextureFormat::Rg8Unorm {
        2
    } else {
        4
    };
    image.texture_descriptor.mip_level_count = levels;
    image.data = Some(vec![0; pixels as usize * channels]);
    let mut sampler = ImageSamplerDescriptor::linear();
    sampler
        .set_address_mode(ImageAddressMode::Repeat)
        .set_anisotropic_filter(4);
    image.sampler = ImageSampler::Descriptor(sampler);
    image
}

// The base color is straight-alpha sRGB. Filter premultiplied *linear* color
// to avoid dark fringes around leaves, eyelashes, and hair cards. Small LUTs
// keep gamma conversion out of the per-texel path.
static LINEAR: LazyLock<[u32; 256]> = LazyLock::new(|| {
    std::array::from_fn(|i| (Srgba::gamma_function(i as f32 / 255.0) * 4095.0).round() as u32)
});
static SRGB: LazyLock<[u8; 4096]> = LazyLock::new(|| {
    std::array::from_fn(|i| {
        (Srgba::gamma_function_inverse(i as f32 / 4095.0) * 255.0).round() as u8
    })
});

fn shadow_alpha(r: u8, a: u8) -> u8 {
    ((u16::from(r) * u16::from(a) + 127) / 255) as u8
}

fn shrink(
    source: &[[u8; 4]],
    (sw, sh): (usize, usize),
    dest: &mut [[u8; 4]],
    (w, h): (usize, usize),
    shadow: bool,
) {
    let linear = &*LINEAR;
    let srgb = &*SRGB;
    // Normal mips cover every source texel, including odd last rows/columns.
    // When reducing an oversized original, bound the footprint to a few taps.
    let sx = (sw / w / 2).max(1);
    let sy = (sh / h / 2).max(1);
    for (y, row) in dest.chunks_exact_mut(w).enumerate() {
        let y0 = y * sh / h + sy / 2;
        let y1 = (y + 1) * sh / h;
        for (x, out) in row.iter_mut().enumerate() {
            let x0 = x * sw / w + sx / 2;
            let x1 = (x + 1) * sw / w;
            let mut rgb = [0; 3];
            let mut alpha = 0;
            let mut count = 0;
            for j in (y0..y1).step_by(sy) {
                for i in (x0..x1).step_by(sx) {
                    let [r, g, b, a] = source[j * sw + i];
                    if shadow {
                        alpha += u32::from(shadow_alpha(r, a));
                    } else {
                        let a = u32::from(a);
                        rgb[0] += linear[r as usize] * a;
                        rgb[1] += linear[g as usize] * a;
                        rgb[2] += linear[b as usize] * a;
                        alpha += a;
                    }
                    count += 1;
                }
            }
            if shadow {
                *out = [255; 4];
            } else if alpha > 0 {
                for c in 0..3 {
                    out[c] = srgb[((rgb[c] + alpha / 2) / alpha) as usize];
                }
            }
            out[3] = ((alpha + count / 2) / count) as u8;
        }
    }
}

pub(super) fn albedo(source: &RgbaImage, limit: u32, shadow: bool) -> (Image, bool) {
    let (sw, sh) = source.dimensions();
    let edge = sw.max(sh);
    let scale = |n: u32| (n * edge.min(limit) / edge).max(1);
    let (width, height) = (scale(sw), scale(sh));
    let mut image = texture(width, height, TextureFormat::Rgba8UnormSrgb);
    let mut w = width as usize;
    let mut h = height as usize;
    let bytes = image.data.as_mut().unwrap();
    let (mut prev, mut tail) = bytes.as_chunks_mut::<4>().0.split_at_mut(w * h);
    let input = source.as_raw().as_chunks::<4>().0;
    if edge > limit {
        shrink(input, (sw as usize, sh as usize), prev, (w, h), shadow);
    } else if shadow {
        for (pixel, &[r, _, _, a]) in prev.iter_mut().zip(input) {
            *pixel = [255, 255, 255, shadow_alpha(r, a)];
        }
    } else {
        prev.copy_from_slice(input);
    }
    let cutout = !shadow && prev.iter().any(|p| p[3] < 255);
    while !tail.is_empty() {
        let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
        let (next, rest) = tail.split_at_mut(nw * nh);
        shrink(prev, (w, h), next, (nw, nh), false);
        (prev, tail, w, h) = (next, rest, nw, nh);
    }
    (image, cutout)
}

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
pub(super) enum Grain {
    Skin,
    Hair,
    Wood,
    Weave,
    Mineral,
    Leather,
    Brushed,
    Ripple,
}

impl Grain {
    pub(super) fn uses_color(self) -> bool {
        !matches!(self, Self::Skin | Self::Ripple)
    }

    // Small periodic patterns in texture space, not world space: the finish
    // stays attached to skinned vertices. Don't emboss painted facial shading.
    fn sample(self, x: usize, y: usize, luma: f32, noise: f32) -> (f32, f32) {
        let wave = |i: usize| WAVE[i & 127];
        let grain = noise * 0.025;
        let tone = luma - 0.5;
        match self {
            Self::Skin => (grain * 1.6, noise * 0.45),
            Self::Hair => {
                let strand = wave(31 * x + y) + 0.35 * wave(46 * x + 3 * y);
                (strand * 0.066 + tone * 0.15 + grain, strand * 0.61 - tone)
            }
            Self::Wood => {
                let pore = wave(3 * x + 24 * y) + 0.45 * wave(x + 42 * y);
                (
                    0.44 * tone + 0.033 * pore + grain,
                    0.46 * pore - 0.68 * tone,
                )
            }
            Self::Weave => {
                let thread = wave(33 * x + 6 * y) * wave(2 * x + 31 * y);
                (
                    0.105 * thread + grain + 0.39 * tone,
                    thread * 0.71 - 0.55 * tone,
                )
            }
            Self::Mineral => (grain * 3.2 + tone * 0.52, noise * 0.65 - tone * 0.51),
            Self::Leather => (grain * 2.6 + 0.24 * tone, 0.7 * noise - tone * 0.6),
            Self::Brushed => {
                let streak = wave(x + 39 * y) * 0.67 + 0.33 * noise;
                (streak * 0.029 + 0.09 * tone, 0.73 * streak - 0.66 * tone)
            }
            Self::Ripple => {
                let swell = wave(3 * x + 7 * y) + 0.63 * wave(9 * x + 4 * y);
                let chop = wave(11 * x + 17 * y) * wave(2 * x + y);
                (0.22 * swell + 0.09 * chop, 0.45 * swell + 0.27 * chop)
            }
        }
    }
}

static WAVE: LazyLock<[f32; 128]> =
    LazyLock::new(|| std::array::from_fn(|i| (std::f32::consts::TAU * i as f32 / 128.0).sin()));

// Both detail maps are linear RG8. Bevy reconstructs normal Z and reads
// roughness from R, metallic from G for this two-channel format.
pub(super) fn detail(grain: Grain, source: Option<&RgbaImage>) -> (Image, Image) {
    let (sw, sh) = source.map_or((256, 256), RgbaImage::dimensions);
    let dimension = |size: u32| size.next_power_of_two().clamp(128, 512) as usize;
    let (w, h) = (dimension(sw), dimension(sh));
    let new = || texture(w as u32, h as u32, TextureFormat::Rg8Unorm);
    let mut normal = new();
    let mut packed = new();
    let normals = normal.data.as_mut().unwrap().as_chunks_mut::<2>().0;
    let factors = packed.data.as_mut().unwrap().as_chunks_mut::<2>().0;
    let mut height = Vec::with_capacity(w * h);
    let mut seed = 0xb5ad_4ecdu32;
    for y in 0..h {
        for x in 0..w {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let noise = (seed >> 16) as f32 / 32768.0 - 1.0;
            let luma = source.map_or(0.5, |tex| {
                let u = ((2 * x + 1) * sw as usize / (2 * w)) as u32;
                let v = ((2 * y + 1) * sh as usize / (2 * h)) as u32;
                let [r, g, b, a] = tex.get_pixel(u, v).0;
                let value = (r as f32 + 2.0 * g as f32 + b as f32) / 1020.0;
                0.5 + (value - 0.5) * (a as f32 / 255.0)
            });
            let (z, variation) = grain.sample(x, y, luma, noise);
            height.push(z);
            let metal = if grain == Grain::Brushed {
                (243.0 - 12.0 * variation) as u8
            } else {
                0
            };
            factors[y * w + x] = [(235.0 + 20.0 * variation) as u8, metal];
        }
    }
    // Periodic central differences. Image rows run downward, tangent +Y up.
    for y in 0..h {
        let up = ((y + h - 1) & (h - 1)) * w;
        let down = ((y + 1) & (h - 1)) * w;
        for x in 0..w {
            let left = height[y * w + ((x + w - 1) & (w - 1))];
            let right = height[y * w + ((x + 1) & (w - 1))];
            let n = Vec3::new(left - right, height[down + x] - height[up + x], 2.0).normalize();
            normals[y * w + x] = [(128.0 + 127.5 * n.x) as u8, (128.0 + 127.5 * n.y) as u8];
        }
    }
    for pixels in [normals, factors] {
        let (mut w, mut h) = (w, h);
        let (mut prev, mut tail) = pixels.split_at_mut(w * h);
        while !tail.is_empty() {
            let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
            let (next, rest) = tail.split_at_mut(nw * nh);
            for y in 0..nh {
                let top = 2 * y * w;
                let bottom = top + if h > 1 { w } else { 0 };
                for x in 0..nw {
                    let i = 2 * x;
                    let j = (i + 1).min(w - 1);
                    next[y * nw + x] = std::array::from_fn(|c| {
                        let sum = prev[top + i][c] as u16
                            + prev[top + j][c] as u16
                            + prev[bottom + i][c] as u16
                            + prev[bottom + j][c] as u16;
                        ((sum + 2) / 4) as u8
                    });
                }
            }
            (prev, tail, w, h) = (next, rest, nw, nh);
        }
    }
    (normal, packed)
}
