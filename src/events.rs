//! Persistent daily events. Activity clips are selected by the animation layer.
use crate::{error,life::Reservations,nav::Kind,world::{Activity,Atlas,Npc,Rules,World},Result};
use serde::{Deserialize,Serialize};
use std::collections::BTreeSet;

#[derive(Clone,Debug,Default,Serialize,Deserialize)]
#[serde(default)]
pub struct Daybook {
    day:u32,
    seen:BTreeSet<String>,
    pub reminders:Vec<String>,
}

pub const MONTHS:[u8;12]=[31,29,31,30,31,30,31,31,30,31,30,31];
// Fixed 366-day game calendar, not the PC clock. Day one is the first of June.
pub fn date(day:u32)->[u8;2]{
    let mut d=(day.saturating_sub(1)%366+152)%366;
    for (i,&length) in MONTHS.iter().enumerate(){
        if d<length as u32{return [i as u8+1,d as u8+1]}
        d-=length as u32;
    }
    unreachable!()
}
pub fn valid_date([month,day]:[u8;2])->bool{
    (1..=12).contains(&month) && day>0 && day<=MONTHS[month as usize-1]
}
impl Daybook{
    fn refresh(&mut self,day:u32){
        if self.day!=day{self.day=day;self.seen.clear();self.reminders.clear();}
    }
    fn once(&mut self,day:u32,key:String)->bool{
        self.refresh(day);self.seen.insert(key)
    }
}

impl Npc{
    pub fn is_birthday(&self,day:u32)->bool{self.habits.birthday==date(day)}
    // Use game time for long activities, not render frames, so reloading a
    // sleeping world restores the same side instead of restarting an event.
    pub fn daily_clip(&self,minutes:f32,index:usize)->usize{
        let left=(self.until-minutes).max(0.);
        match self.who.activity{
            Activity::Talk if self.delay>1.=>self.reaction.map_or(1,|r|r.clip()),
            Activity::Walk if self.needs.fatigue>=85.=>301,
            Activity::Walk if self.habits.slow=>302,
            Activity::Walk if self.needs.fatigue>=65.=>304,
            Activity::Walk if self.habits.athletic=>303,
            Activity::Run if self.needs.hunger>=70.=>307,
            Activity::Rest if left>8.=>[333,335,333,338,333,341][((left/24.) as usize+index)%6],
            Activity::Eat if self.habits.cook=>436,
            Activity::Eat=>[431,441,446,436][((self.until/1440.) as usize+index)%4],
            Activity::Read if (4.0..10.0).contains(&left)=>361,
            _=>self.who.activity.clip(false),
        }
    }
}

