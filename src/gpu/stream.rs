//! Retained scene exchange with an engine host. Geometry is transferred once;
//! subsequent frames carry palettes, material state and changed vertex spans.
use super::*;
use crate::{intimacy::Marks, library::Light};
use std::{
    cell::{Cell, RefMut},
    collections::BTreeMap,
    rc::{Rc, Weak},
};

pub struct Geometry {
    pub name: String,
    pub part: Part,
    pub pass: Pass,
    pub texture: Arc<RgbaImage>,
    pub vertices: Arc<Vec<Point>>,
    pub indices: Arc<Vec<u32>>,
    pub light_uv: Option<Vec<[f32; 2]>>,
    pub fixed: bool,
    pub offset: usize,
}

pub struct ModelData {
    pub meshes: Vec<Geometry>,
    pub irradiance: Option<RgbaImage>,
}

pub struct DrawState {
    pub visible: bool,
    pub surface: Surface,
    pub index_count: usize,
}

#[derive(Default)]
pub struct ChangedSpan {
    pub points: Vec<Point>,
    pub dirty: bool,
}

pub struct Instance {
    owner: Weak<()>,
    pub model: Option<ModelData>,
    pub visible: bool,
    pub draws: Vec<DrawState>,
    pub matrices: Vec<Mat4>,
    pub changes: BTreeMap<usize, ChangedSpan>,
    pub marks: Marks,
}

#[derive(Default)]
pub struct SceneFrame {
    pub camera: Option<Camera>,
    pub lights: Vec<Light>,
    pub objects: BTreeMap<u64, Instance>,
    pub glare: Option<crate::fx::Glare>,
}

// The stage can keep a hidden actor cached. Only dropping its last owner
// releases the corresponding Bevy entities, not merely leaving the shot.
pub struct VertexBuffer {
    id: u64,
    _owner: Rc<()>,
}

#[derive(Default)]
pub struct Queue {
    frame: RefCell<SceneFrame>,
    next: Cell<u64>,
}

pub(crate) fn write_points(queue: &Queue, buffer: &VertexBuffer, offset: usize, points: &[Point]) {
    let mut frame = queue.frame.borrow_mut();
    let instance = frame.objects.get_mut(&buffer.id).unwrap();
    let span = instance.changes.entry(offset).or_default();
    span.points.clear();
    span.points.extend_from_slice(points);
    span.dirty = true;
}

impl Object {
    // Some add-on COL files omit whole walls. Reuse the sampled XX mesh
    // acceleration structure, not a second copy of every triangle. Do not
    // retract the camera for transparent windows, water, or decorative leaves.
    pub(crate) fn scenery_depth(&self, origin: Vec3, unit: Vec3, mut depth: f32) -> f32 {
        for mesh in &self.pick_meshes {
            let draw = &self.draws[mesh.draw];
            let s = draw.rendered_surface;
            if draw.part != Part::Scene
                || draw.pass != Pass::Opaque
                || s.color[3] < 0.95
                || matches!(s.params[1], -7. | -8. | -9. | -10. | -15. | -16. | -17.)
            {
                continue;
            }
            if let Some((d, _)) = mesh.pick(origin, unit, depth, &self.rig.matrices, None, s) {
                depth = d;
            }
        }
        depth
    }

    pub fn marks(&mut self, queue: &Queue, marks: Marks) {
        queue
            .frame
            .borrow_mut()
            .objects
            .get_mut(&self.vertices.id)
            .unwrap()
            .marks = marks;
    }
}

pub struct Renderer {
    pub queue: Queue,
    size: [u32; 2],
}

impl Renderer {
    pub fn new(size: [u32; 2]) -> Self {
        Self {
            queue: Queue::default(),
            size,
        }
    }

