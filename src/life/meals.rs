//! Choose seats before changing anyone's activity. The caller filters out
//! unavailable chairs and supplies the existing distance limit for the meal.
use crate::{nav::{Anchor, Nav, STANDING_HEIGHT}, world::{Activity, Npc}};
use glam::Vec3;

impl Npc {
    // AX 367 ends in the same footprint as standing AX 1. A JS3AP dining
    // marker is the feet, not the seat centre, but can be closer to a table
    // rail than a standing body radius. Resolve only that local overlap,
    // on the same supported floor and on the original side of the rail.
    pub(crate) fn meal_exit(&self, nav: &Nav, marker: Vec3) -> Option<Vec3> {
        let feet = if nav.floors.is_empty() { marker } else { marker.with_y(nav.floor(marker)?) };
        if (feet.y - marker.y).abs() > 1. { return None }
        let radius = self.radius();
        let exit = nav.travel(feet, Vec3::ZERO, radius);
        ((exit.y - feet.y).abs() < 1. && exit.distance_squared(feet) <= (radius + 0.1).powi(2)
            && nav.body_clear(exit, radius, STANDING_HEIGHT) && nav.swim_surface(exit).is_none()).then_some(exit)
    }

    pub(crate) fn eat_at(&mut self, seat: &Anchor, exit: Vec3) {
        self.who.use_anchor(seat, Activity::Eat);
        // Also used by a call or interruption, when no Nav is available.
        self.who.return_to = Some(exit);
    }
}

