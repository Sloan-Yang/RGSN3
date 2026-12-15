//! Screen-space gesture. The live session, never the cursor, owns route state.
use rgsn3::{gpu::Object,rhythm::{Pulse,Route}};
use glam::Vec3;
use egui::{self,Align2,Color32 as C,Context,Event,FontId,InputState,LayerId,Order,PointerButton,Pos2,Rect,Stroke,vec2};

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(super) enum Zone{Step,Choose,Hip,Release(u8)}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(super) enum Gesture{Next,Previous,Insert(Route),Inside,Outside,Withdraw}

/// The caller has already intersected the frontmost drawn player triangle.
/// Use the two animated seat landmarks, not a fixed screen rectangle or the
/// pelvis root (which is well above the seat on several poses).
pub(super) fn hip(point:Vec3,player:&Object)->bool{
    let joint=|name|player.rig.joint_position(name);
    let (Some(left),Some(right),Some(front))=(joint("s01_j_siril_02"),joint("s01_j_sirir_02"),joint("s01_j_kokan_02")) else{return false};
    let centre=(left+right)*0.5;
    // The two landmarks sit below the top of the visible seat. Work in
    // pelvis space so the same rear and side panels count even when bent.
    let Some(side)=(right-left).try_normalize() else{return false};
    let Some(axis)=(front-centre).reject_from_normalized(side).try_normalize() else{return false};
    let d=point-centre;
    let up=d.dot(side.cross(axis));
    (-1.05..=0.82).contains(&d.dot(axis)) &&
        (d.dot(side)/2.05).powi(2)+((up-0.42)/1.56).powi(2)<=1.
}

#[derive(Default)]
pub(super) struct Mushroom{
    origin:Option<(Pos2,Zone)>,
    preview:Option<Gesture>,
    aimed:bool,
    tap:Option<(Pos2,f64)>,
}

fn classify(start:Pos2,now:Pos2,zone:Zone,aimed:bool)->Option<Gesture>{
    use Gesture::*;
    let d=now-start;
    let horizontal=d.x.abs()>d.y.abs()*1.25;
    let vertical=d.y.abs()>d.x.abs()*1.25;
    if zone==Zone::Hip{
        if horizontal && d.x<=-80.{return Some(Withdraw)}
        if horizontal && d.x<=-32.{return Some(Previous)}
        if horizontal && d.x>=30. || vertical && d.y<=-30.{return Some(Inside)}
        if vertical && d.y>=30.{return Some(Outside)}
        return None
    }
    if zone==Zone::Choose{
        if let Some(route)=target(start,now){return Some(Insert(route))}
        if aimed || (d.y<0. && !horizontal){return None}
    }
    if horizontal && d.x.abs()>=32.{return Some(if d.x>0.{Next}else{Previous})}
    if vertical && d.y.abs()>=32.{return Some(if d.y<0.{Next}else{Previous})}
    None
}

fn target(start:Pos2,pos:Pos2)->Option<Route>{
    let up=start.y-pos.y;
    if up<24. || (start.x-pos.x).abs()>up.max(36.){return None}
    Some(if up>=72.{Route::Anal}else{Route::Vaginal})
}

impl Mushroom{
    pub(super) fn reset(&mut self){*self=Self::default();}
    pub(super) fn held(&self)->bool{self.origin.is_some() || self.tap.is_some()}

