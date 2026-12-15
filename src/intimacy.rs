//! Configurable intimacy stages and desire accumulation. These are explicit
//! remake rules informed by the bundled guide, not claimed EXE-exact formulas.
use crate::world::{Npc,Rules,World};
use crate::rhythm::{Pulse,Route};
use glam::Vec3;

// Fixed-point bind coordinates keep the per-person layer Copy without
// losing sub-pixel detail. Serialize only the occupied prefix.
pub(crate) const MAX_SPOTS:usize=24;
const UNITS:f32=1024.;
const WET_STEPS:u8=160;
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq,serde::Serialize,serde::Deserialize)]
pub(crate) struct Spot([i16;3],u8,u8);
impl Spot{
    pub(crate) fn rest(self)->Vec3{Vec3::from_array(self.0.map(f32::from))/UNITS}
    pub(crate) fn wet(self)->f32{f32::from(self.1)/f32::from(WET_STEPS)}
    pub(crate) fn size(self)->u8{self.2}
    fn absorb(&mut self,other:Self){
        self.1=self.1.max(other.1);
        self.2=(self.2+other.2).min(4);
    }
}

#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub(crate) struct Spots{
    sites:[Spot;MAX_SPOTS],
    len:u8,
}
impl Spots{
    fn empty(&self)->bool{self.len==0}
    pub(crate) fn active(&self)->&[Spot]{&self.sites[..self.len as usize]}
}
impl serde::Serialize for Spots{
    fn serialize<S:serde::Serializer>(&self,s:S)->Result<S::Ok,S::Error>{
        serde::Serialize::serialize(self.active(),s)
    }
}
impl<'de> serde::Deserialize<'de> for Spots{
    fn deserialize<D:serde::Deserializer<'de>>(d:D)->Result<Self,D::Error>{
        struct List;
        impl<'de> serde::de::Visitor<'de> for List{
            type Value=Spots;
            fn expecting(&self,f:&mut std::fmt::Formatter)->std::fmt::Result{f.write_str("a list of skin deposits")}
            fn visit_seq<A:serde::de::SeqAccess<'de>>(self,mut seq:A)->Result<Spots,A::Error>{
                let mut spots=Spots::default();
                while let Some(s)=seq.next_element::<Spot>()?{
                    if spots.len as usize>=MAX_SPOTS || s.1>WET_STEPS || !(1..=4).contains(&s.2){
                        return Err(serde::de::Error::custom("invalid skin deposits"))
                    }
                    spots.sites[spots.len as usize]=s;
                    spots.len+=1;
                }
                Ok(spots)
            }
        }
        d.deserialize_seq(List)
    }
}

/// Transient skin layers survive wardrobe changes and saves, but do not
/// travel in character cards or change the underlying appearance.
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq,serde::Serialize,serde::Deserialize)]
#[serde(default)]
pub struct Marks{
    pub blood:bool,
    pub fluid:bool,
    pub outside:bool,
    #[serde(skip_serializing_if="Spots::empty")]
    pub(crate) spots:Spots,
    // Zero stops the clock once all sites are dry. Retain sub-frame time
    // across saves without changing the rendered layer.
    #[serde(skip_serializing_if="clock_stopped")]
    pub(crate) drying:u16,
}
fn clock_stopped(clock:&u16)->bool{*clock==0}
impl Marks{
    pub(crate) fn clean(&self)->bool{!self.blood && !self.fluid && !self.outside && self.spots.empty()}
    pub fn deposits(&self)->usize{self.spots.len as usize}

