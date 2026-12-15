use super::*;
use egui::{Align,Align2,Area,Color32 as C,FontFamily,FontId,Frame,LayerId,Layout,Order,Rect,RichText as Text,ScrollArea,Stroke,Ui,Vec2,Button,vec2,pos2,StrokeKind};
#[path="family_panel.rs"] mod family_panel;

const INK:C=C::from_rgb(23,32,47);
const ACCENT:C=C::from_rgb(129,231,209);
const SOFT:C=C::from_rgb(183,200,210);
const WHITE:C=C::from_rgb(250,250,247);
const PEACH:C=C::from_rgb(255,194,156);

pub(super) fn theme(ctx:&Context){
    let mut fonts=egui::FontDefinitions::default();
    for path in [r"C:\Windows\Fonts\msyh.ttc",r"C:\Windows\Fonts\simhei.ttf",
                  "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc","/mnt/c/Windows/Fonts/msyh.ttc"]{
        if let Ok(bytes)=std::fs::read(path){
            fonts.font_data.insert("han".into(),egui::FontData::from_owned(bytes).into());
            for family in [FontFamily::Proportional,FontFamily::Monospace]{
                fonts.families.entry(family).or_default().push("han".into());
            }
            ctx.set_fonts(fonts);
            break;
        }
    }
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|s|{
        s.visuals=egui::Visuals::dark();
        s.visuals.panel_fill=INK;
        s.visuals.window_fill=INK;
        s.visuals.widgets.noninteractive.fg_stroke.color=WHITE;
        s.visuals.widgets.inactive.weak_bg_fill=C::from_rgb(50,65,81);
        s.visuals.widgets.inactive.bg_fill=C::from_rgb(55,74,86);
        s.visuals.widgets.inactive.fg_stroke.color=WHITE;
        s.visuals.widgets.hovered.weak_bg_fill=C::from_rgb(65,99,109);
        s.visuals.widgets.hovered.bg_stroke=Stroke::new(1_f32,ACCENT);
        s.visuals.widgets.active.bg_stroke=Stroke::new(1_f32,ACCENT);
        s.visuals.extreme_bg_color=C::from_rgb(15,24,36);
        s.visuals.selection.bg_fill=C::from_rgb(36,101,105);
        s.visuals.selection.stroke=Stroke::new(1_f32,ACCENT);
        s.spacing.item_spacing=vec2(8.,7.);
        s.spacing.button_padding=vec2(11.,6.);
        s.spacing.interact_size.y=26.;
        s.text_styles.insert(egui::TextStyle::Body,FontId::proportional(15.));
        s.text_styles.insert(egui::TextStyle::Button,FontId::proportional(15.));
        s.text_styles.insert(egui::TextStyle::Heading,FontId::proportional(24.));
    });
}
fn card(pad:i8,opacity:u8)->Frame{
    Frame::new().inner_margin(pad).corner_radius(13)
        .stroke(Stroke::new(1_f32,C::from_white_alpha(38)))
        .fill(C::from_rgba_unmultiplied(19,30,44,opacity))
}
fn area(ctx:&Context,id:&str,anchor:Align2,x:f32,y:f32,show:impl FnOnce(&mut Ui)){
    Area::new(egui::Id::new(id)).order(Order::Middle).anchor(anchor,vec2(x,y))
        .default_height(ctx.screen_rect().height()-18.).movable(false).show(ctx,show);
}
pub(super) fn pair_controls(ctx:&Context,id:&str,width:f32,show:impl FnOnce(&mut Ui)){
    area(ctx,id,Align2::RIGHT_BOTTOM,-22.,-22.,|ui|{
        card(13,231).show(ui,|ui|{
            ui.set_width(width);
            // A bottom-anchored area starts the frame with the previous
            // phase's height. Allow new rows to grow before enabling scroll.
            ui.set_max_height(ctx.screen_rect().height()-80.);
            ScrollArea::vertical().auto_shrink([false,true]).show(ui,show);
        });
    });
}
pub(super) fn scene_image(ctx:&Context,texture:Option<egui::TextureId>){
    // Engine hosts draw the 3D scene directly under the UI.
    let Some(texture)=texture else{return};
    ctx.layer_painter(LayerId::background()).image(texture,ctx.screen_rect(),
        Rect::from_min_max(pos2(0.,0.),pos2(1.,1.)),C::WHITE);
}
pub(super) fn button(ui:&mut Ui,title:&str,width:f32,primary:bool)->bool{
    let mut b=Button::new(Text::new(title).size(15.).color(if primary{INK}else{WHITE})).corner_radius(7.);
    if primary{b=b.fill(ACCENT);}
    ui.add_sized([width,35.],b).clicked()
}
fn hint(ui:&mut Ui,s:impl Into<String>){ui.label(Text::new(s.into()).color(SOFT).size(13.));}
fn caption(ui:&mut Ui,s:impl Into<String>){ui.label(Text::new(s.into()).color(ACCENT).size(13.).strong());}
fn mood_color(n:&Npc,r:&Rules)->C{
    match n.mood(r){Mood::Neutral=>SOFT,Mood::Friend=>ACCENT,Mood::Love=>C::from_rgb(255,161,181),Mood::Jealous=>PEACH}
}
fn sunny(ui:&mut Ui,hour:f32){
    let (rect,_)=ui.allocate_exact_size(vec2(32.,32.),egui::Sense::hover());
    let p=ui.painter();
    let o=rect.center();
    if (6.0..18.5).contains(&hour){
        p.circle_filled(o,7.,PEACH);
        for i in 0..8{
            let axis=Vec2::angled(i as f32*std::f32::consts::FRAC_PI_4);
            p.line_segment([o+axis*10.,o+axis*14.],Stroke::new(1.6_f32,PEACH));
        }
    }else{
        p.circle_filled(o,11.,ACCENT);
        p.circle_filled(o+vec2(4.,-4.),10.,INK);
    }
}
fn field(ui:&mut Ui,name:&str,input:&mut String){
    ui.horizontal(|ui|{
        ui.label(name);ui.add(egui::TextEdit::singleline(input).desired_width(166.).char_limit(32));
    });
}
impl Game{
    fn place(&self,id:u32)->&str{self.lib.maps.get(&id).map_or("未知区域",|m|&m.title)}
    fn action_name(&self)->String{
        if self.world.player.activity.fixed(){return "起身".into()}
        match self.world.nearby(&self.atlas,&self.rules).map(|a|a.kind){
            Some(Kind::Door(id))=>return format!("前往{}",self.place(id)),
            Some(Kind::Bed)=>"睡觉",Some(Kind::Chair)=>"坐下",Some(Kind::Change)=>"换装",
            Some(Kind::Bath)=>"洗漱",Some(Kind::Toilet)=>"洗手间",Some(Kind::Pray)=>"祈愿",
            _=>"休息",
        }.into()
    }
    pub(super) fn ui(&mut self,ctx:&Context,cam:&Camera){
        let screen=ctx.screen_rect();
        let painter=ctx.layer_painter(LayerId::background());
        scene_image(ctx,self.texture);
        match self.page{
            Page::Play if self.hud=>self.hud(ctx,cam),
            Page::Play=>{},
            Page::Studio=>self.editor(ctx),
            page=>{
                let title_view=!cfg!(feature="native") && page==Page::Start && !self.live && screen.width()>=800.;
                if !title_view && !matches!(page,Page::Talk|Page::Sleep|Page::Resting){painter.rect_filled(screen,0,C::from_black_alpha(86));}
                let (title,w)=match page{
                    Page::Resting=>("休息中",380.),Page::Start=>(if cfg!(feature="native"){"初夏  /  生活手记"}else{"初夏  /  生活手记   ·   Bevy"},420.),Page::Import=>("确认导入",570.),Page::Menu=>("暂停",322.),Page::Settings=>("游戏设置",460.),Page::Map=>("区域地图",756.),
                    Page::People=>("住户管理",696.),Page::Talk=>("互动",266.),
                    Page::Files=>("世界存档",626.),Page::Sleep=>("休息",380.),Page::Help=>("操作指南",504.),_=>unreachable!(),
                };
                let (anchor,x,y)=match page{
                    Page::Start if title_view=>(Align2::LEFT_CENTER,24.,0.),
                    Page::Talk=>(Align2::RIGHT_CENTER,-26.,0.),
                    Page::Sleep if self.world.sleep_partner.is_none()=>(Align2::RIGHT_TOP,-18.,18.),
                    Page::Sleep|Page::Resting=>(Align2::CENTER_TOP,0.,18.),
                    _=>(Align2::CENTER_CENTER,0.,0.),
                };
                area(ctx,title,anchor,x,y,|ui|{
                    card(20,242).show(ui,|ui|{
                        ui.set_width(w);
                        let scroll=!matches!(page,Page::Menu|Page::Sleep);
                        if scroll{ui.set_max_height(screen.height()-128.);}
                        ui.horizontal(|ui|{
                            ui.heading(title);
                            ui.with_layout(Layout::right_to_left(Align::Center),|ui|{
                                if page!=Page::Start && ui.button("返回   Esc").clicked(){self.back();}
                            });
                        });
                        ui.add_space(4.);
                        let body=|ui:&mut Ui|{
                            match page{
                                Page::Resting=>{
                                    if let Some(rest)=&self.rest{
                                        ui.heading(format!("第 {} 天  {}",self.world.day(),self.world.clock()));
                                        ui.add(egui::ProgressBar::new(rest.progress()).show_percentage());
                                        hint(ui,"住户按各自日程活动。按 Esc 可提前起床。");
                                    }
                                }
                                Page::Start=>self.start(ui,ctx),Page::Import=>self.import_preview(ui),
                                Page::Menu=>self.menu(ui,ctx),Page::Talk=>self.conversation(ui),
                                Page::Settings=>self.settings(ui),Page::Map=>self.map(ui),
                                Page::People=>self.people(ui),Page::Files=>self.files(ui),
                                Page::Sleep=>self.sleep(ui),Page::Help=>help(ui),_=>{}
                            }
                        };
                        if scroll{
                            ScrollArea::vertical().auto_shrink([false,true]).show(ui,body);
                        }else{
                            let mut body=body;
                            body(ui);
                        }
                    });
                });
            }
        }
        self.draw_notice(ctx);
    }
    pub(super) fn draw_notice(&self,ctx:&Context){
        if self.notice.1>0.{
            Area::new("toast".into()).order(Order::Foreground).anchor(Align2::CENTER_TOP,vec2(0.,26.)).interactable(false).show(ctx,|ui|{
                card(12,229).show(ui,|ui|{ui.set_max_width(440.);ui.label(Text::new(&self.notice.0).color(WHITE).size(16.));});
            });
        }
    }
    fn hud(&mut self,ctx:&Context,cam:&Camera){
        let screen=ctx.screen_rect();
        let painter=ctx.layer_painter(LayerId::background());
        if self.options.cursor{
            painter.circle_stroke(screen.center(),5.,Stroke::new(1.3_f32,WHITE));
            painter.circle_filled(screen.center(),1.5,WHITE);
        }
        if self.options.markers{
            for &i in self.stage.visible_residents(){
                let n=&self.world.residents[i];
                if self.world.carried_by(i).is_some(){continue}
                let h=match n.who.activity{Activity::Rest|Activity::FloorLie=>5.,a if a.fixed()=>16.5,_=>21.7};
                let height=if n.who.is_minor(){rgsn3::rig::family_pose::child_height(n.who.family.age as u8)/19.}else{n.look.height};
                let mut world=n.who.pos+Vec3::Y*h*height;
                if n.who.activity==Activity::Swim{
                    if let Some(surface)=self.atlas.maps[&n.who.area].swim_surface(n.who.pos){world.y=surface+5.*n.look.height;}
                }
                if self.atlas.maps[&n.who.area].ray(cam.eye,world-cam.eye)<0.97{continue}
                if let Some(t)=cam.screen(world,screen.width()/screen.height()){
                    let pos=screen.min+vec2(t.x*screen.width(),t.y*screen.height());
                    let color=if i==self.world.selected{ACCENT}else{WHITE};
                    let galley=painter.layout_no_wrap(n.who.name.clone(),FontId::proportional(14.),color);
                    let r=Rect::from_center_size(pos,galley.size()+vec2(22.,6.));
                    painter.rect_filled(r,11,C::from_black_alpha(157));
                    painter.galley(r.center()-galley.size()*0.5,galley,color);
                    painter.add(egui::Shape::convex_polygon(vec![pos+vec2(-4.,16.),pos+vec2(4.,16.),pos+vec2(0.,20.)],color,Stroke::NONE));
                }
            }
        }
        area(ctx,"clock",Align2::LEFT_TOP,22.,20.,|ui|{
            card(12,213).show(ui,|ui|{
                ui.horizontal(|ui|{
                    sunny(ui,self.world.hour());
                    ui.add_space(3.);
                    ui.label(Text::new(self.world.clock()).size(30.).strong());
                    ui.separator();
                    ui.vertical(|ui|{
                        ui.spacing_mut().item_spacing.y=2.;
                        let [m,d]=rgsn3::events::date(self.world.day());
                        caption(ui,format!("{m}/{d} · 第 {} 天",self.world.day()));
                        ui.label(self.place(self.world.player.area));
                    });
                    if self.frozen{caption(ui,"暂停")}else if self.rate!=1.{caption(ui,format!("×{}",self.rate))}
                });
            });
        });
        area(ctx,"quick",Align2::RIGHT_TOP,-22.,20.,|ui|{
            card(6,213).show(ui,|ui|{
                ui.horizontal(|ui|{
                    for (label,page) in [("地图",Page::Map),("住户",Page::People),("换装",Page::Studio),("菜单",Page::Menu)]{
                        if ui.add(Button::new(label).frame(false)).clicked(){self.page(page);}
                    }
                });
            });
        });
        if let Some(n)=self.world.npc(){
            let color=mood_color(n,&self.rules);
            let name=format!("{}  ·  {} 岁",n.who.name,n.who.family.age);
            let stamina=n.who.stamina;
            let day=n.look.pregnancy_day;
            let infant=n.who.infant();
            let hungry=n.needs.hunger;
            let note=if matches!(n.who.activity,Activity::Exhausted(_)){
                n.label().to_owned()
            }else if let Some(s)=self.world.strike.filter(|s|s.target==self.world.selected){
                s.target_status().to_string()
            }else if let Some(h)=self.world.hug{
                h.label().to_string()
            }else if n.who.area==self.world.player.area{
                format!("{}  ·  距离 {:.1}",n.label(),n.who.pos.distance(self.world.player.pos))
            }else{format!("{}  ·  {}",self.place(n.who.area),n.label())};
            let count=self.world.residents.len();
            area(ctx,"who",Align2::LEFT_BOTTOM,22.,-22.,|ui|{
                card(12,214).show(ui,|ui|{
                    ui.horizontal(|ui|{
                        let (r,_)=ui.allocate_exact_size(vec2(34.,34.),egui::Sense::hover());
                        ui.painter().circle_stroke(r.center(),16.,Stroke::new(1.5_f32,color));
                        ui.painter().text(r.center(),Align2::CENTER_CENTER,format!("{:02}",self.world.selected+1),FontId::proportional(15.),color);
                        ui.vertical(|ui|{
                            ui.spacing_mut().item_spacing.y=1.;
                            ui.set_min_width(124.);
                            ui.label(Text::new(&name).size(17.).strong());hint(ui,note);
                        });
                        if count>1 && self.world.hug.is_none() && ui.small_button("切换").clicked(){self.world.selected=(self.world.selected+1)%count;}
                    });
                    if day>0{ui.label(Text::new(format!("孕期   第 {day} / 3 天")).color(PEACH));}
                    ui.horizontal(|ui|{
                        let (label,value)=if infant{("饱腹",100.-hungry)}else{("耐力",stamina)};
                        hint(ui,label);
                        let color=if value<30.{PEACH}else{ACCENT};
                        ui.add(egui::ProgressBar::new(value/100.).desired_width(122.).desired_height(6.).fill(color));
                        hint(ui,format!("{value:.0}"));
                    });
                    if self.world.player.stamina<99.95{
                        hint(ui,format!("玩家体力  {:.0} / 100",self.world.player.stamina));
                    }
                });
            });
        }
        if let Some(inv)=self.world.social.invite.as_ref(){
            let remaining=(inv.expires-self.world.minutes).ceil().max(0.) as u32;
            let line=format!("{}：{}",self.world.residents[inv.from].who.name,inv.line);
            area(ctx,"invitation",Align2::CENTER_TOP,0.,90.,|ui|{
                card(12,233).show(ui,|ui|{
                    ui.set_max_width(336.);
                    ui.label(Text::new(line).color(WHITE).size(16.));
                    ui.horizontal(|ui|{
                        if button(ui,"Y  接受",100.,true){self.reply_to_invite(true);}
                        if button(ui,"U  下次吧",100.,false){self.reply_to_invite(false);}
                        hint(ui,format!("剩 {remaining} 分钟"));
                    });
                });
            });
        }
        self.subtitle(ctx);
        if self.world.hug.is_none(){self.bed_prompt(ctx);}
        if let Some(h)=self.world.hug.filter(|h|h.reclining && h.steady() && !self.action_panel){
            area(ctx,"recline-action",Align2::CENTER_BOTTOM,0.,-22.,|ui|{
                card(5,207).show(ui,|ui|{
                    ui.horizontal(|ui|{
                        if h.kissing(){
                            if button(ui,"F8  进入待机",138.,true){self.start_link(false);}
                        }else if button(ui,"F  亲吻",100.,true){self.right_click();}
                        if button(ui,"J  离开",98.,false){self.world.hug.as_mut().unwrap().release();}
                    });
                });
            });
        }
        if !self.action_panel{return}
        if let Some(h)=self.world.hug{
            self.pair_panel(ctx,h);
        }else{
            area(ctx,"actions",Align2::RIGHT_BOTTOM,-22.,-22.,|ui|{
                card(7,216).show(ui,|ui|{
                    ui.horizontal(|ui|{
                        let a=self.world.player.activity;
                        let label=match a{
                            Activity::Sit=>Some("Z  靠坐"),Activity::Lean=>Some("Z  坐直"),
                            _ if self.world.floor_partner.is_some()=>Some("Z  换姿"),
                            Activity::FloorLie=>Some("Z  坐起"),
                            _ if a.on_floor()=>Some("Z  躺下"),
                            _ if !a.fixed() && self.world.hands.is_none()=>Some("Z  席地坐"),
                            _=>None,
                        };
                        if let Some(label)=label{if button(ui,label,96.,false){self.posture_input(false);}}
                        if button(ui,&format!("F   {}",self.action_name()),103.,false){self.use_nearby();}
                        if self.world.hands.is_some(){
                            if button(ui,"右键  松手",112.,true){self.right_click();}
                        }else if let Some((_,a))=self.world.approach(&self.atlas,&self.rules){
                            if button(ui,&format!("右键  {}",a.label()),126.,true){self.right_click();}
                        }
                        if button(ui,"G   互动",97.,true){self.talk();}
                    });
                    if self.world.hands.is_none() && !self.world.player.activity.fixed(){
                        ui.horizontal(|ui|{
                            if button(ui,"X   出拳",103.,false){self.strike_input(false);}
                            if button(ui,"T   扇耳光",112.,false){self.strike_input(true);}
                        });
                    }
                });
            });
        }
    }

