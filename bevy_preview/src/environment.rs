use crate::models::meters;
use bevy::{
    anti_alias::taa::TemporalAntiAliasing,
    camera::{Exposure, Hdr},
    core_pipeline::tonemapping::Tonemapping,
    light::{
        Atmosphere, AtmosphereEnvironmentMapLight, CascadeShadowConfigBuilder,
        DirectionalLightShadowMap, ShadowFilteringMethod, SunDisk, atmosphere::ScatteringMedium,
    },
    pbr::{
        AtmosphereSettings, ContactShadows, DistanceFog, FogFalloff, ScreenSpaceAmbientOcclusion,
        ScreenSpaceAmbientOcclusionQualityLevel as Quality,
    },
    post_process::bloom::Bloom,
    prelude::*,
};
use rgsn3::app::Game;
use std::f32::consts::PI;

#[derive(Component)]
pub(crate) struct Fixture(usize);

pub(crate) fn setup(mut commands: Commands, mut media: ResMut<Assets<ScatteringMedium>>) {
    commands.spawn((
        Camera3d::default(),
        Hdr,
        Msaa::Off,
        Tonemapping::TonyMcMapface,
        Exposure { ev100: 9.6 },
        TemporalAntiAliasing::default(),
        ShadowFilteringMethod::Temporal,
        DistanceFog::default(),
        Bloom {
            intensity: 0.024,
            ..Bloom::NATURAL
        },
    ));
    commands.spawn(Atmosphere::earth(
        media.add(ScatteringMedium::earth(256, 256)),
    ));
    commands.spawn((
        DirectionalLight {
            shadow_maps_enabled: true,
            contact_shadows_enabled: true,
            soft_shadow_size: Some(0.021),
            shadow_depth_bias: 0.01,
            shadow_normal_bias: 0.92,
            ..default()
        },
        SunDisk::EARTH,
        CascadeShadowConfigBuilder {
            first_cascade_far_bound: 3.8,
            maximum_distance: 48.,
            ..default()
        }
        .build(),
    ));
    for i in 0..4 {
        commands.spawn((
            Fixture(i),
            PointLight {
                intensity: 0.,
                radius: 0.19,
                range: 10.,
                ..default()
            },
        ));
    }
}

#[derive(Default)]
pub(crate) struct ViewState {
    room: Option<(u32, bool)>,
    quality: u8,
    last_eye: Vec3,
    last_direction: Vec3,
}

pub(crate) fn day_level(hour: f32) -> u8 {
    (((hour - 6.) * (PI / 12.)).sin() * 2.8 + 0.27)
        .clamp(0., 1.)
        .mul_add(64., 0.5) as u8
}

