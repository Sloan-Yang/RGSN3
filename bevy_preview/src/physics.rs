//! The simulation owns the feet and the final grounded step. Avian sweeps the
//! requested stride before that step and follows the position it accepted.
use ::glam::Vec3 as GameVec;
use avian3d::{
    parry::{
        bounding_volume::Aabb,
        math::Pose,
        query::{ShapeCastHit, ShapeCastOptions, cast_shapes},
        shape::{Shape, TriMesh},
    },
    prelude::{Collider, PhysicsPlugins, Position, RigidBody},
};
use bevy::{ecs::system::SystemParam, prelude::*};
use rgsn3::{
    nav::{Nav, Triangle},
    world::Person,
};

const RADIUS: f32 = 0.205;
const HEIGHT: f32 = 1.9;
const HALF_HEIGHT: Vec3 = Vec3::new(0., HEIGHT * 0.5, 0.);
const SKIN: f32 = 0.0005;
const LENS_RADIUS: f32 = 0.06;

use crate::models::meters;

fn game(p: Vec3) -> GameVec {
    GameVec::new(p.x, p.y, -p.z) * 10.
}

pub(crate) struct MovementPlugin;

impl Plugin for MovementPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(PhysicsPlugins::default())
            .init_resource::<Space>();
    }
}

// Share the Avian colliders' underlying shapes, including their BVHs. The
// global spatial index still describes the previous area until FixedPostUpdate;
// casts must see the new geometry even inside the system that queued the warp.
struct Surface {
    entity: Entity,
    collider: Collider,
}

impl Surface {
    fn spawn(commands: &mut Commands, name: &'static str, faces: &[Triangle]) -> Option<Self> {
        let mut vertices = Vec::with_capacity(faces.len() * 3);
        let mut indices = Vec::with_capacity(faces.len());
        for face in faces {
            let [a, b, c] = face.0.map(meters);
            let area = (b - a).cross(c - a).length_squared();
            if !area.is_finite() || area == 0. {
                continue;
            }
            let i = vertices.len() as u32;
            vertices.extend([a, b, c]);
            // The Z reflection reverses winding.
            indices.push([i, i + 2, i + 1]);
        }
        if indices.is_empty() {
            return None;
        }
        let collider = Collider::trimesh(vertices, indices);
        let entity = commands
            .spawn((
                Name::new(name),
                RigidBody::Static,
                collider.clone(),
                Transform::IDENTITY,
            ))
            .id();
        Some(Self { entity, collider })
    }
}

#[derive(Resource)]
struct Space {
    area: Option<u32>,
    walls: Option<Surface>,
    floors: Option<Surface>,
    player: Option<(Entity, Vec3)>,
    body: Collider,
    lens: Collider,
}

impl Default for Space {
    fn default() -> Self {
        Self {
            area: None,
            walls: None,
            floors: None,
            player: None,
            body: Collider::cylinder(RADIUS, HEIGHT),
            lens: Collider::sphere(LENS_RADIUS),
        }
    }
}

#[derive(SystemParam)]
pub(crate) struct Motor<'w, 's> {
    commands: Commands<'w, 's>,
    space: ResMut<'w, Space>,
}

impl Motor<'_, '_> {
    pub fn prepare(&mut self, player: &Person, nav: &Nav) {
        // Like Nav, keep swimming and jumping feet on their supporting surface.
        let center = meters(player.pos) + HALF_HEIGHT;
        let changed_map = self.space.area != Some(player.area);
        if !changed_map && self.space.player.is_some_and(|(_, pos)| pos == center) {
            return;
        }
        let space = &mut *self.space;
        if changed_map {
            for old in [space.walls.take(), space.floors.take()]
                .into_iter()
                .flatten()
            {
                self.commands.entity(old.entity).despawn();
            }
            space.walls = Surface::spawn(&mut self.commands, "Map walls", &nav.walls);
            space.floors = Surface::spawn(&mut self.commands, "Map floors", &nav.floors);
            space.area = Some(player.area);
        }

        let pose = (Position(center), Transform::from_translation(center));
        let entity = match space.player {
            Some((entity, _)) => {
                self.commands.entity(entity).insert(pose);
                entity
            }
            None => self
                .commands
                .spawn((
                    Name::new("Player body"),
                    RigidBody::Kinematic,
                    space.body.clone(),
                    pose,
                ))
                .id(),
        };
        space.player = Some((entity, center));
    }

