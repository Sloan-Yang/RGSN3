//! A self-contained doll rig. Art, bind poses and animation all use the
//! same growth chart. No resident mesh, clothing slot or XA track is used.
use super::{Part, Rig};
use crate::{gpu::Object, scene::{Batch, Pass, Point, Scene, Surface}, world::Activity};
use glam::{vec3, Mat4, Quat, Vec3};
use image::{Rgba, RgbaImage};
use std::{f32::consts::FRAC_PI_2, sync::{Arc, LazyLock}};

#[path = "family_pose/mesh.rs"]
mod mesh;
#[path = "family_pose/model.rs"]
mod model;

const TORSO: usize = 0;
const HEAD: usize = 1;
const EYE: usize = 2;
const LID: usize = 3;
const SHADOW: usize = 4;
// Infants have quilt and shawl links instead of articulated limbs.
const PAD: usize = 5;
const COVER: usize = 6;

#[derive(Clone, Copy)]
struct Side {
    sign: f32,
    arm: usize,
    forearm: usize,
    thigh: usize,
    calf: usize,
    foot: usize,
}
const SIDES: [Side; 2] = [
    Side { sign: -1., arm: 5, forearm: 6, thigh: 7, calf: 8, foot: 9 },
    Side { sign: 1., arm: 10, forearm: 11, thigh: 12, calf: 13, foot: 14 },
];

/// Crown to sole (or bonnet to the end of the swaddle), in map units.
pub fn child_height(age: u8) -> f32 {
    const HEIGHT: [f32; 19] = [5.25,5.91,6.5,7.07,7.68,9.28,9.91,10.54,11.17,11.78,
        12.39,13.,13.71,14.42,15.09,15.69,16.19,16.63,17.1];
    HEIGHT[usize::from(age.min(18))]
}

struct Shape {
    h: f32, growth: f32, baby: bool, teen: bool,
    r: f32, center: f32, eye: f32, eye_h: f32,
    sx: f32, shoulder: f32, elbow: f32, wrist: f32,
    lx: f32, hip: f32, knee: f32, ankle: f32,
}

impl Shape {
    fn new(age: u8) -> Self {
        let g = (age.min(18).saturating_sub(5) as f32)/13.;
        let baby = age < 5;
        let r = if baby { 0.185 - 0.002*age as f32 } else { 0.117 - 0.039*g };
        let center = 1.-1.1*r;
        let shoulder = center - 0.93*r - 0.04;
        let elbow = shoulder - 0.144 - 0.012*g;
        let hip = 0.405 + 0.078*g;
        let ankle = 0.053;
        Self { h: child_height(age), growth: g, baby, teen: age >= 12, r, center,
            eye: if baby { -0.125 } else { -0.093+0.058*g }, eye_h: 0.179-0.045*g,
            sx: 0.12-0.008*g, shoulder, elbow, wrist: elbow-0.113-0.015*g,
            lx: 0.052-0.005*g, hip, knee: (hip+ankle)*0.5, ankle }
    }
}

fn shadow() -> Batch {
    static SOFT: LazyLock<Arc<RgbaImage>> = LazyLock::new(|| Arc::new(RgbaImage::from_fn(32,32,|x,y| {
        let d = ((x as f32-15.5).powi(2)+(y as f32-15.5).powi(2))/256.;
        let a = ((1.-d).max(0.).powi(2)*141.) as u8;
        Rgba([a,a,a,255])
    })));
    let vertices = [(-1.,-1.),(-1.,1.),(1.,1.),(1.,-1.)].map(|(x,z)| Point {
        position: [x,0.,z], normal: [0.,1.,0.], uv: [0.5*x+0.5,0.5*z+0.5],
        indices: [SHADOW as u32;4], weights: [1.,0.,0.,0.],
    }).into();
    Batch { name: "family footprint".into(), part: Part::Prop, pass: Pass::Shadow,
        texture: Arc::clone(&SOFT), vertices, indices: vec![0,1,2,0,2,3], facial: vec![],
        surface: Surface { color: [1.;4], params: [1.,0.,0.,0.] } }
}

pub fn child_scene(age: u8, seed: u64) -> Scene {
    let d = Shape::new(age);
    let mut scene = Scene::default();
    let links = if d.baby { COVER+1 } else { SIDES[1].foot+1 };
    for _ in 0..links {
        let joint = scene.rig.insert(None,Mat4::IDENTITY,None,false);
        scene.rig.influence(joint,Mat4::IDENTITY);
    }
    scene.batches = vec![model::build(&d,seed), shadow()];
    scene
}

