//! A reservation is derived from a person's live activity or destination. There
//! is no second ownership table to invalidate on load, interruption or removal.
use crate::{nav::{Kind,Anchor,Nav},world::*,Result,error};
use glam::Vec3;
use std::collections::{VecDeque,HashSet};
mod meals;
mod sleep;
mod bedside;
pub use bedside::Bedside;
pub(crate) mod movement;
pub(crate) mod bed;

pub(crate) const PLAYER_RADIUS:f32=2.05;

pub(crate) struct Reservations([Option<(u32,Vec3)>;MAX_RESIDENTS+1],usize);
impl Default for Reservations{
    fn default()->Self{Self([None;MAX_RESIDENTS+1],0)}
}
impl Reservations {
    pub fn snapshot(w:&World,atlas:&Atlas)->Self{
        Self::from_maps(w, |area| atlas.maps.get(&area))
    }
    pub(crate) fn local(w:&World,nav:&Nav)->Self{
        Self::from_maps(w, |area| (area==w.player.area).then_some(nav))
    }
    fn from_maps<'a>(w:&World,map:impl Fn(u32)->Option<&'a Nav>)->Self{
        let mut r=Self::default();
        if w.player.activity.fixed(){
            r.0[w.residents.len()]=Some((w.player.area,w.player.pos));
            r.1=w.residents.len()+1;
        }
        for (i,n) in w.residents.iter().enumerate(){r.include_from(i,n,&map);}
        r
    }
    pub fn include(&mut self,i:usize,n:&Npc,atlas:&Atlas){
        self.include_from(i,n,|area|atlas.maps.get(&area));
    }
    fn include_from<'a>(&mut self,i:usize,n:&Npc,map:impl FnOnce(u32)->Option<&'a Nav>){
        self.0[i]=None;
        if n.who.infant(){return}
        self.1=self.1.max(i+1);
        if n.who.activity.fixed() || n.rising_from_desk(){self.0[i]=Some((n.who.area,n.who.pos));}
        else if let Some((area,j))=n.task {
            if let Some(a)=map(area).and_then(|m|m.anchors.get(j)){
                if a.kind!=Kind::Free{self.0[i]=Some((area,a.pos));}
            }
        }
    }
    pub fn busy(&self,area:u32,pos:Vec3,except:Option<usize>)->bool{
        self.0[..self.1].iter().enumerate().any(|(i,slot)|Some(i)!=except && slot.is_some_and(|(id,p)|area==id && pos.distance_squared(p)<6.25))
    }
}

// Shortest number of doors first, then prefer nearby anchors. Keep searching
// when a room is occupied; a missing facility must not become a random chair.
pub(crate) fn facility(atlas:&Atlas,book:&Reservations,n:&Npc,kind:Kind,player:&Person)->Option<(u32,usize)>{
    let who=&n.who;
    let mut todo=VecDeque::from([who.area]);
    let mut seen=HashSet::from([who.area]);
    let mut fallback=None;
    while let Some(area)=todo.pop_front(){
        let Some(nav)=atlas.maps.get(&area) else{continue};
        let mut best=None;
        let mut score=f32::MAX;
        for (j,a) in nav.anchors.iter().enumerate(){
            if let Kind::Door(dest)=a.kind{
                if seen.insert(dest){todo.push_back(dest);}
                continue
            }
            if a.kind!=kind || a.name.ends_with("_s") || book.busy(area,a.pos,None){continue}
            if kind==Kind::Chair && !dining(a){continue}
            if kind==Kind::Bed && area==player.area && a.pos.distance(player.pos)<PLAYER_RADIUS+n.radius(){continue}
            let d=if area==who.area {who.pos.distance_squared(a.pos)}else{j as f32};
            if d<score && (kind!=Kind::Chair || n.meal_exit(nav,a.pos).is_some()){
                score=d;best=Some((area,j));
            }
        }
        if best.is_some(){
            if kind!=Kind::Bed || area==n.home{return best}
            if fallback.is_none(){fallback=best;}
        }
    }
    fallback
}
pub fn dining(a:&Anchor)->bool{a.kind==Kind::Chair && a.flags&0x0800_0000!=0}

/// Check the same physical seats when a resident offers a meal and when it
/// starts. A guest can use their own reservation, never another resident's.
pub(crate) fn meal_pair<'a>(nav:&'a Nav,p:&Person,book:&Reservations,guest:usize)->Option<(&'a Anchor,&'a Anchor)>{
    let seats=nav.anchors.iter().filter(|a|dining(a) && (p.pos.y-a.pos.y).abs()<8.
        && !book.busy(p.area,a.pos,Some(guest))).collect();
    let places=meals::plan(seats,p.pos,1,28.);
    match places.as_slice(){[host,other]=>Some((*host,*other)),_=>None}
}

