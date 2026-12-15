//! XX is left handed and uses decimetres. Reflect once at the asset boundary;
//! the world simulation, saves, attachment points and cursor rays stay in XX space.
use crate::surfaces::{self, PbrLibrary};
use bevy::{
    asset::RenderAssetUsages,
    camera::visibility::{DynamicSkinnedMeshBounds, NoFrustumCulling},
    image::ImageSampler,
    light::{NotShadowCaster, TransmittedShadowReceiver},
    mesh::{
        Indices, PrimitiveTopology, UvChannel, VertexAttributeValues,
        skinning::{SkinnedMesh, SkinnedMeshInverseBindposes},
    },
    pbr::Lightmap,
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};
use rgsn3::{
    app::Game,
    gpu::{Geometry, Instance, ModelData},
    rig::Part,
    scene::{Pass, Point, Surface},
};
use std::{
    collections::{BTreeMap, HashMap},
    ops::Range,
    sync::Arc,
};

pub fn meters(p: glam::Vec3) -> Vec3 {
    Vec3::new(p.x, p.y, -p.z) * 0.1
}
fn normal(p: glam::Vec3) -> [f32; 3] {
    Vec3::new(p.x, p.y, -p.z).normalize_or(Vec3::Y).to_array()
}
fn matrix(m: glam::Mat4) -> GlobalTransform {
    // S M S^-1, including shear from non-uniform body scale and joint rotation.
    let mut a = m.to_cols_array();
    for i in [2, 6, 8, 9] {
        a[i] = -a[i];
    }
    a[12] *= 0.1;
    a[13] *= 0.1;
    a[14] *= -0.1;
    GlobalTransform::from(Mat4::from_cols_array(&a))
}

#[derive(Resource, Default)]
pub(crate) struct Models {
    live: BTreeMap<u64, Model>,
}

struct Model {
    // The palette already includes each XX inverse bind. A palette slot, not
    // the name of a bone, uniquely identifies the matrix used by a vertex.
    joints: HashMap<usize, Entity>,
    parts: Vec<Primitive>,
}

struct Primitive {
    entity: Entity,
    draw: usize,
    mesh: Handle<Mesh>,
    material: Handle<StandardMaterial>,
    name: String,
    part: Part,
    pass: Pass,
    surface: Surface,
    visible: bool,
    offset: usize,
    count: usize,
    source: Vec<usize>,
    effect_indices: Option<Arc<Vec<u32>>>,
    index_count: usize,
    light_sensitive: bool,
    day: u8,
}

#[derive(Component)]
pub(crate) struct Joint;

// Material grouping may put more than 256 *different* joints into one XX
// batch, even though each source submesh had a smaller local palette. Split
// on triangle boundaries, never discard small influences or truncate an ID.
fn sections(b: &Geometry, joint_count: usize) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    let mut start = 0;
    if !b.fixed && joint_count > 256 {
        let mut used = vec![false; joint_count];
        let mut n = 0;
        for (i, tri) in b.indices.chunks_exact(3).enumerate() {
            let mut ids = [0; 12];
            let mut added = 0;
            for &index in tri {
                let v = &b.vertices[index as usize];
                for (id, w) in v.indices.into_iter().zip(v.weights) {
                    let j = id as usize;
                    if w > 0. && !used[j] && !ids[..added].contains(&j) {
                        ids[added] = j;
                        added += 1;
                    }
                }
            }
            if n + added > 256 {
                ranges.push(start..i * 3);
                start = i * 3;
                n = 0;
                used.fill(false);
                // A slot already used by the previous section may also occur
                // on this boundary triangle.
                for &index in tri {
                    let v = &b.vertices[index as usize];
                    for (id, w) in v.indices.into_iter().zip(v.weights) {
                        if w > 0. && !std::mem::replace(&mut used[id as usize], true) {
                            n += 1;
                        }
                    }
                }
            } else {
                for &j in &ids[..added] {
                    used[j] = true;
                }
                n += added;
            }
        }
    }
    ranges.push(start..b.indices.len());
    ranges
}

