//! Sleep markers describe lying poses. Only a physical tread with standing
//! clearance can also be used as a walking destination.
//! JS3AP gives the same mattress bounds to its centre, left and right slots.
use super::Reservations;
use crate::{
    error, nav::{Kind, Nav, forward, horizontal, STANDING_HEIGHT},
    world::{Action, Activity, Atlas, Person, Rules, World}, Result,
};
use glam::Vec3;
use std::{cmp::Reverse, collections::{BinaryHeap, HashMap, VecDeque}};

fn bounds(nav: &Nav, index: usize) -> (Vec3, Vec3) {
    let a = &nav.anchors[index];
    if let Some(bounds) = nav.bed_bounds(index) { return bounds; }
    let axis = forward(a.yaw).abs();
    let half = axis * 10. + Vec3::Y.cross(axis).abs() * 6.;
    (a.pos - half, a.pos + half)
}

// Look over the low edge of the mattress, never through a room partition.
fn visible(nav: &Nav, feet: Vec3, bed: Vec3) -> bool {
    let level = feet.y.max(bed.y - 2.);
    nav.clear(feet.with_y(level), bed.with_y(level))
}

pub(crate) fn reachable(nav: &Nav, index: usize, feet: Vec3, reach: f32) -> bool {
    let bed = nav.anchors[index].pos;
    let dy = bed.y - feet.y;
    if !(-2.0..=10.5).contains(&dy) || horizontal(bed - feet).length_squared() > 26. * 26. {
        return false;
    }
    let (lo, hi) = bounds(nav, index);
    let edge = feet.clamp(lo, hi).with_y(feet.y);
    let gap = (edge - feet).length_squared();
    if gap > reach * reach { return false; }
    // Raise the sight line only at the mattress, not across furniture on
    // the way there. Stop just short of the bed's own perimeter collider.
    if gap > 1. && !nav.clear(feet, edge + (feet - edge).normalize() * 0.5) { return false; }
    if !nav.floors.is_empty() {
        if nav.floor(feet).is_none_or(|y| (y - feet.y).abs() > 1.) { return false; }
        // A high bed can stand on the room floor, but a floor above the
        // caller is not a mattress. Check the column over their feet too.
        if dy > 2. && nav.ray(feet + Vec3::Y * 0.5, Vec3::Y * dy) < 1. { return false; }
        if nav.floor(bed).is_none_or(|y| (bed.y - y).abs() > 10.5 || y < feet.y - 2.) { return false; }
    }
    visible(nav, feet, bed) && nav.body_clear(bed + Vec3::Y * 0.25, 1.6, 4.)
}

fn standing_slot(nav: &Nav, index: usize, radius: f32) -> Option<Vec3> {
    let bed = nav.anchors[index].pos;
    let top = nav.ground(bed);
    ((top.y - bed.y).abs() <= 0.6 && nav.on_mattress(top)
        && nav.body_clear(top, radius, STANDING_HEIGHT)).then_some(top)
}

pub(crate) fn approach(nav: &Nav, index: usize, from: Vec3, radius: f32) -> Vec3 {
    standing_slot(nav, index, radius)
        .or_else(|| bedside_point(nav, index, from, radius, false))
        .unwrap_or(nav.anchors[index].pos)
}

pub(crate) fn ready(nav: &Nav, index: usize, feet: Vec3, radius: f32, reach: f32) -> bool {
    let bed = nav.anchors[index].pos;
    if horizontal(bed - feet).length_squared() > 26. * 26. { return false; }
    // On a real bed, walk to the reserved side before aligning the lying
    // pose. A low, non-walkable prop still needs the bedside interaction.
    if let Some(top) = standing_slot(nav, index, radius) {
        if top.distance_squared(feet) > 3.5 * 3.5 || !nav.walk_clear_for(feet, top, radius) {
            return false;
        }
    }
    reachable(nav, index, feet, reach)
}

// A facing offset can drop off the mattress or land against a headboard.
// Meet on the caller's level, favouring the side nearest the approaching
// resident, so the last steps don't take her through the caller.
pub(crate) fn meeting_point(nav: &Nav, player: Vec3, from: Vec3, radius: f32, reach: f32) -> Vec3 {
    let heading = crate::nav::yaw(from - player);
    let spacing = (radius + super::PLAYER_RADIUS + 0.5).min(reach);
    for turn in [0., 1., -1., 2., -2., 3., -3., 4.] {
        let goal = player + forward(heading + turn * std::f32::consts::FRAC_PI_4) * spacing;
        if let Some(at) = nav.walk_segment(player, goal, radius) {
            if (at.y - player.y).abs() <= 1. { return at; }
        }
    }
    player
}

