//! A non-destructive local motion player. Uses its own actors and clock, so
//! inspecting a sequence never starts events or overwrites the current world.
use super::*;
use rgsn3::{gpu::Object, motions::{self,Banks,Source},rhythm::{Pulse,Route,Session},scene::Scene,xa::Clip};
use glam::{Mat4,Quat};
use egui::{Align2,ScrollArea,Slider,Button};

#[path="clip_names.rs"] mod clip_names;
#[path="action_picker.rs"] mod picker;
#[path="linked_play.rs"] mod linked;
pub(super) use linked::Linked;

struct Loaded {
    banks:Banks,
    ids:Vec<usize>,
    objects:[Option<Object>;2],
    contact:Option<rgsn3::gpu::contact::Contact>,
}
impl Loaded {
    fn load(source:&Source,stage:&Stage,lib:&Library,look:&Appearance)->Result<Self>{
        let banks=if source.base{stage.base_banks()}else{source.load(lib)?};
        let ids=banks.ids();
        if ids.is_empty(){return Err(error("该资源没有角色片段"))}
        let mut objects=[None,None];
        let mut contact=None;
        let group=source.motion_group();
        if let Some(ax)=&banks.ax{
            let scene=Scene::with_shapes_group(lib,ax,look,stage.shapes.clone(),&group)?;
            let mut object=stage.gpu.upload(scene,Some(ax.clone()))?;
            object.apply_style(&stage.gpu.queue,look);
            objects[0]=Some(object);
        }
        if let Some(sx)=&banks.sx{
            let mut scene=Scene::player(lib,sx)?;
            if group.starts_with(['p','q']){
                if let Some(ax)=&mut objects[0]{
                    contact=rgsn3::gpu::contact::Contact::load(lib,look,ax,&mut scene)?;
                }
            }
            objects[1]=Some(stage.gpu.upload(scene,Some(sx.clone()))?);
        }
        Ok(Self{banks,ids,objects,contact})
    }
}

#[derive(Clone,Copy,PartialEq)]
enum Side{Both,Resident,Player}
impl Side{
    fn includes(self,i:usize)->bool{self==Side::Both || (i==0)==(self==Side::Resident)}
}
fn length(c:&Clip)->f32{(c.end-c.start).max(0.)*c.speed.clamp(0.25,4.)/30.}

fn clip_label(index:usize,clips:[Option<&Clip>;2],side:Side)->String{
    use std::fmt::Write;
    let mut label=format!("{index:03}");
    let same=side==Side::Both && clips[0].zip(clips[1]).is_some_and(|(a,s)|a.name==s.name && (length(a)>0.)==(length(s)>0.));
    for (i,entry) in clips.into_iter().enumerate(){
        let Some(c)=entry.filter(|_|side.includes(i))else{continue};
        let role=if same{""}else if i==0{"住户 · "}else{"玩家 · "};
        let name=if c.name.is_empty(){"未命名"}else{clip_names::chinese(&c.name)};
        let still=if length(c)==0.{" [定姿]"}else{""};
        write!(label,"  {role}{name}{still}").unwrap();
        if same{break}
    }
    label
}

