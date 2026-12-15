//! Deterministic daily simulation. Content comes from the local library. Timings
//! and social rules are independently editable in rules.json.
use crate::{Result,error,library::{Library,has_outerwear},nav::{Nav,Kind,Anchor,forward,horizontal,yaw,STANDING_HEIGHT},legacy::LegacyWorld};
use std::collections::{BTreeMap,BTreeSet,VecDeque,HashSet};
use serde::{Serialize,Deserialize};
use glam::Vec3;
use crate::life::{Reservations,facility,dining,bed};

pub const START_AREA:u32=4;
pub const MAX_RESIDENTS:usize=96;

#[derive(Clone,Serialize,Deserialize,Debug)]
pub struct Rules{
    pub game_minutes_per_second:f32,
    #[serde(default="crate::family::default_chance")]
    pub conception_chance:f32,
    pub walk_speed:f32,
    pub run_speed:f32,
    pub sprint_speed:f32,
    pub resident_speed:f32,
    pub interaction_range:f32,
    pub conversation_range:f32,
    pub greeting_friendship:f32,
    pub shared_meal_friendship:f32,
    pub outing_affection:f32,
    pub max_stat:f32,
    pub mood_threshold:f32,
    #[serde(default="crate::intimacy::default_green_affection")]
    pub green_affection:f32,
    #[serde(default="crate::intimacy::default_red_affection")]
    pub red_affection:f32,
    #[serde(default="crate::intimacy::default_max_desire")]
    pub max_desire:f32,
    #[serde(default="crate::intimacy::default_desire_event_threshold")]
    pub desire_event_threshold:f32,
    #[serde(default="crate::intimacy::default_desire_gain_per_hour")]
    pub desire_gain_per_hour:f32,
    #[serde(default="crate::intimacy::default_hug_desire_gain_per_hour")]
    pub hug_desire_gain_per_hour:f32,
    #[serde(default="crate::intimacy::default_desire_decay_per_hour")]
    pub desire_decay_per_hour:f32,
    pub hunger_per_hour:f32,
    pub energy_per_hour:f32,
    pub hygiene_per_hour:f32,
    pub bladder_per_hour:f32,
    pub stale_minutes:f32,
    pub wake_hour:u32,
    #[serde(default)]
    pub social:crate::social::SocialRules,
}
impl Default for Rules{
    fn default()->Self{serde_json::from_str(include_str!("../rules.json")).expect("built-in rules")}
}
impl Rules{
    pub fn load(path:&std::path::Path)->Result<Self>{
        let r:Self=if path.is_file(){serde_json::from_slice(&std::fs::read(path)?)?}else{Self::default()};
        if !(0.01..=30.).contains(&r.game_minutes_per_second) || r.wake_hour>23
        || !(0.0..=1.0).contains(&r.conception_chance)
        || [r.walk_speed,r.run_speed,r.sprint_speed,r.resident_speed,r.interaction_range,r.conversation_range]
            .iter().any(|v|!(0.1..=250.).contains(v)) || r.max_stat<=0. || r.mood_threshold>r.max_stat
        || r.green_affection<0. || r.green_affection>=r.red_affection || r.red_affection>r.max_stat
        || r.max_desire<=0. || !(0.0..=r.max_desire).contains(&r.desire_event_threshold)
        || [r.desire_gain_per_hour,r.hug_desire_gain_per_hour,r.desire_decay_per_hour]
            .iter().any(|v|!v.is_finite()||*v<0.){
            return Err(error("rules.json 中的时间、关系、距离或速度不在有效范围内"))
        }
        r.social.validate()?;
        Ok(r)
    }
}

#[derive(Default)]
pub struct Atlas{
    pub maps:BTreeMap<u32,Nav>,
    // Immutable for an installed atlas. Test and synthetic atlases use BFS directly.
    routes:BTreeMap<u32,BTreeMap<u32,usize>>,
}
impl Atlas{
    pub fn load(lib:&Library)->Result<Self>{
        let mut maps=BTreeMap::new();
        for m in lib.maps.values(){
            match Nav::load(lib,m){
                Ok(nav)=>{maps.insert(m.id,nav);},
                Err(e)=>eprintln!("{} 暂时不能进入，{e}",m.title)
            }
        }
        if maps.is_empty(){return Err(error("没有可用的地图"))}
        let mut atlas=Self{maps,routes:BTreeMap::new()};
        atlas.routes=atlas.maps.keys().map(|&start|(start,atlas.door_routes(start))).collect();
        Ok(atlas)
    }
    pub fn next_door(&self,start:u32,dest:u32)->Option<usize>{
        if start==dest{return None}
        if let Some(row)=self.routes.get(&start){return row.get(&dest).copied()}
        self.door_routes(start).get(&dest).copied()
    }
    fn door_routes(&self,start:u32)->BTreeMap<u32,usize>{
        let mut result=BTreeMap::new();
        let mut seen=HashSet::from([start]);
        let mut todo=VecDeque::from([(start,None)]);
        while let Some((area,first))=todo.pop_front(){
            let Some(nav)=self.maps.get(&area) else{continue};
            for (i,a) in nav.anchors.iter().enumerate(){
                if let Kind::Door(id)=a.kind{
                    if !self.maps.contains_key(&id) || !seen.insert(id){continue}
                    let step=first.unwrap_or(i);
                    result.insert(id,step);todo.push_back((id,Some(step)));
                }
            }
        }
        result
    }
    pub fn entry(&self,area:u32,at:Option<Vec3>,index:usize)->Vec3{
        let nav=&self.maps[&area];
        if let Some(p)=at{
            if let Some(h)=nav.floor(p){
                if (p.y-h).abs()<12.{
                    let feet=p.with_y(h);
                    let corrected=nav.travel(feet,Vec3::ZERO,1.7);
                    if nav.body_clear(corrected,1.68,STANDING_HEIGHT) && (corrected==feet || nav.clear(feet,corrected)){
                        return corrected
                    }
                }
            }
        }
        nav.spawn(index)
    }
}

#[derive(Default,Debug,Copy,Clone,PartialEq,Serialize,Deserialize)]
pub enum Activity {
    #[default] Idle, Walk, Run, Sit, Lean, Rest, Eat, Wash, Read, Pray, Toilet, Talk, Hand, Write, Piano, Soak, Swim,
    Crouch, FloorSit, Stretch, FloorLie, ChinRest, DeskNap, DeskLean, SideLean, Trip, TripRecover,
    Exhausted(crate::spar::Recovery),
}
impl Activity{
    pub fn label(self)->&'static str{
        use Activity::*;
        match self{
            Idle=>"休息中",Walk=>"散步中",Run=>"跑步中",Sit=>"坐着",Lean=>"靠坐",Rest=>"睡眠中",Eat=>"用餐中",
            Wash=>"洗漱中",Read=>"阅读中",Pray=>"祈愿中",Toilet=>"使用洗手间",Talk=>"交谈中",Hand=>"牵手中",Write=>"写字中",Piano=>"弹琴中",Soak=>"泡澡中",Swim=>"游泳中",
            SideLean=>"侧靠",Crouch=>"蹲下",FloorSit=>"席地坐",Stretch=>"伸腿坐",FloorLie=>"躺下休息",
            ChinRest=>"托腮",DeskNap=>"伏桌休息",DeskLean=>"桌边靠坐",
            Trip=>"失去平衡",TripRecover=>"正在站稳",
            Exhausted(phase)=>phase.label(),
        }
    }
    pub fn clip(self,player:bool)->usize{
        use Activity::*;
        match self{
            Walk=>2,Run=>3,Sit=>6,Lean=>8,Rest=>if player{305}else{333},
            Eat=>if player{6}else{431},Read=>if player{302}else{360},
            Hand=>122,Swim=>4,Soak=>16,
            SideLean=>if player{8}else{310},
            Crouch|FloorSit|Stretch if player=>302,
            FloorSit=>315,Crouch=>313,Stretch=>324,FloorLie=>if player{305}else{333},
            ChinRest if !player=>361,DeskNap if !player=>362,DeskLean if !player=>365,
            Trip if !player=>305,TripRecover if !player=>306,
            Exhausted(phase) if !player=>phase.pose().0,
            Wash=>if player{16}else{383},Toilet=>if player{302}else{322},
            Pray if !player=>401,Write if !player=>359,Piano if !player=>363,
            _=>1
        }
    }
    pub fn fixed(self)->bool{self.on_floor() || self.desk() || matches!(self,Self::Sit|Self::Lean|Self::SideLean|Self::Rest|Self::Eat|Self::Wash|Self::Pray|Self::Toilet|Self::Soak|Self::Exhausted(_))}
}