fn about(center: Vec3, q: Quat) -> Mat4 {
    Mat4::from_rotation_translation(q, center - q*center)
}

fn face_pose(p: &mut [Mat4], d: &Shape, t: f32, asleep: bool, feeding: bool) {
    let r = d.r*d.h;
    let nod = 0.034*(1.7*t).sin() + if feeding { -0.15 } else { 0. };
    let turn = if asleep { 0.16 } else { 0.113*(0.97*t).sin() };
    p[HEAD] = p[TORSO]*about(Vec3::Y*(d.center*d.h-0.72*r),
        Quat::from_rotation_y(turn)*Quat::from_rotation_x(nod));
    let phase = (t+0.23*d.h).rem_euclid(3.79);
    let blink = if asleep { 1. } else { (1.-(phase-1.49).abs()*8.5).max(0.) };
    let y = (d.center + d.eye*d.r)*d.h;
    // Pull the aperture under the face at full closure. The separate lash
    // retains its thickness and curvature as it descends onto the cheek.
    p[EYE] = p[HEAD]*Mat4::from_translation(vec3(0.,0.99*y,-0.071*r)*blink)
        * Mat4::from_scale(vec3(1.,1.-0.99*blink,1.));
    p[LID] = p[HEAD]*Mat4::from_translation(vec3(0.,-d.eye_h*0.78,0.005)*r*blink);
}

fn ground_shadow(world: Mat4, x: f32, z: f32, offset: f32) -> Mat4 {
    world * Mat4::from_translation(vec3(0.,0.056,offset))*Mat4::from_scale(vec3(x,1.,z))
}

fn upright_pose(p: &mut [Mat4], d: &Shape, world: Mat4, activity: Activity, t: f32) {
    use Activity::*;
    let asleep = matches!(activity,Rest|FloorLie|DeskNap);
    let lie = matches!(activity,Rest|FloorLie);
    let chair = matches!(activity,Sit|Lean|SideLean|Eat|DeskNap|DeskLean|Write|Piano|ChinRest);
    let floor = matches!(activity,FloorSit|Stretch|Crouch|Read);
    let run = activity == Run;
    let walking = run || activity == Walk;
    let h = d.h;
    let (swing,speed) = if walking {
        (t*(if run { 12. } else { 8.4 })*(1.11-0.18*d.growth)).sin_cos()
    } else { (0.,0.) };
    let reach = d.hip-d.ankle;
    let step = swing * if run { 0.204 } else { 0.142 };
    // Use the horizontal foot excursion to solve the hip height on the
    // planted leg. The other leg folds to clear the ground on its return.
    let vertical = (reach*reach-step*step).sqrt() - if walking { 0.002 } else { 0. };
    let legs = if lie {
        world*Mat4::from_translation(vec3(0.,1.073*d.r*h,0.5*h))*Mat4::from_rotation_x(-FRAC_PI_2)
    } else if chair {
        world*Mat4::from_translation(vec3(0.,d.knee-d.hip,d.knee-d.hip)*h)
    } else if floor {
        world*Mat4::from_translation(vec3(0.,0.081-d.hip,-0.093)*h)
    } else {
        world*Mat4::from_translation(Vec3::Y*((vertical-reach)*h))
    };
    let lean = if run { 0.159 } else if floor || activity == Lean { -0.13 }
        else if activity == DeskNap { 0.33 } else { 0.018 };
    let breath = 0.008*(2.38*t).sin();
    p[TORSO] = legs*about(Vec3::Y*(d.hip*h),Quat::from_rotation_x(lean+breath)
        *Quat::from_rotation_y(0.115*swing)*Quat::from_rotation_z(0.023*speed))
        *Mat4::from_translation(-Vec3::Y*(d.hip*h*breath))
        *Mat4::from_scale(vec3(1.,1.+breath,1.+breath));
    for side in SIDES {
        let s = side.sign;
        let (thigh, knee, foot) = if chair { (-FRAC_PI_2,FRAC_PI_2,0.) }
            else if floor { (-1.94,0.79,-0.33) }
            else if lie { (-0.054,0.088,-0.19) }
            else {
                let lift = (speed*s).max(0.);
                let dy = vertical-lift*lift*if run { 0.128 } else { 0.074 };
                let dz = s*step;
                let bend = ((dy*dy+dz*dz).sqrt()/reach).min(1.).acos();
                let forward = dz.atan2(dy);
                (-forward-bend, 2.*bend, forward-bend+0.25*lift*lift)
            };
        let x = s*d.lx*h;
        p[side.thigh] = legs*about(vec3(x,d.hip*h,0.),Quat::from_rotation_x(thigh));
        p[side.calf] = p[side.thigh]*about(vec3(x,d.knee*h,0.),Quat::from_rotation_x(knee));
        p[side.foot] = p[side.calf]*about(vec3(x,d.ankle*h,0.),Quat::from_rotation_x(foot));
        let (arm,bend) = if floor || chair { (-0.44,-0.94) }
            else if lie { (-0.10,-0.14) }
            else { (0.09+s*swing*if run { 0.83 } else { 0.47 }, if run { -0.99 } else { -0.24 }) };
        let x = s*d.sx*h;
        p[side.arm] = p[TORSO]*about(vec3(x,d.shoulder*h,0.),
            Quat::from_rotation_z(s*if lie { 0.25 } else { 0.146 })*Quat::from_rotation_x(arm));
        p[side.forearm] = p[side.arm]*about(vec3(x,d.elbow*h,0.),Quat::from_rotation_x(bend));
    }
    face_pose(p,d,t,asleep,false);
    p[SHADOW] = if lie { ground_shadow(world,0.28*h,0.75*h,0.) }
        else if floor { ground_shadow(world,0.31*h,0.49*h,0.07*h) }
        else { ground_shadow(world,0.244*h,0.211*h,0.03*h) };
}