fn bake(v: &Point, matrices: &[glam::Mat4]) -> (glam::Vec3, glam::Vec3) {
    let mut p = glam::Vec3::ZERO;
    let mut n = glam::Vec3::ZERO;
    for (id, weight) in v.indices.into_iter().zip(v.weights) {
        if weight == 0. {
            continue;
        }
        let m = matrices[id as usize];
        p += m.transform_point3(v.position.into()) * weight;
        n += m.transform_vector3(v.normal.into()) * weight;
    }
    (p, n)
}

fn triangles(input: &[u32]) -> Vec<u32> {
    let mut indices = input.to_vec();
    for tri in indices.chunks_exact_mut(3) {
        tri.swap(1, 2);
    }
    indices
}

struct BuiltMesh {
    mesh: Mesh,
    palette: Vec<usize>,
    source: Vec<usize>,
    tangents: bool,
}

fn build_mesh(
    b: &Geometry,
    matrices: &[glam::Mat4],
    range: Range<usize>,
    surface: Surface,
) -> BuiltMesh {
    let split = range.len() != b.indices.len();
    let mut source = Vec::new();
    let mut indices = triangles(&b.indices[range]);
    if split {
        let mut local = vec![u32::MAX; b.vertices.len()];
        for i in &mut indices {
            let slot = &mut local[*i as usize];
            if *slot == u32::MAX {
                *slot = source.len() as u32;
                source.push(*i as usize);
            }
            *i = *slot;
        }
    }
    let count = if split {
        source.len()
    } else {
        b.vertices.len()
    };
    let mut positions = Vec::with_capacity(count);
    let mut normals = Vec::with_capacity(count);
    let mut texcoords = Vec::with_capacity(count);
    let mut secondary = Vec::new();
    let mut palette = Vec::new();
    let mut joint_ids = Vec::new();
    let mut weights = Vec::new();
    let mut slots = if b.fixed {
        vec![]
    } else {
        vec![u16::MAX; matrices.len()]
    };
    if !b.fixed {
        joint_ids.reserve(count);
        weights.reserve(count);
        for &index in &indices {
            let v = &b.vertices[if split {
                source[index as usize]
            } else {
                index as usize
            }];
            for (joint, w) in v.indices.into_iter().zip(v.weights) {
                if w == 0. {
                    continue;
                }
                let slot = &mut slots[joint as usize];
                if *slot == u16::MAX {
                    *slot = palette.len() as u16;
                    palette.push(joint as usize);
                }
            }
        }
    }
    for i in 0..count {
        let k = if split { source[i] } else { i };
        let v = &b.vertices[k];
        let (p, n) = if b.fixed {
            bake(v, matrices)
        } else {
            joint_ids.push(v.indices.map(|j| match slots.get(j as usize) {
                Some(&id) if id != u16::MAX => id,
                _ => 0,
            }));
            weights.push(v.weights);
            (v.position.into(), v.normal.into())
        };
        positions.push(meters(p).to_array());
        normals.push(normal(n));
        texcoords.push(v.uv);
        if let Some(uv) = &b.light_uv {
            secondary.push(uv[k]);
        }
    }
    let usage = if b.fixed {
        RenderAssetUsages::RENDER_WORLD
    } else {
        RenderAssetUsages::all()
    };
    let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, usage)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, texcoords)
        .with_inserted_indices(Indices::U32(indices));
    if !secondary.is_empty() {
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_1, secondary);
    }
    if !palette.is_empty() {
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_JOINT_INDEX,
            VertexAttributeValues::Uint16x4(joint_ids),
        );
        mesh.insert_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT, weights);
    }
    let tangents = surfaces::needs_tangents(b.part, b.pass, &b.name, surface)
        && mesh.generate_tangents().is_ok();
    BuiltMesh {
        mesh,
        palette,
        source,
        tangents,
    }
}

