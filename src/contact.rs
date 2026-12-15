//! Corrections in world space after sampling the two XA poses. Never edit the
//! source files, locomotion coordinates or the saved body proportions.
use super::Rig;
use crate::duet::Hug;
use crate::nav::horizontal;
use glam::{Mat4, Quat, Vec3};

fn turn(start: Vec3, end: Vec3, new_start: Vec3, new_end: Vec3) -> Mat4 {
    let q = Quat::from_rotation_arc((end - start).normalize(), (new_end - new_start).normalize());
    Mat4::from_rotation_translation(q, new_start - q * start)
}

// Two spheres intersect in a circle. Use the authored bend direction within
// that circle. For almost straight legs, the actor's forward axis is stable.
fn bend([a, b, c]: [Vec3; 3], start: Vec3, end: Vec3, guide: Vec3) -> Option<[Mat4; 2]> {
    let (l, r, distance) = (a.distance(b), b.distance(c), start.distance(end));
    if l < 0.001 || r < 0.001 || distance < 0.001 || distance > l + r + 0.001
        || distance < (l - r).abs() { return None; }
    let axis = (end - start) / distance;
    let along = (l*l + distance*distance - r*r) / (2. * distance);
    let radius = (l*l - along*along).max(0.).sqrt();
    let original = (b - a).reject_from_normalized((c - a).try_normalize()?);
    let hint = guide.reject_from_normalized(axis).normalize_or_zero();
    let pole = (original + hint * (0.4 - original.length()).max(0.))
        .reject_from_normalized(axis).try_normalize().unwrap_or(hint);
    let middle = start + axis * along + pole * radius;
    Some([turn(a, b, start, middle), turn(b, c, middle, end)])
}

impl Rig {
    pub(super) fn ids(&self, names: [&str; 3]) -> Option<[usize; 3]> {
        Some([*self.bind.get(names[0])?, *self.bind.get(names[1])?, *self.bind.get(names[2])?])
    }

    pub(super) fn transform_subtrees(&mut self, transforms: &[Mat4], roots: &[(usize, u8)]) {
        // Joint insertion is parent-first. A foot overrides its calf, and a
        // calf overrides its thigh. Shared garment joints follow the same map.
        for i in 0..self.joints.len() {
            let group = roots.iter().find(|r| r.0 == i).map(|r| r.1)
                .or_else(|| self.joints[i].parent.map(|p| self.joints[p].correction)).unwrap_or(0);
            self.joints[i].correction = group;
            self.pose[i] = transforms[group as usize] * self.pose[i];
        }
        self.skin_matrices();
    }

    /// Transfer only the authored upper-body rotation changes onto the
    /// sampled loop. The clip's absolute pose (notably Q70/Q80's lean),
    /// pelvis, feet and the partner's entire pose stay out of this layer.
    pub fn female_reaction(&mut self, bank: &crate::xa::Animation, slot: usize, progress: f32) {
        if progress <= 0. || progress >= 1. { return; }
        let clip = &bank.clips[slot];
        let frame = clip.start + (clip.end - clip.start) * progress;
        let t = (progress * 7.).min((1. - progress) * 4.).min(1.);
        let weight = t * t * (3. - 2. * t);
        let rotation = |name: &str, limit: f32| {
            let joint = *self.bind.get(name)?;
            let track = self.joints[joint].track?;
            let start = bank.sample(track, clip.start)?.rotation;
            let current = bank.sample(track, frame)?.rotation;
            let delta = start.conjugate() * current;
            let axis = (if delta.w < 0. { -delta } else { delta }).to_scaled_axis();
            let arc = Quat::from_scaled_axis((axis * 1.4).clamp_length_max(limit) * weight);
            let pose = self.pose[joint];
            Some((joint, pose * Mat4::from_quat(arc) * pose.inverse()))
        };
        if let (Some((spine, bend)), Some((neck, turn))) =
            (rotation("a01_j_spin_02", 0.095), rotation("a01_j_neck_02", 0.30))
        {
            self.transform_subtrees(&[Mat4::IDENTITY, bend, bend * turn], &[(spine, 1), (neck, 2)]);
        }
    }