#[derive(Debug,Clone,Serialize,Deserialize)]
pub struct Person{
    pub name:String,
    #[serde(default)]
    pub family:crate::family::Family,
    #[serde(default="crate::family::full_stamina")]
    pub stamina:f32,
    pub area:u32,
    pub pos:Vec3,
    pub yaw:f32,
    pub activity:Activity,
    pub return_to:Option<Vec3>,
    // A resident eating independently at the next table is not a guest.
    #[serde(default,skip_serializing_if="std::ops::Not::not")]
    pub(crate) shared_seat:bool,
    #[serde(default,skip_serializing_if="crate::intimacy::Marks::clean")]
    pub marks:crate::intimacy::Marks,
    #[serde(skip)]
    pub(crate) jump:Option<crate::life::movement::Jump>,
    // A new destination may be requested while AX is still lowering the
    // utensils. Keep that request, but do not start walking in the chair.
    #[serde(skip)]
    desk_rise:f32,
}
impl Person{
    pub fn new(name:String,area:u32,pos:Vec3,yaw:f32)->Self{
        Self{name,area,pos,yaw,family:Default::default(),stamina:crate::family::full_stamina(),
            activity:Activity::Idle,return_to:None,shared_seat:false,marks:Default::default(),jump:None,desk_rise:0.}
    }
    pub fn stand(&mut self){
        self.jump=None;
        self.shared_seat=false;
        self.activity=Activity::Idle;
        if let Some(pos)=self.return_to.take(){self.pos=pos}
    }
    pub fn use_anchor(&mut self,a:&Anchor,activity:Activity){
        self.jump=None;
        self.shared_seat=false;
        self.desk_rise=0.;
        if self.return_to.is_none(){self.return_to=Some(self.pos)}
        self.pos=a.pos;
        self.yaw=a.yaw;
        self.activity=activity;
    }
    pub fn face(&mut self,p:Vec3,dt:f32){
        let desired=yaw(p-self.pos);
        let diff=desired-self.yaw;
        self.yaw+=diff.sin().atan2(diff.cos())*(dt*11.).min(1.);
    }
}


#[derive(Debug,Clone,Serialize,Deserialize,PartialEq)]
#[serde(default)]
pub struct Appearance{
    pub model:String,
    /// Derived from the world clock, not part of a transferable appearance.
    #[serde(skip)]
    pub pregnancy_day:u8,
    pub outfit:String,
    pub extras:BTreeMap<u16,String>,
    pub height:f32,
    pub width:f32,
    pub head_scale:f32,
    pub hair:[f32;3],
    pub eyes:[f32;3],
    pub top:[f32;3],
    pub bottom:[f32;3],
    pub hair_parts:[String;3],
    pub accessories:bool,
    pub skin:[f32;3],
    pub drape:f32,
    pub features:crate::profile::Features,
    #[serde(skip_serializing_if="crate::profile::Body::is_default")]
    pub body:crate::profile::Body,
    pub face_width:f32,
    pub brow_height:f32,
    pub eye_spacing:f32,
    pub lip_width:f32,
    pub head_model:String,
    /// The optional 0202 piece (often sleeves), independent of the outfit layer.
    pub show_jacket:bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub inner_layer:bool,
    /// Individually removed garments; body geometry is never deleted.
    #[serde(default,skip_serializing_if="BTreeSet::is_empty")]
    pub removed_parts:BTreeSet<u16>,
}
impl Default for Appearance{
    fn default()->Self{
        Self{model:String::new(),pregnancy_day:0,outfit:String::new(),extras:BTreeMap::new(),height:1.,width:1.,head_scale:1.,
            body:Default::default(),
            hair:[1.;3],eyes:[1.;3],top:[1.;3],bottom:[1.;3],hair_parts:Default::default(),accessories:true,show_jacket:true,inner_layer:false,skin:[1.;3],drape:1.,features:Default::default(),face_width:1.,brow_height:0.,eye_spacing:1.,lip_width:1.,head_model:String::new(),removed_parts:Default::default()}
    }
}

#[derive(Debug,Clone,Serialize,Deserialize)]
pub struct Needs{
    pub hunger:f32,
    pub fatigue:f32,
    pub hygiene:f32,
    pub bladder:f32,
}
impl Default for Needs{
    fn default()->Self{Self{hunger:25.,fatigue:8.,hygiene:10.,bladder:13.}}
}
impl Needs{
    fn tick(&mut self,start:f32,end:f32,activity:Activity,until:f32,r:&Rules,habits:&crate::profile::Habits){
        use Activity::*;
        let hours=(end-start)/60.;
        let active=if until==0.{hours}else{(end.min(until)-start).max(0.)/60.};
        // These pressures count down to zero over the actual booking, not
        // on entry or on stand-up. The ratio also works halfway through a
        // saved meal. Only time *after* the deadline builds pressure again.
        let pressure=|value:f32,rate:f32,treating:bool|{
            if treating && until>start {
                let left=(until-end).max(0.)/(until-start);
                (value*left+rate*(hours-active)).clamp(0.,100.)
            }else{(value+rate*hours).clamp(0.,100.)}
        };
        let hunger=r.hunger_per_hour*if habits.foodie{1.25}else{1.};
        self.hunger=pressure(self.hunger,hunger,activity==Eat);
        self.hygiene=pressure(self.hygiene,r.hygiene_per_hour,matches!(activity,Wash|Soak));
        self.bladder=pressure(self.bladder,r.bladder_per_hour,activity==Toilet);

        // Rest is by elapsed time, not a complete refill for any length
        // of nap. Growth modifiers apply only during the waking interval.
        let recovery=match activity{
            Rest=>35.,
            DeskNap|FloorLie=>25.,
            Sit|Lean|SideLean|DeskLean|ChinRest|FloorSit|Stretch|Crouch=>18.,
            _=>0.,
        };
        let mut rate=r.energy_per_hour;
        if habits.sleepy{rate+=r.energy_per_hour*0.22;}
        if habits.athletic{rate-=r.energy_per_hour*0.25;}
        let resting=if recovery>0.{active}else{0.};
        self.fatigue=((self.fatigue-recovery*resting).max(0.)+rate*(hours-resting)).clamp(0.,100.);
    }
}
#[derive(Clone,Copy,Debug,PartialEq,Eq,Serialize,Deserialize)]
pub enum Temper{Calm,Active,Reserved,Independent}
impl Temper{
    pub fn label(self)->&'static str{
        match self{Self::Calm=>"温和",Self::Active=>"活泼",Self::Reserved=>"内向",Self::Independent=>"独立"}
    }
    pub fn values()->[Self;4]{[Self::Calm,Self::Active,Self::Reserved,Self::Independent]}
}

