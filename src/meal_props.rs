//! A place setting belongs to the seated diner, not to the selected NPC or camera.
use glam::{Mat4, Quat, Vec3};
use image::{Rgba, RgbaImage};
use rgsn3::{
    gpu::{Object, Renderer},
    library::{Library, LST},
    nav::{forward, Nav},
    rig::Part,
    scene::{Batch, Pass, Point, Scene, Surface},
    world::{Activity, Person, World},
    xx::{Frame, Model},
    Result,
};
use std::{f32::consts::{PI, TAU}, sync::Arc};

#[derive(Clone, Copy, PartialEq)]
struct Order {
    area: u32,
    seat: Vec3,
    yaw: f32,
    clip: usize,
}

fn orders<'a>(w: &'a World, nav: &'a Nav) -> impl Iterator<Item = Order> + 'a {
    let dining = move |p: &Person| !p.infant() && p.area == w.player.area && p.activity == Activity::Eat;
    let player = dining(&w.player).then(|| (&w.player, Activity::Eat.clip(true)));
    let guests = w.residents.iter().enumerate().filter_map(move |(i, n)| {
        dining(&n.who).then(|| (&n.who, n.daily_clip(w.minutes, i)))
    });
    player.into_iter().chain(guests).map(move |(p, clip)| {
        // Turning toward someone must not spin a plate across the table.
        let yaw = nav.anchors.iter().find(|a| a.pos == p.pos && rgsn3::life::dining(a))
            .map_or(p.yaw, |a| a.yaw);
        Order { area: p.area, seat: p.pos, yaw, clip }
    })
}

struct Setting {
    center: Vec3,
    tea: Option<Vec3>,
    pedestal: Option<f32>,
}

impl Order {
    // EO categories and variants in js03_01_*. The AX loops use chopsticks,
    // a fork, a spoon and both hands respectively. SX has a seated idle.
    fn dish(self) -> (u8, u8) {
        match self.clip {
            431 => (2, 5), // tuna rice bowl
            436 => (4, 3), // hamburger steak
            441 => (5, 4), // curry rice
            446 => (6, 8), // burger
            _ => (1, 7),   // sushi on a wooden board
        }
    }

    fn setting(self, nav: &Nav, height: impl Fn(Vec3) -> Option<f32>) -> Setting {
        let ahead = forward(self.yaw);
        let side = Vec3::Y.cross(ahead);
        // Keep the edge just inside the resting left fingers of the fork and
        // spoon loops. Actor roots mark the front of the chair, not its centre.
        let (x, reach) = match self.clip {
            436 => (-0.65, 3.45),
            441 => (-1.35, 3.85),
            446 => (0., 3.25),
            _ => (0., 2.55),
        };
        let at = |x: f32, z: f32| self.seat + side * x + ahead * z;
        // COL has the floor and vertical barriers but usually no tabletop.
        // Sample the rendered room, including placemats. Probe the footprint
        // so a table edge or small piece of decoration cannot prop up a plate.
        for z in [reach, reach + 0.85, reach + 1.7, 5.2] {
            let mut center = at(x, z);
            let Some(y) = height(center) else { continue };
            if !(7.5..=10.25).contains(&(y - self.seat.y)) { continue }
            let level = |p| height(p).is_some_and(|v| (v - y).abs() < 0.08);
            if ![ahead * 1.1, -ahead * 1.1, side * 1.45, -side * 1.45]
                .into_iter().all(|d| level(center + d)) { continue }
            center.y = y;
            let cup = at(2.55, z + 1.35);
            let tea = height(cup).filter(|v| (v - y).abs() < 0.08 && level(cup + side * 0.4)
                && level(cup + ahead * 0.4) && !nav.anchors.iter().any(|a| {
                    let delta = a.pos - self.seat;
                    delta.dot(side) > 0. && delta.length_squared() < 6.5 * 6.5 && rgsn3::life::dining(a)
                })).map(|v| Vec3::new(cup.x, v, cup.z) - center);
            return Setting { center, tea, pedestal: None };
        }
        // Some valid dining anchors are benches with no table at all. Give
        // these seats a small café table, with the post beyond the knees.
        // Paired seats can be only five units apart. Centre each table on
        // its own chair and trade the lateral adjustment for extra reach.
        let z = (reach - 0.5 * x).max(2.85);
        let center = at(0., z) + Vec3::Y * 9.;
        let foot = at(0., z + POST);
        let floor = height(foot).filter(|y| *y < self.seat.y + 2.)
            .or_else(|| nav.floor(foot)).unwrap_or(self.seat.y);
        Setting { center, tea: None, pedestal: Some(center.y - floor) }
    }
}

