//! Script the actual primary window on a new, disposable world. Only the clock
//! and the input source differ from interactive play. No production save path.
use crate::{environment, overlay::Hud};
use bevy::{
    mesh::skinning::SkinnedMesh,
    prelude::*,
    render::{
        ExtractSchedule, MainWorld, RenderApp,
        render_resource::PipelineCache,
        view::screenshot::{Screenshot, save_to_disk},
    },
    time::TimeUpdateStrategy,
};
use egui::{Event, Key, Modifiers, PointerButton};
use rgsn3::{
    app::{Game, Page},
    nav::Kind,
    store,
    world::Activity,
};
use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

pub(crate) fn sandbox(base: &Path, resources: &str, tour: bool) -> std::io::Result<PathBuf> {
    let path = base.join(if tour {
        "captures/bevy-tour"
    } else {
        "captures/bevy-game"
    });
    fs::create_dir_all(&path)?;
    let run = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let scratch = base.join(format!("target/bevy-play-{run}"));
    fs::create_dir_all(base.join("target"))?;
    fs::create_dir(&scratch)?;
    env::set_current_dir(&scratch)?;
    fs::write(
        path.join("run.log"),
        format!("{resources}\nsandbox: {}\n", scratch.display()),
    )?;
    Ok(path)
}

#[derive(Resource, Default)]
pub(crate) struct Probe {
    path: PathBuf,
    ready: bool,
    stage: u8,
    frames: u32,
    stable: u32,
    press: Option<Event>,
    release: Option<Event>,
    saved: glam::Vec3,
    paused: f32,
    initial_meshes: usize,
    original: Vec<u8>,
}

pub(crate) fn install(app: &mut App, path: PathBuf, tour: bool) {
    app.insert_resource(Probe { path, ..default() })
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f64(
            1. / 30.,
        )));
    if tour {
        app.init_resource::<Itinerary>()
            .add_systems(Update, visit.after(environment::illuminate));
    } else {
        app.add_systems(Update, advance.after(environment::illuminate));
    }
    app.sub_app_mut(RenderApp)
        .add_systems(ExtractSchedule, pipelines_ready.ambiguous_with_all());
}

fn pipelines_ready(mut world: ResMut<MainWorld>, pipelines: Res<PipelineCache>) {
    world.resource_mut::<Probe>().ready = pipelines.waiting_pipelines().next().is_none();
}

fn text(ctx: &egui::Context, label: &str) -> Option<egui::Pos2> {
    let layers = ctx.memory(|m| m.layer_ids().collect::<Vec<_>>());
    ctx.graphics(|g| {
        layers.into_iter().find_map(|id| {
            g.get(id)?.all_entries().find_map(|entry| {
                let egui::Shape::Text(t) = &entry.shape else {
                    return None;
                };
                let pos = t.visual_bounding_rect().center();
                (t.galley.text() == label && entry.clip_rect.contains(pos)).then_some(pos)
            })
        })
    })
}