    pub fn slide(&self, player: &Person, nav: &Nav, delta: GameVec) -> GameVec {
        let Some(walls) = &self.space.walls else {
            return delta;
        };
        if self.space.area != Some(player.area) || delta == GameVec::ZERO {
            return delta;
        }
        // Never treat supporting faces as walls: Nav knows which slopes, beds,
        // pool lips and overheads allow landing at a different foot height.
        let mesh = walls.collider.shape().as_trimesh().unwrap();
        let start = meters(player.pos) + HALF_HEIGHT;
        let mut moved = Vec3::ZERO;
        let mut remaining = meters(delta).with_y(0.);
        for _ in 0..4 {
            let length = remaining.length();
            if length < 1e-6 {
                break;
            }
            let dir = remaining / length;
            let Some((distance, normal)) =
                wall_hit(mesh, nav, &self.space.body, start + moved, dir, length)
            else {
                moved += remaining;
                break;
            };
            // Only advance along swept segments, never push out through an
            // opposing panel. The next sweep checks the tangential remainder.
            let advance = dir * (distance - SKIN).max(0.);
            moved += advance;
            remaining -= advance;
            remaining -= normal * remaining.dot(normal);
        }
        game(moved).with_y(delta.y)
    }

    pub fn eye(&self, area: u32, focus: GameVec, eye: GameVec) -> GameVec {
        if self.space.area != Some(area) {
            return eye;
        }
        let origin = meters(focus);
        let boom = meters(eye - focus);
        let length = boom.length();
        if length == 0. {
            return eye;
        }
        let dir = boom / length;
        let surfaces = self.space.walls.iter().chain(&self.space.floors);
        let mut reach = length;
        for surface in surfaces {
            let Some(hit) = cast(
                &self.space.lens,
                origin,
                dir,
                reach,
                surface.collider.shape().as_ref(),
            ) else {
                continue;
            };
            if hit.time_of_impact > SKIN {
                reach = hit.time_of_impact - SKIN;
            } else if let Some((distance, _)) = surface.collider.cast_ray(
                Vec3::ZERO,
                Quat::IDENTITY,
                origin,
                dir,
                reach + LENS_RADIUS,
                false,
            ) {
                // A lens which already intersects a side wall can still slide
                // parallel to it. Only shorten the boom for a crossing, without
                // discarding a later floor hit or moving the eye past the wall.
                reach = reach.min((distance - LENS_RADIUS).max(distance * 0.05));
            }
        }
        if reach == length {
            eye
        } else {
            focus + game(dir * reach)
        }
    }
}

fn cast(
    body: &Collider,
    center: Vec3,
    dir: Vec3,
    length: f32,
    target: &dyn Shape,
) -> Option<ShapeCastHit> {
    cast_shapes(
        &Pose::from_translation(center),
        dir,
        body.shape().as_ref(),
        &Pose::IDENTITY,
        Vec3::ZERO,
        target,
        ShapeCastOptions {
            max_time_of_impact: length,
            stop_at_penetration: false,
            ..default()
        },
    )
    .expect("Avian supports cylinder/triangle and sphere/trimesh casts")
}