    fn bed_prompt(&mut self,ctx:&Context){
        if self.wake_focus.is_some() || self.world.player.jump_phase().is_some() || self.world.player.activity==Activity::Swim{return}
        let nav=&self.atlas.maps[&self.world.player.area];
        let seat=self.world.nearby_seat(nav,&self.rules);
        let player=self.world.near_bed(&self.atlas,&self.rules);
        let together=player && self.world.can_sleep_together(nav,&self.rules);
        let bedside=self.world.bedside_action(&self.atlas,&self.rules);
        let resident=bedside.is_none() && !together && self.world.resident_bed_nearby(&self.atlas,&self.rules);
        if !player && !resident && seat.is_none() && bedside.is_none(){return}
        let raised=self.action_panel || ctx.screen_rect().width()<960.;
        area(ctx,"bed-action",Align2::CENTER_BOTTOM,0.,if raised{-104.}else{-22.},|ui|{
            card(5,207).show(ui,|ui|{
                ui.horizontal(|ui|{
                    if let Some((i,action))=bedside{
                        use rgsn3::life::Bedside;
                        let name=&self.world.residents[i].who.name;
                        let label=match action{
                            Bedside::Wake=>format!("Y  轻唤{name}"),
                            Bedside::Waking=>format!("{name}正在醒来…"),
                            Bedside::Invite=>format!("Y  邀请{name}相伴"),
                        };
                        if action==Bedside::Waking{hint(ui,label);}
                        else if button(ui,&label,176.,true){self.bedside_input();}
                    }
                    if together && button(ui,"Ctrl + X  一起睡觉",162.,true){self.shared_sleep();}
                    if player && button(ui,"8  上床休息",118.,!together){self.bed_input(false);}
                    if resident && button(ui,"Shift + X  让她睡觉",165.,!player){self.bed_input(true);}
                    if let Some(label)=seat{
                        if button(ui,&format!("O  {label}"),120.,!player && !resident){self.seat_input();}
                    }
                });
            });
        });
    }

    pub(super) fn subtitle(&self,ctx:&Context){
        let Some((speaker,line))=self.audio.active_line().filter(|_|self.options.subtitles) else{return};
        let offset=if self.linked.is_some() && self.action_panel{-175.}else{0.};
        area(ctx,"speech",Align2::CENTER_BOTTOM,offset,-82.,|ui|{
            card(14,222).show(ui,|ui|{
                ui.set_max_width(500.);
                caption(ui,speaker);
                ui.label(Text::new(line).size(18.));
            });
        });
    }

