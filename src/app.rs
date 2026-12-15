//! Native window, input and persistence. All in-game paths are relative to the
//! project (or portable build), never to the installation supplying the assets.
use crate::stage::{ClothingHit,SceneHit,Orbit,Stage,View};
use egui::{self,Context,Key};
use glam::Vec3;
use rgsn3::{
    Result,error,gpu::{Camera,PlayerView,Renderer}, ground::Garment, library::{Library,has_outerwear},
    nav::{Kind,forward}, world::*, pair::{PairAction,Wardrobe}, store,
};
use serde::{Deserialize,Serialize};
use std::path::Path;
#[cfg(feature="native")]
use std::time::SystemTime;
#[path="ui.rs"] mod ui;
#[path="actions.rs"] pub(crate) mod actions;
#[path="mushroom.rs"] mod mushroom;
#[cfg(feature="native")]
#[path="clothing_check.rs"] mod clothing_check;
#[cfg(feature="native")]
#[path="link_check.rs"] mod link_check;
#[cfg(feature="native")]
#[path="controls_check.rs"] mod controls_check;

#[cfg(feature="native")]
#[derive(Clone,Copy,PartialEq)]
pub enum Check{Basic,Postures,Clothing,Links,Controls,Family}

#[cfg(feature="native")]
pub fn launch(lib:Library,check:Option<Check>)->Result<()>{
    let smoke=check.is_some();
    let mut viewport=egui::ViewportBuilder::default().with_inner_size([1280.,800.])
        .with_min_inner_size([900.,600.]).with_active(!smoke);
    if smoke{
        // A minimized Windows surface drops screenshot requests. Keep the
        // disposable window behind the desktop's active apps instead.
        viewport=viewport.with_window_level(egui::WindowLevel::AlwaysOnBottom).with_taskbar(false);
    }
    let options=eframe::NativeOptions{
        renderer:eframe::Renderer::Wgpu,
        viewport,
        ..Default::default()
    };
    eframe::run_native("初夏  /  RGSN3 · 生活版 19",options,Box::new(move|cc|{
        let rs=cc.wgpu_render_state.as_ref().ok_or_else(||error("当前窗口没有启用 wgpu"))?;
        let gpu=Renderer::new(rs.device.clone(),rs.queue.clone(),[1280,800]);
        let texture=rs.renderer.write().register_native_texture(&gpu.device,gpu.view(),wgpu::FilterMode::Linear);
        let mut game=Game::new(&cc.egui_ctx,lib,smoke,gpu,Some(texture))?;
        match check{
            Some(Check::Postures)=>{game.smoke=Some(Smoke{postures:true,..Default::default()});game.rules.social.enabled=false;}
            Some(Check::Clothing)=>game.clothing_smoke=Some(clothing_check::ClothingSmoke::default()),
            Some(Check::Links)=>game.link_smoke=Some(link_check::LinkSmoke::default()),
            Some(Check::Controls)=>game.controls_smoke=Some(controls_check::Controls::default()),
            Some(Check::Family)=>game.controls_smoke=Some(controls_check::Controls::family_run()),
            _=>{}
        }
        Ok(Box::new(game))
    }))
        .map_err(|e|error(e.to_string()))
}

#[derive(Copy,Clone,Debug,PartialEq,Eq)]
pub enum Page{Start,Import,Resting,Play,Menu,Settings,Map,Studio,People,Talk,Files,Sleep,Help}
#[derive(Clone,Serialize,Deserialize)]
#[serde(default)]
struct Settings{
    fov:f32,sensitivity:f32,scale:f32,slot:usize,
    wheel_notches:u16,
    env_volume:f32,fx_volume:f32,voice_volume:f32,
    clip:bool,markers:bool,cursor:bool,subtitles:bool,
    pause_on_blur:bool,auto_save:bool,particles:bool,
}
impl Default for Settings{
    fn default()->Self{
        Self{fov:51.,sensitivity:1.,scale:1.,slot:1,clip:true,markers:true,cursor:false,
             wheel_notches:rgsn3::rhythm::DEFAULT_NOTCHES,
             env_volume:0.28,fx_volume:0.25,voice_volume:0.65,subtitles:true,pause_on_blur:true,auto_save:true,particles:true}
    }
}
fn settings_path()->std::path::PathBuf{Path::new(store::DIR).join("options.json")}
const RULES:&str="rules.json";
const PANEL:f32=348.;

fn pressed(ctx:&Context,key:Key)->bool{
    ctx.input(|i|i.events.iter().any(|e|matches!(e,
        egui::Event::Key{key:k,pressed:true,repeat:false,..} if *k==key)))
}
struct PointerInput{
    clothing_click:bool,
    hip:bool,
    taps:usize,
    rotation:egui::Vec2,
    wheel_notches:u16,
}
#[derive(Clone,Copy)]
struct Turn{dt:f32,input:Input,blurred:bool,skipping:bool,active:bool}

pub struct Game{
    turn:Option<Turn>,
    testing:bool,
    deck:Option<actions::Deck>,
    linked:Option<actions::Linked>,
    // The F7 test stage has a disposable world. This is the suspended original.
    trial:Option<(World,Orbit,PlayerView)>,
    action_panel:bool,
    lib:Library,
    audio:rgsn3::audio::Sounds,
    atlas:Atlas,
    stage:Stage,
    world:World,
    rules:Rules,
    options:Settings,
    texture:Option<egui::TextureId>,
    icons:std::collections::HashMap<u32,egui::TextureHandle>,
    page:Page,
    live:bool,
    rest:Option<rgsn3::life::Rest>,
    pending_import:Option<World>,
    import_index:usize,
    migration:rgsn3::legacy::ImportOptions,
    card_slot:usize,
    cards:Vec<(usize,String)>,
    history:rgsn3::profile::History,
    previous_selection:usize,
    slot_labels:Vec<(String,bool)> ,
    orbit:Orbit,
    portrait:Orbit,
    hud:bool,player_view:PlayerView,environment:bool,
    frozen:bool,rate:f32,elapsed:f32,autosave:f32,
    notice:(String,f32),
    clip:usize,
    search:String,model:String,
    chat_draft:String,chat_reply:String,
    before_pair:Option<Orbit>,
    before_floor:Option<Orbit>,
    preview_backup:Option<Npc>,
    new_resident:bool,
    tab:usize,set:usize,confirm:Option<usize>,
    family_tab:bool,
    family_name:String,
    #[cfg(feature="native")]
    smoke:Option<Smoke>,
    #[cfg(feature="native")]
    clothing_smoke:Option<clothing_check::ClothingSmoke>,
    #[cfg(feature="native")]
    link_smoke:Option<link_check::LinkSmoke>,
    #[cfg(feature="native")]
    controls_smoke:Option<controls_check::Controls>,
    scene_camera:Option<Camera>,
    wake_focus:Option<Vec3>,
    clothing_hover:Option<ClothingHit>,
    clothing_press:Option<ClothingHit>,
    orbit_drag:bool,
    pending_photo:bool,
    approach_held:bool,
    right_gesture:rgsn3::triggers::HoldGesture,
    pair_gesture:mushroom::Mushroom,
    wait_for_kiss:bool,
}