#[derive(Clone,Debug,Serialize,Deserialize)]
pub struct Npc{
    pub who:Person,
    pub look:Appearance,
    pub needs:Needs,
    pub friendship:f32,
    pub affection:f32,
    pub jealousy:f32,
    #[serde(default)]
    pub desire:f32,
    pub temper:Temper,
    pub home:u32,
    pub voice:u8,
    pub outfits:[String;8],
    #[serde(default)]
    pub styles:[Option<crate::profile::Style>;8],
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub active_outfit:Option<usize>,
    #[serde(default,skip_serializing_if="Vec::is_empty")]
    pub(crate) dropped:Vec<crate::ground::Dropped>,
    #[serde(default)]
    pub habits:crate::profile::Habits,
    #[serde(default)]
    pub milestones:u8,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub origin:Option<crate::legacy::Details>,
    pub last_chat:f32,
    pub following:bool,
    pub called:bool,
    pub memory:Vec<String>,
    #[serde(default)]
    pub task:Option<(u32,usize)>,
    #[serde(default)]
    pub until:f32,
    #[serde(skip)]
    pub path:VecDeque<Vec3>,
    #[serde(skip)]
    pub delay:f32,
    #[serde(skip)]
    pub stuck:f32,
    #[serde(skip)]
    pub reaction:Option<crate::posture::Reaction>,
    #[serde(skip)]
    pub trip_wait:f32,
    #[serde(skip)]
    pub trip_seconds:f32,
}
#[derive(Clone,Copy,PartialEq,Eq,Debug)]
pub enum Mood{Neutral,Friend,Love,Jealous}
impl Npc {
    pub fn mood(&self,r:&Rules)->Mood{
        let high=self.friendship.max(self.affection).max(self.jealousy);
        if high<r.mood_threshold{Mood::Neutral}
        else if high==self.jealousy{Mood::Jealous}
        else if high==self.affection{Mood::Love}
        else{Mood::Friend}
    }
    pub fn label(&self)->&'static str{
        if self.who.infant(){return if self.who.activity==Activity::Eat{"哺乳中"}else{"照料中"}}
        if self.who.activity==Activity::Hand{"牵手中"}else if self.following{"同行中"}else if self.called{"正赶来"}else{self.who.activity.label()}
    }
    pub fn new(lib:&Library,model:&str,person:Person,i:usize)->Result<Self>{
        let outfit=lib.preferred_outfit(model).ok_or_else(||error("找不到完整的服装套装"))?;
        let c=lib.characters.get(model).ok_or_else(||error(format!("找不到角色 {model}")))?;
        let outfits:[String;8]=std::array::from_fn(|j|c.outfits.get(j).cloned().unwrap_or_default());
        // A transient fallback must never replace a legacy wardrobe slot.
        let active_outfit=outfits.iter().position(|id|id==&outfit);
        let mut n=Self::from_wardrobe(person,Appearance{model:model.into(),outfit,..Default::default()},outfits,active_outfit,i);
        n.who.family.id=i as u64+1;
        n.reset_desire();
        Ok(n)
    }
    pub(crate) fn from_wardrobe(person:Person,look:Appearance,outfits:[String;8],active_outfit:Option<usize>,i:usize)->Self{
        let seed=look.model.bytes().fold(0usize,|v,x|v.wrapping_mul(31).wrapping_add(x as usize));
        Self{who:person,look,
            needs:Needs::default(),friendship:100.,affection:0.,jealousy:0.,desire:0.,
            temper:Temper::values()[seed%4],home:[6,7,8,10,12][seed%5],voice:(seed%11) as u8,
            styles:Default::default(),active_outfit,dropped:vec![],
            habits:crate::profile::Habits{virgin:true,..Default::default()},milestones:0,origin:None,
            outfits,last_chat:-100.,following:false,called:false,memory:vec![],task:None,
            until:0.,path:VecDeque::new(),delay:10.+i as f32*2.,stuck:0.,reaction:None,
            trip_wait:18.+i as f32*3.,trip_seconds:0.}
    }
    pub fn redirect(&mut self){
        self.reaction=None;
        self.trip_seconds=0.;
        self.begin_desk_rise();
        self.who.stand();
        self.path.clear();
        self.task=None;
        self.until=0.;
        self.delay=0.;
        self.stuck=0.;
    }
    pub fn remember(&mut self,entry:String){
        if self.memory.len()>=20 {self.memory.remove(0);}
        self.memory.push(entry);
    }
    fn settle(&mut self,r:&Rules){
        self.friendship=self.friendship.clamp(0.,r.max_stat);
        self.affection=self.affection.clamp(0.,r.max_stat);
        self.jealousy=self.jealousy.clamp(0.,r.max_stat);
        self.desire=self.desire.clamp(0.,r.max_desire);
    }
}

#[derive(Debug,Clone,Serialize,Deserialize)]
pub struct World{
    pub version:u32,
    pub name:String,
    pub player:Person,
    /// This belongs to the player, not the currently selected resident.
    #[serde(default,skip_serializing_if="std::ops::Not::not")]
    pub player_undressed:bool,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub player_ground:Option<crate::ground::Placement>,
    #[serde(default,skip_serializing_if="std::ops::Not::not")]
    pub player_detail_hidden:bool,
    pub residents:Vec<Npc>,
    pub minutes:f32,
    pub selected:usize,
    pub rng:u64,
    #[serde(skip)]
    pub strike:Option<crate::spar::Strike>,
    #[serde(skip)]
    pub family_notice:Option<String>,
    // A paired pose belongs to the current play session, not to a save slot.
    #[serde(skip)]
    pub hug:Option<Hug>,
    #[serde(skip)]
    pub hands:Option<usize>,
    #[serde(skip)]
    pub sleep_partner:Option<usize>,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub floor_partner:Option<usize>,
    #[serde(skip)]
    pub hand_link:crate::duet::HandLink,
    #[serde(default)]
    pub social:crate::social::SocialLife,
    #[serde(default)]
    pub import_notes:Vec<String>,
}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum Interact{Greet,Chat,Call,Follow,Meal,Relax,Gift,Goodbye,Embrace}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum Action{None,Door,Seat,Bed,Wardrobe,Wash,Toilet,Pray,Stand}
#[derive(Debug,Clone,Copy,Default)]
pub struct Input{
    pub direction:Vec3,
    pub walk:bool,
    pub sprint:bool,
}


pub use crate::duet::{Approach, Embrace, Hug};

#[path="life/seats.rs"]
mod seats;

impl World{
    pub fn new(lib:&Library,atlas:&Atlas)->Result<Self>{
        let area=if atlas.maps.contains_key(&START_AREA){START_AREA}else{*atlas.maps.keys().next().ok_or_else(||error("没有可用地图"))?};
        let pos=atlas.entry(area,(area==4).then_some(Vec3::new(2.,0.,23.)),0);
        let player=Person::new("旅人".into(),area,pos,std::f32::consts::PI);
        let mut residents=Vec::new();
        if let Some(id)=lib.characters.get_key_value("sample_004").or_else(||lib.characters.first_key_value()).map(|(id,_)|id){
            // Use the same clearance as normal interactions. In some versions of
            // the living room the old fixed position clips a corner of the table.
            let nav=&atlas.maps[&area];
            let front=forward(player.yaw);
            let p=[front*8.+Vec3::X*3.,front*6.,-Vec3::X*6.,Vec3::X*6.]
                .into_iter().map(|offset|nav.travel(pos,offset,1.7))
                .find(|&p|p.distance(pos)>=4. && (p.y-pos.y).abs()<1. && nav.clear(pos,p))
                .unwrap_or_else(||nav.spawn(1));
            let mut npc=Npc::new(lib,id,Person::new(lib.resident_name(id).into(),area,p,yaw(pos-p)),0)?;
            if lib.outfits.get("COS2").is_some_and(has_outerwear){
                npc.look.outfit="COS2".into();
                npc.outfits[0]="COS2".into();
                npc.active_outfit=Some(0);
            }
            npc.temper=Temper::Calm; npc.voice=0; npc.home=6; npc.delay=35.;
            residents.push(npc);
        }
        Ok(Self{version:1,name:"初夏".into(),minutes:9.*60.,selected:0,rng:0x6a53_3321,player,player_undressed:false,player_ground:None,player_detail_hidden:false,residents,hug:None,hands:None,sleep_partner:None,floor_partner:None,hand_link:Default::default(),social:Default::default(),import_notes:vec![],strike:None,family_notice:None})
    }
    /// F7 borrows only the two performers and their looks. Reservations,
    /// other residents' indices and old floor positions belong to the live map.
    pub fn pair_trial(&self,partner:usize,atlas:&Atlas)->Self{
        let mut player=self.player.clone();
        player.stand();
        let mut guest=self.residents[partner].clone();
        guest.who.stand();
        guest.who.area=player.area;
        guest.who.pos=player.pos;
        guest.dropped.clear();
        let mut trial=Self{
            version:self.version,name:self.name.clone(),minutes:self.minutes,rng:self.rng,
            strike:None,family_notice:None,
            player,player_undressed:self.player_undressed,player_ground:None,player_detail_hidden:self.player_detail_hidden,
            residents:vec![guest],selected:0,hug:None,hands:None,sleep_partner:None,floor_partner:None,hand_link:Default::default(),
            social:Default::default(),import_notes:vec![],
        };
        trial.sync_dropped_clothes(atlas);
        trial
    }

    pub fn day(&self)->u32{(self.minutes/1440.) as u32+1}
    pub fn hour(&self)->f32{self.minutes.rem_euclid(1440.)/60.}
    pub fn clock(&self)->String{
        let m=self.minutes as u32;
        format!("{:02}:{:02}",m/60%24,m%60)
    }
    pub fn npc(&self)->Option<&Npc>{self.residents.get(self.selected)}
    pub fn npc_mut(&mut self)->Option<&mut Npc>{self.residents.get_mut(self.selected)}


