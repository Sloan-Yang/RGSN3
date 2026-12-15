use super::resident::Expression;
use bevy::{
    anti_alias::taa::TemporalAntiAliasing,
    camera::{Exposure, Hdr},
    core_pipeline::tonemapping::Tonemapping,
    input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll},
    light::{AtmosphereEnvironmentMapLight, ShadowFilteringMethod},
    pbr::{
        AtmosphereSettings, ContactShadows, ScreenSpaceAmbientOcclusion,
        ScreenSpaceAmbientOcclusionQualityLevel,
    },
    post_process::{
        bloom::Bloom,
        dof::{DepthOfField, DepthOfFieldMode},
    },
    prelude::*,
    render::view::{ColorGrading, ColorGradingGlobal, ColorGradingSection},
};

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Shot {
    #[default]
    Room,
    Avenue,
    Portrait,
    Walk,
    Lounge,
    Window,
    Blossom,
    Corner,
}

impl Shot {
    pub fn indoors(self) -> bool {
        matches!(self, Self::Room | Self::Lounge | Self::Window)
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Room => "午后客厅",
            Self::Avenue => "樱花街道",
            Self::Portrait => "花荫 / sample_004",
            Self::Walk => "散步",
            Self::Lounge => "茶桌",
            Self::Window => "窗边 / sample_004",
            Self::Blossom => "染井吉野",
            Self::Corner => "街角",
        }
    }
}

#[derive(Resource)]
pub(super) struct Director {
    pub shot: Shot,
    pub face: Expression,
    pub cut: bool,
    pub show_character: bool,
    pub offset: Vec3,
    pub pan: Vec2,
    pub turn: f32,
    pub clock: f32,
    pub still: Option<f32>,
}

impl Default for Director {
    fn default() -> Self {
        Self {
            shot: Shot::Room,
            face: Expression::Natural,
            cut: true,
            show_character: true,
            offset: Vec3::ZERO,
            pan: Vec2::ZERO,
            turn: 0.,
            clock: 0.,
            still: None,
        }
    }
}

impl Director {
    pub fn track(&self) -> f32 {
        (self.clock * 0.95) % 13.0 - 10.0
    }

    pub fn select(&mut self, shot: Shot, face: Expression, still: Option<f32>) {
        self.shot = shot;
        self.turn = 0.;
        self.face = face;
        self.clock = still.unwrap_or(0.);
        self.still = still;
        self.cut = true;
        self.show_character = !matches!(shot, Shot::Blossom | Shot::Corner | Shot::Lounge);
        self.offset = Vec3::ZERO;
        self.pan = Vec2::ZERO;
    }
}

pub(super) fn spawn(mut commands: Commands) {
    commands.spawn((
        Camera3d::default(),
        Hdr,
        Msaa::Off,
        Exposure { ev100: 11.9 },
        Tonemapping::TonyMcMapface,
        ColorGrading::with_identical_sections(
            ColorGradingGlobal {
                post_saturation: 1.01,
                ..default()
            },
            ColorGradingSection {
                contrast: 1.016,
                gamma: 1.044,
                ..default()
            },
        ),
        TemporalAntiAliasing::default(),
        ShadowFilteringMethod::Temporal,
        ContactShadows::default(),
        ScreenSpaceAmbientOcclusion {
            quality_level: ScreenSpaceAmbientOcclusionQualityLevel::High,
            radius: 0.28,
            constant_object_thickness: 0.11,
        },
        Bloom {
            intensity: 0.038,
            ..Bloom::NATURAL
        },
        AtmosphereSettings::default(),
        AtmosphereEnvironmentMapLight::default(),
        Transform::from_xyz(2.1, 1.52, 4.25).looking_at(Vec3::Y, Vec3::Y),
    ));
}

fn axis(keys: &ButtonInput<KeyCode>, positive: KeyCode, negative: KeyCode) -> f32 {
    (keys.pressed(positive) as i8 - keys.pressed(negative) as i8) as f32
}

