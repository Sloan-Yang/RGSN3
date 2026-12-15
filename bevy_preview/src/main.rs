#![cfg_attr(windows, windows_subsystem = "windows")]

mod acceptance;
mod camera;
mod capture;
mod environment;
mod lighting;
mod models;
mod overlay;
mod physics;
mod resident;
mod runtime;
mod surfaces;

use bevy::{
    asset::{LoadState, RecursiveDependencyLoadState},
    gltf::{GltfMaterialName, GltfMeshName},
    light::TransmittedShadowReceiver,
    prelude::*,
    render::{ExtractSchedule, RenderApp},
    window::{PresentMode, WindowResolution},
    world_serialization::WorldInstanceReady,
};
use camera::Director;
use std::env;

#[derive(Component, PartialEq, Eq, Clone, Copy, Debug)]
enum Set {
    Room,
    Avenue,
    Resident,
}

#[derive(Component)]
struct Ready;

#[derive(Resource)]
struct Loading([(Set, Handle<Gltf>); 3]);

fn main() -> AppExit {
    let args: Vec<_> = env::args().collect();
    if !args.iter().any(|a| a == "--gallery" || a == "--capture") {
        return runtime::run(&args).unwrap_or_else(|err| {
            runtime::report(
                &err.to_string(),
                args.iter().any(|s| s == "--smoke" || s == "--tour"),
            );
            AppExit::error()
        });
    }
    let exe = env::current_exe().expect("Failed to resolve the program directory");
    let path = exe.with_file_name("rgsn3_bevy_assets");
    if let Some(missing) = [
        "room.glb",
        "avenue.glb",
        "sample_004.glb",
        "room-specular.rgba16f",
        "room-diffuse.rgba16f",
    ]
    .into_iter()
    .find(|file| !path.join(file).is_file())
    {
        runtime::report(
            &format!(
                "展示厅缺少 {missing}，请先运行 bevy_preview\\build.cmd。正常游戏不需要这些文件。"
            ),
            args.iter().any(|a| a == "--capture"),
        );
        return AppExit::error();
    }
    let session = capture::Session::from_args();
    let resolution = if session.is_some() {
        (1920, 1080)
    } else {
        (1440, 810)
    };
    let mut app = App::new();
    app.add_plugins(
        DefaultPlugins
            .set(AssetPlugin {
                file_path: path.to_string_lossy().into_owned(),
                ..default()
            })
            .set(WindowPlugin {
                primary_window: Some(Window {
                    title: "RGSN3   /   春日  ·  正在加载…".into(),
                    resolution: WindowResolution::new(resolution.0, resolution.1)
                        .with_scale_factor_override(1.),
                    present_mode: if session.is_some() {
                        PresentMode::AutoNoVsync
                    } else {
                        PresentMode::AutoVsync
                    },
                    ..default()
                }),
                ..default()
            }),
    )
    .insert_resource(bevy::light::DirectionalLightShadowMap { size: 2048 })
    .init_resource::<Director>()
    .add_systems(Startup, (load, camera::spawn, lighting::setup))
    .add_systems(
        Update,
        (
            spawn_worlds.run_if(resource_exists::<Loading>),
            (
                camera::input,
                switch_set,
                lighting::relight,
                camera::place,
                resident::perform,
                lighting::drift,
            )
                .chain()
                .run_if(all_ready),
        ),
    );
    if let Some(session) = session {
        app.insert_resource(session)
            .add_systems(Last, capture::advance.run_if(all_ready));
        app.sub_app_mut(RenderApp)
            .add_systems(ExtractSchedule, capture::pipeline_state);
    }
    app.run()
}

fn load(mut commands: Commands, server: Res<AssetServer>) {
    commands.insert_resource(Loading([
        (Set::Room, server.load("room.glb")),
        (Set::Avenue, server.load("avenue.glb")),
        (Set::Resident, server.load("sample_004.glb")),
    ]));
}

fn all_ready(worlds: Query<(), (With<Set>, With<Ready>)>) -> bool {
    worlds.iter().count() == 3
}