impl Game{
    fn new(ctx:&Context,lib:Library,smoke:bool,gpu:Renderer,texture:Option<egui::TextureId>)->Result<Self>{
        ui::theme(ctx);
        // Timers and key presses must be consumed only once per host frame.
        if smoke || !cfg!(feature="native"){ctx.options_mut(|o|o.max_passes=std::num::NonZeroUsize::MIN);}
        let mut options:Settings=if smoke{Settings::default()}else{store::load(&settings_path()).unwrap_or_default()};
        options.scale=options.scale.clamp(0.5,1.5);
        options.fov=options.fov.clamp(30.,85.);
        options.wheel_notches=options.wheel_notches.clamp(8,120);
        options.slot=options.slot.clamp(1,6);
        let atlas=Atlas::load(&lib)?;
        let world=World::new(&lib,&atlas)?;
        let orbit=Orbit::follow(&world.player);
        let mut stage=Stage::new(&lib,gpu)?;
        stage.load_area(&lib,world.player.area,false)?;
        let rules=Rules::load(Path::new(RULES))?;
        let model=lib.characters.keys().next().cloned().unwrap_or_default();
        let icons=atlas.maps.keys().filter_map(|&id|{
            let img=lib.icon(id,0).ok()?;
            let size=[img.width() as _,img.height() as _];
            let rgba=egui::ColorImage::from_rgba_unmultiplied(size,&img);
            Some((id,ctx.load_texture(format!("area-{id}"),rgba,egui::TextureOptions::LINEAR)))
        }).collect::<std::collections::HashMap<_,_>>();
        println!("{} location icons",icons.len());
        let audio=rgsn3::audio::Sounds::load(&lib,!smoke);
        Ok(Self{turn:None,testing:smoke,deck:None,linked:None,trial:None,action_panel:false,lib,audio,atlas,stage,world,rules,options,texture,icons,orbit,portrait:Orbit::portrait(),page:if smoke{Page::Play}else{Page::Start},
            live:smoke,rest:None,pending_import:None,import_index:0,migration:Default::default(),card_slot:1,cards:vec![],history:Default::default(),previous_selection:0,slot_labels:vec![],
            hud:true,player_view:PlayerView::Full,environment:true,frozen:false,rate:1.,elapsed:0.,autosave:0.,
            notice:Default::default(),chat_draft:String::new(),chat_reply:String::new(),before_pair:None,before_floor:None,clip:1,search:String::new(),model,preview_backup:None,new_resident:false,
            tab:0,set:0,confirm:None,family_tab:false,family_name:String::new(),
            #[cfg(feature="native")] smoke:smoke.then(Smoke::default),
            #[cfg(feature="native")] clothing_smoke:None,
            #[cfg(feature="native")] link_smoke:None,
            #[cfg(feature="native")] controls_smoke:None,
            pair_gesture:Default::default(),
            scene_camera:None,wake_focus:None,clothing_hover:None,clothing_press:None,orbit_drag:false,pending_photo:false,right_gesture:Default::default(),wait_for_kiss:false,approach_held:false})
    }
    fn toast(&mut self,s:impl Into<String>){self.notice=(s.into(),4.);}
    fn show(&mut self,answer:Result<String>){
        match answer{Ok(msg)=>self.toast(msg),Err(e)=>{eprintln!("{e}");self.toast(e.to_string());}}
    }
    fn begin_rest(&mut self,minutes:f32){
        self.rest=Some(rgsn3::life::Rest::begin(&mut self.world,minutes,&self.rules));
        self.audio.end_speech();
        self.page(Page::Resting);
    }
    fn back(&mut self){
        if self.rest.take().is_some() || self.page==Page::Sleep{
            self.world.wake_or_stand(&self.atlas);self.page(Page::Play);return
        }
        if self.page==Page::Import{self.pending_import=None;self.page(Page::Files);return}
        if self.page==Page::Studio{self.revert();return}
        self.page(if self.page==Page::Play {Page::Menu}else if self.live{Page::Play}else{Page::Start});
    }
    fn page(&mut self,next:Page){
        let next=if next==Page::Studio && self.world.npc().is_some_and(|n|n.who.is_minor()){
            self.family_tab=true;
            Page::People
        }else{next};
        self.right_gesture.cancel();self.wait_for_kiss=false;
        self.pair_gesture.reset();self.stage.preview_body=false;
        self.wake_focus=if matches!(self.page,Page::Sleep|Page::Resting) && next==Page::Play
            && self.world.player.activity==Activity::Idle && self.stage.player_model().motion.clip==305 {
            self.scene_camera.map(|c|c.focus)
        }else{None};
        self.clothing_press=None;self.clothing_hover=None;self.scene_camera=None;self.orbit_drag=false;
        if matches!(next,Page::Studio|Page::People){self.cards=rgsn3::profile::Card::list();}
        if matches!(next,Page::Start|Page::Files){self.slot_labels.clear();}
        if next!=Page::Play { self.world.strike=None;self.world.interrupt_pair(); }
        if next!=Page::Talk {self.chat_draft.clear();self.chat_reply.clear();}
        if next!=Page::People{self.family_name.clear();}
        if self.page==Page::Studio && next!=Page::Studio{self.discard_edit();}
        self.search.clear();self.confirm=None;
        self.page=next;
        if next==Page::Studio{
            self.history=Default::default();
            if let Some(n)=self.world.npc(){self.history.record(n);}
            self.preview_backup=self.world.npc().cloned();
            if self.preview_backup.is_none(){
                self.page=Page::People;
                self.toast("先添加一位住户");
            }
            self.clip=1;
            self.set=self.world.npc().and_then(Npc::current_outfit).unwrap_or(0);
            self.portrait=Orbit::portrait();
        }
    }
    fn toggle(&mut self,next:Page){
        self.page(if self.page==next{Page::Play}else{next});
    }
    fn save_slot(&mut self,slot:usize){
        if self.testing || !self.live{return}
        self.slot_labels.clear();
        self.world.sync_dropped_clothes(&self.atlas);
        let answer=store::write_world(slot,&self.world,&self.lib,&self.atlas);
        if answer.is_ok(){self.options.slot=slot;self.autosave=0.;}
        self.show(answer.map(|_|format!("已保存到存档 {slot:02}")));
    }
    fn set_world(&mut self,w:Result<World>){
        self.audio.end_link();self.linked=None;self.deck=None;
        let res=w.and_then(|w|{
            w.validate(&self.lib,&self.atlas)?;
            self.stage.load_area(&self.lib,w.player.area,!(6.0..18.5).contains(&w.hour()))?;
            let msg=format!("进入「{}」 · {} 位住户",w.name,w.residents.len());
            for (i,n) in w.residents.iter().enumerate().filter(|(_,n)|n.who.area==w.player.area && !n.who.is_minor()){
                self.stage.prepare_look(&self.lib,i,&n.look)?;
            }
            self.before_pair=None;self.before_floor=None;
            #[cfg(feature="native")]
            {self.orbit=Orbit::follow(&w.player);}
            #[cfg(not(feature="native"))]
            {self.orbit=self.stage.arrival(&self.lib,&self.atlas,&w,true);}
            if self.player_view==PlayerView::DetailOnly{self.player_view=PlayerView::Hidden;}
            self.live=true;
            self.world=w;
            self.audio.end_speech();
            self.frozen=false;
            self.autosave=0.;
            self.page(Page::Play);
            Ok(msg)
        });
        self.show(res);
    }
    fn load_slot(&mut self,slot:usize){
        let result=store::world(slot,&self.lib,&self.atlas);
        if result.is_ok() && slot>0{self.options.slot=slot;}
        self.set_world(result);
    }
    fn apply_scheduled_looks(&mut self){
        for i in self.world.apply_outfit_schedules(&self.lib){
            let look=self.world.residents[i].look.clone();
            if let Err(e)=self.stage.prepare_look(&self.lib,i,&look){self.toast(format!("时段换装预览失败：{e}"));}
        }
    }
    fn posture_input(&mut self, reverse:bool){
        if self.frozen { self.toast("时间已暂停，按 P 继续"); return; }
        let result = if self.world.hug.is_none() && !self.world.player.activity.fixed() {
            if reverse { self.world.invite_floor(&self.atlas,&self.rules) }
            else { self.world.sit_on_floor(&self.atlas) }
        } else { self.world.change_posture(&self.atlas,reverse) };
        self.show(result);
    }
    fn seat_input(&mut self){
        if self.frozen{self.toast("时间已暂停，按 P 继续");return}
        if let Err(e)=self.world.sit_nearby(&self.atlas,&self.rules){self.toast(e.to_string());}
    }
    fn shared_sleep(&mut self){
        if self.frozen{self.toast("时间已暂停，按 P 继续");return}
        match self.world.sleep_together(&self.atlas,&self.rules){
            Ok(())=>self.page(Page::Sleep),
            Err(e)=>self.toast(e.to_string()),
        }
    }
    fn bedside_input(&mut self){
        if self.frozen{self.toast("时间已暂停，按 P 继续");return}
        match self.world.ask_bedside(&self.atlas,&self.rules){
            Ok(line)=>{
                if let Some(h)=self.world.hug{self.pair_camera(h.kind);}
                self.notice.1=0.;
                self.audio.text(&self.world,self.world.selected,line);
                if !self.options.subtitles{self.toast(line);}
            }
            Err(e)=>self.toast(e.to_string()),
        }
    }
    fn bed_input(&mut self,resident:bool){
        if self.frozen{self.toast("时间已暂停，按 P 继续");return}
        if resident{
            let result=self.world.sleep_resident(&self.atlas,&self.rules);
            self.show(result);
        }else{
            match self.world.use_bed(&self.atlas,&self.rules){
                Ok(_)=>self.page(Page::Sleep),
                Err(e)=>self.toast(e.to_string()),
            }
        }
    }
    fn use_nearby(&mut self){
        let result=self.world.use_environment(&self.atlas,&self.rules);
        match result{
            Ok(Action::Bed)=>self.page(Page::Sleep),
            Ok(Action::Wardrobe)=>self.page(Page::Studio),
            Ok(Action::Door)=>{
                #[cfg(feature="native")]
                {self.orbit=Orbit::follow(&self.world.player);}
                #[cfg(not(feature="native"))]
                {
                    let w=&self.world;
                    let night=!(6.0..18.5).contains(&w.hour());
                    match self.stage.load_area(&self.lib,w.player.area,night){
                        Ok(())=>self.orbit=self.stage.arrival(&self.lib,&self.atlas,w,true),
                        Err(e)=>self.toast(e.to_string()),
                    }
                }
            }
            Ok(Action::Pray)=>self.toast("在这里许个愿吧。"),
            Ok(Action::Wash)=>self.toast("洗漱中 · 按 F 洗完起身，直接走开会中断"),
            Ok(Action::Toilet)=>self.toast("休息一下 · 按 F 离开"),
            Err(e)=>self.toast(e.to_string()),
            _=>{}
        }
    }
    fn visit(&mut self,area:u32){
        let w=&mut self.world;
        let answer=self.stage.load_area(&self.lib,area,!(6.0..18.5).contains(&w.hour()))
            .and_then(|_|w.change_map(&self.atlas,area,None,&self.rules));
        if let Err(e)=answer{self.toast(e.to_string());return}
        self.before_pair=None;self.before_floor=None;
        #[cfg(feature="native")]
        {self.orbit=Orbit::follow(&w.player);}
        #[cfg(not(feature="native"))]
        {
            self.orbit=self.stage.arrival(&self.lib,&self.atlas,w,false);
            w.player.yaw=self.orbit.yaw;
        }
        self.page(Page::Play);
    }
    fn interact(&mut self,action:Interact){
        let result=self.world.interact(action,&self.atlas,&self.rules);
        if let Ok(msg)=&result{
            self.page(Page::Play);
            self.audio.end_speech();
            if let Some(id)=rgsn3::audio::cue(&self.world,action){
                self.audio.say(&self.lib,&self.world,id,msg);
                if let (Some((_,line)),Some(n))=(self.audio.active_line(),self.world.npc_mut()){
                    if let Some(last)=n.memory.last_mut(){*last=format!("{} · {line}",last.split('·').next().unwrap_or("").trim())}
                }
                if self.options.subtitles{self.notice.1=0.;}else{self.toast(msg.clone());}
                return
            }
        }
        self.show(result);
    }
    fn hug_input(&mut self, menu: bool, kind: Embrace) {
        if self.frozen { self.toast("时间已暂停，按 P 继续"); return; }
        if let Some(h) = &mut self.world.hug {
            h.release();
            self.audio.end_speech();
            return;
        }
        let seated = self.world.seated_partner(&self.atlas);
        let kind = if seated.is_some() { Embrace::Seated } else { kind };
        let partner = if kind == Embrace::Seated { seated } else if menu { Some(self.world.selected) }
            else { self.world.hug_target(&self.atlas, &self.rules) };
        let Some(i) = partner else {
            let message = self.world.nearest()
                .and_then(|(i, _)| self.world.check_hug(i, &self.atlas, &self.rules).err())
                .unwrap_or_else(|| "附近没有住户，按 Q 呼唤或按 G 互动".into());
            self.toast(message);
            return;
        };
        if let Err(message) = self.world.start_embrace(i, kind, &self.atlas, &self.rules) {
            self.toast(message);
            return;
        }
        if menu { self.page(Page::Play); }
        self.pair_camera(kind);
    }
    fn pair_camera(&mut self, kind: Embrace) {
        self.approach_held = true;
        self.audio.end_speech();
        self.notice.1 = 0.;
        self.player_view = PlayerView::Full;
        let pair = Orbit::pair(&self.world.player, &self.atlas, kind);
        self.before_pair = Some(std::mem::replace(&mut self.orbit, pair));
    }
    fn pair_event(&mut self, action:PairAction){
        if self.frozen {self.toast("时间已暂停，按 P 继续");return}
        let answer=self.world.pair_action(action,&self.rules);
        if let (Ok(line),Some(h))=(&answer,self.world.hug){self.audio.text(&self.world,h.partner,line);}
        self.show(answer);
    }
    fn change_pair_look(&mut self,choice:Wardrobe){
        let result=self.world.pair_look(&self.lib,choice).and_then(|(i,next)|{
            self.stage.prepare_look(&self.lib,i,&next)?;
            let message=match choice {
                Wardrobe::Jacket=>if next.show_jacket{"已穿上袖部或外层".to_string()}else{"已收起袖部或外层".to_string()},
                Wardrobe::Inner=>if next.inner_layer{"已换上内搭".to_string()}else{"已恢复外搭".to_string()},
                Wardrobe::Preset(slot)=>format!("已换上搭配 {} · {}",slot+1,next.outfit),
            };
            self.world.commit_pair_look(i,choice,next,&self.lib,&self.atlas);
            Ok(message)
        });
        self.show(result);
    }
    fn hand_input(&mut self, other_leads: bool) {
        if self.frozen { self.toast("时间已暂停，按 P 继续"); return; }
        let result = self.world.hold_hands(&self.atlas, &self.rules, other_leads);
        if result.is_ok() && self.page == Page::Talk { self.page(Page::Play); }
        self.show(result);
    }
    fn context_start(&mut self,i:usize,kind:Embrace){
        match self.world.start_embrace(i,kind,&self.atlas,&self.rules){
            Ok(())=>{self.page(Page::Play);self.pair_camera(kind);}
            Err(reason)=>self.toast(reason),
        }
    }
    fn start_link(&mut self,lie_down:bool){
        if self.frozen{self.toast("时间已暂停，按 P 继续");return}
        match actions::Linked::start(&self.lib,&self.stage,&self.world,&self.atlas.maps[&self.world.player.area],lie_down){
            Ok(link)=>{
                if let Some(h)=self.world.hug.as_mut(){h.suspend_auto_response();}
                self.audio.end_speech();self.right_gesture.cancel();self.linked=Some(link);
            }
            Err(e)=>self.toast(e.to_string()),
        }
    }
    fn long_contact(&mut self){
        if self.world.hug.is_some_and(|h|!rgsn3::links::routes(h).is_empty()){
            self.start_link(false);
        }else if self.world.hug.is_some_and(|h|h.kissing()){
            if let Some(h)=&mut self.world.hug{h.continue_kiss();}
        }else if let Some(h)=&mut self.world.hug{
            if h.steady(){h.advance();}
            self.wait_for_kiss=true;
        }else if self.world.hands.is_some(){self.hug_input(false,Embrace::Front);}
        else{self.right_click();}
    }
    fn right_click(&mut self) {
        if self.page != Page::Play { self.talk(); return; }
        if self.frozen { self.toast("时间已暂停，按 P 继续"); return; }
        if let Some(h) = &mut self.world.hug {
            h.advance();
        } else if self.world.hands.is_some() {
            self.hand_input(false);
        } else if let Some((i, approach)) = self.world.approach(&self.atlas, &self.rules) {
            match approach {
                Approach::Accept => self.reply_to_invite(true),
                Approach::Hug(kind) => self.context_start(i,kind),
                Approach::Hand => {
                    self.world.selected = i;
                    self.hand_input(false);
                }
            }
        } else if self.world.nearest().is_some_and(|(_, d)| d <= World::hug_range(&self.rules)) {
            self.talk();
        } else {
            self.interact(Interact::Call);
        }
    }
    fn reply_to_invite(&mut self,yes:bool){
        if self.frozen {self.toast("时间已暂停，按 P 继续");return}
        let result=self.world.answer_invite(yes,&self.atlas,&self.rules);
        if result.is_ok() {
            if let Some(h) = self.world.hug { self.pair_camera(h.kind); }
        }
        self.show(result);
    }
    fn send_chat(&mut self){
        match self.world.chat_text(&self.chat_draft,&self.atlas,&self.rules){
            Ok(reply)=>{self.audio.text(&self.world,self.world.selected,&reply);self.chat_reply=reply;self.chat_draft.clear();}
            Err(e)=>self.toast(e.to_string()),
        }
    }
    fn talk(&mut self){
        if self.page==Page::Talk{self.page(Page::Play);return}
        if self.world.npc().is_some_and(|n|n.who.infant()){
            self.family_tab=true;self.page(Page::People);return
        }
        if let Some((i,d))=self.world.nearest(){
            if d<self.rules.conversation_range{self.world.selected=i}
        }
        self.page(if self.world.npc().is_some(){Page::Talk}else{Page::People})
    }
    #[cfg(feature="native")]
    fn capture(&mut self)->Result<String>{
        let t=SystemTime::now().duration_since(SystemTime::UNIX_EPOCH)?.as_millis();
        let file=format!("captures/photo-{t}.png");
        std::fs::create_dir_all("captures")?;
        self.stage.gpu.snapshot()?.save(&file)?;
        Ok(format!("已保存到 {file}"))
    }