pub(super) fn input(
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    drag: Res<AccumulatedMouseMotion>,
    scroll: Res<AccumulatedMouseScroll>,
    mut d: ResMut<Director>,
    mut time: ResMut<Time<Virtual>>,
    real: Res<Time<Real>>,
    camera: Single<&Transform, With<Camera3d>>,
    mut exit: MessageWriter<AppExit>,
    session: Option<Res<crate::capture::Session>>,
) {
    use KeyCode::*;
    if keys.just_pressed(Escape) {
        exit.write(AppExit::Success);
    }
    if d.still.is_none() && !d.cut {
        d.clock += time.delta_secs();
    }
    if session.is_some() {
        return;
    }
    for (key, shot) in [
        (Digit1, Shot::Room),
        (Digit2, Shot::Avenue),
        (Digit3, Shot::Portrait),
        (Digit4, Shot::Walk),
        (Digit5, Shot::Lounge),
        (Digit6, Shot::Window),
        (Digit7, Shot::Blossom),
        (Digit8, Shot::Corner),
        (KeyR, d.shot),
    ] {
        if keys.just_pressed(key) {
            d.select(shot, Expression::Natural, None);
        }
    }
    if keys.just_pressed(Space) {
        if time.is_paused() {
            time.unpause()
        } else {
            time.pause()
        }
    }
    if keys.just_pressed(KeyF) {
        d.face = d.face.next();
    }
    if keys.just_pressed(KeyH) {
        d.show_character = !d.show_character;
    }
    let dt = real.delta_secs().min(0.1);
    d.turn += axis(&keys, ArrowRight, ArrowLeft) * dt * 1.5;
    if mouse.pressed(MouseButton::Left) || mouse.pressed(MouseButton::Right) {
        d.pan -= drag.delta * 0.002;
        d.pan.y = d.pan.y.clamp(-1.39, 1.39);
    }
    let speed = if keys.pressed(ShiftLeft) {
        4.6
    } else if matches!(d.shot, Shot::Window | Shot::Portrait) {
        0.5
    } else {
        1.65
    };
    d.offset += (camera.right() * axis(&keys, KeyD, KeyA)
        + camera.forward() * axis(&keys, KeyW, KeyS)
        + Vec3::Y * axis(&keys, KeyE, KeyQ))
        * dt
        * speed
        + camera.forward() * scroll.delta.y * speed * 0.1;
}

pub(super) fn place(
    mut commands: Commands,
    d: Res<Director>,
    camera: Single<
        (
            Entity,
            &mut Transform,
            &mut Projection,
            &mut TemporalAntiAliasing,
            Option<&mut DepthOfField>,
        ),
        With<Camera3d>,
    >,
) {
    let (id, mut pose, mut lens, mut taa, dof) = camera.into_inner();
    // Bevy looks down -Z. The director's board uses horizontal FOV at 16:9.
    let (eye, aim, wide, aperture): (Vec3, Vec3, f32, f32) = match d.shot {
        Shot::Room => (
            Vec3::new(1.49, 1.53, 4.38),
            Vec3::new(-0.802, 1.214, -1.),
            68.,
            0.,
        ),
        Shot::Lounge => (
            Vec3::new(-1.195, 1.155, 3.46),
            Vec3::new(-2.295, 0.758, 0.32),
            72.,
            2.6,
        ),
        Shot::Avenue => (
            Vec3::new(0.31, 1.48, 5.17),
            Vec3::new(-0.156, 1.78, -5.),
            67.,
            0.,
        ),
        Shot::Portrait => (
            Vec3::new(-0.64, 1.432, 3.416),
            Vec3::new(-0.042, 1.536, 2.22),
            34.7,
            3.45,
        ),
        Shot::Walk => (
            Vec3::new(-0.835, 1.06, d.track() + 4.14),
            Vec3::new(0.13, 0.90, d.track()),
            55.,
            2.,
        ),
        Shot::Window => (
            Vec3::new(1.84, 1.573, 1.08),
            Vec3::new(0.63, 1.492, 0.56),
            42.,
            3.6,
        ),
        Shot::Blossom => (
            Vec3::new(-1.35, 1.34, 1.55),
            Vec3::new(2.31, 2.76, -2.40),
            71.,
            0.,
        ),
        Shot::Corner => (
            Vec3::new(1.03, 1.55, -4.46),
            Vec3::new(-0.82, 2.11, -15.),
            68.,
            0.,
        ),
    };
    *pose = Transform::from_translation(eye).looking_at(aim, Vec3::Y);
    pose.translation += d.offset;
    pose.rotation = Quat::from_rotation_y(d.pan.x) * pose.rotation * Quat::from_rotation_x(d.pan.y);
    let focus = (aim - pose.translation).dot(*pose.forward()).max(0.25);
    if d.cut {
        taa.reset = true;
        *lens = Projection::Perspective(PerspectiveProjection {
            fov: 2. * ((wide.to_radians() * 0.5).tan() * 9. / 16.).atan(),
            near: 0.045,
            far: 250.,
            ..default()
        });
        if aperture > 0. {
            commands.entity(id).insert(DepthOfField {
                mode: DepthOfFieldMode::Bokeh,
                focal_distance: focus,
                aperture_f_stops: aperture,
                max_circle_of_confusion_diameter: 36.,
                max_depth: 30.,
                ..default()
            });
        } else {
            commands.entity(id).remove::<DepthOfField>();
        }
    } else if let Some(mut dof) = dof {
        dof.focal_distance = focus;
    }
}