    fn pair_panel(&mut self,ctx:&Context,h:Hug){
        let n=&self.world.residents[h.partner];
        let mut advance=false;
        let mut hand=None;
        let mut choice=None;
        let mut action=None;
        let mut photo=false;
        let mut release=false;
        let mut posture=false;
        let mut more=false;let mut stand=false;let mut browse=false;let mut linked=false;let mut lie_down=false;
        pair_controls(ctx,"pair-actions",256.,|ui|{
                caption(ui,format!("{}   ·   {}",n.who.name,h.label()));
                if h.releasing() {return}
                ui.horizontal(|ui|{
                    if button(ui,&format!("右键 / F  {}",h.next_label()),155.,true){advance=true;}
                    if button(ui,if h.kind.resting(){"J  起身"}else{"J  松开"},91.,false){release=true;}
                });
                if h.can_change() && !h.kissing(){
                    let text=if h.kind.seated(){"Z  切换坐姿"}else if h.kind.bath(){"Z  换到另一面"}
                        else if h.kind.bed_pair(){"Z  交换位置"}else{"Z  交换主动方"};
                    posture=button(ui,text,256.,false);
                }
                if rgsn3::links::can_lie_down(h){
                    lie_down=button(ui,"Enter  躺下，等待选择",256.,true);
                }
                if !rgsn3::links::routes(h).is_empty(){
                    linked=button(ui,"长按右键 / F8  进入待机",256.,false);
                }
                if h.kissing(){
                    if let Some(value)=h.kiss_progress(self.rules.social.kiss_hold_seconds){
                        ui.add(egui::ProgressBar::new(value).desired_width(256.).text(format!("保持亲吻 · {:.1} 秒后换姿",(1.-value)*self.rules.social.kiss_hold_seconds)));
                    }
                    more=button(ui,"Shift + F   交换姿势",256.,false);
                    browse=button(ui,"F7   浏览全部动作片段",256.,false);
                }
                if h.kind.alternate_exit() && h.steady(){stand=button(ui,if h.kind.seated(){"X   一起起身"}else{"X   换一方起身"},256.,false);}
                if h.kind.resting() || h.kind.bed_pair() || h.kind.bath() {
                    if button(ui,"F12  合影",256.,false){photo=true;}
                    return;
                }
                // Keep the next/release buttons at the same screen position
                // during a bridge. Only ancillary actions need a steady pose.
                if !h.steady(){ui.disable();}
                if !h.kind.seated() {
                    ui.horizontal(|ui|{
                        if button(ui,"I  牵手走",123.,false){hand=Some(false);}
                        if button(ui,"让她牵手",123.,false){hand=Some(true);}
                    });
                }
                ui.horizontal(|ui|{
                    if button(ui,"K  说说话",123.,false){action=Some(PairAction::Chat);}
                    if h.kind.seated() {
                        if button(ui,"F12  合影",123.,false){photo=true;}
                    } else if button(ui,"Shift+T  散步",123.,false){action=Some(PairAction::Walk);}
                });
                ui.horizontal(|ui|{
                    let label=if n.look.shows(202){"L  收起外层"}else{"L  穿上外层"};
                    let jacket=ui.add_enabled(n.look.has_jacket(&self.lib),Button::new(label).min_size(vec2(123.,35.)))
                        .on_hover_text("这件搭配的 0202 部件可能是袖子或外层")
                        .on_disabled_hover_text("需要包含独立袖部或外层、上装和下装的搭配");
                    if jacket.clicked(){choice=Some(Wardrobe::Jacket);}
                    let label=if n.look.inner_layer{"恢复外搭"}else{"换上内搭"};
                    if ui.add_enabled(n.look.inner_layer || n.look.has_inner(&self.lib),
                        Button::new(label).min_size(vec2(123.,35.)))
                        .on_hover_text("Shift + L  切换内搭和外搭")
                        .on_disabled_hover_text("在 F2 中将内层 1 和内层 2 配齐").clicked(){
                        choice=Some(Wardrobe::Inner);
                    }
                });
                ui.horizontal(|ui|{
                    hint(ui,format!("搭配 · {}",n.look.outfit));
                    if h.kind != Embrace::Seated && ui.small_button("F12  合影").clicked(){photo=true;}
                });
                ui.horizontal(|ui|{
                    ui.spacing_mut().item_spacing.x=4.;
                    for (slot,id) in n.outfits.iter().enumerate(){
                        let valid=self.lib.outfits.get(id).is_some_and(|a|rgsn3::profile::slots(a).next().is_some());
                        let b=Button::new((slot+1).to_string()).min_size(vec2(28.,26.)).selected(valid && n.current_outfit()==Some(slot));
                        if ui.add_enabled(valid,b).on_hover_text(id.as_str()).on_disabled_hover_text("按 F2 保存完整搭配").clicked(){
                            choice=Some(Wardrobe::Preset(slot));
                        }
                    }
                });
        });
        if posture{self.posture_input(false);return}
        if linked || lie_down{self.start_link(lie_down);return}
        if browse{self.open_deck();return}
        if more || stand {
            if !self.frozen{if let Some(h)=&mut self.world.hug{if stand{h.rise_together();}else{h.continue_kiss();}}}
            return
        }
        if release {self.hug_input(false,Embrace::Front);}
        else if advance {self.right_click();}
        else if let Some(lead)=hand {self.hand_input(lead);}
        else if let Some(a)=action {self.pair_event(a);}
        else if let Some(c)=choice {self.change_pair_look(c);}
        else if photo {self.pending_photo=true;}
    }

