//! One root transform and one XA clock for both actors. The session owns the
//! decisions and thresholds; neither the HUD nor the renderer advances a pose.
use super::*;
use glam::{Mat4,Quat};
use rgsn3::{audio::Sounds,duet::LinkedExit,link_effects::LinkEffects,
    link_graph::{self,Command,Event,Machine,Stage as LinkStage},links::{self,Link},nav::{Nav,yaw},
    rhythm::{Control,Pulse,Route,Session,BAND,MAX_SPEED}};
use std::collections::BTreeMap;
use crate::app::mushroom::{self,Gesture,Zone};
#[path="linked_space.rs"] mod space;

#[derive(Clone,Copy)]
enum Choice { Input(Control), Entry(usize), Drag(Gesture), Posture(&'static str) }

// Only free-standing and floor poses: a chair must come from the map.
const POSTURES:[(&str,&str);8]=[
    ("p10","站起来"),("p30","请她跪下"),("p11","站立抱起"),("p31","跪坐抱起"),
    ("p40","仰卧"),("p41","抱坐"),("q40","由她主动"),("q41","反向坐姿"),
];

// P leaves the paired bank after the release. Q returns to its preparation
// loop and clears `external` and the route on the very frame it separates.
#[derive(Default,Clone,Copy,PartialEq,Debug)]
enum ReleaseWindow { #[default] Idle, Withdrawing, Open(f64) }

impl ReleaseWindow {
    fn advance(&mut self,p:Pulse,blended:bool,taps:usize)->usize{
        if p.dt<=0.{return 0}
        let family=p.code.as_bytes().first();
        if *self==Self::Idle && p.male_peak && p.external && matches!((family,p.clip),(Some(b'p'),30)|(Some(b'q'),26|27)){
            *self=Self::Withdrawing;
        }
        if *self==Self::Idle || p.female_holding{return 0}
        let separated=match (family,p.clip){
            (Some(b'p'),30|49)=>true,
            (Some(b'q'),26|27)=>p.progress>=1.,
            (Some(b'q'),1|2)=>p.route.is_none(),
            _=>{*self=Self::Idle;return 0}
        };
        if !blended || !separated{return 0}
        if let Self::Open(left)=self{
            *left-=f64::from(p.dt);
            if *left<=0.{*self=Self::Idle;return 0}
            taps
        }else{
            *self=Self::Open(5.);
            // No input from the withdrawal frame belongs to the new window.
            1
        }
    }
}

pub(crate) struct Linked {
    loaded:Loaded,
    pub(crate) partner:usize,
    root:Mat4,
    direct:bool,
    first_frame:bool,
    mushroom:mushroom::Mushroom,
    release:ReleaseWindow,
    queued:Option<Gesture>,
    talking:bool,
    resident_scale:Mat4,
    sources:BTreeMap<String,Source>,
    pub(crate) session:Session,
    pub(crate) pulse:Pulse,
    effects:LinkEffects,
    lower:f32,
    elapsed:f32,
    clock:f32,
    wheel:f32,
    closing:bool,
    candidates:Vec<Link>,
    index:Option<usize>,
    pause:bool,
    error:String,
    previous:Option<[Vec<Mat4>;2]>,
}

fn centre(a:Vec3,b:Vec3)->Vec3{(a+b)*0.5}
fn hips(a:&Object,p:&Object)->Result<(Vec3,Vec3)>{
    let n=a.rig.joint_position("a01_j_hip_01").ok_or_else(||error("住户根骨骼缺失"))?;
    let s=p.rig.joint_position("s01_j_hip_01").ok_or_else(||error("玩家根骨骼缺失"))?;
    Ok((n,s))
}
fn exit_pose(code:&str)->LinkedExit{
    match code{
        "a30"|"a40"|"a50"=>LinkedExit::PlayerStandNpcRest,
        "f40"|"f50"|"f51"|"f90"|"q40"|"q41"=>LinkedExit::PlayerRest,
        "f70"|"q70"|"q80"=>LinkedExit::PlayerSit,
        _=>LinkedExit::StandBoth,
    }
}

impl Linked {
    pub(crate) fn start(lib:&Library,stage:&Stage,w:&World,nav:&Nav,lie_down:bool)->Result<Self>{
        let h=w.hug.ok_or_else(||error("请先进入双人动作"))?;
        if !w.residents[h.partner].who.can_date_player(&w.player){return Err(error("当前住户仅支持日常互动"))}
        if lie_down && !links::can_lie_down(h){return Err(error("当前姿势没有卧姿连接"))}
        let sources=links::table(lib)?;
        let candidates=links::routes(h).iter().filter(|(code,_)|sources.contains_key(*code))
            .map(|&(code,slot)|Link::find(&sources,code,slot)).collect::<Result<Vec<_>>>()?;
        let first=candidates.first().ok_or_else(||error("当前姿势没有对应的扩展入口"))?;
        let (loaded,machine,root,resident_scale)=Self::entry(lib,stage,w,nav,h.partner,first,lie_down)?;
        let n=&w.residents[h.partner];
        let session=Session::new(machine,&n.look.model,&n.habits,lie_down);
        let pulse=session.pulse(0.,0.);
        Ok(Self{loaded,partner:h.partner,root,resident_scale,sources,session,pulse,effects:LinkEffects::default(),
            direct:false,first_frame:false,mushroom:Default::default(),release:ReleaseWindow::Idle,queued:None,talking:false,
            lower:0.,elapsed:0.,clock:0.,wheel:0.,closing:false,candidates,index:Some(0),pause:false,error:String::new(),previous:None})
    }

    pub(super) fn direct(lib:&Library,stage:&Stage,w:&World,code:&str,slot:usize,route:Route)->Result<Self>{
        let partner=w.hug.map_or(w.selected,|h|h.partner);
        let n=w.residents.get(partner).ok_or_else(||error("请先选择住户"))?;
        if !n.who.can_date_player(&w.player){return Err(error("当前住户仅支持日常互动"))}
        let sources=links::table(lib)?;
        let source=sources.get(code).ok_or_else(||error(format!("缺少动作组 {code}")))?;
        let mut loaded=Loaded::load(source,stage,lib,&n.look,true)?;
        link_graph::validate(code,&loaded.banks)?;
        link_graph::clip_duration(&loaded.banks,slot)?;
        let session=Session::direct(code,slot,route,&n.look.model,&n.habits)?;
        let pulse=session.pulse(0.,0.);
        let resident_scale=Mat4::from_scale(Vec3::new(n.look.width,n.look.height,n.look.width));
        let root=Mat4::from_translation(w.player.return_to.unwrap_or(w.player.pos));
        let [Some(a),Some(p)]=&mut loaded.objects else{return Err(error("缺少双人模型"))};
        for (obj,world) in [(a,root*resident_scale),(p,root)]{
            obj.world=world;
            obj.motion.clip=slot;
            obj.motion.time_override=obj.bank.as_ref().map(|b|b.clips[slot].start);
            obj.sample();
        }
        Ok(Self{loaded,partner,root,resident_scale,sources,session,pulse,effects:LinkEffects::default(),
            direct:true,first_frame:true,mushroom:Default::default(),release:ReleaseWindow::Idle,queued:None,talking:false,
            lower:1.,elapsed:0.32,clock:0.,wheel:0.,closing:false,candidates:vec![],index:None,pause:false,error:String::new(),previous:None})
    }

    fn entry(lib:&Library,stage:&Stage,w:&World,nav:&Nav,i:usize,link:&Link,lie_down:bool)->Result<(Loaded,Machine,Mat4,Mat4)>{
        let (p,a)=stage.pair_objects(i).ok_or_else(||error("等待角色载入"))?;
        let look=&w.residents[i].look;
        let resident_scale=Mat4::from_scale(Vec3::new(look.width,look.height,look.width));
        let mut loaded=Loaded::load(&link.source,stage,lib,look,true)?;
        link.validate(&loaded.banks)?;
        let machine=link.machine()?;
        if w.hug.is_some_and(|h|h.reclining && h.kind==rgsn3::duet::Embrace::BedFront){
            // The near-coincident hips in AX/SX 114 are not a reliable yaw
            // reference. A40 #42 starts in AX 114's own frame.
            let yaw=w.residents[i].who.yaw;
            let root=Mat4::from_rotation_translation(Quat::from_rotation_y(yaw),a.world.w_axis.truncate());
            return Ok((loaded,machine,root,resident_scale))
        }
        if w.hug.is_some_and(|h|h.kind.seated()){
            let root=space::seated_entry(nav,&w.player,stage.seat,&link.code,look.width)?;
            return Ok((loaded,machine,root,resident_scale))
        }
        let (na,sp)=hips(a,p)?;
        let [Some(a),Some(p)]=&mut loaded.objects else{return Err(error("缺少双人模型"))};
        a.world=resident_scale;
        for obj in [&mut *a,&mut *p]{
            obj.motion.clip=machine.clip();
            obj.motion.seconds=0.;
            obj.motion.time_override=obj.bank.as_ref().map(|b|b.clips[machine.clip()].start);
            obj.sample();
        }
        let (na0,sp0)=hips(a,p)?;
        let rot=Quat::from_rotation_y(yaw(na-sp)-yaw(na0-sp0));
        // Hip heights vary with the pose and edited stature. The surface
        // under the player, not the midpoint of two hips, defines world Y.
        let at=(centre(na,sp)-rot*centre(na0,sp0)).with_y(crate::stage::pose_height(&w.player));
        let root=Mat4::from_rotation_translation(rot,at);
        if !root.is_finite(){return Err(error("双人根变换无效"))}
        let root=if w.player.activity.fixed(){root}else{space::place(nav,root,look.width,lie_down)?};
        Ok((loaded,machine,root,resident_scale))
    }

    fn switch(&mut self,loaded:Loaded,machine:Machine,index:Option<usize>)->Result<()>{
        if matches!(machine.code(),"a00"|"f00"|"f01"){self.lower=0.;}
        self.session.arrive(machine,index.is_some())?;
        self.replace_actors(loaded,index)
    }

    fn replace_actors(&mut self,loaded:Loaded,index:Option<usize>)->Result<()>{
        let [Some(a),Some(s)]=&self.loaded.objects else{return Err(error("连接前的双人姿态不完整"))};
        self.previous=Some([a.rig.matrices.clone(),s.rig.matrices.clone()]);
        self.loaded=loaded;
        self.release=ReleaseWindow::Idle;
        self.elapsed=0.;self.wheel=0.;self.index=index;
        Ok(())
    }

    fn change_pose(&mut self,code:&'static str,lib:&Library,stage:&Stage,w:&World,nav:&Nav)->Result<()>{
        if !self.session.ready(){return Err(error("请等过渡动作结束"))}
        let source=self.sources.get(code).ok_or_else(||error("当前资源没有这个姿势"))?;
        let standing=matches!(code,"p10"|"p11");
        let look=&w.residents[self.partner].look;
        let root=if self.direct || w.player.activity==Activity::Rest{self.root}
            else if space::on_seat(self.session.graph().code()){space::leave_seat(nav,&w.player,look.width,!standing)?}
            else{space::place(nav,self.root,look.width,!standing)?};
        let loaded=Loaded::load(source,stage,lib,look,true)?;
        link_graph::validate(code,&loaded.banks)?;
        self.session.change_posture(code)?;
        self.replace_actors(loaded,None)?;
        self.root=root;
        self.talking=false;
        Ok(())
    }

    fn preparation(&self)->Option<usize>{
        if !self.session.ready() || self.session.recovery()>0. || self.session.active(){return None}
        self.session.graph().crosses().position(|e|e.target_stage==LinkStage::Prepare && e.target.starts_with(['p','q']))
    }

    fn commit_drag(&mut self,route:Route)->Result<()>{
        self.session.aim(route,&self.loaded.banks)?;
        self.session.control(Control::Insert(route))
    }

    fn choose(&mut self,choice:Choice,lib:&Library,stage:&Stage,w:&World,nav:&Nav)->Result<()>{
        self.error.clear();
        self.mushroom.reset();
        self.queued=None;
        match choice{
            Choice::Posture(code)=>self.change_pose(code,lib,stage,w,nav)?,
            Choice::Drag(action) if !self.session.ready()=>{
                // One pending decision at most. A backward gesture during a
                // route change cancels the pending insertion, not the bridge.
                self.queued=Some(action);
            }
            Choice::Drag(Gesture::Insert(route))=>{
                if let Some(i)=self.preparation(){
                    self.session.control(Control::Cross(i))?;
                    self.queued=Some(Gesture::Insert(route));
                }else{self.commit_drag(route)?;}
            }
            Choice::Drag(Gesture::Previous)=>{
                if !self.session.previous_step()?{self.closing=true;}
            }
            Choice::Drag(action)=>{
                let control=match action{
                    Gesture::Next=>self.session.next_step().ok_or_else(||error("恢复后可继续动作"))?,
                    Gesture::Inside|Gesture::Outside=>Control::Release{external:action==Gesture::Outside},
                    Gesture::Withdraw=>Control::Withdraw,
                    _=>unreachable!(),
                };
                self.choose(Choice::Input(control),lib,stage,w,nav)?;
            }
            Choice::Input(control)=>{
                if matches!(control,Control::Release{..}) && self.session.recovery()>0.{
                    return Err(error("男方恢复中，仍可后拖拔出"))
                }
                let lower=matches!(control,Control::LieDown) || matches!(control,Control::Cross(i)
                    if self.session.graph().crosses().nth(i).is_some_and(|edge|edge.target=="a50"));
                if lower && !self.direct && !w.player.activity.fixed(){
                    let adjusted=space::place(nav,self.root,w.residents[self.partner].look.width,true)?;
                    if adjusted!=self.root{
                        let [Some(a),Some(p)]=&self.loaded.objects else{return Err(error("双人姿态不完整"))};
                        self.previous=Some([a.rig.matrices.clone(),p.rig.matrices.clone()]);
                        self.root=adjusted;self.elapsed=0.;
                    }
                }
                let blend=matches!(control,Control::Release{..}) ||
                    (control==Control::Withdraw && self.session.graph().stage()!=LinkStage::Wait);
                self.session.control(control)?;
                if blend{
                    let [Some(ax),Some(sx)]=&self.loaded.objects else{return Err(error("双人姿态不完整"))};
                    self.previous=Some([ax.rig.matrices.clone(),sx.rig.matrices.clone()]);
                    self.elapsed=0.;
                }
            }
            Choice::Entry(index)=>{
                let (loaded,machine,root,scale)=Self::entry(lib,stage,w,nav,self.partner,&self.candidates[index],false)?;
                self.switch(loaded,machine,Some(index))?;
                self.root=root;self.resident_scale=scale;self.lower=0.;
                self.effects=LinkEffects::default();
            }
        }
        self.release=ReleaseWindow::Idle;
        Ok(())
    }

    fn tick(&mut self,lib:&Library,stage:&Stage,w:&mut World,nav:&Nav,dt:f32)->Result<bool>{
        match self.session.advance(dt,&self.loaded.banks)?{
            Some(Event::Remote{code,stage:next,intro})=>{
                // Machine parks an external edge on its last frame until
                // arrive(). Keep both actors for late clicks and their flight,
                // without retiming the withdrawal, recovery or effects clock.
                let m=self.session.graph();
                if self.loaded.contact.is_some() && m.code().starts_with('p') && m.clip()==49
                    && (self.release!=ReleaseWindow::Idle || self.effects.has_jets()){return Ok(true)}
                let source=self.sources.get(code).ok_or_else(||error(format!("缺少连接目标 {code}")))?;
                let machine=Machine::arrive(code,next,intro)?;
                let loaded=Loaded::load(source,stage,lib,&w.residents[self.partner].look,true)?;
                link_graph::validate(code,&loaded.banks)?;
                link_graph::clip_duration(&loaded.banks,machine.clip())?;
                self.switch(loaded,machine,None)?;
            }
            Some(Event::Exit)=>{
                if !self.direct && !self.session.graph().rising(){space::finish(w,nav,self.root,exit_pose(self.session.graph().code()));}
                return Ok(false)
            }
            None=>{}
        }
        if self.session.ready(){
            if let Some(action)=self.queued.take(){
                if let Err(e)=self.choose(Choice::Drag(action),lib,stage,w,nav){self.error=e.to_string();}
            }else if let Some(route)=self.mushroom.aim().filter(|&r|self.session.allows(Control::Insert(r))){
                self.session.aim(route,&self.loaded.banks)?;
            }
        }
        Ok(true)
    }

    /// Follow the hips through the standing-to-floor bridge without changing
    /// the user's orbit, or moving the simulation positions of either actor.
    pub(crate) fn camera(&self,orbit:&Orbit,mut camera:Camera,nav:&Nav,clip:bool)->Camera{
        if self.lower==0. || orbit.first_person || orbit.watch{return camera}
        if let Some((_,a,p))=self.pick_objects(){
            if let Ok((n,s))=hips(a,p){
                let focus=centre(n,s)+Vec3::Y*1.5;
                camera.focus=camera.focus.lerp(focus,self.lower);
                let pitch=if self.direct{orbit.pitch}else{(orbit.pitch+self.lower*0.64).clamp(-1.15,1.36)};
                let view=forward(orbit.yaw)*pitch.cos()-Vec3::Y*pitch.sin();
                let eye=camera.focus-view*orbit.distance;
                camera.eye=if clip && !self.direct{nav.camera(camera.focus,eye)}else{eye};
                if self.direct{camera.inside=true;camera.hour=12.;}
            }
        }
        camera
    }

    pub(crate) fn state(&self)->(&'static str,usize,LinkStage,bool){
        let m=self.session.graph();
        (m.code(),m.clip(),m.stage(),self.session.ready())
    }
    pub(crate) fn pick_objects(&self)->Option<(usize,&Object,&Object)>{
        Some((self.partner,self.loaded.objects[0].as_ref()?,self.loaded.objects[1].as_ref()?))
    }
    pub(crate) fn apply_clothing(&mut self,stage:&Stage,w:&World){
        if let Some(object)=self.loaded.objects[0].as_mut(){
            object.apply_style(&stage.gpu.queue,&w.residents[self.partner].look);
        }
    }

    pub(crate) fn dragging(&self)->bool{self.mushroom.held()}
    pub(in crate::app) fn gesture_enabled(&self)->bool{!self.closing && !self.pause && !self.session.female_holding()}
    fn zone(&self)->Zone{
        if self.session.route().is_some(){Zone::Hip}
        else if self.session.choosing() || self.preparation().is_some(){Zone::Choose}
        else{Zone::Step}
    }

    pub(in crate::app) fn taps(&mut self,ctx:&Context,stage:&Stage,camera:Option<Camera>,mut sample:Option<(egui::Pos2,bool)>)->usize{
        if !matches!(self.release,ReleaseWindow::Open(_)){return 0}
        let Some(camera)=camera.filter(|_|self.gesture_enabled())else{self.mushroom.reset();return 0};
        let [Some(ax),Some(sx)]=&self.loaded.objects else{return 0};
        let screen=ctx.screen_rect();
        ctx.input(|i|self.mushroom.taps(i,|pos|{
            // Reuse the ordinary clothing/orbit ray, but not for a second
            // pointer event at a different position in the same frame.
            if let Some((_,hit))=sample.filter(|(at,_)|*at==pos){return hit}
            let hit=Game::pick_at(stage,camera,screen,pos,Some((self.partner,ax,sx)));
            let hip=matches!(hit,Some(SceneHit::Player(point)) if mushroom::hip(point,sx));
            sample=Some((pos,hip));
            hip
        }))
    }

    pub(in crate::app) fn draw_cursor(&self,ctx:&Context,hip:bool,stage:&Stage,camera:Camera,show_player:bool){
        if !self.gesture_enabled() || !show_player || self.release==ReleaseWindow::Withdrawing{return}
        if let ReleaseWindow::Open(left)=self.release{
            let tenths=(left*10.).ceil() as u8;
            if hip || self.dragging(){
                self.mushroom.draw(ctx,self.pulse,self.clock,Zone::Release(tenths),hip);
            }else if let Some(pair)=self.pick_objects(){
                // The animated hip can move away from the pointer during
                // withdrawal. Hint at a visible landmark, never through a wall.
                let [w,h]=stage.gpu.size();
                let aspect=w as f32/h as f32;
                for joint in ["s01_j_siril_02","s01_j_sirir_02"]{
                    let Some(at)=pair.2.rig.joint_position(joint).and_then(|p|camera.screen(p,aspect))else{continue};
                    let (o,d)=camera.ray(at,aspect);
                    if matches!(stage.pick(o,d,Some(pair)),Some(SceneHit::Player(p)) if mushroom::hip(p,pair.2)){
                        let rect=ctx.screen_rect();
                        mushroom::release_hint(ctx,rect.min+egui::vec2(at.x*rect.width(),at.y*rect.height()),tenths);
                        break
                    }
                }
            }
        }else if hip || self.dragging(){
            let zone=if ctx.input(|i|i.modifiers.shift){Zone::Step}else{self.zone()};
            self.mushroom.draw(ctx,self.pulse,self.clock,zone,hip);
        }
    }

    fn input(&mut self,ctx:&Context,orbit:&mut Orbit,pointer:PointerInput,dt:f32)->Option<Choice>{
        use Control::*;
        let busy=ctx.is_pointer_over_area() || ctx.is_using_pointer();
        ctx.input(|i|{
            let press=|key|i.events.iter().any(|event|matches!(event,
                egui::Event::Key{key:k,pressed:true,repeat:false,..} if *k==key));
            if press(Key::Num1){self.mushroom.reset();}
            if press(Key::G) || self.talking && press(Key::Escape){
                self.talking=!self.talking;self.mushroom.reset();return None
            }
            if [Key::J,Key::Escape,Key::W,Key::A,Key::S,Key::D].into_iter().any(press) || (self.direct && press(Key::F7)){
                self.mushroom.reset();self.closing=true;return None
            }
            if press(Key::Space){self.mushroom.reset();self.pause=!self.pause;return None}
            let zoom=i.key_down(Key::PageUp) as i32-i.key_down(Key::PageDown) as i32;
            if zoom!=0{orbit.rotate(0.,0.,zoom as f32*dt*510.);}
            let enabled=(!busy || self.mushroom.held()) && self.gesture_enabled();
            if self.release==ReleaseWindow::Idle{
                if let Some(action)=self.mushroom.input(i,enabled,self.zone(),pointer.hip){return Some(Choice::Drag(action))}
            }
            if !busy{
                let ptr=&i.pointer;
                if ptr.secondary_down() && ptr.is_decidedly_dragging(){
                    orbit.rotate(ptr.delta().x*0.005,ptr.delta().y*0.005,0.);
                }else if pointer.rotation!=egui::Vec2::ZERO{
                    orbit.rotate(pointer.rotation.x,pointer.rotation.y,0.);
                }
                if i.modifiers.ctrl{orbit.rotate(0.,0.,i.raw_scroll_delta.y);}
            }
            if self.pause || self.session.female_holding(){return None}
            let mouse=!busy && !i.modifiers.ctrl;
            let toggle=mouse && (i.pointer.button_clicked(egui::PointerButton::Middle) || (self.elapsed>0.28 && i.pointer.secondary_clicked()));
            let stop=mouse && i.pointer.primary_clicked() && !pointer.clothing_click && self.session.active();
            if press(Key::R) && self.session.route().is_some() && self.release==ReleaseWindow::Idle{return Some(Choice::Drag(Gesture::Withdraw))}
            let action=if press(Key::V){Some(Insert(Route::Vaginal))}
                else if press(Key::B){Some(Insert(Route::Anal))}
                else if press(Key::Enter) && self.session.allows(LieDown){Some(LieDown)}
                else if press(Key::Enter) && self.session.graph().code()=="a50"{Some(Cross(0))}
                else if press(Key::X){Some(Cross(usize::from(i.modifiers.shift)))}
                else if press(Key::F) || toggle || stop{Some(Pose(Command::Toggle))}
                else if press(Key::Z){Some(Pose(Command::Change))}
                else if press(Key::C) || press(Key::E){Some(Pose(Command::Finish))}
                else{None};
            if let Some(c)=action{return self.session.allows(c).then_some(Choice::Input(c))}
            if mouse && self.session.can_adjust(){
                for event in &i.events{
                    if let egui::Event::MouseWheel{unit,delta,modifiers}=event{
                        if !modifiers.ctrl{self.wheel+=wheel_lines(*unit,delta.y);}
                    }
                }
                let notches=self.wheel.trunc() as i32;
                if notches!=0{
                    self.wheel-=notches as f32;
                    if let Err(e)=self.session.wheel(notches,pointer.wheel_notches){self.error=e.to_string();}
                }
            }else{self.wheel=0.;}
            None
        })
    }

    pub(in crate::app) fn frame(&mut self,ctx:&Context,lib:&Library,stage:&mut Stage,w:&mut World,orbit:&mut Orbit,camera:&Camera,
        dt:f32,pointer:PointerInput,audio:&mut Sounds,volumes:[f32;3],nav:&Nav,hud:bool,panel:bool,player_view:PlayerView)->bool{
        if !self.direct && !w.hug.is_some_and(|h|h.partner==self.partner){return false}
        let taps=pointer.taps;
        if !self.closing{
            let key=if dt>0.{self.input(ctx,orbit,pointer,dt)}else{self.mushroom.reset();None};
            let name=&w.residents[self.partner].who.name;
            let clicked=if panel{self.panel(ctx,name)}else{None};
            let request=if hud || self.talking{self.communication(ctx,name)}else{None};
            if let Some(input)=request.or(clicked).or(key).filter(|_|self.gesture_enabled() && dt>0.){
                if let Err(e)=self.choose(input,lib,stage,w,nav){self.error=e.to_string();}
            }
            if !panel && (self.pause || !self.error.is_empty() || hud && self.session.female_holding()){
                egui::Area::new("linked-note".into()).anchor(egui::Align2::CENTER_TOP,[0.,22.]).interactable(false).show(ctx,|ui|{
                    egui::Frame::popup(ui.style()).show(ui,|ui|{
                        if self.pause{ui.label("已暂停 · 空格继续");}
                        else if self.session.female_holding(){ui.label("女方高潮 · 暂歇，稍后自动继续");}
                        if !self.error.is_empty(){ui.colored_label(Color32::LIGHT_RED,&self.error);}
                    });
                });
            }
        }
        let mut step=if std::mem::take(&mut self.first_frame) || self.pause || self.closing{0.}else{dt};
        if self.pause || self.closing{self.mushroom.reset();}
        if self.closing{
            self.release=ReleaseWindow::Idle;
            if self.direct{return false}
            self.elapsed=(self.elapsed-dt).max(0.);
            if self.elapsed==0.{return false}
        }else{self.elapsed=(self.elapsed+step).min(0.32);}
        if step>0.{
            match self.tick(lib,stage,w,nav,step){
                Ok(false)=>return false,
                Ok(true)=>self.clock+=step,
                Err(e)=>{self.error=e.to_string();self.pause=true;step=0.;}
            }
        }
        if self.session.female_holding(){
            self.queued=None;
            self.mushroom.reset();
            self.wheel=0.;
        }
        let base=if self.direct{None}else{
            let Some((p,a))=stage.pair_objects(self.partner)else{return false};
            Some([&a.rig.matrices,&p.rig.matrices])
        };
        let weight=self.elapsed/0.32;let blend=weight*weight*(3.-2.*weight);
        let progress=match self.session.graph().progress(&self.loaded.banks){Ok(v)=>v,Err(e)=>{self.error=e.to_string();0.}};
        self.pulse=self.session.pulse(step,progress);
        let pulse=self.pulse;
        let rising=self.session.graph().rising();
        let paired=self.loaded.contact.is_some();
        let shots=if paired{
            let before=self.release;
            let shots=self.release.advance(pulse,weight>=1.,taps);
            if std::mem::discriminant(&before)!=std::mem::discriminant(&self.release){
                self.mushroom.reset();
                self.queued=None;
            }
            shots
        }else{0};
        w.contact_marks(self.partner,if paired && pulse.external{Pulse{external:false,..pulse}}else{pulse});
        w.residents[self.partner].who.marks.dry(step);
        audio.tick_link(lib,w,self.partner,pulse,volumes);
        if self.direct{self.lower=1.;}
        else if self.closing{
            self.lower=self.lower.min(blend);
        }else if pulse.code=="a50" && matches!(pulse.clip,45|46){
            let t=if rising{1.-progress}else{progress};
            self.lower=t*t*(3.-2.*t);
        }else if matches!(pulse.code,"a30"|"p30"|"p31"|"p40"|"p41"|"q40"|"q41"){
            self.lower=(self.lower+step/0.32).min(1.);
        }else if matches!(pulse.code,"a10"|"p10"|"p11"){
            self.lower=(self.lower-step/0.32).max(0.);
        }else if self.lower>0.{self.lower=1.;}
        let [Some(ax),Some(sx)]=&mut self.loaded.objects else{return false};
        sx.player_view=player_view;
        sx.player_undressed=w.player_undressed;sx.player_detail_hidden=w.player_detail_hidden;
        if step>0.{
            let mouth=audio.speaker().filter(|(i,_)|*i==self.partner).map_or(0.,|(_,level)|level);
            expression(ax,self.clock,pulse,mouth);
        }
        ax.skin_response(&stage.gpu.queue,pulse.wet,pulse.female);
        sx.marks(&stage.gpu.queue,w.player.marks);
        let chair=if self.direct{None}else{stage.seat};
        let seated=!self.direct && space::on_seat(pulse.code);
        let scale=if seated{space::seated_scale(self.resident_scale,pulse.code,pulse.clip,progress)}else{self.resident_scale};
        for (i,obj) in [&mut *ax,&mut *sx].into_iter().enumerate(){
            obj.world=if i==0{self.root*scale}else{self.root};
            let c=&obj.bank.as_ref().unwrap().clips[pulse.clip];
            let at=if rising{(length(c)-pulse.seconds).max(0.)}else{pulse.seconds};
            obj.motion.clip=pulse.clip;obj.motion.seconds=at;
            obj.motion.time_override=Some(link_graph::frame_at(c,at));
            obj.sample();
            if let Some(s)=chair.filter(|_|seated){
                obj.rig.support_seat(s.rim,s.root.z_axis.truncate(),i==1);
            }
            if i==0{
                if let Some((slot,progress))=self.session.female_reaction(){
                    obj.rig.female_reaction(obj.bank.as_ref().unwrap(),slot,progress);
                }
            }
            let before=self.previous.as_ref().filter(|_|!self.closing).map(|pair|&pair[i]).or_else(||base.map(|pair|pair[i]));
            if let Some(before)=before.filter(|m|blend<1. && m.len()==obj.rig.matrices.len()){
                if let Some(s)=chair{
                    obj.rig.blend_over_seat(before,blend,s.rim,s.root.z_axis.truncate());
                }else{
                    for (m,before) in obj.rig.matrices.iter_mut().zip(before){*m=*before*(1.-blend)+*m*blend;}
                }
            }
        }
        if blend>=1.{self.previous=None;}
        if let Some(contact)=&mut self.loaded.contact{
            contact.update(&stage.gpu.queue,ax,sx,pulse,if self.closing{blend}else{1.});
            if let Err(e)=self.effects.update_interactive(lib,&stage.gpu,ax,sx,pulse,shots,&mut w.residents[self.partner].who.marks){
                self.error=e.to_string();self.pause=true;
            }
        }else{self.effects.update(lib,&stage.gpu,ax,sx,pulse);}
        ax.marks(&stage.gpu.queue,w.residents[self.partner].who.marks);
        if let Err(e)=stage.draw_link(lib,camera,w,self.partner,ax,sx,&mut self.effects,self.direct){
            self.error=e.to_string();self.pause=true;
        }
        true
    }

    fn communication(&mut self,ctx:&Context,name:&str)->Option<Choice>{
        let mut choice=None;
        egui::Area::new("linked-communication".into()).movable(false)
            .anchor(egui::Align2::LEFT_BOTTOM,[22.,-22.]).show(ctx,|ui|{
                egui::Frame::popup(ui.style()).inner_margin(8.).corner_radius(11.).show(ui,|ui|{
                    if self.talking{
                        ui.strong(format!("和{name}商量换姿势"));
                        let available=self.session.ready() && !self.pause;
                        ui.add_enabled_ui(available,|ui|{
                            egui::Grid::new("postures").num_columns(2).show(ui,|ui|{
                                for (i,(code,label)) in POSTURES.into_iter().enumerate(){
                                    let selected=self.session.graph().code()==code;
                                    let button=egui::Button::new(label).selected(selected).min_size(egui::vec2(108.,32.));
                                    if ui.add_enabled(!selected && self.sources.contains_key(code),button).clicked(){
                                        choice=Some(Choice::Posture(code));
                                    }
                                    if i%2==1{ui.end_row();}
                                }
                            });
                        });
                        ui.small(if self.pause{"请先按空格继续"}else if !available{"等当前过渡完成再换姿势"}
                            else if self.session.route().is_some(){"保留路线和当前节奏"}else{"换好姿势后等你选择路线"});
                        ui.separator();
                    }
                    if ui.button(if self.talking{"G   收起"}else{"G   沟通"}).clicked(){
                        self.talking=!self.talking;
                        self.mushroom.reset();
                    }
                });
            });
        choice
    }

    fn panel(&mut self,ctx:&Context,name:&str)->Option<Choice>{
        use Control::*;
        let mut choice=None;
        let (code,slot,stage,ready)=self.state();
        let session=&self.session;
        let label=if self.pause{"已暂停"}else if session.female_holding(){"女方高潮 · 暂歇"}else if session.graph().rising(){"起身中"}
            else if code=="a50" && matches!(slot,45|46){"躺下中"}
            else if session.choosing(){"选择路线"}else if ready{stage.label()}else{"过渡中"};
        ui::pair_controls(ctx,"linked-actions",320.,|ui|{
            ui.spacing_mut().item_spacing=egui::vec2(7.,6.);
            ui.horizontal(|ui|{
                ui.strong(format!("{name}  ·  {label}"));
                if let Some(route)=session.route(){ui.colored_label(MINT,route.label());}
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
                    ui.weak(format!("{}  #{slot}",code.to_ascii_uppercase()));
                });
            });
            let (female,male)=session.peaks();
            let p=self.pulse;
            let male_color=if p.male>=0.83{egui::Color32::from_rgb(255,104,98)}else if p.male>=0.48{PEACH}else{SOFT};
            meter(ui,"女方",session.female_state(),p.female,female,ROSE);
            meter(ui,"男方",session.male_state(),p.male,male,male_color);
            ui.horizontal(|ui|{
                ui.colored_label(MINT,format!("湿润度  {:.0}%",p.wet*100.));
                if session.female_holding(){ui.label("稍后自动恢复原节奏");}
                else if session.recovery()>0.{ui.label(format!("男方恢复  {:.1} 秒",session.recovery()));}
                else if !ready{ui.add(egui::ProgressBar::new(p.progress).desired_width(200.).desired_height(4.));}
            });
            ui.separator();
            ui.add_enabled_ui(!self.pause && !session.female_holding(),|ui|{
                if session.can_adjust(){
                    if let Some(speed)=tempo(ui,session,p.resonance){choice=Some(Choice::Input(Tempo(speed)));}
                }
                if !ready{return}
                if session.choosing(){
                    ui.label("蘑菇上拖：低位阴道，高位肛门。松开确认。");
                    ui.add_enabled_ui(session.allows(Insert(Route::Vaginal)),|ui|{
                        ui.horizontal(|ui|{
                            for (title,route) in [("V   阴道插入",Route::Vaginal),("B   肛门插入",Route::Anal)]{
                                if ui::button(ui,title,153.,true){choice=Some(Choice::Input(Insert(route)));}
                            }
                        });
                    });
                }
                if session.allows(LieDown) && ui::button(ui,"Enter   躺下，等待选择",311.,true){choice=Some(Choice::Input(LieDown));}
                if session.allows(Release{external:false}){
                    ui.horizontal(|ui|{
                        for (external,title) in [(false,"立即内射"),(true,"立即外射")]{
                            if ui::button(ui,title,150.,false){choice=Some(Choice::Input(Release{external}));}
                        }
                    });
                }
                if session.allows(Outside(true)){
                    ui.horizontal(|ui|{
                        ui.label("满值时");
                        for (out,label) in [(false,"体内射精"),(true,"体外射精")]{
                            if ui.selectable_label(out==session.outside(),label).clicked(){choice=Some(Choice::Input(Outside(out)));}
                        }
                    });
                }
                ui.horizontal_wrapped(|ui|{
                    if session.allows(Withdraw) && ui.button("R  拔出").clicked(){choice=Some(Choice::Input(Withdraw));}
                    for command in Command::ALL.into_iter().filter(|&cmd|session.allows(Pose(cmd))){
                        if ui.button(action_label(code,stage,command)).clicked(){choice=Some(Choice::Input(Pose(command)));}
                    }
                });
                if !session.active(){
                    ui.horizontal_wrapped(|ui|{
                        for (i,edge) in session.graph().crosses().enumerate(){
                            if edge.target=="a50" && code=="a00"{continue}
                            let key=match i{0=>"X  ",1=>"Shift+X  ",_=>""};
                            let title=match (edge.target,edge.target_stage){
                                (_,LinkStage::Prepare)=>format!("准备 {}",edge.target.to_ascii_uppercase()),
                                ("a10"|"a30"|"a50",LinkStage::Wait) if i==0=>"不插入，返回".into(),
                                ("f50"|"f51"|"f70",LinkStage::Wait) if stage==LinkStage::Prepare=>"不插入，返回".into(),
                                ("a10"|"a30"|"a50",LinkStage::After)=>"回到前戏".into(),
                                _=>edge.label.into(),
                            };
                            if ui.button(format!("{key}{title}")).clicked(){choice=Some(Choice::Input(Cross(i)));}
                        }
                    });
                }
                if self.candidates.len()>1 && session.can_restart(){
                    ui.collapsing("切换起始姿势",|ui|{
                        ui.horizontal_wrapped(|ui|{
                            for (i,link) in self.candidates.iter().enumerate(){
                                let title=format!("{} #{}{}",link.source.label,link.intro,if link.manual(){"*"}else{""});
                                if ui.selectable_label(self.index==Some(i),title).clicked() && self.index!=Some(i){choice=Some(Choice::Entry(i));}
                            }
                        });
                        ui.small("* 手动入口；只播放到待机。");
                    });
                }
            });
            ui.separator();
            ui.horizontal(|ui|{
                if ui.button(if self.pause{"空格  继续"}else{"空格  暂停"}).clicked(){self.pause=!self.pause;}
                let back=if self.direct{"J / Esc  返回动作库"}else{"J / Esc  返回原姿势"};
                if ui.button(back).clicked(){self.closing=true;}
            });
            ui.small("蘑菇右拖前进、左拖回退 · 其余位置左键环视");
            if session.allows(Withdraw){
                ui.small("右拖或上拖内射，下拖外射，长左拖拔出");
                ui.small("按住 Shift 拖蘑菇：只切换阶段");
            }
            ui.small("滚轮调速 · 中键启停 · PgUp / PgDn 缩放");
            ui.small("1 全身 · 2 局部（可单显） · 3 衣着 · G 沟通 · F1 面板");
            if !self.error.is_empty(){ui.colored_label(egui::Color32::LIGHT_RED,&self.error);}
        });
        choice
    }
}

#[cfg(test)]
mod release_tests{
    use super::*;