#[derive(Default)]
pub(super) struct MealProps {
    meals: Vec<(Order, Object)>,
}

impl MealProps {
    pub(super) fn sync(&mut self, lib: &Library, gpu: &Renderer, w: &World, nav: &Nav,
                       room: &Object) -> Result<()> {
        let mut used = 0;
        for order in orders(w, nav) {
            // A departing diner must not trigger another upload for the rest
            // of the party. Table probes and decoding happen only on arrival.
            if let Some(i) = self.meals[used..].iter().position(|(old, _)| *old == order) {
                self.meals.swap(used, used + i);
            } else {
                let place = order.setting(nav, |p| {
                    let start = Vec3::new(p.x, order.seat.y + 10.6, p.z);
                    room.pick_surface(start, -Vec3::Y).map(|(_, distance)| start.y - distance)
                });
                let mut object = gpu.upload(serving(lib, order, &place)?, None)?;
                object.world = Mat4::from_rotation_translation(Quat::from_rotation_y(order.yaw), place.center);
                object.sample();
                let end = self.meals.len();
                self.meals.push((order, object));
                self.meals.swap(used, end);
            }
            used += 1;
        }
        self.meals.truncate(used);
        Ok(())
    }

    pub(super) fn visible(&mut self) -> impl Iterator<Item = &mut Object> {
        self.meals.iter_mut().map(|(_, object)| object)
    }

    pub(super) fn drawn(&self) -> impl Iterator<Item = &Object> {
        self.meals.iter().map(|(_, object)| object)
    }
}

// The food packs are optional. Follow each table's pack and model reference
// rather than assuming a particular installation or silently hiding parse errors.
fn item(lib: &Library, scene: &mut Scene, (category, variant): (u8, u8), offset: Vec3) -> Result<bool> {
    let table = format!("js03_01_{category:02}.lst");
    if !lib.packs.get(LST).is_some_and(|p| p.has(&table)) { return Ok(false) }
    let rows = lib.table(&table)?;
    let Some(row) = rows.iter().find(|r| r.len() >= 4 && r[0].parse() == Ok(variant)) else {
        return Ok(false)
    };
    if !lib.packs.get(&row[2].to_ascii_lowercase()).is_some_and(|p| p.has(&row[3])) { return Ok(false) }
    let mut model = lib.model(&row[2], &row[3])?;
    // EO front faces the diner, i.e. opposite the chair's forward axis.
    let root = &mut model.frames[0];
    root.local = Mat4::from_translation(offset) * Mat4::from_rotation_y(PI) * root.local;
    scene.add(&model, Part::Prop, None)?;
    Ok(true)
}

fn serving(lib: &Library, order: Order, place: &Setting) -> Result<Scene> {
    let mut scene = Scene::default();
    // A single rigid root carries the turned pieces and the contact shadow.
    let root = Frame { name: "setting".into(), parent: None, local: Mat4::IDENTITY,
        world: Mat4::IDENTITY, meshes: vec![], bones: vec![] };
    scene.rig.attach(&Model { frames: vec![root], ..Default::default() }, Part::Prop, None);
    scene.rig.influence(0, Mat4::IDENTITY);
    if let Some(depth) = place.pedestal { table(&mut scene, depth); }
    if !item(lib, &mut scene, order.dish(), Vec3::ZERO)? { pancakes(&mut scene); }
    if let Some(tea) = place.tea {
        item(lib, &mut scene, (8, 5), Quat::from_rotation_y(-order.yaw) * tea)?;
    }
    let mut shade = turned(Vec3::ZERO, &[(1.75, 0.012, 0), (0.85, 0.012, 0x570000), (0., 0.012, 0x850000)]);
    shade.pass = Pass::Shadow;
    shade.surface.params = [1., 0., 0., 0.];
    scene.batches.push(shade);
    Ok(scene)
}