    // On waking, keep the mattress (and the second sleeper) in shot through
    // the sit-up. Follow the sampled SX clock, not real time or game minutes.
    fn wake_view(&mut self,mut camera:Camera)->Camera{
        let Some(start)=self.wake_focus else{return camera};
        let obj=self.stage.player_model();
        let t=if self.orbit.first_person || self.orbit.watch || self.world.player.activity!=Activity::Idle {
            1.
        }else{match obj.motion.clip{
            305=>0.,
            14=>{
                let c=&obj.bank.as_ref().unwrap().clips[14];
                (obj.motion.seconds*30./((c.end-c.start)*c.speed.clamp(0.25,4.))).min(1.)
            }
            _=>1.,
        }};
        if t>=1.{self.wake_focus=None;return camera}
        let offset=camera.eye-camera.focus;
        camera.focus=start.lerp(camera.focus,t*t*(3.-2.*t));
        camera.eye=camera.focus+offset;
        if self.options.clip{
            camera.eye=self.atlas.maps[&self.world.player.area].camera(camera.focus,camera.eye);
        }
        camera
    }

    /// Temporary floor view: releasing Alt restores the exact orbit, including
    /// the paired camera. Never aim across a room at someone else's distant item.
    fn floor_view(&self,ctx:&Context,mut camera:Camera)->Camera{
        if self.page!=Page::Play || !ctx.input(|i|i.modifiers.alt){return camera}
        let area=self.world.player.area;
        let nearest=self.world.floor_items().map(|(_,p)|p)
            .filter(|d|d.pos.distance_squared(camera.focus)<36.*36.)
            .min_by(|a,b|a.pos.distance_squared(camera.focus).total_cmp(&b.pos.distance_squared(camera.focus)));
        if let Some(drop)=nearest{
            camera.focus=drop.pos+Vec3::Y*0.4;
            let eye=camera.focus-forward(self.orbit.yaw)*10.+Vec3::Y*16.;
            camera.eye=if self.options.clip && self.trial.is_none(){self.atlas.maps[&area].camera(camera.focus,eye)}else{eye};
            camera.fov=54.;
        }
        camera
    }

    fn scene_sample(&self,ctx:&Context,press:bool)->Option<(egui::Pos2,Option<SceneHit>)>{
        if !self.live || !matches!(self.page,Page::Play|Page::Studio) || (self.deck.is_some() && self.linked.is_none())
            || ctx.is_pointer_over_area() || ctx.is_using_pointer(){return None}
        let position=ctx.input(|i|{
            if (!press && self.orbit_drag && i.pointer.primary_down()) || i.modifiers.ctrl || i.pointer.secondary_down() || i.pointer.middle_down()
                || (!self.testing && !i.focused){None}
            else if press{i.events.iter().find_map(|e|match e{
                egui::Event::PointerButton{button:egui::PointerButton::Primary,pressed:true,pos,..}=>Some(*pos),
                _=>None,
            })}
            else{i.pointer.hover_pos()}
        })?;
        let pair=self.linked.as_ref().and_then(actions::Linked::pick_objects);
        Some((position,Self::pick_at(&self.stage,self.scene_camera?,ctx.screen_rect(),position,pair)))
    }

