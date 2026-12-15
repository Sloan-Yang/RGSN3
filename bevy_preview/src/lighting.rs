use crate::camera::Director;
use bevy::{
    asset::RenderAssetUsages,
    camera::Exposure,
    image::ImageSampler,
    light::{
        Atmosphere, CascadeShadowConfigBuilder, IrradianceVolume, NotShadowCaster, SunDisk,
        atmosphere::ScatteringMedium,
    },
    mesh::{Indices, PrimitiveTopology},
    pbr::{DistanceFog, FogFalloff},
    prelude::*,
    render::render_resource::{
        Extent3d, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension,
    },
};

#[derive(Component)]
pub(super) struct Interior;
#[derive(Component)]
pub(super) struct Wind;
#[derive(Component)]
pub(super) struct Petal(f32);

fn room_light(images: &mut Assets<Image>, root: &mut ChildSpawnerCommands) {
    let cache = |name: &str| {
        let path = std::env::current_exe().unwrap().with_file_name("rgsn3_bevy_assets").join(name);
        std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
    };
    // Same layout as art/bounce.py: (+X,-X), (+Y,-Y), (+Z,-Z) in the six
    // subvolumes of one half-float 3D texture, plus a cubemap for glossy surfaces.
    let mut diffuse = Image::new(
        Extent3d {
            width: 17,
            height: 14,
            depth_or_array_layers: 63,
        },
        TextureDimension::D3,
        cache("room-diffuse.rgba16f"),
        TextureFormat::Rgba16Float,
        RenderAssetUsages::RENDER_WORLD,
    );
    diffuse.sampler = ImageSampler::linear();
    let mut reflected = Image::new(
        Extent3d {
            width: 128,
            height: 128,
            depth_or_array_layers: 6,
        },
        TextureDimension::D2,
        cache("room-specular.rgba16f"),
        TextureFormat::Rgba16Float,
        RenderAssetUsages::all(),
    );
    reflected.texture_view_descriptor = Some(TextureViewDescriptor {
        dimension: Some(TextureViewDimension::Cube),
        ..default()
    });
    let bounds = Transform::from_xyz(0., 1.525, 0.).with_scale(Vec3::new(8.1, 3.15, 10.1));
    root.spawn((
        bounds,
        IrradianceVolume {
            voxels: images.add(diffuse),
            intensity: 8100.,
            ..default()
        },
    ));
    root.spawn((
        bounds,
        LightProbe::default(),
        GeneratedEnvironmentMapLight {
            environment_map: images.add(reflected),
            intensity: 3400.,
            ..default()
        },
    ));
    for (p, color, intensity, radius, range) in [
        ((-0.65, 1.87, -2.72), (1., 0.81, 0.59), 14100., 0.28, 3.5),
        ((-0.73, 1.88, -5.035), (1., 0.936, 0.85), 55000., 0.36, 2.95),
        ((0.89, 1.88, -5.035), (1., 0.936, 0.85), 55000., 0.36, 2.95),
        ((-3.73, 1.74, 0.125), (0.89, 0.96, 1.), 100000., 1.4, 8.2),
        ((2.96, 2.65, -4.27), (1., 0.92, 0.83), 19600., 0.55, 3.8),
    ] {
        root.spawn((
            PointLight {
                intensity,
                color: Color::srgb(color.0, color.1, color.2),
                radius,
                range,
                ..default()
            },
            Transform::from_xyz(p.0, p.1, p.2),
        ));
    }
}

