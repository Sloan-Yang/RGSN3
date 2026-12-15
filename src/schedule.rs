//! Opt-in outfit scheduling. A disabled period never changes the current look.
use crate::{library::Library,world::{Activity,Npc,World},Result};
use serde::{Deserialize,Serialize};

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum TimePeriod{Morning,Day,Night}
impl TimePeriod{
    pub const ALL:[Self;3]=[Self::Morning,Self::Day,Self::Night];
    /// Morning is 06:00-11:59, day is 12:00-17:59, and night wraps midnight.
    pub fn at_minutes(minutes:f32)->Self{
        let hour=(minutes.rem_euclid(1440.)/60.) as u32;
        match hour{6..=11=>Self::Morning,12..=17=>Self::Day,_=>Self::Night}
    }
    pub fn label(self)->&'static str{
        match self{Self::Morning=>"早晨 06:00-11:59",Self::Day=>"白天 12:00-17:59",Self::Night=>"夜晚 18:00-05:59"}
    }
}

/// Wardrobe slots are stored as 1-8, matching the editor. `None` means off.
#[derive(Default,Clone,Debug,PartialEq,Eq,Serialize,Deserialize)]
#[serde(default)]
pub struct OutfitSchedule{
    pub morning:Option<u8>,
    pub day:Option<u8>,
    pub night:Option<u8>,
}
impl OutfitSchedule{
    pub fn is_disabled(&self)->bool{self.morning.is_none() && self.day.is_none() && self.night.is_none()}
    pub fn valid(&self)->bool{
        [self.morning,self.day,self.night].into_iter().flatten().all(|slot|(1..=8).contains(&slot))
    }
    fn slot(&self,period:TimePeriod)->Option<usize>{
        let slot=match period{TimePeriod::Morning=>self.morning,TimePeriod::Day=>self.day,TimePeriod::Night=>self.night}?;
        ((1..=8).contains(&slot)).then_some(slot as usize-1)
    }
}

impl Npc{
    pub fn outfit_schedule(&self)->&OutfitSchedule{&self.habits.schedule}
    pub fn outfit_schedule_mut(&mut self)->&mut OutfitSchedule{&mut self.habits.schedule}

    /// Build a complete candidate first; a bad slot or resource cannot alter the NPC.
    pub fn apply_scheduled_outfit(&mut self,period:TimePeriod,lib:&Library)->Result<bool>{
        let Some(slot)=self.habits.schedule.slot(period) else{return Ok(false)};
        if self.current_outfit()==Some(slot){
            if self.active_outfit!=Some(slot){self.persist_outfit();}
            return Ok(false)
        }
        let next=self.outfit_at(slot,lib)?;
        let changed=next!=self.look;
        if changed || self.active_outfit!=Some(slot){self.accept_outfit(slot,next);}
        Ok(changed)
    }
}