impl World{
    pub(crate) fn daily_events(&mut self){
        let day=self.day();self.social.calendar.refresh(day);
        if self.hour()<7. || self.social.calendar.seen.contains("morning"){return}
        self.social.calendar.seen.insert("morning".into());
        let holiday=match date(day){[1,1]=>Some("今天是新年"),[12,25]=>Some("今天是圣诞节"),_=>None};
        let mut notes=Vec::new();
        if let Some(s)=holiday{notes.push(s.to_owned());}
        for n in &self.residents{if n.is_birthday(day){notes.push(format!("今天是{}的生日",n.who.name));}}
        for line in notes{self.social.record(self.minutes,line.clone());self.social.calendar.reminders.push(line);}
    }
    pub fn celebrate(&mut self,atlas:&Atlas,r:&Rules)->Result<String>{
        let day=self.day();let i=self.selected;
        let n=self.residents.get(i).ok_or_else(||error("请选择住户"))?;
        if !n.is_birthday(day){return Err(error("今天不是这位住户的生日"))}
        if self.hug.is_some() || n.who.activity==Activity::Rest || !self.in_reach(atlas,r,i){return Err(error("请等对方醒来，走近后再祝福"))}
        let key=format!("birthday:{}:{}",n.look.model,n.who.name);
        if !self.social.calendar.once(day,key){return Err(error("今天已经送过祝福了"))}
        let n=&mut self.residents[i];
        if !n.who.activity.fixed() && self.hands!=Some(i){
            n.redirect();n.called=false;n.who.face(self.player.pos,1.);
            n.who.activity=Activity::Talk;n.delay=5.;n.reaction=Some(crate::posture::Reaction::Glad);
        }
        let line=format!("给{}送上了生日祝福",n.who.name);
        n.friendship=(n.friendship+r.greeting_friendship).min(r.max_stat);
        n.affection=(n.affection+r.outing_affection).min(r.max_stat);
        n.last_chat=self.minutes;n.remember(line.clone());self.social.record(self.minutes,line.clone());
        self.social.invite=None;Ok(line)
    }
    pub(crate) fn outing_event(&mut self,area:u32,r:&Rules){
        let event=match area{
            0|99=>"在樱花树下散步",15|106=>"在神社许愿",16|42=>"在海边听浪",
            52|107=>"去琴房听音乐",18|23=>"一起逛街",25|66=>"沿林间小路漫步",
            71=>"去花园赏花",_=>"一起去了新的地方",
        };
        let day=self.day();
        for n in self.residents.iter_mut().filter(|n|n.following){
            // Do not grant extra stat points for repeatedly crossing the same door.
            if !self.social.calendar.once(day,format!("outing:{}:{}:{area}",n.look.model,n.who.name)){continue}
            let line=format!("和{}{event}",n.who.name);
            n.affection=(n.affection+r.outing_affection).min(r.max_stat);
            n.friendship=(n.friendship+r.outing_affection*0.5).min(r.max_stat);
            n.remember(line.clone());self.social.record(self.minutes,line);
        }
    }
    pub fn desk_activity(&mut self,activity:Activity,atlas:&Atlas,r:&Rules)->Result<String>{
        if !activity.desk(){return Err(error("不是桌边活动"))}
        let i=self.selected;let area=self.player.area;
        if self.hug.is_some() || !self.in_reach(atlas,r,i){return Err(error("请先靠近对方并结束当前互动"))}
        let n=&self.residents[i];
        let seated=n.who.activity.desk();
        if (n.who.activity.fixed() && !seated) || !n.willing_to_walk(){return Err(error("对方现在需要先忙自己的事"))}
        let book=Reservations::snapshot(self,atlas);let nav=&atlas.maps[&area];
        let chair=nav.anchors.iter().filter(|a|a.kind==Kind::Chair && !a.name.ends_with("_s")
            && (!seated || n.who.pos.distance(a.pos)<0.1)
            && (activity!=Activity::Piano || matches!(area,52|107) || a.name.contains("piano"))
            && !book.busy(area,a.pos,Some(i)) && a.pos.distance(n.who.pos)<r.conversation_range
            && (a.pos.y-n.who.pos.y).abs()<6. && nav.clear(n.who.pos,a.pos))
            .min_by(|a,b|a.pos.distance_squared(n.who.pos).total_cmp(&b.pos.distance_squared(n.who.pos)))
            .ok_or_else(||error("请靠近空座位，演奏需要前往琴房"))?;
        let n=&mut self.residents[i];
        let (message,length)=match activity{Activity::Read=>("一起读书",30.),Activity::Write=>("写下今天的见闻",25.),
            Activity::ChinRest=>("托着下巴想事情",15.),Activity::DeskNap=>("趴在桌上休息",20.),
            Activity::DeskLean=>("靠着椅背休息",15.),_=>("弹奏了一首曲子",20.)};
        if seated{n.who.activity=activity;}else{
            n.redirect();n.following=false;n.called=false;n.who.use_anchor(chair,activity);
        }
        n.until=self.minutes+length;
        if self.hands==Some(i){self.hands=None;}
        self.social.invite=None;
        let line=format!("{}：{message}",n.who.name);n.remember(line.clone());self.social.record(self.minutes,line.clone());Ok(line)
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn calendar_is_deterministic(){
        assert_eq!(date(1),[6,1]);assert_eq!(date(367),[6,1]);assert_eq!(date(215),[1,1]);
        assert!(valid_date([2,29]));assert!(!valid_date([2,30]));assert!(!valid_date([0,0]));
        let mut seen=Daybook::default();assert!(seen.once(1,"a".into()));
        let mut loaded:Daybook=serde_json::from_slice(&serde_json::to_vec(&seen).unwrap()).unwrap();
        assert!(!loaded.once(1,"a".into()));assert!(loaded.once(2,"a".into()));
    }
}
