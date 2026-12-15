//! Data-driven playback over the original extended AX/SX clip graphs.
//!
//! Slot numbers are scoped to one bank. A transition can either settle into a
//! local loop, request another bank after its authored connection clips, or
//! finish an authored exit. No gameplay thresholds are inferred here.
use crate::{error, motions::Banks, Result};
use std::collections::{BTreeMap,BTreeSet,VecDeque};

const A_WAIT: [usize; 2] = [1, 2];
const A_PRIMARY: [usize; 2] = [5, 6];
const A_SECONDARY: [usize; 2] = [10, 11];
const A_AFTER: [usize; 2] = [18, 19];
const A_PREPARE: [usize; 2] = [24, 25];
const F_WAIT: [usize; 1] = [1];
const F_PRIMARY: [usize; 2] = [4, 5];
const F_SECONDARY: [usize; 2] = [9, 10];
const F_AFTER: [usize; 1] = [20];
const P_PREPARE: [usize; 2] = [1, 2];
const P_WAIT: [usize; 2] = [6, 7];
const P_PRIMARY: [usize; 2] = [10, 11];
const P_SECONDARY: [usize; 2] = [15, 16];
const P_AFTER: [usize; 2] = [26, 27];
const P_DEEP: [usize; 2] = [32, 33];
const Q_PREPARE: [usize; 2] = [1, 2];
const Q_WAIT: [usize; 1] = [7];
const Q_PRIMARY: [usize; 2] = [10, 11];
const Q_SECONDARY: [usize; 2] = [14, 15];
const Q_AFTER: [usize; 1] = [22];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stage {
    Intro,
    Prepare,
    Wait,
    Primary,
    Secondary,
    After,
    Deep,
    EffectAfter,
    EffectPrepare,
    EffectWait,
}

impl Stage {
    pub const LOOPS:[Self;9]=[Self::Prepare,Self::Wait,Self::Primary,Self::Secondary,Self::After,Self::Deep,
        Self::EffectAfter,Self::EffectPrepare,Self::EffectWait];
    pub fn effect(self)->bool {matches!(self,Self::EffectAfter|Self::EffectPrepare|Self::EffectWait)}
    pub fn moving(self)->bool {matches!(self,Self::Primary|Self::Secondary|Self::Deep)}
    pub fn label(self) -> &'static str {
        match self {
            Self::Intro => "导入",
            Self::Prepare => "准备",
            Self::Wait => "待机",
            Self::Primary => "动作一",
            Self::Secondary => "动作二",
            Self::After => "结束后待机",
            Self::Deep => "后续动作",
            Self::EffectAfter | Self::EffectPrepare | Self::EffectWait => "附加循环",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    /// Start from a waiting pose, stop an active loop, or resume after a climax.
    Toggle,
    /// Switch X/Z, enter/leave a preparation pose, or enter the P-group XZ phase.
    Change,
    Finish,
    React,
    Alternate,
    Retry,
    Effect,
}

impl Command {
    pub const ALL:[Self;7]=[Self::Toggle,Self::Change,Self::Finish,Self::React,Self::Alternate,Self::Retry,Self::Effect];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cross {
    pub clips: &'static [usize],
    pub target: &'static str,
    pub target_stage: Stage,
    /// Some connections live at the beginning of the destination, not the end of the source.
    pub intro: Option<usize>,
    pub label: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Remote { code: &'static str, stage: Stage, intro: Option<usize> },
    Exit,
}

#[derive(Clone, Copy, Debug)]
enum Destination {
    Local(Stage),
    External(Event),
}

struct Plan {
    clips: &'static [usize],
    destination: Destination,
}

impl Plan {
    fn local(clips: &'static [usize], stage: Stage) -> Self {
        Self { clips, destination: Destination::Local(stage) }
    }
    fn cross(edge: &Cross) -> Self {
        Self { clips:edge.clips, destination:Destination::External(Event::Remote{
            code:edge.target,stage:edge.target_stage,intro:edge.intro,
        }) }
    }
    fn exit(clips: &'static [usize]) -> Self {
        Self { clips, destination: Destination::External(Event::Exit) }
    }
}

fn bank(code:&str)->Result<&'static str>{
    const CODES:[&str;22]=["a00","a10","a30","a40","a50","f00","f01","f40","f50","f51","f70","f90",
        "p10","p11","p30","p31","p40","p41","q40","q41","q70","q80"];
    CODES.into_iter().find(|id|id.eq_ignore_ascii_case(code)).ok_or_else(||error(format!("未知动作组 {code}")))
}

fn intros(code:&str)->&'static [(usize,Stage)]{
    use Stage::{Prepare,Primary};
    match code{
        "a00"|"a10"|"a40"=>&[(42,Primary)],
        "a30"=>&[(43,Primary)],
        "a50"=>&[(42,Primary),(43,Primary),(44,Primary),(45,Prepare),(46,Prepare)],
        "f00"|"f01"|"f40"=>&[(28,Primary)],
        "f50"|"f51"|"f70"|"f90"=>&[(28,Primary),(29,Primary)],
        "q40"|"q41"|"q70"|"q80"=>&[(36,Prepare),(37,Prepare)],
        _=>&[],
    }
}

fn intro_stage(code:&str,slot:usize)->Result<Stage>{
    intros(code).iter().find(|&&(id,_)|id==slot).map(|&(_,stage)|stage)
        .ok_or_else(||error(format!("{code} / #{slot} 不是导入片段")))
}

fn loops(code: &str, stage: Stage) -> Option<&'static [usize]> {
    match code.as_bytes()[0] {
        b'a' => match stage {
            Stage::Prepare if has_c_wait(code) => Some(&A_PREPARE),
            Stage::EffectAfter if a_effects(code) => Some(&[48]),
            Stage::EffectPrepare if a_effects(code) => Some(&[51]),
            Stage::Wait => Some(&A_WAIT),
            Stage::Primary => Some(&A_PRIMARY),
            Stage::Secondary => Some(&A_SECONDARY),
            Stage::After => Some(&A_AFTER),
            _ => None,
        },
        b'f' => match stage {
            Stage::EffectWait if f_effects(code) => Some(&[31]),
            Stage::Wait => Some(&F_WAIT),
            Stage::Primary => Some(&F_PRIMARY),
            Stage::Secondary => Some(&F_SECONDARY),
            Stage::After if has_after_wait(code) => Some(&F_AFTER),
            _ => None,
        },
        b'p' => match stage {
            Stage::Prepare => Some(&P_PREPARE),
            Stage::Wait => Some(&P_WAIT),
            Stage::Primary => Some(&P_PRIMARY),
            Stage::Secondary => Some(&P_SECONDARY),
            Stage::After => Some(&P_AFTER),
            Stage::Deep => Some(&P_DEEP),
            _ => None,
        },
        b'q' => match stage {
            Stage::Prepare => Some(&Q_PREPARE),
            Stage::Wait => Some(&Q_WAIT),
            Stage::Primary => Some(&Q_PRIMARY),
            Stage::Secondary => Some(&Q_SECONDARY),
            Stage::After => Some(&Q_AFTER),
            _ => None,
        },
        _ => None,
    }
}

