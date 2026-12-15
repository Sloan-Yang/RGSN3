//! Play-mode interaction resolution. Checks are shared between the HUD,
//! pointer input and the trigger regression tests; no clip IDs are input here.
use crate::{duet::{companion_seat,Embrace},life::Reservations,nav::{forward,Anchor,Kind},world::{Activity,Atlas,Rules,World}};

impl World {
    /// In a fixed pose a second click can mean a change of posture rather
    /// than using the next piece of furniture.
    pub fn lean_at_seat(&mut self)->bool{
        if self.hug.is_none() && self.player.activity==Activity::Sit{
            self.player.activity=Activity::Lean;true
        }else{false}
    }

    fn free_next_seat<'a>(&self,atlas:&'a Atlas,i:usize)->Option<&'a Anchor>{
        let p=&self.player;
        let nav=atlas.maps.get(&p.area)?;
        let base=nav.anchors.iter().find(|a|a.kind==Kind::Chair && a.pos.distance(p.pos)<0.1)?;
        let seat=companion_seat(nav,base)?;
        (!Reservations::snapshot(self,atlas).busy(p.area,seat.pos,Some(i))).then_some(seat)
    }

    pub fn contextual_partner(&self,atlas:&Atlas,r:&Rules)->Option<(usize,Embrace)>{
        if self.hug.is_some() || self.hands.is_some(){return None}
        if let Some(i)=self.seated_partner(atlas){return Some((i,Embrace::Seated))}
        // A busy selected resident must not hide an eligible neighbour.
        let p=&self.player;
        if p.activity.fixed() && !matches!(p.activity,Activity::Sit|Activity::Lean|Activity::Soak|Activity::Rest){return None}
        self.residents.iter().enumerate().filter_map(|(i,n)|{
            if !n.who.can_date_player(p) || !p.activity.fixed() && !n.who.activity.fixed(){return None}
            if !self.in_reach(atlas,r,i){return None}
            self.context_for(i,atlas,r)
        }).min_by_key(|&(i,_)|(i!=self.selected,(p.pos.distance(self.residents[i].who.pos)*100.) as u32))
    }

    fn context_for(&self,i:usize,atlas:&Atlas,r:&Rules)->Option<(usize,Embrace)>{
        let p=&self.player;
        let n=&self.residents[i];
        let nav=atlas.maps.get(&p.area)?;
        let bath=nav.anchors.iter().any(|a|a.kind==Kind::Bath);
        if n.who.activity.fixed(){
            if !p.activity.fixed() && self.vacant_player_seat(i,atlas).is_some(){return Some((i,Embrace::Seated))}
            return None
        }
        match p.activity{
            Activity::Sit if bath=>Some((i,if (n.who.pos-p.pos).dot(forward(p.yaw))<0.{Embrace::WashBack}else{Embrace::WashFront})),
            Activity::Soak if bath && nav.anchors.iter().any(|a|a.kind==Kind::Bath && a.name.contains("yubune") && a.pos.distance(p.pos)<0.1)=>Some((i,Embrace::TogetherSoak)),
            Activity::Sit|Activity::Lean=>{
                let kind=if self.free_next_seat(atlas,i).is_some(){Embrace::Seated}
                    else if p.activity==Activity::Lean{Embrace::FacingSeatAlt}else{Embrace::FacingSeat};
                Some((i,kind))
            }
            Activity::Rest=>[Embrace::BedFront,Embrace::BedReply].into_iter()
                .find(|&k|self.rest_seat(i,k,atlas,r).is_ok()).map(|k|(i,k)),
            _=>None,
        }
    }

    fn vacant_player_seat<'a>(&self,i:usize,atlas:&'a Atlas)->Option<&'a Anchor>{
        let n=&self.residents.get(i)?.who;
        if !matches!(n.activity,Activity::Sit|Activity::Lean|Activity::SideLean){return None}
        let nav=atlas.maps.get(&n.area)?;
        let book=Reservations::snapshot(self,atlas);
        nav.anchors.iter().find(|a|companion_seat(nav,a).is_some_and(|b|b.pos.distance(n.pos)<0.1)
            && !book.busy(n.area,a.pos,None) && nav.clear(self.player.pos,a.pos))
    }

    pub(crate) fn seat_for_pair(&mut self,i:usize,kind:Embrace,atlas:&Atlas,r:&Rules)->Result<(),String>{
        if self.seated_partner(atlas)==Some(i){return Ok(())}
        if !self.in_reach(atlas,r,i){return Err("请先靠近同层、无遮挡的住户".into())}
        if !self.player.activity.fixed(){
            let seat=self.vacant_player_seat(i,atlas).ok_or("请先坐在相邻的双人座上")?;
            self.player.use_anchor(seat,Activity::Sit);
            return Ok(())
        }
        let p=&self.player;
        if !matches!(p.activity,Activity::Sit|Activity::Lean) || self.residents[i].who.activity.fixed(){return Err("需要空闲住户与可用座位".into())}
        let nav=&atlas.maps[&p.area];
        let base=nav.anchors.iter().find(|a|a.kind==Kind::Chair && a.pos.distance(p.pos)<0.1).ok_or("当前位置没有座位标记")?;
        let next=self.free_next_seat(atlas,i);
        if kind==Embrace::Seated && next.is_none(){return Err("旁边没有可用的配对座位".into())}
        let front=p.pos+forward(base.yaw)*5.;
        if kind.facing_seat() && (!nav.clear(p.pos,front) || Reservations::snapshot(self,atlas).busy(p.area,front,Some(i))){
            return Err("座位前方空间不足，请换一张椅子".into())
        }
        let n=&mut self.residents[i];
        n.redirect();n.called=false;n.following=false;
        if kind==Embrace::Seated{
            n.who.use_anchor(next.unwrap(),Activity::SideLean);
            n.until=self.minutes+45.;
        }
        Ok(())
    }
}

/// A held click fires only once. A camera drag must never become an action,
/// and releasing after a hold must not advance a second time.
#[derive(Default)]
pub struct HoldGesture{origin:Option<[f32;2]>,elapsed:f32,consumed:bool}
#[derive(Debug,Eq,PartialEq)]
pub enum Click{Tap,Hold}
impl HoldGesture{
    pub fn begin(&mut self,pos:[f32;2]){*self=Self{origin:Some(pos),..Self::default()};}
    pub fn cancel(&mut self){*self=Self::default();}
    pub fn poll(&mut self,pos:[f32;2],released:bool,dt:f32)->Option<Click>{
        let origin=self.origin?;
        if (origin[0]-pos[0]).hypot(origin[1]-pos[1])>6.{self.consumed=true;}
        self.elapsed+=dt;
        let event=if self.consumed{None}else if self.elapsed>=0.4{self.consumed=true;Some(Click::Hold)}
            else if released{Some(Click::Tap)}else{None};
        if released{self.cancel();}
        event
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn holds_clicks_and_drags_are_mutually_exclusive(){
        let mut g=HoldGesture::default();let p=[10.,10.];
        g.begin(p);assert_eq!(g.poll(p,true,0.1),Some(Click::Tap));
        g.begin(p);assert_eq!(g.poll(p,false,0.41),Some(Click::Hold));
        assert_eq!(g.poll(p,false,1.),None);assert_eq!(g.poll(p,true,0.),None);
        g.begin(p);assert_eq!(g.poll([19.,10.],false,0.5),None);assert_eq!(g.poll(p,true,0.1),None);
    }
}
