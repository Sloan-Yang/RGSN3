//! Boundaries between simulation state, the orbit camera and the GPU.
#[path="meal_props.rs"] mod meal_props;
use std::{collections::BTreeMap,sync::Arc};
use glam::{Mat4,Quat,Vec3};
use rgsn3::{
    Result, gpu::{Camera,Object,PlayerView,Renderer}, ground::{Garment,Placement}, library::Library, nav::{Nav,forward,yaw},
    rig::{family_pose,spar_pose}, scene::Scene, world::{Activity,Appearance,Atlas,Embrace,Hug,Person,World}, xa::Animation,
};

// XA lying meshes extend slightly below the root. A bed's reservation marker
// must stay fixed even when its headboard leaves less room than the head needs.
pub(crate) fn pose_height(p:&Person)->f32{
    p.pos.y+if matches!(p.activity,Activity::Rest|Activity::FloorLie){0.24}else{0.}
}
// JS3AP gives the foot marker, not the seat centre. COL wraps the whole
// lounge in a single tall wall, so probe the visible XX, once per seat.
#[derive(Clone,Copy)]
pub(crate) struct Seat {
    pub(crate) root:Mat4,
    pub(crate) rim:Vec3,
}
impl Seat {
    pub(crate) fn measure(feet:Vec3,angle:f32,hit:impl Fn(Vec3,Vec3)->Option<f32>)->Option<Self>{
        let dir=forward(angle);
        let front=2.-hit(feet+dir*2.+Vec3::Y*2.,-dir)
            .or_else(||hit(feet+dir*2.+Vec3::Y*4.,-dir))?;
        if !(-3.5..1.).contains(&front){return None}
        // The sitting tracks put SX's pelvis at -3.7, heels near -0.8
        // and the furthest recline at -6.6. Keep the hips on the cushion.
        let back=hit(feet+Vec3::Y*7.,-dir).unwrap_or(f32::INFINITY);
        let out=0f32.max(front+1.05).max(7.-back).min(front+2.);
        let above=feet+dir*(out-3.5)+Vec3::Y*7.;
        let top=above.y-hit(above,-Vec3::Y)?;
        if !(3.0..=6.5).contains(&(top-feet.y)){return None}
        // SX's supported skin is at 4.7–4.95. Allow soft compression but
        // do not drop the feet through the floor on a lower seat.
        let origin=(feet+dir*out).with_y(feet.y.max(top-4.8));
        Some(Self{root:Mat4::from_rotation_translation(Quat::from_rotation_y(angle),origin),
            rim:(feet+dir*front).with_y(top)})
    }
}

fn root_offset(nav:&Nav,p:&Person,width:f32,height:f32)->Vec3{
    if p.activity==Activity::Swim{
        if let Some(surface)=nav.swim_surface(p.pos){return Vec3::Y*(surface-p.pos.y-15.*height)}
    }
    let lift=Vec3::Y*(pose_height(p)-p.pos.y+p.air_height());
    if !matches!(p.activity,Activity::Rest|Activity::FloorLie){return lift}
    let ahead=forward(p.yaw);
    let head=9.*width;
    let hit=nav.ray(p.pos+Vec3::Y*1.6,-ahead*head);
    if hit>=1.{return lift}
    let shift=ahead*((1.-hit)*head+0.08);
    if nav.floor(p.pos+shift).is_some_and(|y|(y-p.pos.y).abs()<0.4){lift+shift}else{lift}
}

// XX room partitions are often single-sided. Check both directions, using
// the nearest front-facing hit as the limit for the reverse segment.
#[cfg(not(feature="native"))]
fn unobstructed(scene:&Object,origin:Vec3,dir:Vec3,limit:f32)->f32{
    let reach=scene.scenery_depth(origin,dir,limit);
    let reverse=scene.scenery_depth(origin+dir*reach,-dir,reach);
    if reverse<reach{reach-reverse}else{reach}
}