impl Npc{
    pub(crate) fn radius(&self)->f32{
        if self.who.is_minor(){0.78+0.05*self.who.family.age as f32}else{crate::nav::WALK_RADIUS*self.look.width}
    }
    pub fn willing_to_walk(&self)->bool{
        self.needs.fatigue<75. && self.needs.hunger<65. && self.needs.bladder<70.
    }
    pub fn relationship(&self,r:&Rules)->&'static str{
        match self.mood(r){
            Mood::Jealous=>"介意被冷落",Mood::Love=>"亲密",Mood::Friend=>"好友",
            Mood::Neutral if self.friendship>=r.mood_threshold*0.35=>"熟悉",_=>"初识",
        }
    }
    pub(crate) fn progress(&mut self,r:&Rules)->Option<String>{
        let (bit,text)=if self.affection>=r.mood_threshold{(4,"开始期待每天相伴")}
            else if self.friendship>=r.mood_threshold{(2,"成为了好友")}
            else if self.friendship>=r.mood_threshold*0.35{(1,"渐渐熟悉起来了")}else{return None};
        if self.milestones&bit!=0{return None}
        self.milestones|=bit;
        let line=format!("和{}{}",self.who.name,text);
        self.remember(line.clone());Some(line)
    }
}
impl World{
    pub fn in_reach(&self,atlas:&Atlas,r:&Rules,i:usize)->bool{
        let Some(n)=self.residents.get(i) else{return false};
        let p=&self.player;
        !n.who.infant() && p.area==n.who.area && (p.pos.y-n.who.pos.y).abs()<6. && p.pos.distance(n.who.pos)<r.conversation_range
            && atlas.maps.get(&p.area).is_some_and(|a|a.clear(p.pos,n.who.pos))
    }
    pub fn group_walk(&mut self,atlas:&Atlas,r:&Rules)->Result<String>{
        if self.player.activity.fixed() || self.hug.is_some(){return Err(error("先结束当前动作"))}
        let mut invited=vec![];
        for (i,n) in self.residents.iter().enumerate(){
            if self.in_reach(atlas,r,i) && !n.following && !n.who.activity.fixed() && n.willing_to_walk(){invited.push(i);}
        }
        let count=invited.len();
        if count==0{return Err(error("附近没有可以加入的住户"))}
        self.social.invite=None;
        for i in invited{let n=&mut self.residents[i];n.redirect();n.called=false;n.following=true;n.remember("一起结伴散步".into());}
        let line=format!("{count} 位住户加入散步");self.social.record(self.minutes,line.clone());Ok(line)
    }
    pub fn dismiss(&mut self){
        self.hands=None;
        for n in &mut self.residents{if n.following{n.following=false;n.called=false;n.redirect();n.delay=4.;}}
    }
    pub fn toggle_hands(&mut self, atlas: &Atlas, r: &Rules) -> Result<String> {
        self.hold_hands(atlas, r, false)
    }

    pub fn hold_hands(&mut self, atlas: &Atlas, r: &Rules, other_leads: bool) -> Result<String> {
        if let Some(i) = self.hands.take() {
            if let Some(n) = self.residents.get_mut(i) { n.who.activity = Activity::Idle; }
            return Ok("松开手，继续同行".into());
        }
        let i = self.hug.map_or(self.selected, |h| h.partner);
        self.check_hug(i, atlas, r)?;
        if !self.residents[i].willing_to_walk() { return Err(error("现在需要先休息一下")); }
        if let Some(h) = &mut self.hug {
            if !h.steady() { return Err(error("请等当前动作结束再牵手")); }
            h.take_hand = Some(other_leads);
            h.release();
            return Ok("松开后牵手散步".into());
        }
        let line = self.link_hands(i, other_leads);
        // A seat leaves the player facing out. Rotating the partner around
        // that heading can put her on the bed or in the headboard. Turn the
        // pair into the free aisle instead, keeping her on her current side.
        let nav = &atlas.maps[&self.player.area];
        let p = &mut self.player;
        let n = &self.residents[i];
        let mut reach = self.hand_link;
        let end = reach.position(p, n.look.width, 1.);
        if !nav.walk_clear_for(p.pos, end, n.radius()) {
            let here = crate::nav::horizontal(n.who.pos - p.pos);
            let wanted = end - p.pos;
            let side = p.pos + here.normalize_or_zero() * wanted.length();
            if here.length_squared() > 0.01 && nav.walk_clear_for(p.pos, side, n.radius()) {
                p.yaw += crate::nav::yaw(here) - crate::nav::yaw(wanted);
            }
        }
        Ok(line)
    }

