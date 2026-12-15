//! Player-controlled layer above the authored graph. Only movement loops use
//! the wheel multiplier. Recovery, hold time and both meters use wall seconds.
use crate::{error, link_graph::{Command,Event,Machine,Stage}, motions::Banks, profile::Habits, Result};
mod steps;

pub const MIN_SPEED:f32=0.5;
pub const DEFAULT_NOTCHES:u16=24;
pub const WHEEL_TURNS:i32=5;
pub const MAX_SPEED:f32=2.5;
pub const BAND:f32=0.16;
const HOLD:f32=2.5;

#[derive(Clone,Copy,PartialEq,Eq,Debug)]
pub enum Route { Vaginal, Anal }
impl Route {
    pub fn label(self)->&'static str{match self{Self::Vaginal=>"阴道",Self::Anal=>"肛门"}}
}

/// A single, sampled frame shared by audio, effects, facial animation and HUD.
#[derive(Clone,Copy,Default,Debug)]
pub struct Pulse {
    pub code:&'static str, pub clip:usize, pub seconds:f32, pub progress:f32,
    pub dt:f32, pub active:bool, pub speed:f32, pub beat:bool,
    pub wet:f32, pub female:f32, pub male:f32, pub resonance:f32,
    pub female_peak:bool, pub male_peak:bool, pub female_recover:bool, pub male_recover:bool,
    pub female_holding:bool,
    pub route:Option<Route>,
    /// `external` identifies the playing release, not a future preference.
    pub external:bool, pub spill:Option<Route>,
}

fn internal_ending(family:u8,clip:usize)->bool{
    matches!((family,clip),(b'p',24|38)|(b'q',20))
}
impl Pulse {
    pub(crate) fn conception_event(self)->bool{
        self.dt>0. && self.male_peak && !self.external && self.route==Some(Route::Vaginal)
            && self.code.as_bytes().first().is_some_and(|&k|internal_ending(k,self.clip))
    }
}

#[derive(Clone,Copy,Debug,PartialEq)]
pub enum Control {
    Pose(Command), Cross(usize), LieDown, Insert(Route), Withdraw, Release{external:bool}, Tempo(f32), Outside(bool),
}

#[derive(Default,Debug)]
struct Meter {
    value:f32, pending:bool, remaining:f32, count:u32, peak:bool,
}
impl Meter {
    fn tick(&mut self,dt:f32,gain:f32,decay:f32,rest:f32){
        self.peak=false;
        if self.pending{return}
        if self.remaining>0.{
            self.remaining=(self.remaining-dt).max(0.);
            self.value=rest+(1.-rest)*(self.remaining/decay).min(1.);
        }else{
            self.value=(self.value+dt*gain).clamp(0.,1.);
            self.pending=self.value>=1.;
        }
    }
    fn fire(&mut self,cooldown:f32){
        if !self.pending{return}
        self.pending=false;
        self.remaining=cooldown;
        self.count+=1;
        self.peak=true;
    }
}

const FEMALE_RECOVERY:f32=4.;
const FEMALE_HOLD:f32=2.;
const MALE_RECOVERY:f32=7.;

#[derive(Clone,Copy,PartialEq,Eq)]
enum Release { None, Female, Male }
fn release(code:&str,clip:usize)->Release{
    match (code.as_bytes()[0],clip){
        (b'a',16)=>Release::Female,
        (b'f',17)|(b'p',24|30|38)|(b'q',20)=>Release::Male,
        _=>Release::None,
    }
}