pub struct Orbit {
    pub yaw:f32,
    pub pitch:f32,
    pub distance:f32,
    pub height:f32,
    pub first_person:bool,
    pub watch:bool,
}
impl Orbit {
    pub fn follow(p:&Person)->Self{
        Self{yaw:p.yaw,pitch:0.19,distance:28.,height:11.,first_person:false,watch:false}
    }
    #[cfg(not(feature="native"))]
    fn enter(w:&World,nav:&Nav,inside:bool,scene:&Object,restore:bool)->Self{
        let p=&w.player;
        let focus=p.pos+Vec3::Y*11.;
        let mut view=Self{distance:if inside{29.}else{36.},pitch:if inside{0.19}else{0.135},..Self::follow(p)};
        // Do not turn a loaded character or change an authored door heading.
        // Frame the conversation from the side if the two actors overlap.
        if restore {
            if p.activity!=Activity::Idle || w.hug.is_some(){return Self::follow(p)}
            if let Some(n)=w.npc().filter(|n|n.who.area==p.area){
                let d=n.who.pos-p.pos;
                if d.length_squared()<14.*14. && d.dot(forward(p.yaw))>d.length()*0.84{
                    let side=Vec3::Y.cross(forward(p.yaw)).dot(d);
                    view.yaw-=0.63_f32.copysign(side);
                    view.distance=32.;
                }
            }
            let behind=-forward(view.yaw)*view.pitch.cos()+Vec3::Y*view.pitch.sin();
            let eye=nav.camera(focus,focus+behind*view.distance);
            if eye.distance(focus)>21. && unobstructed(scene,focus,behind,view.distance)>21.{
                return view
            }
        }
        // Score a fan, not one long ray through a gap. A useful entry view
        // needs both a clear path ahead and space for the camera lens behind.
        const N:usize=32;
        let range=if inside{78.}else{205.};
        let angle=|i:usize|i as f32*std::f32::consts::TAU/N as f32;
        let lanes:[f32;N]=std::array::from_fn(|i|{
            let dir=forward(angle(i));
            let walk=nav.ray(p.pos+Vec3::Y*5.,dir*range)*range;
            let depth=scene.scenery_depth(focus,dir,range);
            (walk.min(depth)/range).sqrt()
        });
        let mut best=f32::NEG_INFINITY;
        for i in 0..N{
            let dir=forward(angle(i));
            let boom=-dir*view.pitch.cos()+Vec3::Y*view.pitch.sin();
            let length=view.distance+0.7;
            let offset=Vec3::Y.cross(dir)*0.7;
            let back=[-offset,Vec3::ZERO,offset].into_iter()
                .map(|d|nav.ray(focus+d,boom*length)*length).fold(length,f32::min);
            let reach=unobstructed(scene,focus,boom,back);
            let room=(reach/26.).min(1.);
            let width=lanes[(i+N-1)%N].min(lanes[(i+1)%N]);
            let score=room*2.1+lanes[i]+width*0.74+0.22*(reach/length)+0.12*(angle(i)-p.yaw).cos();
            if score>best{best=score;view.yaw=angle(i);}
        }
        view
    }
    fn pair_focus(p:&Person,kind:Embrace)->Vec3{
        let dir=forward(p.yaw);
        if kind.bed_pair(){return Vec3::ZERO}
        if kind.resting() {
            let side = if kind==Embrace::ArmRest { 2.5 } else { -2.5 };
            return Vec3::Y.cross(dir)*side-dir*2.;
        }
        if kind.seated() {Vec3::Y.cross(dir)*2.5-dir*3.6} else {dir*1.2}
    }
    pub fn pair(p:&Person,atlas:&Atlas,kind:Embrace)->Self{
        // Prefer a side view with room for both people; pick the clearer side.
        let seated=kind.seated();
        if kind.resting() || kind.bed_pair() {
            return Self {yaw:p.yaw+1.55,pitch:0.98,distance:25.,height:9.,first_person:false,watch:false};
        }
        let focus=p.pos+Vec3::Y*if seated{8.}else{12.}+Self::pair_focus(p,kind);
        let nav=&atlas.maps[&p.area];
        let mut yaw=p.yaw;
        let mut best=-1.;
        let offsets=if seated {[2.1,-2.1,1.5,2.7,-2.7,3.0,-3.0]} else {[1.32,-1.32,0.75,-0.75,2.2,-2.2,0.]};
        for offset in offsets {
            let angle=p.yaw+offset;
            let view=forward(angle)*0.995-Vec3::Y*0.10;
            let clearance=nav.ray(focus,-view*24.);
            if clearance>best {best=clearance;yaw=angle;}
        }
        Self{yaw,pitch:0.10,distance:24.,height:12.,first_person:false,watch:false}
    }
    pub fn floor(w:&World,atlas:&Atlas)->Self {
        let p=&w.player;
        let partner=w.floor_partner.and_then(|i|w.residents.get(i));
        let centre=partner.map_or(p.pos,|n|(n.who.pos+p.pos)*0.5);
        let focus=centre+Vec3::Y*5.;
        let distance=partner.map_or(26.,|n|26.+n.who.pos.distance(p.pos)*0.4);
        let nav=&atlas.maps[&p.area];
        // Prefer a front three-quarter view with both actors in shot. Look
        // over low furniture rather than zooming in behind one actor.
        let mut best=-1.;
        let mut result=Self{yaw:p.yaw,pitch:0.6,distance,height:10.5,first_person:false,watch:false};
        for pitch in [0.64_f32,0.87,1.12,0.43]{
            for offset in [2.72,-2.72,3.14,2.30,-2.30,0.5,-0.5,0.]{
                let yaw=p.yaw+offset;
                let view=forward(yaw)*pitch.cos()-Vec3::Y*pitch.sin();
                let clearance=nav.ray(focus,-view*distance);
                if clearance>best {best=clearance;result.yaw=yaw;result.pitch=pitch;}
            }
        }
        result
    }
    pub fn portrait()->Self{
        Self{yaw:std::f32::consts::PI,pitch:0.07,distance:30.,height:10.,first_person:false,watch:false}
    }
    pub fn rotate(&mut self,x:f32,y:f32,scroll:f32){
        self.yaw+=x;
        self.pitch=(self.pitch+y).clamp(-1.15,1.36);
        if scroll!=0.{
            self.distance=(self.distance*(-scroll*0.0024).exp()).clamp(4.,100.);
            self.first_person=false;
        }
    }
    pub fn subject<'a>(&self,w:&'a World)->&'a Person{
        if self.watch {
            if let Some(n)=w.npc().filter(|n|n.who.area==w.player.area){return &n.who}
        }
        &w.player
    }
    pub fn camera(&self,lib:&Library,atlas:&Atlas,w:&World,studio:f32,fov:f32,clip:bool)->Camera{
        let preview=studio>0.;
        let p=self.subject(w);
        let mut base=p.pos;
        let mut height=self.height;
        let held=if self.watch && p.infant() && p.area==w.player.area{w.carried_by(w.selected)}else{None};
        if let Some(m)=held{
            let mom=&w.residents[m];
            base=mom.who.pos+forward(mom.who.yaw)*2.;
            height=13.3*mom.look.height;
        }
        let mut hour=w.hour();
        let mut fov=fov;
        let map=if preview && atlas.maps.contains_key(&4){4}else{p.area};
        if preview{
            base=Vec3::new(5.,0.,12.);
            fov=43.;
            hour=12.;
            let offset=self.distance*(0.5*fov.to_radians()).tan()*studio;
            base+=forward(self.yaw+std::f32::consts::FRAC_PI_2)*offset;
        }else{
            if let Some(h)=w.hug.filter(|_|!self.watch && !self.first_person){
                if h.reclining{base=w.residents[h.partner].who.pos;}else{base+=Self::pair_focus(p,h.kind);}
            }
            base.y+=p.air_height();
            if p.activity==Activity::Swim{
                if let Some(surface)=atlas.maps[&map].swim_surface(p.pos){
                    base.y=surface;
                    height=if self.first_person{-5.4}else{height-10.};
                }
            }
            if let Some(i)=w.sleep_partner.filter(|_|!self.first_person){
                base=(w.player.pos+w.residents[i].who.pos)*0.5;
            }
            if p.activity.on_floor() && !self.watch && !self.first_person {
                if let Some(n)=w.floor_partner.and_then(|i|w.residents.get(i)){
                    base=(p.pos+n.who.pos)*0.5;
                }
            }
            height+=match p.activity{
                _ if held.is_some()=>0.,
                _ if p.infant()=>2.-height,
                Activity::Sit|Activity::Lean|Activity::SideLean|Activity::Eat=>-4.,
                Activity::Read|Activity::FloorSit|Activity::Crouch|Activity::Stretch|Activity::FloorLie=>-5.5,
                Activity::Rest=>-7.,
                Activity::Exhausted(phase)=>match phase.pose(){
                    (329,Some(t))=>-5.5*(t/0.65).min(1.),
                    (331,Some(t))=>-5.5*((1.-t)/0.35).min(1.),
                    _=>-5.5,
                },
                _=>0.,
            };
        }
        let view=forward(self.yaw)*self.pitch.cos()-Vec3::Y*self.pitch.sin();
        let (eye,focus)=if self.first_person{
            let eye=base+Vec3::Y*(height+7.);
            (eye,eye+view*6.)
        }else{
            let focus=base+Vec3::Y*height;
            let back=focus-view*self.distance;
            let eye=if preview || !clip{back}else{atlas.maps[&map].camera(focus,back)};
            (eye,focus)
        };
        Camera{eye,focus,hour,inside:lib.maps[&map].indoors,fov}
    }
}