    pub(crate) fn link_hands(&mut self, i: usize, other_leads: bool) -> String {
        self.selected = i;
        let n = &mut self.residents[i];
        n.redirect();
        n.following = true;
        n.called = false;
        self.hands = Some(i);
        self.social.invite = None;
        self.hand_link = crate::duet::HandLink::new(n.who.pos - self.player.pos, other_leads);
        let line = if other_leads { format!("由{}牵着手散步", n.who.name) }
            else { format!("和{}牵手散步", n.who.name) };
        n.remember(line.clone());
        self.social.record(self.minutes, line.clone());
        line
    }
    pub fn nap(&mut self,atlas:&Atlas,r:&Rules){self.rest_for(60.,atlas,r);}

    pub(crate) fn rest_for(&mut self,minutes:f32,atlas:&Atlas,r:&Rules){
        let mut rest=Rest::begin(self,minutes,r);
        while !rest.step(self,atlas,usize::MAX){}
    }
}

/// Time-skip runs the same ticks for headless tests and for the UI. The UI
/// spends only a small budget per repaint and can stop at the current minute.
pub struct Rest{rules:Rules,dt:f32,total:usize,left:usize,end:f32}
impl Rest{
    pub fn begin(w:&mut World,minutes:f32,r:&Rules)->Self{
        w.strike=None;w.end_floor();w.hug=None;w.social.invite=None;w.dismiss();
        for n in &mut w.residents{if n.called{n.called=false;n.redirect();}}
        w.player.activity=Activity::Rest;
        if let Some(i)=w.sleep_partner{
            // The player's alarm, not the resident's usual wake hour,
            // ends this reservation. Keep it through the final tick.
            w.residents[i].until=w.minutes+minutes+1.;
        }
        let mut rules=r.clone();
        rules.game_minutes_per_second=rules.game_minutes_per_second.max(1.8);
        let total=(minutes*4.).ceil().clamp(1.,5760.) as usize;
        let dt=minutes/total as f32/rules.game_minutes_per_second;
        Self{rules,dt,total,left:total,end:w.minutes+minutes}
    }
    pub fn progress(&self)->f32{1.-self.left as f32/self.total as f32}
    pub fn step(&mut self,w:&mut World,atlas:&Atlas,budget:usize)->bool{
        for _ in 0..self.left.min(budget){w.tick(atlas,&self.rules,Input::default(),self.dt);self.left-=1;}
        if self.left>0{return false}
        let before=w.minutes;
        w.minutes=self.end;
        w.advance_family(before);
        w.sync_infants(atlas);
        if let Some(i)=w.sleep_partner.filter(|_|self.dt>0.){
            let n=&mut w.residents[i];
            if n.who.activity==Activity::Rest && n.who.area==w.player.area{
                n.affection=(n.affection+40.).min(self.rules.max_stat);
                let line=format!("和{}一同醒来",n.who.name);
                n.remember(line.clone());
                w.social.record(w.minutes,line);
            }
        }
        w.wake_or_stand(atlas);true
    }
}

impl Npc {
    pub(crate) fn sleep_window(&self,hour:u32)->bool{
        if self.habits.nocturnal{(2..9).contains(&hour)}
        else if self.habits.sleepy{!(8..22).contains(&hour)}
        else{!(6..23).contains(&hour)}
    }
}

impl World {
    /// Clip each short step to the tangent of a nearby person's footprint.
    /// Keep an already overlapping pair free to separate, never push the
    /// stationary person, and let map collision have the last word.
    pub(crate) fn player_step(&self,nav:&Nav,delta:Vec3)->Vec3{
        use crate::nav::horizontal;
        let mut feet=self.player.pos;
        let people=self.residents.iter().enumerate().filter(|(i,n)|{
            !n.who.infant() && n.who.area==self.player.area && self.hands!=Some(*i)
                && !self.hug.is_some_and(|h|h.partner==*i)
        }).map(|(_,n)|(&n.who,PLAYER_RADIUS+n.radius()));
        let length=delta.length();
        if !people.clone().any(|(p,r)| horizontal(feet-p.pos).length_squared()<(r+length)*(r+length)){
            return nav.travel(feet,delta,PLAYER_RADIUS)
        }
        let steps=(length.ceil() as usize).clamp(1,64);
        let stride=delta/steps as f32;
        for _ in 0..steps{
            let mut step=stride;
            for (p,radius) in people.clone(){
                if (feet.y-p.pos.y).abs()>1.5{continue}
                let offset=horizontal(feet-p.pos);
                if offset.dot(step)>=0.{continue}
                let distance=offset.length();
                let normal=offset/distance;
                let allowed=(radius-distance).min(0.);
                let inward=step.dot(normal);
                if inward<allowed{step+=normal*(allowed-inward);}
            }
            if step.length_squared()<1e-10{break}
            let next=nav.travel(feet,step,PLAYER_RADIUS);
            // A wall slide (or a second person) may have deflected us back
            // into an earlier contact. Never trade one overlap for another.
            if people.clone().any(|(p,radius)| (next.y-p.pos.y).abs()<=1.5
                && horizontal(next-p.pos).length_squared()+0.0001
                    < horizontal(feet-p.pos).length_squared().min(radius*radius)){break}
            feet=next;
        }
        feet
    }

