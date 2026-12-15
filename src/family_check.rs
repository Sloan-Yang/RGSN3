//! Disposable native window, using the same key, text hit-testing and screenshot
//! pipeline as the other controls checks. Only the game clock is fast-forwarded.
use super::*;
use rgsn3::{family::DAY, rhythm::Pulse};
use std::f32::consts::{FRAC_PI_2, PI};

impl Controls {
    pub(in crate::app) fn family_run() -> Self { Self {step:200,..Default::default()} }

    fn family_time(&self, game:&mut Game, days:f32) {
        let w=&mut game.world;
        let minutes=self.at+days*DAY-w.minutes;
        assert!(minutes>=0.);
        w.advance(minutes,&game.rules);
        for n in &mut w.residents {
            if n.who.infant(){continue}
            n.redirect(); n.delay=100.; n.needs=Needs::default();
        }
        w.tick(&game.atlas,&game.rules,Input::default(),0.);
        w.validate(&game.lib,&game.atlas).unwrap();
        game.notice.1=0.;w.family_notice=None;
    }

    pub(super) fn check_family(&mut self, game:&mut Game, ctx:&Context) {
        if self.age>4 && game.page==Page::Play {assert!(game.scene_camera.is_some(),"{}",game.notice.0);}
        let step=self.step;
        match step {
            200 if self.age>=5=>{
                game.rules.social.enabled=false;
                game.rules.conception_chance=1.;
                let w=&mut game.world;
                let m=&mut w.residents[0];
                m.who.pos=w.player.pos+forward(w.player.yaw)*4.9;
                m.who.yaw=w.player.yaw+PI;
                m.delay=100.;
                game.options.markers=false;
                game.orbit=Orbit{yaw:w.player.yaw+FRAC_PI_2,pitch:0.15,distance:26.,height:10.,first_person:false,watch:false};
                self.key(Key::X,false);
            }
            201 if self.age>=3=>{
                assert!(game.world.strike.is_some(),"{}",game.notice.0);
                assert_eq!(game.world.residents[0].who.stamina,82.);
                if self.capture(ctx,"family-punch"){self.next();}
            }
            202 if game.world.strike.is_none()=>{
                self.pace=game.world.residents[0].who.stamina;
                self.key(Key::T,false);
            }
            203 if self.age>=3=>{
                assert!(game.world.strike.is_some());
                assert!((game.world.residents[0].who.stamina-(self.pace-11.)).abs()<0.001);
                if self.capture(ctx,"family-slap"){self.next();}
            }
            204 if game.world.strike.is_none()=>{
                game.world.residents[0].who.stamina=3.;
                self.key(Key::X,false);self.step=240;
            }
            240 if self.age>=5=>{
                assert_eq!(game.world.residents[0].who.stamina,0.);
                assert_eq!(game.stage.pair_objects(0).unwrap().1.motion.clip,329);
                self.next();
            }
            241 if self.age>=16=>{
                let n=&game.world.residents[0];
                let (_,a)=game.stage.pair_objects(0).unwrap();
                assert_eq!(a.motion.clip,330);
                assert!(a.rig.joint_position("a01_j_hip_01").unwrap().y-n.who.pos.y<3.);
                assert!(text(ctx,"瘫坐休息").is_some());
                if self.capture(ctx,"family-exhausted"){self.key(Key::T,false);}
            }
            242 if self.age>=3=>{
                assert!(game.world.strike.is_none());
                assert_eq!(game.stage.pair_objects(0).unwrap().1.motion.clip,330);
                game.world.advance(18.,&game.rules);
                self.next();
            }
            243 if game.stage.pair_objects(0).unwrap().1.motion.clip==331=>{
                if self.age>=2 && self.capture(ctx,"family-rise"){self.next();}
            }
            244 if game.world.residents[0].who.activity==Activity::Idle=>{
                assert_eq!(game.stage.pair_objects(0).unwrap().1.motion.clip,1);
                self.key(Key::T,true);
            }
            245=>{
                assert!(game.world.residents[0].following && game.world.strike.is_none());
                self.key(Key::T,true);
            }
            246=>{
                assert!(!game.world.residents[0].following && game.world.strike.is_none());
                self.key(Key::F2,false);
            }
            247 if game.page==Page::Studio && self.age>4=>{
                assert!(text(ctx,"未怀孕").is_some() && text(ctx,"预产").is_none());
                if self.capture(ctx,"family-not-pregnant"){self.key(Key::Escape,false);}
            }
            248 if game.page==Page::Play=>{
                game.hud=false; game.player_view=PlayerView::Hidden; game.environment=false; game.options.clip=false;
                game.frozen=true;
                game.orbit=Orbit{yaw:1.88,pitch:0.05,distance:25.,height:10.,first_person:false,watch:true};
                self.next();self.step=205;
            }
            205 if self.age>4 && self.capture(ctx,"family-day0")=>{
                let w=&mut game.world;
                w.hug=Some(Hug::new(0, Embrace::Front));
                w.reward_link(0,Pulse{dt:0.1,code:"p40",clip:24,male_peak:true,route:Some(Route::Vaginal),..Default::default()},&game.rules);
                w.hug=None;
                self.at=w.minutes;
                self.next();
            }
            206..=208 if self.age>4=>{
                let day=self.step-205;
                assert_eq!(game.world.residents[0].look.pregnancy_day,day as u8);
                if self.capture(ctx,["family-day1","family-day2","family-day3"][day-1]) {
                    if day<3 { self.family_time(game,day as f32); self.next(); }
                    else { game.hud=true; self.key(Key::F2,false); self.step=249; }
                }
            }
            249 if game.page==Page::Studio && self.age>4=>{
                assert!(text(ctx,"已怀孕 · 第 3 / 3 天").is_some() && text(ctx,"预产").is_some());
                if self.capture(ctx,"family-pregnant"){self.key(Key::F3,false);self.step=209;}
            }
            209 if game.page==Page::People && self.age>4=>{
                assert!(text(ctx,"已怀孕 · 第 3 / 3 天").is_some() && text(ctx,"预产").is_some());
                self.click(ctx,"亲属列表");
            }
            210 if game.family_tab && self.age>4=>{
                assert!(text(ctx,"预产").is_some() && text(ctx,"原生代").is_some());
                if self.capture(ctx,"family-pregnancy-menu"){self.key(Key::Escape,false);}
            }
            211 if game.page==Page::Play && self.age>2=>{
                self.family_time(game,3.);
                assert_eq!(game.world.residents.len(),2);
                assert!(game.world.feeding(1) && game.world.carried_by(1)==Some(0));
                self.key(Key::G,false);self.step=250;
            }
            250 if game.page==Page::Talk && self.age>3=>{
                assert!(text(ctx,"未怀孕").is_some() && text(ctx,"预产").is_none());
                self.key(Key::Escape,false);
            }
            251 if game.page==Page::Play=>{
                game.world.selected=1;
                game.hud=false; game.frozen=false;
                game.orbit=Orbit{yaw:PI+0.22,pitch:0.08,distance:18.,height:12.,first_person:false,watch:true};
                self.next();self.step=212;
            }
            212 if self.age>6 && self.capture(ctx,"family-nursing")=>{
                game.orbit.yaw=FRAC_PI_2+0.22;
                self.next();
            }
            213 if self.age>4 && self.capture(ctx,"family-nursing-side")=>{
                self.family_time(game,3.+40./DAY);
                game.orbit.yaw=PI-0.36;
                self.next();
            }
            214 if self.age>5=>{
                assert!(!game.world.feeding(1) && game.world.carried_by(1)==Some(0));
                if self.capture(ctx,"family-held"){ game.hud=true; self.key(Key::F3,false); }
            }
            215 if self.age>4 && game.page==Page::People=>{
                for s in ["请妈妈抱喂","母亲","父亲","旅人","婴幼儿","出生于"] { assert!(text(ctx,s).is_some(),"{s}"); }
                if self.capture(ctx,"family-roster"){self.click(ctx,"请妈妈抱喂");}
            }
            216 if self.age>4 && game.page==Page::Play=>{
                assert!(game.world.feeding(1) && game.orbit.watch && game.world.carried_by(1)==Some(0));
                game.hud=false;
                self.family_time(game,7.);
                self.family_time(game,7.+40./DAY);
                game.orbit.yaw=PI+0.45;game.orbit.distance=21.;
                self.next();
            }
            217 if self.age>5 && self.capture(ctx,"family-age4")=>{
                self.family_time(game,8.);
                game.orbit=Orbit{yaw:PI+0.22,pitch:0.06,distance:26.,height:9.8,first_person:false,watch:true};
                self.next();
            }
            218..=222 if self.age>5=>{
                let k=self.step-218;
                let ages=[5,11,12,17,18];
                let age=ages[k];
                let w=&game.world;
                assert_eq!(w.residents[1].who.family.age,age);
                assert!(!w.residents[1].who.can_date_player(&w.player));
                assert_eq!(w.carried_by(1),None);
                if self.capture(ctx,["family-age5","family-age11","family-age12","family-age17","family-age18"][k]) {
                    if age==18 { game.hud=true; self.key(Key::F3,false); }
                    else if age==17 { self.key(Key::F2,false); self.step=230; }
                    else {self.family_time(game,3.+ages[k+1] as f32);self.next();}
                }
            }
            230 if self.age>4=>{
                assert!(game.page==Page::People && game.family_tab && text(ctx,"青少年").is_some());
                assert!(text(ctx,"与伴侣计划要孩子").is_none());
                self.key(Key::Escape,false);
            }
            231 if game.page==Page::Play && self.age>3=>self.key(Key::F7,false),
            232 if self.age>2=>{
                assert!(game.deck.is_none() && game.linked.is_none());
                self.family_time(game,21.);
                self.age=0;self.step=222;
            }
            223 if game.page==Page::People && self.age>4=>{
                assert!(text(ctx,"成年伴侣").is_some());
                self.click(ctx,"与伴侣计划要孩子");
            }
            224 if self.age>4=>{
                assert_eq!(game.world.residents[1].look.pregnancy_day,1);
                // The clock kept running between her eighteenth birthday and
                // the player opening F3. Count from the actual planning click.
                self.at=game.world.minutes;
                self.family_time(game,3.);
                assert_eq!(game.world.residents.len(),3);
                game.world.selected=2;self.next();
            }
            225 if self.age>4=>{
                assert!(text(ctx,game.world.residents[1].partner_name()).is_some());
                if self.capture(ctx,"family-next-generation") {
                    println!("Family smoke passed: X/T, AX 329/330/331, Shift+T, F2/F3 pregnancy 1/2/3, covered care, ages 0/4/5/11/12/17/18, second generation ({} frames)",self.frames);
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);self.next();
                }
            }
            _=>{}
        }
    }
}