// RFX stores three independent linear signals in UV1, not a colour picture.
// AO affects the ambient lobe. The green and blue channels describe light
// arriving from windows and fixtures; convert those into warm diffuse bounce.
fn lightmap(
    map: image::RgbaImage,
    day: bool,
    images: &mut Assets<Image>,
) -> (Handle<Image>, Lightmap) {
    let extent = Extent3d {
        width: map.width(),
        height: map.height(),
        depth_or_array_layers: 1,
    };
    let mut upload = |texels, format| {
        let mut img = Image::new(
            extent,
            TextureDimension::D2,
            texels,
            format,
            RenderAssetUsages::RENDER_WORLD,
        );
        img.sampler = ImageSampler::linear();
        images.add(img)
    };
    let mut visibility = Vec::with_capacity((extent.width * extent.height) as usize);
    let mut bytes = map.into_raw();
    for pixel in bytes.chunks_exact_mut(4) {
        visibility.push(pixel[0]);
        let window = if day { u16::from(pixel[1]) } else { 0 };
        let lamp = u16::from(pixel[2]) / if day { 4 } else { 1 };
        let ambient = u16::from(pixel[0]) / 7;
        pixel[0] = (ambient + window * 2 / 3 + lamp * 4 / 5).min(255) as u8;
        pixel[1] = (ambient + window * 3 / 5 + lamp / 2).min(255) as u8;
        pixel[2] = (ambient + window / 2 + lamp / 4).min(255) as u8;
        pixel[3] = 255;
    }
    let ao = upload(visibility, TextureFormat::R8Unorm);
    let bounced = Lightmap {
        image: upload(bytes, TextureFormat::Rgba8Unorm),
        bicubic_sampling: true,
        ..default()
    };
    (ao, bounced)
}

#[derive(bevy::ecs::system::SystemParam)]
pub(crate) struct Storage<'w> {
    meshes: ResMut<'w, Assets<Mesh>>,
    materials: ResMut<'w, Assets<StandardMaterial>>,
    images: ResMut<'w, Assets<Image>>,
    binds: ResMut<'w, Assets<SkinnedMeshInverseBindposes>>,
}

fn visibility(show: bool) -> Visibility {
    if show {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    }
}

