//! Remember decisions, not samples. Going back must never rewind the clocks,
//! repeat a release, or silently reinsert after leaving a route.
use super::{Command,Control,Intent,Route,Session,Stage,error,Result};
use std::collections::VecDeque;

type Stop=(&'static str,Stage);
fn inside((code,stage):Stop)->bool{code.starts_with(['p','q']) && stage!=Stage::Prepare}

#[derive(Default)]
pub(super) struct Trail{
    stops:VecDeque<Stop>,
    direct:bool,
}
impl Trail{
    pub(super) fn direct()->Self{Self{direct:true,..Self::default()}}
}

impl Session{
    /// Posture is orthogonal to advancing or reversing a step. Remap the
    /// current route's history, without inserting a new stop for each pose.
    pub fn change_posture(&mut self,code:&str)->Result<()>{
        if !self.ready(){return Err(error("请等过渡动作结束"))}
        let phase=|stage|if stage==Stage::Deep && code.starts_with('q'){Stage::Secondary}else{stage};
        let next=if self.route.is_some(){phase(self.graph.stage())}else{Stage::Prepare};
        let machine=super::Machine::at(code,next)?;
        if !machine.paired_route(){return Err(error("请选择双人姿势"))}
        for stop in self.steps.stops.iter_mut().rev().take_while(|s|s.0.starts_with(['p','q'])){
            *stop=(machine.code(),phase(stop.1));
        }
        self.graph=machine;
        self.resolve()
    }

    pub(super) fn observe_stop(&mut self){
        if !self.ready(){return}
        let next=(self.graph.code(),self.graph.stage());
        let stops=&mut self.steps.stops;
        if stops.back()==Some(&next){return}
        // A withdrawal closes the entire inserted portion of this path. A
        // later Back must not silently select an opening or replay an event.
        if !inside(next) && stops.back().copied().is_some_and(inside){
            while stops.back().is_some_and(|(code,_)|code.starts_with(['p','q'])){stops.pop_back();}
        }
        if stops.len()==32{stops.pop_front();}
        stops.push_back(next);
    }

    /// One explicit gesture, one decision. Motion II cycles to a rest, not
    /// a forced climax. The upward split selector takes precedence over this
    /// horizontal shortcut in a route preparation.
    pub fn next_step(&self)->Option<Control>{
        use Control::*;
        use Stage::*;
        if !self.ready(){return None}
        let m=&self.graph;
        let next=if self.allows(LieDown){LieDown}
        else if self.choosing(){Insert(Route::Vaginal)}
        else if m.stage()==Primary{Pose(Command::Change)}
        else if m.stage()==After && m.code().starts_with('p'){Pose(Command::Change)}
        else if let Some(i)=m.crosses().position(|e|e.target_stage==Prepare){Cross(i)}
        else{Pose(Command::Toggle)};
        self.allows(next).then_some(next)
    }

    // A direct F7 slot has no earlier user decision. Prefer its natural
    // predecessor; a normal entry instead returns to the live embrace.
    fn predecessor(&self)->Option<Stop>{
        let m=&self.graph;
        use Stage::*;
        let previous=self.steps.stops.iter().rev().nth(1).copied();
        if m.paired_route() && matches!(m.stage(),After) && self.recovery()>0.{return Some((m.code(),Prepare))}
        if previous.is_some(){return previous}
        if !self.steps.direct{return None}
        let stage=match m.stage(){
            Secondary=>Primary,
            Primary|EffectWait=>Wait,
            Deep|EffectAfter=>After,
            EffectPrepare=>Prepare,
            After|Wait if m.paired_route()=>Prepare,
            After=>Wait,
            Prepare if m.paired_route()=>return m.crosses().next().map(|e|(e.target,e.target_stage)),
            Prepare if m.code()=="a50"=>return Some(("a00",Wait)),
            Prepare=>Wait,
            _=>return None,
        };
        Some((m.code(),stage))
    }

    /// false means the caller should close the scene and restore its source.
    pub fn previous_step(&mut self)->Result<bool>{
        if !self.ready(){return Err(error("请等当前过渡结束"))}
        let m=&self.graph;
        let Some(to)=self.predecessor()else{
            if m.code()=="a50" && m.stage()==Stage::Prepare && !self.steps.direct{
                self.graph.restore(None);
                return Ok(true)
            }
            return Ok(false)
        };
        if self.route.is_some() && !inside(to){
            self.control(Control::Withdraw)?;
            return Ok(true)
        }
        // Preserve real stop, change, effect and swap clips in both directions.
        let same=m.code()==to.0;
        let action=if same{
            use Stage::*;
            match (m.stage(),to.1){
                (Primary|Secondary,Wait)|(Deep,After)|(EffectWait,Wait)|(EffectAfter,After)|(EffectPrepare,Prepare)|
                (Wait,Primary)=>Some(Control::Pose(Command::Toggle)),
                (After,Primary) if !m.code().starts_with('f')=>Some(Control::Pose(Command::Toggle)),
                (Secondary,Primary)|(Primary,Secondary)|(After,Deep)=>Some(Control::Pose(Command::Change)),
                _=>None,
            }
        }else{m.crosses().position(|e|(e.target,e.target_stage)==to).map(Control::Cross)};
        if to.1.moving() && self.recovery()>0. && !to.0.starts_with('a'){return Err(error("恢复后可继续动作"))}
        if let Some(action)=action.filter(|c|self.allows(*c)){
            self.control(action)?;
        }else{
            self.graph.restore(Some(to));
            if to.1.moving(){self.intent=Some(Intent::Start);}
        }
        self.steps.stops.pop_back();
        Ok(true)
    }
}
