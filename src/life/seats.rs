//! JS3AP `_isu` markers locate the feet, not the cushion. They include both
//! sides of sofas and seats facing out from the edges of raised mattresses.
use super::{error, forward, horizontal, yaw, Action, Activity, Atlas, Kind, Nav, Reservations, Result, Rules, World};
use glam::Vec3;

// SX sitting clip 6 places the hips 3.7 units behind the feet on a surface
// about five units high. The same transform applies to unmarked bed edges.
const HIP_BACK: f32 = 3.7;
const SEAT_HEIGHT: f32 = 5.;

#[derive(Clone, Copy)]
enum Surface { Chair, Sofa, Bed(usize) }

#[derive(Clone, Copy)]
struct Seat {
    index: usize,
    feet: Vec3,
    yaw: f32,
    surface: Surface,
}

fn surface(nav: &Nav, i: usize, hips: Vec3) -> Surface {
    let a = &nav.anchors[i];
    for &(j, _, _) in &nav.beds {
        let Some((lo, hi)) = nav.bed_bounds(j) else { continue };
        if (nav.anchors[j].pos.y - hips.y).abs() < 1.
            && horizontal(hips - hips.clamp(lo, hi)).length_squared() < 1. {
            return Surface::Bed(j);
        }
    }
    // The room tables use the lounge-seat bit even when the name is just
    // `_isu05_s` / `_isu05_a`. Dining chairs do not carry this bit.
    if a.name.contains("sofa") || (a.flags & 0x0400_0000 != 0 && (a.name.ends_with("_s") || a.name.ends_with("_a"))) {
        Surface::Sofa
    } else { Surface::Chair }
}

impl Seat {
    fn clear(self, nav: &Nav, from: Vec3, hips: Vec3) -> bool {
        let feet = self.feet;
        let on_bed = matches!(self.surface, Surface::Bed(_)) && (from.y - hips.y).abs() < 1.
            && nav.on_mattress(from);
        if !on_bed && (feet.y - from.y).abs() > 2. { return false; }
        if !nav.floors.is_empty() && [from, feet].into_iter().any(|p| {
            nav.floor(p).is_none_or(|y| (p.y - y).abs() > 1.)
                || nav.ray(p + Vec3::Y * 0.25, Vec3::Y * 12.) < 1.
        }) { return false; }

        // A dining marker can be less than a unit from the table and a sofa
        // marker lies on the rim of its collider. Test the actual torso, not
        // a standing cylinder at the marker. Never cross a partition behind it.
        let chest = Vec3::Y * 10.;
        if !nav.body_clear(hips + Vec3::Y * 0.5, 1.6, 10.)
            || !nav.clear(feet + Vec3::Y * 5., hips)
            || nav.ray(from + chest, feet - from) < 1. { return false; }
        // The sofa's own low back (9.3 in the living room) is not a wall.
        // Keep the lower sight test for an intervening rail in the aisle.
        let behind = (from - feet).dot(forward(self.yaw)) < 0.;
        on_bed || (matches!(self.surface, Surface::Sofa) && behind)
            || nav.ray(from + Vec3::Y * 5., feet - from) >= 1.
    }

    fn busy(self, nav: &Nav, book: &Reservations, area: u32) -> bool {
        if book.busy(area, self.feet, None) { return true; }
        let Surface::Bed(index) = self.surface else { return false };
        // A sleeping actor is reserved at the lying root, not at the edge.
        // The centre and two side slots share the same physical mattress.
        let bounds = nav.bed_bounds(index);
        nav.beds.iter().any(|&(i, _, _)| nav.bed_bounds(i) == bounds
            && book.busy(area, nav.anchors[i].pos, None))
    }
}