    pub fn import(lib:&Library,atlas:&Atlas,source:&LegacyWorld)->Result<Self>{
        Self::import_with(lib,atlas,source,crate::legacy::ImportOptions::default())
    }
    pub fn import_with(lib:&Library,atlas:&Atlas,source:&LegacyWorld,options:crate::legacy::ImportOptions)->Result<Self>{
        let mut world=Self::new(lib,atlas)?;
        world.name=source.name.clone();
        world.import_notes.push(format!("旧档 {} · {} · 名单 {} 人",source.slot,source.date,source.roster.len()));
        if let Some(clock)=options.clock.and_then(|i|source.clocks.get(i)).copied().flatten(){
            world.minutes=clock.minutes();
        }
        let voices=lib.voice_catalog();
        world.import_notes.push(format!("起始：第 {} 天 {} · 需求与基础性格仍按新规则初始化",world.day(),world.clock()));
        if source.roster.len()>MAX_RESIDENTS {world.import_notes.push(format!("超出人数上限 {} 人",source.roster.len()-MAX_RESIDENTS));}
        world.player.name=source.player.clone();
        if atlas.maps.contains_key(&source.area){
            world.player.area=source.area;
            world.player.pos=atlas.entry(source.area,Some(source.position),0);
            world.player.yaw=source.yaw;
            if world.player.pos.distance(source.position)>0.1 {world.import_notes.push("玩家位置已校正".into());}
        }else{world.import_notes.push("原地图不可用，改用初始区域".into());}
        world.residents.clear();
        for (i,who) in source.roster.iter().enumerate().take(MAX_RESIDENTS){
            let Some((id,c))=lib.characters.iter().find(|(n,_)|n.eq_ignore_ascii_case(&who.id)) else{
                world.import_notes.push(format!("缺少角色：{}",who.id));continue
            };
            let old=crate::legacy::LegacyState::open(&c.archive.path.with_extension("js3csd")).ok()
                .filter(|s|atlas.maps.contains_key(&s.area));
            let area=old.as_ref().map_or(world.player.area,|s|s.area);
            let pos=atlas.entry(area,old.as_ref().map(|s|s.pos),i+1);
            let yaw=old.as_ref().map_or(0.,|s|s.yaw);
            let display=if who.display.trim().is_empty() || who.display.contains('�'){id.clone()}else{who.display.clone()};
            let mut npc=Npc::new(lib,id,Person::new(display.clone(),area,pos,yaw),i)?;
            let mut details=old.as_ref().map(|s|s.details.clone()).unwrap_or_default();
            crate::legacy::read_identity(&c.archive.path.with_extension("js3csi"),&mut details);
            let note=details.apply(&mut npc,options,atlas,&voices);
            npc.reset_desire();
            npc.origin=Some(details);
            let position=match old {None=>"位置回退",Some(o) if pos.distance(o.pos)>0.1=>"位置校正",_=>"位置恢复"};
            let slots=npc.outfits.iter().filter(|k|!k.is_empty()).count();
            let ready=npc.outfits.iter().filter(|k|lib.outfits.get(*k).is_some_and(has_outerwear)).count();
            let fallback=if ready==0{" · 使用后备套装"}else{""};
            world.import_notes.push(format!("{display} · 区域 {area} · {position} · 整套 {ready}/{slots}{fallback} · {note}"));
            world.residents.push(npc);
        }
        if options.relationships{crate::legacy::restore_bonds(&mut world);}
        if world.residents.is_empty() && !source.roster.is_empty(){return Err(error("存档中的角色包均不可用"))}
        Ok(world)
    }
    pub fn validate(&self,lib:&Library,atlas:&Atlas)->Result<()>{
        if self.version!=1 || self.residents.len()>MAX_RESIDENTS || self.selected>=self.residents.len().max(1)
            || !self.minutes.is_finite() || self.minutes<0. {return Err(error("存档版本或世界数据无效"))}
        self.validate_family()?;
        if self.floor_partner.is_some_and(|i|i>=self.residents.len()) {return Err(error("席地休息的住户编号无效"))}
        if self.player_ground.is_some_and(|p|!self.player_undressed || !p.valid(atlas)){
            return Err(error("主角落地衣物数据无效"))
        }
        if self.social.bonds.iter().any(|b|b.a>=b.b || b.b>=self.residents.len() || !b.friendship.is_finite()) {
            return Err(error("住户关系数据无效"))
        }
        for p in std::iter::once(&self.player).chain(self.residents.iter().map(|n|&n.who)){
            if !atlas.maps.contains_key(&p.area) || !p.pos.is_finite() || !p.yaw.is_finite() || p.pos.abs().max_element()>1e6{
                return Err(error(format!("{} 的地图或位置无效",p.name)))
            }
        }
        for n in &self.residents{
            if !n.desire.is_finite() || n.desire<0.{return Err(error("欲望数值无效"))}
            if !n.habits.schedule.valid(){return Err(error(format!("{} 的时段换装编号无效",n.who.name)))}
            if n.task.is_some_and(|(a,i)|atlas.maps.get(&a).is_none_or(|m|i>=m.anchors.len())) {return Err(error("住户任务指向无效设施"))}
            if !n.look.available(lib) || !n.wardrobe_valid(lib){
                return Err(error(format!("缺少 {} 的角色或服装资源",n.who.name)))
            }
            if !n.valid_drops(atlas){return Err(error(format!("{} 的落地衣物数据无效",n.who.name)))}
        }
        Ok(())
    }
    pub fn add(&mut self,lib:&Library,atlas:&Atlas,model:&str)->Result<usize>{
        if self.places_used()>=MAX_RESIDENTS{return Err(error("住户名额已满（包含预留的新生儿名额）"))}
        let i=self.residents.len();
        let pos=atlas.entry(self.player.area,None,i+1);
        let person=Person::new(lib.resident_name(model).into(),self.player.area,pos,yaw(self.player.pos-pos));
        let mut n=Npc::new(lib,model,person,i)?;
        n.who.family.id=self.next_resident_id();
        self.residents.push(n);
        self.selected=i;
        Ok(i)
    }
    pub fn remove(&mut self,index:usize){
        if !self.can_remove(index){return}
        self.strike=None;
        self.departing_parent(index);
        self.end_floor();
        self.hands=None;
        self.interrupt_pair();
        if index<self.residents.len(){
            self.sleep_partner=self.sleep_partner.filter(|&i|i!=index).map(|i|i-usize::from(i>index));
            self.residents.remove(index);self.social.remove(index);
        }
        self.selected=self.selected.min(self.residents.len().saturating_sub(1));
    }
    pub fn hug_range(r: &Rules) -> f32 { r.interaction_range.min(6.) }

    pub fn check_hug(&self, i: usize, atlas: &Atlas, rules: &Rules) -> std::result::Result<(), String> {
        let p = &self.player;
        let other = &self.residents.get(i).ok_or("请先选择一位住户")?.who;
        if !other.can_date_player(p){return Err("可以一起聊天、用餐或散步".into())}
        if other.area != p.area { return Err("不在同一区域，按 Q 呼唤她".into()); }
        if p.activity.fixed() { return Err("请先按 F 起身".into()); }
        if p.jump.is_some() || p.activity==Activity::Swim || other.activity==Activity::Swim{return Err("请先回到地面".into())}
        if other.activity.fixed() { return Err(format!("{}正在{}，请等她起身",other.name,other.activity.label())); }
        let distance = p.pos.distance(other.pos);
        let range = Self::hug_range(rules);
        if distance > range && !(self.hands == Some(i) && distance < 10.5) { return Err(format!("距离 {distance:.1}，靠近至 {range:.1} 以内或按 Q 呼唤她")); }
        if (p.pos.y - other.pos.y).abs() > 1. { return Err("请站在同一高度".into()); }
        if !atlas.maps.get(&p.area).is_some_and(|nav|nav.clear(p.pos,other.pos) && nav.walk_clear(p.pos,other.pos)) {
            return Err("中间有障碍，请绕到她身边".into());
        }
        Ok(())
    }

    pub fn hug_target(&self, atlas: &Atlas, rules: &Rules) -> Option<usize> {
        if let Some(i) = self.hands.filter(|&i| self.check_hug(i,atlas,rules).is_ok()) {
            return Some(i);
        }
        let p = &self.player;
        let range = Self::hug_range(rules);
        self.residents.iter().enumerate().filter_map(|(i, n)| {
            let distance = p.pos.distance(n.who.pos);
            (n.who.area == p.area && distance <= range && !p.activity.fixed() && !n.who.activity.fixed()
                && self.check_hug(i, atlas, rules).is_ok()).then_some((i, distance))
        }).min_by(|a,b| a.1.total_cmp(&b.1)).map(|(i,_)| i)
    }

    /// False means there is no eligible partner.
    pub fn toggle_hug(&mut self, atlas: &Atlas, rules: &Rules) -> bool {
        if let Some(h) = &mut self.hug {
            h.release();
            return true;
        }
        let Some(partner) = self.hug_target(atlas, rules) else { return false };
        self.begin_hug(partner, Embrace::Front);
        true
    }

    pub fn hug_selected(&mut self, atlas: &Atlas, rules: &Rules) -> std::result::Result<(), String> {
        self.check_hug(self.selected, atlas, rules)?;
        self.begin_hug(self.selected, Embrace::Front);
        Ok(())
    }

    pub fn approach(&self, atlas: &Atlas, rules: &Rules) -> Option<(usize, Approach)> {
        if let Some((i,kind))=self.contextual_partner(atlas,rules){return Some((i,Approach::Hug(kind)))}
        if let Some(inv) = &self.social.invite {
            if inv.action == Interact::Embrace && self.check_hug(inv.from,atlas,rules).is_ok() {
                return Some((inv.from, Approach::Accept));
            }
        }
        let i = self.hug_target(atlas, rules)?;
        Some((i, Approach::between(&self.player, &self.residents[i].who)))
    }