fn wall_hit(
    mesh: &TriMesh,
    nav: &Nav,
    body: &Collider,
    center: Vec3,
    dir: Vec3,
    length: f32,
) -> Option<(f32, Vec3)> {
    let half = Vec3::new(RADIUS, HEIGHT * 0.5, RADIUS);
    let end = center + dir * length;
    let bounds = Aabb::new(center.min(end) - half, center.max(end) + half);
    let feet = center.y - half.y;
    let mut nearest = None;
    let mut limit = length;
    // A discarded riser or a touching panel must not hide another face of the
    // same mesh, so filter individual candidates from its swept-AABB query.
    for i in mesh.bvh().intersect_aabb(&bounds) {
        let tri = mesh.triangle(i);
        let top = tri.a.y.max(tri.b.y).max(tri.c.y);
        let bottom = tri.a.y.min(tri.b.y).min(tri.c.y);
        if top <= feet + 0.0001 || bottom >= feet + HEIGHT - 0.0001 {
            continue;
        }
        let Some(hit) = cast(body, center, dir, limit, &tri) else {
            continue;
        };
        let Some(normal) = hit.normal2.with_y(0.).try_normalize() else {
            continue;
        };
        if dir.dot(normal) >= -1e-4 {
            continue;
        }
        // Match Nav's three-unit riser exception only where a tread actually
        // meets this edge. Equally low free-standing rails still obstruct.
        if top <= feet + 0.3001
            && [-0.01, 0.01].into_iter().any(|side| {
                let point = game((hit.witness2 + normal * side).with_y(top));
                nav.floor(point).is_some_and(|y| (y - point.y).abs() < 0.05)
            })
        {
            continue;
        }
        limit = hit.time_of_impact;
        nearest = Some((limit, normal));
    }
    nearest
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::ecs::system::RunSystemOnce;

    fn panel(nav: &mut Nav, a: GameVec, b: GameVec, height: f32) {
        let up = GameVec::Y * height;
        nav.walls
            .extend([Triangle([a, b, a + up]), Triangle([b, b + up, a + up])]);
    }

    fn physics() -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, TransformPlugin, MovementPlugin));
        app.finish();
        app
    }

    #[test]
    fn fast_motion_stops_at_both_faces_and_can_leave_parallel_to_one() {
        physics()
            .world_mut()
            .run_system_once(|mut motor: Motor| {
                let mut nav = Nav::default();
                let v = GameVec::new;
                panel(&mut nav, v(5., 0., -15.), v(5., 0., 15.), 21.);
                panel(&mut nav, v(-12., 0., 8.), v(12., 0., 8.), 21.);
                let mut player = Person::new(String::new(), 1, GameVec::ZERO, 0.);
                motor.prepare(&player, &nav);
                let slide = motor.slide(&player, &nav, v(85., 0., 45.));
                assert!(slide.distance(v(2.95, 0., 5.95)) < 0.05, "{slide:?}");
                player.pos = slide;
                let exit = motor.slide(&player, &nav, v(0., 0., -9.));
                assert!(exit.distance(v(0., 0., -9.)) < 0.05, "{exit:?}");
            })
            .unwrap();
    }

    #[test]
    fn a_step_does_not_mask_a_low_rail_behind_it() {
        physics()
            .world_mut()
            .run_system_once(|mut motor: Motor| {
                let mut nav = Nav::default();
                let v = GameVec::new;
                panel(&mut nav, v(4., 0., -10.), v(4., 0., 10.), 2.);
                nav.floors
                    .push(Triangle([v(4., 2., -10.), v(4., 2., 10.), v(16., 2., 0.)]));
                panel(&mut nav, v(9., 0., -10.), v(9., 0., 10.), 3.);
                let player = Person::new(String::new(), 4, GameVec::ZERO, 0.);
                motor.prepare(&player, &nav);
                let slide = motor.slide(&player, &nav, GameVec::X * 25.);
                assert!((slide.x - 6.95).abs() < 0.05, "{slide:?}");
            })
            .unwrap();
    }

    #[test]
    fn close_camera_and_warp_use_the_current_geometry_before_commands_flush() {
        let mut app = physics();
        let world = app.world_mut();
        world
            .run_system_once(|mut motor: Motor| {
                let mut nav = Nav::default();
                let v = GameVec::new;
                let focus = GameVec::Y * 10.;
                let eye = focus + GameVec::X * 60.;
                panel(&mut nav, v(0.4, 0., -8.), v(0.4, 0., 8.), 20.);
                nav.floors.push(Triangle([
                    v(-10., 0., -10.),
                    v(10., 0., -10.),
                    v(0., 0., 10.),
                ]));
                let mut player = Person::new(String::new(), 2, GameVec::ZERO, 0.);
                motor.prepare(&player, &nav);
                let close = motor.eye(2, focus, eye);
                assert!(close.x > 0. && close.x < 0.4, "{close:?}");
                let low = motor.eye(2, focus, -focus);
                assert!(low.y > 0. && low.y < 1., "{low:?}");
                player.area = 3;
                player.pos = v(12., -8., 25.);
                assert_eq!(motor.eye(3, focus, eye), eye);
                let empty = Nav::default();
                motor.prepare(&player, &empty);
                assert_eq!(motor.eye(3, focus, eye), eye);
                assert_eq!(motor.slide(&player, &empty, eye), eye);
            })
            .unwrap();
        let mut query = world.query::<(&RigidBody, &Position)>();
        let (body, position) = query.single(world).unwrap();
        assert_eq!(*body, RigidBody::Kinematic);
        assert!(position.0.distance(Vec3::new(1.2, 0.15, -2.5)) < 1e-5);
    }
}