pub(super) struct Deck{
    sources:Vec<Source>,group:usize,loaded:Loaded,look:Appearance,
    slot:usize,search:String,side:Side,repeat:bool,auto_next:bool,running:bool,
    time:f32,speed:f32,yaw:f32,pitch:f32,radius:f32,height:f32,space:f32,opposite:bool,
    status:String,player_view:PlayerView,player_undressed:bool,player_detail_hidden:bool,allow_isolation:bool,
    marks:[rgsn3::intimacy::Marks;2],
    picker:Option<picker::Picker>,direct:bool,route:Route,preview:Pulse,
}
impl Deck{
    pub(super) fn open(lib:&Library,stage:&Stage,w:&World)->Result<Self>{
        let i=w.hug.map_or(w.selected,|h|h.partner);
        let n=w.residents.get(i).ok_or_else(||error("请先添加住户"))?;
        n.motion_scope(&w.player)?;
        let sources=motions::sources(lib);
        let look=n.look.clone();
        let loaded=Loaded::load(&sources[0],stage,lib,&look)?;
        let slot=w.hug.map_or(1,|h|h.pose().0);
        let mut deck=Self{sources,group:0,loaded,look,slot,picker:None,direct:false,search:String::new(),side:Side::Both,repeat:true,
            route:Route::Vaginal,preview:Pulse::default(),
            marks:[w.residents[i].who.marks,w.player.marks],
            player_view:PlayerView::Full,allow_isolation:!w.player.is_minor() && n.allows_isolated_detail(),
            auto_next:false,running:true,time:0.,speed:1.,yaw:1.33,pitch:0.12,radius:33.,height:10.,space:6.,opposite:false,status:String::new(),player_undressed:w.player_undressed,player_detail_hidden:w.player_detail_hidden};
        deck.select(slot);
        Ok(deck)
    }
    fn select(&mut self,id:usize){
        self.slot=id;self.time=0.;self.running=true;
        self.preview_pose();
        self.opposite=self.group==0 && matches!(id,101..=107|111..=119|141..=143|145|150..=165|175..=193);
        self.space=if self.group!=0{0.}else{match id{
            101..=107=>5.77,108..=110=>5.2,111..=119=>4.42,150..=156|193=>4.32,
            157..=165=>4.52,166..=174=>5.06,175..=192=>5.055,138..=140|144=>-10.3,_=>6.,
        }};
    }
    fn preview_pose(&mut self){
        // Catalogue-only clips have no paired route. Use the graph's actual
        // direction for fixed transitions, not the last radio button pressed.
        self.preview=Pulse::default();
        if self.loaded.contact.is_some(){
            let code=self.sources[self.group].motion_group();
            if let Ok(session)=Session::direct(&code,self.slot,self.route,&self.look.model,&Default::default()){
                self.preview=session.pulse(0.,0.);
            }
        }
    }
    fn duration(&self)->f32{
        self.loaded.banks.clips(self.slot).into_iter().enumerate().filter(|(i,_)|self.side.includes(*i))
            .filter_map(|(_,c)|c.map(length)).fold(0.,f32::max)
    }
    fn filtered(&self)->Vec<usize>{
        let query=self.search.trim().to_lowercase();
        self.loaded.ids.iter().copied().filter(|&id|{
            let c=self.loaded.banks.clips(id);
            c.iter().enumerate().any(|(i,entry)|self.side.includes(i) && entry.is_some_and(|c|{
                query.is_empty() || format!("{id:03}").contains(&query) || c.name.to_lowercase().contains(&query)
                    || clip_names::chinese(&c.name).to_lowercase().contains(&query)
            }))
        }).collect()
    }
    fn next(&mut self,forward:bool){
        let ids=self.filtered();if ids.is_empty(){self.running=false;return}
        let i=ids.iter().position(|id|*id==self.slot);
        let next=match i{None=>0,Some(n) if forward=>(n+1)%ids.len(),Some(n)=>(n+ids.len()-1)%ids.len()};
        self.select(ids[next]);
    }
    fn frame(&mut self,stage:&Stage,dt:f32){
        let length=self.duration();
        if self.running{
            self.time+=dt*self.speed;
            let period=if length>0.{length}else{1.};
            if self.time>=period{
                if self.auto_next{self.next(true);}
                else if self.repeat{self.time=self.time.rem_euclid(period);}
                else{self.time=period;self.running=false;}
            }
        }
        let duration=self.duration();
        let progress=if duration>0.{(self.time/duration).min(1.)}else{0.};
        let clips=self.loaded.banks.clips(self.slot);
        // Recheck on side/clip changes, not just when the key is pressed.
        if self.player_view==PlayerView::DetailOnly && !self.allow_isolation && self.side.includes(0) && clips[0].is_some(){
            self.player_view=PlayerView::Hidden;
            self.status="当前住户不支持同屏显示局部 · 选择“玩家”后按 2 单独预览".into();
        }
        let both=self.side==Side::Both && clips.iter().all(Option::is_some);
        let axis=if self.opposite || (self.group==0 && matches!(self.slot,108..=110|138..=145)){Vec3::Z}else{Vec3::X};
        let offset=axis*if both{self.space}else{0.};
        let mut draw=[false;2];
        for (i,obj) in self.loaded.objects.iter_mut().enumerate(){
            let (Some(obj),Some(c))=(obj,clips[i])else{continue};
            if !self.side.includes(i){continue}
            if i==1{
                obj.player_view=self.player_view;
                if self.player_view==PlayerView::Hidden && self.loaded.contact.is_none(){continue}
                obj.player_undressed=self.player_undressed;obj.player_detail_hidden=self.player_detail_hidden;
            }
            obj.marks(&stage.gpu.queue,self.marks[i]);
            let scale=if i==0{Vec3::new(self.look.width,self.look.height,self.look.width)}else{Vec3::ONE};
            let angle=if i==0 && self.opposite{std::f32::consts::PI}else{0.};
            obj.world=Mat4::from_scale_rotation_translation(scale,Quat::from_rotation_y(angle),offset*if i==0{0.5}else{-0.5});
            obj.motion.clip=self.slot;obj.motion.from=None;obj.motion.time_override=Some(c.start+(c.end-c.start)*progress);
            obj.sample();
            draw[i]=i==0 || self.player_view!=PlayerView::Hidden;
        }
        if let (Some(contact),[Some(ax),Some(sx)])=(&mut self.loaded.contact,&mut self.loaded.objects){
            // A manual preview offset separates the actors for inspection.
            // Do not stretch a fitted surface across that user-defined gap.
            let paired=both && self.space==0. && !self.opposite;
            contact.update(&stage.gpu.queue,ax,sx,Pulse{progress,..self.preview},if paired{1.}else{0.});
        }
        let right=Vec3::new(self.yaw.cos(),0.,-self.yaw.sin());
        let focus=Vec3::Y*self.height+right*(self.radius*0.16);
        let eye=focus+Vec3::new(self.yaw.sin()*self.pitch.cos(),self.pitch.sin(),self.yaw.cos()*self.pitch.cos())*self.radius;
        let camera=Camera{eye,focus,hour:12.,inside:true,fov:44.};
        let [a,s]=&mut self.loaded.objects;
        match (a.as_mut().filter(|_|draw[0]),s.as_mut().filter(|_|draw[1])){
            (Some(ax),Some(sx))=>stage.gpu.draw_posed(&camera,&mut [ax,sx]),
            (Some(obj),None)|(None,Some(obj))=>stage.gpu.draw_posed(&camera,&mut [obj]),
            (None,None)=>stage.gpu.draw_posed(&camera,&mut []),
        }
    }
    pub(super) fn take_direct(&mut self,lib:&Library,stage:&Stage,w:&World)->Option<Linked>{
        let (code,slot,route)=self.picker.as_mut()?.take()?;
        match Linked::direct(lib,stage,w,code,slot,route){
            Ok(link)=>{self.status.clear();Some(link)}
            Err(e)=>{self.status=e.to_string();None}
        }
    }
    pub(super) fn show(&mut self,ctx:&Context,texture:Option<egui::TextureId>,lib:&Library,stage:&Stage,dt:f32)->bool{
        if ctx.input(|i|i.key_pressed(Key::Escape)||i.key_pressed(Key::F7)){return false}
        if !self.direct && !ctx.wants_keyboard_input(){
            if pressed(ctx,Key::Num1){self.player_view.toggle_body();self.status.clear();}
            if pressed(ctx,Key::Num2){self.player_view.toggle_detail(&mut self.player_detail_hidden);self.status.clear();}
            if ctx.input(|i|i.key_pressed(Key::Space)){self.running=!self.running;}
            if ctx.input(|i|i.key_pressed(Key::ArrowRight)){self.next(true);}
            if ctx.input(|i|i.key_pressed(Key::ArrowLeft)){self.next(false);}
        }
        if !self.direct && !ctx.is_pointer_over_area() && !ctx.is_using_pointer(){ctx.input(|i|{
            if i.pointer.primary_down(){self.yaw+=i.pointer.delta().x*0.01;self.pitch=(self.pitch+i.pointer.delta().y*0.008).clamp(-1.4,1.4);}
            self.radius=(self.radius-i.raw_scroll_delta.y*0.025).clamp(5.,95.);
        });}
        self.frame(stage,if self.direct{0.}else{dt});
        let screen=ctx.screen_rect();
        ui::scene_image(ctx,texture);
        let mut open=true;
        let title=if self.direct{"动作库 · 互动测试"}else{"动作库 · 独立预览"};
        egui::Window::new(title).anchor(Align2::RIGHT_CENTER,[-14.,0.]).collapsible(false).resizable(false).show(ctx,|ui|{
            ui.set_width(350.);
            if !self.status.is_empty(){ui.colored_label(egui::Color32::LIGHT_RED,&self.status);}
            if self.direct{
                if self.picker.as_mut().unwrap().show(ui,screen.height()){self.direct=false;self.status.clear();}
                if ui.add_sized([342.,31.],Button::new("返回游戏  Esc / F7")).clicked(){open=false;}
                return
            }
            if ui::button(ui,"直接进入具体sex动作",342.,true){
                if self.picker.is_none(){
                    match picker::Picker::load(lib){
                        Ok(picker)=>self.picker=Some(picker),
                        Err(e)=>{self.status=e.to_string();return}
                    }
                }
                self.status.clear();self.direct=true;
            }
            let mut group=self.group;
            egui::ComboBox::from_id_salt("bank").width(342.).selected_text(&self.sources[group].label).show_ui(ui,|ui|{
                for (i,g) in self.sources.iter().enumerate(){ui.selectable_value(&mut group,i,&g.label);}
            });
            if group!=self.group{
                match Loaded::load(&self.sources[group],stage,lib,&self.look){
                    Ok(loaded)=>{self.loaded=loaded;self.group=group;self.search.clear();self.side=Side::Both;self.status.clear();
                        let id=self.loaded.ids.iter().copied().find(|&i|self.loaded.banks.clips(i).iter().flatten().any(|c|length(c)>0.)).unwrap_or(self.loaded.ids[0]);self.select(id);}
                    Err(e)=>self.status=e.to_string(),
                }
            }
            if self.loaded.contact.is_some(){
                let old=self.route;
                ui.horizontal(|ui|{
                    ui.label("双人预览");
                    for route in [Route::Vaginal,Route::Anal]{
                        ui.selectable_value(&mut self.route,route,route.label());
                    }
                    if self.preview.route!=Some(self.route){
                        ui.weak(self.preview.route.map_or("未接触",Route::label));
                    }
                });
                if self.route!=old{self.preview_pose();}
            }
            let old=self.side;
            ui.horizontal(|ui|{
                ui.selectable_value(&mut self.side,Side::Both,"自动 / 双人");
                ui.selectable_value(&mut self.side,Side::Resident,"住户");
                ui.add_enabled_ui(self.loaded.banks.sx.is_some(),|ui|{ui.selectable_value(&mut self.side,Side::Player,"玩家");});
            });
            ui.add(egui::TextEdit::singleline(&mut self.search).hint_text("输入动作编号、中文名或原名").desired_width(330.));
            let rows=self.filtered();
            if old!=self.side && !rows.contains(&self.slot){if let Some(&n)=rows.first(){self.select(n);}}
            ui.label(format!("{} / {} 项 · 当前 #{}",rows.len(),self.loaded.ids.len(),self.slot));
            let bottom=if self.sources[self.group].pack.contains("_07_"){
                ui.small("服装轨道仅影响匹配的部件，部分搭配不会出现可见变化。");558.
            }else{534.};
            ScrollArea::vertical().id_salt(group).max_height((screen.height()-bottom).clamp(60.,370.)).auto_shrink([false,false]).show(ui,|ui|{
                for index in rows{
                    let label=clip_label(index,self.loaded.banks.clips(index),self.side);
                    if ui.selectable_label(self.slot==index,label).clicked(){self.select(index);}
                }
            });
            ui.horizontal(|ui|{
                if ui.button("上一段").clicked(){self.next(false);}
                if ui.button(if self.running{"暂停"}else{"播放"}).clicked(){if self.time>=self.duration(){self.time=0.;}self.running=!self.running;}
                if ui.button("下一段").clicked(){self.next(true);}
                ui.checkbox(&mut self.auto_next,"连播");ui.checkbox(&mut self.repeat,"循环");
            });
            let duration=self.duration();
            if duration>0. && ui.add(Slider::new(&mut self.time,0.0..=duration).text("时间").suffix("s")).changed(){self.running=false;}
            ui.add(Slider::new(&mut self.speed,0.1..=3.).text("速度"));
            ui.add(Slider::new(&mut self.height,-4.0..=22.).text("镜头高度"));
            ui.add(Slider::new(&mut self.space,-12.0..=12.).text("间距"));
            ui.checkbox(&mut self.opposite,"相对朝向");
            ui.label("拖动环视 · 滚轮缩放 · 空格暂停 · 1 全身 · 2 局部");
            if ui.add_sized([342.,32.],Button::new("返回游戏  Esc / F7")).clicked(){open=false;}
        });open
    }
}