fn has_after_wait(code:&str)->bool { code=="f01" || f_effects(code) }
fn f_effects(code:&str)->bool { matches!(code,"f50"|"f51"|"f70") }
fn a_effects(code:&str)->bool { matches!(code,"a10"|"a30"|"a50") }

fn has_c_wait(code: &str) -> bool {
    matches!(code, "a10" | "a30" | "a40" | "a50")
}

fn p_target(code: &str) -> Option<&'static str> {
    match code {
        "p10" | "p11" => Some("a10"),
        "p30" | "p31" => Some("a30"),
        "p40" | "p41" => Some("a50"),
        _ => None,
    }
}

fn q_target(code: &str) -> Option<&'static str> {
    match code {
        "q40" => Some("f50"),
        "q41" => Some("f51"),
        "q70" | "q80" => Some("f70"),
        _ => None,
    }
}

fn p_codes_for_a(code: &str) -> &'static [&'static str] {
    match code {
        "a10" => &["p10", "p11"],
        "a30" => &["p30", "p31"],
        "a40" | "a50" => &["p40", "p41"],
        _ => &[],
    }
}

/// Use a fixed upper bound for choices: no per-frame allocations in the live panel.
fn crosses(code:&str,stage:Stage,current:usize)->impl Iterator<Item=Cross>{
    let mut out=[None;3];
    let mut slots=out.iter_mut();
    let mut add=|clips:&'static [usize], target:&'static str, target_stage:Stage, label:&'static str|{
        let intro=if clips.is_empty(){Some(if stage==Stage::After{46}else{45})}else{None};
        *slots.next().expect("too many cross-bank choices")=Some(Cross{clips,target,target_stage,intro,label});
    };
    match (code, stage) {
        ("a00", Stage::Wait | Stage::After) | ("a40", Stage::Wait | Stage::After) => {
            let target = if code == "a00" { "f00" } else { "f40" };
            let clips: &'static [usize] = if stage == Stage::Wait { &[28] } else { &[29] };
            add(clips, target, Stage::Primary, "交换主动方");
            if code=="a00"{add(&[],"a50",Stage::Prepare,"躺下");}
        }
        _ => {}
    }
    if matches!(stage, Stage::Prepare | Stage::Wait | Stage::After) {
        let clips: &'static [usize] = match stage {
            Stage::Prepare => &[30, 31],
            Stage::Wait => &[32, 33],
            _ => &[34, 35],
        };
        for target in p_codes_for_a(code) {
            add(clips, target, Stage::Prepare, "进入准备");
        }
    }
    match (code, stage) {
        ("f00" | "f01", Stage::Wait) => add(&[24], "a00", Stage::Primary, "交换到 A00"),
        ("f40", Stage::Wait) => {
            add(&[24],"a40",Stage::Primary,"交换主动方");
            add(&[26],"q40",Stage::Prepare,"进入准备");
        }
        ("f50", Stage::Wait) => add(&[26], "q40", Stage::Prepare, "进入准备"),
        ("f51", Stage::Wait) => add(&[26], "q41", Stage::Prepare, "连接 Q41"),
        ("f90", Stage::Wait) => add(&[26], "q40", Stage::Prepare, "连接 Q40"),
        ("f70", Stage::Wait) => {
            add(&[25], "q70", Stage::Prepare, "连接 Q70");
            add(&[26], "q80", Stage::Prepare, "连接 Q80");
        }
        _ => {}
    }
    if let Some(target) = p_target(code) {
        match stage {
            Stage::Prepare => {
                add(&[46,47],target,Stage::Wait,"返回待机");
                add(&[45,47],target,Stage::Wait,"换一侧返回");
            }
            Stage::Primary => add(&[14,15,16,20,30,49],target,Stage::After,"体外射精"),
            Stage::Secondary => add(if current==15{&[21,30,49]}else{&[20,30,49]},target,Stage::After,"体外射精"),
            Stage::After => add(&[43,44],target,Stage::After,"返回结束后待机"),
            Stage::Wait if matches!(code, "p40" | "p41") => {
                let q = if code == "p40" { "q40" } else { "q41" };
                add(&[48], q, Stage::Wait, "交换到 Q 组");
            }
            _ => {}
        }
    }
    if let Some(target) = q_target(code) {
        match stage {
            Stage::After => add(&[28, 29], target, Stage::Wait, "返回 F 组"),
            Stage::Prepare => add(&[30], target, Stage::Wait, "返回 F 组"),
            Stage::Wait if matches!(code, "q40" | "q41") => {
                let p = if code == "q40" { "p40" } else { "p41" };
                add(&[31], p, Stage::Wait, "交换到 P 组");
            }
            _ => {}
        }
    }
    out.into_iter().flatten()
}