pub(super) fn plan(
    mut seats: Vec<&Anchor>,
    origin: Vec3,
    guests: usize,
    reach: f32,
) -> Vec<&Anchor> {
    if guests == 0 {
        return Vec::new();
    }
    seats.sort_by(|a, b| {
        a.pos.distance_squared(origin).total_cmp(&b.pos.distance_squared(origin))
    });
    let mut best = Vec::new();
    let mut nearby = Vec::new();
    let mut places = Vec::new();
    // Try hosts in walking-distance order. The closest unoccupied chair may
    // be isolated, or the next table may have room for more of the group.
    for &host in seats.iter().filter(|a| !a.name.ends_with("_a")) {
        nearby.clear();
        nearby.extend(seats.iter().copied().filter(|a| {
            !a.name.ends_with("_s") && a.pos.distance_squared(host.pos) < reach * reach
        }));
        nearby.sort_by(|a, b| {
            a.pos.distance_squared(host.pos).total_cmp(&b.pos.distance_squared(host.pos))
        });
        places.clear();
        places.push(host);
        for &chair in &nearby {
            if places.iter().all(|a| a.pos.distance_squared(chair.pos) > 9.) {
                places.push(chair);
                if places.len() > guests {
                    return places;
                }
            }
        }
        if places.len() > best.len() {
            std::mem::swap(&mut places, &mut best);
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nav::Kind;

    fn chair(name: &str, x: f32) -> Anchor {
        Anchor {
            name: name.into(), pos: Vec3::X * x, yaw: 0., other: Vec3::ZERO,
            arrival_yaw: 0., kind: Kind::Chair, flags: 0x0800_0000,
        }
    }

    fn plan_at(seats: &[Anchor], guests: usize, reach: f32) -> Vec<f32> {
        plan(seats.iter().collect(), Vec3::ZERO, guests, reach)
            .iter().map(|a| a.pos.x).collect()
    }

    #[test]
    fn a_call_during_or_after_the_meal_waits_for_the_rise_at_the_table_rail() {
        use crate::{life::bed, nav::Triangle, world::{Input, Interact}};
        let (mut w, mut atlas, r) = bed::tests::raised_room();
        let nav = atlas.maps.get_mut(&4).unwrap();
        nav.anchors.clear();
        nav.beds.clear();
        nav.floors.truncate(2);
        nav.anchors.extend([chair("table_s", -8.), chair("table_a", 0.)]);
        // As in the living room, the marker is closer to the table rail
        // than a standing radius, but the aisle behind it is walkable.
        let a = Vec3::new(-18., 0., 0.65);
        let b = Vec3::new(18., 0., 0.65);
        let up = Vec3::Y * 12.4;
        nav.walls.extend([Triangle([a,b,a+up]), Triangle([b,b+up,a+up])]);
        w.player.pos = Vec3::new(-8., 0., -10.);
        w.residents[0].who.pos = Vec3::new(-6., 0., -5.);
        w.residents[0].look.width = 1.15;
        let nav = &atlas.maps[&4];
        w.interact(Interact::Meal, &atlas, &r).unwrap();
        w.use_environment(&atlas, &r).unwrap();
        let seat = w.residents[0].who.pos;
        let radius = w.residents[0].radius();
        assert!(!nav.body_clear(seat, radius, STANDING_HEIGHT));
        for completed in [false, true] {
            let mut w = w.clone();
            if completed {
                w.tick(&atlas, &r, Input::default(), 30. / r.game_minutes_per_second);
            }
            w.interact(Interact::Call, &atlas, &r).unwrap();
            let exit = w.residents[0].who.pos;
            assert!(exit.z < seat.z && exit.distance(seat) < radius);
            assert_eq!(nav.floor(exit), Some(exit.y));
            assert!(nav.body_clear(exit, radius, STANDING_HEIGHT));
            assert!(crate::life::Reservations::local(&w, nav).busy(4, seat, None));
            for _ in 0..5 {
                w.tick(&atlas, &r, Input::default(), 0.5);
                assert_eq!(w.residents[0].who.pos, exit);
            }
            for _ in 0..15 { w.tick(&atlas, &r, Input::default(), 0.1); }
            assert!(w.residents[0].who.pos.distance(exit) > 1.);
            assert!(!crate::life::Reservations::local(&w, nav).busy(4, seat, None));
        }
    }

    #[test]
    fn an_unsupported_seat_does_not_cancel_the_current_task() {
        use crate::{life::bed, world::Interact};
        let (mut w, mut atlas, r) = bed::tests::raised_room();
        let nav = atlas.maps.get_mut(&4).unwrap();
        nav.anchors.clear();
        nav.beds.clear();
        nav.floors.truncate(2);
        nav.anchors.extend([chair("host_s", 36.), chair("guest_a", 44.)]);
        w.player.pos = Vec3::X * 30.;
        w.residents[0].who.pos = Vec3::X * 25.;
        w.residents[0].following = true;
        assert!(w.interact(Interact::Meal, &atlas, &r).is_err());
        assert!(w.group_meal(&atlas, &r).is_err());
        assert!(w.residents[0].following);
        assert_eq!((w.player.activity, w.residents[0].who.pos), (Activity::Idle, Vec3::X * 25.));
    }

    #[test]
    fn meal_skips_an_isolated_nearest_chair() {
        let seats = [chair("single", -6.), chair("table_s", 24.), chair("table_a", 29.)];
        for reach in [24., 28.] {
            assert_eq!(plan_at(&seats, 1, reach), [24., 29.]);
        }
    }

    #[test]
    fn meal_prefers_the_nearest_table_that_fits_the_party() {
        let seats = [chair("a", -8.), chair("b", -13.), chair("c", 18.),
                     chair("d", 23.), chair("e", 28.)];
        assert_eq!(plan_at(&seats, 1, 24.), [-8., -13.]);
        assert_eq!(plan_at(&seats, 2, 24.), [18., 23., 28.]);
        assert_eq!(plan_at(&seats, 3, 24.), [18., 23., 28.]);
        assert!(plan_at(&seats, 0, 24.).is_empty());
    }

    #[test]
    fn meal_respects_roles_minimum_spacing_and_strict_table_range() {
        let seats = [chair("a_a", 0.), chair("b_s", 5.), chair("c_s", 9.),
                     chair("d_a", 5.), chair("e_a", 8.), chair("f_a", 29.)];
        assert!(plan_at(&seats[..1], 1, 24.).is_empty());
        assert_eq!(plan_at(&seats, 1, 24.), [5., 0.]);
        let edge = [chair("a_s", 0.), chair("b_a", 3.), chair("c_a", 24.)];
        assert_eq!(plan_at(&edge, 1, 24.), [0.]);
        assert_eq!(plan_at(&edge, 1, 28.), [0., 24.]);
    }

    #[test]
    fn meal_counts_near_duplicate_anchors_only_once() {
        let seats = [chair("a_s", 1.), chair("b_a", 7.), chair("b2_a", 7.1),
                     chair("c_a", 12.), chair("d_a", 12.)];
        assert_eq!(plan_at(&seats, 4, 24.), [1., 7., 12.]);
    }
}