// A carried child's world is a shoulder frame. Strip the parent's width
// and height scales before placing the infant, but retain them for offsets
// and for the shawl that spans the parent's shoulders.
fn bundle(frame: Mat4, h: f32, t: f32, feeding: bool) -> Mat4 {
    let (x,y,z) = (frame.x_axis.truncate().normalize(),Vec3::Y,frame.z_axis.truncate().normalize());
    let wave = (t*2.34).sin();
    let center = frame.transform_point3(vec3(0.,if feeding { -1.83 } else { -2.44 },1.78))
        + z*(h*0.176) + y*(0.069*wave);
    let basis = Mat4::from_cols(x.extend(0.),y.extend(0.),z.extend(0.),center.extend(1.));
    let tilt = if feeding { 0.205 } else { 0.29 };
    let roll = if feeding { -0.54 } else { 0.64 };
    basis*Mat4::from_rotation_z(tilt-FRAC_PI_2+0.04*wave)*Mat4::from_rotation_y(roll-FRAC_PI_2)
}

fn infant_pose(p: &mut [Mat4], d: &Shape, world: Mat4, t: f32, held: bool, feeding: bool) {
    let h = d.h;
    let center = if held { bundle(world,h,t,feeding) } else {
        world*Mat4::from_translation(Vec3::Y*(0.29*h))*Mat4::from_rotation_x(-FRAC_PI_2)
    };
    let breath = 0.011*(3.22*t).sin();
    p[TORSO] = center*Mat4::from_scale(vec3(1.+breath,1.,1.+breath))*Mat4::from_translation(-Vec3::Y*(0.5*h));
    face_pose(p,d,t,!held || feeding,feeding);
    // Undo the folded placement only for a deployed blanket or shawl.
    let unfold = Mat4::from_scale(Vec3::splat(1./0.18))*Mat4::from_translation(-Vec3::Y*(0.3*h));
    p[PAD] = if held {
        // Keep the support under the bundle when it turns toward the mother.
        let support = if feeding { center*Mat4::from_rotation_y(0.58) } else { center };
        support*Mat4::from_translation(vec3(0.,-0.058,-0.154)*h)*Mat4::from_rotation_x(FRAC_PI_2)
            *Mat4::from_scale(vec3(0.58,0.68,0.64))*unfold
    } else {
        world*Mat4::from_translation(Vec3::Y*(0.052*h))*unfold
    };
    p[COVER] = if held && feeding { world*Mat4::from_scale(Vec3::splat(6./h))*unfold }
        else { p[TORSO] };
    p[SHADOW] = if held { center*Mat4::from_scale(Vec3::splat(0.01)) }
        else { ground_shadow(world,0.44*h,0.846*h,0.) };
}

/// Write the absolute palette for `draw_posed`. This rig has no XA bank
/// or inherited transforms, so it doesn't need an additional sample pass.
pub fn pose_child(obj: &mut Object, age: u8, world: Mat4, activity: Activity, clock: f32,
                  held: bool, feeding: bool) {
    obj.world = world;
    obj.motion.seconds = clock;
    let d = Shape::new(age);
    if d.baby { infant_pose(&mut obj.rig.pose,&d,world,clock,held,held && feeding); }
    else { upright_pose(&mut obj.rig.pose,&d,world,activity,clock); }
    obj.rig.skin_matrices();
}