fn plan(code:&str,stage:Stage,current:usize,command:Command)->Option<Plan>{
    use Command::*;
    use Stage::*;
    let local=Plan::local;
    let exit=Plan::exit;
    Some(match (code.as_bytes()[0],stage,command){
        (b'a',Wait,React)=>local(&[3],Wait),
        (b'a',After,React)=>local(&[20],After),
        (b'a',Prepare,React)=>local(&[26],Prepare),
        (b'a',After,Effect) if a_effects(code)=>local(&[47],EffectAfter),
        (b'a',Prepare,Effect) if a_effects(code)=>local(&[50],EffectPrepare),
        (b'a',EffectAfter,Toggle)=>local(&[49],After),
        (b'a',EffectPrepare,Toggle)=>local(&[52],Prepare),
        (b'a',Primary,Toggle)=>local(if current==5{&[8]}else{&[7]},Wait),
        (b'a',Primary,Change)=>local(&[9],Secondary),
        (b'a',Primary,Finish)=>local(&[9,10,11,15,16,17],After),
        (b'a',Secondary,Toggle)=>local(if current==10{&[13]}else{&[12]},Wait),
        (b'a',Secondary,Change)=>local(&[14],Primary),
        (b'a',Secondary,Finish)=>local(if current==10{&[11,15,16,17]}else{&[15,16,17]},After),
        (b'a',Wait,Toggle)=>local(&[4],Primary),
        (b'a',After,Toggle)=>local(&[21],Primary),
        (b'a',Prepare,Toggle)=>local(&[27],Primary),
        (b'a',Wait,Change) if has_c_wait(code)=>local(&[22],Prepare),
        (b'a',After,Change) if has_c_wait(code)=>local(&[23],Prepare),
        (b'a',Wait,Finish)=>exit(&[36,37]),
        (b'a',After,Finish)=>exit(&[38,39]),
        (b'a',Prepare,Finish)=>exit(&[40,41]),

        (b'f',Wait,React)=>local(&[2],Wait),
        (b'f',After,React)=>local(&[21],After),
        (b'f',Wait,Effect) if f_effects(code)=>local(&[30],EffectWait),
        (b'f',EffectWait,Toggle)=>local(&[32],Wait),
        (b'f',Primary,Toggle)=>local(if current==4{&[5,6]}else{&[6]},Wait),
        (b'f',Primary,Change)=>local(if has_after_wait(code){&[7,8]}else{&[7]},Secondary),
        (b'f',Primary,Finish) if has_after_wait(code)=>local(&[7,8,9,10,15,17,18,19],After),
        (b'f',Primary,Finish)=>local(&[7,9,10,15,17,18],Wait),
        (b'f',Secondary,Toggle) if has_after_wait(code)=>local(if current==9{&[10,11,12]}else{&[11,12]},Wait),
        (b'f',Secondary,Toggle)=>local(if current==9{&[10,11]}else{&[11]},Wait),
        (b'f',Secondary,Change)=>local(if has_after_wait(code){&[13,14]}else{&[13]},Primary),
        (b'f',Secondary,Finish) if has_after_wait(code)=>local(if current==9{&[16,17,18,19]}else{&[15,17,18,19]},After),
        (b'f',Secondary,Finish)=>local(if current==9{&[16,17,18]}else{&[15,17,18]},Wait),
        (b'f',Wait,Toggle)=>local(&[3],Primary),
        (b'f',After,Toggle)=>local(&[22],Wait),
        (b'f',After,Change)=>local(&[23],Wait),
        (b'f',After,Finish)=>exit(&[22,27]),
        (b'f',Wait,Finish)=>exit(&[27]),

        (b'p'|b'q',Wait,React)=>local(&[8],Wait),
        (b'p'|b'q',Wait,Toggle)=>local(&[9],Primary),
        (b'p',After,React)=>local(&[28],After),
        // Preparation oscillates 1 (anal → vaginal), 2 (vaginal → anal).
        // Complete the current half, then approach the chosen side if needed.
        (b'p',Prepare,Toggle)=>local(if current==2{&[1,4,5]}else{&[4,5]},Wait),
        (b'p',Prepare,Alternate)=>local(if current==1{&[2,3,5]}else{&[3,5]},Wait),
        (b'p',Prepare,Retry)=>local(&[52],Prepare),
        (b'p',Prepare,Finish)=>exit(&[50]),
        (b'p',Wait,Change)=>local(&[40,42],Prepare),
        (b'p',Wait,Alternate)=>local(&[40,41],Prepare),
        (b'p',Wait,Finish)=>exit(&[51]),
        (b'p',Primary,Toggle)=>local(if current==10{&[13]}else{&[12]},Wait),
        (b'p',Primary,Change)=>local(&[14],Secondary),
        (b'p',Primary,Finish)=>local(if code=="p30"{&[14,15,16,23,24,25]}else{&[14,15,16,22,24,25]},After),
        (b'p',Secondary,Toggle)=>local(if current==15{&[18]}else{&[17]},Wait),
        (b'p',Secondary,Change)=>local(&[19],Primary),
        // P30 alone reverses the two half-cycle endings; P31 does not.
        (b'p',Secondary,Finish)=>local(if (current==15)^(code=="p30"){&[23,24,25]}else{&[22,24,25]},After),
        (b'p',After,Toggle)=>local(&[29],Primary),
        (b'p',After,Change)=>local(&[31],Deep),
        (b'p',Deep,Toggle)=>local(if current==32{&[35]}else{&[34]},After),
        (b'p',Deep,Finish)=>local(if current==32{&[37,38,39]}else{&[36,38,39]},After),

        (b'q',After,React)=>local(&[23],After),
        (b'q',Prepare,Toggle)=>local(if current==2{&[1,4,5,6]}else{&[4,5,6]},Wait),
        (b'q',Prepare,Alternate)=>local(if current==1{&[2,3,5,6]}else{&[3,5,6]},Wait),
        (b'q',Prepare,Finish)=>exit(&[32,33]),
        (b'q',Wait,Change)=>local(&[25,27],Prepare),
        (b'q',Wait,Alternate)=>local(&[25,26],Prepare),
        (b'q',Wait,Finish)=>exit(&[34,35]),
        (b'q',Primary,Toggle)=>local(if current==10{&[11,12]}else{&[12]},Wait),
        (b'q',Primary,Change)=>local(&[13],Secondary),
        (b'q',Primary,Finish)=>local(&[13,14,15,18,20,21],After),
        (b'q',Secondary,Toggle)=>local(if current==14{&[15,16]}else{&[16]},Wait),
        (b'q',Secondary,Change)=>local(&[17],Primary),
        (b'q',Secondary,Finish)=>local(if current==14{&[19,20,21]}else{&[18,20,21]},After),
        (b'q',After,Toggle)=>local(&[24],Primary),
        _=>return None,
    })
}

