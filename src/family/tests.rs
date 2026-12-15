use super::*;
use crate::{library::Library, nav::Nav, profile::Card, rhythm::{Pulse, Route}, store};
use glam::Vec3;

fn fixture(count: usize) -> (World, Atlas, Rules) {
    let mut a = Atlas::default();
    a.maps.insert(4, Nav::default());
    a.maps.insert(6, Nav::default());
    let mut w = World::new(&Library::default(), &a).unwrap();
    for i in 0..count {
        let mut who = Person::new(format!("住户{i}"), 4, Vec3::Z * 5., 0.);
        who.family.id = (i + 1) as u64;
        w.residents.push(Npc::from_wardrobe(who, Appearance::default(), Default::default(), None, i));
    }
    let mut r = Rules { conception_chance: 1., ..Default::default() };
    r.social.enabled = false;
    (w,a,r)
}

fn event() -> Pulse {
    Pulse { code: "p40", clip: 24, male_peak: true, route: Some(Route::Vaginal), dt: 0.05, ..Default::default() }
}

#[test]
fn only_one_eligible_live_event_rolls_for_the_actual_partner() {
    let (mut w, _, mut r) = fixture(2);
    let seed = w.rng;
    w.reward_link(1, event(), &r);
    w.hug = Some(Hug::new(1, Embrace::Front));
    w.reward_link(0, event(), &r);
    for p in [Pulse { dt: 0., ..event() }, Pulse { route: Some(Route::Anal), ..event() },
              Pulse { route: None, ..event() }, Pulse { external: true, ..event() },
              Pulse { code: "a40", ..event() }, Pulse { clip: 4, ..event() },
              Pulse { male_peak: false, male_recover: true, active: true, ..event() }] {
        w.reward_link(1,p,&r);
    }
    assert_eq!(w.rng,seed);
    r.conception_chance = 0.;
    w.reward_link(1,event(),&r);
    assert!(w.residents.iter().all(|n|n.who.family.pregnancy.is_none()));
    r.conception_chance = 1.;
    let mut expected = w.rng;
    random(&mut expected,1_000_000);
    w.reward_link(1,event(),&r);
    let date = w.residents[1].who.family.pregnancy.as_ref().unwrap().due();
    w.advance(1.,&r);
    w.reward_link(1,event(),&r);
    assert_eq!(w.rng,expected);
    assert_eq!(w.residents[1].who.family.pregnancy.as_ref().unwrap().due(),date);
    assert!(w.residents[0].who.family.pregnancy.is_none());
    for (code,clip) in [("p40",24),("p30",38),("q70",20)] {
        assert!(Pulse {code,clip,..event()}.conception_event());
    }
}

#[test]
fn pregnancy_uses_elapsed_time_not_midnight_and_reserves_the_last_slot() {
    let (mut w, a, r) = fixture(MAX_RESIDENTS-1);
    w.minutes = DAY - 0.5;
    w.try_for_baby(0,&r);
    w.try_for_baby(1,&r);
    assert_eq!(w.places_used(), MAX_RESIDENTS);
    assert!(!w.can_remove(0) && w.can_remove(1));
    assert!(w.residents[1].who.family.pregnancy.is_none());
    for (step,day) in [(1.,1),(DAY-1.25,1),(0.25,2),(DAY-0.25,2),(0.25,3),(DAY-0.25,3)] {
        w.advance(step,&r);
        assert_eq!(w.residents[0].look.pregnancy_day,day);
        assert_eq!(w.residents.len(),MAX_RESIDENTS-1);
    }
    w.advance(0.25,&r);
    w.sync_infants(&a);
    assert_eq!(w.residents.len(),MAX_RESIDENTS);
    assert_eq!(w.places_used(),MAX_RESIDENTS);
    assert_eq!(w.residents[0].look.pregnancy_day,0);
    let newborn = &w.residents[MAX_RESIDENTS-1].who.family;
    assert_eq!(newborn.age,0);
    assert_eq!(newborn.birth.as_ref().unwrap().at,4.*DAY-0.5);
    assert!(matches!(newborn.birth.as_ref().unwrap().father,Father::Player));
    w.advance(0.,&r);
    assert_eq!(w.residents.len(),MAX_RESIDENTS);
    w.validate_family().unwrap();
}

