use crate::{
    acceptance, environment, models,
    overlay::{self, Hud},
    physics::{Motor, MovementPlugin},
};
use bevy::{
    prelude::*,
    render::view::screenshot::{Screenshot, ScreenshotCaptured},
    window::{PresentMode, WindowLevel, WindowResizeConstraints, WindowResolution},
};
use rgsn3::{
    Result as GameResult,
    app::{Game, Page},
    library::{Library, data_root},
};
use std::{
    env, fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[derive(States, Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
enum Phase {
    #[default]
    Title,
    Playing,
    Panel,
    Studio,
    Theater,
    Resting,
}

fn controls(
    hud: Res<Hud>,
    mut game: NonSendMut<Game>,
    time: Res<Time<Virtual>>,
    phase: Res<State<Phase>>,
    mut next: ResMut<NextState<Phase>>,
) {
    game.begin_frame(&hud.ctx, time.delta_secs().min(0.08));
    let mode = if game.in_theater() {
        Phase::Theater
    } else {
        match game.current_page() {
            Page::Start => Phase::Title,
            Page::Studio => Phase::Studio,
            Page::Resting | Page::Sleep => Phase::Resting,
            Page::Play if game.running() => Phase::Playing,
            _ => Phase::Panel,
        }
    };
    if *phase.get() != mode {
        next.set(mode);
    }
}

fn fixed(mut game: NonSendMut<Game>, time: Res<Time<Fixed>>, mut motor: Motor) {
    let player = &game.world().player;
    motor.prepare(player, &game.atlas().maps[&player.area]);
    game.simulate(time.delta_secs(), |p, nav, delta| {
        motor.slide(p, nav, delta)
    });
}

fn present(
    mut hud: ResMut<Hud>,
    mut game: NonSendMut<Game>,
    mut motor: Motor,
    mut commands: Commands,
) {
    let player = &game.world().player;
    motor.prepare(player, &game.atlas().maps[&player.area]);
    game.present(&hud.ctx, |area, focus, eye| motor.eye(area, focus, eye));
    hud.show = !game.take_photo_request();
    if !hud.show {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let file = format!("captures/photo-{now}.png");
        commands.spawn(Screenshot::primary_window()).observe(
            move |photo: On<ScreenshotCaptured>, mut game: NonSendMut<Game>| {
                let saved = (|| -> GameResult<()> {
                    fs::create_dir_all("captures")?;
                    let img = photo.image.clone().try_into_dynamic()?;
                    img.into_rgb8().save(&file)?;
                    Ok(())
                })();
                game.notify(match saved {
                    Ok(()) => format!("已保存到 {file}"),
                    Err(e) => format!("拍照失败：{e}"),
                });
            },
        );
    }
}

fn save_on_exit(mut exit: MessageReader<AppExit>, mut game: NonSendMut<Game>) {
    if exit.read().any(AppExit::is_success) {
        game.shutdown();
    }
}

fn workspace(exe: &Path) -> PathBuf {
    let bin = exe.parent().unwrap();
    let mut base = bin;
    if bin.ends_with("target/release") || bin.ends_with("target/debug") {
        let project = bin.parent().unwrap().parent().unwrap();
        base = if project.ends_with("bevy_preview") {
            project.parent().unwrap()
        } else {
            project
        };
    }
    base.into()
}

pub(crate) fn run(args: &[String]) -> GameResult<AppExit> {
    let exe = env::current_exe()?;
    let tour = args.iter().any(|a| a == "--tour");
    let smoke = tour || args.iter().any(|a| a == "--smoke");
    // A direct launch from Explorer and the launcher use one game directory.
    // Resolve explicit relative paths before leaving the caller's directory.
    let argument = |flag: &str| {
        args.windows(2)
            .find(|a| a[0] == flag)
            .map(|a| std::path::absolute(&a[1]))
            .transpose()
    };
    let supplied = argument("--root")?;
    let selected = argument("--world")?;
    let base = workspace(&exe);
    env::set_current_dir(&base)?;
    let root = supplied.unwrap_or_else(|| data_root(args));
    let lib = Library::open(&std::path::absolute(root)?)?;
    let resources = format!(
        "{} maps, {} characters, {} refined actors, {} refined archives, {} outfits",
        lib.maps.len(),
        lib.characters.len(),
        lib.visuals.len(),
        lib.refined.len(),
        lib.outfits.len()
    );
    let evidence = smoke
        .then(|| acceptance::sandbox(&base, &resources, tour))
        .transpose()?;
    let mut app = App::new();
    let mut window = Window {
        title: "初夏   /   生活手记   ·   Bevy".into(),
        resolution: WindowResolution::new(1440, 900).with_scale_factor_override(1.),
        resize_constraints: WindowResizeConstraints {
            min_width: 900.,
            min_height: 600.,
            ..default()
        },
        present_mode: PresentMode::AutoVsync,
        ..default()
    };
    if smoke {
        window.focused = false;
        window.window_level = WindowLevel::AlwaysOnBottom;
        window.present_mode = PresentMode::AutoNoVsync;
    }
    app.add_plugins(
        DefaultPlugins
            .set(AssetPlugin {
                file_path: exe
                    .with_file_name("rgsn3_bevy_assets")
                    .to_string_lossy()
                    .into_owned(),
                ..default()
            })
            .set(WindowPlugin {
                primary_window: Some(window),
                ..default()
            }),
    )
    .add_plugins((overlay::OverlayPlugin, MovementPlugin))
    .init_state::<Phase>()
    .init_resource::<models::Models>()
    .insert_resource(Time::<Fixed>::from_hz(60.))
    .add_systems(Startup, environment::setup)
    .add_systems(PreUpdate, controls.after(overlay::InputReady))
    .add_systems(FixedUpdate, fixed.run_if(in_state(Phase::Playing)))
    .add_systems(
        Update,
        (present, models::sync, environment::illuminate).chain(),
    )
    .add_systems(Last, save_on_exit);
    // Do not catch up seconds of simulation after compiling pipelines or loading a map.
    app.world_mut()
        .resource_mut::<Time<Virtual>>()
        .set_max_delta(Duration::from_millis(84));
    let mut game = Game::open(&app.world().resource::<Hud>().ctx, lib)?;
    if tour {
        game.start_world();
    } else if !smoke {
        if let Some(path) = selected {
            game.open_world(&path);
        } else if args.iter().any(|arg| arg == "--new-world") {
            game.start_world();
        }
    }
    app.insert_non_send(game);
    if let Some(path) = evidence {
        acceptance::install(&mut app, path, tour);
    }
    info!("RGSN3 / {resources}");
    Ok(app.run())
}

pub(crate) fn report(message: &str, silent: bool) {
    eprintln!("RGSN3 Bevy: {message}");
    let _ = fs::write("bevy-error.log", message);
    #[cfg(windows)]
    if !silent {
        #[link(name = "user32")]
        unsafe extern "system" {
            fn MessageBoxW(hwnd: usize, msg: *const u16, title: *const u16, style: u32) -> i32;
        }
        let text: Vec<u16> = message.encode_utf16().chain([0]).collect();
        let title: Vec<u16> = "初夏 · Bevy  /  无法启动"
            .encode_utf16()
            .chain([0])
            .collect();
        // SAFETY: MessageBoxW is synchronous and both UTF-16 buffers include a terminator.
        unsafe {
            MessageBoxW(0, text.as_ptr(), title.as_ptr(), 0x10);
        }
    }
}