fn branches(code:&str,stage:Stage,current:usize)->impl Iterator<Item=(Option<Command>,Plan)> + '_{
    Command::ALL.into_iter().filter_map(move |cmd|Some((Some(cmd),plan(code,stage,current,cmd)?)))
        .chain(crosses(code,stage,current).map(|edge|(None,Plan::cross(&edge))))
}

#[derive(Clone, Debug)]
pub struct Machine {
    code: &'static str,
    stage: Stage,
    clip: usize,
    seconds: f32,
    loop_clips: &'static [usize],
    loop_index: usize,
    remaining: &'static [usize],
    destination: Option<Destination>,
}

impl Machine {
    pub fn enter(code: &str, intro: usize) -> Result<Self> {
        let code=bank(code)?;
        let destination=intro_stage(code,intro)?;
        Ok(Self {
            code,
            stage: Stage::Intro,
            clip: intro,
            seconds: 0.,
            loop_clips: &[],
            loop_index: 0,
            remaining: &[],
            destination: Some(Destination::Local(destination)),
        })
    }

    pub fn at(code: &str, stage: Stage) -> Result<Self> {
        let code=bank(code)?;
        let loop_clips=loops(code,stage).ok_or_else(|| error(format!("{code} 没有 {stage:?} 循环")))?;
        Ok(Self::at_half(code,stage,loop_clips,0))
    }

    fn at_half(code:&'static str,stage:Stage,loop_clips:&'static [usize],loop_index:usize)->Self{
        Self{code,stage,clip:loop_clips[loop_index],seconds:0.,loop_clips,loop_index,remaining:&[],destination:None}
    }

    /// A loop half always wins over its use as padding in a longer transition.
    /// For a shared edge prefer the nearest source and shortest plan (a change
    /// of motion is not itself a request to finish). Keep the command so the
    /// session can recover the route of a side-specific edge.
    pub(crate) fn direct(code:&str,slot:usize,alternate:bool)->Result<(Self,Option<Command>)>{
        let code=bank(code)?;
        if intros(code).iter().any(|&(id,_)|id==slot){return Ok((Self::enter(code,slot)?,None))}
        let mut best=None;
        for stage in Stage::LOOPS{
            let Some(ids)=loops(code,stage)else{continue};
            for (half,&current) in ids.iter().enumerate(){
                if current==slot{return Ok((Self::at_half(code,stage,ids,half),None))}
                for (command,mut next) in branches(code,stage,current){
                    let Some(offset)=next.clips.iter().position(|&id|id==slot)else{continue};
                    let rank=(offset,next.clips.len(),(command==Some(Command::Alternate))!=alternate);
                    if best.as_ref().is_some_and(|(prior,_,_)|*prior<=rank){continue}
                    next.clips=&next.clips[offset..];
                    let mut graph=Self::at_half(code,stage,ids,half);
                    graph.start(next);
                    best=Some((rank,graph,command));
                }
            }
        }
        best.map(|(_,graph,command)|(graph,command))
            .ok_or_else(||error(format!("{code} / #{slot} 不是可交互片段")))
    }

    pub(crate) fn sequence(&self)->impl Iterator<Item=usize> + use<>{
        std::iter::once(self.clip).chain(self.remaining.iter().copied())
    }

    pub(crate) fn starts_motion(&self)->bool{
        match self.destination{
            Some(Destination::Local(stage)|Destination::External(Event::Remote{stage,..}))=>stage.moving(),
            _=>false,
        }
    }

    pub fn code(&self) -> &'static str { self.code }
    pub fn stage(&self) -> Stage { self.stage }
    pub fn clip(&self) -> usize { self.clip }
    /// Absolute event seconds within the current clip. Each role maps this to
    /// its own XA frame rate instead of stretching the shorter role's duration.
    pub fn seconds(&self) -> f32 { self.seconds }
    pub fn stable(&self) -> bool { self.destination.is_none() }
    pub fn crosses(&self)->impl Iterator<Item=Cross> + use<> { crosses(self.code,self.stage,self.clip) }
    pub fn allows(&self,command:Command)->bool{
        self.stable() && plan(self.code,self.stage,self.clip,command).is_some()
    }

    pub fn arrive(code:&str,stage:Stage,intro:Option<usize>)->Result<Self>{
        if let Some(id)=intro{
            let machine=Self::enter(code,id)?;
            if intro_stage(machine.code,id)?!=stage{return Err(error("过渡目标与导入片段不一致"))}
            Ok(machine)
        }else{Self::at(code,stage)}
    }

