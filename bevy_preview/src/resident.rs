use crate::{
    Set,
    camera::{Director, Shot},
};
use bevy::{light::NotShadowCaster, mesh::morph::MorphWeights, prelude::*};

#[derive(Resource)]
pub(super) struct Clips {
    graph: Handle<AnimationGraph>,
    idle: AnimationNodeIndex,
    walk: AnimationNodeIndex,
}

impl Clips {
    pub fn new(actor: &Gltf, graphs: &mut Assets<AnimationGraph>) -> Self {
        let (graph, nodes) = AnimationGraph::from_clips([
            actor.named_animations["Idle"].clone(),
            actor.named_animations["Walk"].clone(),
        ]);
        Self {
            graph: graphs.add(graph),
            idle: nodes[0],
            walk: nodes[1],
        }
    }
}

pub(super) fn material(name: &str, mat: &mut StandardMaterial, item: &mut EntityCommands) {
    // Keep the highlights painted on the original irises readable in shade.
    // Only the transparent overlay is self-lit; skin and fabric use scene light.
    if name.starts_with("Eye_") {
        mat.reflectance = 0.065;
        mat.clearcoat = if name.contains("hitomi") { 0.025 } else { 0. };
        if name.contains("mehi") || name.contains("hitomi") {
            mat.emissive_texture = mat.base_color_texture.clone();
            let glow = if name.contains("mehi") { 1.2 } else { 0.07 };
            mat.emissive = LinearRgba::rgb(glow, glow, glow);
        }
        item.insert(NotShadowCaster);
    } else if name.starts_with("Hair_") || name.starts_with("Flyaway") {
        // These paired XX hair shells already carry painted strand highlights.
        // Use their tangent-space fibre normals, not a second specular lobe.
        mat.reflectance = 0.23;
        mat.diffuse_transmission = 0.125;
    } else if name.starts_with("Skin_") {
        mat.reflectance = 0.28;
        mat.diffuse_transmission = 0.085;
    } else if name.starts_with("Lash_") || name.starts_with("Lip_") {
        if name.starts_with("Lash_") {
            // Exported glTF keeps alpha but not Blender's pigment mix node.
            mat.base_color = if name.contains("mayu") {
                Color::srgb(0.37, 0.17, 0.18)
            } else {
                Color::srgb(0.135, 0.066, 0.09)
            };
            mat.reflectance = 0.06;
        }
        mat.depth_bias = 0.7;
        item.insert(NotShadowCaster);
    }
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub(super) enum Expression {
    #[default]
    Natural,
    Smile,
    Blink,
    Speak,
}

impl Expression {
    pub fn next(self) -> Self {
        match self {
            Self::Natural => Self::Smile,
            Self::Smile => Self::Blink,
            Self::Blink => Self::Speak,
            Self::Speak => Self::Natural,
        }
    }
    fn values(self, t: f32) -> [f32; 3] {
        let blink = (1. - (t % 3.76 - 2.58).abs() / 0.122).clamp(0., 1.);
        match self {
            Self::Natural => [blink, 0.35 + 0.28 * (t * 1.29).sin(), 0.],
            Self::Smile => [blink, 1., 0.],
            Self::Blink => [1., 0.18, 0.],
            Self::Speak => [blink, 0.1, 0.51 + 0.36 * (t * 12.).sin()],
        }
    }
}

pub(super) fn perform(
    mut commands: Commands,
    mut d: ResMut<Director>,
    clips: Res<Clips>,
    mut roots: Query<(&Set, &mut Transform)>,
    meshes: Res<Assets<Mesh>>,
    mut faces: Query<&mut MorphWeights>,
    mut players: Query<(Entity, &mut AnimationPlayer)>,
) {
    let walk = d.shot == Shot::Walk;
    let clip = if walk { clips.walk } else { clips.idle };
    for (entity, mut player) in &mut players {
        if d.cut {
            commands
                .entity(entity)
                .insert(AnimationGraphHandle(clips.graph.clone()));
            player.stop_all();
            let action = player.play(clip).repeat();
            if let Some(t) = d.still {
                action.set_seek_time(t).pause();
            }
        }
    }
    let [blink, smile, speak] = d.face.values(d.clock);
    for mut face in &mut faces {
        let Some(names) = face
            .first_mesh()
            .and_then(|id| meshes.get(id))
            .and_then(Mesh::morph_target_names)
        else {
            continue;
        };
        for (weight, name) in face.weights_mut().iter_mut().zip(names) {
            *weight = match name.as_str() {
                "Blink" => blink,
                "Smile" => smile,
                "Speak" => speak,
                _ => continue,
            };
        }
    }
    for (set, mut tr) in &mut roots {
        if *set != Set::Resident {
            continue;
        }
        let (x, z, yaw) = match d.shot {
            Shot::Room | Shot::Lounge => (1.03, 0., 0.26),
            Shot::Window => (0.55, 0.58, 0.98),
            Shot::Walk => (0.0, d.track(), 0.),
            Shot::Portrait => (-0.11, 2.12, -0.15),
            Shot::Avenue | Shot::Blossom => (-0.73, 0., 0.27),
            Shot::Corner => (-0.15, -9.45, 0.21),
        };
        tr.set_if_neq(
            Transform::from_xyz(x, 0., z).with_rotation(Quat::from_rotation_y(yaw + d.turn)),
        );
    }
    d.cut = false;
}