    #[test]
    fn p_waits_for_pose_blend_then_accepts_only_new_clicks(){
        let mut w=ReleaseWindow::Idle;
        let mut p=Pulse{code:"p10",clip:30,dt:0.1,external:true,male_peak:true,..Default::default()};
        assert_eq!(w.advance(p,false,1),0);
        p.male_peak=false;
        assert_eq!(w.advance(p,false,4),0);
        assert_eq!(w.advance(p,true,2),1);
        assert_eq!(w.advance(Pulse{male_peak:true,..p},true,0),0);
        assert_eq!(w.advance(p,true,3),3);
        p.clip=49;p.external=false;
        assert_eq!(w.advance(p,true,1),1);
        p.code="a10";
        assert_eq!(w.advance(p,true,1),0);
        assert_eq!(w,ReleaseWindow::Idle);
    }

    #[test]
    fn q_finishes_withdrawal_and_keeps_the_window_across_preparation_halves(){
        for clip in [26,27]{
            let mut w=ReleaseWindow::Idle;
            let mut p=Pulse{code:"q40",clip,route:Some(Route::Anal),dt:0.1,external:true,male_peak:true,..Default::default()};
            assert_eq!(w.advance(p,true,0),0);
            p.male_peak=false;p.progress=0.999;
            assert_eq!(w.advance(p,true,1),0);
            p.external=false;p.route=None;p.clip=1;p.progress=0.02;
            assert_eq!(w.advance(p,true,0),1);
            p.clip=2;
            assert_eq!(w.advance(p,true,2),2);
            p.clip=4;
            assert_eq!(w.advance(p,true,1),0);
            assert_eq!(w,ReleaseWindow::Idle);
        }
    }

