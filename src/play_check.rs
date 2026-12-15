//! Exercise simulation entry conditions with real navigation. Unlike --pairs
//! this runner does not clear walls, inject a pose or call Hug::new.
use crate::{error, Result, library::Library,nav::forward,rig::Motion,world::{Atlas,World,Input,Rules,Embrace,Approach,Interact},xa::Animation};
use glam::Vec3;
use serde_json::{Value,json};
use std::{collections::{BTreeMap,BTreeSet},path::Path};

struct Runner<'a>{
    atlas:Atlas,rules:Rules,lib:&'a Library,
    ids:BTreeSet<usize>,paths:BTreeMap<String,Vec<usize>>,links:BTreeSet<(String,usize)>,
}
impl Runner<'_>{
    fn hit(&mut self,name:&str,id:usize){
        self.ids.insert(id);
        let path=self.paths.entry(name.to_string()).or_default();
        if path.last()!=Some(&id){path.push(id)}
    }
    fn run_for(&mut self,w:&mut World,name:&str,seconds:f32){
        for _ in 0..(seconds*60.).round() as usize{
            if let Some(h)=w.hug{
                self.hit(name,h.pose().0);
                for &(group,slot) in crate::links::routes(h){self.links.insert((group.to_owned(),slot));}
            }
            w.tick(&self.atlas,&self.rules,Input::default(),1./60.);
        }
    }
    fn furniture(&self,area:u32,key:&str)->Result<World>{
        let mut w=World::new(self.lib,&self.atlas)?;
        w.change_map(&self.atlas,area,None,&self.rules)?;
        let nav=&self.atlas.maps[&area];
        let a=nav.anchors.iter().find(|a|a.name.ends_with(key)).ok_or_else(||error(format!("missing {area}/{key}")))?;
        // Choose a reachable floor position, not a simultaneous overlap at the anchor.
        for j in 0..16{
            let near=nav.ground(a.pos+forward(a.yaw+j as f32*std::f32::consts::TAU/16.)*4.);
            if nav.floor(near).is_none() || !nav.clear(near,a.pos){continue}
            w.player.pos=near;w.player.yaw=crate::nav::yaw(a.pos-near);
            if !w.nearby(&self.atlas,&self.rules).is_some_and(|b|b.name==a.name){continue}
            w.use_environment(&self.atlas,&self.rules)?;
            let n=&mut w.residents[0];n.who.area=area;n.who.pos=near;n.delay=10.;
            if !w.in_reach(&self.atlas,&self.rules,0){return Err(error("fixture is not in reach"))}
            return Ok(w)
        }
        Err(error(format!("no approach to {area}/{key}")))
    }
    fn trace(&mut self,mut w:World,name:&str)->Result<()>{
        self.run_for(&mut w,name,2.25);
        let h=w.hug.ok_or_else(||error("pair ended before steady state"))?;
        if !h.steady(){return Err(error("no steady state"))}
        for alt in [false,true]{
            if alt && !h.kind.alternate_exit(){continue}
            let mut end=w.clone();let pose=end.hug.as_mut().unwrap();
            if alt{pose.rise_together()}else{pose.release()}
            self.run_for(&mut end,&format!("{name}/exit-{alt}"),3.6);
            if end.hug.is_some(){return Err(error("release did not complete"))}
        }
        if h.kind.bath(){return Ok(())}
        w.hug.as_mut().unwrap().advance();
        if h.kind.resting(){self.run_for(&mut w,name,3.6);return Ok(())}
        self.run_for(&mut w,name,1.1);
        if !w.hug.is_some_and(|p|p.kissing()){return Err(error("kiss bridge did not complete"))}
        for alt in [false,true]{
            if alt && !h.kind.alternate_exit(){continue}
            let mut end=w.clone();let pose=end.hug.as_mut().unwrap();
            if alt{pose.rise_together()}else{pose.release()}
            self.run_for(&mut end,&format!("{name}/close-exit-{alt}"),1.55);
            if end.hug.is_some(){return Err(error("close exit did not finish"))}
        }
        w.hug.as_mut().unwrap().advance();self.run_for(&mut w,name,1.2);
        Ok(())
    }
    fn act(&mut self)->Result<()>{
        let mut base=World::new(self.lib,&self.atlas)?;
        base.residents[0].who.pos=base.player.pos+forward(base.player.yaw)*4.;
        for (name,kind) in [("front",Embrace::Front),("behind",Embrace::Behind),("invited",Embrace::Invited),("offer",Embrace::Offered)]{
            let mut w=base.clone();w.residents[0].who.yaw=w.player.yaw+if kind==Embrace::Behind{0.}else{std::f32::consts::PI};
            if kind==Embrace::Offered{
                w.residents[0].affection=self.rules.max_stat;w.social.next_turn=w.minutes;
                w.tick(&self.atlas,&self.rules,Input::default(),1./60.);
                if w.approach(&self.atlas,&self.rules)!=Some((0,Approach::Accept)){return Err(error("invitation not reachable"))}
                w.answer_invite(true,&self.atlas,&self.rules)?;
            }else{
                if kind!=Embrace::Invited && w.approach(&self.atlas,&self.rules)!=Some((0,Approach::Hug(kind))){return Err(error(format!("direction mismatch {name}")))}
                w.start_embrace(0,kind,&self.atlas,&self.rules)?;
            }
            if kind==Embrace::Behind{self.run_for(&mut w,name,3.6);}else{self.trace(w,name)?;}
        }
        let mut w=base.clone();w.interact(Interact::Relax,&self.atlas,&self.rules)?;
        let Some((partner,Approach::Hug(kind)))=w.approach(&self.atlas,&self.rules) else{return Err(error("no paired seat"))};
        w.start_embrace(partner,kind,&self.atlas,&self.rules)?;
        self.trace(w.clone(),"paired-seat")?;
        for (name,target) in [("seat-forward",Embrace::FacingSeat),("seat-alt",Embrace::FacingSeatAlt)]{
            self.run_for(&mut w,name,1.2);
            let pose=w.hug.as_mut().ok_or_else(||error("missing seat transition"))?;
            if !pose.kissing(){pose.advance();self.run_for(&mut w,name,1.1);}
            if !w.hug.as_mut().unwrap().continue_kiss(){return Err(error("no next pose"))}
            self.run_for(&mut w,name,5.);
            if !w.hug.is_some_and(|h|h.kind==target && h.kissing()){return Err(error("facing seat not reached"))}
            let mut hold=w.clone();hold.hug.as_mut().unwrap().advance();self.run_for(&mut hold,name,1.);
            self.trace(hold,name)?;
        }
        for (name,kind) in [("bed-left",Embrace::ArmRest),("bed-right",Embrace::SideRest),("bed-front",Embrace::BedFront),("bed-reply",Embrace::BedReply)]{
            let mut w=self.furniture(6,"sleep01")?;
            w.start_embrace(0,kind,&self.atlas,&self.rules)?;self.trace(w,name)?;
        }
        for (name,kind,key) in [("chair-back",Embrace::WashBack,"isu01"),("chair-front",Embrace::WashFront,"isu01"),("bath",Embrace::TogetherSoak,"yubune01")]{
            let mut w=self.furniture(3,key)?;
            w.start_embrace(0,kind,&self.atlas,&self.rules)?;self.trace(w,name)?;
        }
        let bank=Animation::parse(self.lib.actor_resource("1",4,"ax01_01_01.xa")?)?;
        for lead in [false,true]{
            let mut w=base.clone();let mut m=Motion::new(1);
            let name=if lead{"hand-npc"}else{"hand-player"};
            w.change_map(&self.atlas,0,None,&self.rules)?;
            let nav=&self.atlas.maps[&0];
            let mut found=false;
            'outer:for pos in nav.spawns.iter().copied(){
                for j in 0..16{
                    let angle=j as f32*std::f32::consts::TAU/16.;
                    let left=forward(angle-std::f32::consts::FRAC_PI_2);
                    let other=nav.travel(pos,left*4.,1.5);
                    if other.distance(pos)<3.5 || !nav.clear(pos,other){continue}
                    let mut probe=w.clone();probe.player.pos=pos;probe.player.yaw=angle;
                    let n=&mut probe.residents[0];n.who.area=0;n.who.pos=other;n.who.yaw=angle;
                    if probe.approach(&self.atlas,&self.rules)!=Some((0,Approach::Hand)){continue}
                    probe.hold_hands(&self.atlas,&self.rules,lead)?;
                    for t in 0..90{
                        let input=Input{direction:if t<60{Vec3::ZERO}else{forward(angle)},walk:t<75,sprint:false};
                        probe.tick(&self.atlas,&self.rules,input,1./60.);
                        if probe.hands.is_none(){break}
                    }
                    if probe.hands.is_some(){w.player.pos=pos;w.player.yaw=angle;w.residents[0].who.area=0;w.residents[0].who.pos=other;w.residents[0].who.yaw=angle;found=true;break 'outer}
                }
            }
            if !found{return Err(error("no walkable lane for hand route"))}
            w.hold_hands(&self.atlas,&self.rules,lead)?;
            for t in 0..93{
                if t==90{w.toggle_hands(&self.atlas,&self.rules)?;}
                let input=Input{direction:if (60..90).contains(&t){forward(w.player.yaw)}else{Vec3::ZERO},walk:t<75,sprint:false};
                w.tick(&self.atlas,&self.rules,input,1./60.);
                let target=if w.hands.is_some(){w.hand_link.clip(w.player.activity)}else{w.residents[0].who.activity.clip(false)};
                m.sequence(target,1./60.,Some(&bank));if (120..=129).contains(&m.clip){self.hit(name,m.clip);}
            }
        }
        Ok(())
    }
}