const POST: f32 = 1.45;
fn table(scene: &mut Scene, depth: f32) {
    // Turned walnut top with a brass inlay, narrow enough for paired benches.
    scene.batches.push(turned(Vec3::ZERO, &[
        (0., -0.38, 0x482631), (2.23, -0.38, 0x593328), (2.4, -0.21, 0x88452d),
        (2.4, -0.09, 0x633334), (2.32, 0., 0xb97042), (2.24, 0., 0xe3ae67),
        (2.19, 0., 0xe3ae67), (2.16, 0., 0x914431), (0., 0., 0xb4653a),
    ]));
    scene.batches.push(turned(Vec3::Z * POST, &[
        (1.12, -depth, 0x272436), (1.12, 0.12-depth, 0x443d47), (0.36, 0.36-depth, 0x655856),
        (0.26, 0.55-depth, 0xc88745), (0.2, 0.62-depth, 0x40313c), (0.2, -0.8, 0x362b36),
        (0.27, -0.72, 0xe3ae67), (0.5, -0.38, 0x593328),
    ]));
}

fn pancakes(scene: &mut Scene) {
    // Ceramic plate, browned edges, maple glaze and three berries. This also
    // supplies a complete breakfast to installations without the EO archive.
    scene.batches.push(turned(Vec3::ZERO, &[
        (0., 0., 0x323e59), (1.04, 0., 0x3a6782), (1.55, 0.18, 0xa0cdd6),
        (1.58, 0.24, 0xfafffc), (1.5, 0.25, 0x5185a0), (1.46, 0.24, 0xfafffc),
        (1.05, 0.14, 0xe2e8dd), (0., 0.14, 0xb5babb),
    ]));
    for level in 0..3 {
        scene.batches.push(turned(Vec3::Y * (0.14 + level as f32 * 0.21), &[
            (0.89, 0., 0x9c4726), (1., 0.06, 0xe69743), (1., 0.15, 0xffde86),
            (0.93, 0.21, 0xbd5929), (0.7, 0.21, 0xe6993b), (0., 0.21, 0xb14f23),
        ]));
    }
    for (x, z) in [(-0.25, 0.1), (0.23, 0.22), (0.09, -0.23)] {
        scene.batches.push(turned(Vec3::new(x, 0.77, z), &[
            (0.12, 0., 0x841633), (0.22, 0.17, 0xc02b33), (0.18, 0.32, 0xf64141),
            (0.06, 0.41, 0xff8763), (0., 0.39, 0x80273d),
        ]));
    }
}