// The authored paths often stop at an aisle; some add-ons even reuse
// another room's node table. Validate the connectors as well as the route.
// Only a broken route needs the bounded local search around furniture.
pub(crate) fn route(nav: &Nav, start: Vec3, target: Vec3, radius: f32) -> VecDeque<Vec3> {
    if nav.walk_clear_for(start, target, radius) { return VecDeque::from([target]); }
    let authored = nav.routes.path(start, target);
    if authored.len() > 1 && std::iter::once(&start).chain(&authored).zip(&authored)
        .all(|(&a, &b)| nav.walk_clear_for(a, b, radius)) {
        return authored.into();
    }
    // A* on supported strides, not on the bed's axis-aligned box. Keep
    // separate cells for overlapping levels and finish with a clear walk.
    let stride = 2.5;
    let mut open = BinaryHeap::from([Reverse((0, 0, 0, 0, 0))]);
    let mut visits = HashMap::from([((0, 0, 0), (start, 0, None))]);
    while let Some(Reverse((_, cost, x, z, level))) = open.pop() {
        let key = (x, z, level);
        let (at, best, _) = visits[&key];
        if cost != best { continue; }
        if key != (0, 0, 0) && nav.walk_clear_for(at, target, radius) {
            let mut path = VecDeque::from([target]);
            let mut node = key;
            while let (point, _, Some(parent)) = visits[&node] {
                path.push_front(point);
                node = parent;
            }
            return path;
        }
        if visits.len() >= 512 { break; }
        for (dx, dz) in [(1,0),(-1,0),(0,1),(0,-1),(1,1),(1,-1),(-1,1),(-1,-1)] {
            let next = at + Vec3::new(dx as f32, 0., dz as f32) * stride;
            let Some(p) = nav.walk_segment(at, next, radius) else { continue; };
            let cell = (x + dx, z + dz, ((p.y - start.y) / stride).round() as i32);
            let distance = cost + if dx == 0 || dz == 0 { 10 } else { 14 };
            if visits.get(&cell).is_some_and(|&(_, old, _)| old <= distance) { continue; }
            visits.insert(cell, (p, distance, Some(key)));
            let estimate = (horizontal(target - p).length() * (10. / stride)) as i32;
            open.push(Reverse((distance + estimate, distance, cell.0, cell.1, cell.2)));
        }
    }
    // Do not snap to an unreachable destination. Let normal stuck handling
    // retry or release the reservation if the last leg really is blocked.
    authored.into()
}

fn bedside_point(nav: &Nav, index: usize, from: Vec3, radius: f32, waking: bool) -> Option<Vec3> {
    let (lo, hi) = bounds(nav, index);
    let centre = (lo + hi) * 0.5;
    let inset = radius + 0.5;
    let mut best = None;
    let mut score = (true, f32::INFINITY);
    for mut point in [
        centre.with_x(lo.x - inset), centre.with_x(hi.x + inset),
        centre.with_z(lo.z - inset), centre.with_z(hi.z + inset),
    ] {
        let d = horizontal(point - from).length_squared();
        if d >= score.1 && !score.0 { continue; }
        point.y = nav.anchors[index].pos.y - 5.;
        if let Some(y) = nav.floor(point) { point.y = y; }
        else if nav.floors.is_empty() { point.y = from.y; }
        else { continue; }
        // Some markers are inset: even a point outside the box can still
        // be on the mattress. Prefer a clear room-side exit when waking.
        let rank = (waking && nav.on_mattress(point), d);
        if rank < score && nav.body_clear(point, radius, STANDING_HEIGHT)
            && reachable(nav, index, point, inset + 0.1) {
            best = Some(point);
            score = rank;
        }
    }
    best
}

pub(crate) fn return_position(nav: &Nav, index: usize, from: Vec3, radius: f32) -> Vec3 {
    let (lo, hi) = bounds(nav, index);
    // Keep the departure spot unless the actor went to sleep on the bed.
    if !nav.floors.is_empty() && (from.y - nav.anchors[index].pos.y).abs() < 1.
        && (horizontal(from.clamp(lo, hi) - from).length_squared() < 0.01 || nav.on_mattress(from))
    {
        if let Some(edge) = bedside_point(nav, index, from, radius, true) { return edge; }
    }
    nav.travel(from, Vec3::ZERO, radius)
}

impl World {
    /// A free slot beats a busy one. A resident's own pending reservation
    /// beats both, but never a different occupant of the same physical slot.
    fn bed_choice(&self, nav: &Nav, r: &Rules, who: &Person, guest: Option<usize>) -> Option<(usize, bool)> {
        let mut book = None;
        let task = guest.and_then(|i| self.residents[i].task);
        let mut best = None;
        let mut score = (true, f32::INFINITY);
        let reach = (r.interaction_range * 0.5).min(6.);
        for (index, a) in nav.anchors.iter().enumerate() {
            if a.kind != Kind::Bed { continue; }
            if !reachable(nav, index, who.pos, reach) {
                // A nearby resident can walk the last few steps when the
                // player is already at the bed. Never extend a pose snap.
                let Some(i) = guest else { continue; };
                if !reachable(nav, index, self.player.pos, reach)
                    || !reachable(nav, index, who.pos, r.conversation_range)
                    || standing_slot(nav, index, self.residents[i].radius()).is_none() { continue; }
            }
            let busy = book.get_or_insert_with(|| Reservations::local(self, nav)).busy(who.area, a.pos, guest)
                || guest.is_some_and(|i| a.pos.distance(self.player.pos) < super::PLAYER_RADIUS + self.residents[i].radius());
            if !busy && task == Some((who.area, index)) { return Some((index, false)); }
            let d = a.pos - who.pos;
            let rank = (busy, d.length() - 2. * horizontal(d).normalize_or_zero().dot(forward(who.yaw)));
            if rank < score {
                score = rank;
                best = Some((index, busy));
            }
        }
        best
    }

    pub(crate) fn player_bed(&self, nav: &Nav, r: &Rules) -> Option<(usize, bool)> {
        if self.player.activity.fixed() || self.hug.is_some() { return None; }
        self.bed_choice(nav, r, &self.player, None)
    }

