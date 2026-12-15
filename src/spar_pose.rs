//! World-space overlays on the sampled standing rigs. Both roots and the
//! authored leg poses stay planted. No correction is carried to the next XA frame.
use super::Rig;
use crate::spar::Strike;
use glam::{Mat3, Mat4, Quat, Vec3};

fn smooth(t: f32, start: f32, end: f32) -> f32 {
    let u = ((t - start) / (end - start)).clamp(0., 1.);
    u * u * (3. - 2. * u)
}

fn pivot(q: Quat, at: Vec3, to: Vec3) -> Mat4 {
    Mat4::from_rotation_translation(q, to - q * at)
}

// One pass over the rig and skin palette, including the shared sleeve joints.
// At most spine, neck, two arms, wrist and four three-link fingers.
struct Layer {
    transforms: [Mat4; 20],
    roots: [(usize, u8); 19],
    count: usize,
}

impl Layer {
    fn new() -> Self {
        Self { transforms: [Mat4::IDENTITY; 20], roots: [(0, 0); 19], count: 0 }
    }

    fn put(&mut self, joint: usize, transform: Mat4) {
        self.roots[self.count] = (joint, (self.count + 1) as u8);
        self.count += 1;
        self.transforms[self.count] = transform;
    }

    fn apply(&self, rig: &mut Rig) {
        rig.transform_subtrees(&self.transforms[..=self.count], &self.roots[..self.count]);
    }
}

fn position(rig: &Rig, i: usize) -> Vec3 { rig.pose[i].w_axis.truncate() }

// Same two-sphere construction as the hand-holding solve, but the idle arm
// hangs almost straight down. Use a directed elbow pole throughout the arc
// instead of transporting that very small and sometimes reversed idle bend.
fn arm(rig: &Rig, layer: &mut Layer, ids: [usize; 3], torso: Mat4, goal: Vec3,
       guide: Vec3, weight: f32) -> Option<Vec3> {
    let [a, b, c] = ids.map(|id| position(rig, id));
    let upper = torso.transform_vector3(b - a);
    let lower = torso.transform_vector3(c - b);
    let shoulder = torso.transform_point3(a);
    let (l, r) = (upper.length(), lower.length());
    if l.min(r) < 0.01 { return None; }
    let axis = (goal - shoulder).try_normalize()?;
    let d = goal.distance(shoulder).clamp((l - r).abs() + 0.01, l + r - 0.01);
    let along = (l * l + d * d - r * r) / (2. * d);
    let pole = guide.reject_from_normalized(axis).try_normalize()?;
    let bend = axis * along + pole * (l * l - along * along).max(0.).sqrt();
    let swing = Quat::from_rotation_arc(upper / l, bend.normalize());
    let fold = Quat::from_rotation_arc(swing * (lower / r), (axis * d - bend).normalize());
    // Blend angles, not positions: even halfway through raising the guard
    // the elbow is still attached, with both original segment lengths.
    let q = Quat::IDENTITY.slerp(swing, weight);
    let elbow = shoulder + q * upper;
    let forearm = Quat::IDENTITY.slerp(fold, weight) * q;
    layer.put(ids[0], pivot(q, shoulder, shoulder) * torso);
    layer.put(ids[1], pivot(forearm, shoulder + upper, elbow) * torso);
    Some(elbow + forearm * lower)
}

const FINGERS: [[&str; 3]; 4] = [
    ["s01_j_hitor_01", "s01_j_hitor_02", "s01_j_hitor_03"],
    ["s01_j_nakar_01", "s01_j_nakar_02", "s01_j_nakar_03"],
    ["s01_j_kusurir_01", "s01_j_kusurir_02", "s01_j_kusurir_03"],
    ["s01_j_kor_01", "s01_j_kor_02", "s01_j_kor_03"],
];