    /// Only paired adult skin hits enter here. Repeated hits feed an existing
    /// bead. At capacity consolidate the closest pair, not the oldest mark:
    /// later splashes in one area must not scrub an isolated, dry site.
    pub fn deposit(&mut self,rest:Vec3){
        let fresh=Spot((rest*UNITS).round().to_array().map(|x|x as i16),WET_STEPS,1);
        self.drying=self.drying.max(1);
        let count=self.deposits();
        let sites=&mut self.spots.sites;
        let mut closest=f32::INFINITY;
        let mut near=0;
        for (i,s) in sites[..count].iter().enumerate(){
            let d=s.rest().distance_squared(rest);
            if d<closest{closest=d;near=i;}
        }
        if closest<0.065*0.065{
            sites[near].absorb(fresh);
        }else if count<MAX_SPOTS{
            sites[count]=fresh;
            self.spots.len+=1;
        }else{
            let mut merge=None;
            for i in 1..count{
                let p=sites[i].rest();
                for (j,s) in sites[..i].iter().enumerate(){
                    let d=s.rest().distance_squared(p);
                    if d<closest{closest=d;merge=Some((i,j));}
                }
            }
            if let Some((i,j))=merge{
                let adjacent=sites[j];
                sites[i].absorb(adjacent);
                sites[j]=fresh;
            }else{
                sites[near].absorb(fresh);
            }
        }
    }

    /// Simulation seconds. Quantize GPU changes to 16 steps per second,
    /// but accumulate partial steps even at high frame rates.
    pub fn dry(&mut self,dt:f32){
        if self.drying==0 || dt<=0.{return}
        let time=u32::from(self.drying-1)+(dt.min(16.)*65536.).round() as u32;
        self.drying=(time%4096) as u16+1;
        let steps=(time/4096).min(255) as u8;
        if steps==0{return}
        let mut wet=false;
        for s in &mut self.spots.sites[..self.spots.len as usize]{
            s.1=s.1.saturating_sub(steps);
            wet|=s.1!=0;
        }
        if !wet{self.drying=0;}
    }
}

impl World{
    /// Only live paired play has a base embrace. Keep the first-action bonus
    /// on it, not on the animation bank: changing pose or reopening the same
    /// encounter does not count twice. Peaks are single-frame events.
    pub fn reward_link(&mut self,partner:usize,p:Pulse,r:&Rules){
        if p.dt<=0. || !(p.active || p.female_peak || p.male_peak){return}
        let Some(h)=self.hug.as_mut().filter(|h|h.partner==partner)else{return};
        if !self.residents[partner].who.can_date_player(&self.player){return}
        let first=!h.intimate;
        if !first && !p.female_peak && !p.male_peak{return}
        h.intimate=true;
        let n=&mut self.residents[partner];
        let gain=if first{20.}else{0.}
            +if p.male_peak{15.}else{0.}
            +if p.female_peak{100.}else{0.};
        n.affection=(n.affection+gain).min(r.max_stat);
        let event=match (p.female_peak,p.male_peak){
            (true,true)=>"彼此都很满足",
            (true,false)=>"她感到很满足",
            (false,true)=>"他感到很满足",
            _=>"亲密相伴",
        };
        let line=format!("和{}：{event}",n.who.name);
        n.remember(line.clone());
        self.social.record(self.minutes,line);
        if let Some(line)=n.progress(r){self.social.record(self.minutes,line);}
        if p.conception_event(){self.try_for_baby(partner,r);}
    }
    pub fn contact_marks(&mut self,partner:usize,p:Pulse){
        if p.dt<=0. || !self.residents[partner].who.can_date_player(&self.player){return}
        let n=&mut self.residents[partner];
        // Aiming, the alignment loop, anal entry and P/Q role swaps do not
        // count. The flag is consumed at contact, not when a button is pressed.
        if n.habits.virgin && p.route==Some(Route::Vaginal) && p.code.starts_with(['p','q'])
            && p.clip==4 && p.progress>=0.5{
            n.habits.virgin=false;
            n.who.marks.blood=true;
            self.player.marks.blood=true;
        }
        if p.male_peak{
            self.player.marks.fluid=true;
            if p.external{n.who.marks.outside=true;}
        }
        if p.spill.is_some(){n.who.marks.fluid=true;}
    }
}