    pub fn paired_route(&self)->bool{self.code.starts_with(['p','q'])}

    pub(crate) fn first_half(&self)->bool{self.loop_index==0}

    /// The session has checked that this is a selectable P/Q preparation.
    /// Stay just inside the selected half so the regular insertion plan can
    /// finish it on release, or resume oscillating if the drag is cancelled.
    pub(crate) fn aim(&mut self,alternate:bool,banks:&Banks)->Result<()>{
        let half=usize::from(alternate);
        let clip=self.loop_clips[half];
        let seconds=clip_duration(banks,clip)?-0.0005;
        self.loop_index=half;
        self.clip=clip;
        self.seconds=seconds;
        Ok(())
    }

    /// Finish only the chosen stance change. Neither entrance alignment nor
    /// the standing-to-floor shortcut may choose a route or start a movement.
    pub(crate) fn settle_entry(&mut self,lie_down:bool)->Result<bool>{
        if !self.stable(){return Ok(false)}
        let target=match (lie_down,self.code,self.stage){
            (true,"a50",Stage::Prepare)=>return Ok(true),
            (true,"a00",Stage::Wait|Stage::After)=>Some("a50"),
            (true,"f00"|"f01",Stage::Wait)=>Some("a00"),
            (true,"f01",Stage::After)=>None,
            (_,_,stage) if stage.moving()=>None,
            (false,_,_)=>return Ok(true),
            _=>return Err(error("无法从当前姿势躺下")),
        };
        let next=if let Some(code)=target{
            let edge=self.crosses().find(|e|e.target==code).ok_or_else(||error("缺少卧姿过渡"))?;
            Plan::cross(&edge)
        }else{
            plan(self.code,self.stage,self.clip,Command::Toggle).ok_or_else(||error("缺少停止片段"))?
        };
        self.after_half(next);
        Ok(false)
    }

    fn after_half(&mut self,next:Plan){
        self.remaining=next.clips;
        self.destination=Some(next.destination);
    }

    pub fn progress(&self, banks: &Banks) -> Result<f32> {
        let duration = clip_duration(banks, self.clip)?;
        Ok((self.seconds / duration).clamp(0., 1.))
    }

    pub fn command(&mut self, command: Command) -> Result<()> {
        if !self.stable() { return Err(error("请等当前过渡结束")); }
        let next=plan(self.code,self.stage,self.clip,command).ok_or_else(||error("当前阶段没有这个分支"))?;
        if self.paired_route() && self.stage==Stage::Prepare && matches!(command,Command::Toggle|Command::Alternate){
            self.after_half(next);
        }else{self.start(next);}
        Ok(())
    }

    pub fn cross(&mut self, index: usize) -> Result<()> {
        if !self.stable() { return Err(error("请等当前过渡结束")); }
        let next=self.crosses().nth(index).ok_or_else(||error("当前状态没有跨组连接"))?;
        self.start(Plan::cross(&next));
        Ok(())
    }

    /// Direct controls start on the requested event, not the meter's build-up.
    /// Q has no external climax slot: use the selected side's separation pose.
    pub(crate) fn manual_release(&mut self,external:bool,anal:bool){
        let next=if let Some(target)=p_target(self.code){
            if external{
                Plan{clips:&[30,49],destination:Destination::External(Event::Remote{code:target,stage:Stage::After,intro:None})}
            }else if self.stage==Stage::Deep{Plan::local(&[38,39],Stage::After)}
            else{Plan::local(&[24,25],Stage::After)}
        }else if external{
            Plan::local(if anal{&[26]}else{&[27]},Stage::Prepare)
        }else{Plan::local(&[20,21],Stage::After)};
        self.start(next);
    }

    pub(crate) fn withdraw(&mut self,anal:bool)->Result<()>{
        let cmd=if anal{Command::Alternate}else{Command::Change};
        let next=plan(self.code,Stage::Wait,self.clip,cmd).ok_or_else(||error("当前姿势没有拔出片段"))?;
        self.start(next);
        Ok(())
    }

    /// No native return edge for this pair of stops. The A50 bridge is
    /// reversible; other bank changes blend into the exact previous loop.
    pub(crate) fn restore(&mut self,to:Option<(&'static str,Stage)>){
        let destination=to.map_or(Event::Exit,|(code,stage)|Event::Remote{code,stage,intro:None});
        let clips:&'static [usize]=if self.code=="a50" && to.is_none_or(|(code,_)|matches!(code,"a00"|"f00"|"f01")){
            if to.is_some_and(|(_,stage)|stage==Stage::After){&[46]}else{&[45]}
        }else{&[]};
        self.start(Plan{clips,destination:Destination::External(destination)});
    }

    pub fn rising(&self)->bool{self.code=="a50" && self.stage!=Stage::Intro && matches!(self.clip,45|46)}

    fn start(&mut self, plan: Plan) {
        self.destination=Some(plan.destination);
        // Destination-side intro: finish the current half-cycle before switching.
        if let Some((&first,rest))=plan.clips.split_first(){
            self.clip=first;
            self.seconds=0.;
            self.remaining=rest;
        }
    }

    fn settle(&mut self, stage: Stage) -> std::result::Result<(), String> {
        let loop_clips=loops(self.code,stage).ok_or_else(||format!("{} 没有 {stage:?} 循环",self.code))?;
        self.stage=stage;
        self.loop_clips=loop_clips;
        self.loop_index=usize::from(stage==Stage::Prepare && matches!((self.code.as_bytes()[0],self.clip),(b'q',27)|(b'p',42)));
        self.clip=loop_clips[self.loop_index];
        self.seconds=0.;
        self.destination=None;
        self.remaining=&[];
        Ok(())
    }