impl Model {
    fn import(
        data: ModelData,
        instance: &Instance,
        view: &rgsn3::gpu::Camera,
        assets: &mut Storage,
        commands: &mut Commands,
    ) -> Self {
        let mut pbr = PbrLibrary::default();
        let day = (6.0..18.5).contains(&view.hour);
        let light = data
            .irradiance
            .map(|map| lightmap(map, day, &mut assets.images));
        let sunlight = crate::environment::day_level(view.hour);
        let mut joints = HashMap::new();
        let mut parts = Vec::with_capacity(data.meshes.len());
        let mut binds = HashMap::new();
        for (draw, b) in data.meshes.into_iter().enumerate() {
            if b.pass == Pass::Shadow && b.part != Part::Prop {
                continue;
            }
            let state = &instance.draws[draw];
            let surface = state.surface;
            for range in sections(&b, instance.matrices.len()) {
                let BuiltMesh {
                    mut mesh,
                    palette,
                    source,
                    tangents,
                } = build_mesh(&b, &instance.matrices, range, surface);
                let mut mat = pbr.build(
                    &mut assets.images,
                    b.part,
                    b.pass,
                    &b.name,
                    surface,
                    &b.texture,
                    tangents,
                );
                let bake = light
                    .as_ref()
                    .filter(|_| b.fixed && b.light_uv.is_some() && !mat.unlit);
                if let Some((ao, _)) = bake {
                    mat.occlusion_channel = UvChannel::Uv1;
                    mat.occlusion_texture = Some(ao.clone());
                    mat.lightmap_exposure = if view.inside {
                        225.
                    } else if day {
                        1650.
                    } else {
                        172.
                    };
                }
                let light_sensitive =
                    surfaces::time_of_day(&mut mat, b.part, b.pass, &b.name, surface, sunlight);
                let dynamic_bounds = !palette.is_empty()
                    && b.part != Part::Prop
                    && mesh.generate_skinned_mesh_bounds().is_ok();
                let no_shadow = mat.unlit
                    || matches!(b.pass, Pass::Light | Pass::Glass)
                    || surface.params[1] == -9.;
                let transmit = mat.diffuse_transmission > 0. && !no_shadow;
                let mesh = assets.meshes.add(mesh);
                let material = assets.materials.add(mat);
                let mut entity = commands.spawn((
                    Name::new(b.name.clone()),
                    Mesh3d(mesh.clone()),
                    MeshMaterial3d(material.clone()),
                    visibility(state.visible),
                ));
                if let Some((_, bounce)) = bake {
                    entity.insert(bounce.clone());
                }
                if no_shadow {
                    entity.insert(NotShadowCaster);
                }
                if transmit {
                    entity.insert(TransmittedShadowReceiver);
                }
                let entity = entity.id();
                if !palette.is_empty() {
                    let inverse_bindposes: &mut Handle<SkinnedMeshInverseBindposes> = binds
                        .entry(palette.len())
                        .or_insert_with(|| assets.binds.add(vec![Mat4::IDENTITY; palette.len()]));
                    let bones = palette
                        .into_iter()
                        .map(|i| {
                            *joints.entry(i).or_insert_with(|| {
                                commands.spawn((Joint, matrix(instance.matrices[i]))).id()
                            })
                        })
                        .collect();
                    let mut skin = commands.entity(entity);
                    skin.insert(SkinnedMesh {
                        inverse_bindposes: inverse_bindposes.clone(),
                        joints: bones,
                    });
                    if dynamic_bounds {
                        skin.insert(DynamicSkinnedMeshBounds);
                    } else {
                        // A particle emitter can leave its bind-pose envelope.
                        skin.insert(NoFrustumCulling);
                    }
                }
                let effect_indices = (b.part == Part::Prop && !b.fixed && source.is_empty())
                    .then(|| b.indices.clone());
                parts.push(Primitive {
                    entity,
                    draw,
                    mesh,
                    material,
                    name: b.name.clone(),
                    part: b.part,
                    pass: b.pass,
                    surface,
                    visible: state.visible,
                    offset: b.offset,
                    count: b.vertices.len(),
                    source,
                    effect_indices,
                    index_count: b.indices.len(),
                    light_sensitive,
                    day: sunlight,
                });
            }
        }
        Self { joints, parts }
    }

    fn remove(&self, commands: &mut Commands) {
        for e in self
            .parts
            .iter()
            .map(|p| p.entity)
            .chain(self.joints.values().copied())
        {
            commands.entity(e).despawn();
        }
    }
}

fn patch(mesh: &mut Mesh, part: &Primitive, start: usize, points: &[Point]) {
    let [
        Some((_, VertexAttributeValues::Float32x3(pos))),
        Some((_, VertexAttributeValues::Float32x3(norm))),
    ] = mesh
        .try_disjoint_attributes_mut([&Mesh::ATTRIBUTE_POSITION.id, &Mesh::ATTRIBUTE_NORMAL.id])
        .unwrap()
    else {
        unreachable!("an animated mesh needs positions and normals")
    };
    let mut write = |i: usize, p: &Point| {
        pos[i] = meters(p.position.into()).to_array();
        norm[i] = normal(p.normal.into());
    };
    if part.source.is_empty() {
        let lo = start.max(part.offset);
        let hi = (start + points.len()).min(part.offset + part.count);
        for i in lo..hi {
            write(i - part.offset, &points[i - start]);
        }
    } else {
        for (i, &v) in part.source.iter().enumerate() {
            if let Some(p) = points.get((part.offset + v).wrapping_sub(start)) {
                write(i, p);
            }
        }
    }
}