    pub fn start_embrace(&mut self, partner: usize, kind: Embrace, atlas: &Atlas, rules: &Rules)
        -> std::result::Result<(), String>
    {
        if self.hug.is_some() { return Err("请先松开当前拥抱".into()); }
        if !self.residents.get(partner).is_some_and(|n|n.who.can_date_player(&self.player)){
            return Err("这位住户可以进行日常互动".into())
        }
        if kind.bath(){return self.start_bath(partner,kind,atlas,rules);}
        if kind.resting() || kind.bed_pair() {
            return self.start_side_rest(partner,kind,atlas,rules);
        }
        if kind.seated() {
            self.seat_for_pair(partner,kind,atlas,rules)?;
            self.selected = partner;
            self.social.invite = None;
            self.hands = None;
            let paired = self.seated_partner(atlas)==Some(partner);
            self.hug = Some(Hug::new(partner, kind).with_seat(paired));
            return Ok(());
        }
        self.check_hug(partner, atlas, rules)?;
        self.begin_hug(partner, kind);
        Ok(())
    }

    fn begin_hug(&mut self, partner: usize, kind: Embrace) {
        let n = &mut self.residents[partner];
        let p = &mut self.player;
        if horizontal(n.who.pos - p.pos).length_squared() > 0.001 {
            p.face(n.who.pos, 1.);
        }
        p.activity = Activity::Idle;
        n.redirect();
        n.called = false;
        n.who.yaw = if kind == Embrace::Behind { p.yaw } else { p.yaw + std::f32::consts::PI };
        n.delay = 1.;
        self.selected = partner;
        self.social.invite=None;
        self.hands=None;
        self.hug = Some(Hug::new(partner, kind));
    }