    fn menu(&mut self,ui:&mut Ui,ctx:&Context){
        hint(ui,format!("{}   /   第 {} 天   {}   /   {}",self.world.name,self.world.day(),self.world.clock(),self.place(self.world.player.area)));
        ui.add_space(5.);
        let w=ui.available_width();
        if button(ui,"继续游戏",w,true){self.page(Page::Play)}
        for (a,b) in [
            (("区域地图",Page::Map),("住户管理",Page::People)),
            (("角色与服装",Page::Studio),("世界存档",Page::Files)),
            (("游戏设置",Page::Settings),("操作指南",Page::Help)),
        ]{
            ui.horizontal(|ui|{
                for (label,page) in [a,b]{if button(ui,label,w*0.5-4.,false){self.page(page)}}
            });
        }
        ui.separator();
        ui.horizontal(|ui|{
            ui.label("时间");
            for (name,k) in [("暂停",0.),("正常",1.),("快进",3.),("加速",8.)]{
                if ui.selectable_label(if self.frozen{k==0.}else{k==self.rate},name).clicked(){
                    self.frozen=k==0.;if k>0.{self.rate=k;}
                }
            }
        });
        if button(ui,"退出游戏",w,false){ctx.send_viewport_cmd(egui::ViewportCommand::Close)}
    }
    fn conversation(&mut self,ui:&mut Ui){
        let Some(n)=self.world.npc()else{return};
        let close=self.world.in_reach(&self.atlas,&self.rules,self.world.selected);
        let following=n.following;
        let birthday=n.is_birthday(self.world.day());
        let personal=n.who.can_date_player(&self.world.player);
        ui.label(Text::new(format!("{}  ·  {}",n.who.name,n.temper.label())).size(19.).color(mood_color(n,&self.rules)));
        hint(ui,format!("{}   /   {}",self.place(n.who.area),n.label()));
        family_panel::pregnancy_status(ui,&n.who,self.world.minutes);
        if matches!(n.who.activity,Activity::Exhausted(_)){
            hint(ui,"请等她恢复耐力并站稳。");
            return
        }
        ui.separator();
        if close{
            let i=self.world.selected;
            let p=self.world.player.activity;
            if (!p.fixed() || p.on_floor()) && self.world.floor_partner.is_none() && !n.who.activity.fixed(){
                if button(ui,"一起席地休息",264.,false){
                    let result=self.world.invite_floor(&self.atlas,&self.rules);
                    if result.is_ok(){self.page(Page::Play);}
                    self.show(result);return
                }
            }
            if self.world.floor_partner==Some(i){
                hint(ui,"Z 换姿 · Shift + Z 反向 · F 一起起身");
                if button(ui,"一起起身",264.,true){self.page(Page::Play);self.use_nearby();return}
            }
            if personal && matches!(p,Activity::Sit|Activity::Lean){
                let paired=self.world.seated_partner(&self.atlas)==Some(i);
                if paired || !n.who.activity.fixed(){
                    ui.horizontal_wrapped(|ui|{
                        for (title,kind) in [("并肩",Embrace::Seated),("面对面",Embrace::FacingSeat),("换坐姿",Embrace::FacingSeatAlt)]{
                            if ui.button(title).clicked(){self.context_start(i,kind);}
                        }
                    });
                    if self.page!=Page::Talk{return}
                }
            }
            if personal && matches!(self.world.player.activity,Activity::Sit|Activity::Soak) && self.atlas.maps[&self.world.player.area].anchors.iter().any(|a|a.kind==Kind::Bath){
                let soak=self.world.player.activity==Activity::Soak;
                for (kind,title) in [(Embrace::WashBack,"背面洗漱"),(Embrace::WashFront,"正面洗漱"),(Embrace::TogetherSoak,"一起泡澡")]{
                    if soak!=(kind==Embrace::TogetherSoak){continue}
                    if button(ui,title,264.,true){
                        match self.world.start_embrace(self.world.selected,kind,&self.atlas,&self.rules){
                            Ok(())=>{self.page(Page::Play);self.pair_camera(kind);},Err(e)=>self.toast(e),
                        }
                        return
                    }
                }
            }
            if birthday && button(ui,"送上生日祝福",264.,true){
                let answer=self.world.celebrate(&self.atlas,&self.rules);
                if let Ok(msg)=&answer{self.page(Page::Play);self.audio.say(&self.lib,&self.world,"kaw_018",msg);}
                self.show(answer);return
            }
            if !self.chat_reply.is_empty(){ui.label(Text::new(&self.chat_reply).color(ACCENT));}
            ui.horizontal(|ui|{
                let field=ui.add(egui::TextEdit::singleline(&mut self.chat_draft)
                    .desired_width(190.).char_limit(100).hint_text("输入一句话 · 离线对话"));
                let enter=field.lost_focus() && ui.input(|i|i.key_pressed(egui::Key::Enter));
                if ui.button("发送").clicked() || enter {self.send_chat();}
            });
            if personal{
            match self.world.check_hug(self.world.selected,&self.atlas,&self.rules){
                Ok(())=>{
                    ui.horizontal(|ui|{
                        if button(ui,"J  拥抱",128.,true){self.hug_input(true,Embrace::Front);}
                        if button(ui,"请她拥抱",128.,false){self.hug_input(true,Embrace::Invited);}
                    });
                    if self.page!=Page::Talk{return}
                },
                Err(reason)=>{
                    hint(ui,reason);
                    if button(ui,"呼唤她过来",264.,false){self.interact(Interact::Call);return}
                }
            }
            ui.horizontal(|ui|{
                let held=self.world.hands.is_some();
                if button(ui,if held{"松开手"}else{"牵手散步"},if held{264.}else{128.},false){self.hand_input(false);}
                if !held && button(ui,"让她牵手",128.,false){self.hand_input(true);}
            });
            if self.page!=Page::Talk{return}
            }
            for (a,b) in [
                (("问好",Interact::Greet),("聊天",Interact::Chat)),
                ((if following{"结束同行"}else{"一起走"},Interact::Follow),("送点心",Interact::Gift)),
                (("一起用餐",Interact::Meal),("坐下休息",Interact::Relax))]{
                ui.horizontal(|ui|{
                    for (label,action) in [a,b]{if button(ui,label,128.,action==Interact::Chat){self.interact(action);}}
                });
            }
            ui.horizontal_wrapped(|ui|{
                for (title,kind) in [("读书",Activity::Read),("写字",Activity::Write),("演奏",Activity::Piano),
                    ("托腮",Activity::ChinRest),("伏桌",Activity::DeskNap),("靠坐",Activity::DeskLean)]{
                    if ui.button(title).clicked(){
                        let result=self.world.desk_activity(kind,&self.atlas,&self.rules);
                        if result.is_ok(){self.page(Page::Play);}
                        self.show(result);
                    }
                }
            });
        }else{
            hint(ui,"靠近后可以交谈或邀请同行。");
            if button(ui,"呼唤她",264.,true){self.interact(Interact::Call)}
            if button(ui,"前往她的区域",264.,false){self.visit(self.world.npc().unwrap().who.area);}
        }
        if button(ui,"告别",264.,false){self.interact(Interact::Goodbye)}
    }
    fn sleep(&mut self,ui:&mut Ui){
        hint(ui,format!("现在是第 {} 天  {}",self.world.day(),self.world.clock()));
        if let Some(i)=self.world.sleep_partner{
            caption(ui,format!("和{}一起睡觉",self.world.residents[i].who.name));
            if button(ui,&format!("一起睡到早上 {:02}:00",self.rules.wake_hour),376.,true){
                self.begin_rest(self.world.until_morning(&self.rules));
            }else if button(ui,"一起小睡一小时",376.,false){self.begin_rest(60.);}
            return
        }
        if button(ui,&format!("一觉睡到早上 {:02}:00",self.rules.wake_hour),376.,true){
            self.begin_rest(self.world.until_morning(&self.rules));return
        }
        if button(ui,"小睡一小时",376.,false){
            self.begin_rest(60.);return
        }
        if button(ui,"休息整整一天  ·  24 小时",376.,false){self.begin_rest(rgsn3::family::DAY);return}
        if button(ui,"躺下休息",376.,false){self.page(Page::Play);return}
        if self.world.resident_bed_nearby(&self.atlas,&self.rules) && button(ui,"Shift + X   让她在旁边睡觉",376.,false){
            self.bed_input(true);return
        }
        if let Some(n) = self.world.npc().filter(|n|n.who.can_date_player(&self.world.player)) {
            caption(ui,format!("邀请{}一起休息",n.who.name));
            let mut reason=None;
            ui.horizontal_wrapped(|ui|{
                for (label,kind) in [("枕臂休息",Embrace::ArmRest),("侧身相拥",Embrace::SideRest),("俯身相伴",Embrace::BedFront),("请她靠近",Embrace::BedReply)] {
                    let ready=self.world.rest_seat(self.world.selected,kind,&self.atlas,&self.rules);
                    let response=ui.add_enabled(ready.is_ok(),Button::new(label).min_size(vec2(184.,35.)));
                    if let Err(message)=ready {
                        reason=Some(message.clone());
                        response.on_disabled_hover_text(message);
                    } else if response.clicked() {self.hug_input(true,kind);return;}
                }
            });
            if let Some(message)=reason {hint(ui,message);}
        }
    }
    fn settings(&mut self,ui:&mut Ui){
        let o=&mut self.options;
        ui.spacing_mut().slider_width=198.;
        caption(ui,"视角与画质");
        ui.add(egui::Slider::new(&mut o.fov,30.0..=85.).text("视野").suffix("°"));
        ui.add(egui::Slider::new(&mut o.sensitivity,0.2..=3.0).text("鼠标灵敏度"));
        ui.add(egui::Slider::new(&mut o.wheel_notches,8..=120).text("滚轮每圈刻度"));
        hint(ui,format!("互动调速：最低到最高需 5 圈，共 {} 格。按鼠标实际刻度校准。",u32::from(o.wheel_notches)*5));
        #[cfg(feature="native")]
        ui.add(egui::Slider::new(&mut o.scale,0.5..=1.5).step_by(0.1).text("渲染倍率"));
        #[cfg(not(feature="native"))]
        ui.horizontal(|ui|{
            ui.label("光影质量");
            for (quality,label) in [(0.5,"流畅"),(1.,"均衡"),(1.5,"精致")]{
                ui.selectable_value(&mut o.scale,quality,label);
            }
        });
        ui.horizontal(|ui|{
            ui.checkbox(&mut o.clip,"镜头避障");
            ui.checkbox(&mut o.particles,"粒子与光晕");
            ui.checkbox(&mut o.markers,"角色标记");
            ui.checkbox(&mut self.action_panel,"操作面板 F1");
        });
        ui.separator();
        caption(ui,"声音");
        if !self.audio.enabled(){hint(ui,"未开启音频输出，仍可显示字幕。")}
        ui.add(egui::Slider::new(&mut o.env_volume,0.0..=1.).text("环境音"));
        ui.add(egui::Slider::new(&mut o.fx_volume,0.0..=1.).text("动作音效"));
        ui.add(egui::Slider::new(&mut o.voice_volume,0.0..=1.).text("角色语音"));
        ui.horizontal(|ui|{
            ui.checkbox(&mut o.subtitles,"对话字幕");
            ui.checkbox(&mut o.pause_on_blur,"失焦时暂停");
            ui.checkbox(&mut o.auto_save,"自动存档");
        });
        ui.separator();
        ui.horizontal(|ui|{
            if ui.button("恢复默认设置").clicked(){self.options=Settings::default()}
            if ui.button("重载 rules.json").clicked(){
                let res=Rules::load(Path::new(RULES)).map(|r|{
                    self.world.social.next_turn=self.world.minutes+r.social.interval_minutes;
                    self.world.social.invite=None;
                    self.rules=r;"已更新模拟规则".into()});
                self.show(res);
            }
            if ui.button("操作指南").clicked(){self.page(Page::Help)}
        });
    }
    fn map(&mut self,ui:&mut Ui){
        let current=self.world.player.area;
        ui.horizontal(|ui|{
            ui.label(format!("当前位置    {}",self.place(current)));
            ui.with_layout(Layout::right_to_left(Align::Center),|ui|{
                ui.add(egui::TextEdit::singleline(&mut self.search).hint_text("搜索地点或编号").desired_width(190.));
            });
        });
        let filter=self.search.to_lowercase();
        let mut points:Vec<_>=self.atlas.maps.keys().copied().filter(|id|
            filter.is_empty() || format!("{id:02} {} {}",self.place(*id),self.lib.maps[id].mesh).to_lowercase().contains(&filter)).collect();
        let exits:Vec<_>=self.atlas.maps[&current].anchors.iter().filter_map(|a|if let Kind::Door(k)=a.kind{Some(k)}else{None}).collect();
        points.sort_by_key(|id|(*id!=current,!exits.contains(id)));
        let mut to=None;
        ui.add_space(5.);
        for row in points.chunks(4){
            ui.horizontal(|ui|{
                for &id in row{
                    let (r,res)=ui.allocate_exact_size(vec2(179.,61.),egui::Sense::click());
                    if !ui.is_rect_visible(r){continue}
                    let chosen=id==current;
                    let c=if chosen{C::from_rgb(33,89,89)}else if res.hovered(){C::from_rgb(60,86,100)}else{C::from_rgb(41,55,71)};
                    let p=ui.painter();
                    p.rect_filled(r,8,c);
                    if chosen || res.hovered(){p.rect_stroke(r,8,Stroke::new(1_f32,ACCENT),StrokeKind::Inside);}
                    if let Some(t)=self.icons.get(&id){
                        p.image(t.id(),Rect::from_min_size(r.min+vec2(4.,4.),vec2(53.,53.)),Rect::from_min_max(pos2(0.,0.),pos2(1.,1.)),C::WHITE);
                    }
                    p.text(r.min+vec2(63.,9.),Align2::LEFT_TOP,self.place(id),FontId::proportional(15.),WHITE);
                    let who=self.world.residents.iter().filter(|n|n.who.area==id).map(|n|n.who.name.as_str()).collect::<Vec<_>>();
                    let info=if !who.is_empty(){who.join(" · ").chars().take(6).collect::<String>()}
                        else if chosen{"当前位置".into()}else if exits.contains(&id){"相邻区域".into()}
                        else if self.lib.maps[&id].indoors{"室内".into()}else{"室外".into()};
                    p.text(r.min+vec2(63.,35.),Align2::LEFT_TOP,format!("{id:02}    {info}"),FontId::proportional(12.),if !who.is_empty(){PEACH}else{SOFT});
                    if res.on_hover_text(&self.lib.maps[&id].mesh).clicked(){to=Some(id)}
                }
            });
        }
        if let Some(id)=to{self.visit(id)}
    }
    fn refresh_slots(&mut self){
        if !self.slot_labels.is_empty(){return}
        for i in 0..=6{
            let path=store::path(i);
            self.slot_labels.push(match store::world(i,&self.lib,&self.atlas){
                Ok(w)=>(format!("{} · 第 {} 天 {} · {} 人",w.name,w.day(),w.clock(),w.residents.len()),true),
                Err(e) if path.is_file()=>(format!("不可用：{e}"),false),
                _=>("空位".into(),false),
            });
        }
    }
    fn new_button(&mut self,ui:&mut Ui){
        let ask=self.live || store::path(0).exists();
        let confirm=self.confirm==Some(100);
        if ui.button(if confirm{"确认新建 · 将切换自动档"}else{"新建世界"}).clicked(){
            if !ask || confirm{self.set_world(World::new(&self.lib,&self.atlas))}else{self.confirm=Some(100)}
        }
    }
    fn start(&mut self,ui:&mut Ui,ctx:&Context){
        self.refresh_slots();
        caption(ui,"上次的自动记录");
        ui.label(&self.slot_labels[0].0);
        ui.add_space(12.);
        if ui.add_enabled(self.slot_labels[0].1,Button::new("继续游戏").min_size(vec2(416.,40.))).clicked(){self.load_slot(0);return}
        #[cfg(not(feature="native"))]
        if !self.slot_labels[0].1 {
            if let Some(path)=store::desktop_slot(0){
                if button(ui,"从生活版自动档继续   /   另存副本",416.,true){
                    self.set_world(store::world_file(&path,&self.lib,&self.atlas));return
                }
            }
        }
        if button(ui,"选择存档  /  恢复备份  /  导入旧世界     F6",416.,false){self.page(Page::Files);return}
        ui.horizontal(|ui|{self.new_button(ui);if ui.button("退出").clicked(){ctx.send_viewport_cmd(egui::ViewportCommand::Close);}});
        ui.separator();
        hint(ui,format!("{} 个区域  ·  {} 位角色  ·  {} 个服装包",self.atlas.maps.len(),self.lib.characters.len(),self.lib.outfits.len()));
        hint(ui,"未进入世界时不会写入进度。旧游戏目录只读。");
        ui.collapsing("资源目录与载入提示",|ui|{
            ui.label(self.lib.data.display().to_string());
            for line in &self.lib.warnings{hint(ui,line);}
        });
    }
    fn import_preview(&mut self,ui:&mut Ui){
        let Some(source)=self.lib.worlds.get(self.import_index) else{return};
        let before=self.migration;
        caption(ui,"时间来源 · 旧档有两组计时，字段含义尚未确认");
        ui.horizontal_wrapped(|ui|{
            ui.selectable_value(&mut self.migration.clock,None,"新世界 09:00");
            for (i,clock) in source.clocks.iter().enumerate(){
                if let Some(c)=clock{ui.selectable_value(&mut self.migration.clock,Some(i),format!("计时 {} · 第 {} 天 {:02}:{:02}",i+1,c.days+1,c.hour,c.minute));}
            }
        });
        ui.checkbox(&mut self.migration.profile,"按旧档推断住所、声线与生活偏好");
        ui.checkbox(&mut self.migration.relationships,"按旧档推断玩家关系与住户友好度");
        hint(ui,"关系三列暂按嫉妒 / 友好 / 好感映射，可关闭。住户间友好取双向均值。");
        if before!=self.migration{
            match World::import_with(&self.lib,&self.atlas,source,self.migration){
                Ok(w)=>self.pending_import=Some(w),
                Err(e)=>{self.pending_import=None;self.toast(e.to_string());return}
            }
        }
        ui.separator();
        if let Some(w)=&self.pending_import{
            ui.heading(&w.name);
            for note in &w.import_notes{ui.label(note);}
            ui.separator();
            hint(ui,"只读导入。进入后将使用 Rust 的自动存档槽。请先另存重要进度。");
        }
        if ui.button("确认进入").clicked(){if let Some(w)=self.pending_import.take(){self.page(Page::Files);self.set_world(Ok(w));}}
    }
    fn files(&mut self,ui:&mut Ui){
        self.refresh_slots();
        ui.horizontal(|ui|{
            if self.live{field(ui,"世界",&mut self.world.name);field(ui,"玩家",&mut self.world.player.name);}
            self.new_button(ui);
        });
        if self.page!=Page::Files{return}
        ui.separator();
        #[cfg(not(feature="native"))]
        {
            ui.collapsing("从生活版导入  ·  只读，不覆盖原存档",|ui|{
                let mut found=false;
                for slot in 0..=6{
                    if let Some(path)=store::desktop_slot(slot){
                        found=true;
                        let name=if slot==0{"自动档".to_owned()}else{format!("手动档 {slot:02}")};
                        ui.horizontal(|ui|{
                            if ui.button(format!("载入副本    {name}")).clicked(){
                                self.set_world(store::world_file(&path,&self.lib,&self.atlas));
                            }
                            hint(ui,path.display().to_string());
                        });
                    }
                }
                if !found{hint(ui,"未找到生活版存档。可在下方导入原有世界。");}
            });
            if self.page!=Page::Files{return}
        }
        caption(ui,format!("本地存档   /   {}",store::DIR));
        for slot in 0..=6{
            if self.slot_labels.is_empty() || self.page!=Page::Files{return}
            let path=store::path(slot);
            let title=if slot==0{"自动".into()}else{format!("{slot:02}")};
            let (label,exists)=self.slot_labels[slot].clone();
            ui.horizontal(|ui|{
                ui.label(Text::new(title).color(if slot==self.options.slot{ACCENT}else{SOFT}));
                ui.label(label);
                ui.with_layout(Layout::right_to_left(Align::Center),|ui|{
                    if ui.add_enabled(exists,Button::new("读取")).clicked(){self.load_slot(slot);}
                    if self.live && slot!=0 && ui.button(if self.confirm==Some(slot){"确认覆盖"}else{"保存"}).clicked(){
                        if !path.exists() || self.confirm==Some(slot){self.save_slot(slot);self.confirm=None}
                        else{self.confirm=Some(slot);}
                    }
                    for (ext,text) in [("bak","备份"),("bak2","上代")]{
                        if path.with_extension(ext).is_file() && ui.button(text).clicked(){
                            self.set_world(store::world_file(&path.with_extension(ext),&self.lib,&self.atlas));
                        }
                    }
                });
            });
        }
        ui.separator();
        caption(ui,"导入原有世界   /   只读");
        for i in 0..self.lib.worlds.len(){
            let w=&self.lib.worlds[i];
            let title=format!("{}    {}    {} 位住户    {}",w.slot,w.name,w.roster.len(),w.date);
            if button(ui,&title,ui.available_width()-5.,false){
                self.import_index=i;
                self.migration=Default::default();
                match World::import_with(&self.lib,&self.atlas,w,self.migration){
                    Ok(world)=>{self.pending_import=Some(world);self.page(Page::Import);}
                    Err(e)=>self.toast(e.to_string()),
                }
                return
            }
        }
    }