// Revolve a (radius, height, RGB) profile in ascending order from underside
// to centre of the top. A one-row palette shades between neighbouring rings.
fn turned(origin: Vec3, profile: &[(f32, f32, u32)]) -> Batch {
    const N: u32 = 24;
    let count = profile.len() as u32;
    let colors = RgbaImage::from_fn(count, 1, |i, _| {
        let [_, r, g, b] = profile[i as usize].2.to_be_bytes();
        Rgba([r, g, b, 255])
    });
    let mut vertices = Vec::with_capacity((N * count) as usize);
    let mut indices = Vec::with_capacity((N * 6 * (count - 1)) as usize);
    for (i, &(r, y, _)) in profile.iter().enumerate() {
        let (r0, y0, _) = profile[i.saturating_sub(1)];
        let (r1, y1, _) = profile[(i + 1).min(profile.len() - 1)];
        let base = i as u32 * N;
        for j in 0..N {
            let (s, c) = (TAU * j as f32 / N as f32).sin_cos();
            let radial = Vec3::new(c, 0., s);
            let normal = (radial * (y1 - y0) + Vec3::Y * (r0 - r1)).normalize();
            vertices.push(Point { position: (origin + radial * r + Vec3::Y * y).to_array(),
                normal: normal.to_array(), uv: [(i as f32 + 0.5) / count as f32, 0.5],
                indices: [0; 4], weights: [1., 0., 0., 0.] });
            if i == 0 { continue }
            let a = base + j;
            let b = base + (j + 1) % N;
            if r0 > 0. { indices.extend([a-N, a, b-N]); }
            if r > 0. { indices.extend([b-N, a, b]); }
        }
    }
    Batch { name: "tableware".into(), part: Part::Prop, vertices, indices, facial: vec![],
        pass: Pass::Opaque, texture: Arc::new(colors),
        surface: Surface { color: [1.; 4], params: [0., 1., 0.15, 40.] } }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plate_clears_table_edge_and_tea_stays_off_an_unsupported_side() {
        let meal = Order { area: 4, seat: Vec3::new(2., 16., 5.), yaw: PI * 0.5, clip: 431 };
        let place = meal.setting(&Nav::default(), |p| {
            (p.x >= 4. && p.z >= 3.).then_some(24.85)
        });
        // At the usual reach the centre lands on wood but the near rim hangs
        // off. The setting should move further onto the real raised table.
        assert!(place.center.x - 1.1 >= 4.);
        assert!((place.center.z - 5.).abs() < 0.001);
        assert_eq!(place.center.y, 24.85);
        assert!(place.pedestal.is_none() && place.tea.is_none());
    }

    #[test]
    fn bench_meal_has_floor_support_and_food_without_optional_pack() -> Result<()> {
        let meal = Order { area: 22, seat: Vec3::Y * 3., yaw: 0., clip: 441 };
        let place = meal.setting(&Nav::default(), |_| Some(2.8));
        let scene = serving(&Library::default(), meal, &place)?;
        let mut low = f32::INFINITY;
        let mut high = f32::NEG_INFINITY;
        for batch in scene.batches.iter().filter(|b| b.pass == Pass::Opaque) {
            for tri in batch.indices.chunks_exact(3) {
                let [a, b, c] = [tri[0], tri[1], tri[2]].map(|i| {
                    let p = &batch.vertices[i as usize];
                    assert!(Vec3::from(p.normal).is_normalized());
                    Vec3::from(p.position)
                });
                low = low.min(a.y).min(b.y).min(c.y);
                // Top-facing food, not just an empty plate or inverted mesh.
                if (b-a).cross(c-a).y > 0. { high = high.max(a.y).max(b.y).max(c.y); }
            }
        }
        assert!((place.center.y + low - 2.8).abs() < 0.001);
        assert!(high > 0.7);
        Ok(())
    }

    #[test]
    #[ignore = "requires the local JS3 installation"]
    fn installed_meal_serves_each_pose_and_clears_diners_independently() -> Result<()> {
        use rgsn3::world::{Atlas, Interact, Rules};
        let lib = Library::open(std::path::Path::new(rgsn3::DEFAULT_ROOT))?;
        let mut atlas = Atlas::default();
        atlas.maps.insert(4, Nav::load(&lib, lib.location(4)?)?);
        let nav = &atlas.maps[&4];
        let mut w = World::new(&lib, &atlas)?;
        w.interact(Interact::Meal, &atlas, &Rules::default())?;
        let party: Vec<_> = orders(&w, nav).collect();
        assert_eq!(party.len(), 2);
        assert_ne!(party[0].seat, party[1].seat);
        for clip in [Activity::Eat.clip(true), 431, 436, 441, 446] {
            let order = Order { clip, ..party[0] };
            let mut scene = Scene::default();
            assert!(item(&lib, &mut scene, order.dish(), Vec3::ZERO)?);
            let mut min = f32::INFINITY;
            let mut max = f32::NEG_INFINITY;
            for b in &scene.batches {
                for v in &b.vertices {
                    let y = scene.rig.matrices[v.indices[0] as usize].transform_point3(v.position.into()).y;
                    min = min.min(y);
                    max = max.max(y);
                }
            }
            assert!(min.abs() < 0.02 && max > 0.4, "clip {clip}: {min}..{max}");
        }
        w.player.stand();
        w.residents[0].who.yaw += 1.;
        assert!(orders(&w, nav).eq([party[1]]));
        w.player.area = 5;
        assert!(orders(&w, nav).next().is_none());
        w.player.area = 4;
        w.residents[0].who.stand();
        assert!(orders(&w, nav).next().is_none());
        Ok(())
    }
}