struct Response {
    male:Meter, female:Meter, wet:f32, resonance:f32,
    preferred:f32, male_gain:f32, female_gain:f32, anal_gain:f32,
}
impl Response {
    fn new(model:&str,habits:&Habits)->Self{
        // Resident identity, not roster order or a per-frame RNG. The archive
        // supplies trait names, not the numerical response curves used here.
        let id=model.bytes().fold(0u32,|h,b|h.wrapping_mul(31).wrapping_add(b.to_ascii_lowercase() as u32));
        Self{male:Meter::default(),female:Meter::default(),wet:0.,resonance:0.,
            preferred:0.72+0.04*(id%7) as f32, male_gain:if habits.stimulating{1.28}else{1.},
            female_gain:if habits.sensitive{1.3}else{1.},anal_gain:if habits.anal_sensitivity{1.2}else{0.84}}
    }
    fn target(&self,route:Option<Route>)->f32{
        // Wetness follows arousal and decays slowly. It keeps the target
        // continuous through peaks and bank switches, without a wall timer.
        let warm=self.wet*(0.40+0.60*self.wet);
        self.preferred+0.96*warm-if route==Some(Route::Anal){0.08}else{0.}
    }
    fn update(&mut self,dt:f32,code:&str,clip:usize,route:Option<Route>,speed:f32){
        let moving=speed>0.;
        let error=(speed-self.target(route)).abs();
        let matched=moving && error<=BAND;
        let before=self.resonance;
        self.resonance=(before+dt*if matched{1./HOLD}else{-1.6}).clamp(0.,1.);
        let alignment=(1.-(error-BAND).max(0.)/0.55).clamp(0.,1.);
        let contact=if moving{alignment*(0.44+0.56*(before+self.resonance)*0.5)}else{0.};
        let family=code.as_bytes()[0];
        // A and F are one-sided. On P/Q an independent peak interrupts
        // movement briefly but does not commit the other actor's ending.
        let female_rate=if moving && family!=b'f'{
            let sensitivity=if route==Some(Route::Anal){self.anal_gain}else{1.};
            ((speed*0.009).min(0.014)+0.085*contact)*self.female_gain*sensitivity
        }else{-0.013};
        let male_rate=if moving && family!=b'a'{
            // About 119 s at 1x and 20 s at 2.5x before trait modifiers.
            (0.0032*speed+0.0052*speed*speed+0.008*(speed-1.35).max(0.).powi(2))*self.male_gain
        }else{-0.042};
        // A long authored climax can outlast the entire cooldown. Hold the
        // corresponding meter, not the other person's independent response.
        let playing=release(code,clip);
        let previous=self.female.value;
        self.female.tick(if playing==Release::Female{0.}else{dt},female_rate,FEMALE_RECOVERY-FEMALE_HOLD,0.29);
        // The first frozen sample must not charge the other actor. If both
        // cross together, commit the ending and cue both on the same XA.
        let independent=moving && self.female.pending && self.male.value+dt*male_rate<1.;
        self.male.tick(if playing==Release::Male || independent{0.}else{dt},male_rate,MALE_RECOVERY-1.,0.03);
        if independent{self.female.fire(FEMALE_RECOVERY);}
        let target=((previous+self.female.value)*0.55).min(1.);
        let rate=if target>self.wet{1.65}else{0.12};
        self.wet+=(target-self.wet)*(1.-(-dt*rate).exp());
    }
    fn cue(&mut self,code:&str,clip:usize){
        match release(code,clip){
            Release::Female=>self.female.fire(FEMALE_RECOVERY),
            Release::Male=>{
                self.male.fire(MALE_RECOVERY);
                self.female.fire(FEMALE_RECOVERY);
            }
            Release::None=>{}
        }
    }
}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum Intent { Rest, LieDown, Start }