fn hand(rig: &Rig, layer: &mut Layer, id: usize, wrist: Vec3, orientation: Quat,
        lift: f32, slap: bool) -> Option<()> {
    let start = position(rig, id);
    let middle = rig.joint_position(FINGERS[1][0])?;
    let across = rig.joint_position(FINGERS[0][0])? - rig.joint_position(FINGERS[3][0])?;
    let long = (middle - start).try_normalize()?;
    let edge = across.reject_from_normalized(long).try_normalize()?;
    let palm = edge.cross(long);
    let sample = Quat::from_mat3(&Mat3::from_cols(edge, long, palm));
    let turn = Quat::IDENTITY.slerp(orientation * sample.conjugate(), lift);
    let hand = pivot(turn, start, wrist);
    layer.put(id, hand);

    // Measure the sampled curl so an already bent idle hand is not curled
    // twice. Preserve the lateral spread and the thumb's authored opposition.
    let angles = if slap { [0.06, 0.15, -0.34] } else { [1.26, 2.48, 0.25] };
    for names in FINGERS {
        let Some(ids) = rig.ids(names) else { continue; };
        let points = ids.map(|j| position(rig, j));
        let mut to = hand.transform_point3(points[0]);
        let mut correction = 0.;
        for k in 0..3 {
            if k < 2 {
                let v = points[k + 1] - points[k];
                correction = angles[k] - v.dot(palm).atan2(v.dot(long));
            } else {
                correction += angles[k];
            }
            let rotation = turn * Quat::from_axis_angle(edge, correction * lift);
            layer.put(ids[k], pivot(rotation, points[k], to));
            if k < 2 { to += rotation * (points[k + 1] - points[k]); }
        }
    }
    Some(())
}

fn swing(s: Strike, player: &mut Rig, resident: &Rig) -> Option<()> {
    let hit = s.contact();
    let t = s.seconds - hit;
    let lift = smooth(s.seconds, 0., hit - 0.10) * (1. - smooth(t, 0.27, 0.59));
    if lift <= 0. { return None; }
    let f = s.direction;
    let right = f.cross(Vec3::Y);
    // Lead the hand with the trunk. Hold the contact pose for 45 ms before
    // releasing the follow-through; the return follows a lower, shorter arc.
    let wind = smooth(s.seconds, 0., hit - 0.14) * (1. - smooth(t, -0.14, -0.02));
    let turn_in = smooth(t, -0.14, 0.) * (1. - smooth(t, 0.13, 0.44));
    let u = (1. + t / if s.slap { 0.115 } else { 0.095 }).clamp(0., 1.);
    let retract = smooth(t, 0.12, 0.34);
    let drive = u * u * (1. - retract);
    let follow = smooth(t, 0.045, 0.115) * (1. - smooth(t, 0.115, 0.30));
    let twist = -0.43 * wind + 0.54 * turn_in + if s.slap { 0.35 } else { 0.10 } * follow;
    let lean = 0.17 * turn_in - 0.085 * wind;
    let roll = if s.slap { 0.12 * (wind - turn_in) } else { 0.09 * turn_in };
    let turn = Quat::from_axis_angle(f, roll) * Quat::from_axis_angle(-right, lean) * Quat::from_rotation_y(twist);
    let spine = *player.bind.get("s01_j_spin_01")?;
    let neck = *player.bind.get("s01_j_neck_01")?;
    let base = position(player, spine);
    let head = position(player, neck);
    let torso = pivot(turn, base, base);
    let mut layer = Layer::new();
    layer.put(spine, torso);
    layer.put(neck, torso * pivot(Quat::from_rotation_y(-twist * 0.77), head, head));

    let active = player.ids(["s01_j_armr_01", "s01_j_uder_01", "s01_j_handr_01"])?;
    let start = torso.transform_point3(position(player, active[0]));
    let a = resident.joint_position("a01_j_arml_01")?;
    let b = resident.joint_position("a01_j_armr_01")?;
    let width = a.distance(b);
    let (target, chamber, long, normal, sweep) = if s.slap {
        let cheek = resident.joint_position("a01_j_neck_02")? + Vec3::Y * 0.56
            + (right * 0.29 - f * 0.24) * width;
        (cheek, start + right * (0.75 + 2.8 * wind) + f * 1.28 + Vec3::Y * (0.85 + wind),
         (f * 0.84 + Vec3::Y * 0.54 + right * (wind * 0.67 - follow * 0.83)).normalize(),
         -right + f * 0.24, -right * 2.55 + f * 0.20 - Vec3::Y * 0.48)
    } else {
        ((a + b) * 0.5 + (right * 0.19 - f * 0.32) * width,
         start + f * (1.65 - 0.87 * wind) + right * (wind * 0.62 - 0.45) - Vec3::Y * (0.38 + wind),
         (f - right * 0.16 + Vec3::Y * (0.64 * wind)).normalize(), -right, f * 0.37)
    };
    let edge = long.cross(normal).normalize();
    let orientation = Quat::from_mat3(&Mat3::from_cols(edge, long, edge.cross(long)));
    let goal = target - long * if s.slap { 0.90 } else { 1.12 };
    let arc = 4. * u * (1. - u);
    let wrist_goal = chamber.lerp(goal, drive) + sweep * follow
        + right * arc * if s.slap { 1.8 } else { 0.12 }
        - Vec3::Y * (2.8 * retract * (1. - retract));
    let guide = right * if s.slap { 1.45 } else { 0.41 } - Vec3::Y;
    let wrist = arm(player, &mut layer, active, torso, wrist_goal, guide, lift)?;
    hand(player, &mut layer, active[2], wrist, orientation, lift, s.slap);
    if let Some(guard) = player.ids(["s01_j_arml_01", "s01_j_udel_01", "s01_j_handl_01"]) {
        let shoulder = torso.transform_point3(position(player, guard[0]));
        let ready = shoulder + f * (2.25 - 0.77 * turn_in) + right * 0.64 + Vec3::Y * (0.56 - 1.32 * turn_in);
        arm(player, &mut layer, guard, torso, ready, -right * 0.62 - Vec3::Y, lift);
    }
    layer.apply(player);
    Some(())
}