fn carry_arm([a,b,c]: [Vec3;3], finger: Vec3, target: Vec3, out: Vec3, front: Vec3) -> [Mat4;3] {
    let (l,r) = (a.distance(b),b.distance(c));
    let axis = (target-a).normalize();
    let reach = a.distance(target).clamp((l-r).abs()+0.001,l+r-0.001);
    let wrist = a+axis*reach;
    let along = (l*l+reach*reach-r*r)/(2.*reach);
    let pole = (out-Vec3::Y*0.92+front*0.18).reject_from_normalized(axis).normalize();
    let elbow = a+axis*along+pole*(l*l-along*along).max(0.).sqrt();
    // Rotate the next link in its parent's corrected frame. This preserves
    // the animated roll of the hand instead of twisting around a world axis.
    let swing = |from: Vec3, to: Vec3| Quat::from_rotation_arc(from.normalize(),to.normalize());
    let q = swing(b-a, elbow-a);
    let v = swing(q*(c-b),wrist-elbow)*q;
    let hand = swing(v*(finger-c),-out + front*0.29 + Vec3::Y*0.22)*v;
    [about(a,q),Mat4::from_rotation_translation(v,elbow-v*b),
        Mat4::from_rotation_translation(hand,wrist-hand*c)]
}

fn support(rig: &mut Rig, world: Mat4, t: f32, feeding: bool, h: f32) -> Option<Mat4> {
    let left = rig.ids(["a01_j_arml_01","a01_j_udel_01","a01_j_handl_01"])?;
    let right = rig.ids(["a01_j_armr_01","a01_j_uder_01","a01_j_handr_01"])?;
    let [l,r] = [left,right].map(|ids|ids.map(|i|rig.pose[i].w_axis.truncate()));
    let middle = 0.5*(l[0]+r[0]);
    let rightward = world.x_axis.truncate();
    let axis = (l[0]-r[0]).with_y(0.).normalize_or(rightward.normalize());
    let sign = if axis.dot(rightward) < 0. { -1. } else { 1. };
    let x = sign*axis*rightward.length();
    let frame = Mat4::from_cols(x.extend(0.),world.y_axis,x.cross(Vec3::Y).extend(0.),middle.extend(1.));
    let cradle = bundle(frame,h,t,feeding);
    let front = frame.z_axis.truncate().normalize();
    let solve = |points, finger, s: f32| {
        let out = s*axis;
        let center = cradle.transform_point3(Vec3::Y*(sign*s*h*0.244));
        let target = center-Vec3::Y*(h*0.178+0.16)+front*0.14;
        carry_arm(points,finger,target,out,front)
    };
    let [a,b,c] = solve(l,rig.joint_position("a01_j_nakal_01")?,1.);
    let [d,e,f] = solve(r,rig.joint_position("a01_j_nakar_01")?,-1.);
    rig.transform_subtrees(&[Mat4::IDENTITY,a,b,c,d,e,f],&[
        (left[0],1),(left[1],2),(left[2],3),(right[0],4),(right[1],5),(right[2],6),
    ]);
    Some(frame)
}