    fn people(&mut self,ui:&mut Ui){
        ui.horizontal(|ui|{
            ui.selectable_value(&mut self.family_tab,false,"住户资料");
            ui.selectable_value(&mut self.family_tab,true,"亲属列表");
            ui.separator();
            hint(ui,format!("住户名额   {} / {MAX_RESIDENTS}（含待出生）",self.world.places_used()));
        });
        ui.separator();
        if self.family_tab{self.family_panel(ui);return}
        ui.horizontal(|ui|{
            if let Some(id)=resident_picker(ui,"新住户",&self.lib,&self.model){self.model.clone_from(id);}
            if ui.button("新建并编辑").clicked(){
                self.previous_selection=self.world.selected;
                match self.world.add(&self.lib,&self.atlas,&self.model){
                    Ok(_)=>{self.page(Page::Studio);self.new_resident=true;self.tab=0;}
                    Err(e)=>self.toast(e.to_string()),
                }
            }
            if ui.button("添加到这里").clicked(){
                if let Err(e)=self.world.add(&self.lib,&self.atlas,&self.model){self.toast(e.to_string());}
            }
        });
        if self.page!=Page::People{return}
        if !self.cards.is_empty(){
            ui.horizontal(|ui|{
                use rgsn3::profile::Card;
                egui::ComboBox::from_label("角色卡").selected_text(self.cards.iter().find(|c|c.0==self.card_slot)
                    .map_or("请选择",|c|c.1.as_str())).show_ui(ui,|ui|{
                    for (slot,label) in &self.cards{ui.selectable_value(&mut self.card_slot,*slot,label);}
                });
                if ui.button("用卡片新建住户").clicked(){
                    self.previous_selection=self.world.selected;
                    let answer=store::load::<Card>(&Card::path(self.card_slot)).and_then(|c|c.spawn(&mut self.world,&self.atlas,&self.lib));
                    match answer{Ok(_)=>{self.page(Page::Studio);self.new_resident=true;self.tab=0;},Err(e)=>self.toast(e.to_string())}
                }
            });
        }
        if self.page!=Page::People{return}
        ui.separator();
        ui.horizontal(|ui|{
            if ui.button("邀请附近住户结伴").clicked(){let result=self.world.group_walk(&self.atlas,&self.rules);self.show(result);}
            if ui.button("结束全体同行").clicked(){self.world.dismiss();}
            if ui.button("招呼大家用餐").clicked(){
                let result=self.world.group_meal(&self.atlas,&self.rules);
                if result.is_ok(){self.page(Page::Play);}
                self.show(result);
            }
        });
        for note in &self.world.social.calendar.reminders{caption(ui,note);}
        ui.horizontal_top(|ui|{
            ui.vertical(|ui|{
                ui.set_width(192.);
                for (i,n) in self.world.residents.iter().enumerate(){
                    if ui.selectable_label(i==self.world.selected,format!("{:02}   {}",i+1,n.who.name)).clicked(){
                        self.world.selected=i;self.confirm=None;
                    }
                }
            });
            ui.separator();
            ui.vertical(|ui|{
                ui.set_width(460.);
                let Some(n)=self.world.npc()else{hint(ui,"这里还没有住户。");return};
                let area=n.who.area;
                let stage=n.intimacy_stage(&self.rules);
                let stage_color=match stage{
                    rgsn3::intimacy::IntimacyStage::Blue=>SOFT,
                    rgsn3::intimacy::IntimacyStage::Green=>ACCENT,
                    rgsn3::intimacy::IntimacyStage::Red=>C::from_rgb(255,161,181),
                };
                let personal=n.who.can_date_player(&self.world.player);
                let infant=n.who.infant();
                let minor=n.who.is_minor();
                let family=&n.who.family;
                ui.heading(format!("{} · {} 岁 · {}",n.who.name,family.age,family.stage()));
                if let Some(b)=&family.birth{
                    hint(ui,format!("母亲：{}　 父亲：{}",b.mother_name(&self.world),b.father_name(&self.world)));
                }else{hint(ui,"原生代");}
                family_panel::pregnancy_status(ui,&n.who,self.world.minutes);
                if personal{ui.label(Text::new(format!("{} · {}",n.relationship(&self.rules),stage.label())).color(stage_color));}
                hint(ui,format!("{}  ·  {}  ·  {}",n.temper.label(),self.place(area),n.label()));
                let limit=self.rules.max_stat;
                egui::Grid::new("stats").min_col_width(44.).show(ui,|ui|{
                    for (label,v,max,col) in [("友好",n.friendship,limit,ACCENT),("好感",n.affection,limit,PEACH),
                         ("嫉妒",n.jealousy,limit,SOFT),("欲望",n.desire,self.rules.max_desire,stage_color),
                         ("耐力",n.who.stamina,100.,ACCENT),("饥饿",n.needs.hunger,100.,SOFT),
                         ("疲劳",n.needs.fatigue,100.,SOFT),("清洁度",100.-n.needs.hygiene,100.,ACCENT),("如厕需求",n.needs.bladder,100.,SOFT)]{
                        if !personal && matches!(label,"好感"|"嫉妒"|"欲望") || infant && label!="饥饿"{continue}
                        ui.label(label);
                        ui.add(egui::ProgressBar::new(v/max).desired_width(236.).desired_height(7.).fill(col));
                        hint(ui,format!("{v:.0} / {max:.0}"));
                        ui.end_row();
                    }
                });
                if let Some(origin)=&n.origin{
                    ui.collapsing("导入时的旧档数据",|ui|{
                        hint(ui,format!("住所候选 {:?} · 声线表 ID {:?} · 关系记录 {} 条",origin.home,origin.voice_id,origin.links.len()));
                        if let Some(raw)=origin.player(){hint(ui,format!("玩家关系原始三列：{} / {} / {}",raw[0],raw[1],raw[2]));}
                    });
                }
                ui.collapsing("住户关系与生活记录",|ui|{
                    let i=self.world.selected;
                    for bond in &self.world.social.bonds {
                        let other=if bond.a==i{bond.b}else if bond.b==i{bond.a}else{continue};
                        if let Some(friend)=self.world.residents.get(other){
                            hint(ui,format!("{} · 交流 {} 次 · 友好 {:.0}",friend.who.name,bond.meetings,bond.friendship));
                        }
                    }
                    if self.world.social.diary.is_empty(){hint(ui,"还没有生活记录。");}
                    ScrollArea::vertical().id_salt("diary").max_height(128.).show(ui,|ui|{
                        for entry in self.world.social.diary.iter().rev(){hint(ui,entry);}
                    });
                });
                if !n.memory.is_empty(){
                    ui.separator();
                    caption(ui,"最近的回忆");
                    for m in n.memory.iter().rev().take(3){hint(ui,m);}
                }
                ui.separator();
                ui.horizontal(|ui|{
                    if !minor && ui.button("编辑角色").clicked(){self.page(Page::Studio)}
                    if ui.button("查看亲属").clicked(){self.family_tab=true;}
                    if !infant && ui.button("呼唤").clicked(){self.interact(Interact::Call)}
                    if ui.button("去找她").clicked(){self.visit(area)}
                    let i=self.world.selected;
                    if ui.add_enabled(self.world.can_remove(i),Button::new(if self.confirm==Some(i){"确认移出"}else{"移出世界"}))
                        .on_disabled_hover_text("孕期或正在照料婴幼儿，不能移出世界").clicked(){
                        if self.confirm==Some(i){self.world.remove(i);self.confirm=None;}else{self.confirm=Some(i)}
                    }
                });
            });
        });
    }
    fn editor(&mut self,ctx:&Context){
        let h=ctx.screen_rect().height();
        area(ctx,"editor",Align2::RIGHT_CENTER,-22.,0.,|ui|{
            card(17,244).show(ui,|ui|{
                ui.set_width(PANEL);
                ui.horizontal(|ui|{
                    ui.heading("角色编辑");
                    ui.with_layout(Layout::right_to_left(Align::Center),|ui|{
                        if ui.button("完成").clicked(){self.finish_edit();}
                        if ui.button("取消").clicked(){self.revert();}
                    });
                });
                ui.add_space(3.);
                ui.horizontal(|ui|{
                    ui.spacing_mut().item_spacing.x=4.;
                    ui.spacing_mut().button_padding.x=9.;
                    for (i,t) in [(0,"角色"),(1,"外观"),(5,"身形"),(2,"衣橱"),(3,"配件"),(4,"卡片")]{
                        if ui.selectable_label(self.tab==i,t).clicked(){
                            self.tab=i;
                            if i!=5{self.stage.preview_body=false;}
                        }
                    }
                });
                ui.separator();
                if self.page!=Page::Studio{return}
                if self.tab==4{
                    use rgsn3::profile::Card;
                    caption(ui,format!("跨世界角色卡 · {}/cards",store::DIR));
                    hint(ui,"保留外观、个性、语音、八套搭配和时段换装。不会复制关系或世界进度。读取后可取消编辑。");
                    ui.add(egui::Slider::new(&mut self.card_slot,1..=32).text("卡位"));

                    if let Some((_,label))=self.cards.iter().find(|c|c.0==self.card_slot){ui.label(label);}
                    ui.collapsing("浏览已存角色卡",|ui|{
                        ScrollArea::vertical().id_salt("cards").max_height(128.).show(ui,|ui|{
                            for (slot,label) in &self.cards{ui.selectable_value(&mut self.card_slot,*slot,label);}
                        });
                    });
                    let path=Card::path(self.card_slot);
                    let occupied=path.is_file();
                    let confirmed=self.confirm==Some(self.card_slot+200);
                    if !self.testing && ui.button(if !occupied{"写入当前角色"}else if confirmed{"确认覆盖卡片"}else{"覆盖卡片…"}).clicked(){
                        if !occupied || confirmed{
                            if let Some(n)=self.world.npc(){
                                let result=Card::write(n,self.card_slot);self.cards=Card::list();self.show(result.map(|_|"已保存角色卡".into()));
                            }
                            self.confirm=None;
                        }else{self.confirm=Some(self.card_slot+200);}
                    }
                    if ui.add_enabled(occupied,Button::new("套用到当前住户")).clicked(){
                        let result=store::load::<Card>(&path).and_then(|card|{
                            let n=self.world.npc_mut().ok_or_else(||error("没有当前住户"))?;
                            card.apply(n,&self.lib)
                        });
                        self.show(result.map(|_|"已载入，点击完成保留更改".into()));
                    }
                    return
                }
                let Some(n)=self.world.residents.get_mut(self.world.selected)else{return};
                ui.horizontal(|ui|{
                    if ui.add_enabled(self.history.can_undo(),Button::new("撤销")).clicked(){self.history.undo(n);}
                    if ui.add_enabled(self.history.can_redo(),Button::new("重做")).clicked(){self.history.redo(n);}
                    if self.tab==5{
                        if ui.button("还原身形").clicked(){
                            n.look.height=1.;n.look.width=1.;n.look.head_scale=1.;n.look.body=Default::default();
                        }
                    }else if ui.button("还原面部").clicked(){
                        n.look.features=Default::default();n.look.face_width=1.;n.look.lip_width=1.;n.look.eye_spacing=1.;n.look.brow_height=0.;
                    }
                });
                let mut choose=None;let mut remember=false;
                let mut garments=GarmentControls::default();let mut wardrobe_changed=false;let mut new_package=false;
                let schedule_ready=if self.tab==2{std::array::from_fn(|i|n.outfit_at(i,&self.lib).is_ok())}else{[false;8]};
                let schedule_names=n.outfits.clone();
                let active_before=n.current_outfit();
                let scope=n.who.content_scope();
                let detail=scope.can_pair_with(&self.world.player);
                let look=&mut n.look;
                ScrollArea::vertical().id_salt(("edit-options",self.tab)).max_height((h-334.).max(140.)).auto_shrink([false,false]).show(ui,|ui|{
                    match self.tab{
                        0=>{
                            caption(ui,"个人资料");
                            family_panel::pregnancy_status(ui,&n.who,self.world.minutes);
                            let original=self.lib.resident_name(&look.model);
                            ui.horizontal(|ui|{
                                ui.label("名字");
                                ui.add(egui::TextEdit::singleline(&mut n.who.name).desired_width(166.).char_limit(32));
                                if ui.small_button("使用原名").clicked(){original.clone_into(&mut n.who.name);}
                            });
                            if let Some(id)=resident_picker(ui,"模型",&self.lib,&look.model){
                                if n.who.name==original || n.who.name==look.model || n.who.name.trim().is_empty(){
                                    self.lib.resident_name(id).clone_into(&mut n.who.name);
                                }
                                look.model.clone_from(id);
                            }
                            ui.horizontal(|ui|{
                                ui.label("性格");
                                for t in Temper::values(){ui.selectable_value(&mut n.temper,t,t.label());}
                            });
                            ui.add(egui::Slider::new(&mut n.voice,0..=self.audio.voices.len().saturating_sub(1) as u8).text("声线"));
                            egui::ComboBox::from_label("居住地").selected_text(self.lib.maps.get(&n.home).map_or("未设置",|m|&m.title)).show_ui(ui,|ui|{
                                for id in self.atlas.maps.keys(){ui.selectable_value(&mut n.home,*id,&self.lib.maps[id].title);}
                            });
                            ui.separator();
                            caption(ui,"生活偏好");
                            field(ui,"称呼",&mut n.habits.address);
                            ui.horizontal(|ui|{
                                let mut enabled=rgsn3::events::valid_date(n.habits.birthday);
                                if ui.checkbox(&mut enabled,"生日").changed(){n.habits.birthday=if enabled{[6,1]}else{[0,0]};}
                                if enabled{
                                    let [m,d]=&mut n.habits.birthday;
                                    ui.add(egui::DragValue::new(m).range(1..=12).suffix("月"));
                                    let days=rgsn3::events::MONTHS[*m as usize-1];*d=(*d).min(days);
                                    ui.add(egui::DragValue::new(d).range(1..=days).suffix("日"));
                                }
                            });
                            let h=&mut n.habits;
                            ui.horizontal_wrapped(|ui|{
                                ui.checkbox(&mut h.tidy,"爱干净");ui.checkbox(&mut h.foodie,"爱吃");ui.checkbox(&mut h.nocturnal,"夜猫子");
                                ui.checkbox(&mut h.athletic,"运动型");ui.checkbox(&mut h.shy,"慢热");ui.checkbox(&mut h.sociable,"健谈");
                                ui.checkbox(&mut h.sleepy,"爱睡觉");ui.checkbox(&mut h.slow,"慢性子");ui.checkbox(&mut h.quiet,"寡言");
                                ui.checkbox(&mut h.jealous,"爱吃醋");ui.checkbox(&mut h.cook,"擅长烹饪");
                                ui.checkbox(&mut h.clumsy,"迷糊易绊倒");ui.checkbox(&mut h.avoid_men,"怕生回避");
                                if detail{
                                    ui.checkbox(&mut h.sensitive,"敏感");ui.checkbox(&mut h.anal_sensitivity,"后方敏感");
                                    ui.checkbox(&mut h.stimulating,"男方更易兴奋");
                                }
                            });
                            if detail{
                                ui.checkbox(&mut h.virgin,"首次阴道性交 · 开启一次性血迹效果")
                                    .on_hover_text("游戏设定，实际进入后自动取消勾选。其他路线不消耗这个状态。");
                            }
                        }
                        5 if scope.minor_only()=>hint(ui,"未成年住户使用独立的成长模型。"),
                        5=>body_editor(ui,look,&mut self.stage.preview_body),
                        1=>{
                            caption(ui,"面部");
                            let none=String::new();
                            combo(ui,"脸型模板",&mut look.head_model,std::iter::once(&none).chain(self.lib.characters.keys()));
                            ui.add(egui::Slider::new(&mut look.face_width,0.94..=1.06).text("脸宽"));
                            ui.add(egui::Slider::new(&mut look.eye_spacing,0.95..=1.05).text("眼距"));
                            ui.add(egui::Slider::new(&mut look.brow_height,-0.1..=0.1).text("眉高"));
                            ui.add(egui::Slider::new(&mut look.lip_width,0.88..=1.12).text("唇宽"));
                            let f=&mut look.features;
                            for (label,value) in [("下颌宽度",&mut f.jaw),("下巴长度",&mut f.chin),("面颊",&mut f.cheeks),
                                ("鼻尖高度",&mut f.nose),("眼部高度",&mut f.eye_height),("眼睛大小",&mut f.eye_size),
                                ("眼尾角度",&mut f.tilt),("嘴部高度",&mut f.mouth_height)]{
                                ui.add(egui::Slider::new(value,-1.0..=1.0).text(label));
                            }
                            tint(ui,"肤色",&mut look.skin);
                            caption(ui,"发型");
                            for ((name,file),val) in [("前发","hairF.xx"),("后发","hairB.xx"),("侧发","hairS.xx")].into_iter().zip(&mut look.hair_parts){
                                let none=String::new();
                                combo(ui,name,val,std::iter::once(&none).chain(self.lib.characters.iter().filter(|(_,c)|c.archive.has(file)).map(|(k,_)|k)));
                            }
                            ui.separator();
                            tint(ui,"发色",&mut look.hair);
                            tint(ui,"瞳色",&mut look.eyes);
                        }
                        2=>{
                            caption(ui,"常用搭配");
                            ui.horizontal(|ui|{
                                for (i,s) in n.outfits.iter_mut().enumerate(){
                                    if ui.selectable_label(self.set==i,(i+1).to_string()).on_hover_text(&*s).clicked(){
                                        self.set=i;
                                        choose=Some(i);
                                    }
                                }
                            });
                            let previous=look.outfit.clone();
                            combo(ui,"套装",&mut look.outfit,self.lib.outfits.iter().filter(|(_,a)|has_outerwear(a)).map(|(k,_)|k));
                            if previous!=look.outfit {
                                look.extras.clear();look.removed_parts.clear();look.show_jacket=true;look.inner_layer=false;look.accessories=true;
                                new_package=true;
                            }
                            if !scope.minor_only(){
                                if look.has_inner(&self.lib) {
                                    wardrobe_changed|=ui.checkbox(&mut look.inner_layer,"切换到套装内搭").changed();
                                } else { hint(ui,"可在部件页配齐内层 1 和 2，再切换到内搭"); }
                                if look.has_jacket(&self.lib){wardrobe_changed|=ui.checkbox(&mut look.show_jacket,"显示袖部或外层").changed();}
                                garments=garment_controls(ui,look,&self.lib);
                            }
                            if ui.button(format!("将套装记在第 {} 格",self.set+1)).clicked(){remember=true;}
                            ui.separator();
                            ui.add(egui::Slider::new(&mut look.drape,0.0..=1.5).text("衣摆惯性"));
                            hint(ui,"用走路或跑步预览。设为 0 关闭摆动。");
                            tint(ui,"上装",&mut look.top);
                            tint(ui,"下装",&mut look.bottom);
                            ui.separator();
                            caption(ui,"时段换装（默认停用）");
                            let schedule=&mut n.habits.schedule;
                            for (period,value) in [
                                (rgsn3::schedule::TimePeriod::Morning,&mut schedule.morning),
                                (rgsn3::schedule::TimePeriod::Day,&mut schedule.day),
                                (rgsn3::schedule::TimePeriod::Night,&mut schedule.night),
                            ]{
                                let current=*value;
                                let selected=match current{
                                    None=>"停用".into(),
                                    Some(slot) if !(1..=8).contains(&slot)=>format!("第 {slot} 格（无效）"),
                                    Some(slot) if !schedule_ready[slot as usize-1]=>format!("第 {slot} 格（不可用）"),
                                    Some(slot)=>format!("第 {slot} 格"),
                                };
                                egui::ComboBox::from_label(period.label()).width(115.).selected_text(selected).show_ui(ui,|ui|{
                                    ui.selectable_value(value,None,"停用");
                                    for i in 0..8{
                                        if schedule_ready[i]{
                                            ui.selectable_value(value,Some(i as u8+1),format!("第 {} 格 · {}",i+1,schedule_names[i]));
                                        }
                                    }
                                });
                            }
                            hint(ui,"只列出可用搭配；离开设施或互动后自动换装。");
                        }
                        _=>{
                            wardrobe_changed|=ui.checkbox(&mut look.accessories,"显示饰品").changed();
                            if !scope.minor_only(){garments=garment_controls(ui,look,&self.lib);}
                            caption(ui,"单独替换");
                            for &(slot,title) in rgsn3::profile::PARTS{
                                let suffix=format!("_{slot:04}.xx");
                                let available=self.lib.outfits.iter().filter(|(_,a)|a.entries.iter().any(|(f,e)|f.ends_with(&suffix) && e.size>0)).map(|(k,_)|k).collect::<Vec<_>>();
                                if available.is_empty(){continue}
                                let empty=String::new();
                                let mut val=look.extras.get(&slot).cloned().unwrap_or_default();
                                combo(ui,title,&mut val,std::iter::once(&empty).chain(available));
                                if look.extras.get(&slot).map_or("",String::as_str)!=val{
                                    if val.is_empty(){look.extras.remove(&slot);}else{look.extras.insert(slot,val);}
                                    look.removed_parts.remove(&slot);
                                    if look.piece(&self.lib,slot).is_some(){garments.part=Some((slot,false));}
                                    wardrobe_changed=true;
                                }
                            }
                            if ui.button("使用套装默认部件").clicked(){
                                look.extras.clear();look.removed_parts.clear();look.show_jacket=true;look.inner_layer=false;look.accessories=true;wardrobe_changed=true;
                            }
                            if look.inner_layer && !look.has_inner(&self.lib){look.inner_layer=false;}
                        }
                    }
                });
                if new_package{n.active_outfit=None;}
                else if wardrobe_changed || garments.part.is_some() || garments.all{n.active_outfit=active_before;}
                if let Err(e)=garments.apply(n,&self.lib){self.notice=(e.to_string(),3.);}
                if wardrobe_changed{n.persist_outfit();}
                if remember{n.store_outfit(self.set);}
                if let Some(i)=choose{
                    if let Err(e)=n.wear_outfit(i,&self.lib){self.notice=(e.to_string(),3.);}
                }
                ui.separator();
                ui.horizontal_wrapped(|ui|{
                    for (i,s) in [(1,"站立"),(2,"走路"),(3,"跑步"),(6,"坐姿"),(360,"阅读"),(359,"写字"),(363,"钢琴"),(401,"祈愿"),(431,"用餐"),(4,"游泳")]{
                        ui.selectable_value(&mut self.clip,i,s);
                    }
                });
                hint(ui,"拖动旋转    滚轮缩放    V 面部    C 全身");
            });
        });
    }
}
#[derive(Default)]
struct GarmentControls{
    part:Option<(u16,bool)>,
    all:bool,
    #[cfg(test)]
    buttons:[Option<Rect>;rgsn3::profile::PARTS.len()+1],
}
impl GarmentControls{
    fn apply(self,n:&mut rgsn3::world::Npc,lib:&Library)->rgsn3::Result<()>{
        if let Some((slot,removed))=self.part{n.set_part_removed(slot,removed,lib)?;}
        if self.all{
            for &(slot,_) in rgsn3::profile::PARTS{
                if n.look.piece(lib,slot).is_some(){n.set_part_removed(slot,false,lib)?;}
            }
        }
        Ok(())
    }
}
fn garment_controls(ui:&mut Ui,look:&rgsn3::world::Appearance,lib:&Library)->GarmentControls{
    let mut controls=GarmentControls::default();
    ui.separator();
    caption(ui,"当前部件 · 可单独穿脱");
    let mut hidden=false;
    for &(slot,title) in rgsn3::profile::PARTS{
        let Some((_,name))=look.piece(lib,slot)else{continue};
        let visible=look.shows(slot);hidden|=!visible;
        ui.push_id(("garment",slot),|ui|{
            ui.horizontal(|ui|{
                let button=ui.small_button(if visible{"脱下"}else{"穿回"});
                #[cfg(test)]
                {controls.buttons[rgsn3::profile::PARTS.iter().position(|&(id,_)|id==slot).unwrap()]=Some(button.rect);}
                if button.clicked(){controls.part=Some((slot,visible));}
                ui.label(title).on_hover_text(name);
                ui.label(egui::RichText::new(name).small().weak());
            });
        });
    }
    let all=ui.add_enabled(hidden,Button::new("穿回全部部件"));
    #[cfg(test)]
    {controls.buttons[rgsn3::profile::PARTS.len()]=Some(all.rect);}
    controls.all=all.clicked();
    controls
}