    /// Only moving NPCs yield. Never move a seated actor, a held hand or the player.
    pub(crate) fn separate_walkers(&mut self,atlas:&Atlas,dt:f32){
        for i in 0..self.residents.len(){
            let n=&self.residents[i];
            if !matches!(n.who.activity,Activity::Walk|Activity::Run|Activity::Swim){continue}
            let area=n.who.area;
            let pos=n.who.pos;
            let mut push=Vec3::ZERO;
            for (j,other) in self.residents.iter().map(|n|&n.who).chain(std::iter::once(&self.player)).enumerate(){
                if j==i || other.infant() || area!=other.area || (pos.y-other.pos.y).abs()>1.5{continue}
                let offset=crate::nav::horizontal(pos-other.pos);
                let distance=offset.length();
                let spacing=n.radius()+self.residents.get(j).map_or(PLAYER_RADIUS,Npc::radius);
                if distance>=spacing{continue}
                let direction=if distance>0.001{offset/distance}else if i<j{Vec3::X}else{-Vec3::X};
                push+=direction*(spacing-distance);
            }
            if push.length_squared()>0.0001{
                self.residents[i].who.pos=atlas.maps[&area].travel(pos,push.clamp_length_max(6.*dt),n.radius());
            }
        }
    }

    /// Plan the entire table first. A failed request never clears the current tasks.
    pub fn group_meal(&mut self,atlas:&Atlas,r:&Rules)->Result<String>{
        if self.player.activity.fixed() || self.hug.is_some(){return Err(error("先结束当前动作"))}
        let area=self.player.area;
        let p=self.player.pos;
        let nav=&atlas.maps[&area];
        let book=Reservations::snapshot(self,atlas);
        let seats=nav.anchors.iter().filter(|a|dining(a) && (p.y-a.pos.y).abs()<8.
            && !book.busy(area,a.pos,None) && p.distance(a.pos)<32. && nav.clear(p,a.pos)).collect();
        let mut guests:Vec<_>=self.residents.iter().enumerate().filter(|(i,n)|self.in_reach(atlas,r,*i)
            && !n.who.activity.fixed() && n.needs.bladder<76. && n.needs.fatigue<90.)
            .map(|(i,n)|(i,n.who.pos.distance_squared(p))).collect();
        guests.sort_by(|a,b|a.1.total_cmp(&b.1));
        if guests.is_empty(){return Err(error("附近没有能一起用餐的住户"))}
        let places=meals::plan(seats,p,guests.len(),24.);
        let Some(&first)=places.first() else{return Err(error("请走近有空位的餐桌"))};
        if places.len()<2{return Err(error("还需要一张空餐椅"))}
        let waiting=guests.len().saturating_sub(places.len()-1);
        guests.truncate(places.len()-1);
        let mut exits=[Vec3::ZERO;MAX_RESIDENTS];
        for (k,&(i,_)) in guests.iter().enumerate(){
            exits[k]=self.residents[i].meal_exit(nav,places[k+1].pos)
                .ok_or_else(||error("餐椅前没有安全的站立空间"))?;
        }
        self.hands=None;self.social.invite=None;
        self.player.use_anchor(first,Activity::Eat);
        let meal=if guests.iter().any(|(i,_)|self.residents[*i].habits.cook){"家常菜"}else{"简餐"};
        let names=guests.iter().map(|(i,_)|self.residents[*i].who.name.as_str()).collect::<Vec<_>>().join("、");
        let line=format!("和{names}一起吃了{meal}");
        for (k,&(i,_)) in guests.iter().enumerate(){
            let n=&mut self.residents[i];
            n.redirect();n.following=false;n.called=false;
            n.eat_at(places[k+1],exits[k]);
            n.until=self.minutes+30.;
            n.who.shared_seat=true;
            n.last_chat=self.minutes;n.remember(line.clone());
            for &(j,_) in &guests[..k]{self.social.meet(i,j,r.social.friend_gain,r.max_stat);}
        }
        self.social.record(self.minutes,line.clone());
        Ok(if waiting==0{line}else{format!("{line}，另有 {waiting} 位未入座")})
    }
}
