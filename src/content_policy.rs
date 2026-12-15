//! Content decisions for live residents. Age and kinship are independent and
//! none can override the other. Never persist a permission in a card or save;
//! birthdays and relationships must take effect immediately.
use crate::{error, family::Family, world::{Npc, Person, World}, Result};

pub(crate) const ADULT_AGE: u16 = 18;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ContentScope {
    Growing,     // Separate, fully clothed growth rig. No adult wardrobe or XA bank.
    AdultFamily, // Independent adult household, not a partner of the player.
    Adult,
}

impl ContentScope {
    fn resolve(family: &Family) -> Self {
        if family.age < ADULT_AGE { Self::Growing }
        else if family.birth.is_some() { Self::AdultFamily }
        else { Self::Adult }
    }

    pub fn minor_only(self) -> bool { matches!(self, Self::Growing) }
    pub fn can_plan_family(self) -> bool { self == Self::AdultFamily }
    pub fn can_pair_with(self, player: &Person) -> bool { self == Self::Adult && !player.is_minor() }
}

impl Person {
    pub fn is_minor(&self) -> bool { self.family.age < ADULT_AGE }
    pub fn infant(&self) -> bool { self.family.age < 5 }
    pub fn content_scope(&self) -> ContentScope {
        ContentScope::resolve(&self.family)
    }
    pub fn can_date_player(&self, player: &Person) -> bool {
        self.content_scope().can_pair_with(player)
    }
}

// Fitted-surface roster. The Python cast pipeline (target/atelier_cast/v2/surface.py)
// parses this table to decide which originals receive a fitted body and contact
// surface; the runtime no longer gates on it. Keep sorted by name.
#[allow(dead_code)]
const ADULT_SOURCES: &[(&str,u32)] = &[
    ("00986",0xdaf25938),("01F",0x8154b5f6),("01F1",0x0ae04fab),
    ("01F2",0x8b4c75b0),("111",0x8c501b19),("21",0x636892c4),
    ("22A",0xa0838904),("231",0xdf90751c),("2325",0x1b03510c),
    ("3",0x20b4388a),("312",0xf040b444),("312_",0x788f20be),("44",0x225c1688),
    ("66",0x287620c6),("69_Beako",0x4cda53f7),("69_Beako2",0x96348736),
    ("AkazikiMoka_00",0x331d2711),("AkazikiMoka_01",0xdb65d99e),
    ("Ashley_1",0x01b8f0c4),("Astraea",0x962995d3),
    ("Astryl_Belial",0x5592b9f0),("Bael",0xafcbad66),("C",0x73daf35f),
    ("China2",0xb4260969),("Kula",0x3ee1202f),("MM",0x32ef3dc9),
    ("M_Madeline1",0x17ebcae0),("M_Madeline33",0xeec372aa),
    ("M_Madeline_2022",0xccc451ef),("Maria",0xe914d5b0),
    ("MariaAnderson",0x49d6ed01),("MariaAnderson2",0xf00e1a98),
    ("MeiYing7-lingbo",0x3d9e975d),("Mitsuru",0x9e2e7222),
    ("Mouyu_Kitsune",0x9c069e96),("Mouyu_KuJiang",0x9c069e96),
    ("Mouyu_Lacus2",0x20c48fe9),("NO1",0xc9999521),("QWE",0xc5e5e511),
    ("QWE2",0xa140d585),("SAILORMOON_00",0xce3b68a4),("SCgian1",0xe1b6d856),
    ("SCgide1",0xf24a375a),("Saber09",0x962995d3),("SailorMarsN",0x188b111b),
    ("SailorV",0xb37652e3),("Sailormercury",0x840f82e6),("Seraph",0x25155791),
    ("XY1",0xcf7830d6),("XiaMeihxh",0x2aa47ce4),("YaoSx",0x1814fe61),
    ("YaoSx1",0x96bce2ee),("as",0x1de41318),("chenyang",0x7e338b12),
    ("chimuqingzi",0x81599945),("chimuqingzi2",0x8760dd47),
    ("chuyin99",0xbefd5ed7),("chuyuan",0x2451cc6d),("guomeimei",0x42c57b1a),
    ("huaran",0xb1a6e166),("huaran1",0x7df8d950),("huaran12",0xf744c782),
    ("huaran2",0xdc1bdbab),("kianko_dc01",0xc24ed6d9),("kitty",0xfc6449c0),
    ("liumengli2",0x1380132b),("mengli2",0xe1398916),
    ("sailorjupiter",0xa77cc177),("sample_004",0x12fb6e98),
    ("yangguiyue",0xa55937cf),("yikaluosi2",0x700648a0),
    ("zhangxuehan",0x9f1799d8),
];

impl Npc {
    pub fn allows_isolated_detail(&self) -> bool {
        !self.who.is_minor()
    }

    /// Called after import, creation, load or committing an appearance change.
    pub fn reset_desire(&mut self) {
        if self.who.content_scope() != ContentScope::Adult { self.desire = 0.; }
    }

    pub fn motion_scope(&self, player: &Person) -> Result<ContentScope> {
        let scope = self.who.content_scope();
        if scope == ContentScope::Adult && !player.is_minor() { Ok(scope) }
        else { Err(error("家庭成员的成长和日常活动请在 F3 亲属列表查看")) }
    }

    pub fn check_appearance(&self) -> Result<()> {
        if self.who.is_minor() { return Err(error("未成年住户使用独立的成长模型")); }
        Ok(())
    }
}

impl World {
    // Participants cannot be culled independently of the player's pose.
    // The renderer filters bystanders instead of cancelling the camera choice.
    pub fn allows_player_isolation(&self, linked: Option<usize>) -> bool {
        !self.player.is_minor() && [
            linked, self.hug.map(|h| h.partner), self.hands, self.sleep_partner,
            self.floor_partner, self.strike.map(|s| s.target),
        ].into_iter().flatten().all(|i| self.residents.get(i).is_some_and(|n| n.allows_isolated_detail()))
    }
    pub fn family_scene(&self) -> bool { !self.player_undressed && self.hug.is_none() }

    pub fn visible_in_play(&self, who: &Person) -> bool {
        who.area == self.player.area && (self.family_scene() || !who.content_scope().minor_only())
    }

    pub fn fixed_clothing(&self, i: usize) -> bool {
        let n = &self.residents[i];
        n.who.content_scope().minor_only() || self.hug.is_none() && self.provides_care(i)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

    #[test]
    fn pairing_requires_adult_residents_and_an_adult_player() {
        let mut resident = Person::new("住户".into(), 22, Vec3::ZERO, 0.);
        let mut player = Person::new("旅人".into(), 22, Vec3::Z, 0.);
        for (resident_age, player_age, expected) in [
            (17, 22, false), (18, 22, true), (22, 22, true), (18, 17, false), (22, 17, false),
        ] {
            resident.family.age = resident_age;
            player.family.age = player_age;
            assert_eq!(resident.content_scope().minor_only(), resident_age < 18);
            assert_eq!(resident.can_date_player(&player), expected);
        }
        assert!(!ContentScope::AdultFamily.can_pair_with(&player));
        assert!(!ContentScope::Growing.can_pair_with(&player));
    }
}