#[cfg(all(test,feature="native"))]
mod tests{
    use super::*;

    #[test]
    #[ignore="requires the installed character packs, paired motions and WGPU"]
    fn paired_play_uses_the_selected_body_with_or_without_a_fitted_surface()->Result<()>{
        let root=std::env::var("RGSN3_ROOT").unwrap_or_else(|_|rgsn3::DEFAULT_ROOT.into());
        let mut lib=Library::open(std::path::Path::new(&root))?;
        let stage=Stage::new(&lib,Renderer::offscreen([192,192])?)?;
        let mut atlas=Atlas::default();
        atlas.maps.insert(4,Default::default());
        let world=World::new(&lib,&atlas)?;
        let mut deck=Deck::open(&lib,&stage,&world)?;
        assert!(deck.filtered().contains(&2));
        assert!(deck.allow_isolation);
        let mut room=world.clone();
        assert!(room.allows_player_isolation(None));
        assert!(room.allows_player_isolation(Some(0)));
        room.residents[0].who.family.age=17;
        assert!(!room.allows_player_isolation(Some(0)));
        room.hands=Some(0);
        assert!(!room.allows_player_isolation(None));
        room.hands=None;
        room.residents[0].who.family.age=22;
        room.player.family.age=17;
        assert!(!room.allows_player_isolation(None));
        room.player.family.age=22;
        let mut guest=world.residents[0].clone();
        guest.who.family.age=17;
        assert!(!guest.allows_isolated_detail());
        assert!(guest.motion_scope(&world.player).is_err());
        deck.select(2);
        let ctx=Context::default();
        for (key,view) in [(Key::Num1,PlayerView::Hidden),(Key::Num2,PlayerView::DetailOnly),
            (Key::Num2,PlayerView::Hidden),(Key::Num1,PlayerView::Full)]{
            let mut raw=egui::RawInput::default();
            for pressed in [true,false]{
                raw.events.push(egui::Event::Key{key,physical_key:Some(key),pressed,repeat:false,modifiers:Default::default()});
            }
            let _=ctx.run(raw,|ctx|{deck.show(ctx,Some(egui::TextureId::User(0)),&lib,&stage,0.);});
            let p=deck.loaded.objects[1].as_ref().unwrap();
            assert_eq!(p.player_view,view);
            assert_eq!(p.draws_player_detail(),view==PlayerView::DetailOnly);
            if view==PlayerView::DetailOnly{
                deck.side=Side::Player;
                deck.select(1);
                deck.frame(&stage,0.);
                let frame=stage.gpu.snapshot()?;
                assert!(frame.pixels().any(|p|p!=frame.get_pixel(0,0)), "player-only clip lost the detail layer");
            }
        }
        let table=rgsn3::links::table(&lib)?;
        let source=&table["p10"];
        // The raw F7 catalogue and interactive entry must use the same fitted
        // graph. Switching routes on a held frame must visibly move the sweep.
        deck.group=deck.sources.iter().position(|s|s.motion_group()=="p10").unwrap();
        deck.side=Side::Both;
        deck.player_view=PlayerView::DetailOnly;
        let camera=Camera{eye:Vec3::new(13.,10.,0.),focus:Vec3::Y*10.,fov:48.,hour:12.,inside:true};
        for id in ["sample_004","00986"]{
            deck.look.model=id.into();
            if lib.contact_pack(&deck.look).is_none(){continue}
            deck.loaded=Loaded::load(&deck.sources[deck.group],&stage,&lib,&deck.look)?;
            deck.select(10);
            deck.time=deck.duration()*0.4;
            let mut preview=|route|->Result<_>{
                deck.route=route;deck.preview_pose();
                deck.frame(&stage,0.);
                let sx=deck.loaded.objects[1].as_mut().unwrap();
                stage.gpu.draw_posed(&camera,&mut [sx]);
                stage.gpu.snapshot()
            };
            let a=preview(Route::Vaginal)?;
            let b=preview(Route::Anal)?;
            assert!(a.pixels().zip(b.pixels()).filter(|(p,q)|p!=q).count()>8,"{id} static F7 geometry");
            assert_eq!(a,preview(Route::Vaginal)?,"{id} paused geometry drifted");
        }
        // Exercise a missing overlay even when the whole cast is installed.
        lib.visuals.remove("huaran1");
        let mut look=Appearance{model:"huaran1".into(),outfit:"COS2".into(),..Default::default()};
        let ordinary=Loaded::load(source,&stage,&lib,&look)?;
        assert!(ordinary.objects.iter().all(Option::is_some) && ordinary.contact.is_none());
        look.head_model="sample_004".into();
        assert!(Loaded::load(source,&stage,&lib,&look)?.contact.is_none());
        std::mem::swap(&mut look.model,&mut look.head_model);
        look.hair_parts[1]="huaran1".into();
        let fitted=Loaded::load(source,&stage,&lib,&look)?;
        assert_eq!(fitted.contact.is_some(),lib.visuals.contains_key("sample_004"));
        Ok(())
    }
}