    pub fn size(&self) -> [u32; 2] {
        self.size
    }
    pub fn resize(&mut self, size: [u32; 2]) {
        self.size = size;
    }
    pub fn frame(&self) -> RefMut<'_, SceneFrame> {
        self.queue.frame.borrow_mut()
    }

    pub fn upload(&self, mut scene: Scene, bank: Option<Arc<Animation>>) -> Result<Object> {
        let mut draws = Vec::with_capacity(scene.batches.len());
        let mut meshes = Vec::with_capacity(scene.batches.len());
        let mut pick_meshes = Vec::new();
        let mut expression = crate::expression::FaceStream::default();
        let mut cloth = crate::cloth::Cloth::default();
        let fixed = if scene.batches.iter().any(|b| b.part == Part::Scene) {
            scene.rig.fixed_palette()
        } else {
            Vec::new()
        };
        let mut offset = 0;
        let mut index_count = 0;
        for (index, b) in scene.batches.into_iter().enumerate() {
            if b.indices.is_empty() {
                continue;
            }
            if b.part == Part::Head {
                if expression.original.is_empty() {
                    expression.offset = offset;
                }
                debug_assert_eq!(expression.offset + expression.original.len(), offset);
                expression.original.extend_from_slice(&b.vertices);
                expression.weights.extend(b.facial);
            }
            cloth.attach(b.part, offset, &b.vertices);
            let len = b.indices.len();
            let (vertices, indices) = if solid_surface(b.pass, b.surface)
                && !matches!(b.surface.params[1], -18.0 | -19.0)
            {
                let mutable = b.part == Part::Head || cloth.rendered_points(offset).is_some();
                let pick = PickMesh::new(
                    draws.len(),
                    offset,
                    b.vertices,
                    b.indices,
                    b.texture.clone(),
                    mutable,
                );
                let shared = (pick.vertices.clone(), pick.indices.clone());
                pick_meshes.push(pick);
                shared
            } else {
                (Arc::new(b.vertices), Arc::new(b.indices))
            };
            let end = offset + vertices.len();
            let light_uv = scene
                .lightmap
                .as_mut()
                .and_then(|map| map.uv.remove(&index));
            let stationary = b.part == Part::Scene
                && vertices.iter().all(|v| {
                    v.indices
                        .iter()
                        .zip(v.weights)
                        .all(|(&i, w)| w == 0. || fixed.get(i as usize) == Some(&true))
                });
            meshes.push(Geometry {
                name: b.name.clone(),
                part: b.part,
                pass: b.pass,
                texture: b.texture,
                vertices,
                indices,
                light_uv,
                offset,
                fixed: stationary,
            });
            draws.push(Draw {
                pass: b.pass,
                range: 0..len as u32,
                surface: b.surface,
                rendered_surface: b.surface,
                skin: is_skin(b.part, &b.name),
                name: b.name,
                part: b.part,
            });
            offset = end;
            index_count += len;
        }
        if index_count == 0 || scene.rig.matrices.is_empty() {
            return Err(error("模型没有可显示的三角形"));
        }
        let id = self.queue.next.get();
        self.queue.next.set(id + 1);
        let vertices = VertexBuffer {
            id,
            _owner: Rc::new(()),
        };
        let model = ModelData {
            meshes,
            irradiance: scene.lightmap.map(|map| map.image),
        };
        self.frame().objects.insert(
            id,
            Instance {
                owner: Rc::downgrade(&vertices._owner),
                model: Some(model),
                visible: false,
                draws: draws
                    .iter()
                    .map(|d| DrawState {
                        visible: false,
                        surface: d.surface,
                        index_count: d.range.len(),
                    })
                    .collect(),
                matrices: Vec::with_capacity(scene.rig.matrices.len()),
                changes: BTreeMap::new(),
                marks: Marks::default(),
            },
        );
        let has_player_body = draws.iter().any(|d| d.part == Part::PlayerBody)
            && draws.iter().any(|d| d.part == Part::PlayerOutfit);
        Ok(Object {
            player_view: PlayerView::Full,
            player_undressed: false,
            player_detail_hidden: false,
            preview_unclothed: false,
            has_player_body,
            contact_light: [[0.; 4]; 2],
            footprint_y: None,
            rig: scene.rig,
            effects: scene.effects,
            cloth,
            bank,
            style: None,
            expression,
            face: Default::default(),
            light: None,
            motion: Motion::new(1),
            world: Mat4::IDENTITY,
            vertices,
            index_count,
            draws,
            pick_meshes,
        })
    }

    pub fn draw_posed(&self, camera: &Camera, objects: &mut [&mut Object]) {
        for o in objects.iter_mut() {
            if let Some(style) = &o.style {
                o.expression.write(&self.queue, &o.vertices, o.face, style);
            }
            o.cloth.write(&self.queue, &o.vertices);
            o.effects
                .update(camera, o.motion.seconds, &o.rig.pose, &mut o.rig.matrices);
        }
        let mut frame = self.frame();
        frame.camera = Some(*camera);
        frame.glare = objects
            .iter()
            .filter(|o| o.effects.enabled)
            .find_map(|o| o.effects.glare);
        frame.lights.clear();
        if let Some(lights) = objects.iter().find_map(|o| o.light.as_deref()) {
            frame.lights.extend_from_slice(lights);
        }
        frame.objects.retain(|_, old| {
            old.visible = false;
            old.owner.strong_count() != 0
        });
        for o in objects.iter_mut() {
            let item = frame.objects.get_mut(&o.vertices.id).unwrap();
            item.visible = true;
            item.matrices.clone_from(&o.rig.matrices);
            // The small contact patch is useful in indirect light. Keep it
            // on the supporting floor while a jump lifts the animated root.
            let mut contact = 0.;
            if let (Some(i), Some(y)) = (o.rig.shadow, o.footprint_y.take()) {
                let mut pose = o.world;
                contact = 0.68 / (1. + (pose.w_axis.y - y).abs() * 0.55);
                pose.w_axis.y = y;
                item.matrices[i] = pose;
            }
            for (state, d) in item.draws.iter_mut().zip(&o.draws) {
                state.visible = o.visible(d.part);
                state.surface = d.rendered_surface;
                if d.pass == Pass::Shadow {
                    // Do not double the baked shadows of scenery.
                    state.visible &= d.part == Part::Prop && contact > 0.;
                    state.surface.color[3] *= contact;
                }
                state.index_count = d.range.len();
            }
        }
    }
}
