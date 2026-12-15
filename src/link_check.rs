//! Drive the real controls in a disposable, clothed world. Read back only the
//! HUD and cursor. No meter, playback speed, or clip is set by the driver.
use super::*;
use rgsn3::{link_graph::Stage as Phase,rhythm::{Pulse,Route,MAX_SPEED}};

enum InputEvent { Key(Key,bool), Wheel(f32,bool), Button(egui::PointerButton) }
#[derive(Default)]
pub(super) struct LinkSmoke {
    frame:u32, step:usize, held:u32,
    next:Option<InputEvent>, release:Option<InputEvent>,
    trace:Vec<(&'static str,usize)>, shot:Option<&'static str>, received:u8,
    standing:f32, distance:f32, stopped:Pulse, counts:(u32,u32), speaker:Option<(usize,f32)>,
    female:u32, male:u32, affection:f32,
    first_peaks:u32, held_speed:f32, neck:Option<Vec3>, reacted:bool,
    hip:Option<egui::Pos2>, release_hip:bool,
}

impl LinkSmoke {
    pub(super) fn keys(&mut self,raw:&mut egui::RawInput){
        raw.events.retain(|e|!matches!(e,egui::Event::Key{..}|egui::Event::MouseWheel{..}|egui::Event::PointerMoved(_)|
            egui::Event::PointerGone|egui::Event::PointerButton{..}));
        raw.modifiers=Default::default();
        let pos=egui::pos2(75.,138.);
        if let Some(point)=self.hip{
            if self.release_hip{
                self.hip=None;
                raw.events.push(egui::Event::PointerButton{pos:point,button:egui::PointerButton::Primary,pressed:false,modifiers:raw.modifiers});
            }else if self.step==17 && self.held==0{
                raw.events.push(egui::Event::PointerMoved(point));
                raw.events.push(egui::Event::PointerButton{pos:point,button:egui::PointerButton::Primary,pressed:true,modifiers:raw.modifiers});
                self.held=1;
            }
        }
        for (input,pressed) in [(self.release.take(),false),(self.next.take(),true)]{
            match input{
                Some(InputEvent::Key(key,shift))=>{
                    raw.modifiers.shift=shift;
                    raw.events.push(egui::Event::Key{key,physical_key:Some(key),pressed,repeat:false,modifiers:raw.modifiers});
                    if pressed{self.release=Some(InputEvent::Key(key,false));}
                }
                Some(InputEvent::Wheel(lines,ctrl))=>{
                    raw.modifiers.ctrl=ctrl;
                    raw.events.push(egui::Event::PointerMoved(pos));
                    raw.events.push(egui::Event::MouseWheel{unit:egui::MouseWheelUnit::Line,delta:egui::vec2(0.,lines),modifiers:raw.modifiers});
                }
                Some(InputEvent::Button(button))=>{
                    raw.events.push(egui::Event::PointerMoved(pos));
                    raw.events.push(egui::Event::PointerButton{pos,button,pressed,modifiers:raw.modifiers});
                    if pressed{self.release=Some(InputEvent::Button(button));}
                }
                None=>{}
            }
        }
    }
    fn send(&mut self,event:InputEvent){self.next=Some(event);self.step+=1;self.held=0;}
    fn key(&mut self,key:Key){self.send(InputEvent::Key(key,false));}
    fn wheel(&mut self,lines:f32){self.send(InputEvent::Wheel(lines,false));}
    fn follow_band(&mut self,speed:f32,target:f32){
        // Default mouse: 24 detents per turn, 5 turns across 2x.
        let ticks=((target-speed)*60.).round();
        if ticks.abs()>=2.{self.next=Some(InputEvent::Wheel(ticks,false));}
    }
    fn hold(&mut self,frames:u32)->bool{self.held+=1;self.held>=frames}
    fn captured(&mut self,ctx:&Context,name:&'static str,ordinal:u8)->bool{
        if self.received>=ordinal{return true}
        if self.shot.is_none(){
            self.shot=Some(name);
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
        }
        false
    }
    fn panel_capture(&mut self,ctx:&Context){
        let image=ctx.input(|i|i.events.iter().find_map(|e|match e{
            egui::Event::Screenshot{image,..}=>Some(image.clone()),_=>None,
        }));
        let (Some(image),Some(name))=(image,self.shot)else{return};
        self.shot=None;self.received+=1;
        let px=|v:f32|(v*ctx.pixels_per_point()) as usize;
        let (left,top,width,height)=if name=="link-critical"{
            let centre=self.hip.unwrap();
            let side=px(80.);
            (px(centre.x-40.).min(image.width()-side),px(centre.y-40.).min(image.height()-side),side,side)
        }else{
            let width=image.width().min(px(386.));
            (image.width()-width,0,width,image.height())
        };
        let pixels:Vec<_>=image.pixels.chunks_exact(image.width()).skip(top).take(height)
            .flat_map(|row|row[left..left+width].iter().flat_map(|p|p.to_array())).collect();
        assert!(pixels.chunks_exact(4).any(|p|p[0]>150 && p[1]>150 && p[2]>150),"blank frame: {name}");
        if name=="link-critical"{
            assert!(pixels.chunks_exact(4).filter(|p|p[0]>230 && p[1]<110 && p[2]<110).count()>50,"cursor did not turn red");
        }
        std::fs::create_dir_all("captures").unwrap();
        image::save_buffer(format!("captures/{name}.png"),&pixels,width as u32,height as u32,image::ColorType::Rgba8).unwrap();
    }
    fn path(&self,expected:&[(&str,usize)]){
        let mut path=self.trace.iter();
        for &next in expected{assert!(path.any(|&a|a==next),"missing {next:?} in {:?}",self.trace);}
    }
    pub(super) fn update(&mut self,game:&mut Game,ctx:&Context){
        self.panel_capture(ctx);
        self.frame+=1;
        let link=game.linked.as_ref();
        let state=link.map(actions::Linked::state);
        let stable=|code,stage|state.is_some_and(|(c,_,s,ready)|ready && c==code && s==stage);
        let p=link.map(|l|l.pulse).unwrap_or_default();
        let counts=game.audio.link_counts();
        let preferred=link.map_or(0.,|l|l.session.preferred());
        if let Some((code,slot,_,_))=state{
            if self.trace.last()!=Some(&(code,slot)){
                self.trace.push((code,slot));
                let (_,a,s)=link.unwrap().pick_objects().unwrap();
                assert_eq!((a.motion.clip,s.motion.clip),(slot,slot),"both roles switch together");
                assert!(a.rig.matrices.iter().chain(&s.rig.matrices).all(|m|m.is_finite()));
                assert!(!s.draws_player_body() && game.world.residents[0].look.removed_parts.is_empty());
            }
            if p.female_peak || p.male_peak{
                self.female+=u32::from(p.female_peak);self.male+=u32::from(p.male_peak);
                assert!(game.audio.speaker().is_some(),"missing peak voice {code}/{slot}");
                println!("Peak {code}/{slot} F={} M={}, voice / HSE {counts:?}",p.female_peak,p.male_peak);
            }
        }
        assert!(self.frame<2100,"stuck at step {}: {state:?}, {p:?}, pending {:?}, window {:?}, {}",self.step,self.shot,ctx.input(|i|i.viewport().minimized),game.notice.0);
        match self.step{
            0=>{
                game.rules.social.enabled=false;game.rules.social.kiss_hold_seconds=0.;
                game.rules.conception_chance=1.;
                let player=&game.world.player;
                let n=&mut game.world.residents[0];
                n.voice=game.audio.voices.iter().position(|(prefix,_)|prefix=="t").unwrap() as u8;
                n.who.pos=player.pos+forward(player.yaw)*4.5;n.who.area=player.area;n.who.yaw=player.yaw+std::f32::consts::PI;
                game.world.start_embrace(0,Embrace::Front,&game.atlas,&game.rules).unwrap();
                game.pair_camera(Embrace::Front);
                assert!(!game.action_panel);self.key(Key::F1);
            }
            1 if game.world.hug.is_some_and(Hug::steady)=>self.key(Key::F),
            2 if game.world.hug.is_some_and(rgsn3::links::can_lie_down)=>{
                assert_eq!(game.world.hug.unwrap().kind,Embrace::Front);
                assert!(game.action_panel && game.page==Page::Play);
                self.standing=game.scene_camera.unwrap().focus.y;
                if self.hold(36) && self.captured(ctx,"link-kiss-controls",1){self.key(Key::Enter);}
            }
            3 if stable("a50",Phase::Prepare)=>{
                assert!(!p.active && p.route.is_none() && p.female==0. && p.male==0.);
                self.affection=game.world.residents[0].affection;
                if self.hold(15) && self.captured(ctx,"link-floor-controls",2){self.key(Key::X);}
            }
            4 if stable("p40",Phase::Prepare)=>{
                if self.hold(10) && self.captured(ctx,"link-route-controls",3){self.wheel(20.);}
            }
            5=>{assert!(stable("p40",Phase::Prepare) && p.route.is_none());self.key(Key::F);}
            6=>{assert!(stable("p40",Phase::Prepare) && p.route.is_none());self.key(Key::V);}
            7 if stable("p40",Phase::Wait)=>{
                assert_eq!(p.route,Some(Route::Vaginal));assert!(!p.active && p.speed==0.);
                if self.hold(14){
                    self.path(&[("a00",42),("a00",8),("a50",45),("a50",24),("a50",30),("a50",31),
                        ("p40",1),("p40",4),("p40",5),("p40",6)]);
                    let camera=game.scene_camera.unwrap();let [width,height]=game.stage.gpu.size();
                    let (_,a,s)=link.unwrap().pick_objects().unwrap();
                    let hips=[a.rig.joint_position("a01_j_hip_01").unwrap(),s.rig.joint_position("s01_j_hip_01").unwrap()];
                    assert!(camera.focus.y<self.standing-2.,"view did not follow the descent");
                    assert!(hips.iter().all(|&p|camera.screen(p,width as f32/height as f32).is_some()));
                    assert!(hips[0].y-game.world.player.pos.y<5.,"resident stayed upright");
                    self.wheel(1.);
                }
            }
            8 if stable("p40",Phase::Primary)=>{
                if p.resonance>=0.99 && p.female>=0.55 && self.captured(ctx,"link-manual-controls",4){
                    assert!(preferred>1. && (p.speed-preferred).abs()<0.06);
                    assert!(p.wet>0.45 && p.male>0. && counts.0>=3 && counts.1>=4);
                    self.distance=game.orbit.distance;self.stopped=p;
                    self.send(InputEvent::Wheel(1.,true));
                }else{self.follow_band(p.speed,preferred);}
            }
            9=>{
                assert_ne!(self.distance,game.orbit.distance);assert_eq!(p.speed,self.stopped.speed);
                self.stopped=p;self.counts=counts;self.speaker=game.audio.speaker();self.key(Key::Space);
            }
            10=>{assert_eq!(p.dt,0.);self.wheel(18.);}
            11=>{
                let prev=self.stopped;
                assert_eq!((p.clip,p.seconds,p.female,p.male,p.wet),(prev.clip,prev.seconds,prev.female,prev.male,prev.wet));
                assert_eq!((counts,game.audio.speaker()),(self.counts,self.speaker));
                assert!(!p.beat && !p.active && !p.female_peak && !p.male_peak);
                if self.hold(10){self.key(Key::Space);}
            }
            12 if p.female_holding=>{
                let link=link.unwrap();
                assert!(!p.active && !p.beat && p.speed==0. && !link.session.ready());
                let (_,a,_)=link.pick_objects().unwrap();
                let neck=a.rig.joint_position("a01_j_neck_02").unwrap();
                if p.female_peak{
                    assert!(p.wet>0.93 && p.male<1. && p.female==1.);
                    assert!(counts.0>self.counts.0 && counts.1>self.counts.1);
                    self.held_speed=link.session.pace();
                    assert!((self.held_speed-preferred).abs()<0.06);
                    self.stopped=p;self.counts=counts;self.neck=Some(neck);
                    // A stop detent during the lock must not be queued.
                    self.next=Some(InputEvent::Wheel(-121.,false));
                }else{
                    let prev=self.stopped;
                    assert_eq!((p.clip,p.seconds,p.male,p.route,counts),(prev.clip,prev.seconds,prev.male,prev.route,self.counts));
                    assert_eq!(link.session.pace(),self.held_speed);
                    self.reacted|=neck.distance(self.neck.unwrap())>0.01;
                    self.held+=1;
                    if self.held==4 || self.held==7{self.next=Some(InputEvent::Key(Key::Space,false));}
                    assert_eq!(p.dt==0.,(5..=7).contains(&self.held));
                }
            }
            12 if p.active && self.neck.is_some()=>{
                assert!(self.reacted && self.held>=21 && self.held<=24);
                assert_eq!((p.speed,p.route),(self.held_speed,self.stopped.route));
                self.wheel(-121.);
            }
            12 if p.active=>self.follow_band(p.speed,preferred),
            13 if stable("p40",Phase::Wait)=>{
                assert!(!p.active && p.speed==0. && p.female_recover);
                self.send(InputEvent::Button(egui::PointerButton::Middle));
            }
            14 if stable("p40",Phase::Primary)=>self.key(Key::C),
            15=>{assert!(stable("p40",Phase::Primary) && p.active);self.key(Key::Z);}
            16 if stable("p40",Phase::Secondary)=>self.wheel(120.),
            17=>{
                if p.female_holding && !p.male_peak{
                    self.release_hip=self.hip.is_some();self.held=0;
                    return
                }
                if p.active{assert_eq!(p.speed,MAX_SPEED);}
                if p.active && p.male>=0.55 && self.hip.is_none(){
                    self.release_hip=false;
                    self.hip=controls_check::Controls::visible_hip(game,ctx);
                    if self.hip.is_none(){game.orbit.yaw+=0.35;}
                }
                if p.active && p.male>=0.86 && link.unwrap().dragging(){
                    assert_eq!(ctx.output(|o|o.cursor_icon),egui::CursorIcon::None);
                    self.captured(ctx,"link-critical",5);
                }
                if p.male_peak{
                    assert_eq!(self.received,5,"did not capture a real hovered red mushroom");
                    self.release_hip=true;
                    assert_eq!((p.code,p.clip,p.male,p.male_recover),("p40",24,1.,true));
                    assert_eq!(game.world.residents[0].look.pregnancy_day,1);
                    assert!(game.world.residents[0].who.family.pregnancy.is_some());
                    self.step+=1;
                }
            }
            18 if stable("p40",Phase::After)=>{
                assert!(p.male_recover);self.key(Key::F);
            }
            19=>{
                assert!(stable("p40",Phase::After));
                if self.hold(4) && self.captured(ctx,"link-after-controls",6) && !p.male_recover{self.key(Key::Z);}
            }
            20 if stable("p40",Phase::Deep)=>self.key(Key::F),
            21 if stable("p40",Phase::After)=>{
                self.first_peaks=self.female;
                assert!(self.first_peaks>=1);
                assert_eq!(link.unwrap().session.peaks(),(self.first_peaks,1));
                assert_eq!(game.world.residents[0].affection,self.affection+35.+100.*self.first_peaks as f32);
                println!("P40 internal, voice / HSE {counts:?}, preferred {preferred:.1}x");self.key(Key::J);
            }
            22 if game.linked.is_none() && game.scene_camera.is_some()=>{
                assert!(game.world.hug.is_some_and(Hug::kissing));
                assert_eq!(game.scene_camera.unwrap().focus.y,self.standing);
                assert_eq!(counts,(0,0));assert!(game.audio.speaker().is_none());
                self.key(Key::F8);
            }
            23 if stable("a00",Phase::Wait)=>{
                assert!(p.female==0. && p.male==0. && p.wet==0.);
                if self.hold(12){self.wheel(1.);}
            }
            24 if p.active && link.unwrap().session.peaks()==(1,0)=>{
                assert!(stable("a00",Phase::Primary));
                self.key(Key::Enter);
            }
            24 if p.active=>self.follow_band(p.speed,preferred),
            25 if stable("a50",Phase::Prepare)=>{
                self.path(&[("a00",5),("a50",45),("a50",24)]);self.send(InputEvent::Key(Key::X,true));
            }
            26 if stable("p41",Phase::Prepare)=>self.key(Key::B),
            27 if stable("p41",Phase::Wait)=>{assert_eq!(p.route,Some(Route::Anal));self.key(Key::R);}
            28 if stable("p41",Phase::Prepare)=>{
                self.path(&[("p41",3),("p41",5),("p41",40),("p41",41)]);
                assert_eq!(p.route,None);self.key(Key::B);
            }
            29 if stable("p41",Phase::Wait)=>self.key(Key::X),
            30 if stable("q41",Phase::Wait)=>{assert_eq!(p.route,Some(Route::Anal));self.key(Key::R);}
            31 if stable("q41",Phase::Prepare)=>{
                self.path(&[("p41",48),("q41",7),("q41",25),("q41",26)]);
                assert_eq!(p.route,None);self.key(Key::B);
            }
            32 if stable("q41",Phase::Wait)=>self.wheel(121.),
            33 if stable("q41",Phase::After)=>{
                self.path(&[("q41",3),("q41",5),("q41",6),("q41",9),("q41",10),("q41",20),("q41",21)]);
                assert_eq!((p.route,link.unwrap().session.peaks()),(Some(Route::Anal),(1,1)));
                assert_eq!((self.female,self.male),(self.first_peaks+1,2));
                assert_eq!(game.world.residents[0].affection,self.affection+50.+100.*self.female as f32);
                self.key(Key::X);
            }
            34 if stable("f51",Phase::Wait)=>{
                assert!(p.route.is_none());println!("A00/P41/Q41/F51 voice / HSE {counts:?}");self.key(Key::C);
            }
            35 if game.linked.is_none() && game.scene_camera.is_some()=>{
                assert!(game.world.hug.is_none() && game.before_pair.is_none());
                assert_eq!(counts,(0,0));assert!(game.audio.speaker().is_none());
                assert_eq!(game.world.player.activity,Activity::FloorLie);self.key(Key::F);
            }
            36 if game.world.player.activity==Activity::Idle && self.received==6=>{
                assert!(game.before_floor.is_none());self.step+=1;
                println!("Linked native smoke passed: manual gates, independent peaks, both routes, wheel, pause, audio, return and floor exit ({} frames)",self.frame);
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            _=>{}
        }
    }
}