fn spawn_worlds(
    mut commands: Commands,
    pending: Res<Loading>,
    server: Res<AssetServer>,
    gltfs: Res<Assets<Gltf>>,
    mut graphs: ResMut<Assets<AnimationGraph>>,
    mut title: Single<&mut Window>,
    mut exit: MessageWriter<AppExit>,
) {
    let mut complete = true;
    for (set, handle) in &pending.0 {
        let failure = match server.load_state(handle.id()) {
            LoadState::Failed(err) => Some(err),
            LoadState::Loaded => match server.recursive_dependency_load_state(handle.id()) {
                RecursiveDependencyLoadState::Failed(err) => Some(err),
                _ => None,
            },
            _ => None,
        };
        if let Some(err) = failure {
            title.title = format!("RGSN3 / {set:?} 资源加载失败：{err}");
            error!("{}", title.title);
            exit.write(AppExit::error());
            return;
        }
        complete &= server.is_loaded_with_dependencies(handle.id());
    }
    if !complete {
        return;
    }
    for (set, handle) in &pending.0 {
        let gltf = gltfs.get(handle).unwrap();
        if *set == Set::Resident {
            commands.insert_resource(resident::Clips::new(gltf, &mut graphs));
        }
        commands
            .spawn((
                *set,
                WorldAssetRoot(gltf.scenes[0].clone()),
                Visibility::Hidden,
            ))
            .observe(prepare);
    }
    commands.remove_resource::<Loading>();
}

#[derive(Component)]
struct Crown(bool);

fn prepare(
    event: On<WorldInstanceReady>,
    mut commands: Commands,
    sets: Query<&Set>,
    children: Query<&Children>,
    names: Query<&Name>,
    geometry: Query<(
        &MeshMaterial3d<StandardMaterial>,
        &GltfMaterialName,
        Option<&GltfMeshName>,
        &ChildOf,
    )>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let set = *sets.get(event.entity).unwrap();
    let mut count = 0;
    for entity in children.iter_descendants(event.entity) {
        let Ok((id, name, mesh, parent)) = geometry.get(entity) else {
            continue;
        };
        count += 1;
        let mut mat = materials.get_mut(id.id()).unwrap();
        let mut item = commands.entity(entity);
        match set {
            Set::Avenue => {
                let lod = [
                    names.get(parent.parent()).ok().map(Name::as_str),
                    mesh.map(|m| m.0.as_str()),
                ]
                .into_iter()
                .flatten()
                .find(|n| n.starts_with("LOD0_") || n.starts_with("LOD1_"));
                if let Some(lod) = lod {
                    let near = lod.starts_with("LOD0_");
                    let blend = 14.0..18.0;
                    let (start_margin, end_margin) = if near {
                        (0.0..0.0, blend)
                    } else {
                        (blend, 135.0..145.0)
                    };
                    item.insert((
                        Crown(near),
                        bevy::camera::visibility::VisibilityRange {
                            start_margin,
                            end_margin,
                            use_aabb: false,
                        },
                    ));
                }
                if name.starts_with("Leaf") || name.starts_with("Petal") {
                    mat.double_sided = true;
                    mat.cull_mode = None;
                    mat.diffuse_transmission = if name.starts_with("Leaf") { 0.31 } else { 0.41 };
                    item.insert(TransmittedShadowReceiver);
                }
            }
            Set::Resident => resident::material(&name.0, &mut mat, &mut item),
            Set::Room => {
                if matches!(name.0.as_str(), "New foliage" | "Yoshino") {
                    mat.diffuse_transmission = 0.29;
                    mat.double_sided = true;
                    mat.cull_mode = None;
                    item.insert(TransmittedShadowReceiver);
                }
            }
        }
    }
    info!("{set:?} / {count} material primitives");
    commands.entity(event.entity).insert(Ready);
}

fn switch_set(
    d: Res<Director>,
    mut roots: Query<(&Set, &mut Visibility)>,
    mut window: Single<&mut Window>,
) {
    for (set, mut vis) in &mut roots {
        let active = match set {
            Set::Room => d.shot.indoors(),
            Set::Avenue => !d.shot.indoors(),
            Set::Resident => d.show_character,
        };
        vis.set_if_neq(if active {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
    }
    if d.cut {
        window.title = format!(
            "RGSN3 / 春日  ·  {}    |    1 客厅   2 樱花街   3 人像   4 跟拍   5 茶桌   6 窗边   7 樱树   8 街角   ·   F 表情   H 人物   空格 暂停   拖动 / WASD 漫游   R 复位",
            d.shot.label()
        );
    }
}
