//! AX 111 starts in the same supine pose as AX 333. The resident stays at
//! her own marker; SX approaches from the foot end, facing the other way.
use super::{bed, PLAYER_RADIUS};
use crate::{
    duet::Hug, error, nav::{forward, Kind, STANDING_HEIGHT},
    world::{Activity, Atlas, Mood, Rules, World}, Result,
};
use std::f32::consts::PI;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bedside { Wake, Waking, Invite }

impl World {
    pub fn bedside_action(&self, atlas: &Atlas, r: &Rules) -> Option<(usize, Bedside)> {
        let p = &self.player;
        if self.hug.is_some() || self.hands.is_some() || self.sleep_partner.is_some()
            || self.social.invite.is_some() || p.jump_phase().is_some() || p.activity == Activity::Swim
            || p.activity.fixed() && !(p.activity.on_floor() && self.floor_partner.is_some()) {
            return None;
        }
        let nav = atlas.maps.get(&p.area)?;
        let mut best = None;
        let mut closest = f32::INFINITY;
        for (i, n) in self.residents.iter().enumerate() {
            let q = &n.who;
            if !q.can_date_player(p){continue}
            if q.area != p.area || !matches!(q.activity, Activity::Rest | Activity::FloorLie)
                || self.floor_partner.is_some_and(|j| i != j) { continue; }
            let distance = p.pos.distance_squared(q.pos);
            if distance >= closest && i != self.selected { continue; }
            let slot = nav.anchors.iter().position(|a| a.kind == Kind::Bed && a.pos.distance_squared(q.pos) < 0.01);
            if let Some(j) = slot {
                if !bed::reachable(nav, j, p.pos, r.interaction_range.min(6.)) { continue; }
            } else if q.activity == Activity::Rest || (p.pos.y - q.pos.y).abs() > 1.
                || !self.in_reach(atlas, r, i) { continue; }
            let action = if q.activity == Activity::Rest { Bedside::Wake }
                else if n.delay > 0. { Bedside::Waking } else { Bedside::Invite };
            if i == self.selected { return Some((i, action)); }
            closest = distance;
            best = Some((i, action));
        }
        best
    }

    /// Recheck range and willingness on every request. Waking is never an
    /// invitation, and no held key or queued transition can accept one.
    pub fn ask_bedside(&mut self, atlas: &Atlas, r: &Rules) -> Result<&'static str> {
        let (i, action) = self.bedside_action(atlas, r).ok_or_else(|| error("请靠近躺着休息的住户"))?;
        self.selected = i;
        let n = &mut self.residents[i];
        match action {
            Bedside::Wake => {
                n.who.activity = Activity::FloorLie;
                n.until = self.minutes + 30.;
                n.delay = 1.6;
                n.last_chat = self.minutes;
                return Ok("我醒了，让我缓一缓。")
            }
            Bedside::Waking => return Err(error("等她醒过来再邀请吧")),
            Bedside::Invite => {}
        }
        let n = &self.residents[i];
        if !n.willing_to_walk() || n.mood(r) == Mood::Jealous
            || n.habits.avoid_men && n.affection < r.green_affection {
            return Ok("我想自己休息一会儿。")
        }
        let p = &mut self.player;
        let nav = &atlas.maps[&p.area];
        let q = &n.who;
        let feet = q.pos + forward(q.yaw) * Hug::bed_front_gap(n.look.width);
        let mattress = nav.anchors.iter().any(|a| a.kind == Kind::Bed && a.pos.distance_squared(q.pos) < 0.01);
        if !nav.body_clear(feet, PLAYER_RADIUS, STANDING_HEIGHT)
            || !nav.floors.is_empty() && nav.floor(feet).is_none_or(|y| (y - feet.y).abs() > 0.6)
            || self.residents.iter().enumerate().any(|(j, other)| j != i && other.who.area == p.area
                && other.who.pos.distance_squared(feet) < (PLAYER_RADIUS + other.radius()).powi(2)) {
            return Err(error("脚边空间不够，请等旁边空出来再邀请"));
        }
        p.return_to.get_or_insert(p.pos);
        p.pos = feet;
        p.yaw = q.yaw + PI;
        p.activity = if mattress { Activity::Rest } else { Activity::FloorLie };
        self.floor_partner = None;
        let n = &mut self.residents[i];
        n.called = false;
        n.following = false;
        n.task = None;
        n.path.clear();
        n.last_chat = self.minutes;
        n.until = self.minutes + 30.;
        self.hug = Some(Hug::from_recline(i));
        Ok("好呀，过来陪我吧。")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{duet::{Embrace, LinkedExit}, nav::Triangle, world::Input};
    use glam::Vec3;

