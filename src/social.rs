//! Local, deterministic social events. No requests to remote services.
use crate::{nav::Nav, world::{Activity, Npc, Rules, Temper, World}, error, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SocialRules {
    pub enabled: bool,
    pub hug_invitations: bool,
    pub kiss_hold_seconds:f32,
    pub interval_minutes: f32,
    pub invitation_minutes: f32,
    pub meet_distance: f32,
    pub friend_gain: f32,
    pub meal_hours: Vec<u32>,
    pub invitations: [String; 4],
    pub topics: Vec<Topic>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Topic {
    pub words: Vec<String>,
    pub reply: String,
}

impl Default for SocialRules {
    fn default() -> Self {
        Self {
            enabled: true, hug_invitations: true, kiss_hold_seconds:0., interval_minutes: 35., invitation_minutes: 12., meet_distance: 15., friend_gain: 6.,
            meal_hours: vec![7, 12, 18],
            invitations: ["去外面透透气，好吗？", "走呀，一起去逛逛！", "如果你不忙，能陪我走走吗？", "我想出门走走。要一起来吗？"].map(String::from),
            topics: vec![Topic {words: vec!["你好".into(), "hi".into()], reply: "你好，{player}。现在是 {time}。".into()}],
        }
    }
}

impl SocialRules {
    pub fn validate(&self) -> Result<()> {
        if !(self.kiss_hold_seconds==0. || (0.5..=60.).contains(&self.kiss_hold_seconds))
            || !(1.0..=1440.0).contains(&self.interval_minutes)
            || !(1.0..=180.0).contains(&self.invitation_minutes)
            || !(1.0..=50.0).contains(&self.meet_distance)
            || !(0.0..=100.0).contains(&self.friend_gain)
            || self.meal_hours.iter().any(|&h| h>23)
            || self.invitations.iter().any(|s|s.trim().is_empty())
            || self.topics.iter().any(|t| t.words.is_empty() || t.words.iter().any(|s|s.trim().is_empty()) || t.reply.trim().is_empty()) {
            return Err(error("rules.json 的 social 配置无效，请检查间隔、距离、用餐时段和台词"));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SocialLife {
    pub calendar:crate::events::Daybook,
    pub next_turn: f32,
    pub remote_turn:f32,
    pub turn: usize,
    pub bonds: Vec<Bond>,
    pub diary: Vec<String>,
    #[serde(skip)]
    pub invite: Option<Invitation>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Bond { pub a: usize, pub b: usize, pub meetings: u32, pub friendship: f32 }

#[derive(Debug, Clone)]
pub struct Invitation { pub from: usize, pub expires: f32, pub line: String, pub action:crate::world::Interact }

impl SocialLife {
    pub fn remove(&mut self, index: usize) {
        self.invite=None;
        self.bonds.retain(|b| b.a!=index && b.b!=index);
        for b in &mut self.bonds {
            if b.a>index {b.a-=1;}
            if b.b>index {b.b-=1;}
        }
    }
    pub fn record(&mut self, minutes:f32, line:String) {
        let m=minutes as u32;
        self.diary.push(format!("第 {} 天 {:02}:{:02} · {line}",m/1440+1,m/60%24,m%60));
        if self.diary.len()>60 {self.diary.drain(..self.diary.len()-60);}
    }
    pub(crate) fn meet(&mut self,i:usize,j:usize,gain:f32,max:f32) {
        let (a,b)=(i.min(j),i.max(j));
        if let Some(pair)=self.bonds.iter_mut().find(|p|p.a==a && p.b==b) {
            pair.meetings=pair.meetings.saturating_add(1);
            pair.friendship=(pair.friendship+gain).min(max);
        }else{
            self.bonds.push(Bond{a,b,meetings:1,friendship:gain.min(max)});
        }
    }
}

fn ready(n:&Npc,area:u32)->bool {
    !n.who.infant() && n.who.area==area && !n.following && !n.called && n.until<=0. && !n.who.activity.fixed() && !n.rising_from_desk()
        && n.needs.hunger<65. && n.needs.fatigue<75. && n.needs.bladder<70. && n.needs.hygiene<72.
}

impl World {
    pub(crate) fn other_rooms(&mut self,atlas:&crate::world::Atlas,r:&Rules){
        if !r.social.enabled || self.minutes<self.social.remote_turn || !(7.0..22.0).contains(&self.hour()){return}
        self.social.remote_turn=self.minutes+r.social.interval_minutes;
        for i in 0..self.residents.len(){
            let a=&self.residents[i];let area=a.who.area;
            if area==self.player.area || !ready(a,area){continue}
            let Some(nav)=atlas.maps.get(&area) else{continue};
            let Some(j)=(i+1..self.residents.len()).find(|&j|{
                let b=&self.residents[j];ready(b,area) && b.who.pos.distance(a.who.pos)<r.social.meet_distance && nav.clear(a.who.pos,b.who.pos)
            }) else{continue};
            let text=format!("{}和{}在区域 {area} 聊了会儿天",a.who.name,self.residents[j].who.name);
            for k in [i,j]{let n=&mut self.residents[k];n.who.activity=Activity::Talk;n.delay=4.;n.react(crate::world::Interact::Chat,r);n.remember(text.clone());}
            self.social.meet(i,j,r.social.friend_gain,r.max_stat);self.social.record(self.minutes,text);break
        }
    }
    pub(crate) fn social_tick(&mut self, nav:&Nav, r:&Rules) {
        let rules=&r.social;
        let area=self.player.area;
        let now=self.minutes;
        if !rules.enabled || self.hug.is_some() || self.hands.is_some() || self.player.activity.fixed() || !(7.0..22.0).contains(&self.hour()) {
            self.social.invite=None;
            return;
        }
        if let Some(inv)=&self.social.invite {
            if now<inv.expires && self.residents.get(inv.from).is_some_and(|n| ready(n,area)
                && n.who.pos.distance(self.player.pos)<=r.conversation_range
                && (inv.action != crate::world::Interact::Embrace || (rules.hug_invitations
                    && n.who.pos.distance(self.player.pos) <= World::hug_range(r)
                    && (n.who.pos.y-self.player.pos.y).abs() <= 1. && nav.clear(n.who.pos,self.player.pos)))) { return; }
            self.social.invite=None;
        }
        if now<self.social.next_turn {return;}
        if self.social.next_turn==0. {
            self.social.next_turn=now+rules.interval_minutes;
            return;
        }
        self.social.next_turn=now+rules.interval_minutes;
        let count=self.residents.len();
        if count==0 {return;}
        let turn=self.social.turn;
        self.social.turn=turn.wrapping_add(1);
        let start=turn%count;
        let candidates:Vec<_>=(0..count).map(|k|(start+k)%count).filter(|&i|ready(&self.residents[i],area)).collect();
        // Alternate invitations and local conversations. Urgent needs, ongoing
        // tasks at furniture and explicit player commands always have priority.
        if turn%2==0 || candidates.len()==1 {
            let hour=(now/60.) as u32%24;
            let meal_book=rules.meal_hours.contains(&hour).then(||crate::life::Reservations::local(self,nav));
            for &i in &candidates {
                let n=&mut self.residents[i];
                let (voice,threshold)=match n.temper {
                    Temper::Calm=>(0,80.),Temper::Active=>(1,40.),Temper::Reserved=>(2,160.),Temper::Independent=>(3,120.),
                };
                let threshold=threshold+if n.habits.shy{60.}else if n.habits.quiet{45.}else if n.habits.sociable{-30.}else{0.};
                if (n.who.pos.y-self.player.pos.y).abs()>=6. || n.friendship<threshold || now-n.last_chat<15. || n.who.pos.distance(self.player.pos)>rules.meet_distance.min(r.conversation_range)
                    || !nav.clear(n.who.pos,self.player.pos) {continue;}
                if matches!(self.player.activity,Activity::Walk|Activity::Run)
                    && n.who.pos.distance(self.player.pos)<=World::hug_range(r)
                    && matches!(crate::duet::Approach::between(&self.player,&n.who),
                        crate::duet::Approach::Hand | crate::duet::Approach::Hug(crate::duet::Embrace::Behind)) {
                    continue;
                }
                n.redirect();
                n.who.face(self.player.pos,1.);
                n.who.activity=Activity::Talk;
                use crate::world::Interact;
                let meal=n.needs.hunger>18. && meal_book.as_ref()
                    .and_then(|book|crate::life::meal_pair(nav,&self.player,book,i))
                    .is_some_and(|(_,seat)|n.meal_exit(nav,seat.pos).is_some());
                let rest=!meal && n.needs.fatigue>48. && nav.anchors.iter().filter(|a|a.kind==crate::nav::Kind::Chair).count()>=2;
                let offer = rules.hug_invitations && n.who.can_date_player(&self.player)
                    && (n.mood(r)==crate::world::Mood::Love
                        || (n.desire_ready(r)&&n.intimacy_stage(r)!=crate::intimacy::IntimacyStage::Blue))
                    && n.who.pos.distance(self.player.pos) <= World::hug_range(r)
                    && (n.who.pos.y-self.player.pos.y).abs() <= 1.;
                let (action,line)=if meal{(Interact::Meal,(if n.habits.cook{"饭做好了，一起吃吗？"}else{"一起去吃点东西吧？"}).to_owned())}
                    else if rest{(Interact::Relax,"陪我坐一会儿，好吗？".into())}
                    else if offer{(Interact::Embrace,"可以抱抱你吗？".into())}
                    else{(Interact::Follow,rules.invitations[voice].clone())};
                self.social.invite=Some(Invitation{from:i,expires:now+rules.invitation_minutes,line,action});
                return;
            }
        }
        for (idx,&i) in candidates.iter().enumerate() {
            for &j in &candidates[idx+1..] {
                let (a,b)=(i.min(j),i.max(j));
                let (left,right)=self.residents.split_at_mut(b);
                let (x,y)=(&mut left[a],&mut right[0]);
                if x.who.pos.distance(y.who.pos)>rules.meet_distance || !nav.clear(x.who.pos,y.who.pos) {continue;}
                let line=format!("{}和{}聊了一会儿天",x.who.name,y.who.name);
                x.who.face(y.who.pos,1.);
                y.who.face(x.who.pos,1.);
                for n in [x,y] {
                    n.who.activity=Activity::Talk;
                    n.delay=4.;
                    n.react(crate::world::Interact::Chat,r);
                    n.remember(line.clone());
                }
                self.social.meet(i,j,rules.friend_gain,r.max_stat);
                self.social.record(now,line);
                return;
            }
        }
    }

    pub fn answer_invite(&mut self, yes:bool, atlas:&crate::world::Atlas, r:&Rules)->Result<String> {
        let inv=self.social.invite.take().ok_or_else(||error("当前没有邀请"))?;
        let n=self.residents.get(inv.from).ok_or_else(||error("住户已经离开"))?;
        if !r.social.enabled || self.minutes>=inv.expires || !ready(n,self.player.area) || self.hug.is_some()
            || (n.who.pos.y-self.player.pos.y).abs()>=6. || n.who.pos.distance(self.player.pos)>r.conversation_range
            || !atlas.maps[&self.player.area].clear(self.player.pos,n.who.pos) {return Err(error("这次邀请已结束"));}
        if yes && inv.action!=crate::world::Interact::Follow{
            let previous=self.selected;
            self.selected=inv.from;
            let answer=self.interact(inv.action,atlas,r);
            if answer.is_err(){
                self.selected=previous;
                // A meal invitation does not hold chairs. Once a seat has
                // been taken, do not put the failed invitation back on screen.
                if inv.action!=crate::world::Interact::Meal{self.social.invite=Some(inv);}
            }
            return answer
        }
        let n=&mut self.residents[inv.from];
        n.redirect();
        n.last_chat=self.minutes;
        let line=if yes {
            self.selected=inv.from;
            n.following=true;
            n.friendship=(n.friendship+r.social.friend_gain).min(r.max_stat);
            format!("和{}一起散步，按 Shift+T 结束同行",n.who.name)
        }else{
            n.delay=4.;
            format!("和{}约好下次再聚",n.who.name)
        };
        n.remember(line.clone());
        self.social.record(self.minutes,line.clone());
        Ok(line)
    }

    /// Small offline conversation engine. Never execute configuration or chat input.
    pub fn chat_text(&mut self, text:&str, atlas:&crate::world::Atlas, r:&Rules)->Result<String> {
        let question:String=text.trim().chars().take(100).collect();
        if question.is_empty(){return Err(error("先写一句话吧"));}
        let clock=self.clock();
        let n=self.residents.get(self.selected).ok_or_else(||error("请选择住户"))?;
        let p=&self.player;
        if !self.in_reach(atlas,r,self.selected){
            return Err(error("请先走近对方，或按 Q 呼唤"));
        }
        let lower=question.to_lowercase();
        let topic=r.social.topics.iter().find(|t| t.words.iter().any(|w|lower.contains(&w.to_lowercase())));
        let response=if let Some(t)=topic {
            t.reply.replace("{time}",&clock).replace("{player}",if n.habits.address.is_empty(){&p.name}else{&n.habits.address}).replace("{name}",&n.who.name)
        }else if n.needs.hunger>65. {"有点饿了，能一起去吃饭吗？".into()}
        else if n.needs.fatigue>70. {"我想先找个地方休息一会儿。".into()}
        else if question.contains("记得") {
            n.memory.iter().rev().find(|s|!s.contains("记得")).map(|s|format!("记得，{s}")).unwrap_or_else(||"我们才刚刚认识呢。".into())
        }else {match n.temper {
            Temper::Calm=>"我在听，慢慢说。",Temper::Active=>"边走边说吧！",Temper::Reserved=>"嗯，我想想该怎么说。",Temper::Independent=>"这件事，你自己怎么看？",
        }.into()};
        self.social.invite=None;
        let now=self.minutes;
        let n=&mut self.residents[self.selected];
        if !n.who.activity.fixed(){n.redirect();n.called=false;n.who.face(p.pos,1.);n.who.activity=Activity::Talk;n.delay=6.;n.react(crate::world::Interact::Chat,r);}
        if now-n.last_chat>=5. {n.friendship=(n.friendship+r.social.friend_gain).min(r.max_stat);}
        n.last_chat=now;
        n.remember(format!("{clock} · 你说：{question}"));
        let reply=format!("{}：{response}",n.who.name);
        self.social.record(now,reply.clone());
        Ok(reply)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::{Appearance, Atlas, Input, Needs, Person, Interact};
    use glam::Vec3;
    use std::collections::VecDeque;

    // No installation, sound card or GPU required for these world tests.
    fn fixture() -> (World, Atlas, Rules) {
        let mut atlas=Atlas::default();
        atlas.maps.insert(4,Nav::default());
        let mut w=World::new(&crate::library::Library::default(),&atlas).unwrap();
        w.player.pos=Vec3::ZERO;
        w.player.yaw=0.;
        w.residents.push(Npc{
            who:Person::new("小夏".into(),4,Vec3::Z*5.,0.),look:Appearance::default(),
            needs:Needs::default(),friendship:100.,affection:0.,jealousy:0.,desire:0.,temper:Temper::Calm,
            home:4,voice:0,outfits:Default::default(),styles:Default::default(),active_outfit:None,dropped:vec![],habits:Default::default(),milestones:0,origin:None,last_chat:-100.,following:false,called:false,
            memory:vec![],task:None,until:0.,path:VecDeque::new(),delay:0.,stuck:0.,reaction:None,trip_wait:0.,trip_seconds:0.,
        });
        w.social.next_turn=w.minutes;
        (w,atlas,Rules::default())
    }

    #[test]
    fn close_invitation_needs_an_answer_and_respects_the_switch() {
        use crate::duet::Approach;
        let (mut w, atlas, mut r) = fixture();
        w.residents[0].affection = r.mood_threshold + 1.;
        w.social_tick(&atlas.maps[&4], &r);
        assert_eq!(w.approach(&atlas,&r),Some((0,Approach::Accept)));
        assert!(w.hug.is_none());
        let mut no = w.clone();
        no.answer_invite(false,&atlas,&r).unwrap();
        assert!(no.hug.is_none() && no.social.invite.is_none());
        w.answer_invite(true,&atlas,&r).unwrap();
        assert_eq!(w.hug.unwrap().pose().0,193);
        w.tick(&atlas,&r,Input::default(),0.21);
        assert_eq!(w.hug.unwrap().pose().0,150);
        no.minutes += 100.;
        r.social.hug_invitations=false;
        no.social_tick(&atlas.maps[&4], &r);
        assert_eq!(no.social.invite.unwrap().action,Interact::Follow);
    }

    #[test]
    fn invite_expires_and_acceptance_follows_once() {
        let (mut w,a,r)=fixture();
        w.social_tick(&a.maps[&4],&r);
        assert_eq!(w.social.invite.as_ref().unwrap().from,0);
        let restored:World=serde_json::from_slice(&serde_json::to_vec(&w).unwrap()).unwrap();
        assert!(restored.social.invite.is_none());
        w.minutes+=r.social.invitation_minutes;
        assert!(w.answer_invite(true,&a,&r).is_err());
        assert!(!w.residents[0].following);
        w.minutes+=r.social.interval_minutes;
        w.social_tick(&a.maps[&4],&r);
        w.answer_invite(true,&a,&r).unwrap();
        assert!(w.residents[0].following);
        assert!(w.answer_invite(true,&a,&r).is_err());
        assert_eq!(w.social.diary.len(),1);
    }

    #[test]
    fn pair_records_survive_save_and_removal() {
        let (mut w,a,r)=fixture();
        w.social.turn=1;
        let mut other=w.residents[0].clone();
        other.who.name="小秋".into();
        other.who.pos+=Vec3::X*5.;
        w.residents.push(other);
        w.social_tick(&a.maps[&4],&r);
        assert_eq!(w.social.bonds[0].meetings,1);
        assert!(w.residents.iter().all(|n|n.memory.len()==1));
        let mut loaded:World=serde_json::from_slice(&serde_json::to_vec(&w).unwrap()).unwrap();
        assert_eq!(loaded.social.bonds[0].friendship,r.social.friend_gain);
        loaded.remove(0);
        assert!(loaded.social.bonds.is_empty());
        assert_eq!(loaded.social.diary.len(),1);
    }

    #[test]
    fn chat_templates_memory_and_legacy_defaults() {
        let (mut w,a,mut r)=fixture();
        r.social.topics=vec![Topic{words:vec!["time".into()],reply:"{name} {time}".into()}];
        assert!(w.chat_text("TIME",&a,&r).unwrap().contains("小夏 09:00"));
        assert!(w.chat_text("还记得吗",&a,&r).unwrap().contains("TIME"));
        assert_eq!(w.residents[0].friendship,100.+r.social.friend_gain);
        let mut old=serde_json::to_value(&w).unwrap();
        old.as_object_mut().unwrap().remove("social");
        assert!(serde_json::from_value::<World>(old).unwrap().social.diary.is_empty());
        r.social.interval_minutes=0.;
        assert!(r.social.validate().is_err());
    }

    #[test]
    fn call_reaches_hug_range_and_new_motion_releases() {
        let (mut w,a,r)=fixture();
        w.residents[0].who.pos=Vec3::Z*7.9;
        w.interact(Interact::Call,&a,&r).unwrap();
        for _ in 0..40 { w.tick(&a,&r,Input::default(),1./60.); }
        assert!(!w.residents[0].called);
        assert!(w.toggle_hug(&a,&r));
        w.tick(&a,&r,Input::default(),0.5);
        assert_eq!(w.hug.unwrap().pose().0,102);
        w.tick(&a,&r,Input{direction:Vec3::X,..Default::default()},1./60.);
        assert!(w.hug.is_none());
    }
    #[test]
    fn paired_actions_pin_the_partner_and_only_count_completed_beats_once() {
        use crate::duet::{Approach,Embrace};
        let (mut w,mut a,r)=fixture();
        a.maps.insert(5,Nav::default());
        let input=Input::default();
        w.residents[0].who.yaw=std::f32::consts::PI;
        assert_eq!(w.approach(&a,&r),Some((0,Approach::Hug(Embrace::Front))));
        w.residents.push(w.residents[0].clone());
        w.residents[1].who.area=5;
        w.start_embrace(0,Embrace::Front,&a,&r).unwrap();
        w.selected=1;
        for _ in 0..8 { w.hug.as_mut().unwrap().advance(); }
        w.tick(&a,&r,input,0.4);
        assert_eq!(w.hug.unwrap().pose().0,103);
        let saved:World=serde_json::from_slice(&serde_json::to_vec(&w).unwrap()).unwrap();
        assert!(saved.hug.is_none() && saved.hands.is_none());
        assert_eq!(w.social.diary.len(),1);
        w.tick(&a,&r,input,0.8);
        assert_eq!(w.hug.unwrap().pose().0,104);
        assert_eq!(w.held_partner(),Some(0));
        assert_eq!(w.social.diary.len(),2);
        let affection=w.residents[0].affection;
        assert!(affection>=r.social.friend_gain);
        for id in [105,103,105,103] {
            w.hug.as_mut().unwrap().advance();
            assert_eq!(w.hug.unwrap().pose().0,id);
            w.tick(&a,&r,input,0.7);
        }
        assert_eq!(w.social.diary.len(),2);
        assert!(w.residents[0].affection<affection+r.social.friend_gain);
        assert!(w.residents[1].memory.is_empty());
        w.hold_hands(&a,&r,true).unwrap();
        assert_eq!(w.hug.unwrap().pose().0,107);
        w.tick(&a,&r,input,0.82);
        assert!(w.hug.is_none() && w.hand_link.other_leads);
        assert_eq!(w.hands,Some(0));
        assert_eq!(w.selected,0);
        assert_eq!(w.hand_link.clip(Activity::Walk),126);
        assert!(w.toggle_hug(&a,&r));
        assert!(w.hands.is_none());
    }

    #[test]
    fn called_resident_greets_once_and_leaves_room_for_a_rear_approach() {
        use crate::{duet::{Approach, Embrace}, nav::forward};
        let (mut w, atlas, r) = fixture();
        w.residents[0].who.pos = Vec3::Z * 16.;
        w.interact(Interact::Call,&atlas,&r).unwrap();
        for _ in 0..120 {
            w.tick(&atlas,&r,Input::default(),1./60.);
            if !w.residents[0].called{break}
        }
        assert!(!w.residents[0].called);
        let who=&w.residents[0].who;
        let (pos,yaw)=(who.pos,who.yaw);
        assert!(forward(yaw).dot((w.player.pos-pos).normalize())>0.99);
        for i in 1..=100 {
            w.player.pos=pos+forward(yaw+i as f32*std::f32::consts::PI/100.)*5.;
            w.tick(&atlas,&r,Input::default(),0.05);
            assert_eq!((w.residents[0].who.pos,w.residents[0].who.yaw),(pos,yaw));
        }
        assert_eq!(w.approach(&atlas,&r),Some((0,Approach::Hug(Embrace::Behind))));
        w.start_embrace(0,Embrace::Behind,&atlas,&r).unwrap();
        assert_eq!(w.hug.unwrap().kind,Embrace::Behind);
    }

    #[test]
    fn approach_direction_and_interruptions() {
        use crate::duet::{Approach,Embrace};
        let (mut w,a,r)=fixture();
        w.residents[0].delay=10.;
        w.player.activity=Activity::Walk;
        w.tick(&a,&r,Input{direction:Vec3::Z,walk:true,sprint:false},1./60.);
        assert!(w.social.invite.is_none());
        assert_eq!(w.approach(&a,&r),Some((0,Approach::Hug(Embrace::Behind))));
        w.residents[0].who.pos=-Vec3::X*5.;
        assert_eq!(w.approach(&a,&r),Some((0,Approach::Hand)));
        w.start_embrace(0,Embrace::Invited,&a,&r).unwrap();
        w.hug.as_mut().unwrap().advance();
        w.tick(&a,&r,Input::default(),0.05);
        w.hug.as_mut().unwrap().release();
        w.tick(&a,&r,Input::default(),1.1);
        assert!(w.hug.is_none() && w.social.diary.is_empty());
        w.start_embrace(0,Embrace::Behind,&a,&r).unwrap();
        w.tick(&a,&r,Input::default(),4.);
        assert!(w.hug.is_none());
        assert_eq!(w.social.diary.len(),1);
    }

    #[test]
    fn pair_memory_and_walk_release() {
        use crate::pair::PairAction;
        let (mut w,a,r)=fixture();
        assert!(w.toggle_hug(&a,&r));
        w.tick(&a,&r,Input::default(),0.1);
        assert!(w.held_partner().is_none());
        assert!(w.pair_action(PairAction::Chat,&r).is_err());
        assert!(w.toggle_hug(&a,&r));
        w.tick(&a,&r,Input::default(),0.9);
        assert!(w.social.diary.is_empty());
        assert!(w.toggle_hug(&a,&r));
        for _ in 0..60 { w.tick(&a,&r,Input::default(),1./60.); }
        assert_eq!(w.held_partner(),Some(0));
        assert_eq!(w.social.diary.len(),1);
        w.pair_action(PairAction::Chat,&r).unwrap();
        w.pair_action(PairAction::Chat,&r).unwrap();
        assert_eq!(w.social.diary.len(),2);
        w.residents[0].needs.fatigue=80.;
        w.pair_action(PairAction::Walk,&r).unwrap();
        assert_eq!(w.held_partner(),Some(0));
        assert!(!w.residents[0].following);
        w.residents[0].needs.fatigue=0.;
        w.pair_action(PairAction::Walk,&r).unwrap();
        assert!(w.hug.unwrap().releasing());
        w.tick(&a,&r,Input::default(),0.9);
        assert!(w.residents[0].following && w.hug.is_none());
        assert_eq!(w.social.diary.len(),3);
        let loaded:World=serde_json::from_slice(&serde_json::to_vec(&w).unwrap()).unwrap();
        assert_eq!(loaded.social.diary,w.social.diary);
        assert!(loaded.hug.is_none());
    }

    #[test]
    fn wardrobe_requires_separate_layers_and_keeps_original_on_error() {
        use crate::{library::Library, pair::Wardrobe, pp::{Archive,Entry}};
        let (mut w,a,r)=fixture();
        assert!(w.toggle_hug(&a,&r));
        w.tick(&a,&r,Input::default(),0.5);
        let mut lib=Library::default();
        let mut archive=Archive{path:Default::default(),entries:Default::default()};
        for name in ["test_0101.xx","test_0102.xx","test_0201.xx","test_0202.xx","test_0203.xx"] {
            archive.entries.insert(name.into(),Entry{name:name.into(),offset:0,size:1});
        }
        lib.outfits.insert("test".into(),archive);
        lib.characters.insert("test".into(),crate::library::Character::new(
            Archive{path:Default::default(),entries:Default::default()},vec!["test".into()]));
        w.residents[0].look.model="test".into();
        w.residents[0].look.outfit="test".into();
        w.residents[0].outfits[1]="test".into();
        w.residents[0].store_outfit(2);
        let original=w.residents[0].look.clone();
        assert!(w.pair_look(&lib,Wardrobe::Preset(99)).is_err());
        assert!(w.pair_look(&lib,Wardrobe::Preset(0)).is_err());
        let (_,next)=w.pair_look(&lib,Wardrobe::Jacket).unwrap();
        assert!(!next.show_jacket);
        assert_eq!(w.residents[0].look,original);
        w.commit_pair_look(0,Wardrobe::Jacket,next,&lib,&a);
        let jacket=w.residents[0].ground_clothes().next().unwrap().clone();
        assert_eq!(jacket.slot,202);
        let (_,next)=w.pair_look(&lib,Wardrobe::Preset(1)).unwrap();
        assert!(next.show_jacket);
        w.commit_pair_look(0,Wardrobe::Preset(1),next,&lib,&a);
        assert!(!w.pick_up_clothing(0,202,&lib).unwrap());
        let (_,next)=w.pair_look(&lib,Wardrobe::Preset(2)).unwrap();
        w.commit_pair_look(0,Wardrobe::Preset(2),next,&lib,&a);
        assert_eq!(w.residents[0].ground_clothes().next(),Some(&jacket));
        assert!(w.pick_up_clothing(0,202,&lib).unwrap());
        assert!(w.residents[0].look.shows(202));
        w.residents[0].set_part_removed(203,true,&lib).unwrap();
        w.sync_dropped_clothes(&a);
        let (_,next)=w.pair_look(&lib,Wardrobe::Inner).unwrap();
        w.commit_pair_look(0,Wardrobe::Inner,next,&lib,&a);
        assert_eq!(w.residents[0].ground_clothes().count(),3);
        assert!(w.pick_up_clothing(0,201,&lib).unwrap());
        w.sync_dropped_clothes(&a);
        let n=&w.residents[0];
        assert!(n.look.shows(201) && !n.look.shows(202) && !n.look.shows(203));
        assert_eq!(n.ground_clothes().count(),2);
        assert!(w.hug.is_some_and(|h|h.steady()));
        lib.outfits.get_mut("test").unwrap().entries.remove("test_0201.xx");
        assert!(w.pair_look(&lib,Wardrobe::Jacket).is_err());
        let mut legacy=serde_json::to_value(&w.residents[0].look).unwrap();
        legacy.as_object_mut().unwrap().remove("show_jacket");
        assert!(serde_json::from_value::<Appearance>(legacy).unwrap().show_jacket);
    }

    #[test]
    fn pair_clears_on_map_change_and_removal() {
        let (mut w,mut a,r)=fixture();
        a.maps.insert(5,Nav::default());
        assert!(w.toggle_hug(&a,&r));
        w.tick(&a,&r,Input::default(),0.5);
        w.change_map(&a,5,None,&r).unwrap();
        assert!(w.hug.is_none());
        w.residents[0].who.area=5;
        w.residents[0].who.pos=w.player.pos+Vec3::Z*4.;
        assert!(w.toggle_hug(&a,&r));
        w.remove(0);
        assert!(w.hug.is_none());
    }

    #[test]
    fn claims_are_exclusive_and_release_on_interrupt(){
        use crate::nav::{Anchor,Kind};
        let (mut w,mut a,r)=fixture();
        let p=Vec3::new(0.,0.,25.);
        a.maps.get_mut(&4).unwrap().anchors.push(Anchor{name:"meal".into(),kind:Kind::Chair,
            pos:p,yaw:0.,other:Vec3::ZERO,arrival_yaw:0.,flags:0x0800_0000});
        w.residents[0].needs.hunger=90.;
        w.residents.push(w.residents[0].clone());
        w.tick(&a,&r,Input::default(),0.01);
        assert_eq!(w.residents[0].task,Some((4,0)));
        assert!(w.residents[1].task.is_none());
        w.residents[0].redirect();w.residents[0].delay=20.;w.residents[1].delay=0.;
        w.tick(&a,&r,Input::default(),0.01);
        assert_eq!(w.residents[1].task,Some((4,0)));
        w.player.pos=p;
        assert!(w.use_environment(&a,&r).is_err());
        w.remove(1);
        assert_eq!(w.use_environment(&a,&r).unwrap(),crate::world::Action::Seat);
    }

    #[test]
    fn failed_actions_preserve_pair_and_cannot_cross_a_wall(){
        let (mut w,mut a,r)=fixture();
        assert!(w.toggle_hug(&a,&r));
        assert!(w.interact(Interact::Meal,&a,&r).is_err());
        assert!(w.hug.is_some());
        w.hug=None;
        a.maps.get_mut(&4).unwrap().walls.push(crate::nav::Triangle([
            Vec3::new(-20.,0.,2.),Vec3::new(20.,0.,2.),Vec3::new(0.,25.,2.)]));
        assert!(w.interact(Interact::Gift,&a,&r).is_err());
        assert!(w.group_walk(&a,&r).is_err());
        assert!(w.chat_text("你好",&a,&r).is_err());
        assert_eq!(w.residents[0].friendship,100.);
    }

    #[test]
    fn walking_as_a_group_and_holding_hands_are_separate(){
        let (mut w,a,r)=fixture();
        w.residents.push(w.residents[0].clone());
        w.residents[1].needs.fatigue=90.;
        w.group_walk(&a,&r).unwrap();
        assert!(w.residents[0].following && !w.residents[1].following);
        w.toggle_hands(&a,&r).unwrap();
        w.tick(&a,&r,Input::default(),0.01);
        assert_eq!(w.hands,Some(0));
        assert_eq!(w.residents[0].who.activity,Activity::Hand);
        w.toggle_hands(&a,&r).unwrap();
        assert!(w.hands.is_none() && w.residents[0].following);
        w.dismiss();assert!(!w.residents[0].following);
    }

    #[test]
    fn remote_chats_have_a_cooldown_and_do_not_invite_player(){
        let (mut w,mut a,r)=fixture();
        a.maps.insert(6,Nav::default());w.residents[0].who.area=6;
        w.residents.push(w.residents[0].clone());
        for _ in 0..2{w.other_rooms(&a,&r);}
        assert_eq!(w.social.bonds[0].meetings,1);
        assert!(w.social.invite.is_none());
        w.minutes+=r.social.interval_minutes;w.other_rooms(&a,&r);
        assert_eq!(w.social.bonds[0].meetings,2);
    }

    #[test]
    fn mixed_style_persists_and_parts_keep_outer_layers(){
        use crate::{library::{Library,Character},pp::{Archive,Entry}};
        fn pack(names:&[&str])->Archive{
            Archive{path:Default::default(),entries:names.iter().map(|&s|(s.to_owned(),Entry{name:s.into(),size:1,offset:0})).collect()}
        }
        let (mut w,_,_)=fixture();let mut lib=Library::default();
        lib.characters.insert("demo".into(),Character::new(pack(&[]),vec![]));
        lib.outfits.insert("base".into(),pack(&["a_0201.xx","a_0203.xx"]));
        lib.outfits.insert("shoes".into(),pack(&["b_0302.xx"]));
        let n=&mut w.residents[0];n.look.model="demo".into();n.look.outfit="base".into();
        n.outfits[0]="shoes".into();n.look=n.outfit_at(0,&lib).unwrap();
        assert_eq!(n.look.outfit,"base");assert_eq!(n.look.extras[&302],"shoes");
        n.look.top=[0.5,0.8,1.];n.look.accessories=false;n.store_outfit(1);
        let mut restored:Npc=serde_json::from_slice(&serde_json::to_vec(n).unwrap()).unwrap();
        restored.look.extras.clear();restored.look.top=[1.;3];restored.look.accessories=true;
        assert_eq!(restored.outfit_at(1,&lib).unwrap(),n.look);
        assert_eq!(restored.outfits[0],"shoes");
    }
    #[test]
    fn group_meals_use_unique_chairs_and_preserve_non_participants(){
        use crate::nav::{Anchor,Kind};
        let (mut w,mut atlas,r)=fixture();
        let guest=w.residents[0].clone();
        w.residents.push(guest.clone());w.residents.push(guest);
        w.residents[2].needs.bladder=95.;
        assert!(w.group_meal(&atlas,&r).is_err());
        assert_eq!(w.player.activity,Activity::Idle);
        for i in 0..3{
            atlas.maps.get_mut(&4).unwrap().anchors.push(Anchor{name:format!("meal{i}"),kind:Kind::Chair,
                pos:Vec3::X*(i as f32*5.),yaw:0.,other:Vec3::ZERO,arrival_yaw:0.,flags:0x0800_0000});
        }
        w.group_meal(&atlas,&r).unwrap();
        assert_eq!(w.player.activity,Activity::Eat);
        assert_ne!(w.residents[0].who.pos,w.residents[1].who.pos);
        assert_eq!(w.residents[2].who.activity,Activity::Idle);
        assert_eq!(w.social.bonds.len(),1);
        assert!(w.group_meal(&atlas,&r).is_err());
        assert_eq!(w.social.diary.len(),1);
    }
    #[test]
    fn sleep_advances_tasks_instead_of_resetting_everybody(){
        let (mut w,atlas,r)=fixture();
        w.minutes=6.*60.+55.;w.residents[0].needs.hunger=70.;
        w.residents[0].who.activity=Activity::Eat;
        w.residents[0].until=w.minutes+2.;
        let p=w.residents[0].who.pos;
        w.sleep(&atlas,&r);
        assert_eq!(w.clock(),"07:00");assert_eq!(w.residents[0].who.pos,p);
        assert!(w.residents[0].needs.hunger<1.);
        assert_eq!(w.player.activity,Activity::Idle);
        assert_eq!(w.residents[0].friendship,100.);
    }
    fn meal_chair(name: &str, x: f32) -> crate::nav::Anchor {
        use crate::nav::{Anchor,Kind};
        Anchor {
            name: name.into(), kind: Kind::Chair, pos: Vec3::X * x,
            yaw: 0., other: Vec3::ZERO, arrival_yaw: 0., flags: 0x0800_0000,
        }
    }

    #[test]
    fn meal_invitation_uses_the_same_transaction_as_player_action(){
        let (mut w,mut atlas,r)=fixture();w.minutes=720.;w.social.next_turn=w.minutes;
        atlas.maps.get_mut(&4).unwrap().anchors.extend([meal_chair("a", 0.), meal_chair("b", 5.)]);
        w.social_tick(&atlas.maps[&4],&r);
        assert_eq!(w.social.invite.as_ref().unwrap().action,Interact::Meal);
        w.answer_invite(true,&atlas,&r).unwrap();
        assert_eq!(w.player.activity,Activity::Eat);assert_eq!(w.residents[0].who.activity,Activity::Eat);
        assert!(!w.residents[0].following);
    }

    #[test]
    fn meal_invitation_rechecks_seats_before_acceptance() {
        let (mut w, mut atlas, r) = fixture();
        w.minutes = 720.;
        w.social.next_turn = w.minutes;
        atlas.maps.get_mut(&4).unwrap().anchors.extend([meal_chair("a", 0.), meal_chair("b", 5.)]);
        let mut other = w.residents[0].clone();
        other.needs.fatigue = 90.;
        other.task = Some((4, 1));
        w.residents.push(other);
        let nav = &atlas.maps[&4];
        let mut blocked = w.clone();
        blocked.social_tick(nav, &r);
        assert!(!blocked.social.invite.is_some_and(|inv| inv.action == Interact::Meal));

        w.residents[1].task = None;
        w.social_tick(nav, &r);
        assert_eq!(w.social.invite.as_ref().unwrap().action, Interact::Meal);
        w.selected = 1;
        w.residents[1].task = Some((4, 1));
        let before = (w.player.pos, w.residents[0].who.pos, w.residents[0].friendship);
        assert!(w.answer_invite(true, &atlas, &r).is_err());
        assert_eq!(w.selected, 1);
        assert!(w.social.invite.is_none());
        assert_eq!(w.residents[1].task, Some((4, 1)));
        assert_eq!((w.player.pos, w.residents[0].who.pos, w.residents[0].friendship), before);
    }

    #[test]
    fn meal_commands_find_another_table_if_the_nearest_chair_is_isolated() {
        let (w, mut atlas, r) = fixture();
        for (name, x) in [("single", -6.), ("desk_s", 24.), ("desk_a", 29.)] {
            atlas.maps.get_mut(&4).unwrap().anchors.push(meal_chair(name, x));
        }
        for group in [false, true] {
            let mut meal = w.clone();
            if group {
                meal.group_meal(&atlas, &r).unwrap();
            } else {
                meal.interact(Interact::Meal, &atlas, &r).unwrap();
            }
            assert_eq!(meal.player.pos, Vec3::X * 24.);
            assert_eq!(meal.residents[0].who.pos, Vec3::X * 29.);
            assert_eq!(meal.residents[0].who.activity, Activity::Eat);
            let chair = meal.residents[0].who.pos;
            let before = w.residents[0].needs.hunger;
            assert_eq!(meal.residents[0].needs.hunger, before);
            let mut cancelled = meal.clone();
            cancelled.residents[0].redirect();
            assert_eq!(cancelled.residents[0].needs.hunger, before);
            assert_eq!(cancelled.residents[0].who.pos, chair);
            meal.advance(15., &r);
            assert_eq!(meal.residents[0].needs.hunger, before * 0.5);
            meal.tick(&atlas, &r, Input::default(), 15. / r.game_minutes_per_second);
            let n = &meal.residents[0];
            assert_eq!((n.who.pos, n.who.activity, n.who.return_to), (chair, Activity::Idle, None));
            assert_eq!(n.needs.hunger, 0.);
        }
    }

    #[test]
    fn remote_meal_survives_reload_and_counts_only_the_booked_minutes() {
        for foodie in [false, true] {
            let (mut w, mut atlas, mut r) = fixture();
            r.social.enabled = false;
            atlas.maps.insert(6, Nav::default());
            w.player.area = 6;
            atlas.maps.get_mut(&4).unwrap().anchors.push(meal_chair("table", 0.));
            w.residents[0].who.pos = Vec3::Z * 1.5;
            w.residents[0].needs.hunger = 90.;
            // The more urgent need has no corresponding facility here.
            w.residents[0].needs.bladder = 90.;
            w.residents[0].habits.foodie = foodie;
            w.tick(&atlas, &r, Input::default(), 0.05);
            let n = &w.residents[0];
            assert_eq!(n.who.activity, Activity::Eat);
            let duration = n.until - w.minutes;
            let hunger = n.needs.hunger;
            w.advance(duration * 0.5, &r);
            let mut w: World = serde_json::from_slice(&serde_json::to_vec(&w).unwrap()).unwrap();
            assert!((w.residents[0].needs.hunger - hunger * 0.5).abs() < 0.001);
            w.tick(&atlas, &r, Input::default(), (duration * 0.5 + 3.) / r.game_minutes_per_second);
            let n = &w.residents[0];
            let expected = r.hunger_per_hour * (3. / 60.) * if foodie { 1.25 } else { 1. };
            assert!((n.needs.hunger - expected).abs() < 0.001);
            assert_eq!((n.who.activity, n.who.pos), (Activity::Idle, Vec3::ZERO));
        }
    }

    #[test]
    fn baths_and_toilet_relieve_only_their_own_pressure_as_time_passes() {
        use crate::nav::Kind;
        for (name, kind, expected) in [
            ("shower", Kind::Bath, Activity::Wash),
            ("yubune", Kind::Bath, Activity::Soak),
            ("toilet", Kind::Toilet, Activity::Toilet),
        ] {
            let (mut w, mut atlas, mut r) = fixture();
            r.social.enabled = false;
            let mut a = meal_chair(name, 0.);
            a.kind = kind;
            atlas.maps.get_mut(&4).unwrap().anchors.push(a);
            let n = &mut w.residents[0];
            n.who.marks.fluid = true;
            if kind == Kind::Bath { n.needs.hygiene = 90.; } else { n.needs.bladder = 90.; }
            let pressure = |n: &Npc| if kind == Kind::Bath { n.needs.hygiene } else { n.needs.bladder };
            w.tick(&atlas, &r, Input::default(), 0.05);
            let n = &w.residents[0];
            assert_eq!(n.who.activity, expected);
            let before = pressure(n);
            let half = (n.until - w.minutes) * 0.5;
            w.advance(half, &r);
            let mut interrupted = w.clone();
            interrupted.residents[0].redirect();
            let n = &interrupted.residents[0];
            assert!((pressure(n) - before * 0.5).abs() < 0.001);
            assert!(n.who.marks.fluid);
            w.tick(&atlas, &r, Input::default(), half / r.game_minutes_per_second);
            let n = &w.residents[0];
            assert_eq!((n.who.activity, pressure(n)), (Activity::Idle, 0.));
            assert_eq!(n.who.marks.fluid, kind != Kind::Bath);
            assert!(n.needs.hunger > Needs::default().hunger);
        }
    }

    #[test]
    fn fatigue_uses_only_time_spent_resting_and_wakes_without_a_bonus() {
        let (mut w, mut atlas, r) = fixture();
        let nav = atlas.maps.get_mut(&4).unwrap();
        nav.anchors.extend([meal_chair("seat_s", 0.), meal_chair("seat_a", 5.)]);
        w.residents[0].needs.fatigue = 90.;
        w.interact(Interact::Relax, &atlas, &r).unwrap();
        assert_eq!(w.residents[0].needs.fatigue, 90.);
        w.advance(15., &r);
        let partial = w.residents[0].needs.fatigue;
        assert!(partial < 90. && partial > 80.);
        w.residents[0].redirect();
        assert_eq!(w.residents[0].needs.fatigue, partial);

        for pose in [Activity::Sit, Activity::DeskNap, Activity::DeskLean, Activity::FloorSit,
            Activity::Stretch, Activity::FloorLie, Activity::Rest] {
            let mut one = w.clone();
            let n = &mut one.residents[0];
            n.who.activity = pose;
            n.until = one.minutes + 30.;
            n.habits.sleepy = true;
            n.habits.athletic = true;
            let mut split = one.clone();
            split.tick(&atlas, &r, Input::default(), 30. / r.game_minutes_per_second);
            assert!(split.residents[0].needs.fatigue < partial);
            split.advance(60., &r);
            one.advance(90., &r);
            assert!((one.residents[0].needs.fatigue - split.residents[0].needs.fatigue).abs() < 0.001);
        }
    }

    #[test]
    fn meal_reservations_agree_for_an_offer_and_a_direct_request() {
        use crate::life::{meal_pair, Reservations};
        let (mut w, mut atlas, _) = fixture();
        atlas.maps.get_mut(&4).unwrap().anchors.extend([meal_chair("a", 1.), meal_chair("b", 6.)]);
        let nav = &atlas.maps[&4];
        w.residents.push(w.residents[0].clone());
        for (task, free) in [(None, true), (Some((5, 1)), true), (Some((4, 1)), false), (Some((4, 0)), false)] {
            w.residents[1].task = task;
            for book in [Reservations::local(&w, nav), Reservations::snapshot(&w, &atlas)] {
                assert_eq!(meal_pair(nav, &w.player, &book, 0).is_some(), free);
                assert!(meal_pair(nav, &w.player, &book, 1).is_some());
            }
        }
        w.residents[1].task = None;
        w.residents[1].who.use_anchor(&nav.anchors[1], Activity::Eat);
        assert!(meal_pair(nav, &w.player, &Reservations::local(&w, nav), 0).is_none());
        w.residents[1].who.area = 5;
        assert!(meal_pair(nav, &w.player, &Reservations::local(&w, nav), 0).is_some());
    }

    #[test]
    fn meal_needs_two_dining_chairs_on_the_same_floor() {
        use crate::life::{meal_pair, Reservations};
        let (w, mut atlas, _) = fixture();
        let nav = atlas.maps.get_mut(&4).unwrap();
        nav.anchors.extend([meal_chair("a", 1.), meal_chair("b", 9.)]);
        let book = Reservations::default();
        nav.anchors[1].flags = 0;
        assert!(meal_pair(nav, &w.player, &book, 0).is_none());
        nav.anchors[1].flags = 0x0800_0000;
        nav.anchors[1].pos.y = 8.;
        assert!(meal_pair(nav, &w.player, &book, 0).is_none());
        nav.anchors[1].pos.y = 0.;
        assert!(meal_pair(nav, &w.player, &book, 0).is_some());
    }

    #[test]
    fn chunked_rest_matches_headless_and_can_be_interrupted(){
        let (mut one,atlas,r)=fixture();
        let mut two=one.clone();
        one.nap(&atlas,&r);
        let mut rest=crate::life::Rest::begin(&mut two,60.,&r);
        assert!(!rest.step(&mut two,&atlas,1));
        assert!(two.minutes>540. && two.minutes<600.);
        while !rest.step(&mut two,&atlas,11){}
        assert_eq!(serde_json::to_value(one).unwrap(),serde_json::to_value(two).unwrap());
    }
    #[test]
    fn events_survive_saves_without_repeating_rewards(){
        let (mut w,mut atlas,r)=fixture();
        w.residents[0].habits.birthday=crate::events::date(w.day());
        w.daily_events();w.daily_events();
        assert_eq!(w.social.calendar.reminders.len(),1);
        w.celebrate(&atlas,&r).unwrap();
        let mut loaded:World=serde_json::from_slice(&serde_json::to_vec(&w).unwrap()).unwrap();
        assert!(loaded.celebrate(&atlas,&r).is_err());
        atlas.maps.insert(16,Nav::default());loaded.residents[0].following=true;
        loaded.change_map(&atlas,16,None,&r).unwrap();loaded.change_map(&atlas,4,None,&r).unwrap();
        let score=loaded.residents[0].affection;
        loaded.change_map(&atlas,16,None,&r).unwrap();assert_eq!(loaded.residents[0].affection,score);
    }
    #[test]
    fn desk_commands_require_a_valid_seat(){
        use crate::nav::{Kind,Anchor};
        let (mut w,mut atlas,r)=fixture();
        assert!(w.desk_activity(Activity::Read,&atlas,&r).is_err());
        atlas.maps.get_mut(&4).unwrap().anchors.push(Anchor{name:"desk".into(),kind:Kind::Chair,
            pos:Vec3::Z*7.,yaw:1.,other:Vec3::ZERO,arrival_yaw:0.,flags:0});
        assert!(w.desk_activity(Activity::Piano,&atlas,&r).is_err());
        w.desk_activity(Activity::Write,&atlas,&r).unwrap();
        assert_eq!(w.residents[0].who.activity,Activity::Write);
        assert!(w.use_environment(&atlas,&r).is_err());
        w.tick(&atlas,&r,Input::default(),15.);
        assert_eq!(w.residents[0].who.activity,Activity::Idle);
    }
    #[test]
    fn editing_history_does_not_rewind_relationships(){
        let (mut w,_,_)=fixture();let n=&mut w.residents[0];
        let mut history=crate::profile::History::default();history.record(n);
        n.look.features.jaw=0.2;n.look.drape=0.5;n.store_outfit(2);history.record(n);
        n.friendship=240.;history.undo(n);
        assert_eq!(n.look.features.jaw,0.);assert_eq!(n.friendship,240.);assert!(n.styles[2].is_none());
        history.redo(n);assert_eq!(n.look.drape,0.5);assert_eq!(n.look.features.jaw,0.2);
        history.undo(n);n.who.name="新名字".into();history.record(n);assert!(!history.can_redo());
    }

    #[test]
    fn waiting_for_a_choice_does_not_swap_the_lead_or_repeat_kiss_rewards(){
        let (mut w,a,mut r)=fixture();
        r.social.kiss_hold_seconds=0.;
        w.start_embrace(0,crate::duet::Embrace::Front,&a,&r).unwrap();
        w.hug.as_mut().unwrap().advance();
        for _ in 0..600{w.tick(&a,&r,Input::default(),0.05);}
        let hug=w.hug.unwrap();
        assert!(hug.kissing() && crate::links::can_lie_down(hug));
        assert_eq!(crate::links::routes(hug),&[("a00",42)]);
        assert_eq!(w.social.diary.len(),2);
    }

    #[test]
    fn continuous_kiss_crosses_loops_without_duplicate_rewards(){
        use crate::duet::Embrace;
        let (mut w,a,mut r)=fixture();
        r.social.kiss_hold_seconds=3.;
        w.start_embrace(0,Embrace::Front,&a,&r).unwrap();
        w.hug.as_mut().unwrap().advance();
        w.tick(&a,&r,Input::default(),1.1);
        assert_eq!(w.hug.unwrap().pose().0,104);
        w.tick(&a,&r,Input::default(),2.85);
        assert!(w.hug.unwrap().kiss_progress(3.).unwrap()>0.95);
        w.tick(&a,&r,Input::default(),0.2);
        assert_eq!(w.hug.unwrap().pose().0,107);
        for _ in 0..600{w.tick(&a,&r,Input::default(),1./60.);}
        assert_eq!(w.hug.unwrap().pose().0,152);
        assert_eq!(w.social.diary.len(),2);
        let mut interrupted=w.clone();interrupted.hug.as_mut().unwrap().continue_kiss();
        interrupted.hug.as_mut().unwrap().release();interrupted.tick(&a,&r,Input::default(),1.);
        assert!(interrupted.hug.is_none());
        r.social.kiss_hold_seconds=0.;
        let h=w.hug.as_mut().unwrap();h.advance();
        w.tick(&a,&r,Input::default(),1.);w.hug.as_mut().unwrap().advance();
        w.tick(&a,&r,Input::default(),9.);
        assert_eq!(w.hug.unwrap().pose().0,152);
        assert!(w.hug.as_mut().unwrap().continue_kiss());
        w.tick(&a,&r,Input::default(),6.);assert_eq!(w.hug.unwrap().pose().0,104);
        assert_eq!(w.social.diary.len(),2);
    }

    #[test]
    fn floor_invitation_preserves_positions_and_releases_on_movement() {
        let (mut w,a,r)=fixture();
        let p=w.player.pos;let n=w.residents[0].who.pos;
        w.invite_floor(&a,&r).unwrap();
        let seated=(w.player.pos,w.residents[0].who.pos);
        assert!(seated.0.distance(seated.1)>8.,"crossed knees must clear the other actor");
        assert_eq!((seated.0+seated.1)*0.5,(p+n)*0.5);
        for _ in 0..3 {w.change_posture(&a,false).unwrap();}
        assert_eq!(w.player.activity,Activity::FloorLie);
        assert_eq!(w.residents[0].who.activity,Activity::FloorLie);
        let mut copy:World=serde_json::from_slice(&serde_json::to_vec(&w).unwrap()).unwrap();
        copy.change_posture(&a,true).unwrap();
        assert_eq!(copy.residents[0].who.activity,Activity::Stretch);
        assert_eq!((copy.player.pos,copy.residents[0].who.pos),seated);
        copy.tick(&a,&r,Input{direction:Vec3::X,..Default::default()},0.05);
        assert_eq!(copy.floor_partner,None);
        assert_eq!(copy.residents[0].who.activity,Activity::Idle);
        assert_eq!(copy.residents[0].who.pos,n);
        w.use_environment(&a,&r).unwrap();
        assert_eq!(w.floor_partner,None);
        assert_eq!((w.player.pos,w.residents[0].who.pos),(p,n));
        assert_eq!(w.player.activity,Activity::Idle);
    }

    #[test]
    fn floor_refusal_is_atomic_and_old_saves_need_no_new_fields() {
        let (mut w,a,r)=fixture();
        w.residents[0].who.pos=Vec3::Z;
        w.residents[0].following=true;
        assert!(w.invite_floor(&a,&r).is_err());
        assert!(w.residents[0].following);
        let json=serde_json::to_value(&w).unwrap();
        assert!(json.get("floor_partner").is_none());
        let mut copy:World=serde_json::from_value(json).unwrap();
        copy.sit_on_floor(&a).unwrap();copy.change_posture(&a,false).unwrap();
        assert_eq!(copy.player.activity,Activity::FloorLie);
        assert_eq!(copy.residents[0].who.activity,Activity::Idle);
    }

    #[test]
    fn posture_switch_does_not_force_a_kiss_or_repeat_contact_rewards() {
        use crate::duet::Embrace;
        let (mut w,a,r)=fixture();
        w.start_embrace(0,Embrace::Front,&a,&r).unwrap();
        assert!(w.change_posture(&a,false).is_err());
        w.tick(&a,&r,Input::default(),0.5);
        for id in [150,102,150] {
            w.change_posture(&a,false).unwrap();
            w.tick(&a,&r,Input::default(),3.);
            assert_eq!(w.hug.unwrap().pose().0,id);
            assert_eq!(w.social.diary.len(),1);
        }
        w.change_posture(&a,false).unwrap();
        w.hug.as_mut().unwrap().release();
        w.tick(&a,&r,Input::default(),2.);
        assert!(w.hug.is_none());
    }

    #[test]
    fn changes_at_the_desk_keep_the_original_return_position() {
        use crate::nav::{Anchor,Kind};
        let (mut w,mut a,r)=fixture();
        let start=w.residents[0].who.pos;
        let pos=start+Vec3::X*3.;
        a.maps.get_mut(&4).unwrap().anchors.push(Anchor{name:"desk".into(),kind:Kind::Chair,
            pos,yaw:0.,other:Vec3::ZERO,arrival_yaw:0.,flags:0});
        for (activity,clip) in [(Activity::ChinRest,361),(Activity::DeskNap,362),(Activity::DeskLean,365),(Activity::Write,359)] {
            w.desk_activity(activity,&a,&r).unwrap();
            let n=&w.residents[0];
            assert_eq!(n.who.pos,pos);assert_eq!(n.who.return_to,Some(start));
            assert_eq!(n.daily_clip(w.minutes,0),clip);
        }
        assert!(w.desk_activity(Activity::Piano,&a,&r).is_err());
        assert_eq!(w.residents[0].who.activity,Activity::Write);
    }

    #[test]
    fn desire_can_trigger_invitation_after_green_stage() {
        let (mut w,a,r)=fixture();
        w.residents[0].affection=r.green_affection;
        w.residents[0].desire=r.desire_event_threshold;
        w.social.next_turn=w.minutes;
        w.social_tick(&a.maps[&4],&r);
        assert_eq!(w.social.invite.as_ref().map(|i|i.action),Some(Interact::Embrace));
    }

    #[test]
    fn clumsy_trip_pauses_walking_and_recovers_without_teleporting() {
        let (mut w,a,mut r)=fixture();
        r.social.enabled=false;
        let n=&mut w.residents[0];
        n.habits.clumsy=true;n.who.activity=Activity::Walk;n.trip_wait=0.;n.delay=0.;
        let pos=n.who.pos;
        w.tick(&a,&r,Input::default(),0.1);
        assert_eq!(w.residents[0].who.activity,Activity::Trip);
        assert_eq!(w.residents[0].daily_clip(w.minutes,0),305);
        for _ in 0..15{w.tick(&a,&r,Input::default(),0.1);}
        assert_eq!(w.residents[0].who.activity,Activity::TripRecover);
        assert_eq!(w.residents[0].who.pos,pos);
        assert_eq!(w.residents[0].daily_clip(w.minutes,0),306);
        for _ in 0..9{w.tick(&a,&r,Input::default(),0.1);}
        assert_eq!(w.residents[0].who.activity,Activity::Idle);
        assert!(w.residents[0].trip_wait>=45.);
    }

    #[test]
    fn shy_call_refusal_and_tidy_post_hug_need() {
        use crate::duet::Embrace;
        let (mut w,a,r)=fixture();
        w.residents[0].habits.avoid_men=true;w.residents[0].friendship=0.;
        w.interact(Interact::Call,&a,&r).unwrap();
        assert!(!w.residents[0].called);
        w.residents[0].friendship=r.mood_threshold;
        w.interact(Interact::Call,&a,&r).unwrap();
        assert!(w.residents[0].called);
        w.residents[0].delay=2.;
        w.interact(Interact::Call,&a,&r).unwrap();
        assert_eq!(w.residents[0].delay,2.);

        let (mut w,a,r)=fixture();
        w.residents[0].habits.tidy=true;w.residents[0].needs.hygiene=10.;
        w.start_embrace(0,Embrace::Front,&a,&r).unwrap();
        w.tick(&a,&r,Input::default(),0.5);
        assert!(w.residents[0].needs.hygiene>22.&&w.residents[0].needs.hygiene<23.);
    }

    #[test]
    fn standing_link_can_finish_on_the_floor_without_claiming_a_bed(){
        use crate::duet::{Embrace,Hug,LinkedExit};
        for player_lies in [false,true]{
            let (mut w,atlas,rules)=fixture();
            w.hug=Some(Hug::new(0,Embrace::Front));
            w.finish_linked(if player_lies{LinkedExit::PlayerRest}else{LinkedExit::PlayerStandNpcRest});
            assert!(w.hug.is_none());
            if player_lies{
                assert_eq!(w.player.activity,Activity::FloorLie);
                w.use_environment(&atlas,&rules).unwrap();
                assert_eq!(w.player.activity,Activity::Idle);
            }else{
                assert_eq!(w.player.activity,Activity::Idle);
                assert_eq!(w.residents[0].who.activity,Activity::FloorLie);
                assert_eq!(w.residents[0].who.return_to,None);
                w.minutes=w.residents[0].until+1.;
                w.tick(&atlas,&rules,Input::default(),1./60.);
                assert!(!w.residents[0].who.activity.on_floor());
            }
        }
    }

    #[test]
    fn linked_exits_commit_facility_states_without_serializing_sessions() {
        use crate::duet::{Embrace,Hug,LinkedExit};
        for (exit,expected) in [
            (LinkedExit::StandBoth,Activity::Idle),
            (LinkedExit::PlayerSit,Activity::Sit),
            (LinkedExit::PlayerRest,Activity::Rest),
            (LinkedExit::PlayerStandNpcRest,Activity::Idle),
        ] {
            let (mut w,_,_)=fixture();
            w.player.activity=Activity::Rest;
            w.hug=Some(Hug::new(0,Embrace::Front));
            w.finish_linked(exit);
            assert!(w.hug.is_none() && w.social.invite.is_none());
            assert_eq!(w.player.activity,expected);
            assert_eq!(w.residents[0].who.activity,
                if exit==LinkedExit::PlayerStandNpcRest{Activity::Rest}else{Activity::Idle});
            let saved=serde_json::to_value(&w).unwrap();
            assert!(saved.get("hug").is_none());
            let restored:World=serde_json::from_value(saved).unwrap();
            assert_eq!(restored.player.activity,expected);
            assert!(restored.hug.is_none());
        }
        let (mut w,_,_)=fixture();
        let before=w.residents[0].who.pos;
        let bed=Vec3::new(3.,2.,4.);
        w.residents[0].who.pos=bed;w.residents[0].who.return_to=Some(before);
        w.hug=Some(Hug::new(0,Embrace::ArmRest));
        w.finish_linked(LinkedExit::PlayerStandNpcRest);
        assert_eq!(w.residents[0].who.pos,bed);
        assert_eq!(w.residents[0].who.return_to,Some(before));
        assert_eq!(w.residents[0].who.activity,Activity::Rest);
    }

    #[test]
    fn busy_selection_cannot_hide_an_eligible_seat_partner() {
        use crate::nav::{Anchor,Kind};
        use crate::duet::Embrace;
        let (mut w,mut a,r)=fixture();
        let chair=Anchor{name:"chair".into(),kind:Kind::Chair,pos:w.player.pos,yaw:0.,
            other:Vec3::ZERO,arrival_yaw:0.,flags:0};
        w.player.use_anchor(&chair,Activity::Sit);
        a.maps.get_mut(&4).unwrap().anchors.push(chair);
        w.residents.push(w.residents[0].clone());
        w.residents[0].who.activity=Activity::Read;
        w.residents[0].who.pos=Vec3::X*6.;
        let (i,k)=w.contextual_partner(&a,&r).unwrap();
        assert_eq!((i,k),(1,Embrace::FacingSeat));
        w.start_embrace(i,k,&a,&r).unwrap();
        w.tick(&a,&r,Input::default(),2.);
        for expected in [Embrace::FacingSeatAlt,Embrace::FacingSeat] {
            w.change_posture(&a,false).unwrap();
            w.tick(&a,&r,Input::default(),3.);
            assert_eq!(w.hug.unwrap().kind,expected);
        }
    }
}
