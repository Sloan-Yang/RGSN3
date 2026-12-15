//! A removed piece belongs to its resident and wardrobe slot, not the current
//! selection. Only its world-space placement is additional save data.
use crate::{library::Library,nav::{Nav,forward,horizontal},profile::{PARTS,Style},
    world::{Appearance,Atlas,Npc,Person,World},Result};
use glam::{Vec3,Vec3Swizzles};
use serde::{Deserialize,Serialize};
use std::f32::consts::{FRAC_PI_2,TAU};

#[derive(Clone,Copy,Debug,PartialEq,Eq,PartialOrd,Ord)]
pub enum Garment{
    Resident(usize,u16),
    Player,
}

#[derive(Clone,Copy,Debug,PartialEq,Serialize,Deserialize)]
pub struct Placement{
    pub area:u32,
    pub pos:Vec3,
    pub yaw:f32,
}
impl Placement{
    pub(crate) fn valid(self,atlas:&Atlas)->bool{
        self.pos.is_finite() && self.pos.abs().max_element()<=1e6 && self.yaw.is_finite()
            && atlas.maps.get(&self.area).is_some_and(|nav|nav.floors.is_empty()
                || nav.floor(self.pos).is_some_and(|y|(y-self.pos.y).abs()<0.05))
    }
}

#[derive(Clone,Debug,PartialEq,Serialize,Deserialize)]
pub struct Dropped{
    pub slot:u16,
    pub area:u32,
    pub pos:Vec3,
    pub yaw:f32,
    pub(crate) preset:Option<usize>,
    source:String,
}

fn source(look:&Appearance,slot:u16)->&str{
    look.extras.get(&slot).unwrap_or(&look.outfit)
}

impl Dropped{
    fn placement(&self)->Placement{Placement{area:self.area,pos:self.pos,yaw:self.yaw}}
    fn matches(&self,look:&Appearance)->bool{
        !look.shows(self.slot) && self.source==source(look,self.slot)
    }
}

// One bit per preset (including the unsaved look), indexed by garment slot.
// Save validation and live reconciliation must agree on ownership and duplicates.
fn record_filter<'a>(active:Option<usize>,look:&'a Appearance,styles:&'a [Option<Style>],atlas:&'a Atlas)
    ->impl FnMut(&Dropped)->bool+'a
{
    let mut seen=[0u16;PARTS.len()];
    move |d|{
        if !d.pos.is_finite() || d.pos.abs().max_element()>1e6 || !d.yaw.is_finite() || !atlas.maps.contains_key(&d.area){return false}
        let Some(index)=PARTS.iter().position(|&(slot,_)|slot==d.slot) else{return false};
        if d.preset==active{
            if !d.matches(look){return false}
        }else{
            let Some(s)=d.preset.and_then(|i|styles.get(i)).and_then(Option::as_ref) else{return false};
            if s.shows(d.slot) || s.extras.get(&d.slot).unwrap_or(&s.base_outfit)!=&d.source{return false}
        }
        let bit=1u16<<d.preset.unwrap_or(styles.len());
        if seen[index]&bit!=0{return false}
        seen[index]|=bit;
        true
    }
}

impl Npc{
    /// A linked scene borrows the current outfit, not all eight presets.
    pub fn redress(&mut self){
        let active=self.current_outfit();
        self.dropped.retain(|d|d.preset!=active);
        let look=&mut self.look;
        if look.removed_parts.is_empty() && look.show_jacket && !look.inner_layer{return}
        if look.removed_parts.iter().any(|&slot|slot>=400){look.accessories=true;}
        look.removed_parts.clear();
        look.show_jacket=true;
        look.inner_layer=false;
        self.active_outfit=active;
        self.persist_outfit();
    }

    /// Inactive presets retain their places, but cannot be seen or picked up.
    pub fn ground_clothes(&self)->impl Iterator<Item=&Dropped>{
        let active=if self.dropped.is_empty(){None}else{self.current_outfit()};
        self.dropped.iter().filter(move |d|d.preset==active && d.matches(&self.look))
    }

    pub(crate) fn valid_drops(&self,atlas:&Atlas)->bool{
        let mut valid=record_filter(self.current_outfit(),&self.look,&self.styles,atlas);
        self.dropped.iter().all(|d|valid(d) && d.placement().valid(atlas))
    }
}