pub(crate) fn sync(
    game: NonSend<Game>,
    mut commands: Commands,
    mut models: ResMut<Models>,
    mut assets: Storage,
    mut joints: Query<&mut GlobalTransform, With<Joint>>,
    mut visibility_query: Query<&mut Visibility, With<Mesh3d>>,
) {
    let mut frame = game.frame();
    let Some(camera) = frame.camera else {
        return;
    };
    let day = crate::environment::day_level(camera.hour);
    models.live.retain(|id, model| {
        if frame.objects.contains_key(id) {
            return true;
        }
        model.remove(&mut commands);
        false
    });
    for (&id, instance) in &mut frame.objects {
        if instance.visible
            && let Some(data) = instance.model.take()
        {
            let model = Model::import(data, instance, &camera, &mut assets, &mut commands);
            models.live.insert(id, model);
        }
        let Some(model) = models.live.get_mut(&id) else {
            continue;
        };
        if instance.visible {
            for (&i, &entity) in &model.joints {
                if let Ok(mut transform) = joints.get_mut(entity) {
                    transform.set_if_neq(matrix(instance.matrices[i]));
                }
            }
        }
        for part in &mut model.parts {
            let draw = &instance.draws[part.draw];
            let visible = instance.visible && draw.visible;
            if part.visible != visible {
                if let Ok(mut value) = visibility_query.get_mut(part.entity) {
                    *value = visibility(visible);
                }
                part.visible = visible;
            }
            if !instance.visible {
                continue;
            }
            if part.surface.color != draw.surface.color
                || part.surface.params != draw.surface.params
                || (part.light_sensitive && part.day != day)
            {
                let mut material = assets.materials.get_mut(&part.material).unwrap();
                surfaces::tint(
                    &mut material,
                    part.part,
                    part.pass,
                    &part.name,
                    draw.surface,
                );
                if part.light_sensitive {
                    surfaces::time_of_day(
                        &mut material,
                        part.part,
                        part.pass,
                        &part.name,
                        draw.surface,
                        day,
                    );
                    part.day = day;
                }
                part.surface = draw.surface;
            }
            if let Some(indices) = &part.effect_indices
                && part.index_count != draw.index_count
            {
                let mut mesh = assets.meshes.get_mut(&part.mesh).unwrap();
                mesh.insert_indices(Indices::U32(triangles(&indices[..draw.index_count])));
                part.index_count = draw.index_count;
            }
            for (&start, change) in &instance.changes {
                if change.dirty
                    && start < part.offset + part.count
                    && start + change.points.len() > part.offset
                {
                    patch(
                        &mut assets.meshes.get_mut(&part.mesh).unwrap(),
                        part,
                        start,
                        &change.points,
                    );
                }
            }
        }
        if instance.visible {
            for span in instance.changes.values_mut() {
                span.dirty = false;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn world_matrices_match_xx_skinning_after_handedness_change() {
        let transform = glam::Mat4::from_scale_rotation_translation(
            glam::Vec3::new(1., 1.3, 0.8),
            glam::Quat::from_rotation_y(1.7),
            glam::Vec3::new(24., 3., -58.),
        );
        let p = glam::Vec3::new(4., 17., 1.);
        assert!(
            matrix(transform)
                .transform_point(meters(p))
                .distance(meters(transform.transform_point3(p)))
                < 1e-5
        );
    }

    #[test]
    fn large_cast_keeps_boundary_triangle_and_shared_influences() {
        let vertices = (0..258)
            .map(|j| Point {
                position: [j as f32, 0., 1.],
                normal: [0., 1., 0.],
                uv: [0.; 2],
                indices: [j, 0, 0, 0],
                weights: [0.75, 0.25, 0., 0.],
            })
            .collect();
        let b = Geometry {
            part: Part::Scene,
            pass: Pass::Opaque,
            name: String::new(),
            texture: Arc::default(),
            vertices: Arc::new(vertices),
            indices: Arc::new((0..258).collect()),
            light_uv: None,
            offset: 0,
            fixed: false,
        };
        let spans = sections(&b, 258);
        assert_eq!(spans, [0..255, 255..258]);
        let tail = build_mesh(
            &b,
            &[glam::Mat4::IDENTITY; 258],
            spans[1].clone(),
            Surface {
                color: [1.; 4],
                params: [0.; 4],
            },
        );
        assert_eq!(tail.source, [255, 257, 256]);
        assert_eq!(tail.palette, [255, 0, 257, 256]);
    }
}