    pub fn nearest(&self)->Option<(usize,f32)>{
        self.residents.iter().enumerate().filter(|(_,n)|n.who.area==self.player.area && !n.who.infant())
            .map(|(i,n)|(i,n.who.pos.distance(self.player.pos))).min_by(|(_,d),(_,e)|d.total_cmp(e))
    }
    pub fn change_map(&mut self,atlas:&Atlas,area:u32,entry:Option<(Vec3,f32)>,r:&Rules)->Result<()>{
        if !atlas.maps.contains_key(&area){return Err(error(format!("无法到达区域 {area}")))}
        self.strike=None;
        self.interrupt_pair();
        self.end_floor();
        self.hands=None;
        self.social.invite=None;
        let old_area=self.player.area;
        self.wake_or_stand(atlas);
        self.player.area=area;
        self.player.pos=atlas.entry(area,entry.map(|x|x.0),0);
        self.player.yaw=entry.map(|x|x.1).unwrap_or_else(||{
            let angle=if area==4{std::f32::consts::PI}else{yaw(atlas.entry(area,None,1)-self.player.pos)};
            atlas.maps[&area].open_heading(self.player.pos,angle)
        });
        let mut row:usize=0;
        for (i,n) in self.residents.iter_mut().enumerate(){
            if n.following{
                n.redirect();
                n.who.area=area;
                let lateral=if row%2==0{5.}else{-5.};
                let offset=forward(self.player.yaw+1.57)*lateral-forward(self.player.yaw)*(row/2) as f32*5.;
                n.who.pos=atlas.entry(area,Some(self.player.pos+offset),i+1);
                row+=1;
                n.who.yaw=self.player.yaw;
            }
        }
        self.sync_infants(atlas);
        if old_area!=area{self.outing_event(area,r);}
        Ok(())
    }
    fn environment_target(&self,nav:&Nav,r:&Rules)->Option<(usize,bool)>{
        let p=&self.player;
        let score=|a:&Anchor|{
            let d=a.pos-p.pos;
            d.length()-2.*horizontal(d).normalize_or_zero().dot(forward(p.yaw))
        };
        let normal=nav.anchors.iter().enumerate().filter(|(_,a)|{
            !matches!(a.kind,Kind::Free|Kind::Other|Kind::Bed|Kind::Chair) && !a.name.ends_with("_a")
            && (a.pos.y-p.pos.y).abs()<9. && a.pos.distance(p.pos)<r.interaction_range
            && (matches!(a.kind,Kind::Door(_)) || nav.clear(p.pos,a.pos))
        }).map(|(i,a)|(i,a,false))
            .chain(self.chair_target(nav,r).map(|(i,busy)|(i,&nav.anchors[i],busy)))
            .min_by(|(_,a,_),(_,b,_)|score(a).total_cmp(&score(b)));
        let bed=self.player_bed(nav,r);
        let Some((index,a,busy))=normal else{return bed};
        // Extended bedside reach must not steal F from an ordinary nearby
        // facility. Only compete when the original direct interaction applied.
        if let Some((j,_))=bed{
            let b=&nav.anchors[j];
            if (b.pos.y-p.pos.y).abs()<9. && b.pos.distance(p.pos)<r.interaction_range
                && score(b)<score(a) && nav.clear(p.pos,b.pos){return bed}
        }
        Some((index,busy))
    }
    pub fn nearby<'a>(&self,atlas:&'a Atlas,r:&Rules)->Option<&'a Anchor>{
        let nav=atlas.maps.get(&self.player.area)?;
        self.environment_target(nav,r).map(|(i,_)|&nav.anchors[i])
    }
    pub fn use_environment(&mut self,atlas:&Atlas,r:&Rules)->Result<Action>{
        if self.player.activity.fixed(){
            if matches!(self.player.activity,Activity::Wash|Activity::Soak){self.player.marks=Default::default();}
            self.end_floor();
            self.wake_or_stand(atlas);
            return Ok(Action::Stand)
        }
        let nav=&atlas.maps[&self.player.area];
        let Some((index,busy))=self.environment_target(nav,r) else{
            self.hug=None;self.hands=None;
            self.sit_on_floor(atlas)?;
            return Ok(Action::Seat);
        };
        let anchor=&nav.anchors[index];
        if anchor.kind==Kind::Bed{return self.occupy_bed(nav,index,busy)}
        if anchor.kind==Kind::Chair{return self.occupy_seat(anchor.pos,anchor.yaw,busy)}
        if !matches!(anchor.kind,Kind::Door(_)|Kind::Change) && Reservations::snapshot(self,atlas).busy(self.player.area,anchor.pos,None){
            return Err(error("设施正被使用或已有住户在路上"))
        }
        self.hug=None;self.hands=None;
        let (action,activity)=match anchor.kind{
            Kind::Door(id)=>{
                self.change_map(atlas,id,Some((anchor.other,anchor.arrival_yaw)),r)?;
                return Ok(Action::Door)
            }
            Kind::Bath if anchor.name.contains("yubune")=>(Action::Wash,Activity::Soak),
            Kind::Bath=>(Action::Wash,Activity::Wash),
            Kind::Change=>return Ok(Action::Wardrobe),
            Kind::Pray=>(Action::Pray,Activity::Pray),
            Kind::Toilet=>(Action::Toilet,Activity::Toilet),
            _=>return Ok(Action::None),
        };
        self.player.use_anchor(anchor,activity);
        Ok(action)
    }


    pub fn advance(&mut self,minutes:f32,r:&Rules){
        let start=self.minutes;
        self.minutes+=minutes;
        crate::intimacy::advance(self,r,minutes/60.);
        self.recover_stamina(minutes);
        for (i,n) in self.residents.iter_mut().enumerate(){
            if n.who.infant(){continue}
            if let Activity::Exhausted(phase)=n.who.activity{
                n.who.activity=phase.advance(minutes/r.game_minutes_per_second,n.who.stamina);
                if n.who.activity==Activity::Idle{n.delay=1.;}
            }
            n.needs.tick(start,self.minutes,n.who.activity,n.until,r,&n.habits);
            if matches!(n.who.activity,Activity::Wash|Activity::Soak) && start<n.until && n.until<=self.minutes{
                n.who.marks=Default::default();
            }
            if n.who.shared_seat{
                let duration=match (self.player.activity,n.who.activity){
                    (Activity::Eat,Activity::Eat)=>30.,
                    (Activity::Lean,Activity::Lean|Activity::SideLean)=>45.,
                    _=>0.,
                };
                if duration>0. && self.player.area==n.who.area{
                    let fraction=(self.minutes.min(n.until)-start).max(0.)/duration;
                    n.friendship+=r.shared_meal_friendship*fraction;
                    n.affection+=r.outing_affection*fraction;
                }else{n.who.shared_seat=false;}
            }
            if n.who.area==self.player.area && self.player.activity!=Activity::Rest && n.who.activity!=Activity::Rest{
                if n.who.pos.distance_squared(self.player.pos)<16.*16.{
                    n.jealousy-=minutes*0.5;
                    let walking=matches!(self.player.activity,Activity::Walk|Activity::Run);
                    if walking && (self.hands==Some(i) || n.following && matches!(n.who.activity,Activity::Walk|Activity::Run)){
                        n.friendship+=minutes*0.35;
                        n.affection+=minutes*if self.hands==Some(i){0.6}else{0.3};
                    }else if self.floor_partner==Some(i) && self.player.activity.on_floor() && n.who.activity.on_floor(){
                        n.affection+=(self.minutes.min(n.until)-start).max(0.)*0.5;
                    }
                }
            }else if self.player.activity!=Activity::Rest && n.who.activity!=Activity::Rest && self.minutes-n.last_chat>r.stale_minutes{
                n.affection-=minutes*0.07;
                n.friendship-=minutes*0.06;
            }
            n.settle(r);
            if self.player.activity!=Activity::Rest{
                if let Some(event)=n.progress(r){self.social.record(self.minutes,event);}
            }
        }
        self.advance_family(start);
    }
    pub fn until_morning(&self,r:&Rules)->f32{
        let delta=(r.wake_hour as f32*60.-self.minutes).rem_euclid(1440.);
        if delta<0.001{1440.}else{delta}
    }
    pub fn sleep(&mut self,atlas:&Atlas,r:&Rules){
        self.rest_for(self.until_morning(r),atlas,r);
    }
    pub fn tick(&mut self,atlas:&Atlas,r:&Rules,input:Input,dt:f32){
        self.tick_with_motion(atlas,r,input,dt,|_,_,delta|delta);
    }
    // The host may sweep against its physical world. Authored step heights,
    // reservations, doors and NPC separation still use the accepted path.
    pub fn tick_with_motion(&mut self,atlas:&Atlas,r:&Rules,input:Input,dt:f32,
        sweep:impl FnOnce(&Person,&Nav,Vec3)->Vec3){
        let input=if self.strike.is_some(){Input::default()}else{input};
        self.advance(dt*r.game_minutes_per_second,r);
        self.tick_strike(atlas,dt);
        self.update_floor(input.direction.length_squared()>0.01);
        self.tick_hug(input.direction.length_squared() > 0.01, dt, r);
        self.daily_events();
        if self.strike.is_none(){
            self.other_rooms(atlas,r);
            self.social_tick(&atlas.maps[&self.player.area], r);
        }
        let mut book=Reservations::snapshot(self,atlas);
        let nav=&atlas.maps[&self.player.area];
        if input.direction.length_squared()>0.01{
            if self.player.activity.fixed(){self.wake_or_stand(atlas);}
            let dir=input.direction.normalize();
            let speed=if self.player.activity==Activity::Swim{r.walk_speed}
                else if input.sprint{r.sprint_speed}else if input.walk{r.walk_speed}else{r.run_speed};
            let next=self.player_step(nav,sweep(&self.player,nav,dir*speed*dt));
            let p=&mut self.player;
            let blocked=p.jump.is_some() && !nav.body_clear(next,crate::life::PLAYER_RADIUS,STANDING_HEIGHT+p.air_height());
            p.activity=if blocked || next.distance_squared(p.pos)<=0.000001{Activity::Idle}
                else if input.walk{Activity::Walk}else{Activity::Run};
            p.face(p.pos+dir,dt);
            if !blocked{p.pos=next;}
        }else if matches!(self.player.activity,Activity::Run|Activity::Walk){self.player.activity=Activity::Idle}
        self.player.water_motion(nav);
        self.player.airborne(nav,dt);
        if self.player.activity==Activity::Swim{self.hands=None;}
        let p=&self.player;
        let mut follower=usize::from(self.hands.is_some());
        for (i,n) in self.residents.iter_mut().enumerate(){
            if n.who.infant() || self.strike.is_some_and(|s|s.target==i){continue}
            if self.hug.is_some_and(|h|h.partner==i) || self.social.invite.as_ref().is_some_and(|inv|inv.from==i) { continue; }
            let hand=self.hands==Some(i);
            if hand && (!n.following || n.who.area!=p.area || n.who.activity.fixed() || p.activity.fixed()
                || n.who.pos.distance(p.pos)>10.5 || !nav.clear(n.who.pos,p.pos)){self.hands=None;}
            if self.hands==Some(i){
                let target=self.hand_link.position(p,n.look.width,dt);
                let side=nav.travel(p.pos,horizontal(target-p.pos),1.5);
                if horizontal(side-target).length()<0.8 && (side.y-p.pos.y).abs()<=1.
                    && nav.swim_surface(side).is_none() && nav.clear(p.pos,side) && nav.clear(n.who.pos,side){
                    n.who.yaw=p.yaw;n.who.pos=side;n.who.activity=Activity::Hand;
                    continue
                }
                self.hands=None;
            }
            if n.who.activity==Activity::Hand{n.who.activity=Activity::Idle;}
            n.update(atlas,r,p,&mut self.rng,self.minutes,dt,i,&book,follower);
            n.who.water_motion(&atlas.maps[&n.who.area]);
            if n.following{follower+=1;}
            book.include(i,n,atlas);
        }
        self.separate_walkers(atlas,dt);
        self.sync_infants(atlas);
    }


    pub fn interact(&mut self,action:Interact,atlas:&Atlas,r:&Rules)->Result<String>{
        let i=self.selected;
        if self.npc().is_some_and(|n|n.who.infant()){return Err(error("宝宝正在接受照料，可在 F3 亲属列表中抱喂"))}
        if self.npc().is_some_and(|n|matches!(n.who.activity,Activity::Exhausted(_))){
            return Err(error("她正在恢复耐力，请等她站稳"))
        }
        if action == Interact::Embrace {
            self.start_embrace(i, Embrace::Offered, atlas, r)?;
            self.residents[i].last_chat = self.minutes;
            return Ok(format!("接受了{}的拥抱",self.residents[i].who.name));
        }
        let close=self.in_reach(atlas,r,i);
        let book=Reservations::snapshot(self,atlas);
        let p=&mut self.player;
        let n=self.residents.get_mut(i).ok_or_else(||error("请先添加一位住户"))?;
        if action==Interact::Call{
            if n.who.area!=p.area && atlas.next_door(n.who.area,p.area).is_none(){
                return Err(error("当前区域之间没有通路，可以通过地图去找她。"))
            }
            if n.called{return Ok(format!("{}正在赶来，无需连续呼唤。",n.who.name))}
            if n.following{return Ok(format!("{}已经在与你同行。",n.who.name))}
            if n.habits.avoid_men && n.friendship<r.mood_threshold*0.35{
                n.redirect();n.delay=5.;
                return Ok(format!("{}还有些怕生，先陪伴或聊天熟悉后再呼唤。",n.who.name))
            }
            self.hug=None;self.hands=None;self.social.invite=None;
            n.redirect();
            n.called=true;
            return Ok(format!("呼唤了{}，她会过来找你。",n.who.name))
        }
        if action==Interact::Goodbye || (action==Interact::Follow && n.following){
            self.hug=None;self.hands=None;self.social.invite=None;
            n.redirect();
            n.following=false;
            n.called=false;
            n.delay=6.;
            return Ok("一会儿见。".into())
        }
        if !close{return Err(error("请靠近到同层无遮挡的位置"))}
        if action==Interact::Follow && (!n.willing_to_walk() || p.activity.fixed() || n.who.activity.fixed()){
            return Err(error("现在不适合出门，请先起身或稍后再试"))
        }
        let now=self.minutes;
        let feeling=if n.temper==Temper::Active{1.18}else if n.temper==Temper::Reserved{0.84}else{1.};
        let gain=if now-n.last_chat>=5.{feeling}else{0.1};
        if matches!(action,Interact::Meal|Interact::Relax){
            let dining=action==Interact::Meal;
            if p.activity.fixed(){return Err(error("请先起身"))}
            let nav=&atlas.maps[&p.area];
            let (first,second) = if dining {
                crate::life::meal_pair(nav,p,&book,i).ok_or_else(||error("需要两张靠近的空餐椅。"))?
            } else {
                let mut chairs:Vec<_>=nav.anchors.iter().filter(|a|a.kind==Kind::Chair
                    && !book.busy(p.area,a.pos,Some(i)) && (a.pos.y-p.pos.y).abs()<8.).collect();
                chairs.sort_by(|a,b|a.pos.distance(p.pos).total_cmp(&b.pos.distance(p.pos)));
                let pair=chairs.iter().find_map(|&a| {
                    let b = crate::duet::companion_seat(nav, a)?;
                    (!book.busy(p.area,b.pos,Some(i)) && (b.pos.y-p.pos.y).abs()<8.).then_some((a,b))
                });
                if let Some(seats)=pair { seats } else {
                    let Some(&first)=chairs.iter().find(|a|!a.name.ends_with("_a")) else{return Err(error("这里没有合适的座位。"))};
                    let second=chairs.iter().copied().filter(|a|!a.name.ends_with("_s") && a.pos.distance(first.pos)>3. && a.pos.distance(first.pos)<28.)
                        .min_by(|a,b|a.pos.distance(first.pos).total_cmp(&b.pos.distance(first.pos)))
                        .ok_or_else(||error("还需要另一个座位。"))?;
                    (first,second)
                }
            };
            let exit=if dining{
                Some(n.meal_exit(nav,second.pos).ok_or_else(||error("餐椅前没有安全的站立空间"))?)
            }else{None};
            self.hug=None;self.hands=None;self.social.invite=None;
            n.redirect();
            n.called=false;
            n.following=false;
            if let Some(exit)=exit{
                n.eat_at(second,exit);
            }else{
                let paired=crate::duet::companion_seat(nav,first).is_some_and(|a|a.pos==second.pos);
                n.who.use_anchor(second,if paired{Activity::SideLean}else{Activity::Lean});
            }
            p.use_anchor(first,if dining{Activity::Eat}else{Activity::Lean});
            n.until=now+if dining{30.}else{45.};
            n.who.shared_seat=true;
            n.last_chat=now;
            n.settle(r);
            let m=if dining{"一起吃了顿饭"}else{"一起坐下聊了会儿天"};
            n.remember(format!("第 {} 天 · {m}",1+(now/1440.) as u32));
            self.social.record(now,format!("和{}{}",n.who.name,m));
            return Ok(m.into())
        }
        self.hug=None;self.hands=None;self.social.invite=None;
        n.redirect();
        n.called=false;
        if !p.activity.fixed(){p.face(n.who.pos,1.)}
        n.who.face(p.pos,1.);
        n.who.activity=Activity::Talk;
        n.delay=8.;
        n.react(action,r);
        let msg=match action{
            Interact::Follow=>{
                n.following=!n.following;
                n.delay=0.;
                if n.following{"好，一起走吧。"}else{"那我先去忙了。"}
            },
            Interact::Gift=>{
                n.friendship+=r.greeting_friendship*gain;
                n.affection+=r.outing_affection*gain;
                n.needs.hunger=(n.needs.hunger-12.).max(0.);
                "谢谢你，好久没吃到这种点心了。"
            },
            Interact::Greet=>{
                n.friendship+=r.greeting_friendship*gain;
                match crate::events::date((now/1440.) as u32+1){
                    [1,1]=>"新年快乐！今年也一起度过吧。",
                    [12,25]=>"圣诞快乐！",
                    _=>match (now/60.) as u32%24{
                    5..=10=>"早上好，今天想去哪里？",
                    11..=16=>"下午好，坐下来聊聊吧。",
                    _=>"晚上好，今天过得怎么样？"
                    }
                }
            },
            _=>{
                n.friendship+=r.greeting_friendship*gain;
                n.affection+=r.greeting_friendship*gain*0.5;
                if n.needs.hunger>70.{"肚子有点饿了，去客厅吃东西吧。"}
                else if n.needs.fatigue>70.{"有点困了，我想回房间休息一会儿。"}
                else if n.mood(r)==Mood::Jealous{"最近很少见到你，有点失落。"}
                else if n.mood(r)==Mood::Love{"和你在一起，就连普通的一天也值得记住。"}
                else if n.mood(r)==Mood::Friend{"老朋友，今天一起散步吗？"}
                else{match n.temper{Temper::Active=>"等会儿去海边走走吧。",Temper::Calm=>"今天很安静呢。",Temper::Reserved=>"你愿意陪我坐一会儿吗？",Temper::Independent=>"今天我想自己出去逛逛。"}}
            }
        };
        n.jealousy-=r.greeting_friendship*gain;
        n.settle(r);
        n.last_chat=now;
        n.remember(format!("第 {} 天 · {msg}",1+(now/1440.) as u32));
        for (other,x) in self.residents.iter_mut().enumerate(){
            if other!=i && x.who.area==p.area && x.affection>=r.mood_threshold{
                x.jealousy+=gain*if x.habits.jealous{28.}else{15.};
                x.settle(r);
            }
        }
        Ok(msg.into())
    }
}