pub struct Session {
    graph:Machine, intent:Option<Intent>, response:Response,
    route:Option<Route>, outside:bool, speed:f32, beat:bool, hold:f32,
    retained:Option<Route>, spill:Option<Route>, steps:steps::Trail,
}
impl Session {
    pub fn new(graph:Machine,model:&str,habits:&Habits,lie_down:bool)->Self{
        Self{graph,intent:Some(if lie_down{Intent::LieDown}else{Intent::Rest}),
            response:Response::new(model,habits),route:None,outside:false,speed:1.,beat:false,hold:0.,
            retained:None,spill:None,steps:Default::default()}
    }
    /// Start the selected XA itself, without the normal entrance's auto-stop.
    /// A committed release uses the live pending/cue/recovery path; ordinary
    /// loops, changes and post-release tails all start with neutral meters.
    pub fn direct(code:&str,slot:usize,route:Route,model:&str,habits:&Habits)->Result<Self>{
        let (graph,command)=Machine::direct(code,slot,route==Route::Anal)?;
        let route=match (graph.paired_route(),graph.stage(),command){
            (false,_,_)|(_,Stage::Intro,_)=>None,
            (_,Stage::Prepare|Stage::Wait,Some(Command::Alternate))=>Some(Route::Anal),
            (_,Stage::Prepare,Some(Command::Toggle))|(_,Stage::Wait,Some(Command::Change))=>Some(Route::Vaginal),
            (_,Stage::Prepare,_)=>None,
            _=>Some(route),
        };
        let outside=graph.code().starts_with('p') && graph.stage().moving() && !graph.stable() && command.is_none();
        let intent=graph.starts_motion().then_some(Intent::Start);
        let mut response=Response::new(model,habits);
        for id in graph.sequence(){
            let meter=match release(graph.code(),id){
                Release::Female=>&mut response.female,
                Release::Male=>&mut response.male,
                Release::None=>continue,
            };
            meter.value=1.;
            meter.pending=true;
            break
        }
        let mut s=Self{graph,intent,response,route,outside,speed:1.,beat:false,hold:0.,
            retained:None,spill:None,steps:steps::Trail::direct()};
        s.observe_stop();
        Ok(s)
    }
    pub fn graph(&self)->&Machine{&self.graph}
    pub fn female_holding(&self)->bool{self.hold>0.}
    /// Resident-only additive XA sample, independent of the paired clock.
    pub fn female_reaction(&self)->Option<(usize,f32)>{
        if !self.female_holding(){return None}
        let slot=match self.graph.code().as_bytes()[0]{
            b'a'=>16,
            b'p' if self.external()=>30,
            b'p' if self.graph.stage()==Stage::Deep=>38,
            b'p'=>24,
            b'q'=>20,
            _=>return None,
        };
        Some((slot,1.-self.hold/FEMALE_HOLD))
    }
    fn settled(&self)->bool{self.graph.stable() && self.intent.is_none()}
    pub fn ready(&self)->bool{!self.female_holding() && self.settled()}
    pub fn active(&self)->bool{self.ready() && self.graph.stage().moving()}
    pub fn pace(&self)->f32{
        if self.settled() && self.graph.stage().moving() || self.intent==Some(Intent::Start){self.speed}else{0.}
    }
    pub fn preferred(&self)->f32{self.response.target(self.route)}
    pub fn route(&self)->Option<Route>{self.route}
    pub fn outside(&self)->bool{self.outside}
    pub fn peaks(&self)->(u32,u32){(self.response.female.count,self.response.male.count)}
    pub fn retained(&self)->Option<Route>{self.retained}
    pub fn recovery(&self)->f32{self.response.male.remaining}
    pub fn choosing(&self)->bool{self.ready() && self.graph.paired_route() && self.graph.stage()==Stage::Prepare}
    pub fn can_restart(&self)->bool{self.ready() && !self.active() && self.route.is_none() && !self.graph.stage().effect()}
    pub fn female_state(&self)->&'static str{
        let m=&self.response.female;
        if m.pending || self.female_holding() || m.remaining>FEMALE_RECOVERY-FEMALE_HOLD{"高潮"}else if m.remaining>0.{"恢复"}
        else if m.value>=0.85{"临界"}else if m.value>=0.55{"高涨"}else if m.value>=0.25{"兴奋"}else{"平稳"}
    }
    pub fn male_state(&self)->&'static str{
        let m=&self.response.male;
        if m.pending{"即将射精"}else if m.remaining>MALE_RECOVERY-1.{"射精"}else if m.remaining>0.{"恢复"}
        else if m.value>=0.83{"临界"}else if m.value>=0.48{"高涨"}else{"平稳"}
    }
    fn can_start(&self)->bool{
        let m=&self.graph;
        self.ready() && !self.choosing() && !self.active() && !m.stage().effect()
            && !(m.stage()==Stage::After && m.code().starts_with('f'))
            && (m.code().starts_with('a') || self.recovery()<=0.) && m.allows(Command::Toggle)
    }
    pub fn can_adjust(&self)->bool{self.active() || self.can_start() || self.intent==Some(Intent::Start)}
    pub fn allows(&self,control:Control)->bool{
        use Control::*;
        let m=&self.graph;
        if let Tempo(value)=control{return self.can_adjust() && value.is_finite()}
        if !self.ready(){return false}
        match control{
            LieDown=>matches!(m.code(),"a00"|"f00"|"f01"),
            Insert(_)=>self.choosing() && self.recovery()<=0.,
            Withdraw=>m.paired_route() && self.route.is_some(),
            Release{..}=>m.paired_route() && self.route.is_some() && self.recovery()<=0.,
            Outside(_)=>m.code().starts_with('p') && matches!(m.stage(),Stage::Wait|Stage::Primary|Stage::Secondary),
            Cross(i)=>!self.active() && m.crosses().nth(i).is_some(),
            Pose(cmd)=>m.allows(cmd) && match cmd{
                Command::Finish=>!self.active(),
                Command::Toggle=>self.active() || m.stage().effect() || self.can_start()
                    || (m.code().starts_with('f') && m.stage()==Stage::After),
                Command::Change=>!(m.paired_route() && (m.stage()==Stage::Wait || (m.stage()==Stage::After && self.recovery()>0.))),
                Command::Alternate=>false, // only the named route controls may enter or withdraw
                _=>true,
            },
            Tempo(_)=>unreachable!(),
        }
    }
    /// Align the previewed side without committing the route or the insertion.
    pub fn aim(&mut self,route:Route,banks:&Banks)->Result<()>{
        if !self.allows(Control::Insert(route)){return Err(error("当前阶段不能选择路线"))}
        self.graph.aim(route==Route::Anal,banks)
    }
    pub fn wheel(&mut self,notches:i32,per_turn:u16)->Result<()>{
        if notches==0 || !self.can_adjust(){return Ok(())}
        // Work in detents. Repeated one-click events and a single burst must
        // reach the exact same pace, including the lowest moving tick.
        let span=WHEEL_TURNS*i32::from(per_turn.max(1));
        let current=if self.pace()==0.{-1}else{
            ((self.pace()-MIN_SPEED)*span as f32/(MAX_SPEED-MIN_SPEED)).round() as i32
        };
        let next=current.saturating_add(notches).min(span);
        let pace=if next<0{0.}else{MIN_SPEED+(MAX_SPEED-MIN_SPEED)*next as f32/span as f32};
        self.control(Control::Tempo(pace))
    }
    pub fn control(&mut self,control:Control)->Result<()>{
        use Control::*;
        if !self.allows(control){return Err(error("当前阶段不能执行此操作"))}
        match control{
            LieDown=>{self.intent=Some(Intent::LieDown);self.resolve()?;}
            Insert(route)=>{
                self.graph.command(if route==Route::Anal{Command::Alternate}else{Command::Toggle})?;
                self.route=Some(route);
            }
            Withdraw=>self.graph.withdraw(self.route==Some(Route::Anal))?,
            Release{external}=>{
                self.graph.manual_release(external,self.route==Some(Route::Anal));
                self.outside=external;
                self.response.male.value=1.;
                self.response.male.pending=true;
            }
            Outside(outside)=>self.outside=outside,
            Cross(index)=>self.graph.cross(index)?,
            Pose(cmd)=>{
                let start=(cmd==Command::Toggle && self.can_start()) ||
                    (cmd==Command::Change && self.graph.stage()==Stage::After && self.graph.code().starts_with('p'));
                self.graph.command(cmd)?;
                if start{self.intent=Some(Intent::Start);}
            }
            Tempo(value)=>{
                let speed=if value<=0.{0.}else{value.clamp(MIN_SPEED,MAX_SPEED)};
                if speed==0.{
                    if self.active(){self.graph.command(Command::Toggle)?;}
                    else if self.intent==Some(Intent::Start){self.intent=Some(Intent::Rest);}
                }else{
                    self.speed=speed;
                    if self.can_start(){self.control(Pose(Command::Toggle))?;}
                }
            }
        }
        Ok(())
    }
    fn resolve(&mut self)->Result<()>{
        if !self.graph.stable(){return Ok(())}
        if !self.graph.paired_route() || self.graph.stage()==Stage::Prepare{self.route=None;}
        if !self.graph.code().starts_with('p') || self.route.is_none(){self.outside=false;}
        if let Some(intent)=self.intent{
            if intent==Intent::Start || self.graph.settle_entry(intent==Intent::LieDown)?{self.intent=None;}
        }
        self.observe_stop();
        Ok(())
    }
    /// Install a validated destination only after the matching two models load.
    pub fn arrive(&mut self,machine:Machine,restart:bool)->Result<()>{
        if self.female_holding(){return Err(error("请等女方反应结束"))}
        if restart{self.steps=Default::default();self.retained=None;self.spill=None;}
        self.graph=machine;
        if restart || (self.intent.is_none() && self.graph.stage().moving()){self.intent=Some(Intent::Rest);}
        self.resolve()
    }
    fn external(&self)->bool{
        matches!((self.graph.code().as_bytes()[0],self.graph.clip()),(b'p',30)) ||
            self.outside && self.graph.code().starts_with('q') && matches!(self.graph.clip(),26|27)
    }
    fn cue(&mut self){
        let family=self.graph.code().as_bytes()[0];
        let clip=self.graph.clip();
        if self.external() && family==b'q'{
            self.response.male.fire(MALE_RECOVERY);
            self.response.female.fire(FEMALE_RECOVERY);
        }else{self.response.cue(self.graph.code(),clip);}
        // A simultaneous event keeps the committed ending. A direct A16
        // instead plays its original full XA and needs no second reaction.
        if self.response.female.peak && self.response.male.peak{self.hold=FEMALE_HOLD;}
        // Only a real internal peak leaves material. Never infer it from an
        // After/withdrawal slot opened in the library or from a full meter.
        if self.response.male.peak && internal_ending(family,clip){
            self.retained=self.route;
        }
        if self.retained.is_some() && matches!((family,clip),(b'p',30|41..=43|51)|(b'q',26..=28|34)){
            self.spill=self.retained.take();
        }
    }
    pub fn advance(&mut self,dt:f32,banks:&Banks)->Result<Option<Event>>{
        self.beat=false;
        self.spill=None;
        if dt<=0.{return Ok(None)}
        // Consume only unpaused reaction time. Preserve the exact loop half,
        // contact, target and partner meter; never carry this time into XA.
        let mut dt=dt;
        if self.female_holding(){
            self.response.female.peak=false;
            self.response.male.peak=false;
            let held=dt.min(self.hold);
            self.hold-=held;
            self.response.female.remaining-=held;
            dt-=held;
            if dt<=0.{return Ok(None)}
        }
        self.resolve()?;
        let moving=self.active();
        let first=self.graph.first_half();
        let speed=if moving{self.speed}else{0.};
        self.response.update(dt,self.graph.code(),self.graph.clip(),self.route,speed);
        if self.response.female.peak{
            self.hold=FEMALE_HOLD;
            return Ok(None)
        }
        if self.response.male.pending || self.response.female.pending{
            if moving{
                // At full charge the chosen ending is committed. Emit the one-shot
                // event on its XA release clip, not while playing the lead-in.
                if self.outside && self.graph.stage()!=Stage::Deep{self.graph.cross(0)?;}
                else{self.graph.command(Command::Finish)?;}
            }else{
                // Direct entry can already be on the release at the first
                // positive tick, without having crossed its leading boundary.
                self.cue();
            }
        }
        let step=if self.active(){dt*speed}else{dt};
        let event=self.graph.advance(step,banks)?;
        if event.is_none(){
            self.resolve()?;
            self.beat=self.active() && self.graph.first_half() && (!moving || !first);
            self.cue();
        }
        Ok(event)
    }
    pub fn pulse(&self,dt:f32,progress:f32)->Pulse{
        let r=&self.response;
        let active=self.active() && dt>0.;
        Pulse{code:self.graph.code(),clip:self.graph.clip(),seconds:self.graph.seconds(),progress,dt,
            active,speed:if active{self.speed}else{0.},beat:active && self.beat,wet:r.wet,
            female:r.female.value,male:r.male.value,resonance:if active{r.resonance}else{0.},
            female_peak:dt>0. && r.female.peak,male_peak:dt>0. && r.male.peak,
            female_recover:r.female.remaining>0.,male_recover:r.male.remaining>0.,route:self.route,
            female_holding:self.female_holding(),
            external:self.external(),spill:if dt>0.{self.spill}else{None}}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn response()->Response{Response::new("adult-01",&Habits::default())}
    fn play(r:&mut Response,speed:f32,frames:usize){
        for _ in 0..frames{r.update(1./60.,"p40",10,Some(Route::Vaginal),speed);}
    }
    #[test]
    fn posture_requests_do_not_choose_a_route_or_replay_a_step()->Result<()>{
        for route in [Route::Vaginal,Route::Anal]{
            let mut s=Session::direct("p10",1,route,"adult-01",&Habits::default())?;
            s.change_posture("p30")?;
            assert!(s.choosing() && s.route().is_none());
            s.control(Control::Insert(route))?;
            assert!(s.change_posture("p10").is_err());
            let mut s=Session::direct("p10",11,route,"adult-01",&Habits::default())?;
            s.wheel(9,DEFAULT_NOTCHES)?;
            let pace=s.pace();
            for target in ["p30","p11","p31","q40","q41","p10"]{
                s.change_posture(target)?;
                assert_eq!((s.graph().code(),s.graph().stage(),s.pace(),s.route()),(target,Stage::Primary,pace,Some(route)));
            }
            assert!(s.previous_step()?);
            assert!(!s.active() && s.graph().code()=="p10" && s.route()==Some(route));
        }
        Ok(())
    }

    #[test]
    fn direct_routes_respect_fixed_sides_and_leave_preparation_unselected()->Result<()>{
        for (code,withdraw,anal,vaginal) in [("p41",40,41,42),("q80",25,26,27)]{
            let open=|slot,route|Session::direct(code,slot,route,"adult-01",&Habits::default());
            for route in [Route::Anal,Route::Vaginal]{
                for id in [1,2]{
                    let s=open(id,route)?;
                    assert!(s.choosing() && s.route().is_none() && s.allows(Control::Insert(route)));
                }
                for (id,side) in [(3,Route::Anal),(4,Route::Vaginal),(5,route),(anal,Route::Anal),(vaginal,Route::Vaginal)]{
                    let s=open(id,route)?;
                    assert_eq!(s.route(),Some(side));
                    assert!(!s.ready());
                }
                let edge=if route==Route::Anal{anal}else{vaginal};
                let s=open(withdraw,route)?;
                assert_eq!(s.graph().sequence().nth(1),Some(edge));
                let mut s=open(7,route)?;
                s.control(Control::Withdraw)?;
                assert_eq!(s.graph().sequence().nth(1),Some(edge));
                let mut s=open(11,route)?;
                assert!(s.active() && s.route()==Some(route));
                s.wheel(3,DEFAULT_NOTCHES)?;
                assert_eq!(s.pace(),1.05);
                s.control(Control::Pose(Command::Toggle))?;
                assert!(!s.ready());
            }
        }
        Ok(())
    }

    #[test]
    #[ignore="requires the local JS3 installation"]
    fn aim_tracks_both_preparation_halves_without_committing_until_release()->Result<()>{
        use crate::{library::Library,links};
        let root=std::env::var("RGSN3_ROOT").unwrap_or_else(|_|crate::DEFAULT_ROOT.into());
        let lib=Library::open(std::path::Path::new(&root))?;
        let sources=links::table(&lib)?;
        for code in ["p40","q40"]{
            let banks=sources[code].load(&lib)?;
            for (route,half,edge) in [(Route::Anal,2,3),(Route::Vaginal,1,4)]{
                let mut s=Session::direct(code,3-half,route,"adult-01",&Habits::default())?;
                s.aim(route,&banks)?;
                assert!(s.choosing() && s.route().is_none() && s.peaks()==(0,0));
                assert_eq!(s.graph().clip(),half);
                assert!(s.graph().progress(&banks)?>0.99);
                s.advance(0.01,&banks)?;
                assert_eq!(s.graph().clip(),3-half);
                s.aim(route,&banks)?;
                s.control(Control::Insert(route))?;
                assert!(s.aim(route,&banks).is_err());
                s.advance(0.01,&banks)?;
                assert_eq!((s.graph().clip(),s.route()),(edge,Some(route)));
            }
        }
        Ok(())
    }

    #[test]
    #[ignore="requires the local JS3 installation"]
    fn direct_installed_slots_are_playable_and_cue_once()->Result<()>{
        use crate::{library::Library,link_graph::{clip_duration,direct_slots},links};
        let root=std::env::var("RGSN3_ROOT").unwrap_or_else(|_|crate::DEFAULT_ROOT.into());
        let lib=Library::open(std::path::Path::new(&root))?;
        let sources=links::table(&lib)?;
        assert_eq!(sources.len(),22);
        let mut count=0;
        for (code,source) in sources{
            let banks=source.load(&lib)?;
            let slots=direct_slots(&code)?;
            assert_eq!(slots,banks.ids().into_iter().filter(|&id|clip_duration(&banks,id).is_ok()).collect(),"{code}");
            count+=slots.len();
            for id in slots{
                let expected=match (code.as_bytes()[0],id){
                    (b'a',15|16)=>Some((16,true)),
                    (b'f',15..=17)=>Some((17,false)),
                    (b'p',20|21|30)=>Some((30,false)),
                    (b'p',22..=24)=>Some((24,false)),
                    (b'p',36..=38)=>Some((38,false)),
                    (b'q',18..=20)=>Some((20,false)),
                    _=>None,
                };
                let mut s=Session::direct(&code,id,Route::Anal,"adult-01",&Habits::default())?;
                assert_eq!(s.advance(0.,&banks)?,None);
                let p=s.pulse(0.,s.graph().progress(&banks)?);
                assert_eq!((p.code,p.clip,p.seconds,p.progress),(code.as_str(),id,0.,0.));
                assert!(!p.active && !p.female_peak && !p.male_peak && s.peaks()==(0,0));
                if expected.is_none(){assert_eq!((p.female,p.male),(0.,0.));}
                let mut fired=None;
                let mut exited=false;
                for i in 0..1800{
                    let event=s.advance(0.05,&banks)?;
                    let p=s.pulse(0.05,s.graph().progress(&banks)?);
                    if p.female_peak || p.male_peak{
                        assert!(fired.is_none() && p.female_peak!=p.male_peak);
                        fired=Some((p.clip,p.female_peak));
                        assert!(!s.ready() && !s.can_adjust());
                    }
                    if i==0 && expected.is_some_and(|(release,_)|release==id){assert_eq!(fired,expected);}
                    match event{
                        Some(Event::Remote{code,stage,intro})=>{
                            s.arrive(Machine::arrive(code,stage,intro)?,false)?;
                            assert_eq!((s.graph().stage(),s.ready()),(stage,true));
                            break
                        }
                        Some(Event::Exit)=>{exited=true;break}
                        None if s.ready()=>break,
                        None=>{}
                    }
                }
                assert_eq!(fired,expected,"{code} #{id}");
                if exited{continue}
                assert!(s.ready(),"{code} #{id} did not settle");
                assert!(s.can_adjust() || s.choosing() || Command::ALL.into_iter().any(|cmd|s.allows(Control::Pose(cmd))),
                    "{code} #{id} has no controls");
                if s.graph().paired_route(){
                    assert_eq!(s.route().is_none(),s.choosing(),"{code} #{id}");
                }
            }
        }
        assert_eq!(count,839);
        Ok(())
    }

    #[test]
    fn five_whole_turns_from_minimum_and_an_extra_detent_to_stop()->Result<()>{
        for per_turn in [12,24,30,48,96]{
            let steps=5*i32::from(per_turn);
            let mut s=Session::direct("p40",10,Route::Vaginal,"adult-01",&Habits::default())?;
            s.control(Control::Tempo(MIN_SPEED))?;
            let mut burst=Session::direct("q70",10,Route::Anal,"adult-01",&Habits::default())?;
            burst.control(Control::Tempo(MIN_SPEED))?;
            burst.wheel(steps-1,per_turn)?;
            for _ in 1..steps{
                let old=s.pace();s.wheel(1,per_turn)?;
                assert!(s.pace()>old && s.pace()<MAX_SPEED);
            }
            assert_eq!(s.pace(),burst.pace());
            s.wheel(1,per_turn)?;assert_eq!(s.pace(),MAX_SPEED);
            s.wheel(-steps,per_turn)?;assert_eq!(s.pace(),MIN_SPEED);
            s.wheel(-1,per_turn)?;assert!(!s.active() && s.pace()==0.);
            let mut wait=Session::direct("p10",6,Route::Vaginal,"adult-01",&Habits::default())?;
            wait.wheel(1,per_turn)?;assert_eq!(wait.pace(),MIN_SPEED);
            wait.wheel(steps,per_turn)?;assert_eq!(wait.pace(),MAX_SPEED);
        }
        Ok(())
    }
    fn follow(r:&mut Response,frames:usize){
        for _ in 0..frames{let target=r.target(Some(Route::Vaginal));play(r,target,1);}
    }
    #[test]
    fn partner_prefers_a_faster_rhythm_as_arousal_builds_and_slows_during_rest(){
        let mut r=response();let mut held=response();
        let start=r.target(Some(Route::Vaginal));
        assert!(start<1.);
        follow(&mut r,300);let middle=r.target(Some(Route::Vaginal));
        follow(&mut r,300);let warm=r.target(Some(Route::Vaginal));
        play(&mut held,start,600);
        assert!(middle>start+0.1 && warm>middle+0.3 && warm<MAX_SPEED-BAND);
        assert!(r.female.value>held.female.value && r.resonance>held.resonance);
        assert!(r.target(Some(Route::Anal))<warm);
        play(&mut r,0.,900);
        assert!(r.target(Some(Route::Vaginal))<warm);
    }
    #[test]
    fn holding_the_window_beats_max_speed_and_wetness_recedes_more_slowly(){
        let mut good=response();let mut fast=response();
        follow(&mut good,240);play(&mut fast,MAX_SPEED,240);
        assert!(good.female.value>2.*fast.female.value && good.wet>fast.wet);
        assert!(fast.male.value>2.*good.male.value && good.resonance==1.);
        let previous=(good.male.value,good.female.value,good.wet);
        play(&mut good,0.,60);
        assert!(good.male.value<previous.0 && good.female.value<previous.1 && good.resonance==0.);
        play(&mut good,0.,1500);
        assert_eq!(good.female.value,0.);assert!(good.wet<previous.2 && good.wet>0.);
    }
    #[test]
    fn female_peaks_repeat_without_auto_finishing_the_partner(){
        let mut r=response();
        let mut spikes=0;
        for _ in 0..60*25{
            follow(&mut r,1);spikes+=u32::from(r.female.peak);
            assert!(!r.male.pending && !r.male.peak);
        }
        assert_eq!(spikes,r.female.count);assert!(spikes>=2);
    }
    #[test]
    fn full_male_meter_waits_for_the_release_clip_once_then_recovers(){
        for (code,slot) in [("p40",24),("p31",30),("p10",38),("q80",20),("f50",17)]{
            let mut r=response();play(&mut r,MAX_SPEED,1200);
            assert!(r.male.pending && !r.male.peak && r.male.value==1.);
            r.cue(code,slot-1);assert!(!r.male.peak);
            r.cue(code,slot);assert!(r.male.peak);
            for _ in 0..800{r.update(1./60.,code,slot,None,0.);r.cue(code,slot);assert!(!r.male.peak);}
            assert_eq!(r.male.value,1.);
            for _ in 0..480{r.update(1./60.,code,slot+1,None,0.);r.cue(code,slot+1);assert!(!r.male.peak);}
            assert_eq!(r.male.count,1);assert_eq!(r.male.remaining,0.);assert!(r.male.value<0.05);
        }
    }
    #[test]
    fn automatic_charge_takes_minutes_at_normal_speed_but_accelerates_at_high_speed(){
        for (speed,low,high) in [(1.,115,125),(1.5,57,62),(MAX_SPEED,19,21)]{
            let mut r=response();
            play(&mut r,speed,low*60);
            assert!(!r.male.pending && r.male.value<1.);
            play(&mut r,speed,(high-low)*60);
            assert!(r.male.pending && !r.male.peak);
        }
    }

    #[test]
    fn independent_hold_freezes_both_clocks_and_rejects_controls()->Result<()>{
        // A frozen clock must not even require a clip-duration lookup.
        let banks=Banks{ax:None,sx:None};
        for (code,slot,overlay) in [("a00",5,16),("a50",11,16),("p40",11,24),("p40",16,24),
            ("p10",33,38),("q40",10,20),("q41",15,20)]{
            let mut s=Session::direct(code,slot,Route::Anal,"adult-01",&Habits::default())?;
            s.control(Control::Tempo(1.25))?;
            if s.allows(Control::Outside(true)){s.control(Control::Outside(true))?;}
            let choice=(s.route(),s.outside(),s.graph().stage(),s.pace());
            s.response.female.value=0.99999;
            s.response.male.value=0.75;
            s.advance(0.05,&banks)?;
            let start=s.pulse(0.05,0.);
            assert!(start.female_peak && !start.male_peak && start.female_holding);
            assert_eq!(start.male,0.75);
            assert_eq!(s.female_reaction(),Some((overlay,0.)));
            for _ in 0..2{
                for dt in [0.,0.5,0.]{
                    s.advance(dt,&banks)?;
                    let p=s.pulse(dt,0.);
                    assert_eq!((p.clip,p.seconds,p.male,p.wet),(slot,start.seconds,start.male,start.wet));
                    assert!(!p.female_peak && !p.male_peak && !p.active && !p.beat && p.speed==0.);
                    assert!(s.female_holding() && !s.ready() && !s.can_adjust() && s.next_step().is_none());
                    for input in [Control::Tempo(0.),Control::Withdraw,Control::Release{external:false},
                        Control::Outside(false),Control::Pose(Command::Toggle),Control::Pose(Command::Change)]{
                        assert!(s.control(input).is_err());
                    }
                    s.wheel(120,DEFAULT_NOTCHES)?;
                    assert!(s.change_posture("p30").is_err() && s.previous_step().is_err());
                }
            }
            assert_eq!(s.female_reaction(),Some((overlay,0.5)));
            s.advance(1.,&banks)?;
            assert!(s.active() && s.female_reaction().is_none() && !s.pulse(1.,0.).beat);
            assert_eq!(s.peaks(),(1,0));
            assert_eq!((s.route(),s.outside(),s.graph().stage(),s.pace()),choice);
        }
        Ok(())
    }

    #[test]
    fn traits_and_cadence_are_stable_across_reload_and_frame_rates(){
        let mut base=response();let mut reloaded=Response::new("ADULT-01",&Habits::default());
        let mut other=Response::new("adult-02",&Habits{stimulating:true,sensitive:true,anal_sensitivity:true,..Default::default()});
        assert_eq!(base.preferred,reloaded.preferred);assert_ne!(base.preferred,other.preferred);
        let route=Some(Route::Anal);let speed=base.target(route);
        for _ in 0..360{base.update(1./60.,"q40",10,route,speed);}
        for _ in 0..90{reloaded.update(1./15.,"q40",10,route,speed);other.update(1./15.,"q40",10,route,speed);}
        assert!((base.female.value-reloaded.female.value).abs()<0.001);
        assert!((base.male.value-reloaded.male.value).abs()<0.001);
        assert!(other.female.value>base.female.value && other.male.value>base.male.value);
    }
    #[test]
    fn ordinary_controls_cannot_pick_an_entrance_or_skip_the_threshold(){
        for code in ["p41","q70"]{
            let mut s=Session::new(Machine::at(code,Stage::Prepare).unwrap(),"adult-01",&Habits::default(),false);
            s.resolve().unwrap();s.wheel(18,DEFAULT_NOTCHES).unwrap();
            for cmd in [Command::Toggle,Command::Alternate,Command::Change]{assert!(!s.allows(Control::Pose(cmd)));}
            assert!(s.choosing() && s.route().is_none());
            s.control(Control::Insert(Route::Anal)).unwrap();assert!(!s.ready());
            assert!(!s.allows(Control::Withdraw) && !s.allows(Control::Insert(Route::Vaginal)));
        }
    }
    #[test]
    #[ignore="requires the local JS3 installation"]
    fn simultaneous_hold_does_not_replace_or_replay_the_committed_ending()->Result<()>{
        use crate::{library::Library,links};
        let root=std::env::var("RGSN3_ROOT").unwrap_or_else(|_|crate::DEFAULT_ROOT.into());
        let lib=Library::open(std::path::Path::new(&root))?;
        let sources=links::table(&lib)?;
        for (code,slot,release) in [("p40",15,24),("p30",16,30),("p10",33,38),("q41",14,20)]{
            let banks=sources[code].load(&lib)?;
            let mut s=Session::direct(code,slot,Route::Vaginal,"adult-01",&Habits::default())?;
            if release==30{s.control(Control::Outside(true))?;}
            s.response.female.value=0.99999;
            s.response.male.value=0.99999;
            for _ in 0..10{
                s.advance(0.05,&banks)?;
                if s.female_holding(){break}
                assert_eq!(s.peaks(),(0,0));
            }
            let peak=s.pulse(0.05,0.);
            assert!(peak.female_peak && peak.male_peak && peak.female_holding && !peak.active);
            assert_eq!(s.female_reaction(),Some((release,0.)));
            assert_eq!(peak.clip,release);
            for dt in [0.5,0.,1.,0.5]{
                s.advance(dt,&banks)?;
                let p=s.pulse(dt,0.);
                assert!(!p.female_peak && !p.male_peak && !p.beat && !p.active);
                assert_eq!((p.clip,p.seconds),(release,peak.seconds));
            }
            s.advance(0.125,&banks)?;
            assert!(!s.female_holding() && !s.ready() && !s.active());
            assert_eq!((s.peaks(),s.graph().clip(),s.graph().seconds()),((1,1),release,peak.seconds+0.125));
        }
        Ok(())
    }

    #[test]
    fn simultaneous_peaks_are_emitted_together_and_never_replayed_during_pause(){
        let mut r=response();
        r.female.value=0.9999;r.male.value=0.9999;
        let target=r.preferred;
        r.update(0.05,"q40",10,Some(Route::Vaginal),target);
        assert!(r.female.pending && r.male.pending);
        r.cue("q40",19);
        assert_eq!((r.female.count,r.male.count),(0,0));
        r.cue("q40",20);
        assert!(r.male.peak && r.female.peak);
        for _ in 0..30{
            r.update(0.05,"q40",20,Some(Route::Vaginal),0.);
            r.cue("q40",20);
            assert!(!r.male.peak && !r.female.peak);
            assert_eq!((r.female.count,r.male.count),(1,1));
        }
    }
}
