//! A strike owns one pair only for the duration of the motion. Contact uses
//! real seconds; stamina recovery uses the world's game-minute clock.
use crate::{
    error,
    nav::{forward, horizontal},
    world::{Activity, Atlas, Npc, Person, World},
    Result,
};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::hash::{DefaultHasher, Hash, Hasher};

// The transient strike may be cancelled by a menu or a room change. Recovery
// belongs to the resident and keeps its own XA phase through saves and skips.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Recovery {
    Down(f32),
    Rising(f32),
}

impl Recovery {
    // AX 329 and 331 are 30 frames each, at 1.4 and 2.5 seconds per cycle.
    const FALL: f32 = 1.4;
    const RISE: f32 = 2.5;
    const MIN_DOWN: f32 = Self::FALL + 2.;

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Down(t) if t < Self::FALL => "腿软瘫坐",
            Self::Down(_) => "瘫坐休息 · 耐力 20 后起身",
            Self::Rising(_) => "正在起身",
        }
    }

    pub fn pose(self) -> (usize, Option<f32>) {
        match self {
            Self::Down(t) if t < Self::FALL => (329, Some(t / Self::FALL)),
            Self::Down(_) => (330, None),
            Self::Rising(t) => (331, Some(t / Self::RISE)),
        }
    }

    pub(crate) fn advance(self, dt: f32, stamina: f32) -> Activity {
        let elapsed = match self {
            Self::Down(t) if stamina < 20. || t + dt < Self::MIN_DOWN =>
                return Activity::Exhausted(Self::Down(t + dt)),
            Self::Down(t) => (t + dt - Self::MIN_DOWN).min(dt),
            Self::Rising(t) => t + dt,
        };
        if elapsed >= Self::RISE { Activity::Idle } else { Activity::Exhausted(Self::Rising(elapsed)) }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Strike {
    pub target: usize,
    pub(crate) slap: bool,
    pub(crate) seconds: f32,
    pub(crate) direction: Vec3,
    area: u32,
    origin: Vec3,
    destination: Vec3,
    source: u64,
}

impl Strike {
    pub(crate) fn contact(self) -> f32 {
        if self.slap { 0.27 } else { 0.30 }
    }

    pub fn target_status(self) -> &'static str {
        if self.seconds < self.contact() { "对方正在出手" } else { "受击 · 恢复姿势中" }
    }

    pub fn impact(self) -> f32 {
        let t = self.seconds - self.contact();
        if t < 0. { 0. } else { ((0.27 - t) / 0.15).clamp(0., 1.) }
    }

    fn duration(self) -> f32 { self.contact() + 0.67 }
}

// The library approves all of these sources together. A card or borrowed
// head changed during wind-up must never inherit the earlier approval.
fn source(n: &Npc) -> u64 {
    let mut hash = DefaultHasher::new();
    (&n.look.model, &n.look.head_model, &n.look.hair_parts).hash(&mut hash);
    hash.finish()
}

fn standing(p: &Person) -> bool {
    !p.content_scope().minor_only() && p.jump.is_none() && p.return_to.is_none() && !p.shared_seat
        && matches!(p.activity, Activity::Idle | Activity::Walk | Activity::Run)
}

fn reach(slap: bool) -> f32 { if slap { 6.1 } else { 6.7 } }
fn effort(slap: bool) -> f32 { if slap { 5. } else { 8. } }

impl World {
    fn free_to_strike(&self) -> bool {
        standing(&self.player) && !self.player_undressed && self.hug.is_none()
            && self.hands.is_none() && self.floor_partner.is_none() && self.sleep_partner.is_none()
            && self.social.invite.is_none()
    }

    fn spar_partner(&self, i: usize, n: &Npc) -> bool {
        n.who.area == self.player.area && standing(&n.who) && n.who.activity == Activity::Idle
            && n.look.pregnancy_day == 0 && !self.provides_care(i)
            && !n.following && !n.called && !n.rising_from_desk() && n.reaction.is_none()
            && !n.look.inner_layer && !n.look.removed_parts.contains(&201) && !n.look.removed_parts.contains(&203)
    }