// The authored XL vectors and visible meshes are in the same coordinate system.
// Compute light and exposure from simulation time, including sleep and pauses.
pub(crate) fn illuminate(
    mut commands: Commands,
    game: NonSend<Game>,
    mut state: Local<ViewState>,
    camera: Single<
        (
            Entity,
            &mut Transform,
            &mut Projection,
            &mut Exposure,
            &mut DistanceFog,
            &mut TemporalAntiAliasing,
            &mut Bloom,
        ),
        With<Camera3d>,
    >,
    sun: Single<(&mut DirectionalLight, &mut Transform), Without<Camera3d>>,
    mut bulbs: Query<
        (&Fixture, &mut PointLight, &mut Transform),
        (Without<Camera3d>, Without<DirectionalLight>),
    >,
    mut ambient: ResMut<GlobalAmbientLight>,
    mut shadows: ResMut<DirectionalLightShadowMap>,
    mut window: Single<&mut Window>,
) {
    let frame = game.frame();
    let Some(view) = frame.camera else {
        return;
    };
    let (entity, mut transform, mut projection, mut exposure, mut fog, mut taa, mut bloom) =
        camera.into_inner();
    let (mut sun, mut sun_pose) = sun.into_inner();
    let (level, particles) = game.graphics();
    let quality = if level < 0.8 {
        1
    } else if level > 1.2 {
        3
    } else {
        2
    };
    let room = (game.world().player.area, view.inside);
    let eye = meters(view.eye);
    let dir = (meters(view.focus) - eye).normalize_or(Vec3::NEG_Z);
    let cut = state.room != Some(room)
        || state.last_eye.distance_squared(eye) > 1.5
        || state.last_direction.dot(dir) < 0.75;
    state.last_eye = eye;
    state.last_direction = dir;
    if cut {
        taa.reset = true;
    }
    *transform = Transform::from_translation(eye).looking_to(dir, Vec3::Y);
    if let Projection::Perspective(p) = &mut *projection {
        p.fov = view.fov.to_radians();
        p.near = 0.012;
        p.far = 800.;
    }
    if state.room != Some(room) {
        window.title = format!(
            "初夏  /  {}   ·   Bevy     |     Tab 地图    G 互动    Esc 菜单",
            game.area_title()
        );
        if view.inside {
            commands
                .entity(entity)
                .remove::<(AtmosphereSettings, AtmosphereEnvironmentMapLight)>();
        } else {
            commands.entity(entity).insert((
                AtmosphereSettings::default(),
                AtmosphereEnvironmentMapLight::default(),
            ));
        }
        state.room = Some(room);
    }
    if state.quality != quality {
        state.quality = quality;
        shadows.size = match quality {
            1 => 1024,
            2 => 2048,
            _ => 4096,
        };
        sun.contact_shadows_enabled = quality > 1;
        sun.soft_shadow_size = (quality > 1).then_some(0.021);
        if quality == 1 {
            commands
                .entity(entity)
                .remove::<(ScreenSpaceAmbientOcclusion, ContactShadows)>();
        } else {
            commands.entity(entity).insert((
                ContactShadows::default(),
                ScreenSpaceAmbientOcclusion {
                    quality_level: if quality == 2 {
                        Quality::Medium
                    } else {
                        Quality::High
                    },
                    radius: 0.31,
                    constant_object_thickness: 0.12,
                },
            ));
        }
    }
    bloom.intensity = if particles {
        0.019 + frame.glare.map_or(0., |g| 0.022 * g.gain * g.spread)
    } else {
        0.
    };
    let phase = (view.hour - 6.) * PI / 12.;
    let daylight = f32::from(day_level(view.hour)) / 64.;
    let warm = (1. - (phase.sin() - 0.16).abs() * 2.6).clamp(0., 1.);
    let indoor = view.inside;
    let key = frame.lights.iter().find(|l| l.directional);
    let mut direction = Vec3::new(-phase.cos(), -phase.sin().abs().max(0.22), 0.43);
    if indoor && let Some(xl) = key {
        let p = meters(xl.direction);
        if p.length_squared() > 1e-7 {
            direction = p.normalize().with_y(-0.68);
        }
    }
    *sun_pose = Transform::IDENTITY.looking_to(direction, Vec3::Y);
    let sunlight = Vec3::new(1., 0.96, 0.86).lerp(Vec3::new(1., 0.67, 0.41), warm);
    let moon = Vec3::new(0.43, 0.59, 1.);
    let rgb = moon.lerp(sunlight, daylight);
    sun.color = Color::srgb(rgb.x, rgb.y, rgb.z);
    sun.illuminance = if indoor {
        1500. + daylight * 6150.
    } else {
        680. + daylight * 84000.
    };
    ambient.brightness = if indoor {
        620. + daylight * 500.
    } else {
        370. + daylight * 2900.
    };
    ambient.color = if indoor {
        Color::srgb(1., 0.954, 0.911)
    } else {
        Color::srgb(0.83, 0.916, 1.)
    };
    exposure.ev100 = if indoor {
        9.25 + daylight * 0.58
    } else {
        9.75 + daylight * 3.27
    };
    let horizon = Vec3::new(0.13, 0.17, 0.32).lerp(Vec3::new(0.76, 0.86, 0.99), daylight);
    fog.color = Color::srgba(horizon.x, horizon.y, horizon.z, 0.66);
    fog.falloff = if indoor {
        FogFalloff::Linear {
            start: 11.,
            end: 64.,
        }
    } else {
        FogFalloff::Linear {
            start: 24.,
            end: 183.,
        }
    };
    for (fixture, mut light, mut pose) in &mut bulbs {
        if let Some(xl) = frame
            .lights
            .iter()
            .filter(|l| !l.directional)
            .nth(fixture.0)
        {
            let strength = xl.color.max_element().max(0.01);
            let rgb = xl.color / strength;
            pose.translation = meters(xl.position);
            light.color = Color::srgb(rgb.x, rgb.y, rgb.z);
            light.intensity = strength.min(2.)
                * if indoor {
                    5400.
                } else {
                    8000. * (1. - 0.76 * daylight)
                };
            light.shadow_maps_enabled = fixture.0 == 0 && quality == 3;
        } else {
            light.intensity = 0.;
            light.shadow_maps_enabled = false;
        }
    }
}