pub fn default_green_affection()->f32{240.}
pub fn default_red_affection()->f32{1600.}
pub fn default_max_desire()->f32{500.}
pub fn default_desire_event_threshold()->f32{300.}
pub fn default_desire_gain_per_hour()->f32{18.}
pub fn default_hug_desire_gain_per_hour()->f32{60.}
pub fn default_desire_decay_per_hour()->f32{6.}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum IntimacyStage{Blue,Green,Red}
impl IntimacyStage{
    pub fn label(self)->&'static str{match self{Self::Blue=>"蓝色·初识",Self::Green=>"绿色·亲近",Self::Red=>"红色·亲密"}}
}

impl Npc{
    pub fn intimacy_stage(&self,r:&Rules)->IntimacyStage{
        if self.affection>=r.red_affection{IntimacyStage::Red}
        else if self.affection>=r.green_affection{IntimacyStage::Green}
        else{IntimacyStage::Blue}
    }
    pub fn desire_ready(&self,r:&Rules)->bool{self.desire>=r.desire_event_threshold}
}

pub(crate) fn advance(w:&mut World,r:&Rules,hours:f32){
    let held=w.hug.map(|h|h.partner);
    // Live linked playback returns before World::tick and advances the
    // partner on its own pulse. Only ordinary play and time skips come here.
    let seconds=hours*60./r.game_minutes_per_second;
    for (i,n) in w.residents.iter_mut().enumerate(){
        n.who.marks.dry(seconds);
        if !n.who.can_date_player(&w.player){continue}
        let nearby=n.who.area==w.player.area && w.player.activity!=crate::world::Activity::Rest
            && n.who.activity!=crate::world::Activity::Rest && n.who.pos.distance(w.player.pos)<16.;
        let delta=if held==Some(i){r.hug_desire_gain_per_hour}
            else if nearby{r.desire_gain_per_hour}else{-r.desire_decay_per_hour};
        n.desire=(n.desire+delta*hours).clamp(0.,r.max_desire);
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    use crate::world::{Appearance,Needs,Person,Temper};
    use std::collections::VecDeque;
    fn npc()->Npc{
        Npc{who:Person::new("测试".into(),4,Vec3::ZERO,0.),look:Appearance::default(),needs:Needs::default(),
            friendship:100.,affection:0.,jealousy:0.,desire:0.,temper:Temper::Calm,home:4,voice:0,
            outfits:Default::default(),styles:Default::default(),active_outfit:None,dropped:vec![],habits:Default::default(),milestones:0,origin:None,
            last_chat:-100.,following:false,called:false,memory:vec![],task:None,until:0.,path:VecDeque::new(),
            delay:0.,stuck:0.,reaction:None,trip_wait:0.,trip_seconds:0.}
    }
    #[test]
    fn rewards_follow_participants_and_events_not_proximity_or_playback(){
        use crate::{duet::{Embrace,Hug},world::{Activity,Atlas}};
        let mut atlas=Atlas::default();atlas.maps.insert(4,Default::default());
        let mut w=World::new(&Default::default(),&atlas).unwrap();
        let r=Rules::default();
        w.residents.extend([npc(),npc()]);
        w.advance(20.,&r);
        assert_eq!((w.residents[0].affection,w.residents[1].friendship),(0.,100.));
        w.player.activity=Activity::Walk;w.hands=Some(1);w.residents[1].who.activity=Activity::Hand;
        w.advance(10.,&r);
        let held=w.residents[1].affection;
        assert!(held>0. && w.residents[0].affection==0.);
        w.player.activity=Activity::Idle;w.residents[1].who.activity=Activity::Idle;w.hands=None;
        w.hug=Some(Hug::new(1,Embrace::Front));
        let p=Pulse{dt:0.05,active:true,..Default::default()};
        let peak=Pulse{female_peak:true,active:false,..p};
        let mut trial=w.pair_trial(1,&atlas);
        trial.reward_link(0,peak,&r);
        assert_eq!(trial.residents[0].affection,held);
        w.reward_link(0,peak,&r);
        w.reward_link(1,Pulse{dt:0.,..peak},&r);
        w.reward_link(1,Pulse{active:false,..p},&r);
        assert_eq!((w.residents[0].affection,w.residents[1].affection),(0.,held));
        for _ in 0..60{w.reward_link(1,p,&r);}
        assert_eq!(w.residents[1].affection,held+20.);
        w.reward_link(1,peak,&r);
        for _ in 0..120{w.reward_link(1,Pulse{active:false,female_holding:true,..p},&r);}
        assert_eq!(w.residents[1].affection,held+120.);
        w.reward_link(1,Pulse{male_peak:true,..p},&r);
        assert_eq!(w.residents[1].affection,held+135.);
        w.residents[1].affection=r.max_stat-1.;
        w.reward_link(1,Pulse{male_peak:true,..peak},&r);
        assert_eq!(w.residents[1].affection,r.max_stat);
    }

    #[test]
    fn bonuses_stop_on_leaving_the_table_or_cancelling_shared_rest(){
        use crate::world::{Activity,Atlas};
        let mut atlas=Atlas::default();atlas.maps.insert(4,Default::default());
        let mut w=World::new(&Default::default(),&atlas).unwrap();
        let r=Rules::default();
        w.residents.extend([npc(),npc()]);
        w.player.activity=Activity::Eat;
        for n in &mut w.residents{n.who.activity=Activity::Eat;n.until=w.minutes+30.;}
        w.residents[1].who.shared_seat=true;
        w.advance(15.,&r);
        assert_eq!((w.residents[0].affection,w.residents[1].affection),(0.,r.outing_affection*0.5));
        w.player.stand();w.advance(20.,&r);
        assert_eq!(w.residents[1].affection,r.outing_affection*0.5);
        w.player.activity=Activity::Rest;w.residents[1].who.activity=Activity::Rest;
        w.sleep_partner=Some(1);w.wake_or_stand(&atlas);
        assert_eq!(w.residents[1].affection,r.outing_affection*0.5);
        w.residents[1].who.activity=Activity::Rest;w.sleep_partner=Some(1);
        let mut rest=crate::life::Rest::begin(&mut w,60.,&r);
        assert!(rest.step(&mut w,&atlas,usize::MAX));
        assert_eq!(w.residents[1].affection,r.outing_affection*0.5+40.);
        assert_eq!(w.residents[0].affection,0.);
    }

    #[test]
    fn deposits_load_sparse_legacy_saves_and_dry_independently(){
        let old=serde_json::json!({"blood":false,"fluid":true,"outside":true});
        let legacy:Marks=serde_json::from_value(old.clone()).unwrap();
        assert!(legacy.fluid && legacy.outside && legacy.deposits()==0);
        assert_eq!(serde_json::to_value(legacy).unwrap(),old);
        let unmarked=serde_json::to_value(npc().who).unwrap();
        assert!(unmarked.get("marks").is_none());
        assert!(serde_json::from_value::<Person>(unmarked).unwrap().marks.clean());

        let mut m=Marks::default();
        let a=Vec3::new(-0.5,2.,0.25);
        let b=Vec3::new(1.,5.,-0.25);
        m.deposit(a);
        let fresh=m;
        m.dry(0.);
        assert_eq!(m,fresh);
        for _ in 0..1280{m.dry(1./256.);}
        m.deposit(b);
        m.dry(0.012);
        assert!(!m.outside && !m.clean());
        assert_eq!((m.spots.sites[0].rest(),m.spots.sites[1].rest()),(a,b));
        assert_eq!((m.spots.sites[0].wet(),m.spots.sites[1].wet()),(0.5,1.));
        let saved=serde_json::to_value(m).unwrap();
        assert_eq!(saved["spots"].as_array().unwrap().len(),2);
        let mut loaded:Marks=serde_json::from_value(saved).unwrap();
        assert_eq!(loaded,m);
        loaded.dry(5.);
        assert_eq!((loaded.spots.sites[0].wet(),loaded.spots.sites[1].wet()),(0.,0.5));
        loaded.dry(500.);
        let dry=loaded;
        loaded.dry(86400.);
        assert_eq!(loaded,dry);
        assert_eq!(loaded.deposits(),2);
        loaded.deposit(a);
        assert_eq!(loaded.deposits(),2);
        assert_eq!((loaded.spots.sites[0].size(),loaded.spots.sites[0].wet()),(2,1.));
        assert_eq!(loaded.spots.sites[1].wet(),0.);
    }

    #[test]
    fn dense_splashes_preserve_isolated_sites_and_bound_save_size(){
        let mut m=Marks::default();
        let isolated=Vec3::Y*12.;
        m.deposit(isolated);
        m.dry(30.);
        for i in 0..MAX_SPOTS*2{m.deposit(Vec3::X*(i as f32*0.1));}
        m.deposit(-isolated);
        assert_eq!(m.deposits(),MAX_SPOTS);
        assert!(m.spots.active().iter().any(|s|s.rest()==isolated && s.wet()==0.));
        assert!(m.spots.active().iter().any(|s|s.rest()==-isolated && s.wet()==1.));
        let mut value=serde_json::to_value(m).unwrap();
        assert_eq!(serde_json::from_value::<Marks>(value.clone()).unwrap(),m);
        let spots=value["spots"].as_array_mut().unwrap();
        spots.push(spots[0].clone());
        assert!(serde_json::from_value::<Marks>(value).is_err());
    }

    #[test]
    fn first_contact_and_residue_survive_changes_and_clear_only_after_each_bath(){
        use crate::world::{Activity,Atlas,Input,Action};
        let mut atlas=Atlas::default();atlas.maps.insert(4,Default::default());atlas.maps.insert(6,Default::default());
        let mut w=World::new(&Default::default(),&atlas).unwrap();
        let mut r=Rules::default();r.social.enabled=false;
        w.residents.extend([npc(),npc()]);
        w.residents[1].habits.virgin=true;
        let entry=Pulse{code:"p10",clip:4,progress:0.6,dt:0.03,route:Some(Route::Vaginal),..Default::default()};
        for p in [Pulse{dt:0.,..entry},Pulse{clip:3,route:Some(Route::Anal),..entry},Pulse{clip:2,..entry},
            Pulse{progress:0.35,..entry},Pulse{code:"q40",clip:7,..entry}]{
            w.contact_marks(1,p);
            assert!(w.residents[1].habits.virgin && w.residents[1].who.marks.clean() && w.player.marks.clean());
        }
        let mut trial=w.pair_trial(1,&atlas);
        trial.contact_marks(0,entry);
        assert!(!trial.residents[0].habits.virgin && trial.player.marks.blood);
        assert!(w.residents[1].habits.virgin && w.player.marks.clean());
        w.contact_marks(1,Pulse{code:"q70",..entry});
        assert!(!w.residents[1].habits.virgin && w.residents[1].who.marks.blood && w.player.marks.blood);
        assert!(w.residents[0].who.marks.clean());
        w.contact_marks(1,Pulse{clip:24,male_peak:true,..entry});
        assert!(!w.residents[1].who.marks.fluid && w.player.marks.fluid);
        w.contact_marks(1,Pulse{clip:42,spill:entry.route,..entry});
        w.contact_marks(1,Pulse{clip:30,external:true,male_peak:true,..entry});
        w.residents[1].who.marks.deposit(Vec3::Y);
        w.residents[1].redress();
        w.change_map(&atlas,6,None,&r).unwrap();
        let mut w:World=serde_json::from_slice(&serde_json::to_vec(&w).unwrap()).unwrap();
        let mut marks=Marks{blood:true,fluid:true,outside:true,..Default::default()};
        marks.deposit(Vec3::Y);
        assert_eq!(w.residents[1].who.marks,marks);
        w.advance(12.*r.game_minutes_per_second,&r);
        marks.dry(12.);
        assert_eq!(w.residents[1].who.marks.spots.sites[0].wet(),0.);
        assert_eq!(w.residents[1].who.marks,marks);
        assert!(w.player.marks.blood && w.player.marks.fluid);
        w.player.activity=Activity::Wash;
        w.tick(&atlas,&r,Input{direction:Vec3::X,..Default::default()},0.01);
        assert!(w.player.marks.blood,"walking away interrupted the wash");
        w.player.activity=Activity::Soak;
        assert_eq!(w.use_environment(&atlas,&r).unwrap(),Action::Stand);
        assert!(w.player.marks.clean());
        assert_eq!(w.residents[1].who.marks,marks);
        w.residents[1].who.activity=Activity::Wash;
        w.residents[1].redirect();
        assert_eq!(w.residents[1].who.marks,marks);
        w.residents[1].who.activity=Activity::Soak;
        w.residents[1].until=w.minutes+1.;
        w.tick(&atlas,&r,Input::default(),0.01);
        assert_eq!(w.residents[1].who.marks,marks);
        w.advance(1.,&r);w.tick(&atlas,&r,Input::default(),0.01);
        assert!(w.residents[1].who.marks.clean());
        w.contact_marks(1,entry);
        assert!(w.player.marks.clean() && w.residents[1].who.marks.clean());
    }

    #[test]
    fn only_a_completed_shared_bath_cleans_both_participants(){
        use crate::duet::{Embrace,Hug};
        let mut atlas=crate::world::Atlas::default();atlas.maps.insert(4,Default::default());
        let mut w=World::new(&Default::default(),&atlas).unwrap();
        w.residents.extend([npc(),npc()]);
        let r=Rules::default();
        let mut stains=Marks{blood:true,fluid:true,outside:true,..Default::default()};
        stains.deposit(Vec3::X);
        stains.dry(20.);
        for kind in [Embrace::WashFront,Embrace::WashBack,Embrace::TogetherSoak]{
            w.player.marks=stains;
            for n in &mut w.residents{n.who.marks=stains;}
            for interrupted in [true,false]{
                w.hug=Some(Hug::new(1,kind));
                w.tick_hug(false,if interrupted{0.1}else{1.},&r);
                assert_eq!(w.hug.unwrap().steady(),!interrupted);
                assert_eq!((w.player.marks,w.residents[1].who.marks),(stains,stains));
                w.hug.as_mut().unwrap().release();
                w.tick_hug(false,1.5,&r);
                assert!(w.hug.is_none());
                let expected=if interrupted{stains}else{Marks::default()};
                assert_eq!((w.player.marks,w.residents[1].who.marks),(expected,expected));
                assert_eq!(w.residents[0].who.marks,stains);
            }
        }
    }

    #[test]
    fn stage_thresholds_and_desire_are_configurable(){
        let mut r=Rules::default();
        let mut atlas=crate::world::Atlas::default();atlas.maps.insert(4,crate::nav::Nav::default());
        let mut w=World::new(&crate::library::Library::default(),&atlas).unwrap();
        w.residents.push(npc());
        let n=&mut w.residents[0];
        assert_eq!(n.intimacy_stage(&r),IntimacyStage::Blue);
        n.affection=r.green_affection;assert_eq!(n.intimacy_stage(&r),IntimacyStage::Green);
        n.affection=r.red_affection;assert_eq!(n.intimacy_stage(&r),IntimacyStage::Red);
        n.desire=r.max_desire+20.;advance(&mut w,&r,0.);assert_eq!(w.residents[0].desire,r.max_desire);
        r.green_affection=100.;r.red_affection=200.;w.residents[0].affection=150.;
        assert_eq!(w.residents[0].intimacy_stage(&r),IntimacyStage::Green);

        let mut n=npc();
        n.desire=0.;
        let mut value=serde_json::to_value(&n).unwrap();value.as_object_mut().unwrap().remove("desire");
        assert_eq!(serde_json::from_value::<Npc>(value).unwrap().desire,0.);
        w.residents[0].desire=0.;w.advance(60.,&r);
        assert_eq!(w.residents[0].desire,r.desire_gain_per_hour);
        w.hug=Some(crate::duet::Hug::new(0,crate::duet::Embrace::Front));w.advance(60.,&r);
        assert_eq!(w.residents[0].desire,r.desire_gain_per_hour+r.hug_desire_gain_per_hour);
        w.hug=None;w.residents[0].who.area=5;w.advance(60.,&r);
        assert_eq!(w.residents[0].desire,r.desire_gain_per_hour+r.hug_desire_gain_per_hour-r.desire_decay_per_hour);
    }
}