    pub fn near_bed(&self, atlas: &Atlas, r: &Rules) -> bool {
        atlas.maps.get(&self.player.area).is_some_and(|nav| self.player_bed(nav, r).is_some())
    }

    pub(crate) fn occupy_bed(&mut self, nav: &Nav, index: usize, busy: bool) -> Result<Action> {
        if busy { return Err(error("附近的床位正在使用或已有住户预订")); }
        self.hands = None;
        self.social.invite = None;
        let position = return_position(nav, index, self.player.pos, super::PLAYER_RADIUS);
        self.player.use_anchor(&nav.anchors[index], Activity::Rest);
        self.player.return_to = Some(position);
        Ok(Action::Bed)
    }

    pub fn use_bed(&mut self, atlas: &Atlas, r: &Rules) -> Result<Action> {
        let nav = atlas.maps.get(&self.player.area).ok_or_else(|| error("地图不可用"))?;
        let (index, busy) = self.player_bed(nav, r).ok_or_else(|| error("请先起身、结束互动并走到床边"))?;
        self.occupy_bed(nav, index, busy)
    }

    fn resident_bed<'a>(&self, atlas: &'a Atlas, r: &Rules) -> std::result::Result<(&'a Nav, usize), &'static str> {
        let n = self.npc().ok_or("请先选择住户")?;
        let p = &self.player;
        if self.hug.is_some() || self.floor_partner.is_some() || (p.activity.fixed() && p.activity != Activity::Rest) {
            return Err("请先结束当前互动");
        }
        if n.who.infant(){return Err("宝宝在妈妈身边休息")}
        if n.who.activity.fixed() || matches!(n.who.activity, Activity::Trip | Activity::TripRecover) || n.needs.bladder >= 76. {
            return Err("她正在忙，请稍后再试");
        }
        let nav = atlas.maps.get(&p.area).ok_or("地图不可用")?;
        let close = if p.activity == Activity::Rest {
            p.area == n.who.area && horizontal(p.pos - n.who.pos).length() < r.conversation_range
                && nav.anchors.iter().enumerate().any(|(i, a)| {
                    a.kind == Kind::Bed && a.pos.distance_squared(p.pos) < 0.01
                        && reachable(nav, i, n.who.pos, r.conversation_range)
                })
        } else {
            self.in_reach(atlas, r, self.selected) && ((p.pos.y - n.who.pos.y).abs() <= 3.
                || ((nav.on_mattress(p.pos) || nav.on_mattress(n.who.pos))
                    && nav.walk_clear_for(n.who.pos, p.pos, n.radius())))
        };
        if !close { return Err("请靠近同层、无遮挡的住户"); }
        let (index, busy) = self.bed_choice(nav, r, &n.who, Some(self.selected)).ok_or("请让她先走到床边")?;
        if busy { return Err("她身边的床位正在使用或已有住户预订"); }
        Ok((nav, index))
    }

    pub fn resident_bed_nearby(&self, atlas: &Atlas, r: &Rules) -> bool {
        self.resident_bed(atlas, r).is_ok()
    }

    pub fn sleep_resident(&mut self, atlas: &Atlas, r: &Rules) -> Result<String> {
        let (nav, index) = self.resident_bed(atlas, r).map_err(error)?;
        let i = self.selected;
        if self.hands == Some(i) { self.hands = None; }
        if self.social.invite.as_ref().is_some_and(|inv| inv.from == i) { self.social.invite = None; }
        let n = &mut self.residents[i];
        n.redirect();
        n.called = false;
        n.following = false;
        let line = if ready(nav, index, n.who.pos, n.radius(), (r.interaction_range * 0.5).min(6.)) {
            n.arrive(nav, index, self.minutes);
            format!("{}躺到床上睡着了", n.who.name)
        } else {
            n.task = Some((n.who.area, index));
            format!("{}正走到床上休息", n.who.name)
        };
        n.remember(line.clone());
        self.social.record(self.minutes, line.clone());
        Ok(line)
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::{
        library::Library, nav::{Anchor, Triangle}, world::{Appearance, Input, Interact, Needs, Npc, Temper},
    };

    fn panel(nav: &mut Nav, z: f32, height: f32) {
        let a = Vec3::new(-30., 0., z);
        let b = Vec3::new(30., 0., z);
        let up = Vec3::Y * height;
        nav.walls.extend([Triangle([a, b, a + up]), Triangle([a + up, b, b + up])]);
    }

    fn bedside() -> (World, Atlas, Rules) {
        let mut nav = Nav::default();
        nav.anchors.push(Anchor {
            kind: Kind::Bed, name: "room_n_sleep01".into(), pos: Vec3::new(0., 5., 15.),
            yaw: 0., other: Vec3::ZERO, arrival_yaw: 0., flags: 4099,
        });
        nav.beds.push((0, Vec3::new(-8., 4., 5.), Vec3::new(8., 7., 25.)));
        panel(&mut nav, 5., 7.);
        let mut atlas = Atlas::default();
        atlas.maps.insert(4, nav);
        let mut w = World::new(&Library::default(), &atlas).unwrap();
        w.player.pos = Vec3::Z;
        w.residents.push(Npc {
            who: Person::new("小夏".into(), 4, Vec3::new(4.5, 0., 1.), 0.),
            look: Appearance::default(), needs: Needs::default(), friendship: 100., affection: 0.,
            jealousy: 0., desire: 0., temper: Temper::Calm, home: 4, voice: 0, outfits: Default::default(),
            styles: Default::default(), active_outfit: None, dropped: vec![], habits: Default::default(),
            milestones: 0, origin: None, last_chat: -100., following: false, called: false, memory: vec![],
            task: None, until: 0., path: Default::default(), delay: 0., stuck: 0., reaction: None,
            trip_wait: 0., trip_seconds: 0.,
        });
        (w, atlas, Rules::default())
    }

    pub(in crate::life) fn raised_room() -> (World, Atlas, Rules) {
        let (w, mut atlas, mut r) = bedside();
        r.social.enabled = false;
        let nav = atlas.maps.get_mut(&4).unwrap();
        nav.walls.clear();
        for (x0, x1, z0, z1, y) in [(-42., 42., -42., 42., 0.), (-8., 8., 5., 25., 5.)] {
            let [a, b, c, d] = [(x0, z0), (x0, z1), (x1, z1), (x1, z0)]
                .map(|(x, z)| Vec3::new(x, y, z));
            nav.floors.extend([Triangle([a, b, c]), Triangle([a, c, d])]);
        }
        (w, atlas, r)
    }

    #[test]
    fn resident_walks_around_corner_onto_bed_and_answers_from_room() -> Result<()> {
        let (mut w, mut atlas, r) = raised_room();
        let nav = atlas.maps.get_mut(&4).unwrap();
        let corner = Vec3::new(3., 0., -6.);
        for end in [Vec3::new(-18., 0., -6.), Vec3::new(3., 0., 3.)] {
            let up = Vec3::Y * 22.;
            nav.walls.extend([Triangle([corner, end, corner + up]), Triangle([end, end + up, corner + up])]);
        }
        let start = -Vec3::Z * 18.;
        w.player.pos = start - Vec3::X * 10.;
        w.residents[0].who.pos = start;
        w.residents[0].needs.fatigue = 90.;
        let nav = &atlas.maps[&4];
        let bed = nav.anchors[0].pos;
        let mut climbed = false;
        for _ in 0..300 {
            let old = w.residents[0].who.pos;
            w.tick(&atlas, &r, Input::default(), 0.025);
            let n = &w.residents[0];
            if n.who.activity == Activity::Rest { break; }
            assert!(horizontal(n.who.pos - old).length() <= r.resident_speed * 0.025 + 0.01);
            assert!(nav.walk_clear_for(old, n.who.pos, n.radius()));
            climbed |= nav.on_mattress(n.who.pos);
        }
        assert!(climbed);
        assert_eq!(w.residents[0].who.activity, Activity::Rest);
        assert_eq!(w.residents[0].who.pos, bed);
        w.minutes = w.residents[0].until;
        w.tick(&atlas, &r, Input::default(), 0.05);
        assert_eq!(w.residents[0].who.pos, bed);
        w.interact(Interact::Call, &atlas, &r)?;
        for _ in 0..300 {
            w.tick(&atlas, &r, Input::default(), 0.025);
            if !w.residents[0].called { break; }
        }
        assert!(!w.residents[0].called && w.check_hug(0, &atlas, &r).is_ok());
        assert_eq!(w.residents[0].who.pos.y, 0.);
        Ok(())
    }

    #[test]
    fn call_at_mattress_edge_requires_the_same_level_and_spacing() -> Result<()> {
        let (mut w, atlas, r) = raised_room();
        w.player.pos = Vec3::new(0., 5., 5.5);
        w.player.yaw = std::f32::consts::PI;
        w.residents[0].who.pos = Vec3::Z * 2.5;
        w.interact(Interact::Call, &atlas, &r)?;
        for _ in 0..90 {
            w.tick(&atlas, &r, Input::default(), 1. / 60.);
            if !w.residents[0].called { break; }
        }
        let n = &w.residents[0];
        assert!(!n.called && n.who.pos.y == 5.);
        assert!(n.who.pos.distance(w.player.pos) >= n.radius() + super::super::PLAYER_RADIUS - 0.01);
        assert!(w.check_hug(0, &atlas, &r).is_ok());
        Ok(())
    }

    #[test]
    fn natural_sleep_does_not_claim_the_slot_under_a_standing_player() {
        let (mut w, atlas, r) = raised_room();
        w.player.pos = atlas.maps[&4].anchors[0].pos;
        w.residents[0].who.pos = Vec3::Z * 2.;
        w.residents[0].needs.fatigue = 99.;
        w.tick(&atlas, &r, Input::default(), 0.05);
        assert!(w.residents[0].task.is_none());
        assert_eq!(w.residents[0].who.activity, Activity::Idle);
        w.player.pos = Vec3::X * 25.;
        for _ in 0..300 {
            w.tick(&atlas, &r, Input::default(), 0.05);
            if w.residents[0].who.activity == Activity::Rest { break; }
        }
        assert_eq!(w.residents[0].who.activity, Activity::Rest);
        assert_eq!(w.residents[0].who.pos, atlas.maps[&4].anchors[0].pos);
    }

    #[test]
    fn sleep_order_walks_to_free_side_and_reserves_it_en_route() -> Result<()> {
        let (mut w, mut atlas, r) = raised_room();
        let nav = atlas.maps.get_mut(&4).unwrap();
        let centre = nav.anchors[0].pos;
        let side = centre + Vec3::X * 5.;
        nav.anchors.push(Anchor { name: "room_n_sleep01_r".into(), pos: side, ..nav.anchors[0].clone() });
        let (_, lo, hi) = nav.beds[0];
        nav.beds.push((1, lo, hi));
        w.player.pos = centre;
        let start = Vec3::Z * 2.;
        w.residents[0].who.pos = start;
        w.residents.push(w.residents[0].clone());
        w.residents[1].who.pos = start - Vec3::X * 5.;
        w.residents[1].delay = 30.;
        w.sleep_resident(&atlas, &r)?;
        assert_eq!(w.residents[0].who.pos, start);
        assert_eq!(w.residents[0].task, Some((4, 1)));
        w.selected = 1;
        assert!(w.sleep_resident(&atlas, &r).is_err());
        for _ in 0..90 {
            w.tick(&atlas, &r, Input::default(), 0.05);
            if w.residents[0].who.activity == Activity::Rest { break; }
        }
        assert_eq!(w.residents[0].who.activity, Activity::Rest);
        assert_eq!(w.residents[0].who.pos, side);
        assert_eq!(w.player.pos, centre);
        assert!(w.sleep_resident(&atlas, &r).is_err());
        Ok(())
    }

    #[test]
    fn selected_resident_claims_own_bed_recovers_and_returns() -> Result<()> {
        let (mut w, atlas, r) = bedside();
        let start = w.residents[0].who.pos;
        let player = w.player.pos;
        let bed = &atlas.maps[&4].anchors[0];
        w.residents.push(w.residents[0].clone());
        w.selected = 1;
        w.residents[0].who.pos = -Vec3::X * 6.;
        w.residents[0].delay = 30.;
        w.residents[1].task = Some((4, 0));
        w.residents[1].needs.fatigue = 61.;
        assert!(w.use_bed(&atlas, &r).is_err());
        assert!(w.resident_bed_nearby(&atlas, &r));
        w.sleep_resident(&atlas, &r)?;
        assert_eq!(w.residents[0].who.activity, Activity::Idle);
        assert_eq!((w.player.pos, w.player.activity), (player, Activity::Idle));
        let n = &w.residents[1];
        assert_eq!((n.who.activity, n.who.pos, n.who.yaw), (Activity::Rest, bed.pos, bed.yaw));
        assert!(n.task.is_none() && n.until > w.minutes);
        assert_eq!(n.who.return_to, Some(start));
        assert!(w.sleep_resident(&atlas, &r).is_err());
        assert!(w.use_environment(&atlas, &r).is_err());
        w.advance(60., &r);
        assert!(w.residents[1].needs.fatigue < 30.);
        w.minutes = w.residents[1].until;
        w.tick(&atlas, &r, Input::default(), 0.05);
        let n = &w.residents[1];
        assert_eq!((n.who.pos, n.who.activity, n.who.return_to), (start, Activity::Idle, None));
        assert_eq!(w.use_environment(&atlas, &r)?, Action::Bed);
        assert_eq!(w.use_environment(&atlas, &r)?, Action::Stand);
        assert_eq!(w.player.pos, player);
        Ok(())
    }

    #[test]
    fn independent_sleep_respects_other_claims_and_player_slot() -> Result<()> {
        let (mut w, mut atlas, r) = bedside();
        w.residents.push(w.residents[0].clone());
        w.residents[1].task = Some((4, 0));
        w.residents[0].following = true;
        w.hands = Some(0);
        assert!(!w.resident_bed_nearby(&atlas, &r));
        assert!(w.sleep_resident(&atlas, &r).is_err());
        assert_eq!(w.hands, Some(0));
        assert!(w.residents[0].following);
        w.residents[1].task = None;
        assert_eq!(w.use_bed(&atlas, &r)?, Action::Bed);
        assert!(w.sleep_resident(&atlas, &r).is_err());
        let nav = atlas.maps.get_mut(&4).unwrap();
        let mut side = nav.anchors[0].clone();
        side.name.push_str("_r");
        side.pos.x = 5.;
        nav.anchors.push(side);
        let (_, lo, hi) = nav.beds[0];
        nav.beds.push((1, lo, hi));
        assert!(w.resident_bed_nearby(&atlas, &r));
        w.sleep_resident(&atlas, &r)?;
        assert_eq!(w.player.pos, atlas.maps[&4].anchors[0].pos);
        assert_eq!(w.residents[0].who.pos, atlas.maps[&4].anchors[1].pos);
        assert!(!w.residents[0].following && w.hug.is_none());
        w.selected = 1;
        assert!(w.sleep_resident(&atlas, &r).is_err());
        Ok(())
    }

    #[test]
    fn wall_wrong_level_and_distant_or_busy_guest_are_rejected() {
        let (mut w, mut atlas, r) = bedside();
        assert!(w.near_bed(&atlas, &r));
        w.residents[0].who.area = 5;
        assert!(w.sleep_resident(&atlas, &r).is_err());
        w.residents[0].who.area = 4;
        w.residents[0].who.activity = Activity::Sit;
        assert!(!w.resident_bed_nearby(&atlas, &r));
        w.residents[0].who.activity = Activity::Idle;
        w.player.pos.z = -18.;
        assert!(w.sleep_resident(&atlas, &r).is_err());
        w.player.pos.z = -10.;
        assert!(!w.near_bed(&atlas, &r));
        assert!(w.resident_bed_nearby(&atlas, &r));
        w.player.pos.z = 1.;
        w.player.pos.y = 20.;
        w.residents[0].who.pos.y = 20.;
        assert!(w.use_bed(&atlas, &r).is_err());
        assert!(w.sleep_resident(&atlas, &r).is_err());
        w.player.pos.y = 0.;
        w.residents[0].who.pos.y = 0.;
        let nav = atlas.maps.get_mut(&4).unwrap();
        let lower = [Vec3::new(-50., 0., -30.), Vec3::new(50., 0., -30.), Vec3::new(0., 0., 50.)];
        nav.floors.extend([Triangle(lower), Triangle(lower.map(|p| p + Vec3::Y * 5.))]);
        assert!(!w.near_bed(&atlas, &r));
        assert!(!w.resident_bed_nearby(&atlas, &r));
        let nav = atlas.maps.get_mut(&4).unwrap();
        nav.floors.clear();
        panel(nav, 4., 22.);
        assert!(w.use_bed(&atlas, &r).is_err());
        assert!(w.sleep_resident(&atlas, &r).is_err());
        assert_eq!(w.residents[0].who.activity, Activity::Idle);
    }

    #[test]
    fn furniture_keeps_f_priority_and_dedicated_bed_bypasses_it() -> Result<()> {
        let (mut w, mut atlas, r) = bedside();
        let nav = atlas.maps.get_mut(&4).unwrap();
        nav.anchors.push(Anchor { name: "room_n_isu01".into(), pos: Vec3::X * 4., kind: Kind::Chair,
            ..nav.anchors[0].clone() });
        assert_eq!(w.use_environment(&atlas, &r)?, Action::Seat);
        assert_eq!(w.use_environment(&atlas, &r)?, Action::Stand);
        assert_eq!(w.use_bed(&atlas, &r)?, Action::Bed);
        Ok(())
    }

    #[test]
    fn waking_on_an_inset_mattress_keeps_a_room_floor_fallback() -> Result<()> {
        let (mut w, mut atlas, r) = bedside();
        w.residents.clear();
        let nav = atlas.maps.get_mut(&4).unwrap();
        nav.walls.clear();
        // The left edge extends beyond both the sleep box and its nearest
        // nominal bedside point. Only the opposite side has a room floor.
        for (left, right, y) in [(-11., 8., 5.), (8., 30., 0.)] {
            let [a, b, c, d] = [(left, 5.), (left, 25.), (right, 25.), (right, 5.)]
                .map(|(x, z)| Vec3::new(x, y, z));
            nav.floors.extend([Triangle([a, b, c]), Triangle([a, c, d])]);
        }
        w.player.pos = Vec3::new(-9.5, 5., 15.);
        assert_eq!(w.use_bed(&atlas, &r)?, Action::Bed);
        assert!(w.player.return_to.is_some_and(|p| p.x > 10. && p.y == 0.));
        assert_eq!(w.use_environment(&atlas, &r)?, Action::Stand);
        assert_eq!(w.player.pos, atlas.maps[&4].anchors[0].pos);
        Ok(())
    }

    #[test]
    fn natural_sleep_stops_on_near_side_of_low_collider() {
        let (mut w, atlas, r) = bedside();
        w.player.pos = Vec3::X * 20.;
        w.residents[0].who.pos = -Vec3::Z * 16.;
        w.residents[0].needs.fatigue = 98.;
        for _ in 0..50 {
            w.tick(&atlas, &r, Input::default(), 0.05);
            if w.residents[0].who.activity == Activity::Rest { break; }
        }
        let n = &w.residents[0];
        assert_eq!(n.who.activity, Activity::Rest);
        assert!(n.who.return_to.is_some_and(|p| p.z > 1. && p.z < 3.2));
        assert_eq!(n.who.pos, atlas.maps[&4].anchors[0].pos);
    }

    #[test]
    fn sprint_stops_at_idle_actor_allows_sliding_and_separation() {
        let (mut w, mut atlas, r) = bedside();
        atlas.maps.get_mut(&4).unwrap().walls.clear();
        let fixed = Vec3::Z * 8.;
        w.residents[0].who.pos = fixed;
        w.residents[0].delay = 10.;
        let sprint = Input { direction: Vec3::Z, sprint: true, walk: false };
        w.tick(&atlas, &r, sprint, 0.45);
        assert_eq!(w.residents[0].who.pos, fixed);
        assert!(w.player.pos.z < fixed.z && w.player.pos.distance(fixed) >= 3.89);
        assert!(w.check_hug(0, &atlas, &r).is_ok());
        w.tick(&atlas, &r, Input { direction: Vec3::X + Vec3::Z, ..sprint }, 0.05);
        assert!(w.player.pos.x > 1. && w.player.pos.distance(fixed) >= 3.89);
        w.player.pos = fixed - Vec3::Z * 0.2;
        w.tick(&atlas, &r, Input { direction: -Vec3::Z, ..sprint }, 0.12);
        assert!(w.player.pos.z < fixed.z - 4.);
        assert_eq!(w.residents[0].who.pos, fixed);
    }

    #[test]
    fn free_destination_and_entry_do_not_snap_into_wall() {
        let (mut w, mut atlas, r) = bedside();
        let nav = atlas.maps.get_mut(&4).unwrap();
        nav.floors.push(Triangle([Vec3::new(-40., 0., -20.), Vec3::new(40., 0., -20.), Vec3::new(0., 0., 40.)]));
        let target = Vec3::Z * 4.9;
        nav.anchors.push(Anchor { name: "room_n_free01".into(), pos: target, kind: Kind::Free, ..nav.anchors[0].clone() });
        let entry = atlas.entry(4, Some(target), 0);
        assert!(entry.z < 3.4 && atlas.maps[&4].body_clear(entry, 1.68, STANDING_HEIGHT));
        w.residents[0].who.pos = Vec3::Z * 3.;
        w.residents[0].task = Some((4, 1));
        w.tick(&atlas, &r, Input::default(), 0.05);
        let n = &w.residents[0];
        assert!(n.task.is_none() && n.who.pos.z < 3.2);
        assert!(atlas.maps[&4].body_clear(n.who.pos, 1.8, STANDING_HEIGHT));
    }

    #[test]
    #[ignore = "requires the local JS3 installation"]
    fn installed_player_walks_on_and_off_bed_and_sleeps_from_top() -> Result<()> {
        let root = std::env::var("RGSN3_ROOT").unwrap_or_else(|_| crate::DEFAULT_ROOT.into());
        let lib = Library::open(std::path::Path::new(&root))?;
        let mut atlas = Atlas::default();
        atlas.maps.insert(6, Nav::load(&lib, lib.location(6)?)?);
        let nav = &atlas.maps[&6];
        let mut w = World::new(&Library::default(), &atlas)?;
        let r = Rules::default();
        let start = Vec3::new(26., 0., 7.);
        let dt = 1. / 60.;
        for (walk, sprint, direction, frames) in [
            (true, false, Vec3::Z, 60), (false, false, Vec3::Z, 28),
            (false, true, Vec3::Z, 17), (false, true, Vec3::Z - Vec3::X, 17),
        ] {
            w.player.pos = start;
            let input = Input { direction, walk, sprint };
            for _ in 0..frames {
                w.tick(&atlas, &r, input, dt);
                assert!(w.near_bed(&atlas, &r), "lost X prompt at {:?}", w.player.pos);
            }
            let top = w.player.pos;
            assert!(top.z > 15. && (top.y - 5.).abs() < 0.01, "climb: {top:?}");
            for _ in 0..frames {
                w.tick(&atlas, &r, Input { direction: -direction, ..input }, dt);
            }
            assert!(w.player.pos.distance(start) < 0.02, "descent: {:?}", w.player.pos);
        }
        for direction in [Vec3::Z, Vec3::X] {
            for _ in 0..60 {
                w.tick(&atlas, &r, Input { direction, ..Default::default() }, dt);
            }
        }
        let corner = w.player.pos;
        assert!((31.1..31.3).contains(&corner.x) && (25.3..25.5).contains(&corner.z)
            && nav.body_clear(corner, super::super::PLAYER_RADIUS, STANDING_HEIGHT), "walls: {corner:?}");
        assert_eq!(w.use_bed(&atlas, &r)?, Action::Bed);
        assert_eq!(w.use_environment(&atlas, &r)?, Action::Stand);
        let awake = w.player.pos;
        assert!(nav.on_mattress(awake) && nav.body_clear(awake, super::super::PLAYER_RADIUS, STANDING_HEIGHT),
            "wake: {awake:?}");
        Ok(())
    }

    #[test]
    #[ignore = "requires the local JS3 installation"]
    fn installed_walkable_bed_maps() -> Result<()> {
        let root = std::env::var("RGSN3_ROOT").unwrap_or_else(|_| crate::DEFAULT_ROOT.into());
        let lib = Library::open(std::path::Path::new(&root))?;
        let mut walkable = Vec::new();
        let mut marked = 0;
        let radius = super::super::PLAYER_RADIUS;
        for map in lib.maps.values() {
            let actions = lib.bytes(&map.pack, &map.actions)?;
            if !crate::nav::anchors(&actions).iter().any(|a| a.kind == Kind::Bed) { continue; }
            marked += 1;
            let nav = Nav::load(&lib, map)?;
            let round_trip = nav.beds.iter().any(|&(index, _, _)| {
                let bed = nav.anchors[index].pos;
                let top = nav.ground(bed);
                if (top.y - bed.y).abs() > 0.6 || !nav.body_clear(top, radius, STANDING_HEIGHT) {
                    return false;
                }
                [Vec3::X, -Vec3::X, Vec3::Z, -Vec3::Z].into_iter().any(|dir| {
                    let mut p = top;
                    for _ in 0..44 {
                        let next = nav.travel(p, dir, radius);
                        if (next - p).dot(dir) < 0.99 { break; }
                        if p.y - next.y > 3. {
                            let aisle = nav.travel(next, dir * 3., radius);
                            if !nav.body_clear(aisle, radius, STANDING_HEIGHT) { break; }
                            let back = nav.travel(aisle, horizontal(top - aisle), radius);
                            return back.distance(top) < 0.05;
                        }
                        p = next;
                    }
                    false
                })
            });
            if round_trip { walkable.push(map.id); }
        }
        println!("Raised bed round trips: {} / {marked} maps with sleep markers: {walkable:?}", walkable.len());
        assert!(walkable.contains(&6));
        Ok(())
    }

    #[test]
    #[ignore = "requires the local JS3 installation"]
    fn installed_resident_calls_cross_native_and_recovered_mattresses() -> Result<()> {
        let root = std::env::var("RGSN3_ROOT").unwrap_or_else(|_| crate::DEFAULT_ROOT.into());
        let lib = Library::open(std::path::Path::new(&root))?;
        let mut r = Rules::default();
        r.social.enabled = false;
        for (area, x, z) in [(6, 26., -7.), (6, -30., 0.), (7, 17., 9.), (8, -27., 8.),
            (10, 10., 3.), (12, 9., -36.), (27, 20., -9.)] {
            let mut atlas = Atlas::default();
            atlas.maps.insert(area, Nav::load(&lib, lib.location(area)?)?);
            let nav = &atlas.maps[&area];
            let mut w = World::new(&lib, &atlas)?;
            let aisle = nav.ground(Vec3::new(x, 0., z));
            let top = nav.ground(nav.anchors[nav.beds[0].0].pos);
            assert!(nav.on_mattress(top) && !nav.on_mattress(aisle), "{area}: {top:?} {aisle:?}");
            w.residents[0].who.pos = aisle;
            for caller in [top, aisle] {
                w.player.pos = caller;
                w.interact(Interact::Call, &atlas, &r)?;
                for _ in 0..360 {
                    w.tick(&atlas, &r, Input::default(), 1. / 30.);
                    if !w.residents[0].called { break; }
                }
                let n = &w.residents[0];
                assert!(!n.called && w.check_hug(0, &atlas, &r).is_ok(),
                    "map {area}: {:?} could not meet {caller:?}, route {:?}", n.who.pos, n.path);
                assert_eq!(nav.on_mattress(n.who.pos), nav.on_mattress(caller));
                assert!(n.who.pos.distance(caller) >= n.radius() + super::super::PLAYER_RADIUS - 0.01);
            }
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires the local JS3 installation"]
    fn installed_sleep_marker_is_accessible_from_room_floor() -> Result<()> {
        let root = std::env::var("RGSN3_ROOT").unwrap_or_else(|_| crate::DEFAULT_ROOT.into());
        let lib = Library::open(std::path::Path::new(&root))?;
        let mut atlas = Atlas::default();
        atlas.maps.insert(6, Nav::load(&lib, lib.location(6)?)?);
        let nav = &atlas.maps[&6];
        let mut w = World::new(&lib, &atlas)?;
        let r = Rules::default();
        let foot = nav.ground(Vec3::new(9., 0., 20.));
        let side = nav.ground(Vec3::new(21., 0., 7.));
        let centre = nav.anchors.iter().position(|a| a.name == "mh01_n_sleep01").unwrap();
        assert!(nav.beds.iter().any(|&(i, _, _)| i == centre));
        assert!(nav.anchors[centre].pos.distance(foot) > r.interaction_range);
        w.player.pos = foot;
        // mh01_N_isu03_S sits right at the foot of the bed: F must keep
        // selecting that seat while the dedicated X key selects the bed.
        assert_eq!(w.use_environment(&atlas, &r)?, Action::Seat);
        assert_eq!(w.use_environment(&atlas, &r)?, Action::Stand);
        assert!(w.near_bed(&atlas, &r));
        assert_eq!(w.use_bed(&atlas, &r)?, Action::Bed);
        let slot = w.player.pos;
        assert_eq!(w.player.return_to, Some(foot));
        assert_eq!(w.use_environment(&atlas, &r)?, Action::Stand);
        assert!(nav.on_mattress(w.player.pos) && w.player.pos.distance(slot) < 0.01);
        w.player.pos = nav.ground(Vec3::new(26., 0., 7.));
        w.residents[0].who.pos = side;
        w.residents[0].task = Some((6, centre));
        w.sleep_resident(&atlas, &r)?;
        assert_eq!(w.residents[0].who.pos, side);
        for _ in 0..90 {
            w.tick(&atlas, &r, Input::default(), 0.05);
            if w.residents[0].who.activity == Activity::Rest { break; }
        }
        assert_eq!(w.residents[0].who.pos, nav.anchors[centre].pos);
        assert_eq!(w.residents[0].who.activity, Activity::Rest);
        w.minutes = w.residents[0].until;
        w.tick(&atlas, &r, Input::default(), 0.05);
        let awake = w.residents[0].who.pos;
        assert!(nav.on_mattress(awake) && awake.distance(nav.anchors[centre].pos) < 0.01);
        assert!(nav.body_clear(awake, w.residents[0].radius(), STANDING_HEIGHT));

        // Autonomous sleepers climb too, retaining a clear fallback on
        // the room floor if the standing pose later becomes obstructed.
        w.player.pos = foot;
        let n = &mut w.residents[0];
        n.who.pos = nav.ground(Vec3::new(26., 0., -7.));
        n.needs.fatigue = 95.;
        n.delay = 0.;
        let mut climbed = false;
        for _ in 0..90 {
            w.tick(&atlas, &r, Input::default(), 0.05);
            if w.residents[0].who.activity == Activity::Rest { break; }
            climbed |= nav.on_mattress(w.residents[0].who.pos);
        }
        let n = &w.residents[0];
        assert!(climbed);
        assert_eq!(n.who.activity, Activity::Rest);
        let approach = n.who.return_to.unwrap();
        assert!(approach.y.abs() < 0.1 && approach.z > 6. && approach.z < 10.);
        assert!(nav.body_clear(approach, n.radius(), STANDING_HEIGHT));
        Ok(())
    }
}