pub(crate) fn random(seed:&mut u64,n:usize)->usize{
    *seed=seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    ((*seed>>32) as usize)%n.max(1)
}


impl Npc{
    fn plan(&mut self,atlas:&Atlas,seed:&mut u64,minutes:f32,r:&Rules,book:&Reservations,p:&Person){
        let hour=(minutes/60.) as u32%24;
        let asleep=self.sleep_window(hour);
        // An occupied or absent high-priority facility must not prevent
        // eating, bathing or sleeping at an available one indefinitely.
        let mut waiting=false;
        for (needed,kind) in [
            (self.needs.bladder>76.,Kind::Toilet),
            (self.needs.fatigue>80. || asleep,Kind::Bed),
            (self.needs.hygiene>(if self.habits.tidy{46.}else{72.}),Kind::Bath),
            (self.needs.hunger>65. || (r.social.meal_hours.contains(&hour) && self.needs.hunger>23.),Kind::Chair),
        ]{
            if !needed{continue}
            self.task=facility(atlas,book,self,kind,p);
            if self.task.is_some(){return}
            waiting=true;
        }
        if waiting{self.delay=5.+random(seed,6) as f32;self.who.activity=Activity::Idle;return}
        let mut area=self.who.area;
        if random(seed,if self.temper==Temper::Active || self.habits.athletic{3}else{6})==0{
            let opts=[self.home,4,0,9,15,16];let dest=opts[random(seed,opts.len())];
            if atlas.maps.contains_key(&dest) && atlas.next_door(area,dest).is_some(){area=dest;}
        }
        let nav=&atlas.maps[&area];
        let kind=if random(seed,4)==0{Kind::Chair}else if random(seed,3)==0{Kind::Pray}else{Kind::Free};
        for wanted in [kind,Kind::Free]{
            let list:Vec<_>=nav.anchors.iter().enumerate().filter(|(_,a)|a.kind==wanted && !a.name.ends_with("_s")
                && !book.busy(area,a.pos,None)).map(|(i,_)|i).collect();
            if !list.is_empty(){self.task=Some((area,list[random(seed,list.len())]));return}
        }
        self.delay=12.;
    }
    pub(crate) fn arrive(&mut self,nav:&Nav,index:usize,now:f32){
        let a=&nav.anchors[index];
        let eat=dining(a) && self.needs.hunger>20.;
        let (activity,minutes)=match a.kind{
            Kind::Bed=>{
                self.who.return_to=Some(bed::return_position(nav,index,self.who.pos,self.radius()));
                let wake=if self.habits.nocturnal{9.}else if self.habits.sleepy{8.}else{6.};
                let duration=if self.sleep_window((now/60.) as u32%24){(wake*60.-now).rem_euclid(1440.)}else{120.};
                (Activity::Rest,duration.max(1.))
            },
            Kind::Chair if eat=>(Activity::Eat,if self.habits.foodie{32.}else{24.}),
            Kind::Chair if matches!(self.who.area,52|107) || a.name.contains("piano")=>(Activity::Piano,24.),
            Kind::Chair if self.temper==Temper::Reserved=>(Activity::Read,30.),
            Kind::Chair if self.temper==Temper::Independent=>(Activity::Write,30.),
            Kind::Chair=>(Activity::Sit,35.),
            Kind::Pray=>(Activity::Pray,10.),
            Kind::Bath if a.name.contains("yubune")=>(Activity::Soak,25.),
            Kind::Bath=>(Activity::Wash,25.),
            Kind::Toilet=>(Activity::Toilet,10.),
            _=>(Activity::Idle,18.),
        };
        if eat{
            let Some(exit)=self.meal_exit(nav,a.pos) else{
                self.redirect();self.delay=3.;return
            };
            self.eat_at(a,exit);
        }else if a.kind==Kind::Free {
            // Free markers can be embedded in walls. Walk the last step
            // instead of snapping to a marker and undoing it on departure.
            let next=nav.travel(self.who.pos,horizontal(a.pos-self.who.pos),self.radius());
            if nav.body_clear(next,self.radius(),STANDING_HEIGHT){self.who.pos=next;}
            self.who.activity=Activity::Idle;
            self.who.yaw=a.yaw;
        }else{
            self.who.use_anchor(a,activity);
        }
        self.task=None;
        self.path.clear();
        self.stuck=0.;
        self.until=now+minutes;
    }
    pub fn rising_from_desk(&self)->bool{self.who.desk_rise>0.}
    fn begin_desk_rise(&mut self){
        if self.who.activity==Activity::Eat || self.who.activity.desk(){
            // Cover an interrupted entry as well as the exit: AX 430,
            // 432, 367 take 3.13 s, and AX 364, 366, 367 take 3.4 s.
            self.who.desk_rise=3.5;
        }
    }
    pub(crate) fn finish(&mut self,nav:&Nav){
        self.begin_desk_rise();
        if self.who.activity==Activity::Eat || self.who.activity.desk(){
            // Re-evaluate the footprint for older saves and changed widths.
            if let Some(feet)=self.meal_exit(nav,self.who.pos){self.who.return_to=Some(feet);}
        }
        self.who.wake(nav,self.radius());
        self.until=0.;
        self.delay=3.;
    }