#[cfg(test)]
mod clothing_tests{
    use super::*;
    use rgsn3::{library::Character,pp::{Archive,Entry},profile::PARTS,world::{Npc,Person}};

    fn fixture()->(Library,Npc){
        let archive=Archive{path:Default::default(),entries:[201,203,302,401,402].into_iter().map(|slot|{
            let name=format!("a_{slot:04}.xx");
            (name.clone(),Entry{name,size:1,offset:0})
        }).collect()};
        let mut lib=Library::default();
        lib.outfits.insert("base".into(),archive);
        lib.characters.insert("demo".into(),Character::new(
            Archive{path:Default::default(),entries:Default::default()},vec!["base".into()],
        ));
        let n=Npc::new(&lib,"demo",Person::new("Test".into(),4,glam::Vec3::ZERO,0.),0).unwrap();
        (lib,n)
    }
    fn frame(ctx:&Context,n:&mut Npc,lib:&Library,events:Vec<egui::Event>)->[Option<Rect>;PARTS.len()+1]{
        let mut controls=GarmentControls::default();
        let _=ctx.run(egui::RawInput{screen_rect:Some(Rect::from_min_size(pos2(0.,0.),vec2(600.,700.))),events,..Default::default()},|ctx|{
            egui::CentralPanel::default().show(ctx,|ui|{controls=garment_controls(ui,&n.look,lib);});
        });
        let buttons=controls.buttons;
        controls.apply(n,lib).unwrap();
        buttons
    }
    fn click(ctx:&Context,n:&mut Npc,lib:&Library,rect:Rect){
        let pos=rect.center();
        for pressed in [true,false]{
            frame(ctx,n,lib,vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton{pos,button:egui::PointerButton::Primary,pressed,modifiers:egui::Modifiers::default()},
            ]);
        }
    }
    #[test]
    fn clothing_controls_remove_restore_and_restore_all(){
        let (lib,mut n)=fixture();let ctx=Context::default();
        let top=PARTS.iter().position(|&(slot,_)|slot==201).unwrap();
        frame(&ctx,&mut n,&lib,vec![]);
        let buttons=frame(&ctx,&mut n,&lib,vec![]);
        click(&ctx,&mut n,&lib,buttons[top].unwrap());
        assert!(!n.look.shows(201));assert!(n.look.shows(203));
        assert!(n.styles[0].as_ref().unwrap().removed_parts.contains(&201));
        let buttons=frame(&ctx,&mut n,&lib,vec![]);
        click(&ctx,&mut n,&lib,buttons[top].unwrap());
        assert!(n.look.shows(201));assert!(n.look.shows(203));

        n.look.accessories=false;n.persist_outfit();
        let glasses=PARTS.iter().position(|&(slot,_)|slot==402).unwrap();
        let buttons=frame(&ctx,&mut n,&lib,vec![]);
        click(&ctx,&mut n,&lib,buttons[glasses].unwrap());
        assert!(n.look.shows(402));assert!(!n.look.shows(401));
        n.set_part_removed(302,true,&lib).unwrap();
        let buttons=frame(&ctx,&mut n,&lib,vec![]);
        click(&ctx,&mut n,&lib,buttons[PARTS.len()].unwrap());
        for slot in [201,203,302,401,402]{assert!(n.look.shows(slot));}
        assert!(n.look.removed_parts.is_empty());
    }
}
fn resident_picker<'a>(ui:&mut Ui,label:&str,lib:&'a Library,model:&str)->Option<&'a String>{
    egui::ComboBox::from_label(label).width(173.).selected_text(model).show_ui(ui,|ui|{
        let mut selected=None;
        for id in lib.characters.keys(){
            let name=lib.resident_name(id);
            let text=if name==id{id.clone()}else{format!("{id} · {name}")};
            if ui.selectable_label(model==id,text).clicked(){selected=Some(id);}
        }
        selected
    }).inner.flatten()
}
fn combo<'a>(ui:&mut Ui,label:&str,val:&mut String,items:impl IntoIterator<Item=&'a String>){
    egui::ComboBox::from_label(label).width(173.).selected_text(if val.is_empty(){"默认"}else{val.as_str()}).show_ui(ui,|ui|{
        for s in items{ui.selectable_value(val,s.clone(),if s.is_empty(){"默认"}else{s.as_str()});}
    });
}
fn body_editor(ui:&mut Ui,look:&mut Appearance,preview:&mut bool){
    use rgsn3::profile::Body;
    ui.spacing_mut().slider_width=154.;
    ui.spacing_mut().item_spacing.y=5.;
    ui.checkbox(preview,"临时隐藏衣物预览").on_hover_text("只在本页隐藏，不修改穿搭或创建地面衣物。");
    let b=&mut look.body;
    caption(ui,"局部比例");
    for (name,value,range) in [("胸部大小",&mut b.bust,Body::BUST),("腰部粗细",&mut b.waist,Body::WAIST),
        ("臀部大小",&mut b.hips,Body::HIPS)]{
        ui.add(egui::Slider::new(value,range).text(name).step_by(0.01).fixed_decimals(2).suffix("×"));
    }
    for (name,value,help) in [("乳房朝向·内外",&mut b.bust_spread,"向左内收，向右外展"),
        ("乳房朝向·上下",&mut b.bust_lift,"向左下倾，向右上扬")]{
        ui.add(egui::Slider::new(value,Body::BUST_ANGLE).text(name).step_by(1.).fixed_decimals(0).suffix("°"))
            .on_hover_text(help);
    }
    ui.separator();
    caption(ui,"身体细节");
    for row in [[("乳头色调",&mut b.nipple),("阴毛颜色",&mut b.pubic_tint)],
        [("阴唇颜色",&mut b.labia_tint),("外阴颜色",&mut b.vulva_tint)]]{
        ui.horizontal(|ui|{
            for (title,rgb) in row{
                let mut color=rgb.map(|v|(v*255.).round() as u8);
                if ui.color_edit_button_srgb(&mut color).changed(){*rgb=color.map(|v|v as f32/255.);}
                ui.label(title);ui.add_space(10.);
            }
        });
    }
    ui.add(egui::Slider::new(&mut b.areola,Body::AREOLA).step_by(0.01).fixed_decimals(2).suffix("×").text("乳晕大小"));
    ui.add(egui::Slider::new(&mut b.pubic_hair,0.0..=1.).step_by(0.01).fixed_decimals(2).text("阴毛浓密度"));
    ui.separator();
    caption(ui,"整体比例");
    ui.add(egui::Slider::new(&mut look.height,0.89..=1.12).text("身高"));
    ui.add(egui::Slider::new(&mut look.width,0.87..=1.15).text("体宽"));
    ui.add(egui::Slider::new(&mut look.head_scale,0.90..=1.10).text("头部大小"));
}
fn tint(ui:&mut Ui,label:&str,tint:&mut [f32;3]){
    ui.push_id(label,|ui|{
        ui.horizontal(|ui|{
            caption(ui,label);
            if ui.small_button("还原").clicked(){*tint=[1.;3];}
        });
        for (v,label) in tint.iter_mut().zip(["红","绿","蓝"]){
            ui.add(egui::Slider::new(v,0.0..=2.5).text(label));
        }
    });
}
/// The tip of the index finger is the actual garment hit. Paint as two
/// passes so the fingers have one continuous outline against any fabric.
pub(super) fn garment_palm(ctx:&Context,tip:egui::Pos2){
    ctx.set_cursor_icon(egui::CursorIcon::None);
    let p=ctx.layer_painter(LayerId::new(Order::Tooltip,"garment-palm".into()));
    let at=|x,y|tip+vec2(x,y);
    let ink=C::from_rgb(26,43,50);
    let ivory=C::from_rgb(255,249,232);
    let mint=C::from_rgb(96,228,190);
    for (pad,color) in [(1.7,ink),(0.,ivory)]{
        for (x,y) in [(0.,3.),(6.5,1.5),(13.,4.5),(19.,9.)]{
            p.line_segment([at(x,y),at(x,18.)],Stroke::new(5.1+2.*pad,color));
            p.circle_filled(at(x,y),2.55+pad,color);
        }
        p.line_segment([at(-8.,15.),at(1.,25.)],Stroke::new(6.+2.*pad,color));
        p.circle_filled(at(-8.,15.),3.+pad,color);
        p.rect_filled(Rect::from_min_max(at(-2.55,14.),at(21.55,32.)).expand(pad),7.,color);
    }
    p.rect_filled(Rect::from_min_max(at(0.,29.),at(19.,36.)),3.,ink);
    p.rect_filled(Rect::from_min_max(at(1.6,30.6),at(17.4,34.4)),2.,mint);
    p.circle_filled(at(22.,26.),8.5,ink);
    let line=Stroke::new(2.1_f32,mint);
    p.line_segment([at(22.,21.),at(22.,30.)],line);
    p.add(egui::Shape::line(vec![at(18.,26.),at(22.,30.),at(26.,26.)],line));
}

