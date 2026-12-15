use crate::{
    Crown,
    camera::{Director, Shot},
    resident::Expression,
};
use bevy::{
    camera::visibility::VisibleEntityRanges,
    mesh::morph::MorphWeights,
    prelude::*,
    render::{
        MainWorld,
        render_resource::PipelineCache,
        view::screenshot::{Screenshot, save_to_disk},
    },
};
use std::{env, fs, path::PathBuf};

// A frame without a fixed time also exercises the normal animation clock.
const TAKES: &[(Shot, Expression, Option<f32>, &str)] = &[
    (Shot::Room, Expression::Natural, Some(0.55), "01-room"),
    (Shot::Avenue, Expression::Smile, Some(0.6), "02-avenue"),
    (Shot::Portrait, Expression::Smile, Some(0.36), "03-portrait"),
    (Shot::Walk, Expression::Natural, None, "04-walk"),
    (Shot::Lounge, Expression::Natural, Some(0.), "05-lounge"),
    (Shot::Window, Expression::Natural, Some(0.52), "06-window"),
    (Shot::Portrait, Expression::Blink, Some(0.36), "07-blink"),
    (Shot::Portrait, Expression::Speak, Some(0.16), "08-speak"),
    (Shot::Blossom, Expression::Natural, Some(3.5), "09-blossom"),
    (Shot::Corner, Expression::Natural, Some(0.91), "10-corner"),
];

#[derive(Resource)]
pub(super) struct Session {
    path: PathBuf,
    take: usize,
    ready: bool,
    frames: u32,
    elapsed: f32,
}

impl Session {
    pub fn from_args() -> Option<Self> {
        let mut args = env::args_os();
        args.find(|arg| arg == "--capture")?;
        let path = PathBuf::from(args.next().expect("--capture <output directory>"));
        fs::create_dir_all(&path).expect("Cannot create the capture folder");
        Some(Self {
            path,
            take: 0,
            ready: false,
            frames: 0,
            elapsed: 0.,
        })
    }
}

pub(super) fn pipeline_state(mut world: ResMut<MainWorld>, cache: Res<PipelineCache>) {
    world.resource_mut::<Session>().ready = cache.waiting_pipelines().next().is_none();
}

pub(super) fn advance(
    mut commands: Commands,
    mut session: ResMut<Session>,
    mut director: ResMut<Director>,
    real: Res<Time<Real>>,
    screenshots: Query<(), With<Screenshot>>,
    mut exit: MessageWriter<AppExit>,
    camera: Single<Entity, With<Camera3d>>,
    ranges: Res<VisibleEntityRanges>,
    crowns: Query<(Entity, &Crown)>,
    players: Query<&AnimationPlayer>,
    morphs: Query<&MorphWeights>,
    sun: Single<&DirectionalLight>,
) {
    if !screenshots.is_empty() {
        return;
    }
    if session.take == TAKES.len() {
        exit.write(AppExit::Success);
        return;
    }
    let (shot, expression, still, name) = TAKES[session.take];
    if session.frames == 0 {
        director.select(shot, expression, still);
        session.frames = 1;
        session.elapsed = 0.;
        return;
    }
    if !session.ready {
        return;
    }
    session.frames += 1;
    const WARMUP: u32 = 32;
    const SAMPLES: u32 = 48;
    if session.frames > WARMUP {
        session.elapsed += real.delta_secs();
    }
    if session.frames < WARMUP + SAMPLES {
        return;
    }
    let mut lod = [0; 2];
    for (entity, level) in &crowns {
        if ranges.entity_is_in_range_of_view(entity, *camera) {
            lod[usize::from(!level.0)] += 1;
        }
    }
    let animation: Vec<_> = players
        .iter()
        .flat_map(|p| {
            p.playing_animations()
                .map(|(n, a)| (n.index(), a.seek_time()))
        })
        .collect();
    let face = morphs
        .iter()
        .max_by_key(|m| m.weights().len())
        .map(MorphWeights::weights);
    info!(
        "TAKE {name} / {fps:.1} fps / {lux} lux / LOD in range {lod:?} / clip & time {animation:?} / face {face:?}",
        fps = SAMPLES as f32 / session.elapsed,
        lux = sun.illuminance
    );
    let file = session.path.join(format!("{name}.png"));
    commands
        .spawn(Screenshot::primary_window())
        .observe(save_to_disk(file));
    session.take += 1;
    session.frames = 0;
}
