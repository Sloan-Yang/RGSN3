//! Exercise the same GPU code as the game, including scene changes. Output
//! sheets are local QA artifacts and are not runtime dependencies.
use crate::stage::{Orbit, Stage, View};
use image::RgbaImage;
use rgsn3::{gpu::{PlayerView,Renderer}, library::Library, world::{Atlas, Rules, World}, Result};
use std::{fs, path::Path};

#[derive(Debug)]
struct Exposure {
    contrast: u8,
    black: f32,
    uncovered: f32,
}

impl Exposure {
    fn measure(photo: &RgbaImage, clear: [u8; 3]) -> Self {
        let (mut low, mut high) = (u8::MAX, 0u8);
        let (mut black, mut uncovered) = (0u64, 0u64);
        // Sky above the horizon is normal. Clear pixels below the player's
        // feet usually mean that the camera or spawn is outside the room.
        let bottom = photo.height() * 3 / 4;
        for (_, y, pixel) in photo.enumerate_pixels() {
            let [r, g, b, _] = pixel.0;
            low = low.min(g);
            high = high.max(g);
            if r.max(g).max(b) <= 5 {
                black += 1;
            }
            if y >= bottom && [r, g, b].iter().zip(clear).all(|(&v, c)| v.abs_diff(c) <= 1) {
                uncovered += 1;
            }
        }
        let width = photo.width() as f32;
        Self {
            contrast: high.saturating_sub(low),
            black: black as f32 / (width * photo.height() as f32),
            uncovered: uncovered as f32 / (width * (photo.height() - bottom) as f32),
        }
    }

    fn suspicious(&self) -> bool {
        self.contrast < 32 || self.black > 0.60 || self.uncovered > 0.50
    }
}

pub fn run(lib: &Library,night:bool) -> Result<()> {
    let period=if night{"night"}else{"day"};
    let atlas = Atlas::load(lib)?;
    let mut world = World::new(lib, &atlas)?;
    if night{world.minutes=22.*60.;}
    let rules = Rules::default();
    let mut stage = Stage::new(lib, Renderer::offscreen([320, 200])?)?;
    let path = Path::new("captures/tour");
    fs::create_dir_all(path)?;
    let mut page = RgbaImage::new(4 * 320, 4 * 200);
    let (mut captured, mut warnings, mut issues) = (0, 0, 0);
    // Keep one slot per library entry even if navigation or drawing fails.
    for (i, (&id, place)) in lib.maps.iter().enumerate() {
        let capture = (|| -> Result<RgbaImage> {
            world.change_map(&atlas, id, None, &rules)?;
            let p = world.player.pos;
            let orbit = Orbit::follow(&world.player);
            let camera = orbit.camera(lib, &atlas, &world, 0., 58., true);
            let distance = camera.eye.distance(camera.focus);
            let ground = atlas.maps[&id].floor(p);
            stage.draw(lib, View {
                world: &world, nav:&atlas.maps[&id], camera: &camera, preview: None,
                player: PlayerView::Full, environment: true, dt: 1. / 30.,
            })?;
            let photo = stage.gpu.snapshot()?;
            let stats = Exposure::measure(&photo, camera.clear_rgb());
            if distance < 5. || ground.is_none() || stats.suspicious() {
                warnings += 1;
                println!("{id} {} spawn {p:.1?} camera {distance:.1} ground {ground:?} contrast {} black {:.1}% bottom clear {:.1}%",
                    place.title, stats.contrast, stats.black * 100., stats.uncovered * 100.);
            }
            Ok(photo)
        })();
        match capture {
            Ok(photo) => {
                captured += 1;
                image::imageops::replace(&mut page, &photo, ((i % 4) * 320) as i64, ((i / 4 % 4) * 200) as i64);
            }
            Err(e) => {
                println!("{id} {} {e}", place.title);
                issues += 1;
            }
        }
        if i % 16 == 15 || i + 1 == lib.maps.len() {
            page.save(path.join(format!("{period}-{}.png", i / 16)))?;
            page.fill(0);
        }
    }
    println!("{captured}/{} {period} captures, {warnings} for review, {issues} errors", lib.maps.len());
    for (i, old) in lib.worlds.iter().enumerate() {
        let mut w = World::import(lib, &atlas, old)?;
        if night{w.minutes=22.*60.;}
        let cam = Orbit::follow(&w.player).camera(lib, &atlas, &w, 0., 51., true);
        stage.draw(lib, View {
            world: &w, nav:&atlas.maps[&w.player.area], camera: &cam, preview: None, player: PlayerView::Full, environment: true, dt: 0.,
        })?;
        stage.gpu.snapshot()?.save(path.join(format!("world-{period}-{i}.png")))?;
    }
    if issues > 0 {
        return Err(rgsn3::error("场景检查未通过"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;
    const SKY: [u8; 3] = [189, 217, 247];

    #[test]
    fn a_bright_object_cannot_hide_a_black_room() {
        let mut photo = RgbaImage::from_pixel(8, 8, Rgba([1, 1, 1, 255]));
        photo.put_pixel(4, 4, Rgba([255; 4]));
        let stats = Exposure::measure(&photo, SKY);
        assert!(stats.contrast > 200 && stats.suspicious());
    }

    #[test]
    fn sky_is_only_suspicious_below_the_player() {
        let sky = Rgba([189, 217, 246, 255]);
        let floor = Rgba([80, 80, 80, 255]);
        let photo = RgbaImage::from_fn(8, 8, |_, y| if y < 6 { sky } else { floor });
        assert!(!Exposure::measure(&photo, SKY).suspicious());
        let inverted = image::imageops::flip_vertical(&photo);
        assert!(Exposure::measure(&inverted, SKY).suspicious());
    }
}
