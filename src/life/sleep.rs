use super::{bed, Reservations, PLAYER_RADIUS};
use crate::{error, nav::{forward, Kind, Nav, STANDING_HEIGHT}, world::{Activity, Atlas, Person, Rules, World}, Result};

impl Person {
    pub(crate) fn wake(&mut self, nav: &Nav, radius: f32) {
        if matches!(self.activity, Activity::Rest | Activity::FloorLie) {
            // A real, walkable mattress is also the take-off point for the
            // getting-up animation. A prop under a low ceiling is not.
            let top = nav.ground(self.pos);
            if (top.y - self.pos.y).abs() <= 0.6 && nav.on_mattress(top)
                && nav.body_clear(top, radius, STANDING_HEIGHT) {
                self.pos = top;
                self.return_to = None;
            }
        }
        self.stand();
    }
}

impl World {
    pub fn wake_or_stand(&mut self, atlas: &Atlas) {
        let nav = &atlas.maps[&self.player.area];
        self.player.wake(nav, PLAYER_RADIUS);
        if let Some(i) = self.sleep_partner.take() {
            let n = &mut self.residents[i];
            if n.who.activity == Activity::Rest { n.finish(nav); }
        }
    }

    // Match the physical bed before choosing sides. Adjacent beds can have
    // identical orientations, and the centre and sides are separate markers.
    fn shared_slots(&self, nav: &Nav, r: &Rules, guest: usize) -> Option<(usize, usize)> {
        let p = &self.player;
        let n = self.residents.get(guest)?;
        if !n.following || p.area != n.who.area || p.activity.fixed() || n.who.activity.fixed()
            || self.hug.is_some() || p.pos.distance_squared(n.who.pos) > 10.5*10.5 { return None; }
        let book = Reservations::local(self, nav);
        let mut best = None;
        let mut cost = f32::INFINITY;
        for (i, a) in nav.anchors.iter().enumerate() {
            if a.kind != Kind::Bed || book.busy(p.area, a.pos, Some(guest))
                || !bed::reachable(nav, i, p.pos, (r.interaction_range*0.5).min(6.)) { continue; }
            let Some(bounds) = nav.bed_bounds(i) else { continue; };
            for (j, b) in nav.anchors.iter().enumerate() {
                if i == j || b.kind != Kind::Bed || nav.bed_bounds(j) != Some(bounds) { continue; }
                let d = b.pos - a.pos;
                if (a.yaw - b.yaw).cos() < 0.98 || d.y.abs() > 0.6 || d.dot(forward(a.yaw)).abs() > 1.5
                    || !(4.0..=13.0).contains(&d.length()) || book.busy(p.area, b.pos, Some(guest))
                    || !bed::reachable(nav, j, n.who.pos, r.conversation_range) { continue; }
                let score = p.pos.distance_squared(a.pos) + n.who.pos.distance_squared(b.pos);
                if score < cost { cost = score; best = Some((i, j)); }
            }
        }
        best
    }

    pub fn can_sleep_together(&self, nav: &Nav, r: &Rules) -> bool {
        self.hands.is_some_and(|i| self.shared_slots(nav, r, i).is_some())
    }

    pub fn sleep_together(&mut self, atlas: &Atlas, r: &Rules) -> Result<()> {
        let i = self.hands.ok_or_else(|| error("请先牵手走到床边"))?;
        let nav = &atlas.maps[&self.player.area];
        let (first, second) = self.shared_slots(nav, r, i).ok_or_else(|| error("请靠近同一张有两个空位的床"))?;
        self.occupy_bed(nav, first, false)?;
        let n = &mut self.residents[i];
        n.redirect();
        n.called = false;
        n.following = false;
        n.arrive(nav, second, self.minutes);
        self.sleep_partner = Some(i);
        self.selected = i;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{life::Rest, nav::Anchor};
    use glam::Vec3;

    #[test]
    fn shared_sleep_is_atomic_uses_the_held_hand_and_wakes_both() {
        let (mut w, mut atlas, r) = bed::tests::raised_room();
        let nav = atlas.maps.get_mut(&4).unwrap();
        nav.anchors.clear();
        nav.beds.clear();
        for (i, x) in [-3., 3., 9.].into_iter().enumerate() {
            let index = usize::from(i == 2);
            nav.anchors.push(Anchor { name: format!("bed{i}"), kind: Kind::Bed, flags: 4099,
                pos: Vec3::new(x,5.,10.), yaw: 0., other: Vec3::ZERO, arrival_yaw: 0. });
            let left = -6. + 12.*index as f32;
            nav.beds.push((i,Vec3::new(left,4.,0.),Vec3::new(left+12.,7.,20.)));
        }
        w.player.pos = Vec3::new(-3.,0.,-1.);
        w.residents.push(w.residents[0].clone());
        w.residents[1].who.pos = Vec3::new(3.,0.,-1.);
        w.residents[1].following = true;
        w.residents[1].needs.fatigue = 80.;
        w.hands = Some(1);
        w.residents[0].task = Some((4,1));
        assert!(w.sleep_together(&atlas,&r).is_err());
        assert_eq!((w.hands,w.player.activity,w.residents[1].following),(Some(1), Activity::Idle,true));
        w.residents[0].task = None;
        w.sleep_together(&atlas,&r).unwrap();
        assert_eq!((w.sleep_partner, w.player.pos.x, w.residents[1].who.pos.x),(Some(1), -3., 3.));
        let start = w.minutes;
        let mut cancelled = w.clone();
        cancelled.wake_or_stand(&atlas);
        assert_eq!(cancelled.residents[1].needs.fatigue, 80.);
        let mut short = w.clone();
        let mut nap = Rest::begin(&mut short,60.,&r);
        assert!(!nap.step(&mut short,&atlas,60));
        let partial = short.residents[1].needs.fatigue;
        assert!((partial - (80. - 35. * 0.25)).abs() < 0.01);
        short.wake_or_stand(&atlas);
        assert_eq!(short.residents[1].needs.fatigue, partial);
        let mut rest = Rest::begin(&mut w,600.,&r);
        assert!(!rest.step(&mut w,&atlas,1000));
        assert_eq!((w.player.activity,w.residents[1].who.activity),(Activity::Rest,Activity::Rest));
        assert!(rest.step(&mut w,&atlas,usize::MAX));
        assert_eq!((w.minutes,w.sleep_partner,w.hands),(start+600.,None,None));
        assert_eq!((w.player.activity,w.residents[1].who.activity),(Activity::Idle,Activity::Idle));
        assert_eq!(w.residents[1].until,0.);
        assert_eq!(w.residents[1].needs.fatigue,0.);
        assert_eq!((w.player.pos.y,w.residents[1].who.pos.y),(5.,5.));
    }
}
