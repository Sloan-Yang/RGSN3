//! Native daily-life checks on the same disposable world as the gesture run.
use super::*;
use std::f32::consts::{FRAC_PI_2, PI};

impl Controls {
    fn bedroom(&self,game:&mut Game){
        game.world=World::new(&game.lib,&game.atlas).unwrap();
        game.visit(6);
        let nav=&game.atlas.maps[&6];
        let p=&mut game.world.player;
        p.pos=nav.ground(Vec3::new(26.,0.,7.));p.yaw=0.;
        let n=&mut game.world.residents[0];
        n.redirect();n.who.area=6;n.who.pos=nav.ground(Vec3::new(21.,0.,7.));n.delay=90.;
        game.orbit=Orbit::follow(p);
    }

    pub(super) fn daily(&mut self,game:&mut Game,ctx:&Context){
        let w=&game.world;
        let p=&w.player;
        let n=&w.residents[0];
        let sx=game.stage.player_model();
        match self.step {
            60 if game.page==Page::Play=>{
                game.world=World::new(&game.lib,&game.atlas).unwrap();
                game.orbit=Orbit::follow(&game.world.player);
                game.orbit.yaw+=0.7;self.yaw=game.orbit.yaw;
                self.key(Key::C,false);
            }
            61 if self.age==3=>{
                assert!(p.air_height()>4.4 && sx.world.w_axis.y>p.pos.y+4.4);
                assert_eq!(game.orbit.yaw,self.yaw);assert_eq!(sx.motion.clip,3);
                self.capture(ctx,"jump");self.next();
            }
            62 if self.age>=7=>{
                assert!(p.jump_phase().is_none() && (sx.world.w_axis.y-p.pos.y).abs()<0.01);
                self.key(Key::Home,false);
            }
            63=>{
                assert_eq!(game.orbit.yaw,p.yaw);
                game.world.player.pos=game.atlas.maps[&4].ground(Vec3::new(-5.,0.,0.));
                self.next();
            }
            64 if self.age>3=>{
                assert!(text(ctx,"O  坐到椅子").is_some());self.key(Key::O,false);
            }
            65 if self.age>10=>{
                assert_eq!(p.activity,Activity::Sit);self.key(Key::F,false);
            }
            66 if self.age>8=>{
                assert_eq!(p.activity,Activity::Idle);
                game.world.player.pos=game.atlas.maps[&4].ground(Vec3::new(15.5,0.,17.));
                game.world.player.yaw=PI;
                self.next();
            }
            67 if self.age>3=>self.click(ctx,"O  坐到沙发"),
            68 if self.age>11=>{
                assert_eq!(p.activity,Activity::Sit);self.key(Key::F,false);
            }
            69 if self.age>8=>{
                game.world=World::new(&game.lib,&game.atlas).unwrap();
                game.world.residents[0].needs.hunger=90.;
                game.world.interact(Interact::Meal,&game.atlas,&game.rules).unwrap();
                assert_eq!(game.world.residents[0].needs.hunger,90.);
                // Look down the aisle from above the dining table's COL
                // rail (y=12.4), rather than clipping the camera to the host.
                let d=Vec3::new(7.,10.,21.);
                game.orbit=Orbit{yaw:PI+d.x.atan2(d.z),pitch:(d.y/d.length()).asin(),distance:d.length(),height:17.5,first_person:false,watch:false};
                self.next();
            }
            70 if self.age>32=>{
                let (_,ax)=game.stage.pair_objects(0).unwrap();
                assert_eq!((p.activity,n.who.activity,sx.motion.clip),(Activity::Eat,Activity::Eat,6));
                assert!(matches!(ax.motion.clip,431|436|441|446));
                assert!(n.needs.hunger>0. && n.needs.hunger<90.);
                if self.capture(ctx,"meal-served"){self.key(Key::F,false);}
            }
            71 if self.age==13=>{
                assert_eq!((p.activity,n.who.activity),(Activity::Idle,Activity::Eat));
                self.origin=egui::pos2(n.who.pos.x,n.who.pos.z);
                self.standing=n.who.pos.y;
                self.yaw=n.who.yaw;
                game.orbit=Orbit{yaw:3.02,pitch:0.27,distance:28.,height:11.,first_person:false,watch:true};
                game.world.advance(n.until-w.minutes,&game.rules);
            }
            71 if self.age>13=>{
                let (_,ax)=game.stage.pair_objects(0).unwrap();
                let seat=Vec3::new(self.origin.x,self.standing,self.origin.y);
                let root=ax.world.w_axis.truncate();
                let nav=&game.atlas.maps[&4];
                assert_eq!(n.who.activity,Activity::Idle);
                assert!(n.needs.hunger<1. && n.who.pos.distance(seat)<2.);
                assert!(root.distance(seat)<2. && (n.who.yaw-self.yaw).abs()<0.01);
                match ax.motion.clip{
                    432|437|442|447=>{assert!(root.distance(seat)<0.01);return}
                    367=>{
                        if ax.motion.seconds>0.55{
                            assert!(root.distance(n.who.pos)<0.01);
                            self.capture(ctx,"meal-rise");
                        }
                        return
                    }
                    1=>{
                        assert!(matches!(self.saved,Some("meal-rise"|"meal-standing")));
                        assert!(root.distance(n.who.pos)<0.01);
                        assert!(nav.floor(root).is_some_and(|y|(root.y-y).abs()<0.01));
                        assert!(nav.body_clear(root,1.85*n.look.width,19.));
                        let hip=ax.rig.joint_position("a01_j_hip_01").unwrap();
                        assert!(hip.y-root.y>11. && (hip-root).with_y(0.).length()<1.);
                        if !self.capture(ctx,"meal-standing"){return}
                    }
                    id=>panic!("unexpected dining exit AX {id}"),
                }
                game.world=World::new(&game.lib,&game.atlas).unwrap();
                game.visit(76);
                let nav=&game.atlas.maps[&76];
                game.world.player.pos=nav.ground(Vec3::new(-80.,0.,15.));
                game.world.player.yaw=FRAC_PI_2;
                let n=&mut game.world.residents[0];
                n.redirect();n.who.area=76;n.who.pos=nav.ground(Vec3::new(-27.,-13.,24.));n.delay=90.;
                game.orbit=Orbit::follow(&game.world.player);
                self.next();
            }
            72 if self.age>3=>{
                assert_eq!((p.activity,n.who.activity),(Activity::Idle,Activity::Swim));
                self.key(Key::W,true);
            }
            73=>{
                assert_eq!(p.activity,Activity::Walk);assert_eq!(sx.motion.clip,2);
                assert!(p.pos.x > -78.5 && sx.motion.seconds>=0.13);
                self.next();
            }
            74=>self.key(Key::W,false),
            75 if p.activity==Activity::Swim=>self.next(),
            76 if p.pos.x>=-30.=>{
                let (_,ax)=game.stage.pair_objects(0).unwrap();
                assert_eq!((sx.motion.clip,ax.motion.clip),(4,4));
                let surface=game.atlas.maps[&76].swim_surface(p.pos).unwrap();
                for (rig,name) in [(&sx.rig,"s01_j_neck_01"),(&ax.rig,"a01_j_neck_01")]{
                    let y=rig.joint_position(name).unwrap().y;
                    assert!((surface-0.5..surface+2.).contains(&y),"{name} {y} water {surface}");
                }
                assert!((game.scene_camera.unwrap().focus.y-surface-1.).abs()<0.05);
                if self.capture(ctx,"pool-swim"){self.key(Key::S,false);}
            }
            77 if p.pos.x< -63.=>{
                assert_eq!((p.activity,sx.motion.clip),(Activity::Run,3));
                self.next();
            }
            78=>{self.bedroom(game);self.next();}
            79 if self.age>=4=>{
                assert!(text(ctx,"O  坐到床边").is_some());self.key(Key::O,false);
            }
            80 if self.age>=10=>{
                assert_eq!(p.activity,Activity::Sit);self.key(Key::F,false);
            }
            81 if self.age>=10=>self.key(Key::I,false),
            82 if self.age>=10=>{
                assert_eq!(w.hands,Some(0),"{}: {:?} facing {} / {:?}, following={}",
                    game.notice.0,p.pos,p.yaw,n.who.pos,n.following);
                assert!(w.can_sleep_together(&game.atlas.maps[&6],&game.rules));
                if self.capture(ctx,"bedside-together"){self.click(ctx,"一起睡觉");}
            }
            83 if game.page==Page::Sleep && game.stage.asleep(w)=>{
                assert_eq!((p.activity,n.who.activity,w.sleep_partner,w.hands),(Activity::Rest,Activity::Rest,Some(0),None));
                assert!(p.pos.distance(n.who.pos)>=4. && (p.pos.y-n.who.pos.y).abs()<0.01);
                assert!(text(ctx,"一起睡到早上").is_some_and(|pos|pos.y<ctx.screen_rect().center().y));
                self.standing=game.scene_camera.unwrap().focus.y;
                self.at=w.minutes;
                if self.capture(ctx,"shared-sleep"){self.click(ctx,"一起小睡一小时");}
            }
            84 if game.page==Page::Play=>{
                let (_,ax)=game.stage.pair_objects(0).unwrap();
                assert_eq!(w.minutes,self.at+60.);
                assert_eq!((p.activity,n.who.activity,w.sleep_partner),(Activity::Idle,Activity::Idle,None));
                assert_eq!(n.affection,40.);
                assert_eq!((sx.motion.clip,ax.motion.clip),(14,343));
                assert!((game.scene_camera.unwrap().focus.y-self.standing).abs()<0.01);
                assert!((p.pos.y-5.).abs()<0.2 && (n.who.pos.y-5.).abs()<0.2);
                let y=sx.rig.joint_position("s01_j_neck_01").unwrap().y;
                assert!((5.0..9.0).contains(&y),"not waking from a lying pose: {y}");
                self.capture(ctx,"shared-wake");self.next();
            }
            85 if self.age==6=>{
                assert_eq!(sx.motion.clip,14);
                let height=game.scene_camera.unwrap().focus.y;
                assert!(height>self.standing && height<p.pos.y+game.orbit.height);
                assert!(sx.world.w_axis.y>=4.9 && sx.rig.joint_position("s01_j_hip_01").unwrap().y>6.);
                self.capture(ctx,"shared-rise");self.next();
            }
            86 if self.age>=18=>{
                let (_,ax)=game.stage.pair_objects(0).unwrap();
                assert_eq!((sx.motion.clip,ax.motion.clip),(1,1));
                assert!(game.wake_focus.is_none() && (game.scene_camera.unwrap().focus.y-p.pos.y-game.orbit.height).abs()<0.01);
                assert!(p.pos.y>4.8 && n.who.pos.y>4.8);
                self.bedroom(game);self.key(Key::I,false);
            }
            87 if self.age>=9=>{
                self.events.push(Event::Key{key:Key::X,physical_key:Some(Key::X),pressed:true,repeat:false,
                    modifiers:Modifiers{ctrl:true,..Default::default()}});
                self.next();
            }
            88 if game.page==Page::Sleep=>{
                assert_eq!(w.sleep_partner,Some(0));self.key(Key::Escape,false);
            }
            89 if self.age>=4=>{
                assert_eq!((w.sleep_partner,p.activity,n.who.activity),(None,Activity::Idle,Activity::Idle));
                assert_eq!(n.affection,0.);
                self.bedroom(game);self.key(Key::Num8,false);
            }
            90 if game.page==Page::Sleep && self.age>=4=>{
                self.at=w.minutes;self.click(ctx,"小睡一小时");
            }
            91 if game.page==Page::Play=>{
                assert_eq!(w.minutes,self.at+60.);
                assert_eq!(sx.motion.clip,14);
                assert!(sx.world.w_axis.y>=4.9 && p.pos.y>4.8);
                self.next();
            }
            92 if self.age>=15=>{
                assert_eq!(sx.motion.clip,1);
                assert!(p.pos.y>4.8);
                self.bedroom(game);self.key(Key::X,true);self.step=160;
            }
            160 if self.age>=35 && n.who.activity==Activity::Rest=>{
                assert!(game.world.hug.is_none() && text(ctx,"Y  轻唤").is_some());
                let (_,ax)=game.stage.pair_objects(0).unwrap();
                assert_eq!(ax.face.blink,1.);
                let at=ax.world.w_axis.truncate();
                self.origin=egui::pos2(at.x,at.z);
                self.standing=at.y;
                if self.capture(ctx,"bedside-call"){self.key(Key::Y,false);}
            }
            161 if self.age>=4=>{
                assert_eq!(n.who.activity,Activity::FloorLie);
                assert!(w.hug.is_none() && text(ctx,"正在醒来").is_some());
                self.key(Key::Y,false);
            }
            162 if self.age>=18=>{
                assert!(w.hug.is_none() && game.linked.is_none() && p.activity==Activity::Idle);
                let (_,ax)=game.stage.pair_objects(0).unwrap();
                assert_eq!(ax.motion.clip,333);
                assert!(ax.world.w_axis.truncate().distance(Vec3::new(self.origin.x,self.standing,self.origin.y))<0.01);
                if self.capture(ctx,"bedside-awake"){self.click(ctx,"Y  邀请");}
            }
            163 if w.hug.is_some_and(Hug::steady) && text(ctx,"F  亲吻").is_some()=>{
                let (_,ax)=game.stage.pair_objects(0).unwrap();
                assert_eq!((sx.motion.clip,ax.motion.clip),(112,112));
                assert!(ax.world.w_axis.truncate().distance(Vec3::new(self.origin.x,self.standing,self.origin.y))<0.02);
                let hip=|o:&rgsn3::gpu::Object,j|o.rig.joint_position(j).unwrap();
                let delta=hip(sx,"s01_j_hip_01")-hip(ax,"a01_j_hip_01");
                assert!(delta.y>1. && delta.with_y(0.).length()<2.3,"approach gap {delta:?}");
                assert!(game.linked.is_none());
                if self.capture(ctx,"bedside-approach"){self.click(ctx,"F  亲吻");}
            }
            164 if w.hug.is_some_and(Hug::kissing) && text(ctx,"F8  进入待机").is_some()=>self.key(Key::F8,false),
            165 if game.linked.as_ref().is_some_and(|l|matches!(l.state(),("a40",_,Phase::Wait,true)))=>{
                let link=game.linked.as_ref().unwrap();
                let (_,ax,sx)=link.pick_objects().unwrap();
                let at=Vec3::new(self.origin.x,self.standing,self.origin.y);
                assert!(ax.world.w_axis.truncate().distance(at)<0.02 && sx.world.w_axis.truncate().distance(at)<0.02);
                assert!(sx.world.z_axis.truncate().dot(forward(n.who.yaw))>0.99 && !link.pulse.active);
                self.key(Key::J,false);
            }
            166 if game.linked.is_none() && game.scene_camera.is_some()=>{
                assert!(w.hug.is_some_and(Hug::kissing));
                self.key(Key::J,false);
            }
            167 if w.hug.is_none()=>{
                assert_eq!((p.activity,n.who.activity),(Activity::Idle,Activity::FloorLie));
                assert!((p.pos.z-7.).abs()<0.1 && n.who.pos.y>4.8);
                game.world=World::new(&game.lib,&game.atlas).unwrap();
                let nav=&game.atlas.maps[&4];
                let seat=nav.anchors.iter().find(|s|s.name.eq_ignore_ascii_case("mj02_n_isu07_s")).unwrap();
                let guest=rgsn3::duet::companion_seat(nav,seat).unwrap();
                let w=&mut game.world;
                w.player.use_anchor(seat,Activity::Sit);
                let guest_actor=&mut w.residents[0];
                guest_actor.redirect();
                guest_actor.who.use_anchor(guest,Activity::SideLean);
                guest_actor.until=w.minutes+45.;
                guest_actor.look.body.bust_lift=12.;
                w.start_embrace(0,Embrace::Seated,&game.atlas,&game.rules).unwrap();
                game.pair_camera(Embrace::Seated);
                game.orbit.yaw=game.world.player.yaw+PI+0.78;game.orbit.pitch=0.38;game.orbit.height=14.;
                self.next();
            }
            168|172 if game.linked.is_none() && game.scene_camera.is_some() && w.hug.is_some_and(Hug::steady)=>{
                assert!(game.stage.seat.is_some());
                self.key(Key::F8,false);
            }
            169|173 if game.linked.as_ref().is_some_and(|l|matches!(l.state(),("f70",_,Phase::Wait,true)))=>{
                let (_,_,sx)=game.linked.as_ref().unwrap().pick_objects().unwrap();
                assert!(sx.world.z_axis.truncate().dot(forward(p.yaw))>0.99);
                if self.step==173 || self.capture(ctx,"sofa-f70"){self.key(Key::X,self.step==173);}
            }
            170|174 if game.linked.as_ref().is_some_and(|l|matches!(l.state(),(_,_,Phase::Prepare,true)))=>{
                let link=game.linked.as_ref().unwrap();
                let (code,name)=if self.step==170{("q70","sofa-q70")}else{("q80","sofa-q80")};
                assert_eq!(link.state().0,code);
                let (_,ax,sx)=link.pick_objects().unwrap();
                let hip=sx.rig.joint_position("s01_j_hip_01").unwrap();
                let knee=sx.rig.joint_position("s01_j_legl_01").unwrap();
                let rim=game.stage.seat.unwrap().rim;
                assert!((knee-hip).dot(forward(p.yaw))>2.5 && (hip-rim).dot(forward(p.yaw))< -1.);
                assert!(hip.y>rim.y+1. && ax.rig.joint_position("a01_j_hip_01").unwrap().y>hip.y+2.);
                assert!(ax.world.z_axis.truncate().normalize().dot(forward(p.yaw))>0.99);
                if self.capture(ctx,name){self.key(Key::J,false);}
            }
            171 if game.linked.is_none() && game.scene_camera.is_some()=>self.next(),
            175 if game.linked.is_none() && game.scene_camera.is_some()=>{
                assert_eq!(w.hug.unwrap().kind,Embrace::Seated);
                self.key(Key::F3,false);
            }
            176 if game.page==Page::People && self.age>=5=>{
                assert!(text(ctx,"清洁度").is_some() && text(ctx,"饥饿").is_some() && text(ctx,"疲劳").is_some());
                assert!(text(ctx,&format!("{:.0} / 100",100.-n.needs.hygiene)).is_some());
                if self.capture(ctx,"resident-status"){self.click(ctx,"新建并编辑");}
            }
            177 if game.page==Page::Studio && self.age>=5=>{
                assert_eq!(w.npc().unwrap().who.name,"斉藤莉央");
                self.click(ctx,"00986");
            }
            178 if self.age>=4=>self.click(ctx,"111 · 淑妃"),
            179 if self.age>=5=>{
                let added=w.npc().unwrap();
                assert_eq!(added.look.model,"111");
                assert_eq!(added.who.name,"淑妃");
                if self.capture(ctx,"controls-new-name"){self.click(ctx,"淑妃");}
            }
            180 if self.age>=3=>{
                self.events.push(Event::Text("夏".into()));
                self.next();self.step=260;
            }
            260 if self.age>=3=>{
                let name=&w.npc().unwrap().who.name;
                assert!(name.contains('夏'));
                self.world=name.as_bytes().to_vec();
                self.click(ctx,"111");
            }
            261 if self.age>=4=>self.click(ctx,"01F · 林黛玉2"),
            262 if self.age>=5=>{
                let added=w.npc().unwrap();
                assert_eq!(added.look.model,"01F");
                assert_eq!(added.who.name.as_bytes(),self.world);
                self.click(ctx,"使用原名");
            }
            263 if self.age>=3=>{
                assert_eq!(w.npc().unwrap().who.name,"林黛玉2");
                self.click(ctx,"撤销");
            }
            264 if self.age>=3=>{
                assert_eq!(w.npc().unwrap().who.name.as_bytes(),self.world);
                self.click(ctx,"完成");
            }
            265 if game.page==Page::Play && self.age>=3=>{
                let mut saved:World=serde_json::from_slice(&serde_json::to_vec(w).unwrap()).unwrap();
                let added=saved.npc().unwrap();
                assert_eq!(added.who.name.as_bytes(),self.world);
                let card=rgsn3::profile::Card::from_npc(added);
                let i=card.spawn(&mut saved,&game.atlas,&game.lib).unwrap();
                assert_eq!(saved.residents[i].who.name.as_bytes(),self.world);
                println!("Control smoke passed: F7/live picking, off-target orbit, reversed views, release and spill, communication + kneeling, zoom, walk/jump, chairs, rotated F70/Q70/Q80 sofa, meal, swimming, sleep/wake, invitation into A40, body editor, new resident names, rename, undo and cards ({} frames)",self.frames);
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);self.next();
            }
            _=>{}
        }
    }
}