#[test]
fn childhood_boundaries_and_next_generation_use_their_own_clock_and_parents() {
    let (mut w, a, mut r) = fixture(2);
    w.try_for_baby(1,&r);
    w.advance(TERM,&r);
    w.sync_infants(&a);
    w.remove(0);
    w.residents[0].who.name = "春日".into();
    w.player.name = "南星".into();
    let birth = w.residents[1].who.family.birth.as_ref().unwrap();
    assert_eq!(birth.mother_name(&w),"春日");
    assert_eq!(birth.father_name(&w),"南星");
    assert_eq!(w.relative(birth.mother),Some(0));
    for age in 0..=18 {
        let n = &w.residents[1];
        assert_eq!(n.who.family.age,age);
        assert_eq!(n.who.family.stage(),match age { 0..=4=>"婴幼儿",5..=11=>"儿童",12..=17=>"青少年",_=>"成人" });
        assert_eq!(n.who.is_minor(),age<18);
        assert_eq!(w.can_remove(0),age>=5);
        assert!(!n.who.can_date_player(&w.player));
        assert!(w.check_hug(1,&a,&r).is_err());
        if age == 18 {break;}
        assert!(w.plan_family(1,&r).is_err());
        w.advance(DAY-0.25,&r);
        assert_eq!(w.residents[1].who.family.age,age);
        w.advance(0.25,&r);
        w.sync_infants(&a);
        if age == 4 {
            assert_eq!(w.carried_by(1),None);
            assert!(w.residents[1].who.pos.distance(w.residents[0].who.pos)>2.5);
            assert!(w.nurse(1).is_err());
        }
    }
    r.conception_chance=0.;
    w.plan_family(1,&r).unwrap();
    assert!(w.plan_family(1,&r).is_err());
    w.advance(DAY,&r);
    r.conception_chance=1.;
    let father = w.residents[1].partner_name();
    w.plan_family(1,&r).unwrap();
    w.advance(TERM,&r);
    let b = w.residents[2].who.family.birth.as_ref().unwrap();
    assert_eq!(b.father_name(&w),father);
    assert_eq!(b.mother_name(&w),w.residents[1].who.name);
    assert_eq!(w.relative(b.mother),Some(1));
    w.remove(0);
    let b = w.residents[0].who.family.birth.as_ref().unwrap();
    assert_eq!(w.relative(b.mother),None);
    assert_eq!(b.mother_name(&w),"春日");
    w.advance(362.*DAY,&r);
    assert_eq!(w.residents[0].who.family.age,19);
    assert_eq!(w.player.family.age,23);
    w.validate_family().unwrap();
}

#[test]
fn feeding_waits_for_a_free_mother_and_siblings_do_not_share_the_same_arms() {
    let (mut w, a, r) = fixture(1);
    w.try_for_baby(0,&r);
    w.residents[0].who.activity=Activity::Rest;
    w.advance(TERM+60.,&r);
    w.sync_infants(&a);
    assert!(w.nurse(1).is_err());
    assert_eq!(w.carried_by(1),None);
    w.residents[0].who.activity=Activity::Idle;
    w.sync_infants(&a);
    assert!(w.feeding(1));
    assert_eq!(w.carried_by(1),Some(0));
    w.advance(NURSING,&r);
    w.sync_infants(&a);
    assert_eq!(w.residents[1].needs.hunger,0.);
    assert!(!w.feeding(1));
    w.advance(FEED_INTERVAL-NURSING-1.,&r);
    w.sync_infants(&a);
    assert!(w.residents[1].needs.hunger>50. && !w.feeding(1));
    w.advance(1.,&r);
    w.sync_infants(&a);
    assert!(w.feeding(1));
    w.try_for_baby(0,&r);
    w.advance(TERM,&r);
    w.sync_infants(&a);
    assert_eq!([w.carried_by(1),w.carried_by(2)],[None,Some(0)]);
    w.nurse(1).unwrap();
    w.residents[0].who.area=6;
    w.sync_infants(&a);
    assert_eq!([w.carried_by(1),w.carried_by(2)],[Some(0),None]);
    assert!(w.feeding(1) && !w.feeding(2));
    assert_eq!(w.residents[1].who.activity,Activity::Eat);
    assert!(w.residents.iter().all(|n|n.who.area==6));
    w.remove(0);
    assert_eq!(w.residents.len(),3);
    w.validate_family().unwrap();
}