impl World{
    pub fn floor_items(&self)->impl Iterator<Item=(Garment,Placement)> + '_{
        self.residents.iter().enumerate().flat_map(|(i,n)|n.ground_clothes().map(move |d|{
            (Garment::Resident(i,d.slot),d.placement())
        })).chain(self.player_ground.map(|p|(Garment::Player,p))).filter(|(_,p)|p.area==self.player.area)
    }

    /// Reconcile after committing wardrobe edits. Existing items never move;
    /// only newly removed pieces need a floor query or a copy of the pack ID.
    pub fn sync_dropped_clothes(&mut self,atlas:&Atlas){
        for n in &mut self.residents{
            if n.dropped.is_empty(){continue}
            let active=n.current_outfit();
            n.dropped.retain(record_filter(active,&n.look,&n.styles,atlas));
        }
        if !self.player_undressed{self.player_ground=None;}
        else if self.player_ground.is_none(){
            let area=self.player.area;
            if let Some(nav)=atlas.maps.get(&area){
                let origin=floor_origin(nav,&self.player);
                let pos=self.drop_position(nav,origin,&self.player);
                self.player_ground=Some(Placement{area,pos,yaw:self.player.yaw});
            }
        }
        for i in 0..self.residents.len(){
            let n=&self.residents[i];
            if n.look.removed_parts.is_empty()
                || n.ground_clothes().filter(|d|n.look.removed_parts.contains(&d.slot)).count()==n.look.removed_parts.len(){continue}
            let area=n.who.area;
            let Some(nav)=atlas.maps.get(&area) else{continue};
            let preset=n.current_outfit();
            let origin=floor_origin(nav,&n.who);
            for &(slot,_) in PARTS{
                let n=&self.residents[i];
                if !n.look.removed_parts.contains(&slot) || n.dropped.iter().any(|d|d.preset==preset && d.slot==slot){continue}
                self.place_piece(i,slot,nav,origin);
            }
        }
    }

    fn place_piece(&mut self,i:usize,slot:u16,nav:&Nav,origin:Vec3){
        let n=&self.residents[i];
        let pos=self.drop_position(nav,origin,&n.who);
        let item=Dropped{slot,area:n.who.area,pos,yaw:crate::nav::yaw(pos-origin)+(slot%7) as f32*0.73,
            preset:n.current_outfit(),source:source(&n.look,slot).to_owned()};
        self.residents[i].dropped.push(item);
    }

    /// L and Shift+L remove only the pieces that were actually being worn.
    /// Keep the legacy layer flags separate so putting the outer layer back
    /// does not restore a piece the user had already removed independently.
    pub fn commit_pair_look(&mut self,i:usize,choice:crate::pair::Wardrobe,next:Appearance,lib:&Library,atlas:&Atlas){
        if let crate::pair::Wardrobe::Preset(slot)=choice{
            self.residents[i].accept_outfit(slot,next);
        }else{
            let n=&self.residents[i];
            let nav=&atlas.maps[&n.who.area];
            let mut origin=None;
            for &(slot,_) in PARTS{
                let n=&self.residents[i];
                let a=&n.look;
                if a.shows(slot) && !next.shows(slot) && a.piece(lib,slot).is_some(){
                    let p=*origin.get_or_insert_with(||floor_origin(nav,&n.who));
                    self.place_piece(i,slot,nav,p);
                }
            }
            let n=&mut self.residents[i];
            n.active_outfit=n.current_outfit();
            n.look=next;
            n.persist_outfit();
        }
        self.sync_dropped_clothes(atlas);
    }

    pub fn pick_up_clothing(&mut self,resident:usize,slot:u16,lib:&Library)->Result<bool>{
        let Some(n)=self.residents.get_mut(resident) else{return Ok(false)};
        if !n.ground_clothes().any(|d|d.slot==slot && d.area==self.player.area){return Ok(false)}
        let preset=n.current_outfit();
        if !n.set_part_removed(slot,false,lib)?{return Ok(false)}
        n.dropped.retain(|d|d.preset!=preset || d.slot!=slot);
        Ok(true)
    }

    fn drop_position(&self,nav:&Nav,origin:Vec3,who:&Person)->Vec3{
        let mut fallback=(0.,origin);
        // Alternate right and left, then fan out along successively larger rings.
        for (radius,steps) in [(4.8,6),(9.2,12),(13.6,18),(2.4,6)]{
            for step in 0..steps{
                let turn=((step+1)/2) as f32*if step%2==0{-1.}else{1.};
                let side=forward(who.yaw+FRAC_PI_2+turn*std::f32::consts::PI/steps as f32);
                for dir in [side,-side]{
                    let mut p=origin+dir*radius;
                    if !nav.floors.is_empty(){
                        let Some(y)=nav.floor(p) else{continue};
                        if (y-origin.y).abs()>1.{continue}
                        p.y=y;
                    }
                    let mut space=DIAMETER;
                    let mut avoid=|q:Vec3|{
                        if (p.y-q.y).abs()<3.{space=space.min(horizontal(p-q).length());}
                    };
                    if self.player.area==who.area{avoid(self.player.pos);}
                    if let Some(p)=self.player_ground.filter(|p|p.area==who.area){avoid(p.pos);}
                    for n in &self.residents{
                        if n.who.area==who.area{avoid(n.who.pos);}
                        for d in &n.dropped{if d.area==who.area{avoid(d.pos);}}
                    }
                    let score=space-radius*0.035;
                    if (space<DIAMETER && score<=fallback.0) || !reachable(nav,origin,p){continue}
                    if supported(nav,p){
                        if space>=DIAMETER{return p}
                        fallback=(score,p);
                    }else if score*0.4>fallback.0{
                        // In very small rooms keep the center on the nearest
                        // walkable surface even if the full footprint will not fit.
                        fallback=(score*0.4,p);
                    }
                }
            }
        }
        fallback.1
    }
}