    // `primary_clicked()` collapses multiple clicks delivered in one frame.
    // Match each up to its own down, rejecting a drag even if it comes back.
    pub(super) fn taps(&mut self,i:&InputState,mut hit:impl FnMut(Pos2)->bool)->usize{
        const DIST:f32=6.;
        const HOLD:f64=0.35;
        if i.modifiers.alt || i.modifiers.ctrl || i.pointer.secondary_down() || i.pointer.middle_down(){
            self.reset();return 0
        }
        if self.tap.is_some_and(|(_,start)|i.time-start>HOLD){self.tap=None;}
        let mut count=0;
        for event in &i.events{
            match event{
                Event::PointerButton{pos,button:PointerButton::Primary,pressed,modifiers}=>{
                    if modifiers.alt || modifiers.ctrl{self.tap=None;continue}
                    if *pressed{
                        self.tap=hit(*pos).then_some((*pos,i.time));
                    }else if let Some((start,_))=self.tap.take(){
                        if start.distance(*pos)<=DIST && hit(*pos){count+=1;}
                    }
                }
                Event::PointerMoved(pos) if self.tap.is_some_and(|(start,_)|start.distance(*pos)>DIST)=>self.tap=None,
                Event::PointerGone|Event::WindowFocused(false)|Event::PointerButton{pressed:true,..}=>self.tap=None,
                _=>{}
            }
        }
        if !i.pointer.primary_down(){self.tap=None;}
        count
    }
    pub(super) fn aim(&self)->Option<Route>{
        if let Some(Gesture::Insert(route))=self.preview{Some(route)}else{None}
    }
    pub(super) fn input(&mut self,i:&InputState,enabled:bool,zone:Zone,on_hip:bool)->Option<Gesture>{
        if !enabled || i.modifiers.alt || i.modifiers.ctrl || i.pointer.secondary_down() || i.pointer.middle_down(){
            self.reset();return None
        }
        for event in &i.events{
            match event{
                Event::PointerButton{pos,button:PointerButton::Primary,pressed,modifiers}=>{
                    if *pressed{
                        self.reset();
                        // A camera drag crossing the actor can never acquire
                        // the mushroom. Modifiers and zone lock at button-down.
                        if on_hip && !modifiers.ctrl && !modifiers.alt{
                            let area=if modifiers.shift{Zone::Step}else{zone};
                            self.origin=Some((*pos,area));
                        }
                    }else{
                        let action=self.origin.and_then(|(start,area)|classify(start,*pos,area,self.aimed));
                        self.reset();
                        return action
                    }
                }
                Event::PointerMoved(pos)=>{
                    if let Some((start,area))=self.origin{
                        self.preview=classify(start,*pos,area,self.aimed);
                        self.aimed|=self.aim().is_some();
                        // A sustained pull acts while held, exactly once. The
                        // eventual button-up must not also step back a second time.
                        if self.preview==Some(Gesture::Withdraw){self.reset();return Some(Gesture::Withdraw)}
                    }
                }
                Event::PointerGone|Event::WindowFocused(false)=>self.reset(),
                _=>{}
            }
        }
        if !i.pointer.primary_down(){self.reset();}
        None
    }

    pub(super) fn draw(&self,ctx:&Context,pulse:Pulse,clock:f32,hover:Zone,on_hip:bool){
        if !self.held() && (!on_hip || ctx.is_pointer_over_area() || ctx.is_using_pointer()
            || ctx.input(|i|i.pointer.primary_down() || i.modifiers.alt || i.modifiers.ctrl)){return}
        let Some(pos)=ctx.input(|i|i.pointer.hover_pos())else{return};
        let screen=ctx.screen_rect();
        if !screen.contains(pos){return}
        let painter=ctx.layer_painter(LayerId::new(Order::Tooltip,"mushroom".into()));
        let outline=C::from_rgb(46,30,40);
        let zone=self.origin.map_or(hover,|(_,area)|area);
        if let Some((o,_))=self.origin{
            let x=if o.x+104.>screen.right(){o.x-66.}else{o.x+66.};
            let axis_top=(o.y-96.).max(screen.top()+18.);
            painter.line_segment([o,pos],Stroke::new(1.7_f32,C::from_white_alpha(180)));
            painter.circle_stroke(o,5.,Stroke::new(1.7_f32,C::WHITE));
            for (route,dy) in [(Route::Anal,0.),(Route::Vaginal,48.)]{
                if zone!=Zone::Choose{break}
                let here=egui::pos2(x,axis_top+dy);
                let chosen=Some(route)==self.aim();
                let box_rect=Rect::from_center_size(here,vec2(72.,30.));
                let fill=if chosen{C::from_rgb(145,239,207)}else{C::from_black_alpha(194)};
                painter.rect_filled(box_rect,9.,fill);
                painter.text(here,Align2::CENTER_CENTER,route.label(),FontId::proportional(15.),if chosen{outline}else{C::WHITE});
            }
        }
        let caption=match (zone,self.preview){
            (Zone::Release(_),_)=>"",
            (_,Some(Gesture::Inside))=>"松开 · 体内射精",
            (_,Some(Gesture::Outside))=>"松开 · 体外射精",
            (_,Some(Gesture::Previous))=>"松开 · 上一阶段",
            (Zone::Hip,_) if pulse.male_recover=>"恢复中   长拖 ← 拔出",
            (Zone::Hip,_)=>"臀部   ↑ 或 → 内射   ↓ 外射   长拖 ← 拔出",
            (_,Some(Gesture::Next)) if pulse.code.starts_with(['p','q']) && matches!(pulse.clip,1|2)=>"松开 · 阴道插入",
            (_,Some(Gesture::Next))=>"松开 · 下一阶段",
            (Zone::Step,None)=>"← 上一阶段   下一阶段 →",
            (Zone::Choose,None) if !self.held()=>"上拖选择路线   ← 回退   前进 →",
            _=>"",
        };
        if let Zone::Release(tenths)=zone{release_hint(ctx,pos,tenths);}
        else if !caption.is_empty(){hint(ctx,pos,caption.into());}
        ctx.set_cursor_icon(egui::CursorIcon::None);
        let value=if matches!(zone,Zone::Release(_)){1.}else{pulse.male.clamp(0.,1.)};
        let (cap,flash)=cap_color(value,clock);
        let scale=if self.tap.is_some(){0.90}else{1.+value*0.13+flash*0.14};
        let at=|x,y|pos+vec2(x,y)*scale;
        let stem=Rect::from_min_max(at(-5.8,-1.),at(5.8,13.));
        painter.rect_filled(stem.expand(1.6),6.,outline);
        painter.rect_filled(stem,5.,C::from_rgb(255,233,195));
        let rim=[(-13.,1.),(-13.,-2.),(-10.,-8.),(-6.,-12.),(-2.,-14.),(2.,-14.),(6.,-12.),(10.,-8.),(13.,-2.),(13.,1.),(9.,3.),(-9.,3.)];
        painter.add(egui::Shape::convex_polygon(rim.into_iter().map(|(x,y)|at(x,y)).collect(),cap,Stroke::new(1.7_f32,outline)));
        for (x,y,r) in [(-7.,-2.,2.1),(-1.,-8.,3.2),(6.5,-3.,2.4)]{painter.circle_filled(at(x,y),r*scale,C::from_rgb(255,247,225));}
        for x in [-2.3,2.3]{painter.line_segment([at(x,6.),at(x,8.)],Stroke::new(1.5_f32,outline));}
        if value>=0.83{
            let sparks=C::from_rgb(255,141,94);
            for (x,y) in [(-0.85,-0.62),(-0.47,-0.88),(0.,-1.),(0.47,-0.88),(0.85,-0.62)]{
                let end=21.+flash*5.;
                painter.line_segment([at(17.*x,17.*y),at(end*x,end*y)],Stroke::new(2.2_f32,sparks));
                if value>=0.96{painter.circle_filled(at((end+4.)*x,(end+4.)*y),1.8,C::LIGHT_YELLOW);}
            }
        }
    }
}