// Distance per cycle at ground contact, measured from the foot tracks. Use
// the same clock for both hand-holding rigs, including the reach and release.
fn gait_time(obj:&Object,clip:usize,pos:Vec3,dt:f32,resident:bool)->f32{
    if dt==0. || matches!(obj.motion.clip,120|121|128|129)
        || matches!(obj.motion.clip,122..=127) && !matches!(clip,122..=127){return dt}
    let stride=match (clip,resident){
        (124|126,_)=>return dt*1.38,
        (125|127,_)=>return dt*1.20,
        (2,false)=>19.5,(3,false)=>29.,
        (2,true)=>15.,(3,true)=>25.6,(301,true)=>14.2,(302,true)=>11.3,
        (303,true)=>15.4,(304,true)=>13.1,(307,true)=>23.6,
        _=>return dt,
    };
    let Some(c)=obj.bank.as_ref().and_then(|b|b.clips.get(clip)) else{return dt};
    let duration=(c.end-c.start)*c.speed.clamp(0.25,4.)/30.;
    let moved=(pos-obj.world.w_axis.truncate()).with_y(0.).length();
    (duration*moved/stride).clamp(dt*0.72,dt*2.45)
}

// Keep the last lying root through the sit-up, including a possible
// headboard correction. Only the standing half may move to a floor fallback.
fn rise_position(obj:&Object,goal:Vec3,dt:f32)->Vec3{
    let clip=obj.motion.clip;
    let start=obj.world.w_axis.truncate();
    // Do not slide the diner while putting the utensils down. In AX 367
    // the feet retract in frames 1220..1227, then remain planted through
    // the lift. Apply the small standing-cylinder correction only then.
    if matches!(clip,432|437|442|447|366|343|317|318){return start}
    if !matches!(clip,14|319|367){return goal}
    let Some(c)=obj.bank.as_ref().and_then(|b|b.clips.get(clip)) else{return goal};
    let duration=(c.end-c.start)*c.speed.clamp(0.25,4.)/30.;
    let (end,span)=if clip==367{(duration*0.35,duration*0.35)}else{(duration,duration*0.42)};
    let left=(end-obj.motion.seconds).max(0.);
    if left>=span || dt==0.{return start}
    start.lerp(goal,1.-left/(left+dt).min(span))
}

fn actor_motion(obj: &mut Object, regular: usize, hug: Option<Hug>, dt: f32) {
    let previous_frame = obj.motion.time_override.take();
    let previous_clip = obj.motion.clip;
    if let Some(frame) = previous_frame {
        // Keep the sampled frame if we interrupt a bridge, change outfits,
        // or return to regular locomotion.
        if let Some(c) = obj.bank.as_ref().and_then(|b| b.clips.get(previous_clip)) {
            let delta = (frame.min(c.end - 0.001) - c.start).max(0.);
            obj.motion.seconds = delta * c.speed.clamp(0.25, 4.) / 30.;
        }
    }
    if let Some(h) = hug {
        let (index, progress) = h.pose();
        if let Some(clip) = obj.bank.as_ref().and_then(|b| b.clips.get(index)).filter(|c| !c.name.is_empty()) {
            obj.motion.sequence = None;
            obj.motion.tick(index, dt);
            // Keep the previous sampled pose on cross-bank or cross-posture
            // changes. Only remove the blend for known continuous endpoints.
            let continuous=matches!((previous_clip,index),
                (101,102)|(103,104)|(105,102)|(108,109)|(151,152)|(153,150)|(156|193,150)|
                (166,167)|(168,169)|(170,167)|(175,176)|(177,178)|(179,176)|
                (184,185)|(186,187)|(188,185)|(111,112)|(113,114)|(115,112)|
                (157,158)|(159,160)|(161,158)|(130,131)|(134,135)|(138,139)|(141,142)|(146,147));
            if previous_frame.is_some() && continuous{obj.motion.from=None;}
            obj.motion.time_override = Some(clip.start + (clip.end - clip.start) * progress);
            obj.motion.look = 0.;
            return;
        }
    }
    if previous_clip!=regular && (regular==4 || previous_clip==4){
        // The swim bank is relative to a submerged root. Blending a standing
        // body at that depth would pull the head underwater at the shore.
        obj.motion.sequence=None;
        obj.motion.tick(regular,dt);
        obj.motion.from=None;
        return;
    }
    if previous_frame.is_some() && (matches!(obj.motion.clip,173|174|182|183|191|192) && regular==6 ||
        matches!(obj.motion.clip,132|133|136|137) && matches!(regular,305|333)) {
        // The player is already sitting at the end of this pair exit.
        obj.motion.tick(regular,dt);
    } else {
        obj.motion.sequence(regular,dt,obj.bank.as_deref());
    }
}