    pub fn advance(&mut self, dt: f32, banks: &Banks) -> Result<Option<Event>> {
        self.advance_with(dt, |clip| clip_duration(banks, clip).ok())
            .map_err(|e| error(e))
    }

    fn advance_with(
        &mut self,
        dt: f32,
        mut duration: impl FnMut(usize) -> Option<f32>,
    ) -> std::result::Result<Option<Event>, String> {
        let mut left = dt.max(0.);
        // A zero-duration asset must not trap the UI in an infinite carry loop.
        for _ in 0..32 {
            let length = duration(self.clip).filter(|v| v.is_finite() && *v >= 0.001)
                .ok_or_else(|| format!("{} / #{} 时长无效", self.code, self.clip))?;
            let until_end = (length - self.seconds).max(0.);
            if left < until_end || until_end <= 0.000001 && left == 0. {
                self.seconds += left;
                return Ok(None);
            }
            left -= until_end;
            self.seconds = 0.;
            if self.destination.is_none() {
                if self.loop_clips.is_empty() { return Err("稳定动作缺少循环片段".into()); }
                self.loop_index = (self.loop_index + 1) % self.loop_clips.len();
                self.clip = self.loop_clips[self.loop_index];
                continue;
            }
            if let Some((&next,rest))=self.remaining.split_first(){
                self.clip=next;
                self.remaining=rest;
                continue;
            }
            match self.destination.expect("destination checked above"){
                Destination::Local(stage)=>self.settle(stage)?,
                Destination::External(event)=>{
                    self.seconds=length;
                    return Ok(Some(event))
                }
            }
            if left == 0. { return Ok(None); }
        }
        Err("动作过渡超过单次步长上限".into())
    }
}

/// Map absolute event seconds to one role's authored frames. A shorter role
/// holds its end frame while the other role finishes; neither role is stretched.
pub fn frame_at(clip: &crate::xa::Clip, seconds: f32) -> f32 {
    (clip.start + seconds.max(0.) * 30. / clip.speed.clamp(0.25, 4.)).min(clip.end)
}

pub fn clip_duration(banks:&Banks,slot:usize)->Result<f32>{
    let [Some(a),Some(b)]=banks.clips(slot) else{return Err(error(format!("双人片段 {slot} 不完整")))};
    if [a,b].iter().any(|c|c.name.contains("空欄") || c.end<=c.start){
        return Err(error(format!("双人片段 {slot} 只有定姿或空栏")))
    }
    let seconds = |c: &crate::xa::Clip| (c.end - c.start) * c.speed.clamp(0.25, 4.) / 30.;
    let duration = seconds(a).max(seconds(b));
    if !duration.is_finite() || duration < 0.001 {
        return Err(error(format!("双人片段 {slot} 只有定姿或空栏")));
    }
    Ok(duration)
}

/// Walk the same half-cycle branches used by live input. An entrance list
/// alone cannot tell whether a downstream bank is actually reachable.
fn visit(code:&str,stage:Stage,mut add:impl FnMut(Plan)){
    let Some(ids)=loops(code,stage)else{return};
    add(Plan::local(ids,stage));
    for &current in ids{
        for (_,next) in branches(code,stage,current){add(next);}
    }
}

pub fn reachable<'a>(entries:impl IntoIterator<Item=(&'a str,usize)>)->Result<BTreeMap<&'static str,BTreeSet<usize>>>{
    let mut reached=BTreeMap::<_,BTreeSet<_>>::new();
    let mut pending=VecDeque::new();
    let mut seen=BTreeSet::new();
    for (code,slot) in entries{
        let code=bank(code)?;
        reached.entry(code).or_default().insert(slot);
        pending.push_back((code,intro_stage(code,slot)?));
    }
    while let Some((code,stage))=pending.pop_front(){
        if !seen.insert((code,stage)){continue}
        if loops(code,stage).is_none(){return Err(error(format!("无法进入 {code}/{stage:?}")))}
        visit(code,stage,|step|{
            reached.entry(code).or_default().extend(step.clips);
            let target=match step.destination{
                Destination::Local(s)=>(code,s),
                Destination::External(Event::Remote{code,stage,intro})=>{
                    if let Some(id)=intro{reached.entry(code).or_default().insert(id);}
                    (code,stage)
                }
                Destination::External(Event::Exit)=>return,
            };
            if !seen.contains(&target){pending.push_back(target);}
        });
    }
    Ok(reached)
}

fn action_slots(code:&str)->BTreeSet<usize>{
    let mut ids=BTreeSet::new();
    for stage in Stage::LOOPS{visit(code,stage,|next|ids.extend(next.clips.iter().copied()));}
    ids
}

/// Enumerate one bank without opening any archives or traversing other banks.
pub fn direct_slots(code:&str)->Result<BTreeSet<usize>>{
    let code=bank(code)?;
    let mut ids=action_slots(code);
    ids.extend(intros(code).iter().map(|&(id,_)|id));
    Ok(ids)
}