fn help(ui:&mut Ui){
    egui::Grid::new("help").min_col_width(194.).show(ui,|ui|{
        for (keys,t) in [
            ("W A S D   /   Shift   /   E","移动、慢走、冲刺"),
            ("拖动鼠标   /   方向键","转动视角"),
            ("滚轮   /   按住中键拖动","缩放、调整镜头高度"),
            ("空格   /   Home   /   M","第一人称、重置、跟拍住户"),
            ("C   /   O","跳跃 / 在附近椅子、沙发或床边落座"),
            ("X   /   T","面向空闲成年住户出拳 / 扇耳光；耐力耗尽时会瘫坐休息"),
            ("F3  →  亲属列表","父母、年龄、孕期、抱喂与家庭计划；点姓名查看详情"),
            ("V   /   B   /   N","面部、半身、全身"),
            ("F   /   鼠标左键","使用附近设施、起身或休息"),
            ("床边 8  /  Shift + X","自己躺下 / 让选中的住户上床睡觉；也可直接走上床垫"),
            ("牵手时 Ctrl + X","在同一张有两个空位的床上一起睡觉"),
            ("Z   /   Shift + Z","席地坐 / 邀请选中住户席地休息，坐下后正反向换姿"),
            ("双人动作中按 Z","交换主动方或坐姿，不需要先亲吻；J 退出"),
            ("鼠标右键","远处呼唤，靠近后正面拥抱、背后短抱或并肩牵手"),
            ("右键   /   F","拥抱后继续亲吻，再按回到拥抱"),
            ("Shift + F   /   X","保持亲吻后接续，或立即接续 / 双人坐姿一起起身"),
            ("J   /   Shift + J","正面拥抱、请对方拥抱，互动中按 J 或移动松开"),
            ("K   /   Shift + T","聊天、邀请散步或结束同行；拥抱时使用当前对象"),
            ("L   /   Shift + L","拥抱中切换袖部或外层、换上内搭或恢复外搭"),
            ("G","打开或关闭互动菜单"),
            ("Q","呼唤选中的住户"),
            ("I   /   Shift + I","牵手走、让她牵手，拥抱中可接续，牵手中再按松手"),
            ("Y   /   U","接受或婉拒邀请；床边 Y 轻唤，醒来后再按 Y 邀请相伴"),
            ("Tab   /   P","区域地图、暂停时间"),
            ("F1   /   Shift + F1","显示或隐藏操作面板 / 打开设置"),
            ("F2   /   F3","角色编辑 / 住户管理；角色资料显示怀孕状态和预产时间"),
            ("Enter / F8","正面亲吻后躺下等待 / 保持当前姿势进入待机"),
            ("X / Shift + X","按面板切换姿势；进入准备后按 V 或 B 选择，R 退出到准备"),
            ("互动中 G / 1","沟通换姿（含跪姿） / 隐藏或显示男主角"),
            ("互动中 PgUp / PgDn","拉近 / 拉远镜头；右键或蘑菇以外左键拖动环视"),
            ("准备时上拖蘑菇","低位选阴道、高位选肛门，松开确认。"),
            ("拖动蘑菇","向右前进，向左回退。按住 Shift 只切换阶段，不触发特殊操作。"),
            ("男方臀部 · 蘑菇光标","红色闪动提示临界。右拖或上拖松开内射；下拖松开外射；持续左拖拔出。"),
            ("滚轮 / 按下中键","调速 5 圈 / 开始或停下；跟随移动的绿色区间，空格暂停"),
            ("浴室 · F","洗漱或泡澡后再按 F 完成清洗。走动打断不会清除痕迹。"),
            ("单击衣物 / 按住 Alt","点击脱下，点击地上那件穿回；按住 Alt 看脚边"),
            ("F7","动作库：中文搜索、逐段预览、直接进入具体sex动作"),
            ("F4   /   F12","隐藏界面、保存无界面照片"),
            ("F5   /   F6   /   F9","快速保存、世界存档、快速读取"),
            ("1 → 2","隐藏男主后，按 2 单独显示或隐藏局部；按 1 恢复原穿搭"),
            ("2","全身显示时，切换男主局部显隐；穿衣时保留选择"),
            ("3","主角脱下衣服 / 穿回衣服（与住户换装独立）"),
            ("1   /   4   /   5   /   6   /   7","人物、场景、操作面板、准星、名字"),
            ("F11   /   Esc","全屏、菜单或返回"),
        ]{
            caption(ui,keys);ui.label(t);ui.end_row();
        }
    });
}