pub(super) fn release_hint(ctx:&Context,pos:Pos2,tenths:u8){
    hint(ctx,pos,format!("左键连点 · 外射  {}.{} 秒",tenths/10,tenths%10));
}

fn hint(ctx:&Context,pos:Pos2,caption:String){
    let painter=ctx.layer_painter(LayerId::new(Order::Tooltip,"mushroom".into()));
    let screen=ctx.screen_rect();
    let text=painter.layout_no_wrap(caption,FontId::proportional(14.),C::WHITE);
    let size=text.size()+vec2(22.,12.);
    let y=if pos.y+68.>screen.bottom(){pos.y-43.}else{pos.y+43.};
    let x=pos.x.clamp(screen.left()+size.x*0.5,screen.right()-size.x*0.5);
    let r=Rect::from_center_size(egui::pos2(x,y),size);
    painter.rect_filled(r,8.,C::from_black_alpha(212));
    painter.galley(r.min+vec2(11.,6.),text,C::WHITE);
}

fn cap_color(value:f32,clock:f32)->(C,f32){
    let flash=if value>=0.83{0.5+0.5*(clock*16.).sin()}else{0.};
    let warm=(value/0.55).min(1.);
    let hot=((value-0.42)/0.41).clamp(0.,1.);
    (C::from_rgb((152.+103.*warm) as u8,(184.-141.*hot+24.*flash) as u8,(196.-80.*warm-74.*hot) as u8),flash)
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn drag_zones_are_relative_and_can_be_cancelled(){
        for start in [egui::pos2(155.,218.),egui::pos2(1004.,701.)]{
            for (dx,up,route) in [(0.,0.,None),(1.,23.,None),(0.,-60.,None),(90.,48.,None),
                (-4.,24.,Some(Route::Vaginal)),(0.,71.,Some(Route::Vaginal)),(0.,72.,Some(Route::Anal)),(9.,120.,Some(Route::Anal))]{
                assert_eq!(target(start,start+vec2(dx,-up)),route);
            }
        }
    }
    #[test]
    fn hit_region_is_locked_and_back_pull_precedes_button_up(){
        let ctx=Context::default();
        let mut g=Mushroom::default();
        let start=egui::pos2(400.,250.);
        let button=|pos,pressed|Event::PointerButton{pos,button:PointerButton::Primary,pressed,modifiers:Default::default()};
        let mut frame=|zone,events|{let mut result=None;
            let _=ctx.run(egui::RawInput{events,..Default::default()},|c|result=c.input(|i|g.input(i,true,zone,zone==Zone::Hip)));
            result
        };
        for side in [1.,-1.]{
            let hip=Zone::Hip;
            for (offset,expected) in [(vec2(41.,side*4.),Gesture::Inside),(vec2(side*5.,-36.),Gesture::Inside),(vec2(side*3.,55.),Gesture::Outside)]{
                let end=start+offset;
                assert_eq!(frame(hip,vec![button(start,true)]),None);
                assert_eq!(frame(Zone::Step,vec![Event::PointerMoved(end)]),None);
                assert_eq!(frame(Zone::Step,vec![button(end,false)]),Some(expected));
            }
            let end=start-vec2(95.,side*5.);
            assert_eq!(frame(hip,vec![button(start,true),Event::PointerMoved(start-vec2(44.,0.))]),None);
            assert_eq!(frame(Zone::Step,vec![Event::PointerMoved(end)]),Some(Gesture::Withdraw));
            assert_eq!(frame(Zone::Choose,vec![button(end,false)]),None);
            assert_eq!(frame(hip,vec![button(start,true),Event::PointerGone,button(end,false)]),None);
        }
        assert_eq!(classify(start,start+vec2(60.,0.),Zone::Step,false),Some(Gesture::Next));
        assert_eq!(classify(start,start+vec2(-60.,0.),Zone::Step,false),Some(Gesture::Previous));
        assert_eq!(classify(start,start+vec2(0.,-80.),Zone::Choose,false),Some(Gesture::Insert(Route::Anal)));
        assert_eq!(classify(start,start+vec2(90.,-8.),Zone::Choose,true),None);
        assert_eq!(classify(start,start,Zone::Hip,false),None);
    }
    #[test]
    fn only_the_press_can_capture_a_stage_or_route(){
        for zone in [Zone::Step,Zone::Choose,Zone::Hip]{
            let ctx=Context::default();
            let mut cursor=Mushroom::default();
            let a=egui::pos2(230.,240.);
            let b=a+vec2(0.,-96.);
            let button=|pos,pressed|Event::PointerButton{button:PointerButton::Primary,pos,pressed,modifiers:Default::default()};
            for (hit,event) in [(false,button(a,true)),(true,Event::PointerMoved(b)),(true,button(b,false))]{
                let _=ctx.run(egui::RawInput{events:vec![event],..Default::default()},|c|{
                    assert_eq!(c.input(|i|cursor.input(i,true,zone,hit)),None);
                    assert!(!cursor.held() && cursor.preview.is_none());
                });
            }
        }
    }
    #[test]
    fn taps_match_visible_down_up_pairs_in_event_order(){
        let ctx=Context::default();
        let mut cursor=Mushroom::default();
        let hip=egui::pos2(350.,400.);
        let outside=hip+vec2(3.,0.);
        let button=|pos,pressed|Event::PointerButton{button:PointerButton::Primary,pos,pressed,modifiers:Default::default()};
        let down=||button(hip,true);
        let up=||button(hip,false);
        let mut frame=|time,events|{
            let mut count=0;
            let _=ctx.run(egui::RawInput{time:Some(time),events,..Default::default()},|c|{
                count=c.input(|i|cursor.taps(i,|p|p==hip));
            });
            count
        };
        assert_eq!(frame(0.,vec![up(),down(),up(),up(),button(outside,true),up(),down(),up()]),2);
        assert_eq!(frame(0.1,vec![down(),button(outside,false),down()]),0);
        assert_eq!(frame(0.2,vec![up(),down(),up()]),2);
        assert_eq!(frame(0.3,vec![down(),Event::PointerMoved(hip+vec2(40.,0.)),Event::PointerMoved(hip),up()]),0);
        assert_eq!(frame(0.4,vec![down()]),0);
        assert_eq!(frame(1.,vec![up(),down(),Event::PointerGone,up()]),0);
        assert_eq!(frame(1.1,vec![down(),Event::WindowFocused(false),up()]),0);
    }
    #[test]
    fn near_peak_pulses_red_but_cool_or_recovered_does_not(){
        let (cool,low)=cap_color(0.1,0.);
        let (red,peak)=cap_color(0.93,0.);
        assert!(red.r()>cool.r() && red.r()>3*red.g() && cool.b()>cool.r());
        assert!(peak>0. && peak!=cap_color(0.93,0.2).1 && low==0. && cap_color(0.35,0.2).1==0.);
    }
}
