//! Native pointer regression in a disposable world; never writes player saves.
use super::*;
use glam::Mat4;

#[derive(Default)]
pub(super) struct ClothingSmoke{
    frame:u32,
    point:egui::Pos2,
    target:Option<(usize,u16)>,
    original:Option<Appearance>,
    pose:Vec<Mat4>,
    motion_seconds:f32,
    position:Vec3,
    dropped_at:Vec3,
    yaw:f32,
    received:usize,
    full_pixels:usize,
}
impl ClothingSmoke{
    const SHOTS:&'static [(u32,&'static str)]=&[
        (2,"clothing-hover"),(6,"clothing-removed"),(16,"clothing-editor"),(23,"clothing-restored"),
        (44,"clothing-ground"),(52,"clothing-picked-up"),
    ];
    fn locate(game:&Game,ctx:&Context)->(egui::Pos2,(usize,u16)){
        let camera=game.scene_camera.expect("rendered clothing camera");
        let screen=ctx.screen_rect();
        let [width,height]=game.stage.gpu.size();
        let aspect=width as f32/height as f32;
        let mut first=None;
        // A bounded screen scan exercises the same rays as the real pointer.
        for y in 8..=32{
            for x in 14..=26{
                let at=glam::Vec2::new(x as f32/40.,y as f32/40.);
                let (origin,direction)=camera.ray(at,aspect);
                if let Some(hit)=game.stage.pick(origin,direction,game.linked.as_ref().and_then(actions::Linked::pick_objects)).and_then(SceneHit::garment){
                    if hit.on_ground{continue}
                    let Garment::Resident(i,slot)=hit.item else{continue};
                    let result=(screen.min+egui::vec2(at.x*screen.width(),at.y*screen.height()),(i,slot));
                    if slot==201{return result}
                    if first.is_none(){first=Some(result);}
                }
            }
        }
        first.expect("a visible garment in the native viewport")
    }
    fn locate_floor(&mut self,game:&Game,ctx:&Context,item:Garment){
        let camera=game.scene_camera.unwrap();
        let [width,height]=game.stage.gpu.size();
        let aspect=width as f32/height as f32;
        let screen=ctx.screen_rect();
        let (_,drop)=game.world.floor_items().find(|(key,_)|*key==item).unwrap();
        assert_eq!(drop.pos,self.dropped_at,"a dropped piece must not follow its owner");
        for radius in 0..=15{
            for step in 0..16{
                let p=drop.pos+Vec3::Y*0.15+forward(step as f32*std::f32::consts::TAU/16.)*(radius as f32*0.15);
                let Some(at)=camera.screen(p,aspect)else{continue};
                let (origin,direction)=camera.ray(at,aspect);
                if game.stage.pick(origin,direction,None)==Some(SceneHit::Clothing(ClothingHit{item,on_ground:true})){
                    self.point=screen.min+egui::vec2(at.x*screen.width(),at.y*screen.height());
                    return
                }
            }
        }
        panic!("no visible floor mesh at {:?} for {item:?}",drop.pos);
    }
    pub(super) fn keys(&self,raw:&mut egui::RawInput){
        raw.events.retain(|e|!matches!(e,egui::Event::PointerMoved(_)|egui::Event::PointerButton{..}|egui::Event::PointerGone|egui::Event::Key{..}));
        raw.modifiers=Default::default();
        let f=self.frame;
        raw.modifiers.alt=matches!(f,42..=52|56..=60);
        let point=if matches!(f,10|11|46|47){self.point+egui::vec2(64.,0.)}else{self.point};
        if matches!(f,2|3|5|8|9|10|11|26|27|28|35|36|37|43|45|46|47|50|51|52|58..=60){raw.events.push(egui::Event::PointerMoved(point));}
        if matches!(f,3|5|9|11|27|28|36|37|45|47|51|52|59|60){
            raw.events.push(egui::Event::PointerButton{pos:point,button:egui::PointerButton::Primary,
                pressed:matches!(f,3|9|27|36|45|51|59),modifiers:raw.modifiers});
        }
        if f==15{
            let screen=raw.screen_rect.unwrap_or(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(1280.,800.)));
            raw.events.push(egui::Event::PointerMoved(egui::pos2(screen.right()-80.,screen.center().y)));
        }
        for (key,start) in [(Key::F2,14),(Key::Escape,18),(Key::F2,20),(Key::F8,32),(Key::Space,34),(Key::J,39),(Key::Num3,55),
            (Key::Num1,62),(Key::Num1,64),(Key::Num2,66),(Key::Num2,68),(Key::Num1,70),
            (Key::Num1,72),(Key::Num2,74),(Key::Num2,78),(Key::Num2,80),(Key::Num1,82)]{
            if f==start || f==start+1{
                raw.events.push(egui::Event::Key{key,physical_key:Some(key),pressed:f==start,repeat:false,modifiers:Default::default()});
            }
        }
    }
    pub(super) fn update(&mut self,game:&mut Game,ctx:&Context){
        match self.frame{
            0=>{
                game.world.residents.truncate(1);
                let n=game.world.residents.first_mut().expect("local resident fixture");
                n.redirect();n.who.area=game.world.player.area;n.who.pos=Vec3::new(5.,0.,12.);n.who.yaw=0.;
                n.look.removed_parts.clear();n.look.inner_layer=false;n.look.show_jacket=true;n.look.accessories=true;
                n.store_outfit(0);
                self.position=n.who.pos;self.original=Some(n.look.clone());
                // Same clothing, distinct resident: never duplicate a family ID.
                let card=rgsn3::profile::Card::from_npc(n);
                let other=card.spawn(&mut game.world,&game.atlas,&game.lib).unwrap();
                game.world.residents[other].who.pos=self.position+Vec3::X*2000.;
                game.world.player.pos=self.position;
                game.orbit=Orbit::portrait();self.yaw=game.orbit.yaw;
                game.frozen=true;game.player_view=PlayerView::Hidden;game.environment=false;game.hud=false;
                game.rules.social.enabled=false;game.options.clip=false;game.tab=2;
            }
            1|7|25=>{
                let (point,hit)=Self::locate(game,ctx);
                self.point=point;self.target=Some(hit);
                if self.frame!=7{
                    let object=game.stage.pair_objects(0).unwrap().1;
                    self.pose=object.rig.matrices.clone();self.motion_seconds=object.motion.seconds;
                }
            }
            2=>{
                assert_eq!(game.clothing_hover,self.target.map(|(i,slot)|ClothingHit{item:Garment::Resident(i,slot),on_ground:false}));
                assert_eq!(ctx.output(|o|o.cursor_icon),egui::CursorIcon::None,"use the garment palm, not the OS pointer");
                let palm=egui::LayerId::new(egui::Order::Tooltip,"garment-palm".into());
                assert!(ctx.graphics(|g|g.get(palm).is_some_and(|layer|layer.all_entries().any(|s|matches!(&s.shape,
                    egui::Shape::Circle(c) if c.center.distance(self.point)<6.)))));
            }
            4=>assert!(game.world.residents[0].look.removed_parts.is_empty(),"holding is not another click"),
            5|6=>{
                let slot=self.target.unwrap().1;
                let n=&game.world.residents[0];
                assert_eq!(n.look.removed_parts,std::collections::BTreeSet::from([slot]),"only hit garment removed");
                assert_eq!(n.ground_clothes().map(|d|d.slot).collect::<Vec<_>>(),[slot]);
                assert!(game.world.residents[1].look.removed_parts.is_empty(),"selection must not redirect hit");
                assert_eq!(game.world.selected,0);
                assert_eq!(n.who.pos,self.position);assert_eq!(n.who.activity,Activity::Idle);
                assert!(game.world.hug.is_none());
                assert_eq!(game.stage.pair_objects(0).unwrap().1.rig.matrices,self.pose,"outfit click preserves pose");
                let mut expected=self.original.clone().unwrap();expected.removed_parts.insert(slot);
                assert_eq!(n.look,expected,"other garment and appearance fields unchanged");
            }
            12=>{
                assert_eq!(game.world.residents[0].look.removed_parts.len(),1,"camera drag must not remove a garment");
                assert!(game.world.hug.is_none());assert_eq!(game.world.player.activity,Activity::Idle);
                assert_ne!(game.orbit.yaw,self.yaw,"drag still rotates camera");
                game.orbit=Orbit::portrait();
            }
            16=>{
                assert_eq!(game.page,Page::Studio);
                assert!(game.clothing_hover.is_none(),"editor controls block scene picking");
            }
            17|22=>{
                let n=&mut game.world.residents[0];
                let slot=*n.look.removed_parts.first().expect("removed piece before restoring");
                assert!(n.set_part_removed(slot,false,&game.lib).unwrap());
                if self.frame==22{game.finish_edit();}
            }
            19=>{
                assert_eq!(game.page,Page::Play);
                assert_eq!(game.world.residents[0].look.removed_parts.len(),1,"cancel restores editor snapshot");
            }
            23=>{
                assert_eq!(game.page,Page::Play);
                assert_eq!(&game.world.residents[0].look,self.original.as_ref().unwrap());
                assert!(game.world.residents[0].ground_clothes().next().is_none(),"F2 restore left a duplicate prop");
                let (_,hit)=Self::locate(game,ctx);
                assert_eq!(hit.0,0,"restored garment is pickable again");
            }
            24=>{
                game.world.hug=Some(Hug::new(0,Embrace::Front));game.frozen=false;
            }
            29=>{
                assert_eq!(game.world.residents[0].look.removed_parts.len(),1);
                assert_eq!(game.world.hug.map(|h|h.pose().0),Some(101),"garment click must not release the pair");
                assert!(game.stage.pair_objects(0).unwrap().1.motion.seconds>self.motion_seconds,"paired animation keeps advancing");
            }
            30=>{
                let n=&mut game.world.residents[0];
                let slot=*n.look.removed_parts.first().unwrap();
                n.set_part_removed(slot,false,&game.lib).unwrap();
                game.world.hug=Some(Hug::new(0,Embrace::Behind));
                for _ in 0..120{game.world.tick(&game.atlas,&game.rules,Input::default(),1./60.);}
                assert!(game.world.hug.is_some_and(Hug::steady));
                game.orbit=Orbit::pair(&game.world.player,&game.atlas,Embrace::Behind);
            }
            32=>assert!(game.linked.is_some(),"F8 opens linked scene"),
            34=>{
                let (point,hit)=Self::locate(game,ctx);
                self.point=point;self.target=Some(hit);
                let (_,object,_)=game.linked.as_ref().unwrap().pick_objects().unwrap();
                self.motion_seconds=object.motion.seconds;self.pose=object.rig.matrices.clone();
            }
            38=>{
                let (_,object,_)=game.linked.as_ref().expect("garment click retains linked session").pick_objects().unwrap();
                assert_eq!(game.world.residents[0].look.removed_parts,std::collections::BTreeSet::from([self.target.unwrap().1]));
                assert_eq!(object.motion.seconds,self.motion_seconds,"removal does not restart linked clock");
                assert_eq!(object.rig.matrices,self.pose,"removal preserves linked pose");
            }
            40=>{
                assert!(game.linked.is_none(),"J returns to the ordinary scene");
                let n=&mut game.world.residents[0];
                let slot=self.target.unwrap().1;
                assert!(n.look.shows(slot) && n.look.removed_parts.is_empty() && n.ground_clothes().next().is_none(),
                    "leaving the linked scene must dress its partner and remove the floor copy");
                // An ordinary removal still persists across a save and a walk away.
                n.set_part_removed(slot,true,&game.lib).unwrap();
                game.world.sync_dropped_clothes(&game.atlas);
                self.dropped_at=game.world.residents[0].ground_clothes().next().unwrap().pos;
                game.world=serde_json::from_slice(&serde_json::to_vec(&game.world).unwrap()).unwrap();
                game.world.restore_family().unwrap();
                game.world.validate(&game.lib,&game.atlas).unwrap();
                game.world.residents[0].who.pos+=Vec3::X*10.;
                game.world.selected=1;
                game.environment=true;game.frozen=true;game.orbit=Orbit::portrait();
            }
            42|49=>self.locate_floor(game,ctx,Garment::Resident(0,self.target.unwrap().1)),
            44=>{
                assert_eq!(game.clothing_hover,Some(ClothingHit{item:Garment::Resident(0,self.target.unwrap().1),on_ground:true}));
                assert_eq!(ctx.output(|o|o.cursor_icon),egui::CursorIcon::PointingHand);
            }
            48=>{
                assert_eq!(game.world.residents[0].ground_clothes().count(),1,"drag picked up clothing");
                game.orbit=Orbit::portrait();
            }
            53=>{
                let n=&game.world.residents[0];
                assert_eq!(game.world.selected,0,"pickup goes to owner, not HUD selection");
                assert!(n.ground_clothes().next().is_none());
                assert!(n.look.removed_parts.is_empty() && n.look.shows(self.target.unwrap().1));
                assert!(game.world.residents[1].look.removed_parts.is_empty());
                assert_eq!(game.world.player.activity,Activity::Idle);
                assert_eq!(game.orbit.yaw,self.yaw,"Alt must not mutate the orbit");
            }
            54=>{game.player_view=PlayerView::Hidden;game.world.residents[0].who.pos+=Vec3::X*10.;}
            57=>{
                assert!(game.world.player_undressed);
                self.dropped_at=game.world.player_ground.expect("player outfit").pos;
                self.locate_floor(game,ctx,Garment::Player);
            }
            61=>{
                assert!(!game.world.player_undressed && game.world.player_ground.is_none());
                assert!(game.world.floor_items().next().is_none());
                assert_eq!(game.world.player.activity,Activity::Idle);
                // Isolate the player against the clear color. Read actual GPU
                // pixels rather than inferring the submitted draws from flags.
                game.world=World::new(&game.lib,&game.atlas).unwrap();
                game.world.residents[0].who.area=6;
                game.world.player_detail_hidden=true;
                game.environment=false;game.orbit=Orbit::portrait();
            }
            63|65|67|69|71|75|77|79|81|83=>{
                let image=game.stage.gpu.snapshot().unwrap();
                let clear=image.get_pixel(0,0);
                let pixels=image.pixels().filter(|p|*p!=clear).count();
                assert!(game.world.player_detail_hidden && !game.world.player_undressed && game.world.player_ground.is_none());
                match self.frame{
                    63=>{assert!(pixels>0);self.full_pixels=pixels;}
                    65=>{
                        assert_eq!(pixels,0);
                        // An unrelated mixed-look resident enters the room before 2.
                        let n=&mut game.world.residents[0];
                        n.who.area=game.world.player.area;
                        n.look.hair_parts[0]="01F".into();
                    }
                    67=>{
                        assert!(game.stage.visible_residents().is_empty());
                        assert!(pixels>0 && pixels<self.full_pixels/8,"isolated layer: {pixels}/{}",self.full_pixels);
                        game.world.residents[0].who.area=6;
                    }
                    69|79=>assert_eq!(pixels,0),
                    71=>{
                        assert_eq!(pixels,self.full_pixels);
                        game.orbit.distance=2.4;
                        game.orbit.height=10.8;
                    }
                    75=>{
                        assert!(pixels>0 && game.stage.player_model().draws_player_detail());
                        game.orbit.first_person=true;
                        game.orbit.pitch=1.36;
                        game.orbit.yaw=game.world.player.yaw;
                    }
                    77|81=>{
                        assert!(pixels>0 && game.stage.player_model().draws_player_detail());
                        game.orbit=Orbit::portrait();
                    }
                    _=>assert_eq!(pixels,self.full_pixels),
                }
                println!("Player view {:?}: {pixels} pixels",game.player_view);
            }
            _=>{},
        }
        if Self::SHOTS.iter().any(|&(frame,_)|frame==self.frame){
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
        }
        for event in ctx.input(|i|i.events.clone()){
            if let egui::Event::Screenshot{image,..}=event{
                let path=format!("captures/{}.png",Self::SHOTS[self.received].1);
                let bytes:Vec<_>=image.pixels.iter().flat_map(|p|p.to_array()).collect();
                std::fs::create_dir_all("captures").unwrap();
                image::save_buffer(&path,&bytes,image.width() as u32,image.height() as u32,image::ColorType::Rgba8).unwrap();
                println!("Clothing UI · {path}");self.received+=1;
            }
        }
        if self.frame==83{
            assert_eq!(self.received,Self::SHOTS.len(),"missing clothing screenshots");
            println!("Clothing native smoke passed: hover, drag, editor, paired/linked, floor mesh, save/load, movement and owner pickup");
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        self.frame+=1;assert!(self.frame<120,"clothing native capture timed out");
    }
}