    fn lower(&mut self, amount: f32, forward: Vec3, player: bool) -> Option<()> {
        if amount < 0.001 { return Some(()); }
        let [left, right] = if player {
            [self.ids(["s01_j_uplegl_01", "s01_j_legl_01", "s01_j_footl_01"])?,
             self.ids(["s01_j_uplegr_01", "s01_j_legr_01", "s01_j_footr_01"])?]
        } else {
            [self.ids(["a01_j_uplegl_01", "a01_j_legl_01", "a01_j_footl_01"])?,
             self.ids(["a01_j_uplegr_01", "a01_j_legr_01", "a01_j_footr_01"])?]
        };
        let drop = -Vec3::Y * amount.min(2.4);
        let solve = |chain: [usize; 3]| {
            let points = chain.map(|j| self.pose[j].w_axis.truncate());
            bend(points, points[0] + drop, points[2], forward)
        };
        let [l1, l2] = solve(left)?;
        let [r1, r2] = solve(right)?;
        self.transform_subtrees(&[Mat4::from_translation(drop), l1, l2, r1, r2, Mat4::IDENTITY], &[
            (left[0], 1), (left[1], 2), (left[2], 5), (right[0], 3), (right[1], 4), (right[2], 5),
        ]);
        Some(())
    }

    pub fn face_marker(&self, player: bool) -> Option<Vec3> {
        if player { return self.joint_position("s01_j_mouthu_01"); }
        // Approximate the centre of the separate head's lip patch in neck space.
        let neck = self.pose[*self.bind.get("a01_j_neck_02")?];
        Some(neck.transform_point3(Vec3::new(0., 0.37, 1.124) * self.head_scale.unwrap_or(1.)))
    }

    pub fn hand_marker(&self, player: bool) -> Option<Vec3> {
        self.joint_position(if player { "s01_j_nakar_01" } else { "a01_j_nakal_01" })
    }

    pub fn align_hands(&mut self, npc: &mut Rig, progress: f32, forward: Vec3) -> Option<()> {
        if progress <= 0. { return None; }
        let player = self.ids(["s01_j_armr_01", "s01_j_uder_01", "s01_j_handr_01"])?;
        let other = npc.ids(["a01_j_arml_01", "a01_j_udel_01", "a01_j_handl_01"])?;
        let a = player.map(|j| self.pose[j].w_axis.truncate());
        let b = other.map(|j| npc.pose[j].w_axis.truncate());
        let p = self.hand_marker(true)?;
        let n = npc.hand_marker(false)?;
        // Keep the authored grip. Only alter the shoulder and elbow angles.
        let clamp = |target: Vec3, marker: Vec3, chain: [Vec3; 3]| {
            let [root, elbow, wrist] = chain;
            let centre = root + marker - wrist;
            let reach = root.distance(elbow) + elbow.distance(wrist);
            centre + (target - centre).clamp_length_max(reach - 0.0001)
        };
        let mut target = (p + n) * 0.5;
        for _ in 0..4 {
            target = clamp(clamp(target, p, a), n, b);
        }
        let adjust = |rig: &mut Rig, ids: [usize; 3], points: [Vec3; 3], marker: Vec3| {
            let delta = (clamp(target, marker, points) - marker).clamp_length_max(2.4) * progress;
            let [upper, lower] = bend(points, points[0], points[2] + delta, -forward)?;
            rig.transform_subtrees(&[Mat4::IDENTITY, upper, lower, Mat4::from_translation(delta)],
                &[(ids[0], 1), (ids[1], 2), (ids[2], 3)]);
            Some(())
        };
        adjust(self, player, a, p)?;
        adjust(npc, other, b, n)
    }

    /// The seat edge is the front of the visible cushion, not the wall
    /// collider. Q80 lets both calves hang down beside a narrow chair. On
    /// a couch they must fold onto the seat, as in Q70. Keep the authored
    /// pelvis and thigh/shin lengths, including during the approach.
    pub fn support_seat(&mut self, rim: Vec3, forward: Vec3, player: bool) {
        let mut transforms = [Mat4::IDENTITY; 7];
        let mut roots = [(0, 0); 6];
        let mut count = 0;
        let limbs = if player {
            [["s01_j_arml_01", "s01_j_udel_01", "s01_j_handl_01"],
             ["s01_j_armr_01", "s01_j_uder_01", "s01_j_handr_01"]]
        } else {
            [["a01_j_uplegl_01", "a01_j_legl_01", "a01_j_footl_01"],
             ["a01_j_uplegr_01", "a01_j_legr_01", "a01_j_footr_01"]]
        };
        for (side, names) in limbs.into_iter().enumerate() {
            let Some(ids) = self.ids(names) else { continue };
            let points = ids.map(|i| self.pose[i].w_axis.truncate());
            let [a, b, c] = points;
            let n = if player {
                // A planted palm is above the surface even when its fingers
                // are buried. Lift the wrist without moving the shoulder.
                let finger = ["s01_j_nakal_03", "s01_j_nakar_03"][side];
                let Some(tip) = self.joint_position(finger) else { continue };
                if (tip-rim).dot(forward) > 0. || tip.y >= rim.y+0.25 { continue; }
                let shift = Vec3::Y*(rim.y+0.25-tip.y);
                let Some([upper, lower]) = bend(points, a, c+shift, -forward) else { continue };
                transforms[count+1] = upper;
                transforms[count+2] = lower;
                transforms[count+3] = Mat4::from_translation(shift);
                3
            } else {
                let depth = (rim-b).dot(forward);
                if depth <= -1.35 || a.y < rim.y { continue; }
                let weight = ((depth+1.35)/1.3).min(1.);
                let level = rim.y+0.58;
                if b.y.min(c.y) >= level { continue; }
                // Project each segment onto its fixed-radius sphere at
                // the support height. Bend the shin toward the open lip.
                let raise = |from:Vec3, to:Vec3, shin:bool| {
                    let v = to-from;
                    let dy = (v.y+(level-to.y).max(0.)*weight).min(v.length());
                    let mut line = horizontal(v);
                    if shin { line += forward*(0.65-line.dot(forward)).max(0.); }
                    from + Vec3::Y*dy + line.try_normalize().unwrap_or(forward)
                        *(v.length_squared()-dy*dy).max(0.).sqrt()
                };
                let knee = raise(a,b,false);
                let ankle = raise(knee,c+(knee-b),true);
                transforms[count+1] = turn(a,b,a,knee);
                transforms[count+2] = turn(b,c,knee,ankle);
                2
            };
            for &id in &ids[..n] {
                roots[count] = (id, (count+1) as u8);
                count += 1;
            }
        }
        if count != 0 { self.transform_subtrees(&transforms, &roots[..count]); }
    }