    fn strike_distance(&self, atlas: &Atlas, i: usize, slap: bool) -> Option<f32> {
        let n = self.residents.get(i)?;
        let p = &self.player;
        let delta = n.who.pos - p.pos;
        let line = horizontal(delta);
        let distance = line.length();
        if !(3.2..=reach(slap)).contains(&distance) || delta.y.abs() > 1.
            || forward(p.yaw).dot(line) < 0.78 * distance
            || !self.spar_partner(i, n) || n.who.stamina <= 0. { return None; }

        // The SX shoulder is at 15.6 and the two arm links total 5.2. Allow
        // for the torso turn, the hand, and the near edge of the AX shoulder.
        // A tall or short avatar can be out of reach even on level ground.
        let lift = delta.y + (if slap { 16.75 } else { 15.7 }) * n.look.height - 15.6;
        let span = distance - 0.9 * n.look.width - if slap { 1.4 } else { 1.8 };
        if span * span + lift * lift > 5. * 5. { return None; }

        // Don't reach through a third resident, including one who cannot
        // themselves be selected as a partner.
        if self.residents.iter().enumerate().any(|(j, other)| {
            if j == i || other.who.area != p.area { return false; }
            let offset = other.who.pos - p.pos;
            let t = offset.dot(line) / line.length_squared();
            (0.0..1.).contains(&t) && offset.y.abs() < 3.
                && horizontal(offset - line * t).length_squared() < 4.
        }) { return None; }
        let nav = atlas.maps.get(&p.area)?;
        (nav.clear(p.pos, n.who.pos) && nav.walk_clear(p.pos, n.who.pos)).then_some(distance)
    }

    pub fn try_strike(&mut self, atlas: &Atlas, slap: bool) -> Result<usize> {
        if self.strike.is_some() { return Err(error("请等收势结束")); }
        if !self.free_to_strike() { return Err(error("请先结束当前互动，穿好衣服并站稳")); }
        if self.player.stamina < effort(slap) { return Err(error("体力不足，请先休息")); }
        let eligible = |i| {
            let distance = self.strike_distance(atlas, i, slap)?;
            (!self.residents[i].who.content_scope().minor_only()).then_some((i, distance))
        };
        let (target, _) = eligible(self.selected).or_else(|| {
            (0..self.residents.len()).filter(|&i| i != self.selected).filter_map(eligible)
                .min_by(|a, b| a.1.total_cmp(&b.1))
        }).ok_or_else(|| error(format!("请面向同层无遮挡、空闲且有体力的成年住户，距离保持在 3.2 至 {:.1} 之间。孕期和哺育期不参与。", reach(slap))))?;
        self.begin_strike(target, slap);
        Ok(target)
    }

    fn begin_strike(&mut self, target: usize, slap: bool) {
        let n = &self.residents[target];
        self.selected = target;
        self.player.activity = Activity::Idle;
        self.player.face(n.who.pos, 1.);
        self.player.stamina -= effort(slap);
        self.strike = Some(Strike {
            target, slap, seconds: 0., direction: forward(self.player.yaw),
            area: self.player.area, origin: self.player.pos, destination: n.who.pos, source: source(n),
        });
    }

    pub fn tick_strike(&mut self, atlas: &Atlas, dt: f32) {
        let Some(mut s) = self.strike.take() else { return; };
        let Some(n) = self.residents.get(s.target) else { return; };
        if !self.free_to_strike() || (s.seconds < s.contact() && !self.spar_partner(s.target, n))
            || self.player.area != s.area || self.player.activity != Activity::Idle
            || self.player.pos != s.origin || n.who.pos != s.destination || source(n) != s.source
            || forward(self.player.yaw).dot(s.direction) < 0.99 { return; }

        let before = s.seconds;
        s.seconds += dt.max(0.);
        // Crossing, not a particular frame: even one long tick spanning the
        // entire animation resolves contact once, and never retargets.
        if before < s.contact() && s.seconds >= s.contact() {
            if self.strike_distance(atlas, s.target, s.slap).is_none() { return; }
            let n = &mut self.residents[s.target];
            n.who.stamina = (n.who.stamina - if s.slap { 11. } else { 18. }).max(0.);
            if n.who.stamina == 0. {
                n.redirect();
                n.who.activity = Activity::Exhausted(Recovery::Down(s.seconds - s.contact()));
            }
        }
        if s.seconds < s.duration() { self.strike = Some(s); }
    }