fn flinch(s: Strike, rig: &mut Rig) -> Option<()> {
    let t = s.seconds - s.contact();
    if !(0.0..0.64).contains(&t) { return None; }
    let recoil = |delay| smooth(t, delay, delay + 0.068) * (1. - smooth(t, delay + 0.09, delay + 0.41));
    let settle = smooth(t, 0.19, 0.37) * (1. - smooth(t, 0.37, 0.64));
    let spine = *rig.bind.get("a01_j_spin_01")?;
    let neck = *rig.bind.get("a01_j_neck_01")?;
    let root = position(rig, spine);
    let head = position(rig, neck);
    let side = Vec3::Y.cross(s.direction);
    let axis = if s.slap { (side * 0.24 - s.direction).normalize() } else { side };
    let twist = if s.slap { -0.34 } else { 0.16 };
    let bend = |amount: f32| Quat::from_axis_angle(axis, 0.27 * amount) * Quat::from_rotation_y(twist * amount);
    let body = pivot(bend(recoil(if s.slap { 0.026 } else { 0. }) - 0.24 * settle), root, root);
    let nod = pivot(bend(recoil(if s.slap { 0. } else { 0.028 }) - 0.31 * settle), head, head);
    let mut layer = Layer::new();
    layer.put(spine, body);
    layer.put(neck, body * nod);
    let left = rig.ids(["a01_j_arml_01", "a01_j_udel_01", "a01_j_handl_01"])?;
    let right = rig.ids(["a01_j_armr_01", "a01_j_uder_01", "a01_j_handr_01"])?;
    let across = (position(rig, right[0]) - position(rig, left[0])).try_normalize()?;
    for ids in [left, right] {
        let shoulder = position(rig, ids[0]);
        let elbow = position(rig, ids[1]);
        let delay = if ids == right { 0.054 } else { 0.09 };
        let raise = Quat::from_axis_angle(across, 0.46 * recoil(delay));
        let fold = Quat::from_axis_angle(across, 1.12 * recoil(delay + 0.06));
        let arm = body * pivot(raise, shoulder, shoulder);
        layer.put(ids[0], arm);
        layer.put(ids[1], arm * pivot(fold, elbow, elbow));
    }
    layer.apply(rig);
    Some(())
}

pub fn pose(strike: Strike, player: &mut Rig, resident: &mut Rig) {
    // Target the unmodified sample, not the shoulder already recoiling from it.
    swing(strike, player, resident);
    flinch(strike, resident);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_lift_and_overreach_keep_link_lengths_and_skin_attached() {
        for weight in [0.5, 1.] {
            let mut rig = Rig::default();
            let shoulder = rig.insert(None, Mat4::from_translation(Vec3::Y * 15.), None, false);
            let elbow = rig.insert(Some(shoulder), Mat4::from_translation(-Vec3::Y * 2.6), None, false);
            let wrist = rig.insert(Some(elbow), Mat4::from_translation(-Vec3::Y * 2.5), None, false);
            let sleeve = rig.influence(wrist, Mat4::IDENTITY) as usize;
            let mut layer = Layer::new();
            let goal = Vec3::Y * 15. + Vec3::Z * 7.;
            let solved = arm(&rig, &mut layer, [shoulder, elbow, wrist], Mat4::IDENTITY,
                goal, -Vec3::Y, weight).unwrap();
            layer.apply(&mut rig);
            let [a, b, c] = [shoulder, elbow, wrist].map(|id| position(&rig, id));
            assert!((a.distance(b) - 2.6).abs() < 1e-4 && (b.distance(c) - 2.5).abs() < 1e-4);
            assert!(c.distance(solved) < 1e-4 && c.z > 2.);
            assert!(rig.matrices[sleeve].w_axis.truncate().distance(c) < 1e-4);
            if weight == 1. { assert!(c.z > 5. && c.z < 5.1); }
        }
    }
}
