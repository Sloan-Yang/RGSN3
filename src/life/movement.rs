use super::PLAYER_RADIUS;
use crate::{error, nav::{Nav, STANDING_HEIGHT}, world::{Activity, Atlas, Person, World}, Result};

const LAUNCH: f32 = 28.;
const GRAVITY: f32 = 80.;

// Keep navigation and saves on the supporting surface. Only the rendered
// root and the eye leave the floor; walls and low ceilings remain solid.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Jump {
    altitude: f32,
    velocity: f32,
}

impl Person {
    pub fn air_height(&self) -> f32 { self.jump.map_or(0., |j| j.altitude) }
    pub fn jump_phase(&self) -> Option<f32> {
        self.jump.map(|j| (0.5 - 0.5*j.velocity/LAUNCH).clamp(0.,1.))
    }
    pub(crate) fn water_motion(&mut self, nav: &Nav) {
        if !matches!(self.activity, Activity::Idle | Activity::Walk | Activity::Run | Activity::Swim) { return; }
        if nav.swim_surface(self.pos).is_some() {
            self.activity = Activity::Swim;
            self.jump = None;
        } else if self.activity == Activity::Swim {
            self.activity = Activity::Idle;
        }
    }
    pub(crate) fn airborne(&mut self, nav: &Nav, dt: f32) {
        let Some(jump) = &mut self.jump else { return; };
        if !matches!(self.activity, Activity::Idle | Activity::Walk | Activity::Run) {
            self.jump = None;
            return;
        }
        let dy = dt*(jump.velocity - 0.5*GRAVITY*dt);
        let height = jump.altitude + dy;
        if height <= 0. {
            self.jump = None;
        } else if dy > 0. && !nav.body_clear(self.pos, PLAYER_RADIUS, STANDING_HEIGHT + height) {
            jump.velocity = 0.;
        } else {
            jump.altitude = height;
            jump.velocity -= GRAVITY*dt;
        }
    }
}

impl World {
    pub fn jump(&mut self, atlas: &Atlas) -> Result<()> {
        let p = &mut self.player;
        if p.jump.is_some() { return Ok(()); }
        let nav = &atlas.maps[&p.area];
        if self.hug.is_some() || self.hands.is_some() || !matches!(p.activity, Activity::Idle | Activity::Walk | Activity::Run)
            || nav.swim_surface(p.pos).is_some() { return Err(error("请先回到地面、站稳并松手")); }
        if !nav.body_clear(p.pos, PLAYER_RADIUS, STANDING_HEIGHT + 0.6) { return Err(error("上方空间不足")); }
        p.jump = Some(Jump { altitude: 0., velocity: LAUNCH });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{library::Library, nav::Triangle, world::{Input, Rules}};
    use glam::Vec3;

    #[test]
    fn moving_jump_peaks_once_lands_and_respects_low_ceilings() {
        let mut atlas = Atlas::default();
        atlas.maps.insert(4, Nav::default());
        let mut w = World::new(&Library::default(), &atlas).unwrap();
        let r = Rules::default();
        w.player.pos = Vec3::ZERO;
        w.jump(&atlas).unwrap();
        for i in 1..=15 {
            w.tick(&atlas, &r, Input { direction: Vec3::Z, ..Default::default() }, 0.05);
            if i == 7 {
                w.jump(&atlas).unwrap();
                assert!((w.player.air_height() - 4.9).abs() < 0.01);
                let saved = serde_json::to_vec(&w.player).unwrap();
                assert!(serde_json::from_slice::<Person>(&saved).unwrap().jump_phase().is_none());
            }
        }
        assert!(w.player.jump_phase().is_none() && w.player.pos.z > 23. && w.player.pos.y == 0.);
        let roof = [(-100.,-100.), (100.,-100.), (0.,100.)].map(|(x,z)| Vec3::new(x,21.,z));
        atlas.maps.get_mut(&4).unwrap().floors.push(Triangle(roof));
        w.jump(&atlas).unwrap();
        let mut max = 0_f32;
        for _ in 0..50 {
            w.tick(&atlas,&r,Input::default(),0.02);
            max = max.max(w.player.air_height());
        }
        assert!(max > 0. && max <= 2. && w.player.jump_phase().is_none(), "{max}");
    }
}