    #[test]
    fn wake_and_invitation_are_separate_and_a_refusal_is_final() -> Result<()> {
        let (mut w, a, r) = bed::tests::raised_room();
        w.residents[0].arrive(&a.maps[&4], 0, w.minutes);
        let resident = w.residents[0].who.pos;
        let origin = w.player.pos;
        assert_eq!(w.bedside_action(&a, &r), Some((0, Bedside::Wake)));
        w.ask_bedside(&a, &r)?;
        assert!(w.hug.is_none() && w.residents[0].who.activity == Activity::FloorLie);
        assert!(w.ask_bedside(&a, &r).is_err());
        for _ in 0..20 { w.tick(&a, &r, Input::default(), 0.1); }
        assert!(w.hug.is_none() && w.player.pos == origin);
        w.residents[0].habits.avoid_men = true;
        w.ask_bedside(&a, &r)?;
        assert!(w.hug.is_none() && w.player.pos == origin);
        w.residents[0].habits.avoid_men = false;
        w.ask_bedside(&a, &r)?;
        assert_eq!(w.hug.unwrap().pose().0, 111);
        assert_eq!(w.residents[0].who.pos, resident);
        assert!(forward(w.player.yaw).dot(forward(w.residents[0].who.yaw)) < -0.99);
        w.interrupt_pair();
        assert_eq!((w.player.pos, w.residents[0].who.pos), (origin, resident));
        assert_eq!(w.residents[0].who.activity, Activity::FloorLie);
        w.ask_bedside(&a, &r)?;
        w.tick_hug(false, 3.5, &r);
        assert!(crate::links::routes(w.hug.unwrap()).is_empty());
        w.hug.as_mut().unwrap().advance();
        w.tick_hug(false, 1.5, &r);
        assert_eq!(crate::links::routes(w.hug.unwrap()), &[("a40", 42)]);
        w.finish_linked(LinkedExit::PlayerStandNpcRest);
        assert_eq!(w.player.pos, origin);
        assert_eq!(w.residents[0].who.pos, resident);
        assert_eq!(w.residents[0].who.activity, Activity::FloorLie);
        Ok(())
    }

    #[test]
    fn floor_invitation_cannot_cross_rooms_walls_or_other_occupants() -> Result<()> {
        let (mut w, mut a, r) = bed::tests::raised_room();
        let n = &mut w.residents[0];
        n.who.pos = Vec3::new(0., 0., -8.);
        n.who.activity = Activity::FloorLie;
        n.until = w.minutes + 20.;
        n.who.area = 7;
        assert!(w.ask_bedside(&a, &r).is_err());
        w.residents[0].who.area = 4;
        a.maps.get_mut(&4).unwrap().walls.push(Triangle([
            Vec3::new(-20., 0., -2.), Vec3::new(20., 0., -2.), Vec3::new(0., 25., -2.),
        ]));
        assert!(w.ask_bedside(&a, &r).is_err());
        a.maps.get_mut(&4).unwrap().walls.clear();
        let mut other = w.residents[0].clone();
        other.who.pos.z += 4.4;
        w.residents.push(other);
        assert!(w.ask_bedside(&a, &r).is_err() && w.hug.is_none());
        w.residents.pop();
        w.ask_bedside(&a, &r)?;
        assert_eq!(w.hug.unwrap().kind, Embrace::BedFront);
        w.finish_linked(LinkedExit::PlayerRest);
        assert_eq!(w.player.activity, Activity::FloorLie);
        Ok(())
    }
}