    pub fn recover_stamina(&mut self, minutes: f32) {
        if minutes <= 0. { return; }
        let recover = |p: &mut Person| {
            if p.stamina < 100. {
                let rate = if p.activity == Activity::Rest { 2. } else { 0.8 };
                p.stamina = (p.stamina + minutes * rate).min(100.);
            }
        };
        if self.strike.is_none() { recover(&mut self.player); }
        for (i, n) in self.residents.iter_mut().enumerate() {
            if !self.strike.is_some_and(|s| s.target == i) { recover(&mut n.who); }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{library::Library, nav::{Nav, Triangle}, world::Temper};

    fn scene() -> (World, Atlas) {
        let mut atlas = Atlas::default();
        atlas.maps.insert(4, Nav::default());
        let mut w = World::new(&Library::default(), &atlas).unwrap();
        w.player.pos = Vec3::ZERO;
        w.player.yaw = 0.;
        w.residents.push(Npc {
            who: Person::new("小夏".into(), 4, Vec3::Z * 5., std::f32::consts::PI),
            look: Default::default(), needs: Default::default(), friendship: 0., affection: 0.,
            jealousy: 0., desire: 0., temper: Temper::Calm, home: 4, voice: 0,
            outfits: Default::default(), styles: Default::default(), active_outfit: None,
            dropped: vec![], habits: Default::default(), milestones: 0, origin: None,
            last_chat: -100., following: false, called: false, memory: vec![], task: None,
            until: 0., path: Default::default(), delay: 0., stuck: 0., reaction: None,
            trip_wait: 0., trip_seconds: 0.,
        });
        (w, atlas)
    }

    #[test]
    fn pregnancy_blocks_strike() {
        let (mut w, atlas) = scene();
        assert!(w.strike_distance(&atlas, 0, false).is_some());
        w.residents[0].look.pregnancy_day = 1;
        assert!(w.strike_distance(&atlas, 0, true).is_none());
    }

    #[test]
    #[ignore = "requires the installed character packs"]
    fn prefers_selection_then_nearest_valid_adult_without_retargeting() -> Result<()> {
        let root = std::env::var_os("RGSN3_ROOT").unwrap_or_else(|| crate::DEFAULT_ROOT.into());
        let lib = Library::open(std::path::Path::new(&root))?;
        let (mut w, atlas) = scene();
        w.residents[0].look.model = lib.characters.keys().next().cloned().unwrap_or_default();
        let mut other = w.residents[0].clone();
        w.residents[0].who.pos = Vec3::new(-2.4, 0., 5.2);
        other.who.pos = Vec3::new(2.4, 0., 3.9);
        w.residents.push(other);
        assert_eq!(w.try_strike(&atlas, false)?, 0);
        w.tick_strike(&atlas, 0.95);
        assert!(w.try_strike(&atlas, true).is_err());
        w.tick_strike(&atlas, 0.5);
        w.player.yaw = 0.;
        w.residents[0].who.pos = Vec3::new(0., 0., 30.);
        assert_eq!(w.try_strike(&atlas, true)?, 1);
        w.residents[1].look.head_model = "Kula".into();
        w.tick_strike(&atlas, 0.5);
        assert!(w.strike.is_none());
        assert_eq!(w.residents[1].who.stamina, 100.);
        Ok(())
    }

    #[test]
    fn range_facing_and_late_obstruction() {
        let (mut w, mut atlas) = scene();
        for pos in [-Vec3::Z * 4., Vec3::X * 5., Vec3::Z * 9., Vec3::Z * 5. + Vec3::Y * 2.] {
            w.residents[0].who.pos = pos;
            assert!(w.strike_distance(&atlas, 0, false).is_none());
        }
        w.residents[0].who.pos = Vec3::Z * 6.4;
        assert!(w.strike_distance(&atlas, 0, true).is_none());
        assert!(w.strike_distance(&atlas, 0, false).is_some());
        w.begin_strike(0, false);
        atlas.maps.get_mut(&4).unwrap().walls.push(Triangle([
            Vec3::new(-8., 0., 3.), Vec3::new(8., 0., 3.), Vec3::new(0., 30., 3.),
        ]));
        w.tick_strike(&atlas, 1.);
        assert_eq!(w.residents[0].who.stamina, 100.);
        assert!(w.strike.is_none());
    }

    #[test]
    fn movement_or_a_new_interaction_cancels_contact() {
        let (mut w, atlas) = scene();
        w.begin_strike(0, true);
        w.residents[0].who.pos.z += 0.5;
        w.tick_strike(&atlas, 0.4);
        assert!(w.strike.is_none());
        w.begin_strike(0, true);
        w.hands = Some(0);
        w.tick_strike(&atlas, 0.4);
        assert!(w.strike.is_none());
        assert_eq!(w.residents[0].who.stamina, 100.);
    }

    #[test]
    fn depletion_survives_interruption_and_reload_until_the_rise_finishes() {
        use crate::world::{Input, Interact, Rules};
        for (slap, remaining) in [(true, 11.), (false, 2.)] {
            let (mut w, atlas) = scene();
            let mut rules = Rules::default();
            rules.social.enabled = false;
            let n = &mut w.residents[0];
            n.who.stamina = remaining;
            let origin = n.who.pos;
            assert!(w.strike_distance(&atlas, 0, slap).is_some());
            w.begin_strike(0, slap);
            let tick = |w: &mut World, dt| w.tick(&atlas, &rules, Input::default(), dt);
            tick(&mut w, 0.4);
            assert_eq!(w.residents[0].who.stamina, 0.);
            assert_eq!(w.residents[0].daily_clip(w.minutes, 0), 329);
            let mut w: World = serde_json::from_slice(&serde_json::to_vec(&w).unwrap()).unwrap();
            assert!(w.strike.is_none());
            tick(&mut w, 1.6);
            assert_eq!(w.residents[0].daily_clip(w.minutes, 0), 330);
            assert!(w.interact(Interact::Call, &atlas, &rules).is_err());
            assert!(w.check_hug(0, &atlas, &rules).is_err());
            let mut w: World = serde_json::from_slice(&serde_json::to_vec(&w).unwrap()).unwrap();
            for _ in 0..160 {
                if w.residents[0].who.stamina >= 20. { break; }
                assert_eq!(w.residents[0].daily_clip(w.minutes, 0), 330);
                assert!(w.strike_distance(&atlas, 0, slap).is_none());
                tick(&mut w, 0.1);
            }
            assert_eq!(w.residents[0].daily_clip(w.minutes, 0), 331);
            assert!(w.strike_distance(&atlas, 0, slap).is_none());
            tick(&mut w, 2.5);
            assert_eq!(w.residents[0].who.activity, Activity::Idle);
            assert_eq!(w.residents[0].who.pos, origin);
            assert!(w.strike_distance(&atlas, 0, slap).is_some());
        }
    }

    #[test]
    fn contact_once_across_frame_boundaries_then_recovery() {
        let (mut w, atlas) = scene();
        w.begin_strike(0, false);
        w.tick_strike(&atlas, 0.25);
        assert_eq!(w.residents[0].who.stamina, 100.);
        w.tick_strike(&atlas, 0.25);
        let after = w.residents[0].who.stamina;
        assert!(after < 100.);
        w.recover_stamina(1.);
        w.tick_strike(&atlas, 0.45);
        assert!(w.strike.is_some());
        assert_eq!(w.residents[0].who.stamina, after);
        w.tick_strike(&atlas, 0.5);
        assert!(w.strike.is_none());
        w.recover_stamina(3.);
        assert!(w.residents[0].who.stamina > after && w.residents[0].who.stamina < 100.);
        w.residents[0].who.stamina = 6.;
        w.begin_strike(0, true);
        w.tick_strike(&atlas, 2.);
        assert_eq!(w.residents[0].who.stamina, 0.);
        assert!(w.strike.is_none());
        w.recover_stamina(1200.);
        assert_eq!((w.player.stamina, w.residents[0].who.stamina), (100., 100.));
    }
}