impl World {
    fn seat_target(&self, nav: &Nav, r: &Rules, edges: bool) -> Option<(Seat, bool)> {
        if self.player.activity.fixed() || self.hug.is_some() || self.floor_partner.is_some() { return None; }
        let from = self.player.pos;
        let reach = r.interaction_range;
        let mut book = None;
        let mut best = None;
        let mut score = (true, f32::INFINITY);
        let mut consider = |seat: Seat, hips: Vec3| {
            let d = horizontal(seat.feet - from).length_squared().min(horizontal(hips - from).length_squared());
            let range = if matches!(seat.surface, Surface::Sofa) { reach + 1.6 } else { reach };
            if d > range * range || (!score.0 && d >= score.1) || !seat.clear(nav, from, hips) { return; }
            let book = book.get_or_insert_with(|| Reservations::local(self, nav));
            // A walker has no reservation, but can still be standing where
            // the seated torso would go, or directly on the foot marker.
            let busy = seat.busy(nav, book, self.player.area) || self.residents.iter().any(|n| {
                let p = &n.who;
                p.area == self.player.area && (p.pos.y - seat.feet.y).abs() <= 2.
                    && (horizontal(p.pos - hips).length_squared() < (1.6 + n.radius()).powi(2)
                        || horizontal(p.pos - seat.feet).length_squared() < 1.)
            });
            if (busy, d) < score {
                best = Some((seat, busy));
                score = (busy, d);
            }
        };
        // Both roles of a pair are real sitting places. Do not require the
        // player to be facing a marker or ignore the nearer companion slot.
        for (index, a) in nav.anchors.iter().enumerate() {
            if a.kind != Kind::Chair || horizontal(a.pos - from).length_squared() > (reach + HIP_BACK + 1.6).powi(2) { continue; }
            let hips = a.pos - forward(a.yaw) * HIP_BACK + Vec3::Y * SEAT_HEIGHT;
            consider(Seat { index, feet: a.pos, yaw: a.yaw, surface: surface(nav, index, hips) }, hips);
        }
        if edges {
            // A sleep slot is not itself a seat. Fill gaps only on a raised
            // mattress with a room floor for the feet, facing out into the room.
            for (n, &(index, _, _)) in nav.beds.iter().enumerate() {
                let Some((lo, hi)) = nav.bed_bounds(index) else { continue };
                if horizontal(from - from.clamp(lo, hi)).length_squared() > (reach + 2.).powi(2)
                    || nav.beds[..n].iter().any(|&(_, l, h)| (l, h) == (lo, hi)) { continue; }
                let center = (lo + hi) * 0.5;
                let half = (hi - lo) * 0.5;
                let inset = (half - Vec3::splat(2.5)).max(Vec3::ZERO);
                let near = from.clamp(center - inset, center + inset);
                let top = nav.anchors[index].pos.y;
                for dir in [Vec3::X, -Vec3::X, Vec3::Z, -Vec3::Z] {
                    let edge = near + dir * (half.dot(dir.abs()) - (near - center).dot(dir));
                    // The action box can be inset from the tread. Follow it
                    // out to the first floor with the hips still supported.
                    for offset in [1.8, 3.6, 5.4, 7.2] {
                        let mut feet = (edge + dir * offset).with_y(top - SEAT_HEIGHT);
                        if !nav.floors.is_empty() {
                            let Some(y) = nav.floor(feet) else { continue };
                            if (y - feet.y).abs() > 1. { continue; }
                            feet.y = y;
                        } else if (feet.y - from.y).abs() > 1. { break; }
                        let hips = nav.ground((feet - dir * HIP_BACK).with_y(top));
                        if !nav.floors.is_empty() && !nav.on_mattress(hips) { break; }
                        if nav.anchors.iter().any(|a| a.kind == Kind::Chair && a.pos.distance_squared(feet) < 16.) { break; }
                        consider(Seat { index, feet, yaw: yaw(dir), surface: Surface::Bed(index) }, hips);
                        break;
                    }
                }
            }
        }
        best
    }

    // F keeps the dedicated sleep semantics of bed markers. Real `_isu`
    // seats compete with the other facilities just as they do for O.
    pub(super) fn chair_target(&self, nav: &Nav, r: &Rules) -> Option<(usize, bool)> {
        self.seat_target(nav, r, false).map(|(seat, busy)| (seat.index, busy))
    }