    fn pick_at(stage:&Stage,camera:Camera,screen:egui::Rect,position:egui::Pos2,
        pair:Option<(usize,&rgsn3::gpu::Object,&rgsn3::gpu::Object)>)->Option<SceneHit>{
        if !screen.contains(position){return None}
        let at=glam::Vec2::new((position.x-screen.left())/screen.width(),(position.y-screen.top())/screen.height());
        let [width,height]=stage.gpu.size();
        let (origin,direction)=camera.ray(at,width as f32/height as f32);
        stage.pick(origin,direction,pair)
    }

    fn hip_zone(&self,hit:Option<SceneHit>)->bool{
        let Some(SceneHit::Player(point))=hit else{return false};
        if self.player_view!=PlayerView::Full || self.page!=Page::Play && self.linked.is_none(){return false}
        if let Some(link)=&self.linked{
            link.gesture_enabled() && link.pick_objects().is_some_and(|(_,_,player)|mushroom::hip(point,player))
        }else{
            !self.frozen && self.world.hug.is_some_and(|h|h.steady() && !h.kind.bath()) && mushroom::hip(point,self.stage.player_model())
        }
    }

    fn pointer_input(&mut self,ctx:&Context)->PointerInput{
        let (down,up)=ctx.input(|i|(i.pointer.primary_pressed(),i.pointer.primary_released()));
        let sample=if down || up{self.scene_sample(ctx,down)}else{None};
        let hit=sample.and_then(|(_,hit)|hit);
        let on_hip=self.hip_zone(hit);
        let hip=down && on_hip && !ctx.input(|i|i.modifiers.alt);
        let busy=ctx.is_pointer_over_area() || ctx.is_using_pointer();
        let taps=if let Some(link)=&mut self.linked{
            let camera=self.scene_camera.filter(|_|self.player_view==PlayerView::Full && !busy && (!(down || up) || sample.is_some()));
            link.taps(ctx,&self.stage,camera,sample.map(|(pos,_)|(pos,on_hip)))
        }else{0};
        let clothing_click=self.clothing_input(ctx,hit.and_then(SceneHit::garment));
        let rotation=ctx.input(|i|{
            let ptr=&i.pointer;
            if down{self.orbit_drag=!busy && !hip && !i.modifiers.alt && !i.modifiers.ctrl;}
            if !ptr.primary_down() || (!self.testing && !i.focused){self.orbit_drag=false;}
            if !busy && self.orbit_drag && ptr.is_decidedly_dragging(){
                ptr.delta()*(0.005*self.options.sensitivity)
            }else{egui::Vec2::ZERO}
        });
        PointerInput{clothing_click,hip,taps,rotation,wheel_notches:self.options.wheel_notches}
    }

    /// A garment click owns its release. A drag or a release over another
    /// piece must neither remove that piece nor trigger the background action.
    fn clothing_input(&mut self,ctx:&Context,target:Option<ClothingHit>)->bool{
        let primary=egui::PointerButton::Primary;
        let (down,up,click,cancel)=ctx.input(|i|(i.pointer.button_pressed(primary),i.pointer.button_released(primary),
            i.pointer.primary_clicked(),i.modifiers.ctrl || (!self.testing && !i.focused)));
        if cancel || ctx.is_pointer_over_area() || ctx.is_using_pointer(){
            self.clothing_press=None;
            return false
        }
        if !down && !up{return false}
        if down{self.clothing_press=target;}
        if !up{return false}
        let Some(pressed)=self.clothing_press.take()else{return target.is_some()};
        if click && target==Some(pressed){
            let Garment::Resident(i,slot)=pressed.item else{
                if self.world.player_ground.is_some_and(|p|p.area==self.world.player.area){self.set_player_outfit(false);}
                return true
            };
            let on_ground=pressed.on_ground;
            let result=if on_ground{self.world.pick_up_clothing(i,slot,&self.lib)}
                else{self.world.residents[i].set_part_removed(slot,true,&self.lib)};
            match result{
                Ok(true)=>{
                    self.world.selected=i;
                    if self.page==Page::Play{self.world.sync_dropped_clothes(&self.atlas);}
                    let look=&self.world.residents[i].look;
                    let update=if self.trial.is_none(){self.stage.prepare_look(&self.lib,i,look)}else{Ok(())};
                    if let Err(e)=update{self.toast(e.to_string());}
                    else{
                        if let Some(link)=self.linked.as_mut(){link.apply_clothing(&self.stage,&self.world);}
                        let label=rgsn3::profile::PARTS.iter().find(|&&(id,_)|id==slot).map_or("衣饰",|&(_,label)|label);
                        let action=if on_ground{"已穿回"}else if self.page==Page::Studio{"已脱下 · 完成后放到脚边"}
                            else{"已放在脚边 · 点击穿回 · 按住 Alt 看地面"};
                        self.toast(format!("{} · {label}{action}",self.world.residents[i].who.name));
                    }
                }
                Ok(false)=>{},
                Err(e)=>self.toast(e.to_string()),
            }
        }
        true
    }

    fn clothing_hint(&mut self,ctx:&Context,hit:Option<SceneHit>){
        self.clothing_hover=hit.and_then(SceneHit::garment);
        let Some(hit)=self.clothing_hover else{return};
        let Some(position)=ctx.input(|i|i.pointer.hover_pos())else{return};
        if hit.on_ground{ctx.set_cursor_icon(egui::CursorIcon::PointingHand);}
        else{ui::garment_palm(ctx,position);}
        if !self.hud && self.page!=Page::Studio{return}
        let (owner,label)=match hit.item{
            Garment::Player=>("主角","衣服"),
            Garment::Resident(i,slot)=>(self.world.residents[i].who.name.as_str(),
                rgsn3::profile::PARTS.iter().find(|&&(id,_)|id==slot).map_or("衣饰",|&(_,label)|label)),
        };
        egui::Area::new("clothing_hint".into()).order(egui::Order::Tooltip)
            .fixed_pos(position+egui::vec2(32.,16.)).interactable(false).show(ctx,|ui|{
                egui::Frame::popup(ui.style()).show(ui,|ui|{
                    if hit.on_ground{ui.label(format!("{owner} · {label} · 点击穿回"));}
                    else{ui.label(format!("{label} · 点击脱下"));}
                });
            });
    }

    fn set_player_outfit(&mut self,undressed:bool){
        if undressed && !self.stage.player_model().can_switch_player_outfit(){
            self.toast("主角模型缺少可替换的身体或服装层");
            return
        }
        self.world.player_undressed=undressed;
        self.world.sync_dropped_clothes(&self.atlas);
        let action=if undressed{"主角衣物已放在脚边 · 按住 Alt 查看，点击穿回"}else{"主角已穿回衣服"};
        let hint=if self.player_view!=PlayerView::Full{" · 按 1 显示主角"}else if self.orbit.first_person{" · 按空格切回第三人称"}else{""};
        self.toast(format!("{action}{hint}"));
    }

    fn player_outfit_keys(&mut self,ctx:&Context){
        if pressed(ctx,Key::Num1){
            self.player_view.toggle_body();
            self.pair_gesture.reset();
            if self.player_view==PlayerView::Hidden{self.toast("男主已隐藏 · 2 单独显示局部 · 1 恢复全身");}
            else{self.toast("男主已恢复 · 1 隐藏全身");}
        }
        if pressed(ctx,Key::Num3){self.set_player_outfit(!self.world.player_undressed);}
        if pressed(ctx,Key::Num2){
            self.player_view.toggle_detail(&mut self.world.player_detail_hidden);
            match self.player_view {
                PlayerView::DetailOnly=>self.toast("仅显示男主局部 · 再按 2 隐藏"),
                PlayerView::Hidden=>self.toast("男主已全部隐藏 · 按 1 恢复"),
                PlayerView::Full=>{
                    let mode=if self.world.player_detail_hidden{"隐藏"}else{"显示"};
                    let note=if self.world.player_undressed{""}else{" · 按 3 脱衣后可见效果"};
                    self.toast(format!("男主阴茎：{mode}{note}"));
                }
            }
        }
    }

    fn check_player_view(&mut self){
        if self.player_view==PlayerView::DetailOnly &&
            !self.world.allows_player_isolation(self.linked.as_ref().map(|link|link.partner)){
            self.player_view=PlayerView::Hidden;
            self.toast("当前互动对象不支持单独显示局部 · 按 1 恢复全身");
        }
    }