pub fn validate(code:&str,banks:&Banks)->Result<usize>{
    let ids=action_slots(bank(code)?);
    for &id in &ids{clip_duration(banks,id)?;}
    Ok(ids.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tick(machine: &mut Machine, seconds: f32) -> Option<Event> {
        machine.advance_with(seconds, |_| Some(1.)).unwrap()
    }
    fn settle(machine: &mut Machine) {
        for _ in 0..16 {
            if machine.stable() { return; }
            assert!(tick(machine, 1.01).is_none());
        }
        panic!("machine did not settle");
    }

    #[test]
    fn direct_starts_on_the_exact_half_and_prefers_a_change_over_a_finish(){
        for (code,id,stop) in [("A00",6,7),("p30",15,18),("p31",33,34),("q80",15,16)]{
            let (mut m,_)=Machine::direct(code,id,false).unwrap();
            assert_eq!((m.clip(),m.seconds(),m.stable()),(id,0.,true));
            m.command(Command::Toggle).unwrap();
            assert_eq!(m.clip(),stop);
        }
        for (code,id,stage) in [("a00",9,Stage::Secondary),("f50",8,Stage::Secondary),
            ("f50",22,Stage::Wait),("p40",14,Stage::Secondary),("q70",13,Stage::Secondary),
            ("a50",45,Stage::Prepare),("a50",44,Stage::Primary),("a10",47,Stage::EffectAfter)]{
            let (mut m,_)=Machine::direct(code,id,false).unwrap();
            assert_eq!(m.clip(),id);
            assert_eq!(tick(&mut m,1.),None);
            assert!(m.stable() && m.allows(Command::Toggle));
            assert_eq!(m.stage(),stage);
        }
        for (code,id) in [("map",1),("a00",0),("a50",29),("p10",48),("q70",31),("f00",8),("a00",usize::MAX)]{
            assert!(Machine::direct(code,id,false).is_err());
            assert!(!direct_slots(code).is_ok_and(|ids|ids.contains(&id)));
        }
    }

    #[test]
    fn direct_preserves_cross_and_exit_suffixes(){
        for (code,id,rest,event) in [
            ("a10",33,&[][..],Event::Remote{code:"p10",stage:Stage::Prepare,intro:None}),
            ("p41",21,&[30,49][..],Event::Remote{code:"a50",stage:Stage::After,intro:None}),
            ("p31",30,&[49][..],Event::Remote{code:"a30",stage:Stage::After,intro:None}),
            ("q40",31,&[][..],Event::Remote{code:"p40",stage:Stage::Wait,intro:None}),
            ("a00",36,&[37][..],Event::Exit),("q80",35,&[][..],Event::Exit),
        ]{
            let (mut m,_)=Machine::direct(code,id,false).unwrap();
            assert_eq!((m.clip(),m.stable()),(id,false));
            for &expected in rest{
                assert_eq!(tick(&mut m,1.),None);
                assert_eq!(m.clip(),expected);
            }
            assert_eq!(tick(&mut m,1.),Some(event));
        }
    }

    #[test]
    fn a00_has_stop_change_climax_and_two_part_exit() {
        let mut m = Machine::enter("a00", 42).unwrap();
        settle(&mut m);
        assert_eq!((m.stage(), m.clip()), (Stage::Primary, 5));
        tick(&mut m, 1.01);
        assert_eq!(m.clip(), 6);
        m.command(Command::Toggle).unwrap();
        assert_eq!(m.clip(), 7);
        settle(&mut m);
        assert_eq!((m.stage(), m.clip()), (Stage::Wait, 1));
        m.command(Command::Toggle).unwrap();
        settle(&mut m);
        m.command(Command::Change).unwrap();
        settle(&mut m);
        assert_eq!(m.stage(), Stage::Secondary);
        m.command(Command::Finish).unwrap();
        settle(&mut m);
        assert_eq!(m.stage(), Stage::After);
        m.command(Command::Finish).unwrap();
        assert_eq!(m.clip(), 38);
        assert!(tick(&mut m, 1.01).is_none());
        assert_eq!(m.clip(), 39);
        assert_eq!(tick(&mut m, 1.01), Some(Event::Exit));
    }

    #[test]
    fn cross_bank_waits_for_authored_connection() {
        let mut m = Machine::at("a10", Stage::Wait).unwrap();
        assert_eq!(m.crosses().count(), 2);
        m.cross(0).unwrap();
        assert_eq!(m.clip(), 32);
        assert!(tick(&mut m, 1.01).is_none());
        assert_eq!(m.clip(), 33);
        assert_eq!(tick(&mut m, 1.01), Some(Event::Remote { code:"p10",stage:Stage::Prepare,intro:None }));
        let target = Machine::at("p10", Stage::Prepare).unwrap();
        assert_eq!((target.stage(), target.clip()), (Stage::Prepare, 1));
    }

    #[test]
    fn p_and_q_prepare_is_not_an_action_loop() {
        let mut p = Machine::at("p10", Stage::Prepare).unwrap();
        p.command(Command::Toggle).unwrap();
        settle(&mut p);
        assert_eq!(p.stage(), Stage::Wait);
        p.command(Command::Toggle).unwrap();
        settle(&mut p);
        assert_eq!(p.stage(), Stage::Primary);
        p.command(Command::Change).unwrap();
        settle(&mut p);
        p.command(Command::Finish).unwrap();
        settle(&mut p);
        p.command(Command::Change).unwrap();
        settle(&mut p);
        assert_eq!(p.stage(), Stage::Deep);

        let mut q = Machine::enter("q40", 36).unwrap();
        settle(&mut q);
        assert_eq!((q.stage(), q.clip()), (Stage::Prepare, 1));
        q.command(Command::Toggle).unwrap();
        settle(&mut q);
        assert_eq!(q.stage(), Stage::Wait);
        q.command(Command::Toggle).unwrap();
        settle(&mut q);
        assert_eq!(q.stage(), Stage::Primary);
    }

    #[test]
    fn f_two_part_changes_and_after_wait_return() {
        let mut m = Machine::at("f70", Stage::Primary).unwrap();
        m.command(Command::Change).unwrap();
        assert_eq!(m.clip(), 7);
        settle(&mut m);
        assert_eq!(m.stage(), Stage::Secondary);
        m.command(Command::Finish).unwrap();
        settle(&mut m);
        assert_eq!((m.stage(), m.clip()), (Stage::After, 20));
        m.command(Command::Toggle).unwrap();
        settle(&mut m);
        assert_eq!(m.stage(), Stage::Wait);
        assert_eq!(m.crosses().count(), 2);
    }

    #[test]
    fn standing_bridges_play_on_the_destination_and_do_not_skip_preparation(){
        for (stage,id) in [(Stage::Wait,45),(Stage::After,46)]{
            let mut m=Machine::at("a00",stage).unwrap();
            let edge=m.crosses().position(|e|e.target=="a50").unwrap();
            m.cross(edge).unwrap();
            assert_eq!(tick(&mut m,0.75),None);
            assert!(m.command(Command::Toggle).is_err());
            let Some(Event::Remote{code,stage,intro})=tick(&mut m,0.25)else{panic!("missing bridge")};
            let mut next=Machine::arrive(code,stage,intro).unwrap();
            assert_eq!((next.code(),next.clip(),next.stable()),("a50",id,false));
            settle(&mut next);
            assert_eq!((next.stage(),next.clip()),(Stage::Prepare,24));
        }
        assert!(Machine::at("a00",Stage::Prepare).is_err());
        assert!(Machine::enter("a50",29).is_err());
        assert!(Machine::enter("p40",9).is_err());
    }

    #[test]
    fn both_standing_leads_stop_on_the_floor_without_selecting_a_pose(){
        for (code,slot) in [("a00",42),("f00",28),("f01",28)]{
            let mut m=Machine::enter(code,slot).unwrap();
            for _ in 0..32{
                if m.settle_entry(true).unwrap(){break}
                if let Some(event)=tick(&mut m,1.){
                    let Event::Remote{code,stage,intro}=event else{panic!("early exit")};
                    m=Machine::arrive(code,stage,intro).unwrap();
                }
            }
            for _ in 0..10{
                assert_eq!((m.code(),m.stage(),m.stable()),("a50",Stage::Prepare,true));
                assert_eq!(tick(&mut m,1.),None);
            }
        }
    }

    #[test]
    fn alignment_reaches_the_requested_side_from_either_half_and_stays_still(){
        for code in ["p10","p11","p30","p31","p40","p41","q40","q41","q70","q80"]{
            for half in [0.,1.]{
                for (command,first,edge) in [(Command::Toggle,1,4),(Command::Alternate,2,3)]{
                    let mut m=Machine::at(code,Stage::Prepare).unwrap();
                    tick(&mut m,half+0.4);
                    m.command(command).unwrap();
                    assert!(!m.stable());
                    let mut previous=m.clip();
                    while matches!(m.clip(),1|2){previous=m.clip();tick(&mut m,1.);}
                    assert_eq!((previous,m.clip()),(first,edge));
                    settle(&mut m);
                    tick(&mut m,10.);
                    assert_eq!((m.stage(),m.stable()),(Stage::Wait,true));
                }
            }
        }
    }

    #[test]
    fn endings_use_the_correct_half_and_f01_keeps_its_second_bridge(){
        for (code,first,second) in [("p30",22,23),("p31",23,22),("p41",23,22),("f01",16,15),("f40",16,15)]{
            for (half,expected) in [first,second].into_iter().enumerate(){
                let mut m=Machine::at(code,Stage::Secondary).unwrap();
                tick(&mut m,half as f32);
                m.command(Command::Finish).unwrap();
                assert_eq!(m.clip(),expected,"{code} / half {half}");
                settle(&mut m);
                assert_eq!(m.stage(),if code=="f40"{Stage::Wait}else{Stage::After});
            }
        }
        let mut m=Machine::at("f01",Stage::Primary).unwrap();
        m.command(Command::Change).unwrap();
        tick(&mut m,1.);
        assert_eq!((m.clip(),m.stable()),(8,false));
        settle(&mut m);
        m.command(Command::Finish).unwrap();
        settle(&mut m);
        assert_eq!(m.clip(),20);
        m.command(Command::Change).unwrap();
        assert_eq!(m.clip(),23);
        settle(&mut m);
        assert_eq!(m.stage(),Stage::Wait);
    }

    #[test]
    fn preparation_variants_and_additional_loops_return_to_their_actual_source(){
        let mut m=Machine::at("p40",Stage::Prepare).unwrap();
        m.command(Command::Retry).unwrap();
        assert_eq!(m.clip(),52);
        settle(&mut m);
        m.command(Command::Alternate).unwrap();
        assert!(!m.allows(Command::Toggle));
        settle(&mut m);
        assert_eq!(m.stage(),Stage::Wait);
        let mut q=Machine::at("q41",Stage::Wait).unwrap();
        q.command(Command::Change).unwrap();
        settle(&mut q);
        assert_eq!(q.clip(),2);
        for (code,stage,id) in [("a50",Stage::After,48),("a30",Stage::Prepare,51),("f51",Stage::Wait,31)]{
            let mut m=Machine::at(code,stage).unwrap();
            m.command(Command::Effect).unwrap();
            settle(&mut m);
            tick(&mut m,4.5);
            assert_eq!(m.clip(),id);
            m.command(Command::Toggle).unwrap();
            settle(&mut m);
            assert_eq!(m.stage(),stage);
        }
    }

    #[test]
    fn absolute_clock_does_not_stretch_shorter_role() {
        let clip = crate::xa::Clip { name: "test".into(), speed: 1., start: 10., end: 20. };
        assert_eq!(frame_at(&clip, 0.25), 17.5);
        assert_eq!(frame_at(&clip, 1.), 20.);
        let fast = crate::xa::Clip { speed: 2., ..clip };
        assert_eq!(frame_at(&fast, 0.5), 17.5);
    }

    #[test]
    fn pause_and_large_dt_preserve_phase_and_carry() {
        let mut m = Machine::enter("a00", 42).unwrap();
        tick(&mut m, 0.);
        assert_eq!((m.clip(), m.seconds), (42, 0.));
        tick(&mut m, 3.2);
        assert!(m.stable());
        assert_eq!(m.stage(), Stage::Primary);
        assert!(m.seconds > 0.);
    }
}