struct Actor{
    look:Appearance,
    object:Object,
    youth:Option<(u64,u8)>,
    fixed_clothing:bool,
}
impl Actor{
    fn compatible(&self,b:&Appearance)->bool{
        let a=&self.look;
        self.youth.is_none() && a.pregnancy_day==b.pregnancy_day &&
        a.model==b.model && a.head_model==b.head_model && a.outfit==b.outfit && a.extras==b.extras &&
        a.body.bust==b.body.bust && a.body.waist==b.body.waist && a.body.hips==b.body.hips &&
        a.body.bust_spread==b.body.bust_spread && a.body.bust_lift==b.body.bust_lift &&
        a.show_jacket==b.show_jacket && a.inner_layer==b.inner_layer &&
        a.hair_parts==b.hair_parts && a.accessories==b.accessories
    }
}
#[derive(Clone,Copy,Debug,PartialEq)]
pub(crate) struct ClothingHit{
    pub item:Garment,
    pub on_ground:bool,
}

/// A hit on a player surface carries the world point from the actual
/// skinned triangle. A wall, another actor or a prop in front still wins.
#[derive(Clone,Copy,Debug,PartialEq)]
pub(crate) enum SceneHit{Clothing(ClothingHit),Player(Vec3)}
impl SceneHit{
    pub(crate) fn garment(self)->Option<ClothingHit>{
        match self{Self::Clothing(hit)=>Some(hit),Self::Player(_)=>None}
    }
}

struct GroundPiece{
    package:String,
    tint:Option<[f32;3]>,
    placement:Placement,
    visible:bool,
    object:Object,
}
pub struct Stage{
    pub gpu:Renderer,
    area:Option<(u32,bool,Object)>,
    pub(crate) seat:Option<Seat>,
    seat_probe:Option<(Vec3,f32)>,
    player:Object,
    residents:Vec<Option<Actor>>,
    ax:Arc<Animation>,
    pub(crate) shapes:Option<Arc<rgsn3::expression::Shapes>>,
    pub speech:Option<(usize,f32)>,
    pub effects:bool,
    pub preview_body:bool,
    clock:f32,
    visible_residents:Vec<usize>,
    visible_player:bool,
    visible_environment:bool,
    ground:BTreeMap<Garment,GroundPiece>,
    show_ground:bool,
    meals:meal_props::MealProps,
}
pub struct View<'a>{
    pub world:&'a World,
    pub nav:&'a Nav,
    pub camera:&'a Camera,
    pub preview:Option<usize>,
    pub player:PlayerView,
    pub environment:bool,
    pub dt:f32,
}
impl Stage{
    /// Keep only the visible room's props. Geometry is static, so a walking
    /// resident never moves a garment or causes another upload.
    fn sync_ground(&mut self,lib:&Library,w:&World)->Result<()>{
        for piece in self.ground.values_mut(){piece.visible=false;}
        for (item,placement) in w.floor_items(){
            let (package,tint)=match item{
                Garment::Resident(i,slot)=>{
                    let a=&w.residents[i].look;
                    (a.extras.get(&slot).unwrap_or(&a.outfit).as_str(),a.clothing_tint(slot))
                }
                Garment::Player=>("s15_01.xx",None),
            };
            if let Some(piece)=self.ground.get_mut(&item).filter(|p|p.package==package && p.tint==tint && p.placement==placement){
                piece.visible=true;
                continue
            }
            let scene=match item{
                Garment::Resident(i,slot)=>Scene::dropped_clothing(lib,&w.residents[i].look,slot)?,
                Garment::Player=>Scene::dropped_player_outfit(lib)?,
            };
            let mut object=self.gpu.upload(scene,None)?;
            object.world=Mat4::from_rotation_translation(Quat::from_rotation_y(placement.yaw),placement.pos);
            object.sample();
            self.ground.insert(item,GroundPiece{package:package.to_owned(),tint,placement,visible:true,object});
        }
        self.ground.retain(|_,p|p.visible);
        Ok(())
    }