const DIAMETER:f32=4.1;

fn floor_origin(nav:&Nav,who:&Person)->Vec3{
    let mut p=who.pos;
    if let Some(y)=nav.floor(p).filter(|y|(y-p.y).abs()<=3.){p.y=y;return p}
    if let Some(stand)=who.return_to{p=stand;}
    // A seat or imported position may be off the mesh or under an upper
    // storey. Prefer a nearby floor edge to projecting onto a distant level.
    let mut best=(f32::INFINITY,p);
    if let Some(y)=nav.floor(p){
        if (y-p.y).abs()<=3.{p.y=y;return p}
        best=((y-p.y).powi(2),Vec3::new(p.x,y,p.z));
    }
    let mut nearest=best;
    for t in &nav.floors{
        if t.height(t.0[0].xz()).is_none(){continue}
        for i in 0..3{
            let a=t.0[i];
            let edge=t.0[(i+1)%3]-a;
            let u=((p-a).dot(edge)/edge.length_squared().max(1e-6)).clamp(0.,1.);
            let q=a+u*edge;
            let dist=p.distance_squared(q);
            if dist<nearest.0{nearest=(dist,q);}
            if dist<best.0 && nav.clear(p,q){best=(dist,q);}
        }
    }
    // If even the nearest edge is obstructed, still use real ground in this
    // area. On anchor-only maps Nav treats the standing plane as walkable.
    if best.0.is_finite(){best.1}else{nearest.1}
}

fn reachable(nav:&Nav,from:Vec3,to:Vec3)->bool{
    let delta=to-from;
    if !nav.clear(from,to) || nav.walls.iter().any(|t|t.hit(from+Vec3::Y*0.4,delta).is_some()){return false}
    if nav.floors.is_empty(){return true}
    let steps=delta.length().ceil() as usize;
    (1..steps).all(|i|{
        let p=from+delta*(i as f32/steps as f32);
        nav.floor(p).is_some_and(|y|(y-p.y).abs()<=1.)
    })
}

fn supported(nav:&Nav,p:Vec3)->bool{
    let radius=DIAMETER*0.5;
    if nav.travel(p,Vec3::ZERO,radius).distance_squared(p)>0.001{return false}
    (0..8).all(|i|{
        let edge=forward(i as f32*TAU/8.)*radius;
        (nav.floors.is_empty() || nav.floor(p+edge).is_some_and(|y|(y-p.y).abs()<=0.35))
            && !nav.walls.iter().any(|t|t.hit(p+Vec3::Y*0.4,edge).is_some())
    })
}

#[cfg(test)]
mod tests{
    use super::*;
    use crate::{library::Character,nav::Triangle,pp::{Archive,Entry},profile::{Card,History}};