    fn input(&mut self,ctx:&Context,dt:f32)->Input{
        let mut movement=Input::default();
        let hit=|key|ctx.input(|i|i.key_pressed(key));
        let down=|key|ctx.input(|i|i.key_down(key));
        if hit(Key::Escape){self.back();return movement}
        if !self.live || self.page==Page::Import || self.page==Page::Resting {
            if self.page==Page::Start && hit(Key::F6){self.page(Page::Files);}
            return movement
        }
        if self.page!=Page::Play && ctx.wants_keyboard_input(){return movement}
        if hit(Key::F12){self.pending_photo=true;}
        if hit(Key::F11){
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!ctx.input(|i|i.viewport().fullscreen.unwrap_or(false))));
        }
        let press=|key|pressed(ctx,key);
        let modifiers=ctx.input(|i|i.modifiers);
        if matches!(self.page,Page::Play|Page::Sleep) && self.world.hug.is_none() && self.world.strike.is_none(){
            // Some backends translate Ctrl+X into Cut without a key event.
            if self.page==Page::Play && ((modifiers.ctrl && press(Key::X)) || ctx.input(|i|i.events.contains(&egui::Event::Cut))){
                self.shared_sleep();return movement
            }
            if self.world.sleep_partner.is_none() && modifiers.shift && press(Key::X){
                self.bed_input(true);return movement
            }
            if self.page==Page::Play && press(Key::Num8){
                self.bed_input(false);return movement
            }
        }
        if self.page!=Page::Sleep{
            if ctx.input(|i|i.modifiers.shift && i.key_pressed(Key::F1)){self.toggle(Page::Settings)}
            if hit(Key::F2){self.toggle(Page::Studio)}
            if hit(Key::F3){self.toggle(Page::People)}
            if hit(Key::F6){self.toggle(Page::Files)}
            if hit(Key::Tab){self.toggle(Page::Map)}
        }
        if !matches!(self.page,Page::Play|Page::Studio|Page::Talk){return movement}
        let studio=self.page==Page::Studio;
        let PointerInput{clothing_click,hip,rotation,..}=self.pointer_input(ctx);
        let busy=ctx.is_pointer_over_area()||ctx.is_using_pointer();
        let pointer=ctx.input(|i|i.pointer.clone());
        let ctrl=ctx.input(|i|i.modifiers.ctrl);
        let paired=self.page==Page::Play && !self.frozen && (!busy || self.pair_gesture.held()) && self.world.hug.is_some_and(|h|h.steady() && !h.kind.bath());
        if let Some(action)=ctx.input(|i|self.pair_gesture.input(i,paired && (self.testing || i.focused),mushroom::Zone::Step,hip)){
            let h=self.world.hug.unwrap();
            match action{
                mushroom::Gesture::Next if rgsn3::links::can_lie_down(h)=>self.start_link(true),
                mushroom::Gesture::Next if !rgsn3::links::routes(h).is_empty()=>self.start_link(false),
                mushroom::Gesture::Previous if !h.kissing()=>self.world.hug.as_mut().unwrap().release(),
                _=>self.right_click(),
            }
            return movement
        }
        let orbit=if studio{&mut self.portrait}else{&mut self.orbit};
        let axis=|plus,minus|f32::from(down(plus) as u8)-f32::from(down(minus) as u8);
        let mut drag=rotation;
        let mut scroll=0.;
        if !busy{
            if pointer.middle_down(){
                orbit.height=(orbit.height+pointer.delta().y*0.038).clamp(1.,21.);
            }
            if ctrl || pointer.secondary_down(){
                drag=pointer.delta()*0.005*self.options.sensitivity;
            }
            scroll=ctx.input(|i|i.raw_scroll_delta.y);
        }
        orbit.rotate(drag.x+dt*2.*axis(Key::ArrowRight,Key::ArrowLeft),
            drag.y+dt*1.45*axis(Key::ArrowDown,Key::ArrowUp),scroll);
        if hit(Key::Home) || studio && hit(Key::C){*orbit=if studio{Orbit::portrait()}else{Orbit::follow(&self.world.player)}}
        if hit(Key::V)||hit(Key::B)||hit(Key::N){
            if !studio && self.world.npc().is_some_and(|n|n.who.area==self.world.player.area){orbit.watch=true;}
            let h=if studio || orbit.watch {self.world.npc().map_or(1.,|n|{
                if n.who.infant(){1.}else if n.who.is_minor(){rgsn3::rig::family_pose::child_height(n.who.family.age as u8)/19.}
                else{n.look.height}
            })}else{1.};
            let (y,d)=if hit(Key::V){(17.85,8.)}else if hit(Key::B){(14.,16.)}else{(9.,28.)};
            orbit.yaw=if studio{0.}else{orbit.subject(&self.world).yaw}+std::f32::consts::PI;
            orbit.pitch=0.06;orbit.height=y*h;orbit.distance=d*h;orbit.first_person=false;
        }
        if studio{return movement}
        if hit(Key::G){self.talk();return movement}
        let walk=modifiers.shift && press(Key::T);
        if self.page==Page::Play && self.world.hug.is_none() && !modifiers.any() && (press(Key::X) || press(Key::T)){
            self.strike_input(press(Key::T));
            return movement
        }
        if self.world.strike.is_some() && !hit(Key::P){return movement}
        if press(Key::J) {
            let kind = if ctx.input(|i| i.modifiers.shift) { Embrace::Invited } else { Embrace::Front };
            self.hug_input(self.page == Page::Talk, kind);
            return movement;
        }
        let secondary=egui::PointerButton::Secondary;
        if !busy && !ctrl && pointer.button_pressed(secondary){
            if let Some(pos)=pointer.interact_pos(){self.right_gesture.begin([pos.x,pos.y]);}
        }
        if busy || ctrl || self.frozen || (!self.testing && !ctx.input(|i|i.focused)){
            self.right_gesture.cancel();self.wait_for_kiss=false;
        }else if let Some(pos)=pointer.interact_pos(){
            if let Some(event)=self.right_gesture.poll([pos.x,pos.y],pointer.button_released(secondary),dt){
                match event{
                    rgsn3::triggers::Click::Tap=>self.right_click(),
                    rgsn3::triggers::Click::Hold=>self.long_contact(),
                }
                return movement
            }
        }
        if !pointer.secondary_down() || busy || self.frozen {
            self.right_gesture.cancel();self.wait_for_kiss=false;
        }else if self.wait_for_kiss && self.world.hug.is_some_and(|h|h.kissing()){
            self.wait_for_kiss=false;self.start_link(false);return movement
        }
        if self.page==Page::Talk{return movement}
        if press(Key::O){self.seat_input();return movement}
        if press(Key::C) && !self.frozen{
            if let Err(e)=self.world.jump(&self.atlas){self.toast(e.to_string());}
        }
        if press(Key::Z){self.posture_input(ctx.input(|i|i.modifiers.shift));return movement}
        if self.world.social.invite.is_some() && (hit(Key::Y) || hit(Key::U)){
            self.reply_to_invite(hit(Key::Y));
            return movement
        }
        if press(Key::Y) && self.world.hug.is_none(){
            if !matches!(self.world.bedside_action(&self.atlas,&self.rules),Some((_,rgsn3::life::Bedside::Waking))){
                self.bedside_input();
            }
            return movement
        }
        if hit(Key::Space){self.orbit.first_person=!self.orbit.first_person;self.orbit.watch=false;self.orbit.height=11.;}
        if hit(Key::M){
            self.orbit.watch=!self.orbit.watch;
            self.orbit.first_person=false;
        }
        if hit(Key::F5){self.save_slot(self.options.slot);}
        if hit(Key::F9){self.load_slot(self.options.slot);return movement}
        if hit(Key::P){self.frozen=!self.frozen;}
        self.player_outfit_keys(ctx);
        if hit(Key::Num4){self.environment=!self.environment}
        if hit(Key::Num6){self.options.cursor=!self.options.cursor}
        if hit(Key::Num7){self.options.markers=!self.options.markers}
        if self.world.hug.is_some() {
            if press(Key::Enter) && self.world.hug.is_some_and(rgsn3::links::can_lie_down){self.start_link(true);return movement}
            if press(Key::F8){self.start_link(false);return movement}
            if !self.frozen && press(Key::X) && self.world.hug.is_some_and(|h|h.kind.alternate_exit()){
                if let Some(h)=&mut self.world.hug{ h.rise_together(); }return movement
            }
            if press(Key::F) {
                if !self.frozen && ctx.input(|i|i.modifiers.shift) && self.world.hug.as_mut().is_some_and(|h|h.continue_kiss()){return movement}
                self.right_click();return movement
            }
            if !clothing_click && !busy && !ctrl && pointer.primary_clicked() && !self.frozen{
                if let Some(h)=&mut self.world.hug{h.release();}return movement
            }
        } else if !clothing_click && !busy && pointer.primary_clicked() && !ctrl{
            if self.world.hands.is_some(){self.hand_input(false);}
            else if !self.world.lean_at_seat(){self.use_nearby()}
        } else if press(Key::F){self.use_nearby()}
        if hit(Key::R){self.page(Page::Studio)}
        if hit(Key::H){self.toggle(Page::Help)}
        if self.world.hug.is_none() && hit(Key::Q){self.interact(Interact::Call)}
        if press(Key::I){self.hand_input(ctx.input(|i|i.modifiers.shift));return movement}
        if self.world.hug.is_some(){
            if self.world.hug.is_some_and(|h|h.kind.resting() || h.kind.bed_pair() || h.kind.bath()) &&
                (press(Key::K) || walk || press(Key::L)) {
                self.toast("休息中，按 J 起身");return movement
            }
            if walk{self.pair_event(PairAction::Walk);return movement}
            if hit(Key::K){self.pair_event(PairAction::Chat);return movement}
            if press(Key::L) {
                let choice = if ctx.input(|i|i.modifiers.shift) { Wardrobe::Inner } else { Wardrobe::Jacket };
                self.change_pair_look(choice);
                return movement;
            }
        }else if press(Key::K){self.interact(Interact::Chat);return movement}
        else if walk{self.interact(Interact::Follow)}
        movement.direction=forward(self.orbit.yaw)*axis(Key::W,Key::S)
            +forward(self.orbit.yaw+std::f32::consts::FRAC_PI_2)*axis(Key::D,Key::A);
        // Do not treat the W that brought us here as a request to break the hug.
        // A fresh direction press, or moving again after key-up, still cancels it.
        let fresh=self.approach_held && ctx.input(|i|i.events.iter().any(|e|matches!(e,
            egui::Event::Key{key:Key::W|Key::A|Key::S|Key::D,pressed:true,repeat:false,..})));
        if self.world.hug.is_none() || movement.direction.length_squared()<0.01 || fresh {
            self.approach_held=false;
        }
        if self.approach_held {movement.direction=Vec3::ZERO;}
        movement.walk=ctx.input(|i|i.modifiers.shift);
        movement.sprint=down(Key::E);
        if movement.direction.length_squared()>0.1 && self.orbit.watch{
            self.orbit.watch=false;
            self.orbit.height=11.;self.orbit.distance=28.;
        }
        movement
    }
    fn strike_input(&mut self,slap:bool){
        if self.frozen{self.toast("时间已暂停，按 P 继续");return}
        match self.world.try_strike(&self.atlas,slap){
            Ok(i)=>{
                self.world.selected=i;
                self.right_gesture.cancel();
                self.audio.end_speech();
            }
            Err(e)=>self.toast(e.to_string()),
        }
    }
    fn open_deck(&mut self){
        self.pair_gesture.reset();
        match actions::Deck::open(&self.lib,&self.stage,&self.world){
            Ok(deck)=>{self.audio.end_speech();self.deck=Some(deck);}
            Err(e)=>self.toast(e.to_string()),
        }
    }
    fn start_trial(&mut self,mut link:actions::Linked){
        let trial=self.world.pair_trial(link.partner,&self.atlas);
        link.partner=0;
        let view=Orbit{yaw:1.38,pitch:0.31,distance:30.,height:10.,first_person:false,watch:false};
        self.trial=Some((std::mem::replace(&mut self.world,trial),std::mem::replace(&mut self.orbit,view),self.player_view));
        self.scene_camera=None;self.clothing_press=None;self.clothing_hover=None;
        self.linked=Some(link);
    }

    fn leave_link(&mut self){
        let Some(link)=self.linked.take()else{return};
        self.audio.end_link();self.stage.speech=None;
        if let Some((world,orbit,player_view))=self.trial.take(){
            self.world=world;self.orbit=orbit;self.player_view=player_view;
        }else if self.world.hug.is_some_and(|h|h.partner==link.partner){
            // Cancel returns to the existing embrace. Authored exits already
            // dress the participant when World::finish_linked releases it.
            let n=&mut self.world.residents[link.partner];
            if link.session.retained().is_some(){n.who.marks.fluid=true;}
            n.redress();
        }
        self.right_gesture.cancel();self.scene_camera=None;self.wait_for_kiss=false;
        self.clothing_press=None;self.clothing_hover=None;self.notice.1=0.;
    }

    fn panel_keys(&mut self,ctx:&Context){
        if !self.live || self.page!=Page::Play || (self.deck.is_some() && self.linked.is_none()){return}
        ctx.input(|i|{
            for event in &i.events{
                let egui::Event::Key{key,pressed:true,repeat:false,modifiers,..}=event else{continue};
                match key{
                    Key::F1|Key::Num5 if !modifiers.shift=>{
                        self.action_panel=!self.hud || !self.action_panel;
                        self.hud=true;
                    }
                    Key::F4=>self.hud=!self.hud,
                    _=>{}
                }
            }
        });
    }

    /// Consume discrete actions once, even if the engine runs zero or many fixed ticks.
    pub fn begin_frame(&mut self,ctx:&Context,dt:f32){
        self.turn=None;
        let blurred=!self.testing && self.options.pause_on_blur && !ctx.input(|i|i.focused);
        let volumes=[self.options.env_volume,self.options.fx_volume,self.options.voice_volume];
        if !blurred{self.panel_keys(ctx);}
        self.notice.1-=dt;
        if self.linked.is_some(){
            self.player_outfit_keys(ctx);
            self.check_player_view();
            let pointer=self.pointer_input(ctx);
            let nav=&self.atlas.maps[&self.world.player.area];
            let camera=self.orbit.camera(&self.lib,&self.atlas,&self.world,0.,self.options.fov,self.options.clip && self.trial.is_none());
            let camera=self.linked.as_ref().unwrap().camera(&self.orbit,camera,nav,self.options.clip);
            let camera=self.floor_view(ctx,camera);
            let step=if blurred{0.}else{dt};
            // Keep the last rendered scene on screen during either handoff.
            ui::scene_image(ctx,self.texture);
            let link=self.linked.as_mut().unwrap();
            if !link.frame(ctx,&self.lib,&mut self.stage,&mut self.world,&mut self.orbit,&camera,step,pointer,&mut self.audio,volumes,nav,self.hud,self.hud && self.action_panel,self.player_view){
                self.leave_link();
            }else{
                let dragging=link.dragging();
                if self.trial.is_none(){self.world.reward_link(link.partner,link.pulse,&self.rules);}
                self.scene_camera=Some(camera);
                let hit=if dragging{None}else{self.scene_sample(ctx,false).and_then(|(_,hit)|hit)};
                if self.hud{self.subtitle(ctx);self.draw_notice(ctx);}
                self.clothing_hint(ctx,hit);
                self.linked.as_ref().unwrap().draw_cursor(ctx,self.hip_zone(hit),&self.stage,camera,self.player_view==PlayerView::Full);
            }
            return
        }
        if let Some(deck)=self.deck.as_mut(){
            if !deck.show(ctx,self.texture,&self.lib,&self.stage,dt){self.deck=None;self.scene_camera=None;}
            else if let Some(link)=deck.take_direct(&self.lib,&self.stage,&self.world){self.start_trial(link);}
            return
        }
        if self.live && self.page==Page::Play && ctx.input(|i|i.key_pressed(Key::F7)){
            self.open_deck();
            if self.deck.is_some(){return}
        }
        self.elapsed+=dt;
        if self.page==Page::Play{
            if let Some(msg)=self.world.family_notice.take(){self.toast(msg);}
        }
        let input=self.input(ctx,dt);
        if self.linked.is_some(){ui::scene_image(ctx,self.texture);return}
        // Render the real lie-down before advancing the clock. Keep drawing
        // the room while resting, including the first frame of the rise.
        let skipping=self.rest.is_some();
        if let Some(rest)=self.rest.as_mut().filter(|_|!blurred && self.stage.asleep(&self.world)){
            let start=std::time::Instant::now();
            let mut done=false;
            for _ in 0..16{
                done=rest.step(&mut self.world,&self.atlas,4);
                if done || start.elapsed().as_millis()>=8{break}
            }
            if done{
                self.rest=None;self.apply_scheduled_looks();self.page(Page::Play);
            }
        }
        let active=self.live && self.page==Page::Play && !skipping && !self.frozen && !blurred;
        self.turn=Some(Turn{dt,input,blurred,skipping,active});
    }
    pub fn simulate(&mut self,dt:f32,sweep:impl Fn(&Person,&rgsn3::nav::Nav,Vec3)->Vec3){
        if let Some(Turn{input,active:true,..})=self.turn{
            let step=dt*self.rate;
            let ticks=(step*60.).ceil().max(1.) as u32;
            let invited=self.world.social.invite.as_ref().map(|x|x.from);
            for _ in 0..ticks{self.world.tick_with_motion(&self.atlas,&self.rules,input,step/ticks as f32,&sweep);}
            self.apply_scheduled_looks();
            if let Some(inv)=self.world.social.invite.as_ref().filter(|v|Some(v.from)!=invited){
                let cue=if inv.action==Interact::Meal{"kaw_016"}else{"kaw_005"};
                self.audio.say_for(&self.lib,&self.world,inv.from,cue,&inv.line);
            }
            self.world.sync_dropped_clothes(&self.atlas);
            if self.options.auto_save && !self.testing{
                self.autosave+=dt;
                if self.autosave>=180.{
                    self.autosave=0.;
                    if let Err(e)=store::write_world(0,&self.world,&self.lib,&self.atlas){self.toast(format!("自动存档失败，{e}"))}
                }
            }
        }
    }
    pub fn present(&mut self,ctx:&Context,#[cfg(feature="native")] frame:&mut eframe::Frame,
        limit_eye:impl FnOnce(u32,Vec3,Vec3)->Vec3){
        let Some(Turn{dt,blurred,skipping,active,..})=self.turn.take() else{return};
        let screen=ctx.screen_rect();
        let volumes=[self.options.env_volume,self.options.fx_volume,self.options.voice_volume];
        if !active && self.page==Page::Play{self.world.sync_dropped_clothes(&self.atlas);}
        if self.world.hug.is_none(){
            if let Some(previous)=self.before_pair.take(){self.orbit=previous;}
        }
        if self.world.player.activity.on_floor(){
            if self.before_floor.is_none(){
                let view=Orbit::floor(&self.world,&self.atlas);
                self.before_floor=Some(std::mem::replace(&mut self.orbit,view));
            }
        }else if let Some(previous)=self.before_floor.take(){self.orbit=previous;}
        let audio_dt=if blurred || (self.frozen && self.page==Page::Play){0.}else{dt};
        self.audio.tick(&self.lib,&self.world,audio_dt,volumes,active);
        self.stage.speech=self.audio.speaker();
        self.stage.effects=self.options.particles;
        let ppp=ctx.pixels_per_point();
        #[cfg(feature="native")]
        let ppp=ppp*self.options.scale;
        let size=[screen.width(),screen.height()].map(|v|((v*ppp).round() as u32).clamp(1,8192));
        #[cfg(feature="native")]
        if self.stage.gpu.resize(size){
            if let Some(s)=frame.wgpu_render_state(){
                s.renderer.write().update_egui_texture_from_wgpu_texture(&s.device,self.stage.gpu.view(),wgpu::FilterMode::Linear,self.texture.unwrap());
            }
        }
        #[cfg(not(feature="native"))]
        self.stage.gpu.resize(size);
        self.check_player_view();
        let studio=self.page==Page::Studio;
        let orbit=if studio{&self.portrait}
            else if self.player_view==PlayerView::DetailOnly && self.orbit.watch &&
                self.world.npc().is_some_and(|n|!n.allows_isolated_detail()){
                &Orbit{watch:false,..self.orbit}
            }else{&self.orbit};
        let camera=orbit.camera(&self.lib,&self.atlas,&self.world,if studio{(PANEL+40.)/screen.height()}else{0.},
                                self.options.fov,self.options.clip);
        let check_camera=!studio && !orbit.first_person && self.options.clip;
        let camera=self.wake_view(camera);
        let mut camera=self.floor_view(ctx,camera);
        if check_camera{
            camera.eye=limit_eye(self.world.player.area,camera.focus,camera.eye);
            #[cfg(not(feature="native"))]
            if self.environment{
                camera.eye=self.stage.clear_eye(self.world.player.area,camera.focus,camera.eye);
            }
        }
        #[cfg(not(feature="native"))]
        if self.page==Page::Start && !self.live && screen.width()>=800. {
            if let Some(n)=self.world.npc().filter(|n|n.who.area==self.world.player.area){
                // Leave the left half of the frame for the title card.
                let aim=n.who.pos+Vec3::Y*12.;
                let toward=forward(n.who.yaw+0.86);
                camera.fov=39.;
                camera.eye=aim+toward*30.+Vec3::Y*2.5;
                let shift=30.*(camera.fov.to_radians()*0.5).tan()*screen.aspect_ratio()*0.32;
                camera.focus=aim+Vec3::Y.cross(toward)*shift;
            }
        }
        let view=View{world:&self.world,nav:&self.atlas.maps[&self.world.player.area],camera:&camera,preview:studio.then_some(self.clip),
            player:if self.orbit.first_person && self.player_view==PlayerView::Full{PlayerView::Hidden}else{self.player_view},environment:self.environment || studio,
            dt:if studio || !blurred && (skipping || self.page==Page::Sleep){dt}else if active{dt*self.rate}else{0.}};
        self.scene_camera=None;
        if let Err(e)=self.stage.draw(&self.lib,view){
            let msg=e.to_string();
            if self.notice.0!=msg{eprintln!("{msg}");self.toast(msg);}
            if studio{self.revert();}
            else if self.live{self.page=Page::Menu;}
        }else{self.scene_camera=Some(camera);}
        #[cfg(feature="native")]
        if self.pending_photo{
            self.pending_photo=false;
            let saved=self.capture();self.show(saved);
        }
        self.ui(ctx,&camera);
        let hit=if self.pair_gesture.held(){None}else{self.scene_sample(ctx,false).and_then(|(_,hit)|hit)};
        self.clothing_hint(ctx,hit);
        if self.page==Page::Play && !self.frozen && self.clothing_hover.is_none()
            && self.world.hug.is_some_and(|h|h.steady() && !h.kind.bath()){
            self.pair_gesture.draw(ctx,Default::default(),self.elapsed,mushroom::Zone::Step,self.hip_zone(hit));
        }
        if self.page==Page::Studio && !ctx.input(|i|i.pointer.primary_down()){
            if let Some(n)=self.world.npc(){self.history.record(n);}
        }
    }
    fn discard_edit(&mut self){
        if self.new_resident{
            self.world.remove(self.world.selected);
            self.world.selected=self.previous_selection.min(self.world.residents.len().saturating_sub(1));
        }else if let (Some(n),Some(old))=(self.world.npc_mut(),self.preview_backup.take()){*n=old;}
        self.preview_backup=None;
        self.new_resident=false;
        self.history=Default::default();
    }
    fn finish_edit(&mut self){
        if let Some(n)=self.world.npc(){
            if n.who.name.trim().is_empty(){self.toast("请填写住户姓名");return}
            if !n.look.available(&self.lib){self.toast("搭配包含不可用的部件");return}
            if let Err(e)=n.check_appearance(){
                self.toast(e.to_string());return
            }
            if let Err(e)=self.stage.prepare_look(&self.lib,self.world.selected,&n.look){self.toast(e.to_string());return}
        }
        if let Some(n)=self.world.npc_mut(){
            n.reset_desire();
            if n.who.content_scope().minor_only(){n.redress();}
        }
        self.preview_backup=None;self.new_resident=false;
        self.world.sync_dropped_clothes(&self.atlas);
        self.page(Page::Play);
    }
    fn revert(&mut self){self.page(Page::Play);}
}
#[cfg(feature="native")]
impl eframe::App for Game{
    fn update(&mut self,ctx:&Context,frame:&mut eframe::Frame){
        let dt=if self.link_smoke.is_some() || self.controls_smoke.is_some(){0.1}else if self.smoke.is_some(){1./60.}else{ctx.input(|i|i.stable_dt.clamp(0.001,0.08))};
        self.begin_frame(ctx,dt);
        self.simulate(dt,|_,_,delta|delta);
        self.present(ctx,frame,|_,_,eye|eye);
        if let Some(mut test)=self.clothing_smoke.take(){
            test.update(self,ctx);
            self.clothing_smoke=Some(test);
            ctx.request_repaint();
            return
        }
        if let Some(mut test)=self.controls_smoke.take(){
            test.update(self,ctx);
            self.controls_smoke=Some(test);
            ctx.request_repaint();
            return
        }
        if let Some(mut test)=self.link_smoke.take(){
            test.update(self,ctx);
            self.link_smoke=Some(test);
            ctx.request_repaint();
            return
        }
        if let Some(smoke)=&mut self.smoke{
            if smoke.postures {
                if matches!(smoke.frame, 2|945|1210){
                    let p=&self.world.player;
                    let n=&mut self.world.residents[0];
                    n.redirect();n.delay=35.;n.who.area=p.area;
                    n.who.pos=p.pos+forward(p.yaw)*4.5;
                    n.who.yaw=p.yaw+std::f32::consts::PI;
                    n.temper=Temper::Active;n.habits.shy=false;
                    assert!(self.world.in_reach(&self.atlas,&self.rules,0));
                }
                if smoke.frame==1390 {
                    self.world.interact(Interact::Relax,&self.atlas,&self.rules).expect("side-by-side seats");
                }
                let expected = match smoke.frame {
                    125 => Some((302,313)), 250 => Some((302,315)),
                    375 => Some((302,324)), 500 => Some((305,333)),
                    625 => Some((302,324)), 750 => Some((302,315)),
                    850 => Some((302,313)), 940 => Some((1,1)),
                    1010 => Some((102,102)), 1130 => Some((150,150)),
                    1340 => Some((1,483)), 1660 => Some((8,310)),
                    1740 => Some((167,167)), 1920 => Some((176,176)),
                    2110 => Some((185,185)), 2220 => Some((1,1)),
                    _ => None,
                };
                if let Some(ids)=expected {
                    let (p,n)=self.stage.pair_objects(0).unwrap();
                    let actual=(p.motion.clip,n.motion.clip);
                    println!("Posture frame {}: SX/AX {actual:?}",smoke.frame);
                    assert_eq!(actual,ids,"pose at frame {}",smoke.frame);
                    assert!(p.rig.matrices.iter().chain(&n.rig.matrices).all(|m|m.is_finite()));
                }
                if smoke.frame==940 {assert!(self.before_floor.is_none());}
                if smoke.frame==2220 {assert!(self.world.hug.is_none() && self.world.floor_partner.is_none());}
                smoke.update(ctx,self.page);ctx.request_repaint();return
            }
            if matches!(smoke.frame,2|5|133|140){
                let undressed=matches!(smoke.frame,2|133);
                assert_eq!(self.world.player_undressed,undressed,"key 3 did not change player state");
                assert_eq!(self.stage.player_model().draws_player_body(),undressed,"wrong player mesh");
                if smoke.frame>=133{assert_eq!(self.world.hug.map(|h|h.pose().0),Some(103));}
            }
            if matches!(smoke.frame,1|2|3|5|133|140){
                assert_eq!(self.stage.player_model().draws_player_detail(),matches!(smoke.frame,1|3|133),"body detail at {}",smoke.frame);
            }
            if smoke.frame==1695{assert!(self.linked.is_some(),"sustained right click must enter the extended bank");}
            if smoke.frame==1745{assert!(self.linked.is_none() && self.world.hug.is_some_and(|h|h.kissing()),"return from extended playback");}
            if smoke.frame==1021{assert!(self.deck.is_some(),"F7 did not open the motion player");}
            if smoke.frame==1033{
                assert!(self.deck.is_none(),"F7 did not close the motion player");
                self.world=World::new(&self.lib,&self.atlas).expect("reset smoke world");
                self.orbit=Orbit::follow(&self.world.player);
                self.rules.social.kiss_hold_seconds=3.;
            }
            if matches!(smoke.frame,79|289|509|1034|1540) {
                let p=&self.world.player;
                let n=&mut self.world.residents[0];
                n.redirect();
                n.who.area=p.area;
                n.who.pos=p.pos+forward(self.orbit.yaw)*4.;
                n.who.yaw=self.orbit.yaw+if smoke.frame==289{0.}else{std::f32::consts::PI};
                n.delay=10.;
            }
            if smoke.frame==113 {
                assert_eq!(self.world.hug.map(|h|h.pose().0),Some(102),"right-click with W held did not reach hug loop");
            }
            if smoke.frame==116 {
                assert!(self.world.social.diary.len()>=2,"the hug and conversation should both be recorded");
                assert_eq!(self.world.held_partner(),Some(0));
            }
            let expected = match smoke.frame {
                128 => Some(103), 165 | 170 => Some(104), 185 => Some(105),
                223 => Some(102), 235 => Some(106),
                318 => Some(109), 444 => Some(110),
                540 => Some(150), 555 => Some(151), 600 => Some(152), 612 => Some(155),
                804 => Some(166), 868 => Some(167), 892 => Some(168), 939 => Some(169),
                958 => Some(174),
                1200 => Some(104), 1315 => Some(107), 1346 => Some(156),
                1386 => Some(150), 1426 => Some(151), 1468 => Some(152),
                _ => None,
            };
            if let Some(id) = expected {
                assert_eq!(self.world.hug.map(|h|h.pose().0),Some(id),"pair phase at {}",smoke.frame);
            }
            if matches!(smoke.frame,284|505|662|1008|1535|1820) {
                assert!(self.world.hug.is_none() && self.before_pair.is_none(),"release and camera restore at {}",smoke.frame);
            }
            if smoke.frame==170 && self.world.residents[0].look.has_jacket(&self.lib){
                assert!(!self.world.residents[0].look.show_jacket,"L must keep playing paired clips");
            }
            if matches!(smoke.frame,538|544) && self.world.residents[0].look.has_inner(&self.lib) {
                assert_eq!(self.world.residents[0].look.inner_layer,smoke.frame==538);
                assert_eq!(self.world.held_partner(),Some(0));
            }
            if smoke.frame==665 {
                self.world.interact(Interact::Relax,&self.atlas,&self.rules).expect("sit together");
                assert_eq!(self.world.seated_partner(&self.atlas),Some(0));
            }
            if smoke.frame==1008 {
                assert_eq!(self.world.player.activity,Activity::Sit);
                assert_eq!(self.world.residents[0].who.activity,Activity::Idle);
            }
            smoke.update(ctx,self.page)
        }
        ctx.request_repaint();
    }
    fn raw_input_hook(&mut self,_:&Context,raw:&mut egui::RawInput){
        if let Some(test)=&self.clothing_smoke{test.keys(raw)}
        else if let Some(test)=&mut self.link_smoke{test.keys(raw)}
        else if let Some(test)=&mut self.controls_smoke{test.keys(raw)}
        else if let Some(test)=&self.smoke{test.keys(raw)}
    }
    fn on_exit(&mut self){ self.shutdown(); }
}