    pub(crate) fn draw_link(&mut self,lib:&Library,camera:&Camera,w:&World,partner:usize,ax:&mut Object,sx:&mut Object,
        effects:&mut rgsn3::link_effects::LinkEffects,trial:bool)->Result<()>{
        self.show_ground=true;
        self.sync_ground(lib,w)?;
        self.visible_residents.clear();
        self.visible_player=sx.player_view!=PlayerView::Hidden;
        self.visible_environment=!trial;
        let mut objects=Vec::new();
        if !trial{
            if let Some((_,_,area))=&mut self.area{objects.push(area);}
            for (i,a) in self.residents.iter_mut().enumerate(){
                if i!=partner && w.residents.get(i).is_some_and(|n|n.who.area==w.player.area && n.who.can_date_player(&w.player)
                    && (sx.player_view!=PlayerView::DetailOnly || n.allows_isolated_detail())){
                    if let Some(actor)=a.as_mut().filter(|a|a.youth.is_none()){self.visible_residents.push(i);objects.push(&mut actor.object);}
                }
            }
        }
        objects.extend(self.ground.values_mut().map(|p|&mut p.object));
        objects.push(ax);
        if self.visible_player{objects.push(sx);}
        objects.extend(effects.visible());
        self.gpu.draw_posed(camera,&mut objects);
        Ok(())
    }
    /// Pick the same objects that were drawn, not the HUD's selected resident.
    /// The closest body, player or room surface blocks garments behind it.
    pub(crate) fn pick(&self,origin:Vec3,direction:Vec3,linked:Option<(usize,&Object,&Object)>)->Option<SceneHit>{
        let mut nearest=f32::INFINITY;
        let mut hit=None;
        let mut consider=|object:&Object,resident:Option<usize>,ground:Option<Garment>,player:bool|{
            if let Some((part,distance))=object.pick_surface(origin,direction){
                if distance<nearest{
                    nearest=distance;
                    hit=match (resident,ground,part){
                        (_,Some(item),_)=>Some(SceneHit::Clothing(ClothingHit{item,on_ground:true})),
                        (Some(i),None,rgsn3::rig::Part::Clothing(slot))=>Some(SceneHit::Clothing(ClothingHit{item:Garment::Resident(i,slot),on_ground:false})),
                        _ if player=>Some(SceneHit::Player(origin+direction*distance)),
                        _=>None,
                    };
                }
            }
        };
        for &i in &self.visible_residents{
            if let Some(Some(actor))=self.residents.get(i){consider(&actor.object,(!actor.fixed_clothing).then_some(i),None,false);}
        }
        if let Some((i,resident,player))=linked{
            consider(resident,Some(i),None,false);
            if self.visible_player{consider(player,None,None,true);}
        }else if self.visible_player{consider(&self.player,None,None,true);}
        if self.show_ground{
            for (&item,piece) in &self.ground{consider(&piece.object,None,Some(item),false);}
        }
        if self.visible_environment{
            if let Some((_,_,area))=&self.area{consider(area,None,None,false);}
            if linked.is_none() && self.show_ground{
                for obj in self.meals.drawn(){consider(obj,None,None,false);}
            }
        }
        hit
    }
    pub(crate) fn player_model(&self)->&Object{&self.player}
    pub(crate) fn visible_residents(&self)->&[usize]{&self.visible_residents}
    pub(crate) fn asleep(&self,w:&World)->bool{
        self.player.motion.clip==305 && self.player.motion.seconds>=0.25 &&
            w.sleep_partner.is_none_or(|i|self.pair_objects(i).is_some_and(|(_,a)|a.motion.clip==333 && a.motion.seconds>=0.25))
    }
    pub(crate) fn base_banks(&self)->rgsn3::motions::Banks{
        rgsn3::motions::Banks{ax:Some(self.ax.clone()),sx:self.player.bank.clone()}
    }
    pub(crate) fn pair_objects(&self, partner: usize) -> Option<(&Object, &Object)> {
        Some((&self.player, &self.residents.get(partner)?.as_ref()?.object))
    }
    pub fn new(lib:&Library,gpu:Renderer)->Result<Self>{
        let ax=Arc::new(Animation::parse(lib.actor_resource("1",4,"ax01_01_01.xa")?)?);
        let sx=Arc::new(Animation::parse(lib.actor_resource("8",4,"sx01_01_01.xa")?)?);
        let player=gpu.upload(Scene::player(lib,&sx)?,Some(sx))?;
        let shapes=lib.actor_resource("5",11,"a01_01.xa").and_then(|b|rgsn3::expression::Shapes::parse(&b)).map(Arc::new)
            .map_err(|e|eprintln!("表情库不可用：{e}")).ok();
        Ok(Self{gpu,area:None,seat:None,seat_probe:None,player,residents:vec![],ax,shapes,speech:None,effects:true,preview_body:false,clock:0.,
            visible_residents:vec![],visible_player:false,visible_environment:false,ground:Default::default(),show_ground:false,meals:Default::default()})
    }
    pub fn load_area(&mut self,lib:&Library,id:u32,night:bool)->Result<()>{
        if self.area.as_ref().is_some_and(|(a,n,_)|(*a,*n)==(id,night)){return Ok(())}
        let map=lib.location(id)?;
        let name=&map.motion[usize::from(night)];
        let bank=lib.bytes(&map.pack,name).and_then(Animation::parse).ok().map(Arc::new);
        let model=lib.model(&map.pack,&map.mesh)?;
        let mut scene=Scene::environment(&model,bank.as_deref())?;
        rgsn3::fx::attach(&mut scene,&model,lib,map,night);
        let mut object=self.gpu.upload(scene,bank)?;
        object.light=lib.bytes(&map.pack,&map.light[usize::from(night)]).ok().and_then(|bytes|rgsn3::library::light(&bytes).ok());
        self.area=Some((id,night,object));
        self.seat=None;
        self.seat_probe=None;
        Ok(())
    }
    #[cfg(not(feature="native"))]
    pub fn arrival(&mut self,lib:&Library,atlas:&Atlas,w:&World,restore:bool)->Orbit{
        let id=w.player.area;
        let (_,_,scene)=self.area.as_mut().filter(|(area,_,_)|*area==id).expect("arrival area loaded");
        scene.daylight(&self.gpu.queue,w.hour());
        scene.sample();
        Orbit::enter(w,&atlas.maps[&id],lib.maps[&id].indoors,scene,restore)
    }
    #[cfg(not(feature="native"))]
    pub fn clear_eye(&self,id:u32,focus:Vec3,eye:Vec3)->Vec3{
        let Some((_,_,scene))=self.area.as_ref().filter(|(a,_,_)|*a==id)else{return eye};
        let delta=eye-focus;
        let length=delta.length();
        if length<0.01{return eye}
        let dir=delta/length;
        let reach=unobstructed(scene,focus,dir,length+0.5);
        focus+dir*((reach-0.5).max(reach*0.05).min(length))
    }
    fn actor(&mut self,lib:&Library,i:usize,b:&Appearance)->Result<&mut Object>{
        if self.residents[i].as_ref().is_none_or(|a|!a.compatible(b)){
            let mut object=self.gpu.upload(Scene::with_shapes(lib,&self.ax,b,self.shapes.clone())?,Some(self.ax.clone()))?;
            // Preserve the current animation phase when only the outfit changes.
            if let Some(old)=&self.residents[i]{
                if old.youth.is_none() && old.look.model==b.model {object.motion=old.object.motion;}
            }
            object.apply_style(&self.gpu.queue,b);
            self.residents[i]=Some(Actor{look:b.clone(),object,youth:None,fixed_clothing:false});
        }
        let a=self.residents[i].as_mut().unwrap();
        if a.look!=*b{
            a.object.apply_style(&self.gpu.queue,b);
            a.look=b.clone();
        }
        Ok(&mut a.object)
    }
    /// Load before committing a wardrobe change. A failed upload leaves the
    /// old actor in the cache and the world can still be drawn and saved.
    pub fn prepare_look(&mut self,lib:&Library,i:usize,look:&Appearance)->Result<()>{
        if i>=self.residents.len(){self.residents.resize_with(i+1,||None);}
        self.actor(lib,i,look)?;
        Ok(())
    }
    pub fn draw(&mut self,lib:&Library,view:View<'_>)->Result<()>{
        let View{world:w,nav,camera,preview,player,environment,dt}=view;
        self.visible_residents.clear();
        self.visible_environment=environment;
        self.visible_player=false;
        let p=&w.player;
        let studio=preview.is_some();
        self.show_ground=!studio;
        if self.show_ground{self.sync_ground(lib,w)?;}
        let hug=if studio { None } else { w.hug };
        let area=if studio && lib.maps.contains_key(&4){4}else{p.area};
        if environment{self.load_area(lib,area,!(6.0..18.5).contains(&camera.hour))?;}
        let probe=hug.filter(|h|h.kind.seated()).map(|_|(p.pos,p.yaw));
        if probe!=self.seat_probe{
            self.seat_probe=probe;
            self.seat=probe.and_then(|(feet,angle)|{
                let (_,_,room)=self.area.as_ref().filter(|(id,_,_)|*id==area)?;
                Seat::measure(feet,angle,|o,d|room.pick_surface(o,d).map(|(_,distance)|distance))
            });
        }
        let player_offset=if let Some(seat)=self.seat{seat.root.w_axis.truncate()-p.pos}
            else if let Some(h)=hug.filter(|h|h.reclining){
                let n=&w.residents[h.partner];
                root_offset(nav,&n.who,n.look.width,n.look.height)
            }else{root_offset(nav,p,hug.map_or(1.,|h|w.residents[h.partner].look.width.max(1.)),1.)};
        self.residents.resize_with(w.residents.len(),||None);
        self.clock+=dt;
        let clock=self.clock;
        let speech=self.speech;
        let hands=w.hands.filter(|_|!studio);
        let step=w.hand_link.clip(p.activity);
        let active=|i:usize|{
            let q=&w.residents[i].who;
            if studio{return i==w.selected && !q.is_minor()}
            w.visible_in_play(q) && (player!=PlayerView::DetailOnly || w.residents[i].allows_isolated_detail())
        };
        for (i,n) in w.residents.iter().enumerate(){
            if !active(i){continue}
            if n.who.is_minor(){
                let key=(n.who.family.id,n.who.family.age as u8);
                if self.residents[i].as_ref().and_then(|a|a.youth)!=Some(key){
                    let object=self.gpu.upload(family_pose::child_scene(key.1,key.0),None)?;
                    self.residents[i]=Some(Actor{object,look:Default::default(),youth:Some(key),fixed_clothing:true});
                }
                continue
            }
            let protect=w.fixed_clothing(i);
            let mut covered;
            let b=if protect && (n.look.inner_layer || !n.look.removed_parts.is_empty()){
                covered=n.look.clone();
                covered.inner_layer=false;
                covered.removed_parts.clear();
                &covered
            }else{&n.look};
            self.actor(lib,i,b)?;
            let actor=self.residents[i].as_mut().unwrap();
            actor.fixed_clothing=protect;
            let obj=&mut actor.object;
            let offering=w.social.invite.as_ref().is_some_and(|inv|
                inv.from==i && inv.action==rgsn3::world::Interact::Embrace);
            let (pos,rot,anim)=if let Some(id)=preview{
                (Vec3::new(5.,0.,12.),0.,id)
            }else if w.sleep_partner==Some(i){
                (n.who.pos,n.who.yaw,333)
            }else if offering{
                (n.who.pos,n.who.yaw,408)
            }else{(n.who.pos,n.who.yaw,n.daily_clip(w.minutes,i))};
            let paired = hug.filter(|h| h.partner == i);
            let facing_weight=paired.filter(|h|h.kind.facing_seat()).map(|h|(h.weight()*5.).min(1.));
            // The resident steps forward inside the animation. Align the two
            // roots visually without moving either collision position or save.
            let pos = if let Some(h) = paired {
                let dir = forward(p.yaw);
                let offset = match h.kind {
                    Embrace::Front => dir*(2.12 + 3.65 * b.width),
                    Embrace::Behind => dir*(2.65 + 2.55 * b.width),
                    Embrace::Invited | Embrace::Offered => dir*(2.18 + 2.14 * b.width),
                    Embrace::Seated => {
                        // 167 rests at Y=4.53, 169 at 4.77. Scale the hold
                        // around the cushion, returning to the face pivot
                        // for the authored lean and mouth alignment.
                        let kiss=h.kiss_weight();
                        let lift=(4.53+2.92*kiss)*(1.-b.height)+0.24*(1.-kiss);
                        Vec3::Y.cross(dir)*(0.29+4.77*b.width)+dir*(3.78*b.width-3.75)+Vec3::Y*lift
                    }
                    Embrace::FacingSeat|Embrace::FacingSeatAlt=>{
                        // Base AX 176/185 is the Q80/Q70 entrance reflected
                        // about Z=2.5. Scale around its lap, then the kiss.
                        let kiss=h.kiss_weight();
                        dir*(5.055+(4.25+4.45*kiss)*(b.width-1.))
                            + Vec3::Y.cross(dir)*0.088 + Vec3::Y*((9.3+3.7*kiss)*(1.-b.height))
                    }
                    Embrace::BedFront=>dir*Hug::bed_front_gap(b.width)+Vec3::Y*(2.5*(1.-b.height)),
                    Embrace::BedReply=>dir*(4.52+11.4*(b.width-1.))+Vec3::Y*(3.2*(1.-b.height)),
                    Embrace::WashBack=>-dir*10.3,
                    Embrace::WashFront=>dir*6.0,
                    Embrace::TogetherSoak=>Vec3::Y.cross(dir)*3.8,
                    Embrace::ArmRest | Embrace::SideRest => pos - p.pos,
                };
                let anchor = p.pos + offset;
                // Facing AX already walks the five units in the bank. Get
                // off the side marker before the knees reach the seat.
                pos.lerp(anchor,facing_weight.unwrap_or_else(||h.weight()))
            } else { pos };
            let rot=if let Some(h)=paired.filter(|h|h.kind.facing_seat() || h.kind.bed_pair() || h.kind.bath()){
                let opposite=!matches!(h.kind,Embrace::WashBack|Embrace::TogetherSoak);
                let dir=p.yaw+(if opposite{std::f32::consts::PI}else{0.})-rot;
                rot+dir.sin().atan2(dir.cos())*facing_weight.unwrap_or_else(||(h.weight()*2.5).min(1.))
            }else{rot};
            let pos=pos+if studio{Vec3::ZERO}else if paired.is_some(){player_offset}else{root_offset(nav,&n.who,b.width,b.height)};
            let clip=if hands==Some(i){step}else{anim};
            let desk=rgsn3::sequence::desk_motion(obj.motion.clip);
            if !studio && paired.is_none() && desk && !rgsn3::sequence::desk_motion(clip) && !n.rising_from_desk(){
                // The whole exit can have elapsed in another room or while
                // skipping to morning. Never replay it at a later destination.
                obj.motion.sequence=None;
                obj.motion.tick(clip,0.);
                obj.motion.from=None;
            }
            let motion_dt=if studio || paired.is_some() || desk{dt}
                else if n.who.activity==Activity::Rest && !matches!(obj.motion.clip,120..=129)
                    || matches!(obj.motion.clip,333|335|338|341|343|317|318|319) && clip==1{dt*2.25}
                else{gait_time(obj,clip,pos,dt,true)};
            if let (false,Activity::Exhausted(phase))=(studio,n.who.activity){
                // The world clock owns both one-shot bridges, even if the
                // actor was offscreen. Only AX 330 is a free-running loop.
                obj.motion.sequence=None;
                obj.motion.tick(clip,motion_dt);
                obj.motion.from=None;
                obj.motion.time_override=phase.pose().1.map(|t|{
                    let c=&self.ax.clips[clip];
                    c.start+(c.end-c.start)*t
                });
            }else{actor_motion(obj,clip,paired,motion_dt);}
            let rising=!studio && paired.is_none() && n.rising_from_desk();
            let at_desk=rising && rgsn3::sequence::desk_motion(obj.motion.clip);
            let rot=if rising{
                // A call or conversation can already have changed the
                // desired facing. Turn toward it only once upright.
                let old=yaw(obj.world.z_axis.truncate());
                let diff=rot-old;
                if at_desk{old}else{old+diff.sin().atan2(diff.cos())*(dt*7.).min(1.)}
            }else{rot};
            let pos=if studio || paired.is_some(){pos}
                else if at_desk && obj.motion.clip!=367{obj.world.w_axis.truncate()}
                else{rise_position(obj,pos,motion_dt)};
            obj.world=Mat4::from_scale_rotation_translation(Vec3::new(b.width,b.height,b.width),Quat::from_rotation_y(rot),pos);
            obj.cloth.advance(pos,rot,obj.motion.clip,dt,b.drape);
            let phase=(clock+i as f32*1.49).rem_euclid(3.8+i as f32*0.12);
            let sleepy=matches!(n.who.activity,Activity::Rest|Activity::DeskNap) && !studio && !paired.is_some_and(|h|h.kind.bed_pair());
            obj.face.blink=if sleepy{1.}else{(1.-(phase-2.1).abs()*10.).max(paired.map_or(0.,Hug::kiss_weight))};
            obj.face.mouth=if studio{0.}else{speech.filter(|(j,_)|*j==i).map_or(0.,|(_,value)|value)};
            obj.face.smile=if paired.is_some(){1.}else{(n.friendship/1200.-n.jealousy/1000.).clamp(0.,0.85)};
            if !studio{
                if matches!(n.who.activity,Activity::Exhausted(_)){obj.face.smile=0.;}
                if let Some(s)=w.strike.filter(|s|s.target==i){
                    let impact=s.impact();
                    obj.face.blink=obj.face.blink.max(impact);
                    obj.face.mouth=obj.face.mouth.max(impact*0.38);
                    obj.face.smile=0.;
                }
            }
            let delta=p.pos-pos;
            let turn=yaw(delta)-rot;
            let look=if paired.is_none() && hands!=Some(i) && !studio && delta.length()<26. && turn.cos()>0.2
                && matches!(n.who.activity,Activity::Talk|Activity::Walk|Activity::Run){turn.sin()*0.58}else{0.};
            obj.motion.look+=(look-obj.motion.look)*(dt*7.).min(1.);
            obj.face.gaze=if sleepy{0.}else{obj.motion.look+0.12*(clock*1.35).sin()};
        }
        let mut objects=vec![];
        if let Some((_,_,scene))=self.area.as_mut().filter(|_|environment){
            scene.effects.enabled=self.effects && !studio;
            scene.motion.seconds+=dt;
            scene.daylight(&self.gpu.queue,camera.hour);
            scene.sample();
            if !studio{self.meals.sync(lib,&self.gpu,w,nav,scene)?;}
            objects.push(scene);
        }
        self.player.player_undressed=w.player_undressed;
        self.player.player_detail_hidden=w.player_detail_hidden;
        self.player.marks(&self.gpu.queue,w.player.marks);
        self.player.player_view=if studio || player==PlayerView::Full && camera.eye.distance_squared(p.pos+Vec3::Y*12.)<=9. {
            PlayerView::Hidden
        }else{player};
        let show_player=self.player.player_view!=PlayerView::Hidden;
        if show_player || hug.is_some() || hands.is_some() || w.strike.is_some() || p.activity==Activity::Rest
            || matches!(self.player.motion.clip,305|14) {
            let pos=p.pos+player_offset;
            let clip=if hands.is_some(){step}else{p.activity.clip(true)};
            let motion_dt=if hug.is_none(){gait_time(&self.player,clip,pos,dt,false)}else{dt};
            if let Some(t)=p.jump_phase(){
                // Isolate the airborne part of the stride, not a running
                // loop in midair. Landing blends back into the live gait.
                self.player.motion.sequence=None;
                self.player.motion.tick(3,dt);
                let c=&self.player.bank.as_ref().unwrap().clips[3];
                self.player.motion.time_override=Some(c.start+(c.end-c.start)*(0.27+t*0.45));
            }else{actor_motion(&mut self.player,clip,hug,motion_dt);}
            let pos=rise_position(&self.player,pos,motion_dt);
            self.player.world=Mat4::from_rotation_translation(Quat::from_rotation_y(p.yaw),pos);
            self.player.sample();
        }
        for (i,n) in self.residents.iter_mut().enumerate(){
            if let Some(a)=n.as_mut().filter(|a|active(i) && a.youth.is_none()){
                a.object.preview_unclothed=studio && !a.fixed_clothing && self.preview_body;
                a.object.marks(&self.gpu.queue,if a.fixed_clothing{Default::default()}else{w.residents[i].who.marks});
                a.object.sample();
                if let Some(strike)=w.strike.filter(|s|!studio && s.target==i){
                    spar_pose::pose(strike,&mut self.player.rig,&mut a.object.rig);
                }
                if let Some(h) = hug.filter(|h| h.partner == i) {
                    self.player.rig.align_embrace(&mut a.object.rig, h, a.look.height, forward(p.yaw));
                    if let Some(seat)=self.seat{
                        a.object.rig.support_seat(seat.rim,forward(p.yaw),false);
                        self.player.rig.support_seat(seat.rim,forward(p.yaw),true);
                    }
                } else if hands == Some(i) {
                    self.player.rig.align_hands(&mut a.object.rig, w.hand_link.progress(), forward(p.yaw));
                }
            }
        }
        // Cradle after sampling the mother's XA skeleton and before borrowing
        // the draw list. Children never share a body, outfit or clip bank with AX.
        for (i,n) in w.residents.iter().enumerate(){
            let q=&n.who;
            if !q.is_minor() || !active(i){continue}
            let age=q.family.age as u8;
            let mother=w.carried_by(i);
            let feeding=mother.is_some() && w.feeding(i);
            let world=if let Some(j)=mother{
                let m=&mut self.residents[j].as_mut().unwrap().object;
                family_pose::cradle(m,clock,feeding,age)
            }else{
                Mat4::from_rotation_translation(Quat::from_rotation_y(q.yaw),q.pos)
            };
            let obj=&mut self.residents[i].as_mut().unwrap().object;
            family_pose::pose_child(obj,age,world,q.activity,clock,mother.is_some(),feeding);
        }
        #[cfg(not(feature="native"))]
        let contact=|p:&Person|{
            (environment && !studio && matches!(p.activity,Activity::Idle|Activity::Walk|Activity::Run|Activity::Talk|Activity::Hand))
                .then_some(p.pos.y)
        };
        for (i,a) in self.residents.iter_mut().enumerate(){
            if let Some(a)=a.as_mut().filter(|_|active(i)){
                self.visible_residents.push(i);
                #[cfg(not(feature="native"))]
                {a.object.footprint_y=contact(&w.residents[i].who);}
                objects.push(&mut a.object);
            }
        }
        if self.show_ground{objects.extend(self.ground.values_mut().map(|p|&mut p.object));}
        if !studio && environment{objects.extend(self.meals.visible());}
        self.visible_player=show_player;
        if show_player {
            #[cfg(not(feature="native"))]
            {self.player.footprint_y=contact(p);}
            objects.push(&mut self.player);
        }
        self.gpu.draw_posed(camera,&mut objects);
        Ok(())
    }
}