/// Exercise the exact same per-group loading, skinning and GPU submission as F7.
/// Keep output to metrics only. A valid file with no matching joints is not
/// a successfully animated character.
#[cfg(feature="native")]
pub(crate) fn check(lib:&Library)->Result<()> {
    let atlas=Atlas::load(lib)?;
    let world=World::new(lib,&atlas)?;
    let stage=Stage::new(lib,Renderer::offscreen([192,192])?)?;
    let mut deck=Deck::open(lib,&stage,&world)?;
    let mut report=Vec::new();
    let mut errors=Vec::new();
    let mut rows=0usize;
    let mut empty=0usize;
    for group in 0..deck.sources.len(){
        let source=&deck.sources[group];
        let label=source.label.clone();
        if group!=0{
            match Loaded::load(source,&stage,lib,&deck.look){
                Ok(loaded)=>{deck.loaded=loaded;deck.group=group;}
                Err(e)=>{errors.push(format!("{label}: {e}"));continue}
            }
        }
        let joints:Vec<_>=deck.loaded.objects.iter().flatten().map(|o|o.rig.animated_joints()).collect();
        if joints.contains(&0){empty+=1;}
        let ids=deck.loaded.ids.clone();
        for &id in &ids{
            deck.select(id);deck.running=false;deck.time=deck.duration()*0.5;
            deck.frame(&stage,0.);
            for (i,c) in deck.loaded.banks.clips(id).iter().enumerate(){
                if c.is_some() && !deck.loaded.objects[i].as_ref().is_some_and(|obj|obj.motion.clip==id && obj.rig.matrices.iter().all(|m|m.is_finite())){
                    errors.push(format!("{label}: {id}/{i} 姿态异常"));
                }
            }
        }
        // Wait on the actual GPU before discarding this bank.
        let _=stage.gpu.snapshot()?;
        rows+=ids.len();
        report.push(serde_json::json!({"label":label,"rows":ids.len(),"animated_joints":joints}));
        if group%20==0{println!("F7 GPU: {}/{} banks, {rows} poses",group+1,deck.sources.len());}
    }
    let details=serde_json::json!({"banks":report,"tested_slots":rows,"no_matching_joints":empty,"errors":errors});
    store::save(Path::new("logs/deck.json"),&details)?;
    println!("F7 GPU: {} groups, {rows} poses, {empty} groups without matching joints, {} errors",report.len(),errors.len());
    if !errors.is_empty() || empty>0{return Err(error("动作预览检查未通过，见 logs/deck.json"))}
    Ok(())
}
