//! Native-window input on a disposable world. Hit the text actually painted
//! by egui, not fixed window coordinates or a test-only launcher.
use super::*;
use egui::{Event,Modifiers,PointerButton,Pos2};
use rgsn3::{link_graph::Stage as Phase,rhythm::Route};
#[path="daily_check.rs"] mod daily;
#[path="family_check.rs"] mod family;

#[derive(Default)]
pub(super) struct Controls{
    step:usize,frames:u32,age:u32,events:Vec<Event>,release:Option<Event>,click:bool,
    pending:Option<&'static str>,saved:Option<&'static str>,world:Vec<u8>,yaw:f32,pitch:f32,
    origin:Pos2,standing:f32,distance:f32,pace:f32,at:f32,views:u8,
}

fn text(ctx:&Context,label:&str)->Option<Pos2>{
    let layers=ctx.memory(|m|m.layer_ids().collect::<Vec<_>>());
    // Custom cursors paint directly, outside the registered egui Areas.
    let cursor=egui::LayerId::new(egui::Order::Tooltip,"mushroom".into());
    ctx.graphics(|graphics|layers.into_iter().chain([cursor]).find_map(|id|{
        graphics.get(id)?.all_entries().find_map(|item|{
            let egui::Shape::Text(t)=&item.shape else{return None};
            let centre=t.visual_bounding_rect().center();
            (item.clip_rect.contains(centre) && t.galley.text().contains(label)).then_some(centre)
        })
    }))
}