    #[test]
    fn internal_peaks_withdrawals_and_tail_previews_never_arm(){
        for (code,clip) in [("p30",24),("p30",38),("q41",20)]{
            let mut w=ReleaseWindow::Idle;
            let p=Pulse{code,clip,dt:0.1,male_peak:true,..Default::default()};
            assert_eq!(w.advance(p,true,1),0);
            for clip in [26,27,30,1]{
                assert_eq!(w.advance(Pulse{clip,male_peak:false,..p},true,1),0);
                assert_eq!(w,ReleaseWindow::Idle);
            }
        }
    }

    #[test]
    fn pause_and_reaction_neither_charge_nor_buffer_clicks(){
        let mut w=ReleaseWindow::Idle;
        let mut p=Pulse{code:"p40",clip:30,dt:0.1,external:true,male_peak:true,female_holding:true,..Default::default()};
        assert_eq!(w.advance(p,true,5),0);
        p.male_peak=false;
        assert_eq!(w.advance(p,true,5),0);
        p.female_holding=false;
        assert_eq!(w.advance(p,true,0),1);
        for hold in [true,false]{
            assert_eq!(w.advance(Pulse{dt:if hold{2.}else{0.},female_holding:hold,..p},true,3),0);
            assert_eq!(w,ReleaseWindow::Open(5.));
        }
        for _ in 0..49{assert_eq!(w.advance(p,true,0),0);}
        assert!(matches!(w,ReleaseWindow::Open(_)));
        assert_eq!(w.advance(p,true,2),0);
        assert_eq!(w,ReleaseWindow::Idle);
        assert_eq!(w.advance(p,true,1),0);
    }
}

fn wheel_lines(unit:egui::MouseWheelUnit,y:f32)->f32{
    match unit{egui::MouseWheelUnit::Line=>y,egui::MouseWheelUnit::Point=>y/40.,egui::MouseWheelUnit::Page=>y*5.}
}

fn expression(ax:&mut Object,t:f32,p:Pulse,mouth:f32){
    let intensity=p.female;
    let peak=((intensity-0.80)*5.).clamp(0.,1.);
    let breath=(t*(3.2+intensity*3.2)).sin()*0.5+0.5;
    let blink=(1.-(t.rem_euclid(3.7)-2.).abs()*10.).max(0.);
    ax.face.blink=blink.max((0.5*intensity+0.63*peak+0.1*breath*intensity).min(1.));
    ax.face.mouth=mouth.max((0.12+0.42*breath)*intensity+0.31*peak).min(1.);
    ax.face.smile=0.17+0.32*intensity;
    ax.face.gaze=(t*1.8).sin()*0.14*(1.-intensity);
    ax.motion.look=(t*10.).sin()*0.17*peak;
}

use egui::{Color32,Rect,Ui,vec2};
const MINT:Color32=Color32::from_rgb(129,231,209);
const SOFT:Color32=Color32::from_rgb(183,200,210);
const ROSE:Color32=Color32::from_rgb(247,158,188);
const PEACH:Color32=Color32::from_rgb(255,194,156);
const RAIL:Color32=Color32::from_rgb(49,66,82);

fn meter(ui:&mut Ui,who:&str,state:&str,value:f32,count:u32,color:Color32){
    ui.horizontal(|ui|{
        ui.colored_label(color,who);
        let (rect,_)=ui.allocate_exact_size(vec2(128.,8.),egui::Sense::hover());
        ui.painter().rect_filled(rect,4.,RAIL);
        if value>0.{ui.painter().rect_filled(Rect::from_min_size(rect.min,vec2(rect.width()*value,8.)),4.,color);}
        ui.label(format!("{:.0}%",value*100.));
        ui.colored_label(color,state);
        if count>0{ui.weak(format!("×{count}"));}
    });
}
fn tempo(ui:&mut Ui,s:&Session,hold:f32)->Option<f32>{
    let speed=s.pace();let target=s.preferred();
    let hint=if speed==0.{"向上滚动开始"}else if speed<target-BAND{"略快些"}else if speed>target+BAND{"慢一些"}
        else if hold>=0.99{"已合拍"}else{"保持节奏"};
    ui.horizontal(|ui|{
        ui.strong(format!("速度  {speed:.2}×"));
        ui.colored_label(MINT,format!("敏感点  {target:.2}×"));
        ui.label(hint);
    });
    let (rect,response)=ui.allocate_exact_size(vec2(ui.available_width(),18.),egui::Sense::click_and_drag());
    let rail=rect.shrink2(vec2(6.,5.));
    let at=|v:f32|rail.left()+rail.width()*(v/MAX_SPEED);
    ui.painter().rect_filled(rail,4.,RAIL);
    let band=Rect::from_x_y_ranges(at(target-BAND)..=at(target+BAND),rail.y_range());
    ui.painter().rect_filled(band,3.,MINT.gamma_multiply(0.56+0.44*hold));
    ui.painter().circle_filled(egui::pos2(at(speed),rail.center().y),6.,Color32::WHITE);
    if response.clicked() || response.dragged(){return response.interact_pointer_pos().map(|pos|(pos.x-rail.left())/rail.width()*MAX_SPEED)}
    None
}
fn action_label(code:&str,stage:LinkStage,command:Command)->&'static str{
    use Command::*;
    use LinkStage::*;
    match command{
        Toggle if stage.effect()=>"F  收尾",
        Toggle=>match stage{
            Primary|Secondary|Deep=>"F  停下",
            After if code.starts_with('f')=>"F  返回待机",
            After=>"F  再次开始",
            _ if code.starts_with('a')=>"F  前戏",
            _=>"F  开始",
        },
        Change=>match stage{
            Primary=>"Z  动作二",
            Secondary=>"Z  动作一",
            After if code.starts_with('p')=>"Z  后续动作",
            After if code.starts_with('f')=>"Z  另一种返回",
            _=>"Z  准备姿势",
        },
        Finish=>"C  起身退出",
        React=>"回应",
        Retry=>"尝试后返回",
        Effect=>"附加循环",
        Alternate=>unreachable!("route choices have dedicated controls"),
    }
}