impl World{
    /// Apply the current period after ticks or time skips. Invalid resources are
    /// left pending without a fallback. Returned indices need a render refresh.
    pub fn apply_outfit_schedules(&mut self,lib:&Library)->Vec<usize>{
        let period=TimePeriod::at_minutes(self.minutes);
        let mut changed=Vec::new();
        for (i,n) in self.residents.iter_mut().enumerate(){
            let paired=self.hug.is_some_and(|h|h.partner==i) || self.hands==Some(i)
                || self.floor_partner==Some(i) || self.social.invite.as_ref().is_some_and(|inv|inv.from==i);
            let busy=n.following || n.called || n.task.is_some() || n.until>self.minutes
                || n.who.activity.fixed() || matches!(n.who.activity,Activity::Talk|Activity::Hand|Activity::Trip|Activity::TripRecover)
                || n.reaction.is_some();
            if paired || busy || n.who.is_minor(){continue}
            if n.apply_scheduled_outfit(period,lib).unwrap_or(false){changed.push(i);}
        }
        changed
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    use crate::{library::{Character,Library},nav::Nav,pp::{Archive,Entry},profile::{Card,History},world::{Appearance,Atlas,Needs,Person,Temper}};
    use glam::Vec3;
    use std::collections::VecDeque;

    fn pack(names:&[&str])->Archive{
        Archive{path:Default::default(),entries:names.iter().map(|&name|(name.into(),Entry{name:name.into(),size:1,offset:0})).collect()}
    }
    fn library()->Library{
        let mut lib=Library::default();
        lib.characters.insert("demo".into(),Character::new(pack(&[]),vec![]));
        for id in ["base","second","third"]{
            lib.outfits.insert(id.into(),pack(&["a_0201.xx","a_0203.xx"]));
        }
        lib
    }
    fn npc()->Npc{
        Npc{
            who:Person::new("测试".into(),4,Vec3::ZERO,0.),
            look:Appearance{model:"demo".into(),outfit:"base".into(),..Default::default()},
            needs:Needs::default(),friendship:100.,affection:0.,jealousy:0.,desire:0.,temper:Temper::Calm,
            home:4,voice:0,outfits:Default::default(),styles:Default::default(),active_outfit:None,dropped:vec![],habits:Default::default(),
            milestones:0,origin:None,last_chat:-100.,following:false,called:false,memory:vec![],task:None,
            until:0.,path:VecDeque::new(),delay:0.,stuck:0.,reaction:None,trip_wait:0.,trip_seconds:0.,
        }
    }
    fn world()->World{
        let mut atlas=Atlas::default();atlas.maps.insert(4,Nav::default());
        let mut world=World::new(&Library::default(),&atlas).unwrap();
        world.minutes=6.*60.;world.residents.push(npc());world
    }

    #[test]
    fn period_boundaries_are_explicit(){
        for (minute,period) in [
            (0.,TimePeriod::Night),(5.*60.+59.,TimePeriod::Night),(6.*60.,TimePeriod::Morning),
            (11.*60.+59.9,TimePeriod::Morning),(12.*60.,TimePeriod::Day),(17.*60.+59.9,TimePeriod::Day),
            (18.*60.,TimePeriod::Night),(23.*60.+59.9,TimePeriod::Night),(24.*60.,TimePeriod::Night),
            (30.*60.,TimePeriod::Morning),
        ]{assert_eq!(TimePeriod::at_minutes(minute),period,"minute {minute}");}
    }

    #[test]
    fn legacy_defaults_are_disabled_and_preserve_looks(){
        let n=npc();
        let mut value=serde_json::to_value(&n).unwrap();
        value["habits"].as_object_mut().unwrap().remove("schedule");
        let old:Npc=serde_json::from_value(value).unwrap();
        assert!(old.outfit_schedule().is_disabled());
        assert_eq!(old.look,n.look);

        let card=Card::from_npc(&n);
        let mut value=serde_json::to_value(&card).unwrap();
        value["habits"].as_object_mut().unwrap().remove("schedule");
        let old:Card=serde_json::from_value(value).unwrap();
        assert!(old==card);
        let mut w=world();
        assert!(w.apply_outfit_schedules(&Library::default()).is_empty());
        assert_eq!(w.residents[0].look,n.look);
    }

    #[test]
    fn invalid_or_missing_slots_never_fall_back(){
        for slot in [0,2,9]{
            let mut w=world();let before=w.residents[0].look.clone();
            w.residents[0].habits.schedule.morning=Some(slot);
            w.residents[0].outfits[0]="base".into();
            assert!(w.apply_outfit_schedules(&library()).is_empty(),"slot {slot}");
            assert_eq!(w.residents[0].look,before,"slot {slot}");
        }
        let mut schedule=OutfitSchedule::default();schedule.morning=Some(9);
        assert!(!schedule.valid());
    }

    #[test]
    fn time_skips_apply_once_and_busy_residents_change_when_free(){
        let lib=library();let mut w=world();let n=&mut w.residents[0];
        n.outfits[0]="base".into();n.outfits[1]="second".into();n.outfits[2]="third".into();
        n.habits.schedule=OutfitSchedule{morning:Some(1),day:Some(2),night:Some(3)};
        n.following=true;
        assert!(w.apply_outfit_schedules(&lib).is_empty());
        assert_eq!(w.residents[0].look.outfit,"base");
        w.residents[0].following=false;
        assert_eq!(w.apply_outfit_schedules(&lib),Vec::<usize>::new());

        w.minutes=13.*60.;
        w.residents[0].who.activity=Activity::Sit;
        assert!(w.apply_outfit_schedules(&lib).is_empty());
        w.residents[0].who.activity=Activity::Idle;
        assert_eq!(w.apply_outfit_schedules(&lib),vec![0]);
        assert_eq!(w.residents[0].look.outfit,"second");
        assert!(w.apply_outfit_schedules(&lib).is_empty());

        w.minutes=23.*60.;
        assert_eq!(w.apply_outfit_schedules(&lib),vec![0]);
        assert_eq!(w.residents[0].look.outfit,"third");
        w.minutes=31.*60.;
        assert_eq!(w.apply_outfit_schedules(&lib),vec![0]);
        assert_eq!(w.residents[0].look.outfit,"base");
    }

    #[test]
    fn pairs_and_calls_defer_changes(){
        let lib=library();let mut w=world();let n=&mut w.residents[0];
        n.outfits[1]="second".into();n.habits.schedule.morning=Some(2);n.called=true;
        assert!(w.apply_outfit_schedules(&lib).is_empty());
        w.residents[0].called=false;
        w.hug=Some(crate::duet::Hug::new(0,crate::duet::Embrace::Front));
        assert!(w.apply_outfit_schedules(&lib).is_empty());
        w.hug=None;
        assert_eq!(w.apply_outfit_schedules(&lib),vec![0]);
    }

    #[test]
    fn save_card_and_history_roundtrip_schedule(){
        let mut n=npc();
        n.habits.schedule=OutfitSchedule{morning:Some(1),day:Some(2),night:Some(8)};
        let saved:Npc=serde_json::from_slice(&serde_json::to_vec(&n).unwrap()).unwrap();
        assert_eq!(saved.habits.schedule,n.habits.schedule);
        let card=Card::from_npc(&n);
        let saved:Card=serde_json::from_slice(&serde_json::to_vec(&card).unwrap()).unwrap();
        assert!(saved==card);

        let mut history=History::default();let original=npc();history.record(&original);
        history.record(&n);history.undo(&mut n);
        assert!(n.habits.schedule.is_disabled());
        history.redo(&mut n);
        assert_eq!(n.habits.schedule,OutfitSchedule{morning:Some(1),day:Some(2),night:Some(8)});
    }
}