    fn floor(nav:&mut Nav,x0:f32,x1:f32,z0:f32,z1:f32,y:f32){
        let [a,b,c,d]=[(x0,z0),(x1,z0),(x1,z1),(x0,z1)].map(|(x,z)|Vec3::new(x,y,z));
        nav.floors.extend([Triangle([a,b,c]),Triangle([a,c,d])]);
    }
    fn fixture()->(World,Atlas,Library){
        let mut atlas=Atlas::default();
        for area in [4,5]{
            let mut nav=Nav::default();
            floor(&mut nav,-80.,80.,-80.,80.,0.);
            atlas.maps.insert(area,nav);
        }
        let archive=||Archive{path:Default::default(),entries:PARTS.iter().map(|(slot,_)|{
            let name=format!("demo_{slot:04}.xx");
            (name.clone(),Entry{name,size:1,offset:0})
        }).collect()};
        let mut lib=Library::default();
        lib.characters.insert("demo".into(),Character::new(archive(),vec!["base".into(),"base".into()]));
        for id in ["base","other"]{lib.outfits.insert(id.into(),archive());}
        let mut w=World::new(&lib,&atlas).unwrap();
        w.player.pos=Vec3::Z*25.;
        w.residents[0].who.pos=Vec3::ZERO;
        w.residents[0].who.yaw=0.;
        (w,atlas,lib)
    }
    fn only(n:&Npc)->&Dropped{
        let mut items=n.ground_clothes();
        let item=items.next().unwrap();
        assert!(items.next().is_none());
        item
    }

    #[test]
    fn pickup_is_per_piece_and_resident_even_after_deletion(){
        let (mut w,atlas,lib)=fixture();
        w.add(&lib,&atlas,"demo").unwrap();
        w.residents[1].who.pos=Vec3::ZERO;
        for n in &mut w.residents{
            for slot in [201,203]{n.set_part_removed(slot,true,&lib).unwrap();}
        }
        w.sync_dropped_clothes(&atlas);
        let places:Vec<_>=w.residents.iter().flat_map(Npc::ground_clothes).map(|d|d.pos).collect();
        assert_eq!(places.len(),4);
        for (i,&p) in places.iter().enumerate(){
            assert!(p.length()>=DIAMETER && places[..i].iter().all(|&q|p.distance(q)>=DIAMETER));
        }
        assert!(w.pick_up_clothing(0,201,&lib).unwrap());
        assert!(!w.pick_up_clothing(0,201,&lib).unwrap());
        assert!(w.residents[0].look.shows(201) && !w.residents[0].look.shows(203));
        assert_eq!(only(&w.residents[0]).pos,places[1]);
        assert!(!w.residents[1].look.shows(201));
        w.remove(0);
        w.sync_dropped_clothes(&atlas);
        assert!(!w.pick_up_clothing(1,201,&lib).unwrap());
        assert!(w.pick_up_clothing(0,203,&lib).unwrap());
        assert_eq!(only(&w.residents[0]).pos,places[2]);
    }

    #[test]
    fn player_outfit_persists_separately_and_does_not_follow_the_player(){
        let (mut w,atlas,lib)=fixture();
        w.player.pos=w.residents[0].who.pos;
        w.player_undressed=true;
        w.residents[0].set_part_removed(201,true,&lib).unwrap();
        w.sync_dropped_clothes(&atlas);
        let before=w.player_ground.unwrap();
        assert!(before.pos.distance(only(&w.residents[0]).pos)>=DIAMETER);
        let mut w:World=serde_json::from_slice(&serde_json::to_vec(&w).unwrap()).unwrap();
        w.validate(&lib,&atlas).unwrap();
        w.player.area=5;
        w.sync_dropped_clothes(&atlas);
        assert_eq!(w.player_ground,Some(before));
        assert!(w.floor_items().next().is_none());
        w.player.area=4;
        w.player_undressed=false;
        w.sync_dropped_clothes(&atlas);
        assert!(w.player_ground.is_none());
        assert_eq!(w.floor_items().map(|(item,_)|item).collect::<Vec<_>>(),[Garment::Resident(0,201)]);
    }