    #[allow(clippy::too_many_arguments)]
    fn update(&mut self,atlas:&Atlas,r:&Rules,p:&Person,seed:&mut u64,now:f32,dt:f32,i:usize,book:&Reservations,follower:usize){
        if matches!(self.who.activity,Activity::Exhausted(_)){return}
        if matches!(self.who.activity,Activity::Trip|Activity::TripRecover){
            self.trip_seconds-=dt;
            if self.trip_seconds<=0.{
                if self.who.activity==Activity::Trip{
                    self.who.activity=Activity::TripRecover;self.trip_seconds=25./30.;
                }else{
                    self.who.activity=Activity::Idle;self.trip_seconds=0.;
                    self.trip_wait=45.+random(seed,45) as f32;
                }
            }
            return;
        }
        if self.until>0.{
            if self.who.activity==Activity::FloorLie && self.delay>0.{self.delay=(self.delay-dt).max(0.);}
            if now>=self.until{self.finish(&atlas.maps[&self.who.area])}
            return;
        }
        if self.who.desk_rise>0.{
            self.who.desk_rise=(self.who.desk_rise-dt).max(0.);
            self.delay=(self.delay-dt).max(0.);
            return
        }
        if self.delay>0.{
            self.delay-=dt;
            if (self.called || self.following) && self.who.area==p.area && self.who.pos.distance(p.pos)<18.{self.who.face(p.pos,dt)}
            return
        }
        if self.who.activity==Activity::Talk{self.who.activity=Activity::Idle;self.reaction=None;}
        let calling=self.following||self.called;
        if self.habits.clumsy && self.who.activity==Activity::Walk && !calling{
            self.trip_wait-=dt;
            if self.trip_wait<=0.{
                self.who.activity=Activity::Trip;self.trip_seconds=45./30.;
                return;
            }
        }
        let area=self.who.area;
        let nav=&atlas.maps[&area];
        if !calling && self.task.is_none(){self.plan(atlas,seed,now,r,book,p)}
        let (dest,index)=if calling{(p.area,0)}else if let Some(t)=self.task{t}else{return};
        let mut bed_route=false;
        let target=if dest!=area{
            let Some(door)=atlas.next_door(area,dest).and_then(|j|nav.anchors.get(j)) else{
                self.task=None;self.called=false;self.following=false;return
            };
            if door.pos.distance(self.who.pos)<6.5{
                if let Kind::Door(next)=door.kind{
                    self.who.area=next;
                    self.who.pos=atlas.entry(next,Some(door.other),i);
                    self.who.yaw=door.arrival_yaw;
                    self.who.activity=Activity::Idle;
                    self.path.clear();
                    self.delay=0.35;
                    return
                }
            }
            door.pos
        }else if calling{
            // A call should leave the resident close enough for a standing interaction.
            let reach=World::hug_range(r);
            let spacing=(self.radius()+crate::life::PLAYER_RADIUS).min(reach);
            // Keep a detour after stepping down; the aisle may still be
            // separated from the player by the corner of a table.
            bed_route=!nav.beds.is_empty() && (self.called || nav.on_mattress(p.pos) || nav.on_mattress(self.who.pos));
            let goal=if bed_route && self.called{
                self.path.back().copied().filter(|q|(spacing..=reach).contains(&q.distance(p.pos))
                    && (q.y-p.pos.y).abs()<=1. && nav.walk_clear_for(*q,p.pos,self.radius()))
                    .unwrap_or_else(||bed::meeting_point(nav,p.pos,self.who.pos,self.radius(),reach))
            }else{
                let offset=if self.called{forward(p.yaw)*(reach*0.75)}else{forward(p.yaw+1.57)*(if follower%2==0{5.2}else{-5.2})-forward(p.yaw)*(2.4+5.*(follower/2) as f32)};
                let side=nav.travel(p.pos,offset,self.radius());
                if bed_route && (side.y-p.pos.y).abs()>1.{
                    bed::meeting_point(nav,p.pos,self.who.pos,self.radius(),reach)
                }else{side}
            };
            let arrived=if self.called {
                let distance=self.who.pos.distance(p.pos);
                distance<=reach && (!bed_route || distance>=spacing-0.01) && (self.who.pos.y-p.pos.y).abs()<=1.
                    && nav.clear(self.who.pos,p.pos) && nav.walk_clear_for(self.who.pos,p.pos,self.radius())
            }else{self.who.pos.distance(goal)<2.4};
            if arrived{
                self.who.face(p.pos,if self.called{1.}else{dt});
                self.called=false;
                self.path.clear();
                self.stuck=0.;
                self.who.activity=Activity::Idle;
                if !self.following{self.until=now+15.*r.game_minutes_per_second;}
                return
            }
            goal
        }else{
            let Some(a)=nav.anchors.get(index) else{self.task=None;return};
            // Walk up to the same supported footprint used on departure,
            // not a marker partly inside the table's collision cylinder.
            let meal=if dining(a) && self.needs.hunger>20.{
                let Some(feet)=self.path.back().copied().or_else(||self.meal_exit(nav,a.pos)) else{
                    self.redirect();self.delay=3.;return
                };
                Some(feet)
            }else{None};
            let arrived=if let Some(feet)=meal{
                self.who.pos.distance(feet)<self.radius()+0.5 && nav.walk_clear_for(self.who.pos,feet,self.radius())
            }else{match a.kind{
                Kind::Bed=>bed::ready(nav,index,self.who.pos,self.radius(),3.5),
                Kind::Free=>self.who.pos.distance(a.pos)<self.radius()+0.5,
                _=>self.who.pos.distance(a.pos)<8. && nav.clear(self.who.pos,a.pos),
            }};
            if arrived{
                if book.busy(area,a.pos,Some(i)) || (a.kind==Kind::Bed && p.area==area
                    && p.pos.distance(a.pos)<crate::life::PLAYER_RADIUS+self.radius()){
                    self.task=None;self.path.clear();self.delay=3.;self.who.activity=Activity::Idle;return
                }
                self.arrive(nav,index,now);
                return
            }
            if a.kind==Kind::Bed{
                bed_route=true;
                self.path.back().copied().unwrap_or_else(||bed::approach(nav,index,self.who.pos,self.radius()))
            }else{meal.unwrap_or(a.pos)}
        };

        // A cached meeting point is reused above only while it remains
        // valid. Even a short change can put the old one across an edge.
        let replan=if bed_route && self.called{0.05}else{3.5};
        if self.path.back().is_none_or(|x|x.distance(target)>replan){
            self.path=if bed_route{bed::route(nav,self.who.pos,target,self.radius())}
                else{nav.route(self.who.pos,target).into()};
        }
        // Do not cut the corner of a bed detour just because the next
        // turn is close. A body-width obstruction can still lie between.
        let tolerance=if bed_route{0.05}else{2.4};
        while self.path.len()>1 && (self.who.pos.distance(self.path[0])<tolerance
            || nav.walk_clear_for(self.who.pos,self.path[1],self.radius())){
            self.path.pop_front();
        }
        let goal=self.path.front().copied().unwrap_or(target);
        let run=calling && self.who.activity!=Activity::Swim && self.who.pos.distance(target)>17.;
        let speed=if run{r.run_speed*1.22}else if self.habits.slow && !calling{r.resident_speed*0.78}
            else if self.habits.athletic{r.resident_speed*1.18}else{r.resident_speed};
        let step=horizontal(goal-self.who.pos).clamp_length_max(speed*dt);
        let next=nav.travel(self.who.pos,step,self.radius());
        if next.distance(self.who.pos)<speed*dt*0.15{
            self.stuck+=dt;
            if !bed_route && self.stuck>1.2 && self.stuck-dt<=1.2{
                self.path=nav.routes.path(self.who.pos,target).into();
                // Try a lateral sidestep before abandoning a blocked destination.
                let right=forward(self.who.yaw+std::f32::consts::FRAC_PI_2);
                for sign in [1.,-1.]{
                    let side=nav.travel(self.who.pos,right*sign*3.,self.radius());
                    if side.distance(self.who.pos)>2. && nav.clear(self.who.pos,side){self.path.push_front(side);break}
                }
            }
            if self.stuck>3.5{
                self.path.clear();
                self.task=None;
                self.stuck=0.;
                // Never teleport across walls, floors or rooms to complete an order.
                self.delay=if calling{0.6}else{2.};
                self.who.activity=Activity::Idle;
                return;
            }
        }else{self.stuck=0.;}
        self.who.face(goal,dt);
        self.who.pos=next;
        self.who.activity=if run{Activity::Run}else{Activity::Walk};
    }
}