    /// A straight cross-fade from a supported knee to a kneeling pose on
    /// the floor cuts through the lip. Carry crossing joints over the edge
    /// before lowering them; the reverse path also covers cancellation.
    pub fn blend_over_seat(&mut self, before: &[Mat4], t: f32, rim: Vec3, forward: Vec3) {
        for ((m,old),bone) in self.matrices.iter_mut().zip(before).zip(&self.palette) {
            *m = *old*(1.-t) + *m*t;
            let end = self.pose[bone.joint].w_axis.truncate();
            let start = old.transform_point3(bone.inverse.inverse().w_axis.truncate());
            let (inside,outside) = if (start-rim).dot(forward)<0. {(start,end)} else {(end,start)};
            if inside.y < rim.y || outside.y >= rim.y || (outside-rim).dot(forward)<0.
                || (inside-rim).dot(forward)>=0. { continue; }
            let at = start.lerp(end,t);
            let span = (outside-rim).dot(forward).min(1.);
            let over = (1.-(at-rim).dot(forward)/span.max(0.001)).clamp(0.,1.);
            m.w_axis.y += (inside.y.min(rim.y+0.6)-at.y).max(0.)*over;
        }
    }

    pub fn align_embrace(&mut self, npc: &mut Rig, h: Hug, height: f32, forward: Vec3) {
        if h.kind.resting() || h.kind.bath() { return; }
        if h.kind.seated() || h.kind.bed_pair() {
            let t = h.kiss_weight();
            if let (Some(p), Some(n)) = (self.face_marker(true), npc.face_marker(false)) {
                let shift = (p - n).clamp_length_max(0.65) * (t*t*(3.-2.*t));
                npc.transform_subtrees(&[Mat4::from_translation(shift)], &[]);
            }
            return;
        }
        let mut delta = 17. * (height - 1.) * h.weight();
        let t = h.kiss_weight();
        if t > 0. {
            if let (Some(p), Some(n)) = (self.face_marker(true), npc.face_marker(false)) {
                // Ease in only near the end of the approach, preserving the
                // timing and direction of the original lean.
                let w = t * t * (3. - 2. * t);
                delta += ((n.y - p.y) - delta).clamp(-0.32, 0.32) * w;
                let shift = horizontal(p - n).clamp_length_max(0.25) * w;
                npc.transform_subtrees(&[Mat4::from_translation(shift)], &[]);
            }
        }
        if delta < 0. {
            self.lower(-delta, forward, true);
        } else {
            let dir = if h.kind == crate::duet::Embrace::Behind { forward } else { -forward };
            npc.lower(delta, dir, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knee_bends_forward_and_the_foot_stays_put() {
        let leg = [Vec3::Y * 10., Vec3::Y * 5., Vec3::ZERO];
        let start = Vec3::Y * 8.;
        let [upper, lower] = bend(leg, start, leg[2], Vec3::Z).unwrap();
        let knee = upper.transform_point3(leg[1]);
        assert!(knee.z > 2.99 && knee.distance(lower.transform_point3(leg[1])) < 1e-5);
        assert!(lower.transform_point3(leg[2]).length() < 1e-5);
        assert!(bend(leg, Vec3::Y * 11., leg[2], Vec3::Z).is_none());
    }
}