    #[test]
    fn duplicate_presets_survive_schedule_switches_and_reload(){
        let (mut w,atlas,lib)=fixture();
        w.residents[0].set_part_removed(201,true,&lib).unwrap();
        w.sync_dropped_clothes(&atlas);
        let first=only(&w.residents[0]).clone();
        w.residents[0].who.pos=Vec3::X*30.;
        w.residents[0].habits.schedule.morning=Some(2);
        w.apply_outfit_schedules(&lib);
        w.sync_dropped_clothes(&atlas);
        assert!(!w.pick_up_clothing(0,201,&lib).unwrap());
        w.residents[0].set_part_removed(201,true,&lib).unwrap();
        w.sync_dropped_clothes(&atlas);
        let second=only(&w.residents[0]).clone();
        assert!(first.pos.distance(second.pos)>20.);
        let mut w:World=serde_json::from_slice(&serde_json::to_vec(&w).unwrap()).unwrap();
        w.validate(&lib,&atlas).unwrap();
        w.residents[0].habits.schedule.morning=Some(1);
        w.apply_outfit_schedules(&lib);
        w.sync_dropped_clothes(&atlas);
        assert_eq!(only(&w.residents[0]),&first);
        assert!(w.pick_up_clothing(0,201,&lib).unwrap());
        w.residents[0].wear_outfit(1,&lib).unwrap();
        w.sync_dropped_clothes(&atlas);
        assert_eq!(only(&w.residents[0]),&second);
        assert!(!w.residents[0].look.shows(201));
        w.residents[0].wear_outfit(0,&lib).unwrap();
        assert!(w.residents[0].look.shows(201));
    }

    #[test]
    fn linked_exit_dresses_only_the_partner_and_current_preset(){
        use crate::duet::{Embrace,Hug,LinkedExit};
        let (mut w,atlas,lib)=fixture();
        w.add(&lib,&atlas,"demo").unwrap();
        w.player_undressed=true;
        for n in &mut w.residents{n.set_part_removed(201,true,&lib).unwrap();}
        w.sync_dropped_clothes(&atlas);
        let inactive=only(&w.residents[0]).clone();
        let other=only(&w.residents[1]).clone();
        let n=&mut w.residents[0];
        n.wear_outfit(1,&lib).unwrap();
        for slot in [201,202,203,302]{n.set_part_removed(slot,true,&lib).unwrap();}
        n.look.inner_layer=true;
        n.look.show_jacket=false;
        n.look.accessories=false;
        w.sync_dropped_clothes(&atlas);
        let player=w.player_ground;
        w.selected=1;
        w.hug=Some(Hug::new(0,Embrace::Front));
        w.finish_linked(LinkedExit::StandBoth);
        w.sync_dropped_clothes(&atlas);
        assert_eq!(only(&w.residents[1]),&other);
        assert!(w.player_undressed && w.player_ground==player);
        let n=&mut w.residents[0];
        assert!(n.ground_clothes().next().is_none() && !n.look.accessories);
        assert!(n.look.removed_parts.is_empty() && n.look.shows(202) && n.look.shows(203));
        n.wear_outfit(0,&lib).unwrap();
        assert_eq!(only(n),&inactive);
        n.wear_outfit(1,&lib).unwrap();
        assert!(n.look.removed_parts.is_empty() && n.look.shows(201));
    }

    #[test]
    fn pickup_stays_in_original_area_after_owner_leaves(){
        let (mut w,atlas,lib)=fixture();
        w.residents[0].set_part_removed(302,true,&lib).unwrap();
        w.sync_dropped_clothes(&atlas);
        let before=only(&w.residents[0]).clone();
        w.residents[0].who.pos=Vec3::Z*15.;
        w.residents[0].who.yaw=1.;
        w.residents[0].who.area=5;
        w.player.area=5;
        w.sync_dropped_clothes(&atlas);
        assert_eq!(only(&w.residents[0]),&before);
        assert!(!w.pick_up_clothing(0,302,&lib).unwrap());
        w.player.area=4;
        assert!(w.pick_up_clothing(0,302,&lib).unwrap());
        assert!(w.residents[0].look.shows(302));
    }

    #[test]
    fn editor_restore_and_replacement_discard_stale_drops(){
        let (mut w,atlas,lib)=fixture();
        let mut history=History::default();
        history.record(&w.residents[0]);
        w.residents[0].set_part_removed(201,true,&lib).unwrap();
        history.record(&w.residents[0]);
        w.sync_dropped_clothes(&atlas);
        history.undo(&mut w.residents[0]);
        assert!(!w.pick_up_clothing(0,201,&lib).unwrap());
        w.sync_dropped_clothes(&atlas);
        assert!(w.residents[0].dropped.is_empty());
        history.redo(&mut w.residents[0]);
        w.sync_dropped_clothes(&atlas);
        let n=&mut w.residents[0];
        n.look.extras.insert(201,"other".into());
        assert!(!w.pick_up_clothing(0,201,&lib).unwrap());
        let n=&mut w.residents[0];
        n.set_part_removed(201,false,&lib).unwrap();
        n.who.pos=Vec3::Z*30.;
        n.set_part_removed(201,true,&lib).unwrap();
        w.sync_dropped_clothes(&atlas);
        let item=only(&w.residents[0]);
        assert_eq!(item.source,"other");
        assert!(item.pos.z>20.);
        assert!(w.pick_up_clothing(0,201,&lib).unwrap());
        assert_eq!(w.residents[0].look.extras[&201],"other");
    }

