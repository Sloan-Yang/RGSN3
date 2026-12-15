//! World time owns gestation and growth. A card may change a name or a wardrobe,
//! never a person's family, age or pregnancy. Roster indices are not identities.
use crate::{content_policy::ADULT_AGE, error, nav::forward, world::*, Result};
use serde::{Deserialize, Serialize};

#[cfg(test)]
mod tests;

pub const DAY: f32 = 1440.;
const TERM: f32 = 3. * DAY;
const FEED_INTERVAL: f32 = 4. * 60.;
const NURSING: f32 = 25.;
pub fn default_chance() -> f32 { 0.30 }
pub fn full_stamina() -> f32 { 100. }

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Father {
    Player,
    Partner(String),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Birth {
    pub at: f32,
    pub mother: u64,
    mother_name: String,
    pub father: Father,
    fed_at: Option<f32>,
    #[serde(skip)]
    ground_anchor: Option<(u32, glam::Vec3, f32)>,
}
impl Birth {
    fn age(&self, now: f32) -> u16 {
        let days = ((now - self.at).max(0.) / DAY) as u32;
        // Only childhood runs on the accelerated calendar.
        let adult = u32::from(ADULT_AGE);
        (days.min(adult) + days.saturating_sub(adult) / 366).min(u16::MAX as u32) as u16
    }
    pub fn mother_name<'a>(&'a self, w: &'a World) -> &'a str {
        w.relative(self.mother).map_or(&self.mother_name, |i| &w.residents[i].who.name)
    }
    pub fn father_name<'a>(&'a self, w: &'a World) -> &'a str {
        match &self.father { Father::Player => &w.player.name, Father::Partner(name) => name }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Pregnancy {
    since: f32,
    father: Father,
}
impl Pregnancy {
    pub fn due(&self) -> f32 { self.since + TERM }
    pub fn day(&self, now: f32) -> u8 {
        1 + u8::from(now >= self.since + DAY) + u8::from(now >= self.since + 2. * DAY)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Family {
    pub id: u64,
    pub age: u16,
    pub birth: Option<Birth>,
    pub pregnancy: Option<Pregnancy>,
    pub last_plan: Option<u32>,
}
impl Default for Family {
    fn default() -> Self {
        Self { id: 0, age: 22, birth: None, pregnancy: None, last_plan: None }
    }
}
impl Family {
    pub fn stage(&self) -> &'static str {
        match self.age {
            0..=4 => "婴幼儿", 5..=11 => "儿童", 12..=17 => "青少年",
            _ => "成人",
        }
    }
    fn grow(&mut self, start: f32, now: f32) {
        if let Some(b) = &self.birth {
            self.age = b.age(now);
        } else {
            let (a, b) = ((start / DAY) as u32, (now / DAY) as u32);
            let juvenile = (b - a).min(ADULT_AGE.saturating_sub(self.age) as u32);
            let years = b / 366 - (a + juvenile) / 366;
            self.age = self.age.saturating_add((juvenile + years).min(u16::MAX as u32) as u16);
        }
    }
}
impl Npc {
    pub fn partner_name(&self) -> &'static str {
        const NAMES: [&str; 8] = ["周予安", "林知远", "程嘉树", "陈一舟", "夏明澈", "何清野", "沈墨", "许言川"];
        NAMES[self.who.family.id as usize % NAMES.len()]
    }
}

impl World {
    pub fn relative(&self, id: u64) -> Option<usize> {
        self.residents.iter().position(|n| n.who.family.id == id)
    }
    pub(crate) fn next_resident_id(&self) -> u64 {
        // Never reuse the identifier of a parent who moved away.
        self.residents.iter().map(|n| &n.who.family)
            .map(|f| f.id.max(f.birth.as_ref().map_or(0, |b| b.mother))).max().unwrap_or(0) + 1
    }
    pub fn places_used(&self) -> usize {
        self.residents.len() + self.residents.iter().filter(|n| n.who.family.pregnancy.is_some()).count()
    }
    pub fn provides_care(&self, i: usize) -> bool {
        self.residents.get(i).is_some_and(|m| self.residents.iter().any(|n| n.who.infant()
            && n.who.family.birth.as_ref().is_some_and(|b| b.mother == m.who.family.id)))
    }
    pub fn can_remove(&self, i: usize) -> bool {
        self.residents.get(i).is_some_and(|n| n.who.family.pregnancy.is_none() && !self.provides_care(i))
    }
    pub(crate) fn departing_parent(&mut self, i: usize) {
        let id = self.residents[i].who.family.id;
        // Children are always appended after their mother.
        let (older, younger) = self.residents.split_at_mut(i + 1);
        for n in younger {
            if let Some(b) = n.who.family.birth.as_mut().filter(|b| b.mother == id) {
                b.mother_name.clone_from(&older[i].who.name);
            }
        }
    }
    /// Restore caches for old saves, backups and fresh imports alike. Do not
    /// trust a cached developmental stage or an asset permission from a card.
    pub fn restore_family(&mut self) -> Result<()> {
        self.validate_family()?;
        let mut next = self.next_resident_id();
        for n in &mut self.residents {
            let f = &mut n.who.family;
            if f.id == 0 { f.id = next; next += 1; }
            if let Some(b) = &f.birth { f.age = b.age(self.minutes); }
            n.look.pregnancy_day = f.pregnancy.as_ref().map_or(0, |p| p.day(self.minutes));
            n.reset_desire();
            if n.who.content_scope().minor_only() {
                if n.who.family.pregnancy.is_some() { return Err(error("孕期记录与当前形象不符")); }
                n.redress();
                n.who.marks = Default::default();
            }
        }
        Ok(())
    }
    pub(crate) fn validate_family(&self) -> Result<()> {
        if self.places_used() > MAX_RESIDENTS { return Err(error("没有为新生儿预留足够的住户名额")); }
        if !(0. ..=100.).contains(&self.player.stamina) || self.player.is_minor()
            || self.player.family.birth.is_some() || self.player.family.pregnancy.is_some() {
            return Err(error("玩家年龄、家庭或耐力数据无效"));
        }
        let mut ids = std::collections::HashSet::new();
        for n in &self.residents {
            let f = &n.who.family;
            if (f.id != 0 && !ids.insert(f.id)) || f.id > u64::MAX - 2 * MAX_RESIDENTS as u64
                || !(0. ..=100.).contains(&n.who.stamina) {
                return Err(error("住户身份或耐力无效"));
            }
            let mut age = f.age;
            if let Some(b) = &f.birth {
                age = b.age(self.minutes);
                if b.mother == 0 || b.mother >= f.id || !(0. ..=self.minutes).contains(&b.at)
                    || b.fed_at.is_some_and(|t| !(b.at..=self.minutes).contains(&t))
                    || (age < 5 && !ids.contains(&b.mother)) {
                    return Err(error("出生记录或照料关系无效"));
                }
            }
            if let Some(p) = &f.pregnancy {
                if age < ADULT_AGE || !(0. ..=self.minutes).contains(&p.since) || p.due() <= self.minutes
                    || f.birth.as_ref().is_some_and(|b| b.age(p.since) < ADULT_AGE)
                    || matches!(p.father, Father::Player) != f.birth.is_none() {
                    return Err(error("孕期记录无效"));
                }
            }
        }
        Ok(())
    }
    fn announce(&mut self, i: usize, at: f32, text: String) {
        self.residents[i].remember(text.clone());
        self.social.record(at, text.clone());
        self.family_notice = Some(text);
    }
    fn conceive(&mut self, i: usize, father: Father, r: &Rules) -> bool {
        let who = &self.residents[i].who;
        if who.content_scope().minor_only() || who.family.pregnancy.is_some() { return false; }
        if self.places_used() >= MAX_RESIDENTS {
            self.family_notice = Some("住户名额已满，无法预留新生儿名额".into());
            return false;
        }
        if random(&mut self.rng, 1_000_000) as f32 >= r.conception_chance * 1_000_000. { return false; }
        let n = &mut self.residents[i];
        n.who.family.pregnancy = Some(Pregnancy { since: self.minutes, father });
        n.look.pregnancy_day = 1;
        let msg = format!("{}怀孕了 · 预计三天后分娩", n.who.name);
        self.announce(i, self.minutes, msg);
        true
    }
    pub(crate) fn try_for_baby(&mut self, i: usize, r: &Rules) {
        if self.residents[i].who.can_date_player(&self.player) {
            self.conceive(i, Father::Player, r);
        }
    }
    pub fn plan_family(&mut self, i: usize, r: &Rules) -> Result<String> {
        let today = self.day();
        let n = self.residents.get(i).ok_or_else(|| error("请选择住户"))?;
        let f = &n.who.family;
        if !n.who.content_scope().can_plan_family() || f.pregnancy.is_some() { return Err(error("当前不能安排家庭计划")); }
        if f.last_plan == Some(today) { return Err(error("今天已经和伴侣商量过了")); }
        if self.places_used() >= MAX_RESIDENTS { return Err(error("请先腾出一个新生儿名额")); }
        let partner = n.partner_name();
        self.residents[i].who.family.last_plan = Some(today);
        let ok = self.conceive(i, Father::Partner(partner.into()), r);
        Ok(if ok { format!("{}和{partner}有了宝宝", self.residents[i].who.name) }
            else { "这次没有怀孕，明天可以再商量".into() })
    }
    fn deliver(&mut self, i: usize, pregnancy: Pregnancy) {
        let at = pregnancy.due();
        let id = self.next_resident_id();
        let m = &mut self.residents[i];
        m.look.pregnancy_day = 0;
        m.redress();
        let birth = Birth { at, mother: m.who.family.id, mother_name: m.who.name.clone(),
            father: pregnancy.father, fed_at: None, ground_anchor: None };
        let first = ["初", "小", "若", "云", "清", "夏", "南", "晓", "星", "安", "明", "沐"];
        let last = ["禾", "葵", "月", "晴", "宁", "萤", "棠", "岚", "雪", "桃", "语"];
        let name = format!("{}{}", first[id as usize % first.len()], last[id as usize % last.len()]);
        let mut who = Person::new(name, m.who.area, m.who.pos, m.who.yaw);
        who.family = Family { id, age: birth.age(self.minutes), birth: Some(birth), ..Default::default() };
        // Only the independent adult form uses this wardrobe. Children's
        // procedural clothing and rig are not taken from either parent's body.
        let mut look = Appearance { model: m.look.model.clone(), outfit: m.look.outfit.clone(),
            hair: m.look.hair, eyes: m.look.eyes, skin: m.look.skin, ..Default::default() };
        look.features.jaw = (id % 5) as f32 * 0.09 - 0.18;
        look.features.eye_size = (id % 7) as f32 * 0.05 - 0.15;
        look.height = 0.97 + (id % 7) as f32 * 0.01;
        let shade = [[0.78,0.53,0.48], [0.55,0.42,0.75], [0.36,0.48,0.65], [0.68,0.48,0.38]][id as usize % 4];
        for (tint, factor) in look.hair.iter_mut().zip(shade) { *tint *= factor; }
        look.top = [[0.47,0.87,1.], [1.,0.65,0.55], [0.57,0.86,0.66]][id as usize % 3];
        look.bottom = look.top;
        let mut outfits: [String; 8] = Default::default();
        outfits[0] = look.outfit.clone();
        let mut child = Npc::from_wardrobe(who, look, outfits, Some(0), id as usize % 8);
        child.home = m.home;
        child.habits.birthday = crate::events::date((at / DAY) as u32 + 1);
        child.habits.virgin = false;
        child.temper = Temper::values()[id as usize % 4];
        let line = format!("{}的女儿{}出生了", m.who.name, child.who.name);
        child.remember(line.clone());
        self.residents.push(child);
        self.announce(i, at, line);
    }
    pub(crate) fn advance_family(&mut self, start: f32) {
        let now = self.minutes;
        if now < start { return; }
        self.player.family.grow(start, now);
        for i in 0..self.residents.len() {
            let n = &mut self.residents[i];
            let f = &mut n.who.family;
            let prior = f.age;
            f.grow(start, now);
            if let Some(p) = &f.pregnancy {
                if now >= p.due() {
                    let p = f.pregnancy.take().unwrap();
                    self.deliver(i, p);
                    continue;
                }
                n.look.pregnancy_day = p.day(now);
            }
            if prior < 5 && f.age >= 5 {
                n.who.activity = Activity::Idle;
                n.delay = 1.;
                n.needs = Needs::default();
            }
            if let Some(year) = [ADULT_AGE, 12, 5].into_iter().find(|&v| prior < v && f.age >= v) {
                let line = format!("{}满 {year} 岁了 · {}", n.who.name, f.stage());
                self.announce(i, now, line);
            }
        }
    }

    /// One pair of arms per mother. A nursing sibling takes priority over
    /// the youngest child; all others rest in their own covered carrycots.
    pub fn carried_by(&self, child: usize) -> Option<usize> {
        let q = &self.residents[child].who;
        if !q.infant() { return None; }
        let id = q.family.birth.as_ref()?.mother;
        let i = self.relative(id)?;
        let m = &self.residents[i].who;
        if m.area != q.area || m.is_minor() || !self.family_scene() || self.hands == Some(i) || self.strike.is_some_and(|s| s.target == i)
            || !matches!(m.activity, Activity::Idle | Activity::Walk | Activity::Run | Activity::Talk) { return None; }
        self.residents.iter().enumerate().filter_map(|(k,n)| {
            let b = n.who.family.birth.as_ref().filter(|b| n.who.infant() && b.mother == id)?;
            let t = b.fed_at.map_or(FEED_INTERVAL, |at| self.minutes - at);
            let priority = if t < NURSING { 2 } else if t >= FEED_INTERVAL { 1 } else { 0 };
            Some((priority, k))
        }).max().filter(|&(_,k)| k == child).map(|_| i)
    }
    pub fn feeding(&self, i: usize) -> bool {
        let q = &self.residents[i].who;
        q.infant() && q.family.birth.as_ref().and_then(|b| b.fed_at).is_some_and(|at| self.minutes - at < NURSING)
    }
    pub fn nurse(&mut self, i: usize) -> Result<String> {
        let q = &self.residents.get(i).ok_or_else(|| error("请选择宝宝"))?.who;
        let b = q.family.birth.as_ref().filter(|_| q.infant()).ok_or_else(|| error("已经不需要抱喂了"))?;
        let m = self.relative(b.mother).ok_or_else(|| error("妈妈不在这里"))?;
        if !self.family_scene() || self.hands == Some(m) || self.sleep_partner == Some(m) || self.strike.is_some()
            || !matches!(self.residents[m].who.activity, Activity::Idle | Activity::Walk | Activity::Run | Activity::Talk) {
            return Err(error("等妈妈空闲时再抱喂"));
        }
        let line = format!("{}抱起{}喂奶", self.residents[m].who.name, q.name);
        let mother_id = b.mother;
        let mother = &mut self.residents[m];
        mother.redirect();
        mother.delay = 1.;
        mother.following = false;
        mother.called = false;
        mother.redress();
        if self.social.invite.as_ref().is_some_and(|inv| inv.from == m) { self.social.invite = None; }
        let now = self.minutes;
        for (k,n) in self.residents.iter_mut().enumerate() {
            if let Some(b) = &mut n.who.family.birth {
                if k == i { b.fed_at = Some(now); }
                else if b.mother == mother_id && b.fed_at.is_some_and(|at| now - at < NURSING) {
                    b.fed_at = (b.at <= now - NURSING).then_some(now - NURSING);
                }
            }
        }
        self.social.record(now, line.clone());
        Ok(line)
    }
    pub(crate) fn sync_infants(&mut self, atlas: &Atlas) {
        for i in 0..self.residents.len() {
            let q = &self.residents[i].who;
            if !q.infant() { continue; }
            let Some(b) = &q.family.birth else { continue };
            let Some(j) = self.relative(b.mother) else { continue };
            let cache = b.ground_anchor;
            let mom = &self.residents[j].who;
            let (area, yaw) = (mom.area, mom.yaw);
            let origin = mom.return_to.unwrap_or(mom.pos);
            self.residents[i].who.area = area;
            let held = self.carried_by(i).is_some();
            // Keep a valid ground anchor even while rendered in the mother's
            // arms. At age five the walker starts beside her, not inside her.
            let child = &mut self.residents[i];
            child.who.yaw = yaw;
            let b = child.who.family.birth.as_mut().unwrap();
            if cache != Some((area, origin, yaw)) {
                let side = forward(yaw + std::f32::consts::FRAC_PI_2);
                let nav = &atlas.maps[&area];
                let offset = side * if child.who.family.id % 2 == 0 { 6.2 } else { -6.2 };
                let mut pos = nav.travel(origin, offset, 1.3);
                if pos.distance_squared(origin) < 25. {
                    let other = nav.travel(origin, -offset, 1.3);
                    if other.distance_squared(origin) > pos.distance_squared(origin) { pos = other; }
                }
                child.who.pos = pos;
                b.ground_anchor = Some((area, origin, yaw));
            }
            if held && b.fed_at.is_none_or(|at| self.minutes - at >= FEED_INTERVAL) {
                b.fed_at = Some(self.minutes);
            }
            let t = b.fed_at.map_or(FEED_INTERVAL, |at| self.minutes - at);
            child.needs.hunger = if t < NURSING { 55. * (1. - t/NURSING) } else { ((t-NURSING)*0.26).min(100.) };
            let feeding = held && t < NURSING;
            child.who.activity = if feeding { Activity::Eat } else { Activity::Idle };
            if feeding {
                let mother = &mut self.residents[j];
                if mother.who.activity == Activity::Idle && !mother.called && !mother.following {
                    mother.delay = mother.delay.max(0.3);
                }
            }
        }
    }
}