impl Controls{
    pub(super) fn keys(&mut self,raw:&mut egui::RawInput){
        raw.events.retain(|e|!matches!(e,Event::Key{..}|Event::Text(_)|Event::MouseWheel{..}|Event::PointerMoved(_)|Event::PointerButton{..}|Event::PointerGone));
        raw.modifiers=Modifiers::default();
        let holding=matches!((&self.release,self.step),(Some(Event::Key{key:Key::W,..}),120|75|76)|(Some(Event::Key{key:Key::S,..}),121|77));
        if !holding{if let Some(e)=self.release.take(){raw.events.push(e);}}
        for e in self.events.drain(..){
            match &e{
                Event::Key{key,pressed:true,modifiers,..}=>{
                    raw.modifiers=*modifiers;
                    self.release=Some(Event::Key{key:*key,physical_key:Some(*key),pressed:false,repeat:false,modifiers:Default::default()});
                }
                Event::PointerButton{pressed:true,pos,..} if self.click=>{
                    self.click=false;
                    self.release=Some(Event::PointerButton{pos:*pos,button:PointerButton::Primary,pressed:false,modifiers:Default::default()});
                }
                _=>{}
            }
            raw.events.push(e);
        }
    }
    pub(super) fn visible_hip(game:&Game,ctx:&Context)->Option<Pos2>{
        let camera=game.scene_camera.unwrap();
        let [width,height]=game.stage.gpu.size();
        let aspect=width as f32/height as f32;
        let screen=ctx.screen_rect();
        let pair=game.linked.as_ref().and_then(actions::Linked::pick_objects);
        let player=pair.map_or_else(||game.stage.player_model(),|p|p.2);
        for joint in ["s01_j_siril_02","s01_j_sirir_02"]{
            let pivot=player.rig.joint_position(joint).unwrap();
            let Some(at)=camera.screen(pivot,aspect)else{continue};
            for radius in 0..=5{
                for angle in 0..8{
                    let d=glam::Vec2::from_angle(angle as f32*std::f32::consts::FRAC_PI_4);
                    let at=at+d*(radius as f32*0.007)/glam::Vec2::new(aspect,1.);
                    let (origin,direction)=camera.ray(at,aspect);
                    let hit=game.stage.pick(origin,direction,pair);
                    if game.hip_zone(hit){
                        let pos=screen.min+egui::vec2(at.x*screen.width(),at.y*screen.height());
                        if screen.contains(pos){return Some(pos)}
                    }
                }
            }
        }
        None
    }
    fn press_hip(&mut self,game:&mut Game,ctx:&Context,next:usize){
        let Some(hit)=Self::visible_hip(game,ctx) else{
            // Only count views of the settled pose. The A50 -> P40 bridge
            // itself lasts 3.33 s, before the first ray can be attempted.
            self.views+=1;
            assert!(self.views<=20,"no visible hip at step {} ({:?})",self.step,game.linked.as_ref().map(actions::Linked::state));
            game.orbit.yaw+=0.34;
            return
        };
        self.views=0;
        self.origin=hit;
        self.point(hit,Some(true));self.step=next;
    }
    fn press_step(&mut self,game:&mut Game,ctx:&Context,next:usize){
        self.press_hip(game,ctx,next);
        if let Some(Event::PointerButton{modifiers,..})=self.events.last_mut(){modifiers.shift=true;}
    }
    fn player_hit(&self,game:&Game,ctx:&Context)->bool{
        let screen=ctx.screen_rect();
        let [width,height]=game.stage.gpu.size();
        let pos=self.origin-screen.min;
        let (o,d)=game.scene_camera.unwrap().ray(glam::Vec2::new(pos.x/screen.width(),pos.y/screen.height()),width as f32/height as f32);
        matches!(game.stage.pick(o,d,game.linked.as_ref().unwrap().pick_objects()),Some(SceneHit::Player(_)))
    }
    fn next(&mut self){self.age=0;self.step+=1;}
    fn key(&mut self,key:Key,shift:bool){
        self.events.push(Event::Key{key,physical_key:Some(key),pressed:true,repeat:false,modifiers:Modifiers{shift,..Default::default()}});
        self.next();
    }
    fn point(&mut self,pos:Pos2,button:Option<bool>){
        self.events.push(Event::PointerMoved(pos));
        if let Some(pressed)=button{self.events.push(Event::PointerButton{pos,button:PointerButton::Primary,pressed,modifiers:Default::default()});}
        self.next();
    }
    fn click(&mut self,ctx:&Context,label:&str){
        if let Some(pos)=text(ctx,label){self.click=true;self.point(pos,Some(true));}
    }
    fn capture(&mut self,ctx:&Context,name:&'static str)->bool{
        if self.saved==Some(name){return true}
        if self.pending.is_none(){
            self.pending=Some(name);
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
        }
        false
    }
    fn save(&mut self,ctx:&Context){
        let Some(name)=self.pending else{return};
        let Some(image)=ctx.input(|i|i.events.iter().find_map(|e|if let Event::Screenshot{image,..}=e{Some(image.clone())}else{None}))else{return};
        let width=if name.starts_with("controls-"){(405.*ctx.pixels_per_point()) as usize}else{image.width()}.min(image.width());
        let left=if matches!(name,"controls-low"|"controls-high"){
            ((self.origin.x*ctx.pixels_per_point()) as usize).saturating_sub(width/2).min(image.width()-width)
        }else{image.width()-width};
        let pixels:Vec<_>=image.pixels.chunks_exact(image.width()).flat_map(|row|row[left..left+width].iter().flat_map(|p|p.to_array())).collect();
        std::fs::create_dir_all("captures").unwrap();
        image::save_buffer(format!("captures/{name}.png"),&pixels,width as u32,image.height() as u32,image::ColorType::Rgba8).unwrap();
        self.saved=self.pending.take();
    }
    pub(super) fn update(&mut self,game:&mut Game,ctx:&Context){
        self.frames+=1;self.age+=1;
        self.save(ctx);
        let screen=ctx.screen_rect();
        let pos=|dy|egui::pos2(screen.right()-158.,screen.center().y-dy);
        let link=game.linked.as_ref();
        let state=link.map(actions::Linked::state);
        let route=link.and_then(|l|l.session.route());
        let ready=|phase|state.is_some_and(|(code,_,s,ready)|code=="p10" && s==phase && ready);
        assert!(self.age<160,"controls step {}, page {:?}, link {:?}, route {:?}, {}",self.step,game.page,state,route,game.notice.0);
        match self.step{
            0 if self.age>5=>{
                game.rules.social.enabled=false;
                assert!(!game.action_panel && text(ctx,"WASD").is_none() && text(ctx,"G   互动").is_none());
                self.key(Key::F1,false);
            }
            1 if self.age>4=>{assert!(game.action_panel && text(ctx,"G   互动").is_some());self.key(Key::F1,false);}
            2 if self.age>2=>{assert!(!game.action_panel && text(ctx,"G   互动").is_none());self.key(Key::F1,true);}
            3 if game.page==Page::Settings && self.age>4=>{
                assert!(text(ctx,"滚轮每圈刻度").is_some() && text(ctx,"120 格").is_some());
                assert!(text(ctx,"视角与画质").unwrap().y>text(ctx,"游戏设置").unwrap().y+20.);
                if self.capture(ctx,"wheel-settings"){self.key(Key::Escape,false);}
            }
            4 if game.page==Page::Play=>{
                // A resident on another map has no live pair or room actor.
                game.world.residents[0].who.area=6;
                game.world.residents[0].habits.virgin=true;
                self.key(Key::F7,false);
            }
            5 if self.age>5 && game.deck.is_some()=>{
                assert!(text(ctx,"站立").is_some() && text(ctx,"行走").is_some());
                if self.capture(ctx,"controls-library"){self.click(ctx,"直接进入具体sex动作");}
            }
            6 if self.age>5 && text(ctx,"全部体位").is_some()=>{
                assert!(text(ctx,"A00  001").is_some());
                self.world=serde_json::to_vec(&game.world).unwrap();
                self.click(ctx,"体位、编号");
            }
            7 if self.age>2 && ctx.wants_keyboard_input()=>{self.events.push(Event::Text("P10".into()));self.next();}
            8 if self.age>3 && text(ctx,"P10  001").is_some()=>{
                if self.capture(ctx,"controls-list"){self.click(ctx,"P10  001");}
            }
            9 if ready(Phase::Prepare) && game.scene_camera.is_some()=>{
                assert!(game.trial.is_some() && game.deck.is_some());
                assert_eq!(state.unwrap().1,1);assert!(route.is_none());
                self.yaw=game.orbit.yaw;self.pitch=game.orbit.pitch;
                self.point(pos(0.),Some(true));
            }
            10=>{
                assert!(!link.unwrap().dragging());
                self.point(pos(78.)-egui::vec2(42.,0.),None);
            }
            11=>{
                assert!(!link.unwrap().dragging() && route.is_none());
                assert_ne!(self.yaw,game.orbit.yaw);assert_ne!(self.pitch,game.orbit.pitch);
                assert!(text(ctx,"下一阶段").is_none() && text(ctx,"阴道").is_none());
                assert_eq!(state.unwrap().1,1);
                self.point(pos(78.)-egui::vec2(42.,0.),Some(false));
            }
            12=>{
                assert!(ready(Phase::Prepare) && route.is_none() && !link.unwrap().dragging());
                game.orbit.yaw=self.yaw;game.orbit.pitch=self.pitch;
                self.next();self.step=114;
            }
            114 if self.age>=2=>self.press_hip(game,ctx,115),
            115=>self.point(self.origin-egui::vec2(0.,98.),None),
            116=>{
                assert!(link.unwrap().dragging() && route.is_none());
                assert_eq!(state.unwrap().1,2);
                self.point(self.origin,Some(false));
            }
            117=>{
                assert!(ready(Phase::Prepare) && route.is_none() && !link.unwrap().dragging());
                self.yaw=game.orbit.yaw;self.pitch=game.orbit.pitch;
                self.press_hip(game,ctx,13);
            }
            13=>self.point(self.origin-egui::vec2(0.,48.),None),
            14=>{
                assert!(ready(Phase::Prepare) && route.is_none() && link.unwrap().dragging());
                assert_eq!(state.unwrap().1,1);
                assert_eq!(ctx.output(|o|o.cursor_icon),egui::CursorIcon::None);
                if self.capture(ctx,"controls-low"){self.point(self.origin-egui::vec2(0.,48.),Some(false));}
            }
            15 if ready(Phase::Wait)=>{
                assert_eq!(route,Some(Route::Vaginal));assert!(!link.unwrap().session.active());
                let n=&game.world.residents[0];
                assert!(!n.habits.virgin && n.who.marks.blood && game.world.player.marks.blood);
                assert_eq!((game.orbit.yaw,game.orbit.pitch),(self.yaw,self.pitch));
                self.key(Key::R,false);
            }
            16 if ready(Phase::Prepare)=>self.press_hip(game,ctx,17),
            17=>self.point(self.origin-egui::vec2(0.,103.),None),
            18=>{
                assert!(ready(Phase::Prepare) && route.is_none());assert_eq!(state.unwrap().1,2);
                if self.capture(ctx,"controls-high"){self.point(self.origin-egui::vec2(0.,103.),Some(false));}
            }
            19 if ready(Phase::Wait)=>{
                assert_eq!(route,Some(Route::Anal));assert!(!link.unwrap().session.active());
                assert_eq!((game.orbit.yaw,game.orbit.pitch),(self.yaw,self.pitch));self.key(Key::F1,false);
            }
            20 if self.age>4=>{assert!(text(ctx,"敏感点").is_some());self.key(Key::F1,false);}
            21 if self.age>2=>{assert!(text(ctx,"敏感点").is_none());self.key(Key::F,false);}
            22 if ready(Phase::Primary)=>{
                assert!(link.unwrap().pulse.active);
                self.origin=Self::visible_hip(game,ctx).expect("visible F7 player");
                self.at=link.unwrap().pulse.seconds;
                self.key(Key::Num1,false);self.step=96;
            }
            96|135=>{
                assert_eq!(game.player_view,PlayerView::Hidden);
                assert!(!self.player_hit(game,ctx) && link.unwrap().pulse.active);
                if self.step==96{assert_ne!(self.at,link.unwrap().pulse.seconds);}
                else{assert_eq!(link.unwrap().pulse.speed,self.pace);}
                self.key(Key::Num2,false);self.step=98;
            }
            98=>{
                let sx=link.unwrap().pick_objects().unwrap().2;
                assert!(sx.draws_player_detail() && !sx.draws_player_body());
                assert!(Self::visible_hip(game,ctx).is_none());
                assert!(!game.world.player_detail_hidden && !game.world.player_undressed);
                self.key(Key::Num2,false);
            }
            99=>{
                let sx=link.unwrap().pick_objects().unwrap().2;
                assert!(!sx.draws_player_detail() && !sx.draws_player_body() && !self.player_hit(game,ctx));
                assert!(link.unwrap().pulse.active && !game.world.player_detail_hidden);
                self.key(Key::Num1,false);self.step=if game.trial.is_some(){97}else{136};
            }
            97=>{
                assert!(game.player_view==PlayerView::Full && ready(Phase::Primary));
                self.press_hip(game,ctx,100);
            }
            100=>{
                assert!(link.unwrap().dragging());
                assert_eq!(ctx.output(|o|o.cursor_icon),egui::CursorIcon::None);
                self.point(self.origin+egui::vec2(50.,0.),None);
            }
            101=>{
                assert!(link.unwrap().dragging() && link.unwrap().session.peaks()==(0,0));
                assert!(text(ctx,"松开 · 体内射精").is_some());
                self.point(self.origin+egui::vec2(50.,0.),Some(false));
            }
            102=>{
                let p=link.unwrap().pulse;
                assert!(p.male_peak && !p.external && p.clip==24 && p.route==Some(Route::Anal),"{p:?}");
                assert!(game.world.player.marks.fluid && !game.world.residents[0].who.marks.fluid);
                self.next();
            }
            103 if ready(Phase::After)=>self.press_hip(game,ctx,104),
            104=>self.point(self.origin-egui::vec2(95.,0.),None),
            105=>{
                assert_eq!(link.unwrap().pulse.clip,40);
                assert!(ctx.input(|i|i.pointer.primary_down()));
                self.point(self.origin-egui::vec2(95.,0.),Some(false));
            }
            106 if link.unwrap().pulse.spill.is_some()=>{
                assert_eq!(link.unwrap().pulse.spill,Some(Route::Anal));
                assert_eq!(link.unwrap().pulse.clip,41);
                assert!(game.world.residents[0].who.marks.fluid);
                self.next();
            }
            107 if ready(Phase::Prepare)=>{
                assert_eq!(link.unwrap().session.peaks(),(0,1));
                self.key(Key::J,false);self.step=23;
            }
            23 if self.age>3 && game.trial.is_none()=>{
                assert_eq!(self.world,serde_json::to_vec(&game.world).unwrap());
                assert!(text(ctx,"P10  001").is_some() && text(ctx,"A00  001").is_none());
                // A live wait loop is not an entry animation. Re-enter it directly.
                self.click(ctx,"P10  006");
            }
            24 if ready(Phase::Wait) && game.scene_camera.is_some()=>{
                assert_eq!(state.unwrap().1,6);
                assert_eq!(route,Some(Route::Vaginal));
                assert!(game.world.residents[0].habits.virgin);
                game.orbit.yaw+=std::f32::consts::PI;
                if game.lib.contact_pack(&game.world.residents[0].look).is_some(){
                    // Only the disposable F7 pair changes clothing. Use the
                    // game wardrobe so body hits have no intervening fabric.
                    assert!(game.trial.is_some());
                    let n=&mut game.world.residents[0];
                    for &(slot,_) in rgsn3::profile::PARTS{
                        if slot<400 && n.look.shows(slot) && n.look.piece(&game.lib,slot).is_some(){
                            n.set_part_removed(slot,true,&game.lib).unwrap();
                        }
                    }
                    game.world.sync_dropped_clothes(&game.atlas);
                    game.linked.as_mut().unwrap().apply_clothing(&game.stage,&game.world);
                    if !game.world.player_undressed{self.key(Key::Num3,false);}
                }
                self.next();self.step=108;
            }
            108 if self.age>=3=>{
                if !game.world.player_undressed{self.key(Key::Num3,false);}
                self.step=190;
            }
            190=>{
                assert!(link.unwrap().pick_objects().unwrap().2.draws_player_detail());
                self.key(Key::Num2,false);
            }
            191=>{
                let sx=link.unwrap().pick_objects().unwrap().2;
                assert!(game.player_view==PlayerView::Full && sx.draws_player_body() && !sx.draws_player_detail());
                self.key(Key::Num2,false);
            }
            192=>{
                assert!(link.unwrap().pick_objects().unwrap().2.draws_player_detail());
                self.press_hip(game,ctx,110);
            }
            110=>{
                assert_eq!(ctx.output(|o|o.cursor_icon),egui::CursorIcon::None);
                self.point(self.origin+egui::vec2(0.,52.),None);
            }
            111=>{
                assert!(link.unwrap().dragging() && link.unwrap().session.peaks()==(0,0));
                assert!(text(ctx,"松开 · 体外射精").is_some());
                self.point(self.origin+egui::vec2(0.,52.),Some(false));
            }
            112=>{
                let p=link.unwrap().pulse;
                assert!(p.male_peak && p.external && p.clip==30 && p.spill.is_none(),"{p:?}");
                let n=&game.world.residents[0];
                assert!(!game.world.player.marks.blood);
                if game.lib.contact_pack(&n.look).is_some(){
                    assert!(!n.who.marks.outside && n.who.marks.deposits()==0);
                    assert!(text(ctx,"左键连点").is_none());
                    self.next();self.step=181;
                }else{
                    assert!(n.who.marks.outside);
                    self.key(Key::Escape,false);self.step=25;
                }
            }
            181 if self.age>=4=>self.press_hip(game,ctx,182),
            182=>{
                assert!(link.unwrap().dragging() && text(ctx,"左键连点").is_some());
                assert_eq!(ctx.output(|o|o.cursor_icon),egui::CursorIcon::None);
                self.point(self.origin,Some(false));
            }
            183..=188=>{
                // Use a fresh ray every time: the pose is still transitioning.
                let next=self.step+1;
                self.press_hip(game,ctx,next);
                if self.step==next{
                    self.point(self.origin,Some(false));
                    self.step=next;
                }
            }
            189 if self.age>=8=>{
                let marks=game.world.residents[0].who.marks;
                assert!(!marks.outside && marks.deposits()>1,"expected localized hits, got {}",marks.deposits());
                assert_eq!(link.unwrap().session.peaks(),(0,1));
                self.key(Key::Escape,false);self.step=25;
            }
            25 if self.age>3 && game.trial.is_none()=>{
                assert_eq!(self.world,serde_json::to_vec(&game.world).unwrap());
                self.key(Key::F7,false);
            }
            26 if game.deck.is_none()=>{
                game.visit(6);
                let nav=&game.atlas.maps[&6];
                let p=&mut game.world.player;p.pos=nav.ground(Vec3::new(26.,0.,7.));p.yaw=0.;
                game.orbit=Orbit::follow(p);
                let n=&mut game.world.residents[0];n.redirect();n.who.area=6;n.who.pos=nav.ground(Vec3::new(21.,0.,7.));n.delay=90.;
                self.key(Key::W,false);self.step=120;
            }
            120=>{
                let p=&game.world.player;
                if p.pos.z>=15.{
                    assert_eq!(p.activity,Activity::Run);
                    assert!((p.pos.y-5.).abs()<0.15,"bed height {:?}",p.pos);
                    self.key(Key::S,false);
                }
            }
            121=>{
                let p=&game.world.player;
                if p.pos.z<=8.{
                    assert!(p.pos.y.abs()<0.15,"floor height {:?}",p.pos);
                    self.next();self.step=27;
                }
            }
            27 if self.age>5=>{
                assert!(text(ctx,"8  上床休息").is_some() && text(ctx,"让她睡觉").is_some());
                if self.capture(ctx,"bedside-keys"){self.key(Key::X,true);}
            }
            28 if self.age>35=>{
                let n=&game.world.residents[0];
                assert_eq!(n.who.activity,Activity::Rest);assert_eq!(game.world.player.activity,Activity::Idle);
                let (_,a)=game.stage.pair_objects(0).unwrap();
                assert_eq!(a.motion.clip,333);assert!(n.until>game.world.minutes);
                let head=a.rig.joint_position("a01_j_neck_02").unwrap();
                assert!(head.x+2.<33.3 && head.y>5. && head.y<8.,"headboard {head:?}");
                if self.capture(ctx,"bedside-sleep"){self.key(Key::Num8,false);}
            }
            29 if game.page==Page::Sleep && self.age>4=>{
                assert_eq!(game.world.player.activity,Activity::Rest);
                assert!(game.world.player.pos.distance(game.world.residents[0].who.pos)>3.9);
                assert!(text(ctx,"小睡一小时").is_some());self.key(Key::Escape,false);
            }
            30 if game.page==Page::Play=>{
                assert_eq!(game.world.player.activity,Activity::Idle);
                assert_eq!(game.world.residents[0].who.activity,Activity::Rest);
                game.world=World::new(&game.lib,&game.atlas).unwrap();
                let p=&game.world.player;
                let n=&mut game.world.residents[0];
                n.who.pos=p.pos+forward(p.yaw)*4.5;n.who.yaw=p.yaw;
                game.orbit=Orbit::follow(p);
                game.world.start_embrace(0,Embrace::Behind,&game.atlas,&game.rules).unwrap();
                game.pair_camera(Embrace::Behind);self.next();
            }
            31 if game.world.hug.is_some_and(Hug::steady)=>self.key(Key::F8,false),
            32 if state.is_some_and(|(code,_,phase,stable)|code=="a10" && phase==Phase::Wait && stable)=>{
                self.press_hip(game,ctx,33);
            }
            33=>self.point(self.origin-egui::vec2(0.,92.),None),
            34=>{assert!(link.unwrap().dragging() && route.is_none());self.point(self.origin-egui::vec2(0.,92.),Some(false));}
            35 if ready(Phase::Wait)=>{
                assert_eq!(route,Some(Route::Anal));
                assert!(!link.unwrap().session.active());
                self.press_step(game,ctx,130);
            }
            130|144=>self.point(self.origin+egui::vec2(54.,0.),None),
            131|145=>self.point(self.origin+egui::vec2(54.,0.),Some(false)),
            132 if ready(Phase::Primary)=>{
                self.distance=game.orbit.distance;self.pace=link.unwrap().pulse.speed;
                self.key(Key::PageUp,false);
            }
            133=>{
                assert!(game.orbit.distance<self.distance && link.unwrap().pulse.speed==self.pace);
                self.key(Key::PageDown,false);
            }
            134=>{
                assert!((game.orbit.distance-self.distance).abs()<0.01 && link.unwrap().pulse.speed==self.pace);
                self.origin=Self::visible_hip(game,ctx).expect("visible live player");
                self.key(Key::Num1,false);
            }
            136=>{
                assert!(game.player_view==PlayerView::Full && Self::visible_hip(game,ctx).is_some());
                assert!(text(ctx,"沟通").is_some() && !game.action_panel);
                self.key(Key::Num2,false);self.step=193;
            }
            193=>{
                assert!(game.world.player_detail_hidden && !game.world.player_undressed);
                self.key(Key::Num3,false);
            }
            194=>{
                let sx=link.unwrap().pick_objects().unwrap().2;
                assert!(sx.draws_player_body() && !sx.draws_player_detail());
                self.key(Key::Num2,false);
            }
            195=>{
                assert!(link.unwrap().pick_objects().unwrap().2.draws_player_detail());
                assert_eq!(link.unwrap().pulse.speed,self.pace);
                self.key(Key::Num3,false);
            }
            196=>{
                assert!(!link.unwrap().pick_objects().unwrap().2.draws_player_body());
                self.key(Key::G,false);self.step=137;
            }
            137 if self.age>=4=>{
                if self.capture(ctx,"communication"){self.click(ctx,"请她跪下");}
            }
            138 if self.age>=6 && state.is_some_and(|(code,_,s,ok)|code=="p30" && s==Phase::Primary && ok)=>{
                assert_eq!((route,link.unwrap().pulse.speed),(Some(Route::Anal),self.pace));
                let (_,ax,_)=link.unwrap().pick_objects().unwrap();
                for joint in ["a01_j_legl_01","a01_j_legr_01"]{
                    let y=ax.rig.joint_position(joint).unwrap().y-ax.world.w_axis.y;
                    assert!((0.0..1.7).contains(&y),"kneeling {joint}: {y}");
                }
                self.click(ctx,"沟通");
            }
            139 if self.age>=4=>self.click(ctx,"站起来"),
            140 if ready(Phase::Primary) && self.age>=5=>{
                assert_eq!(route,Some(Route::Anal));
                game.orbit.yaw+=std::f32::consts::PI;
                self.next();self.step=153;
            }
            153 if self.age>=2=>self.press_step(game,ctx,141),
            141=>self.point(self.origin-egui::vec2(54.,0.),None),
            142=>self.point(self.origin-egui::vec2(54.,0.),Some(false)),
            143 if ready(Phase::Wait)=>self.press_step(game,ctx,144),
            146 if ready(Phase::Primary)=>{
                assert_eq!(route,Some(Route::Anal));
                self.press_hip(game,ctx,147);
            }
            147=>self.point(self.origin+egui::vec2(56.,0.),None),
            148=>self.point(self.origin+egui::vec2(56.,0.),Some(false)),
            149=>{
                assert!(link.unwrap().pulse.male_peak && !link.unwrap().pulse.external);
                self.key(Key::J,false);self.step=36;
            }
            36 if link.is_none()=>{
                assert_eq!(game.world.hug.unwrap().kind,Embrace::Behind);
                game.world=World::new(&game.lib,&game.atlas).unwrap();
                game.rules.social.kiss_hold_seconds=0.;
                let p=&game.world.player;
                let n=&mut game.world.residents[0];
                n.who.pos=p.pos+forward(p.yaw)*4.5;n.who.area=p.area;n.who.yaw=p.yaw+std::f32::consts::PI;
                game.world.start_embrace(0,Embrace::Front,&game.atlas,&game.rules).unwrap();
                game.pair_camera(Embrace::Front);self.next();
            }
            37 if game.world.hug.is_some_and(Hug::steady)=>self.key(Key::F,false),
            38 if game.world.hug.is_some_and(rgsn3::links::can_lie_down)=>{
                self.standing=game.scene_camera.unwrap().focus.y;
                self.press_hip(game,ctx,39);
            }
            39|42=>self.point(self.origin+egui::vec2(56.,0.),None),
            40|43=>self.point(self.origin+egui::vec2(56.,0.),Some(false)),
            41|47 if state.is_some_and(|(code,_,phase,ok)|code=="a50" && phase==Phase::Prepare && ok)=>{
                assert!(route.is_none() && game.scene_camera.unwrap().focus.y<self.standing-2.);
                self.press_hip(game,ctx,self.step+1);
            }
            44 if state.is_some_and(|(code,_,phase,ok)|code=="p40" && phase==Phase::Prepare && ok)=>{
                assert!(route.is_none());
                self.press_hip(game,ctx,45);
            }
            45|48=>self.point(self.origin-egui::vec2(56.,0.),None),
            46|49=>self.point(self.origin-egui::vec2(56.,0.),Some(false)),
            50 if state.is_some_and(|(code,id,_,_)|code=="a50" && id==45)=>{
                assert!(link.unwrap().session.graph().rising());
                self.next();
            }
            51 if link.is_none() && game.scene_camera.is_some()=>{
                assert!(game.world.hug.is_some_and(Hug::kissing));
                assert_eq!(game.scene_camera.unwrap().focus.y,self.standing);
                self.key(Key::F2,false);
            }
            52 if self.age>4 && game.page==Page::Studio=>self.click(ctx,"身形"),
            53 if self.age>4 && game.tab==5=>{
                for label in ["腰部粗细","臀部大小","乳头色调","阴毛浓密度","乳房朝向·内外","乳房朝向·上下","阴唇颜色","外阴颜色"]{
                    assert!(text(ctx,label).is_some(),"{label}");
                }
                if self.capture(ctx,"controls-body"){
                    let knob=text(ctx,"胸部大小").unwrap()-egui::vec2(120.,0.);
                    self.click=true;self.point(knob,Some(true));
                }
            }
            54 if self.age>4=>{
                assert_ne!(game.world.residents[0].look.body.bust,1.);
                self.click(ctx,"撤销");
            }
            55 if self.age>3=>{
                assert_eq!(game.world.residents[0].look.body.bust,1.);
                self.click(ctx,"重做");
            }
            56 if self.age>3=>{
                assert_ne!(game.world.residents[0].look.body.bust,1.);
                self.click=true;self.point(text(ctx,"乳房朝向·内外").unwrap()-egui::vec2(120.,0.),Some(true));self.step=150;
            }
            150 if self.age>3=>{
                assert_ne!(game.world.residents[0].look.body.bust_spread,0.);
                self.click=true;self.point(text(ctx,"乳房朝向·上下").unwrap()-egui::vec2(120.,0.),Some(true));
            }
            151 if self.age>3=>{
                assert_ne!(game.world.residents[0].look.body.bust_lift,0.);
                self.click(ctx,"临时隐藏衣物预览");
                if self.step==152{self.step=57;}
            }
            57 if self.age>3=>{
                assert!(game.stage.preview_body && game.stage.pair_objects(0).unwrap().1.preview_unclothed);
                assert!(game.world.residents[0].look.removed_parts.is_empty());
                self.click(ctx,"还原身形");
            }
            58 if self.age>3=>{
                assert_eq!(game.world.residents[0].look.body,Default::default());
                self.click(ctx,"外观");
            }
            59 if self.age>3=>{
                assert!(!game.stage.preview_body && !game.stage.pair_objects(0).unwrap().1.preview_unclothed);
                self.key(Key::Escape,false);
            }
            60..=95|160..=180|260..=267=>self.daily(game,ctx),
            200.. => self.check_family(game,ctx),
            _=>{}
        }
    }
}