    #[test]
    fn old_saves_and_cards_get_local_placements_only_once(){
        let (mut w,atlas,lib)=fixture();
        w.residents[0].set_part_removed(203,true,&lib).unwrap();
        let old=serde_json::to_value(&w).unwrap();
        assert!(old["residents"][0].get("dropped").is_none());
        let mut w:World=serde_json::from_value(old).unwrap();
        w.validate(&lib,&atlas).unwrap();
        w.sync_dropped_clothes(&atlas);
        let old_pos=only(&w.residents[0]).pos;
        let card=Card::from_npc(&w.residents[0]);
        assert!(serde_json::to_value(&card).unwrap().get("dropped").is_none());
        w.residents[0].who.pos=Vec3::X*30.;
        card.apply(&mut w.residents[0],&lib).unwrap();
        assert!(!w.pick_up_clothing(0,203,&lib).unwrap());
        w.sync_dropped_clothes(&atlas);
        w.sync_dropped_clothes(&atlas);
        assert!(only(&w.residents[0]).pos.distance(old_pos)>20.);
    }

    #[test]
    fn invalid_records_and_missing_resources_cannot_restore_a_piece(){
        let (mut w,atlas,mut lib)=fixture();
        w.residents[0].set_part_removed(201,true,&lib).unwrap();
        w.sync_dropped_clothes(&atlas);
        let original=only(&w.residents[0]).clone();
        for bad in [
            Dropped{area:99,..original.clone()},Dropped{preset:Some(999),..original.clone()},
            Dropped{source:"other".into(),..original.clone()},Dropped{pos:Vec3::Y*9.,..original.clone()},
            Dropped{yaw:f32::NAN,..original.clone()},Dropped{slot:999,..original.clone()},
        ]{
            w.residents[0].dropped[0]=bad;
            assert!(w.validate(&lib,&atlas).is_err());
        }
        w.residents[0].dropped=vec![original.clone(),original.clone()];
        assert!(w.validate(&lib,&atlas).is_err());
        w.sync_dropped_clothes(&atlas);
        assert_eq!(only(&w.residents[0]),&original);
        lib.outfits.remove("base");
        assert!(w.pick_up_clothing(0,201,&lib).is_err());
        assert_eq!(only(&w.residents[0]),&original);
        assert!(!w.pick_up_clothing(0,999,&lib).unwrap());
    }

    #[test]
    fn walls_steps_and_occupied_floor_constrain_placement(){
        let (mut w,mut atlas,lib)=fixture();
        let nav=atlas.maps.get_mut(&4).unwrap();
        nav.floors.clear();
        floor(nav,-3.,30.,-30.,30.,0.);
        floor(nav,-30.,-3.,-30.,30.,6.);
        let [a,b,c,d]=[(-1.,-30.),(-1.,30.),(10.,30.),(10.,-30.)].map(|(y,z)|Vec3::new(3.,y,z));
        nav.walls.extend([Triangle([a,b,c]),Triangle([a,c,d])]);
        w.player.pos=Vec3::Z*4.8;
        w.residents[0].set_part_removed(203,true,&lib).unwrap();
        w.sync_dropped_clothes(&atlas);
        let p=only(&w.residents[0]).pos;
        assert!(p.x.abs()<1. && p.z < -4. && p.y==0.);
        w.validate(&lib,&atlas).unwrap();
    }

    #[test]
    fn missing_floor_under_owner_and_cramped_room_use_local_floor(){
        for extent in [1.,20.]{
            let (mut w,mut atlas,lib)=fixture();
            let nav=atlas.maps.get_mut(&4).unwrap();
            nav.floors.clear();
            floor(nav,2.,2.+extent,-extent,extent,0.5);
            if extent>1.{floor(nav,-10.,1.,-10.,10.,12.);}
            w.residents[0].set_part_removed(201,true,&lib).unwrap();
            w.sync_dropped_clothes(&atlas);
            let d=only(&w.residents[0]);
            assert_eq!(d.area,4);
            assert_eq!(atlas.maps[&4].floor(d.pos),Some(d.pos.y));
            if extent>1.{assert!(d.pos.x>=4.05);}
            w.validate(&lib,&atlas).unwrap();
        }
    }
}