fn key(key: Key, pressed: bool) -> Event {
    Event::Key {
        key,
        physical_key: Some(key),
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

impl Probe {
    fn log(&self, line: &str) {
        let mut out = fs::OpenOptions::new()
            .append(true)
            .open(self.path.join("run.log"))
            .unwrap();
        writeln!(out, "{line}").unwrap();
    }
    fn step(&mut self) {
        self.stage += 1;
        self.stable = 0;
        self.frames = 0;
    }
    fn key(&mut self, hud: &mut Hud, k: Key) {
        hud.injected.push(key(k, true));
        self.release = Some(key(k, false));
        self.step();
    }
    fn click(&mut self, hud: &mut Hud, label: &str) {
        let pos = text(&hud.ctx, label)
            .unwrap_or_else(|| panic!("missing visible control {label} at {}", self.stage));
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.log(&format!("pointer: {label} at {pos:?}"));
        hud.injected.push(Event::PointerMoved(pos));
        self.press = Some(button(true));
        self.release = Some(button(false));
        self.step();
    }
    fn approach(&mut self, game: &mut Game, hud: &mut Hud, area: u32, pos: glam::Vec3, yaw: f32) {
        // Only relocate the start of each route. Movement, collisions,
        // stepping and the transitions in/out of water are normal gameplay.
        let mut copy = game.world().clone();
        copy.player.area = area;
        copy.player.pos = game.atlas().maps[&area].ground(pos);
        copy.player.yaw = yaw;
        copy.player.activity = Activity::Idle;
        let file = Path::new("route.json");
        store::save(file, &copy).unwrap();
        game.open_world(file);
        assert_eq!(game.world().player.area, area);
        self.key(hud, Key::Home);
    }

    fn capture(&self, commands: &mut Commands, name: &str) {
        commands
            .spawn(Screenshot::primary_window())
            .observe(save_to_disk(self.path.join(format!("{name}.png"))));
    }
}

fn advance(
    mut commands: Commands,
    mut probe: ResMut<Probe>,
    mut game: NonSendMut<Game>,
    mut hud: ResMut<Hud>,
    pending: Query<(), With<Screenshot>>,
    meshes: Query<(&Mesh3d, &Visibility, Option<&SkinnedMesh>)>,
    materials: Res<Assets<StandardMaterial>>,
    mut exit: MessageWriter<AppExit>,
) {
    let p = &mut *probe;
    p.frames += 1;
    if let Some(event) = p.press.take().or_else(|| p.release.take()) {
        hud.injected.push(event);
    }
    let page = game.current_page();
    let w = game.world();
    let player = &w.player;
    if p.frames > 420 {
        panic!(
            "window did not settle at {}: {:?} / area {}",
            p.stage, page, player.area
        );
    }
    if p.ready {
        p.stable += 1;
    } else {
        p.stable = 0;
    }
    let wait = match p.stage {
        0 | 1 | 4 | 16 | 19 | 20 | 22 => 15,
        8 => 9,
        9 => 16,
        36 => 3,
        39 => 43,
        _ => 5,
    };
    if p.stable < wait || !pending.is_empty() {
        return;
    }
    if (p.stage == 41 && player.pos.x < -20.) || (p.stage == 43 && player.pos.x > -79.) {
        return;
    }
    let count = meshes
        .iter()
        .filter(|(_, vis, _)| **vis != Visibility::Hidden)
        .count();
    let skin = meshes
        .iter()
        .filter(|(_, vis, rig)| **vis != Visibility::Hidden && rig.is_some())
        .count();
    let maps = materials
        .iter()
        .filter(|(_, m)| m.normal_map_texture.is_some() && m.metallic_roughness_texture.is_some())
        .count();
    p.log(&format!(
        "{}: {:?}, area {}, {}, visible {}, skinned {}, PBR {}, pos {:.2?}",
        p.stage,
        page,
        player.area,
        w.clock(),
        count,
        skin,
        maps,
        player.pos
    ));
    match p.stage {
        0 => {
            assert_eq!(page, Page::Start);
            assert!(!store::path(0).exists());
            p.capture(&mut commands, "01-title");
            p.click(&mut hud, "新建世界");
        }
        1 => {
            assert_eq!(page, Page::Play);
            assert_eq!(player.area, 4);
            assert_eq!(w.residents[0].look.model, "sample_004");
            assert!(skin > 0 && maps > 0 && count > skin);
            p.saved = player.pos;
            p.initial_meshes = count;
            p.capture(&mut commands, "02-living");
            p.key(&mut hud, Key::F5);
        }
        2 => {
            assert!(store::path(1).is_file());
            p.key(&mut hud, Key::F2);
        }
        3 => {
            assert_eq!(page, Page::Studio);
            p.key(&mut hud, Key::V);
        }
        4 => {
            assert_eq!(page, Page::Studio);
            assert!(skin > 0);
            p.capture(&mut commands, "03-studio");
            p.key(&mut hud, Key::Escape);
        }
        5 => {
            assert_eq!(page, Page::Play);
            p.key(&mut hud, Key::G);
        }
        6 => {
            assert_eq!(page, Page::Talk);
            p.capture(&mut commands, "04-talk");
            p.click(&mut hud, "聊天");
        }
        7 => {
            assert_eq!(page, Page::Play);
            assert!(!w.residents[0].memory.is_empty());
            p.key(&mut hud, Key::C);
        }
        8 => {
            assert!(player.air_height() > 3.);
            p.capture(&mut commands, "05-jump");
            p.step();
        }
        9 => {
            assert!(player.jump_phase().is_none());
            hud.injected.push(key(Key::A, true));
            p.step();
        }
        10 => {
            assert!(
                player.pos.distance(p.saved) > 0.15,
                "movement had no effect"
            );
            hud.injected.push(key(Key::A, false));
            p.paused = w.minutes;
            p.key(&mut hud, Key::P);
        }
        11 => {
            assert_eq!(w.minutes, p.paused);
            p.key(&mut hud, Key::P);
        }
        12 => {
            assert!(w.minutes > p.paused);
            p.key(&mut hud, Key::F9);
        }
        13 => {
            assert!(player.pos.distance(p.saved) < 0.01 && w.residents[0].memory.is_empty());
            p.key(&mut hud, Key::F7);
        }
        14 => {
            assert!(game.in_theater() && skin > 0);
            p.key(&mut hud, Key::F7);
        }
        15 => {
            assert!(!game.in_theater());
            p.key(&mut hud, Key::Tab);
        }
        16 => {
            assert_eq!(page, Page::Map);
            p.capture(&mut commands, "06-map");
            p.click(&mut hud, "樱花街道");
        }
        17 => {
            assert_eq!(player.area, 0);
            assert_eq!(page, Page::Play);
            p.key(&mut hud, Key::F4);
        }
        18 => {
            assert!(count > 0);
            p.step();
        }
        19 => {
            let ahead = rgsn3::nav::forward(player.yaw);
            let nav = &game.atlas().maps[&player.area];
            assert!(
                nav.ray(player.pos + glam::Vec3::Y * 5., ahead * 50.) >= 1.,
                "street entry faces a barrier"
            );
            p.capture(&mut commands, "07-avenue");
            let mut copy = w.clone();
            copy.minutes = 21. * 60.;
            let path = Path::new("dusk.json");
            store::save(path, &copy).unwrap();
            game.open_world(path);
            p.step();
        }
        20 => {
            assert!(w.hour() > 20. && player.area == 0);
            p.capture(&mut commands, "08-night");
            game.travel(4);
            p.step();
        }
        21 => {
            assert_eq!(player.area, 4);
            p.key(&mut hud, Key::F9);
        }
        22 => {
            assert!(
                w.hour() < 12. && count == p.initial_meshes,
                "room did not restore"
            );
            let mut copy = w.clone();
            copy.player.pos = game.atlas().maps[&4]
                .anchors
                .iter()
                .find(|a| a.kind == Kind::Door(1))
                .unwrap()
                .pos;
            let path = Path::new("door.json");
            store::save(path, &copy).unwrap();
            game.open_world(path);
            p.key(&mut hud, Key::F);
        }
        23 => {
            assert_eq!(player.area, 1);
            assert!(!matches!(player.activity, Activity::Rest));
            let camera = game.frame().camera.unwrap();
            assert!(
                camera.eye.distance(camera.focus) > 13.,
                "arrival camera trapped by door"
            );
            p.key(&mut hud, Key::F12);
        }
        24 => {
            assert!(
                fs::read_dir("captures")
                    .unwrap()
                    .flatten()
                    .any(|e| e.metadata().is_ok_and(|m| m.len() > 1500))
            );
            assert!(!Path::new("userdata").exists());
            let mut legacy = w.clone();
            legacy.name = "来自生活版".into();
            let source = Path::new("userdata/world-1.json");
            store::save(source, &legacy).unwrap();
            p.original = fs::read(source).unwrap();
            p.key(&mut hud, Key::F6);
        }
        25 => {
            assert_eq!(page, Page::Files);
            p.click(&mut hud, "从生活版导入  ·  只读，不覆盖原存档");
        }
        26 => {
            if text(&hud.ctx, "载入副本    手动档 01").is_none() {
                return;
            }
            p.click(&mut hud, "载入副本    手动档 01");
        }
        27 => {
            assert_eq!(page, Page::Play);
            assert_eq!(w.name, "来自生活版");
            p.key(&mut hud, Key::F5);
        }
        28 => {
            assert_eq!(fs::read("userdata/world-1.json").unwrap(), p.original);
            assert_eq!(
                store::load::<rgsn3::world::World>(&store::path(1))
                    .unwrap()
                    .name,
                w.name
            );
            p.key(&mut hud, Key::Escape);
        }
        29 => {
            assert_eq!(page, Page::Menu);
            p.click(&mut hud, "游戏设置");
        }
        30 => {
            assert_eq!(page, Page::Settings);
            p.click(&mut hud, "流畅");
        }
        31 => {
            assert_eq!(game.graphics().0, 0.5);
            p.click(&mut hud, "精致");
        }
        32 => {
            assert_eq!(game.graphics().0, 1.5);
            p.key(&mut hud, Key::Escape);
        }
        33 => {
            assert_eq!(page, Page::Play);
            // Map 8 has a low table which an eye-height ray would miss.
            p.approach(
                &mut game,
                &mut hud,
                8,
                glam::Vec3::Z * 6.,
                std::f32::consts::PI,
            );
        }
        34 | 38 | 40 => {
            hud.injected.extend([key(Key::E, true), key(Key::W, true)]);
            p.step();
        }
        35 => {
            assert!(
                (player.pos.z - 2.05).abs() < 0.05,
                "table collision: {:?}",
                player.pos
            );
            p.saved = player.pos;
            hud.injected.push(key(Key::A, true));
            p.step();
        }
        36 => {
            assert!(
                player.pos.x > p.saved.x + 2. && (player.pos.z - p.saved.z).abs() < 0.08,
                "blocked instead of sliding along the table: {:?}",
                player.pos
            );
            hud.injected.extend([
                key(Key::A, false),
                key(Key::W, false),
                key(Key::E, false),
                key(Key::S, true),
            ]);
            p.step();
        }
        37 => {
            assert!(
                player.pos.z > p.saved.z + 3.,
                "could not leave the obstacle"
            );
            hud.injected.push(key(Key::S, false));
            p.approach(
                &mut game,
                &mut hud,
                1,
                glam::Vec3::new(-18., 2., -25.),
                -std::f32::consts::FRAC_PI_2,
            );
        }
        39 => {
            assert!(
                player.pos.x < -85. && (player.pos.y - 35.63).abs() < 0.15,
                "stair and ramp ascent: {:?}",
                player.pos
            );
            hud.injected
                .extend([key(Key::W, false), key(Key::E, false)]);
            p.approach(
                &mut game,
                &mut hud,
                76,
                glam::Vec3::new(-80., 0., 15.),
                std::f32::consts::FRAC_PI_2,
            );
        }
        41 => {
            assert_eq!(player.activity, Activity::Swim);
            assert!(player.pos.y < -10.);
            hud.injected
                .extend([key(Key::W, false), key(Key::E, false)]);
            p.key(&mut hud, Key::C);
        }
        42 => {
            assert_eq!(player.activity, Activity::Swim);
            assert_eq!(player.air_height(), 0.);
            p.capture(&mut commands, "09-pool");
            hud.injected.push(key(Key::S, true));
            p.step();
        }
        43 => {
            assert_ne!(player.activity, Activity::Swim);
            assert!(player.pos.y > -1., "could not climb out of the pool");
            hud.injected.push(key(Key::S, false));
            p.key(&mut hud, Key::F9);
        }
        44 => {
            assert_eq!(player.area, 1);
            assert_eq!(w.name, "来自生活版");
            assert_eq!(fs::read("userdata/world-1.json").unwrap(), p.original);
            p.log("PASS: title, controls, PBR, rig, studio, chat, jump, movement, pause, save/load, motion browser, travel, night, door, photo, read-only import, lighting presets, table stop/slide/release, stairs, pool entry/swim/exit");
            exit.write(AppExit::Success);
            p.step();
        }
        _ => {}
    }
}

#[derive(Resource, Default)]
struct Itinerary {
    maps: Vec<u32>,
    next: usize,
    current: Option<u32>,
}

// Unlike the prop gallery, this path loads every map from the live catalogue,
// with the same material conversion, character, collision and camera as Tab.
fn visit(
    mut commands: Commands,
    mut probe: ResMut<Probe>,
    mut tour: ResMut<Itinerary>,
    mut game: NonSendMut<Game>,
    mut hud: ResMut<Hud>,
    pending: Query<(), With<Screenshot>>,
    mut exit: MessageWriter<AppExit>,
) {
    hud.show = false;
    if !pending.is_empty() {
        return;
    }
    if tour.maps.is_empty() {
        tour.maps.extend(game.atlas().maps.keys().copied());
        hud.injected.push(key(Key::P, true));
    } else if tour.next == 1 && probe.frames == 0 {
        hud.injected.push(key(Key::P, false));
    }
    if let Some(area) = tour.current {
        probe.frames += 1;
        assert!(probe.frames <= 600, "area {area} failed to render");
        if !probe.ready {
            probe.stable = 0;
            return;
        }
        probe.stable += 1;
        if probe.stable < 10 {
            return;
        }
        assert_eq!(
            game.current_page(),
            Page::Play,
            "area {area} failed to draw"
        );
        let w = game.world();
        assert_eq!(w.player.area, area);
        let nav = &game.atlas().maps[&area];
        let frame = game.frame();
        let camera = frame.camera.unwrap();
        let meshes = frame
            .objects
            .values()
            .filter(|o| o.visible)
            .flat_map(|o| &o.draws)
            .filter(|d| d.visible)
            .count();
        assert!(camera.eye.is_finite() && meshes > 0);
        assert!(
            nav.floor(w.player.pos).is_some(),
            "area {area}: no floor at spawn"
        );
        assert!(
            camera.eye.distance(camera.focus) > 12.,
            "area {area}: entry camera trapped at {:?}",
            camera.eye
        );
        probe.log(&format!(
            "area {area:03} {}: meshes {meshes} / camera {:.1} / floor {:?}",
            game.area_title(),
            camera.eye.distance(camera.focus),
            nav.floor(w.player.pos)
        ));
        let path = probe.path.join(format!("map-{area:03}.png"));
        commands.spawn(Screenshot::primary_window()).observe(
            move |shot: On<bevy::render::view::screenshot::ScreenshotCaptured>| {
                let img = shot.image.clone().try_into_dynamic().unwrap().into_rgb8();
                let preview =
                    image::imageops::resize(&img, 480, 300, image::imageops::FilterType::Triangle);
                preview.save(&path).unwrap();
                // Non-empty draw lists can still produce a solid wall or a
                // clear frame. Measure contrast in the actual GPU readback.
                let (mut sum, mut squares) = (0u64, 0u64);
                for pixel in preview.pixels() {
                    let [r, g, b] = pixel.0.map(u64::from);
                    let luma = (r + 2 * g + b) / 4;
                    sum += luma;
                    squares += luma * luma;
                }
                let n = u64::from(preview.width() * preview.height());
                assert!(
                    squares * n > sum * sum + 64 * n * n,
                    "area {area}: obscured frame"
                );
            },
        );
        tour.current = None;
        return;
    }
    if let Some(&area) = tour.maps.get(tour.next) {
        game.travel(area);
        tour.current = Some(area);
        tour.next += 1;
        probe.frames = 0;
        probe.stable = 0;
    } else {
        probe.log(&format!("PASS: {} maps", tour.next));
        exit.write(AppExit::Success);
    }
}