#[test]
fn two_births_in_one_skip_do_not_restart_or_duplicate() {
    let (mut w, _, r) = fixture(2);
    w.try_for_baby(0,&r);
    w.advance(14.,&r);
    w.try_for_baby(1,&r);
    w.advance(TERM + DAY - 7.,&r);
    assert_eq!(w.residents.len(),4);
    assert_eq!([w.residents[2].who.family.age,w.residents[3].who.family.age],[1,0]);
    for i in 0..2 {
        let b = w.residents[i+2].who.family.birth.as_ref().unwrap();
        assert_eq!(w.relative(b.mother),Some(i));
    }
    w.validate_family().unwrap();
    w.residents[3].who.family.id=w.residents[2].who.family.id;
    assert!(w.validate_family().is_err());
}

#[test]
#[ignore = "requires the installed resident packs and map navigation"]
fn installed_world_migrates_old_saves_and_roundtrips_birth_sleep_and_cards() -> Result<()> {
    let (lib,a)=crate::checks::game();
    let mut r=Rules {conception_chance:1.,..Default::default()};
    r.social.enabled=false;
    let w=World::new(lib,a)?;
    let mut old=serde_json::to_value(&w)?;
    for k in ["family","stamina"] { old["player"].as_object_mut().unwrap().remove(k); }
    let legacy=old["residents"][0]["who"].as_object_mut().unwrap();
    for k in ["family","stamina"] { legacy.remove(k); }
    let path=std::env::temp_dir().join(format!("rgsn3-family-{}-{}.json",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos()));
    store::save(&path,&old)?;
    let mut w=store::world_file(&path,lib,a)?;
    assert_eq!((w.player.family.age,w.residents[0].who.family.id,w.player.stamina),(22,1,100.));
    w.try_for_baby(0,&r);
    w.advance(DAY+17.,&r);
    w.residents[0].who.stamina=62.;
    store::save(&path,&w)?;
    let mut w=store::world_file(&path,lib,a)?;
    assert_eq!(w.residents[0].look.pregnancy_day,2);
    assert_eq!(w.residents[0].who.stamina,62.);
    let card:Card=serde_json::from_slice(&serde_json::to_vec(&Card::from_npc(&w.residents[0]))?)?;
    let extra=card.clone().spawn(&mut w,a,lib)?;
    assert_eq!(w.residents[extra].look.pregnancy_day,0);
    assert!(w.residents[extra].who.family.pregnancy.is_none());
    w.remove(extra);
    w.advance(2.*DAY-17.-30.,&r);
    w.nap(a,&r);
    assert_eq!(w.residents.len(),2);
    assert_eq!(w.minutes-w.residents[1].who.family.birth.as_ref().unwrap().at,30.);
    assert!(card.apply(&mut w.residents[1],lib).is_err());
    store::save(&path,&w)?;
    let mut current=store::world_file(&path,lib,a)?;
    let backup=store::world_file(&path.with_extension("bak"),lib,a)?;
    assert_eq!((backup.residents.len(),backup.residents[0].look.pregnancy_day),(1,2));
    current.advance(DAY*12.,&r);
    assert_eq!(current.residents[1].who.family.age,12);
    assert_eq!(current.residents[1].who.family.birth.as_ref().unwrap().mother_name(&current),current.residents[0].who.name);
    current.validate(lib,a)?;
    for ext in ["json","bak","bak2"] {std::fs::remove_file(path.with_extension(ext))?;}
    Ok(())
}