pub(super) fn setup(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    mut media: ResMut<Assets<ScatteringMedium>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    commands.spawn(Atmosphere::earth(
        media.add(ScatteringMedium::earth(256, 256)),
    ));
    commands.spawn((
        DirectionalLight {
            shadow_maps_enabled: true,
            contact_shadows_enabled: true,
            soft_shadow_size: Some(0.022),
            shadow_depth_bias: 0.009,
            shadow_normal_bias: 0.87,
            ..default()
        },
        SunDisk::EARTH,
        Transform::from_rotation(Quat::from_rotation_x(-0.6)),
        CascadeShadowConfigBuilder {
            first_cascade_far_bound: 3.4,
            maximum_distance: 46.,
            ..default()
        }
        .build(),
    ));
    commands
        .spawn((Interior, Transform::default(), Visibility::Inherited))
        .with_children(|root| room_light(&mut images, root));

    let petal = meshes.add(
        Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::RENDER_WORLD,
        )
        .with_inserted_attribute(
            Mesh::ATTRIBUTE_POSITION,
            vec![
                [0., 0., -0.009],
                [-0.005, 0.0008, 0.001],
                [-0.0035, 0.002, 0.007],
                [0., 0.0008, 0.0059],
                [0.0038, 0.0023, 0.007],
                [0.005, 0.0013, 0.001],
                [0., 0., 0.],
            ],
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0., 1., 0.]; 7])
        .with_inserted_indices(Indices::U32(vec![
            0, 1, 6, 1, 2, 6, 2, 3, 6, 3, 4, 6, 4, 5, 6, 5, 0, 6,
        ])),
    );
    let pink = materials.add(StandardMaterial {
        base_color: Color::srgb(1., 0.76, 0.82),
        emissive: LinearRgba::rgb(0.22, 0.11, 0.13),
        diffuse_transmission: 0.39,
        double_sided: true,
        cull_mode: None,
        ..default()
    });
    commands
        .spawn((Wind, Visibility::Hidden, Transform::default()))
        .with_children(|street| {
            for i in 0..205 {
                street.spawn((
                    Petal(i as f32),
                    Mesh3d(petal.clone()),
                    MeshMaterial3d(pink.clone()),
                    NotShadowCaster,
                ));
            }
        });
}

pub(super) fn relight(
    mut commands: Commands,
    d: Res<Director>,
    mut ambient: ResMut<GlobalAmbientLight>,
    camera: Single<(Entity, &mut Exposure), With<Camera3d>>,
    sun: Single<(&mut DirectionalLight, &mut Transform)>,
    mut interior: Single<&mut Transform, (With<Interior>, Without<DirectionalLight>)>,
    mut wind: Single<&mut Visibility, With<Wind>>,
) {
    if !d.cut {
        return;
    }
    let (camera, mut exposure) = camera.into_inner();
    let (mut light, mut sun_pose) = sun.into_inner();
    let indoor = d.shot.indoors();
    // Light probes are cluster volumes, not just drawables. Keep the inactive
    // bank outside the camera's far plane so it cannot illuminate the street.
    interior.translation.x = if indoor { 0. } else { 1000. };
    **wind = if indoor {
        Visibility::Hidden
    } else {
        Visibility::Inherited
    };
    let direction = if indoor {
        Vec3::new(1., -0.37, -0.34)
    } else {
        Vec3::new(0.52, -0.84, -0.675)
    };
    *sun_pose = Transform::IDENTITY.looking_to(direction, Vec3::Y);
    light.illuminance = if indoor { 64000. } else { 110000. };
    light.color = if indoor {
        Color::srgb(1., 0.947, 0.86)
    } else {
        Color::srgb(1., 0.967, 0.935)
    };
    ambient.brightness = if indoor { 840. } else { 2100. };
    ambient.color = if indoor {
        Color::srgb(1., 0.946, 0.89)
    } else {
        Color::srgb(1., 0.96, 0.96)
    };
    exposure.ev100 = if indoor { 11.37 } else { 13.36 };
    let (start, end) = if indoor { (8., 34.) } else { (12., 132.) };
    commands.entity(camera).insert(DistanceFog {
        color: Color::srgba(0.73, 0.815, 0.97, 0.6),
        falloff: FogFalloff::Linear { start, end },
        ..default()
    });
}

pub(super) fn drift(d: Res<Director>, mut petals: Query<(&Petal, &mut Transform)>) {
    if d.shot.indoors() {
        return;
    }
    for (&Petal(i), mut p) in &mut petals {
        let t = d.clock + i * 13.739;
        let h = 4.45 - (t * (0.42 + 0.08 * (i * 0.53).cos())).rem_euclid(4.42);
        let x = 2.4 - (i * 0.381966).fract() * 4.65 + (t * 1.32).sin() * 0.45 + (h - 2.) * 0.29;
        let z = 4. - (i * 0.23587).fract() * 22.0 + (t * 0.69).cos() * 0.5;
        p.translation = Vec3::new(x, h, z);
        p.rotation = Quat::from_euler(EulerRot::YXZ, t * 2.2, t * 2.9, t * 0.7);
    }
}