    pub fn nearby_seat(&self, nav: &Nav, r: &Rules) -> Option<&'static str> {
        let (seat, false) = self.seat_target(nav, r, true)? else { return None };
        Some(match seat.surface {
            Surface::Chair => "坐到椅子", Surface::Sofa => "坐到沙发", Surface::Bed(_) => "坐到床边",
        })
    }

    pub fn sit_nearby(&mut self, atlas: &Atlas, r: &Rules) -> Result<Action> {
        let nav = atlas.maps.get(&self.player.area).ok_or_else(|| error("地图不可用"))?;
        let (seat, busy) = self.seat_target(nav, r, true).ok_or_else(|| error("请先起身、结束互动并靠近座位"))?;
        self.occupy_seat(seat.feet, seat.yaw, busy)
    }

    pub(super) fn occupy_seat(&mut self, feet: Vec3, angle: f32, busy: bool) -> Result<Action> {
        if busy { return Err(error("座位正在使用或已有住户预订")); }
        self.hands = None;
        self.social.invite = None;
        self.player.return_to = Some(self.player.pos);
        self.player.pos = feet;
        self.player.yaw = angle;
        self.player.activity = Activity::Sit;
        Ok(Action::Seat)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{library::Library, nav::{Anchor, Triangle}, world::Input};

    fn room(kind: Kind, pos: Vec3) -> (World, Atlas, Rules) {
        let mut nav = Nav::default();
        nav.anchors.push(Anchor { name: "seat".into(), pos, yaw: 0., kind, other: Vec3::ZERO, arrival_yaw: 0., flags: 0 });
        let mut atlas = Atlas::default();
        atlas.maps.insert(4, nav);
        let mut w = World::new(&Library::default(), &atlas).unwrap();
        w.player.pos = Vec3::ZERO;
        (w, atlas, Rules::default())
    }

    fn partition(nav: &mut Nav, z: f32) {
        let a = Vec3::new(-20., 0., z);
        let b = Vec3::new(20., 0., z);
        let up = Vec3::Y * 24.;
        nav.walls.extend([Triangle([a, b, a + up]), Triangle([a + up, b, b + up])]);
    }

    #[test]
    fn chair_from_all_directions_returns_to_approach() -> Result<()> {
        let feet = Vec3::Z * 6.;
        let (mut w, atlas, r) = room(Kind::Chair, feet);
        let nav = &atlas.maps[&4];
        for i in 0..16 {
            let angle = i as f32 * std::f32::consts::TAU / 16.;
            let start = feet + forward(angle) * 7.;
            w.player.pos = start;
            w.player.yaw = angle;
            assert_eq!(w.nearby_seat(nav, &r), Some("坐到椅子"));
            assert_eq!(w.sit_nearby(&atlas, &r)?, Action::Seat);
            assert_eq!((w.player.activity, w.player.pos, w.player.yaw), (Activity::Sit, feet, 0.));
            assert_eq!(w.nearby_seat(nav, &r), None);
            assert_eq!(w.use_environment(&atlas, &r)?, Action::Stand);
            assert_eq!(w.player.pos, start);
        }
        let start = w.player.pos;
        assert_eq!(w.use_environment(&atlas, &r)?, Action::Seat);
        w.tick(&atlas, &r, Input { direction: Vec3::X, ..Default::default() }, 0.05);
        assert!(w.player.pos.x > start.x && !w.player.activity.fixed() && w.player.return_to.is_none());
        Ok(())
    }

    #[test]
    fn wall_separate_storey_and_blocked_torso_hide_the_prompt() {
        let (mut w, mut atlas, r) = room(Kind::Chair, Vec3::Z * 8.);
        for z in [2., 5., 9.] {
            let nav = atlas.maps.get_mut(&4).unwrap();
            nav.walls.clear();
            partition(nav, z);
            if z == 9. { nav.anchors[0].yaw = std::f32::consts::PI; }
            assert_eq!(w.nearby_seat(nav, &r), None);
            assert!(w.sit_nearby(&atlas, &r).is_err());
            assert_eq!(w.player.pos, Vec3::ZERO);
        }
        let nav = atlas.maps.get_mut(&4).unwrap();
        nav.walls.clear();
        nav.anchors[0].pos.y = 5.;
        assert_eq!(w.nearby_seat(nav, &r), None);
        assert!(w.sit_nearby(&atlas, &r).is_err());
    }

    #[test]
    fn edge_without_chair_faces_the_room_and_preserves_sleep() -> Result<()> {
        let (mut w, mut atlas, r) = room(Kind::Bed, Vec3::new(0., 5., 15.));
        let nav = atlas.maps.get_mut(&4).unwrap();
        nav.beds.push((0, Vec3::new(-8., 4., 5.), Vec3::new(8., 7., 25.)));
        assert_eq!(w.nearby_seat(nav, &r), Some("坐到床边"));
        assert_eq!(w.sit_nearby(&atlas, &r)?, Action::Seat);
        assert!(forward(w.player.yaw).dot(-Vec3::Z) > 0.99);
        assert!(w.player.pos.z < 5. && w.player.pos.y == 0. && w.player.pos.z + HIP_BACK > 5.);
        assert_eq!(w.use_environment(&atlas, &r)?, Action::Stand);
        assert_eq!(w.player.pos, Vec3::ZERO);
        assert_eq!(w.use_environment(&atlas, &r)?, Action::Bed);
        assert_eq!(w.use_environment(&atlas, &r)?, Action::Stand);
        let nav = atlas.maps.get_mut(&4).unwrap();
        partition(nav, 2.);
        assert_eq!(w.nearby_seat(nav, &r), None);
        assert!(w.sit_nearby(&atlas, &r).is_err());
        Ok(())
    }

    #[test]
    #[ignore = "requires the local JS3 installation"]
    fn installed_chairs_sofas_beds_and_live_reservations() -> Result<()> {
        let root = std::env::var("RGSN3_ROOT").unwrap_or_else(|_| crate::DEFAULT_ROOT.into());
        let lib = Library::open(std::path::Path::new(&root))?;
        let mut atlas = Atlas::default();
        for area in [4, 6, 46] { atlas.maps.insert(area, Nav::load(&lib, lib.location(area)?)?); }
        let mut w = World::new(&lib, &atlas)?;
        let r = Rules::default();
        for (area, x, z, label, marker) in [
            (4, -5., 0., "坐到椅子", "mj02_n_isu03"),
            (4, 15.5, 35., "坐到沙发", "mj02_n_isu05_s"),
            (4, 20.5, 35., "坐到沙发", "mj02_n_isu05_a"),
            (4, 15.5, 17., "坐到沙发", "mj02_n_isu05_s"),
            (6, 26., 7., "坐到床边", "mh01_n_isu02_s"),
        ] {
            let nav = &atlas.maps[&area];
            let start = nav.ground(Vec3::new(x, 0., z));
            let a = nav.anchors.iter().find(|a| a.name == marker).unwrap();
            w.player.area = area;
            w.player.pos = start;
            w.player.yaw = yaw(start - a.pos);
            assert_eq!(w.nearby_seat(nav, &r), Some(label), "{marker} at {start:?}");
            assert_eq!(w.sit_nearby(&atlas, &r)?, Action::Seat);
            assert_eq!((w.player.activity, w.player.pos, w.player.yaw), (Activity::Sit, a.pos, a.yaw));
            assert_eq!(w.use_environment(&atlas, &r)?, Action::Stand);
            assert_eq!(w.player.pos, start);
            assert_eq!(w.use_environment(&atlas, &r)?, Action::Seat);
            assert_eq!(w.player.pos, a.pos);
            assert_eq!(w.use_environment(&atlas, &r)?, Action::Stand);
        }
        let nav = &atlas.maps[&4];
        w.player.area = 4;
        w.player.pos = Vec3::new(15.5, 0., 35.);
        let first = nav.anchors.iter().position(|a| a.name == "mj02_n_isu05_s").unwrap();
        w.residents[0].task = Some((4, first));
        assert_eq!(w.sit_nearby(&atlas, &r)?, Action::Seat);
        assert_eq!(w.player.pos, nav.anchors.iter().find(|a| a.name == "mj02_n_isu05_a").unwrap().pos);
        assert_eq!(w.use_environment(&atlas, &r)?, Action::Stand);

        let nav = &atlas.maps[&6];
        w.player.area = 6;
        w.player.pos = Vec3::new(26., 0., 7.);
        let center = nav.anchors.iter().position(|a| a.name == "mh01_n_sleep01").unwrap();
        w.residents[0].task = Some((6, center));
        assert_eq!(w.nearby_seat(nav, &r), None);
        assert!(w.sit_nearby(&atlas, &r).is_err());
        w.residents[0].task = None;
        assert_eq!(w.use_bed(&atlas, &r)?, Action::Bed);
        assert_eq!(w.use_environment(&atlas, &r)?, Action::Stand);

        let nav = &atlas.maps[&46];
        w.player.area = 46;
        w.player.pos = nav.ground(Vec3::new(30., 0., -45.));
        assert_eq!(w.nearby_seat(nav, &r), Some("坐到床边"));
        assert_eq!(w.sit_nearby(&atlas, &r)?, Action::Seat);
        assert!(w.player.pos.y.abs() < 0.1);
        assert!(nav.on_mattress(nav.ground(w.player.pos - forward(w.player.yaw) * HIP_BACK + Vec3::Y * SEAT_HEIGHT)));
        Ok(())
    }
}