/// Apply after sampling the mother. Return the same live shoulder frame
/// used by the wrist targets so the child follows yaw, locomotion and sway.
pub fn cradle(mother: &mut Object, clock: f32, feeding: bool, age: u8) -> Mat4 {
    support(&mut mother.rig,mother.world,clock,feeding,child_height(age))
        .unwrap_or_else(||mother.world*Mat4::from_translation(Vec3::Y*14.8))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn birthdays_raise_the_actual_crown_without_moving_the_soles() {
        let mut last = 0.;
        for age in 0..=18 {
            let scene = child_scene(age,129);
            assert!(!scene.accepts_deposits);
            assert!(scene.batches.iter().all(|b| b.part == Part::Prop && b.facial.is_empty()));
            let body = scene.batches.iter().find(|b|b.pass == Pass::Opaque).unwrap();
            let (low,high) = body.vertices.iter().fold((f32::MAX,f32::MIN),|(lo,hi),v| {
                (lo.min(v.position[1]),hi.max(v.position[1]))
            });
            assert!(low.abs() < 1e-5 && (high-child_height(age)).abs() < 1e-4,
                "age {age}: {low}..{high}");
            assert!(high > last);
            last = high;
        }
    }

    #[test]
    fn the_same_family_member_keeps_their_eyes_between_birthdays() {
        let baby = child_scene(2,0);
        let older = child_scene(13,0);
        let sibling = child_scene(13,1);
        let eyes = |scene: &Scene| {
            let texture = &scene.batches[0].texture;
            *texture.get_pixel(64,100)
        };
        assert_eq!(eyes(&baby),eyes(&older));
        assert_ne!(older.batches[0].texture,sibling.batches[0].texture);
    }

    #[test]
    fn closed_skins_have_consistent_winding_and_valid_palette_references() {
        for (age,seed) in [(0,1),(4,7),(5,0),(9,2),(11,33),(12,27),(17,u64::MAX)] {
            let scene = child_scene(age,seed);
            for b in &scene.batches {
                for v in &b.vertices {
                    assert!(Vec3::from(v.position).is_finite());
                    assert!((Vec3::from(v.normal).length()-1.).abs() < 0.001);
                    assert!(v.uv.iter().all(|x| (0.0..=1.0).contains(x)));
                    assert!(v.indices.iter().all(|&i| (i as usize) < scene.rig.matrices.len()));
                    assert!(v.weights.iter().all(|x| (0.0..=1.0).contains(x)));
                    assert!((v.weights.iter().sum::<f32>()-1.).abs() < 1e-5);
                }
                let mut edges = HashMap::new();
                assert_eq!(b.indices.len()%3,0);
                for tri in b.indices.chunks_exact(3) {
                    let [i,j,k] = [tri[0],tri[1],tri[2]];
                    let [a,c,d] = [i,j,k].map(|id|Vec3::from(b.vertices[id as usize].position));
                    assert!((c-a).cross(d-a).length_squared() > 0.);
                    for edge in [(i,j),(j,k),(k,i)] {
                        assert!(edges.insert(edge,()).is_none());
                    }
                }
                if b.pass == Pass::Opaque {
                    assert!(edges.keys().all(|&(i,j)|edges.contains_key(&(j,i))));
                }
            }
        }
    }

    #[test]
    fn gait_keeps_the_stance_sole_down_and_the_swing_foot_clear() {
        for age in [5,11,12,17] {
            let d = Shape::new(age);
            let mut p = [Mat4::IDENTITY;15];
            for activity in [Activity::Walk,Activity::Run] {
                upright_pose(&mut p,&d,Mat4::IDENTITY,activity,0.);
                let sole = |s: Side| p[s.foot].transform_point3(vec3(d.lx*s.sign,0.,0.032)*d.h).y;
                assert!(sole(SIDES[0]).abs() < 0.0001);
                assert!(sole(SIDES[1]) > 0.05*d.h);
            }
        }
    }

    #[test]
    fn arm_reaches_the_blanket_and_remains_connected_when_reach_is_limited() {
        let [a,b,c] = [vec3(1.8,14.,0.),vec3(2.1,11.,0.),vec3(2.,8.4,0.1)];
        for target in [vec3(1.3,11.,3.),vec3(1.3,9.,5.)] {
            let [upper,lower,hand] = carry_arm([a,b,c],c-Vec3::Y,target,Vec3::X,Vec3::Z);
            let wrist = hand.transform_point3(c);
            assert!(upper.transform_point3(a).distance(a) < 0.0001);
            assert!(upper.transform_point3(b).distance(lower.transform_point3(b)) < 0.0001);
            assert!(lower.transform_point3(c).distance(wrist) < 0.0001);
            let limit = a.distance(b)+b.distance(c);
            assert!((a.distance(wrist)-limit.min(a.distance(target))).abs() < 0.002);
            if a.distance(target) < limit { assert!(target.distance(wrist) < 0.0001); }
        }
    }

    #[test]
    fn the_carriers_proportions_do_not_rescale_the_infant() {
        let d = Shape::new(3);
        let mut pose = [Mat4::IDENTITY;7];
        let frame = Mat4::from_scale_rotation_translation(vec3(0.88,1.12,0.88),
            Quat::from_rotation_y(0.68),vec3(7.,14.,-19.));
        for feed in [false,true] {
            infant_pose(&mut pose,&d,frame,0.4,true,feed);
            let height = pose[TORSO].transform_vector3(Vec3::Y*d.h);
            assert!((height.length()-d.h).abs() < 0.0001);
            assert!(height.y > 0.);
            let facing = pose[HEAD].z_axis.truncate().dot(frame.z_axis.truncate());
            assert_eq!(facing < 0.,feed);
        }
    }
}