pub fn run(lib:&Library)->Result<()>{
    let mut run=Runner{lib,atlas:Atlas::load(lib)?,rules:Rules::default(),ids:BTreeSet::new(),paths:BTreeMap::new(),links:BTreeSet::new()};
    run.rules.social.kiss_hold_seconds=3.;run.rules.social.hug_invitations=true;
    let mut errors=Vec::new();if let Err(e)=run.act(){errors.push(e.to_string());}
    let table=crate::links::table(lib)?;
    let graph=crate::link_graph::reachable(run.links.iter().map(|(code,slot)|(code.as_str(),*slot)))?;
    let mut links=Vec::new();
    let mut count=0;
    for (code,source) in &table{
        let Some(reached)=graph.get(code.as_str()) else{continue};
        let banks=source.load(lib)?;
        for &slot in reached{
            if let Err(e)=crate::link_graph::clip_duration(&banks,slot){errors.push(format!("{code} / {slot}: {e}"));}
        }
        // Compare against actual paired animation ranges, not a second list
        // of expected numbers. A50 #29 is explicitly marked empty despite its span.
        for slot in banks.ids(){
            if banks.clips(slot).iter().all(|c|c.is_some_and(|c|c.end>c.start && !c.name.contains("空欄"))){
                count+=1;
                if !reached.contains(&slot){errors.push(format!("unreachable: {code} / #{slot}"));}
            }
        }
        for (_,slot) in run.links.iter().filter(|(id,_)|id==code){
            let l=crate::links::Link::find(&table,code,*slot)?;
            let seconds=crate::links::Link::duration(&banks,*slot)?;
            links.push(json!({"code":code,"entrance":slot,"manual":l.manual(),
                "entrance_seconds":seconds,"graph_clips":reached.len()}));
        }
    }
    let missing:Vec<_>=(101..=193).filter(|i|!run.ids.contains(i)).collect();
    let unresolved:Vec<_>=table.keys().filter(|k|!graph.contains_key(k.as_str())).collect();
    let paired=93-missing.len();
    let extended:usize=graph.values().map(BTreeSet::len).sum();
    println!("Gameplay paths {paired}/93; missing: {missing:?}; extended entrances: {}; banks: {}/{}; paired clips: {extended}/{count}; not linked: {unresolved:?}; errors: {errors:?}",links.len(),graph.len(),table.len());
    let report:Value=json!({"scope":"Rust interaction state machine, not legacy engine parity", "reached":paired,"missing":missing,"paths":run.paths,"linked":links,"extended_slots":graph,"paired_clip_total":count,"not_linked":unresolved,"errors":errors});
    crate::store::save(Path::new("logs/triggers.json"),&report)?;
    if !errors.is_empty() || !missing.is_empty() || !unresolved.is_empty(){return Err(error("触发路径未通过，见 logs/triggers.json"))}
    Ok(())
}