impl Game {
    pub fn shutdown(&mut self){
        if self.testing || !self.live{return}
        self.leave_link();
        if let Err(e)=store::save(&settings_path(),&self.options){eprintln!("设置未保存，{e}");}
        if self.page==Page::Studio{self.revert();}
        if self.rest.is_some() || self.page==Page::Sleep{self.world.wake_or_stand(&self.atlas);}
        if self.options.auto_save{
            self.world.sync_dropped_clothes(&self.atlas);
            if let Err(e)=store::write_world(0,&self.world,&self.lib,&self.atlas){eprintln!("自动保存失败，{e}");}
        }
    }
}

#[cfg(not(feature="native"))]
impl Game {
    pub fn open(ctx:&Context,lib:Library)->Result<Self>{
        Self::new(ctx,lib,false,Renderer::new([1280,800]),None)
    }
    pub fn world(&self)->&World{&self.world}
    pub fn atlas(&self)->&Atlas{&self.atlas}
    pub fn current_page(&self)->Page{self.page}
    pub fn in_theater(&self)->bool{self.linked.is_some() || self.deck.is_some()}
    pub fn running(&self)->bool{self.turn.is_some_and(|t|t.active)}
    pub fn take_photo_request(&mut self)->bool{std::mem::take(&mut self.pending_photo)}
    pub fn frame(&self)->std::cell::RefMut<'_,rgsn3::gpu::SceneFrame>{self.stage.gpu.frame()}
    pub fn notify(&mut self,message:String){self.toast(message)}
    pub fn start_world(&mut self){self.set_world(World::new(&self.lib,&self.atlas))}
    pub fn open_world(&mut self,path:&Path){self.set_world(store::world_file(path,&self.lib,&self.atlas))}
    pub fn travel(&mut self,area:u32){self.visit(area)}
    pub fn graphics(&self)->(f32,bool){(self.options.scale,self.options.particles)}
    pub fn area_title(&self)->&str{&self.lib.maps[&self.world.player.area].title}
}
#[cfg(feature="native")]
#[derive(Default)]
struct Smoke{frame:u32,received:usize,postures:bool}
#[cfg(feature="native")]
impl Smoke{
    const FRAMES:[(u32,&'static str,Page);21]=[
        (6,"play",Page::Play),(21,"chat",Page::Talk),(35,"studio",Page::Studio),
        (45,"editor-face",Page::Studio),(60,"map",Page::Map),(75,"menu",Page::Menu),
        (113,"hug",Page::Play),(165,"kiss",Page::Play),(223,"returned",Page::Play),
        (318,"behind",Page::Play),(540,"invited",Page::Play),(600,"invited-kiss",Page::Play),
        (662,"released",Page::Play),(868,"seated",Page::Play),(939,"seated-close",Page::Play),
        (1008,"seated-exit",Page::Play),(1021,"motion-library",Page::Play),
        (1200,"kiss-hold",Page::Play),(1468,"kiss-response",Page::Play),(1535,"response-exit",Page::Play),(1820,"linked-exit",Page::Play),
    ];
    const POSES:&'static [(u32,&'static str,Page)]=&[
        (125,"floor-crouch",Page::Play),(250,"floor-sit",Page::Play),
        (375,"floor-stretch",Page::Play),(500,"floor-lie",Page::Play),
        (625,"floor-return",Page::Play),(1130,"standing-swap",Page::Play),
        (1340,"chat-gesture",Page::Play),(1660,"side-lean",Page::Play),
        (1920,"seat-switch",Page::Play),(2110,"seat-alternate",Page::Play),
        (2220,"posture-exit",Page::Play),
    ];
    fn keys(&self,raw:&mut egui::RawInput){
        // Never mix physical cursor movement/keyboard input into scripted events.
        raw.events.retain(|e|!matches!(e,egui::Event::PointerMoved(_)|egui::Event::PointerButton{..}|egui::Event::PointerGone|egui::Event::Key{..}));
        use Key::*;
        let f=self.frame;
        if self.postures {
            raw.modifiers.shift=matches!(f,6|7|510|511|635|636|760|761);
            for (key,t) in [(Z,6),(Z,135),(Z,260),(Z,385),(Z,510),(Z,635),(Z,760),
                (F,853),(Z,1020),(J,1140),(K,1220),(J,1670),(Z,1750),(Z,1930),(X,2120)] {
                if t==f || t+1==f{raw.events.push(egui::Event::Key{key,physical_key:Some(key),pressed:t==f,repeat:false,modifiers:raw.modifiers});}
            }
            // A real down/up pair on separate frames, outside every UI panel.
            if matches!(f,958|962){
                let pos=egui::pos2(440.,300.);
                raw.events.push(egui::Event::PointerMoved(pos));
                raw.events.push(egui::Event::PointerButton{pos,button:egui::PointerButton::Secondary,pressed:f==958,modifiers:Default::default()});
            }
            return
        }
        if matches!(f,83|84|118|119|175|176|289|290|795|796|873|874|1640|1680){
            let pos=egui::pos2(440.,300.);
            raw.events.push(egui::Event::PointerMoved(pos));
            raw.events.push(egui::Event::PointerButton{pos,button:egui::PointerButton::Secondary,
                pressed:matches!(f,83|118|175|289|795|873|1640),modifiers:Default::default()});
        }
        raw.modifiers.shift=matches!(f,512|513|535|536|541|542);
        for (key,t,end) in [(Num3,1,2),(Num2,2,3),(Num2,3,4),(Num3,4,5),(Num3,132,133),(Num3,139,140),(W,7,13),(G,15,16),(F2,25,26),(V,39,40),(Tab,52,53),(Escape,64,65),(Escape,68,69),(Escape,77,78),(W,82,94),(K,114,115),
            (L,167,168),(L,172,173),(J,230,231),(J,512,513),(L,535,536),(L,541,542),
            (F,545,546),(J,605,606),(J,945,946),(F7,1014,1015),(F7,1028,1029),(J,1040,1041),(F,1070,1071),(J,1471,1472),(J,1550,1551),(F,1580,1581),(J,1710,1711),(J,1750,1751)]{
            if t==f || end==f{
                raw.events.push(egui::Event::Key{key,physical_key:Some(key),pressed:t==f,repeat:false,modifiers:Default::default()});
            }
        }
    }
    fn update(&mut self,ctx:&Context,page:Page){
        let frames=if self.postures{Self::POSES}else{&Self::FRAMES};
        if let Some((_,_,p))=frames.iter().find(|(t,_,_)|*t==self.frame){
            assert_eq!(page,*p,"input test on frame {}",self.frame);
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
        }
        for ev in ctx.input(|i|i.events.clone()){
            if let egui::Event::Screenshot{image,..}=ev{
                let path=format!("captures/{}.png",frames[self.received].1);
                let bytes:Vec<_>=image.pixels.iter().flat_map(|p|p.to_array()).collect();
                std::fs::create_dir_all("captures").unwrap();
                image::save_buffer(&path,&bytes,image.width() as u32,image.height() as u32,image::ColorType::Rgba8).unwrap();
                println!("UI · {path}");
                self.received+=1;
                if self.received==frames.len(){ctx.send_viewport_cmd(egui::ViewportCommand::Close)}
            }
        }
        self.frame+=1;
        assert!(self.frame<frames.last().unwrap().0+160,"native capture timed out at {} of {}, minimized={:?}",self.received,frames.len(),ctx.input(|i|i.viewport().minimized));
    }
}

