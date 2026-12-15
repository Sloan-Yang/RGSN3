//! Shared pose, surface and picking state. Desktop draws to a texture; the
//! engine build publishes geometry and pose changes to the host's scene.
use crate::{error, Result, rig::{Rig,Motion,Part}, scene::{Point,Scene,Surface,Pass},xa::Animation};
#[cfg(feature = "native")]
use crate::scene::detail;
use bytemuck::{Pod,Zeroable};
use glam::{Mat4,Vec3};
use std::{cell::RefCell,collections::HashMap,ops::Range,sync::Arc};
#[cfg(feature = "native")]
use std::borrow::Cow;
#[cfg(feature = "native")]
use wgpu::{self as w,util::DeviceExt};
#[cfg(feature = "native")]
pub use wgpu::{Buffer as VertexBuffer, Queue};
#[cfg(not(feature = "native"))]
mod stream;
#[cfg(not(feature = "native"))]
pub use stream::*;

#[cfg(feature = "native")]
pub(crate) fn write_points(queue:&Queue,buffer:&VertexBuffer,offset:usize,points:&[Point]){
    queue.write_buffer(buffer,(offset*std::mem::size_of::<Point>()) as u64,bytemuck::cast_slice(points));
}
use image::RgbaImage;

pub mod contact;
pub(crate) mod jets;

#[cfg(feature = "native")]
const COLOR:w::TextureFormat=w::TextureFormat::Rgba8Unorm;
#[cfg(feature = "native")]
const DEPTH:w::TextureFormat=w::TextureFormat::Depth32Float;
#[cfg(feature = "native")]
const SAMPLES:u32=4;

#[derive(Clone,Copy,Debug)]
pub struct Camera {
    pub eye:Vec3,
    pub focus:Vec3,
    pub fov:f32,
    pub hour:f32,
    pub inside:bool,
}
impl Camera{
    pub fn vp(&self,aspect:f32)->Mat4{
        Mat4::perspective_lh(self.fov.to_radians(),aspect,0.12,8000.)
            *Mat4::look_at_lh(self.eye,self.focus,Vec3::Y)
    }
    /// Convert a normalized 0..1 viewport position to a world-space ray using
    /// exactly the same left-handed camera as the render pass.
    pub fn ray(&self,at:glam::Vec2,aspect:f32)->(Vec3,Vec3){
        let half=(self.fov.to_radians()*0.5).tan();
        let local=Vec3::new((at.x*2.-1.)*aspect*half,(1.-at.y*2.)*half,1.);
        let view=Mat4::look_at_lh(self.eye,self.focus,Vec3::Y).inverse();
        (self.eye,view.transform_vector3(local).normalize())
    }
    pub fn screen(&self,p:Vec3,aspect:f32)->Option<glam::Vec2>{
        let q=self.vp(aspect)*p.extend(1.);
        if q.w<=0.1{return None}
        let v=q.truncate()/q.w;
        if v.x.abs()>1. || v.y.abs()>1. || !(0.0..1.0).contains(&v.z){return None}
        Some(glam::Vec2::new(v.x+1.,1.-v.y)*0.5)
    }
    /// The tour compares readback pixels to the same UNORM clear color as draw().
    pub fn clear_rgb(&self)->[u8;3]{
        let [r,g,b,_]=self.data(1.).fog;
        [r,g,b].map(|v|(v*255.).round() as u8)
    }
    fn data(&self,aspect:f32)->Uniform{
        let sun=(((self.hour-6.)/12.*std::f32::consts::PI).sin()*2.2+0.45).clamp(0.,1.);
        let golden=(((self.hour-17.8).abs()*-0.5)+1.).clamp(0.,1.);
        let night=if self.inside{Vec3::new(0.89,0.80,0.76)}else{Vec3::new(0.41,0.48,0.69)};
        let tint=night.lerp(Vec3::ONE,sun).lerp(Vec3::new(1.08,0.815,0.69),golden*0.76);
        Uniform{vp:self.vp(aspect).to_cols_array(),eye:self.eye.extend(1.).to_array(),
            daylight:tint.extend(sun).to_array(),
            fog:(tint*Vec3::new(0.74,0.85,0.97)).extend(if self.inside{850.}else{3100.}).to_array(),
            key:[0.4,0.78,0.52,0.],emitters:[[0.;4];4],radiance:[[0.;4];4],contact_light:[[0.;4];2]}
    }
}
#[repr(C)]
#[derive(Clone,Copy,Pod,Zeroable)]
struct Uniform{vp:[f32;16],eye:[f32;4],daylight:[f32;4],fog:[f32;4],key:[f32;4],emitters:[[f32;4];4],radiance:[[f32;4];4],contact_light:[[f32;4];2]}

const PICK_BLOCK:usize=128*3;
#[derive(Clone,Copy)]
struct Bounds{min:Vec3,max:Vec3}
impl Bounds{
    fn empty()->Self{Self{min:Vec3::splat(f32::INFINITY),max:Vec3::splat(f32::NEG_INFINITY)}}
    fn include(&mut self,p:Vec3){self.min=self.min.min(p);self.max=self.max.max(p);}
    fn transformed(self,m:Mat4)->Self{
        let center=m.transform_point3((self.min+self.max)*0.5);
        let half=(self.max-self.min)*0.5;
        let extent=m.x_axis.truncate().abs()*half.x+m.y_axis.truncate().abs()*half.y+m.z_axis.truncate().abs()*half.z;
        Self{min:center-extent,max:center+extent}
    }
    fn hit(self,origin:Vec3,direction:Vec3,limit:f32)->bool{
        let mut near=0.0_f32;let mut far=limit;
        for axis in 0..3{
            if direction[axis]==0.{
                if origin[axis]<self.min[axis] || origin[axis]>self.max[axis]{return false}
            }else{
                let a=(self.min[axis]-origin[axis])/direction[axis];
                let b=(self.max[axis]-origin[axis])/direction[axis];
                near=near.max(a.min(b));far=far.min(a.max(b));
                if far<near{return false}
            }
        }
        far>0.
    }
}
struct PickBone{index:usize,bounds:Bounds,matrix:Mat4}
struct PickCache{
    bones:Vec<PickBone>,
    inputs:Vec<[f32;3]>,
    positions:Vec<Vec3>,
    blocks:Vec<Bounds>,
    bounds:Bounds,
    deformation:Bounds,
    dirty:bool,
}
struct PickMesh{
    draw:usize,
    offset:usize,
    vertices:Arc<Vec<Point>>,
    indices:Arc<Vec<u32>>,
    texture:Arc<RgbaImage>,
    cache:RefCell<PickCache>,
}
impl PickMesh{
    fn new(draw:usize,offset:usize,vertices:Vec<Point>,indices:Vec<u32>,texture:Arc<RgbaImage>,deformed:bool)->Self{
        let mut bounds=HashMap::new();
        for point in &vertices{
            for (index,weight) in point.indices.into_iter().zip(point.weights){
                if weight!=0.{
                    bounds.entry(index as usize).or_insert_with(Bounds::empty).include(Vec3::from_array(point.position));
                }
            }
        }
        let bones=bounds.into_iter().map(|(index,bounds)|PickBone{index,bounds,matrix:Mat4::ZERO}).collect();
        let cache=PickCache{bones,inputs:if deformed{vertices.iter().map(|p|p.position).collect()}else{vec![]},
            positions:vec![Vec3::ZERO;vertices.len()],blocks:vec![Bounds::empty();indices.len().div_ceil(PICK_BLOCK)],
            bounds:Bounds::empty(),deformation:Bounds{min:Vec3::ZERO,max:Vec3::ZERO},dirty:true};
        Self{draw,offset,vertices:Arc::new(vertices),indices:Arc::new(indices),texture,cache:RefCell::new(cache)}
    }
    fn pick(&self,origin:Vec3,direction:Vec3,limit:f32,matrices:&[Mat4],deformed:Option<&[Point]>,surface:Surface)->Option<(f32,Vec3)>{
        let points=deformed.unwrap_or(&self.vertices);
        let mut cache=self.cache.borrow_mut();
        let changed=deformed.is_some() && cache.inputs.iter().zip(points).any(|(a,b)|*a!=b.position);
        if changed{
            let mut deformation=Bounds::empty();
            for ((old,p),base) in cache.inputs.iter_mut().zip(points).zip(self.vertices.iter()){
                *old=p.position;
                deformation.include(Vec3::from_array(p.position)-Vec3::from_array(base.position));
            }
            cache.deformation=deformation;
        }
        let moved=cache.bones.iter().any(|b|b.matrix!=matrices[b.index]);
        if changed || moved || cache.bounds.min.x==f32::INFINITY{
            let mut bounds=Bounds::empty();
            let deformation=cache.deformation;
            for bone in &mut cache.bones{
                bone.matrix=matrices[bone.index];
                let b=Bounds{min:bone.bounds.min+deformation.min,max:bone.bounds.max+deformation.max}.transformed(bone.matrix);
                bounds.include(b.min);bounds.include(b.max);
            }
            cache.bounds=bounds;cache.dirty=true;
        }
        // Positive normalized skin weights make the union of transformed bone
        // boxes conservative, without skinning every vertex of a missed mesh.
        if !cache.bounds.hit(origin,direction,limit){return None}
        if cache.dirty{
            for (out,p) in cache.positions.iter_mut().zip(points){
                *out=skin_position(p,matrices);
            }
            let PickCache{positions,blocks,..}=&mut *cache;
            for (bounds,indices) in blocks.iter_mut().zip(self.indices.chunks(PICK_BLOCK)){
                *bounds=Bounds::empty();
                for &i in indices{bounds.include(positions[i as usize]);}
            }
            cache.dirty=false;
        }
        let mut best=limit;
        let mut hit=None;
        for (bounds,indices) in cache.blocks.iter().zip(self.indices.chunks(PICK_BLOCK)){
            if !bounds.hit(origin,direction,best){continue}
            for tri in indices.chunks_exact(3){
                let [a,b,c]=[tri[0] as usize,tri[1] as usize,tri[2] as usize];
                let Some((distance,u,v))=pick_triangle(origin,direction,cache.positions[a],cache.positions[b],cache.positions[c])else{continue};
                if distance>=best{continue}
                let uv=glam::Vec2::from_array(points[a].uv)*(1.-u-v)
                    +glam::Vec2::from_array(points[b].uv)*u+glam::Vec2::from_array(points[c].uv)*v;
                if !visible_alpha(&self.texture,uv,surface){continue}
                // These are the same pre-skin vertex inputs as Fragment.rest.
                best=distance;
                hit=Some((a,b,c,u,v));
            }
        }
        hit.map(|(a,b,c,u,v)|(best,Vec3::from_array(points[a].position)*(1.-u-v)
            +Vec3::from_array(points[b].position)*u+Vec3::from_array(points[c].position)*v))
    }
}
fn skin_position(point:&Point,matrices:&[Mat4])->Vec3{
    point.indices.into_iter().zip(point.weights).filter(|(_,w)|*w!=0.)
        .map(|(i,w)|(matrices[i as usize]*Vec3::from_array(point.position).extend(1.)).truncate()*w).sum()
}
fn visible_alpha(texture:&RgbaImage,uv:glam::Vec2,surface:Surface)->bool{
    // Match the repeat/linear sampler at the base level, including texel-center
    // offsets. A ray has no pixel footprint from which to select a mip level.
    let (width,height)=texture.dimensions();
    let x=uv.x.rem_euclid(1.)*width as f32-0.5;
    let y=uv.y.rem_euclid(1.)*height as f32-0.5;
    let (ix,iy)=(x.floor() as i64,y.floor() as i64);
    let alpha=|dx:i64,dy:i64|texture.get_pixel((ix+dx).rem_euclid(width as i64) as u32,(iy+dy).rem_euclid(height as i64) as u32)[3] as f32/255.;
    let (fx,fy)=(x-x.floor(),y-y.floor());
    let a=(alpha(0,0)*(1.-fx)+alpha(1,0)*fx)*(1.-fy)+(alpha(0,1)*(1.-fx)+alpha(1,1)*fx)*fy;
    a*surface.color[3]>=0.035 && !(surface.color[3]>0.96 && a<0.43 && surface.params[1]<1.5)
}
fn solid_surface(pass:Pass,surface:Surface)->bool{
    matches!(pass,Pass::Opaque|Pass::Glass) && surface.params[0]==0.
}
fn part_visible(part:Part,style:Option<&crate::world::Appearance>,player_body:bool,detail_hidden:bool)->bool{
    match part{
        Part::PlayerBody=>player_body,
        Part::PlayerDetail=>player_body && !detail_hidden,
        Part::PlayerOutfit=>!player_body,
        Part::Clothing(slot)=>style.is_none_or(|s|s.shows(slot)),
        _=>true,
    }
}
fn clothing_hit(hit:Option<(Part,f32)>)->Option<(u16,f32)>{
    match hit{Some((Part::Clothing(slot),distance))=>Some((slot,distance)),_=>None}
}
struct PickSurface<'a>{
    part:Part,
    mesh:&'a PickMesh,
    deformed:Option<&'a [Point]>,
    surface:Surface,
}
fn pick_surfaces<'a>(origin:Vec3,direction:Vec3,matrices:&[Mat4],surfaces:impl IntoIterator<Item=PickSurface<'a>>)->Option<(Part,f32)>{
    if !origin.is_finite() || !direction.is_finite(){return None}
    let direction=direction.normalize_or_zero();
    if direction==Vec3::ZERO{return None}
    let mut best:Option<(Part,f32)>=None;
    for s in surfaces{
        if let Some((distance,_))=s.mesh.pick(origin,direction,best.map_or(f32::INFINITY,|(_,d)|d),matrices,s.deformed,s.surface){
            best=Some((s.part,distance));
        }
    }
    best
}

// Wetness, daylight and effect updates write only the Surface prefix. Optional
// skin pigments can change independently of both the pose and skin response.
#[cfg(feature = "native")]
#[repr(C)]
#[derive(Clone,Copy,Pod,Zeroable)]
struct Material{
    surface:Surface,
    tints:[[f32;4];2],
    rect:[f32;4],
    layer:u32,
    origin:u32,
    marks:u32,
    player_detail:u32,
}

// One storage buffer for the actor, shared by all its body draws. No
// per-material site array or per-frame writes to unmarked scenery.
#[cfg(feature = "native")]
#[repr(C)]
#[derive(Clone,Copy,Pod,Zeroable)]
struct Stamp{
    rest:[f32;3],
    wet:f32,
    radius:f32,
    lean:f32,
    run:f32,
    side:f32,
}
#[cfg(feature = "native")]
impl Stamp{
    fn new(spot:crate::intimacy::Spot)->Self{
        let p=spot.rest();
        // Stable variation in bind space, including across save/load and poses.
        let seed=p.dot(Vec3::new(13.27,5.11,9.83)).abs();
        Self{rest:p.to_array(),wet:spot.wet(),
            radius:0.089+0.018*spot.size() as f32+0.013*seed.fract(),
            lean:0.34*((seed*3.91).fract()-0.5),run:1.7+1.5*(seed*7.07).fract(),
            side:if seed.fract()<0.5{-1.}else{1.}}
    }
}
#[cfg(feature = "native")]
struct StampLayer{
    buffer:w::Buffer,
    last:crate::intimacy::Spots,
}
#[cfg(feature = "native")]
impl StampLayer{
    fn update(&mut self,queue:&w::Queue,spots:&crate::intimacy::Spots){
        let active=spots.active();
        if active.is_empty() || self.last.active()==active{return}
        let mut data=[Stamp::zeroed();crate::intimacy::MAX_SPOTS];
        for (dst,&spot) in data.iter_mut().zip(active){*dst=Stamp::new(spot);}
        queue.write_buffer(&self.buffer,0,bytemuck::cast_slice(&data[..active.len()]));
        self.last=*spots;
    }
}

struct Draw{
    pass:Pass,
    range:Range<u32>,
    #[cfg(feature = "native")]
    group:w::BindGroup,
    #[cfg(feature = "native")]
    pub material:w::Buffer,
    pub surface:Surface,
    rendered_surface:Surface,
    #[cfg(feature = "native")]
    detail:Option<detail::Kind>,
    skin:bool,
    pub part:Part,
    pub name:String,
}
fn is_skin(part:Part,name:&str)->bool{
    if part!=Part::Head{return part==Part::Body}
    name.as_bytes().windows(3).any(|k|k.eq_ignore_ascii_case(b"kao")) ||
        name.as_bytes().windows(4).any(|k|k.eq_ignore_ascii_case(b"mimi"))
}
impl Draw{
    fn set_surface(&mut self,_queue:&Queue,surface:Surface){
        if self.rendered_surface.color==surface.color && self.rendered_surface.params==surface.params{return}
        self.rendered_surface=surface;
        #[cfg(feature = "native")]
        _queue.write_buffer(&self.material,0,bytemuck::bytes_of(&surface));
    }
    fn tinted(&self,tint:[f32;3])->Surface{
        let mut surface=self.surface;
        for (c,k) in surface.color.iter_mut().zip(tint){*c*=k.clamp(0.,4.);}
        surface
    }
}

/// Transient camera choice. The normal outfit and detail preference are saved
/// separately, so isolating a layer never undresses the player or drops clothes.
#[derive(Clone,Copy,Debug,Default,Eq,PartialEq)]
pub enum PlayerView { #[default] Full, Hidden, DetailOnly }

impl PlayerView {
    pub fn toggle_body(&mut self) {
        *self=if *self==Self::Full {Self::Hidden} else {Self::Full};
    }
    pub fn toggle_detail(&mut self,hidden:&mut bool) {
        match self {
            Self::Full=>*hidden=!*hidden,
            Self::Hidden=>*self=Self::DetailOnly,
            Self::DetailOnly=>*self=Self::Hidden,
        }
    }
}

pub struct Object{
    pub player_view:PlayerView,
    pub player_undressed:bool,
    pub player_detail_hidden:bool,
    pub preview_unclothed:bool,
    has_player_body:bool,
    contact_light:[[f32;4];2],
    #[cfg(feature = "native")]
    surface_marks:u32,
    #[cfg(feature = "native")]
    stamps:Option<Box<StampLayer>>,
    pub rig:Rig,
    pub face:crate::expression::Pose,
    pub cloth:crate::cloth::Cloth,
    pub effects:crate::fx::Effects,
    pub light:Option<Vec<crate::library::Light>>,
    expression:crate::expression::FaceStream,
    style:Option<crate::world::Appearance>,
    pub motion:Motion,
    pub bank:Option<Arc<Animation>>,
    pub world:Mat4,
    #[cfg(feature = "native")]
    palette:w::Buffer,
    #[cfg(feature = "native")]
    group:w::BindGroup,
    vertices:VertexBuffer,
    #[cfg(feature = "native")]
    indices:w::Buffer,
    #[cfg(not(feature = "native"))]
    index_count:usize,
    #[cfg(not(feature = "native"))]
    pub(crate) footprint_y:Option<f32>,
    draws:Vec<Draw>,
    pick_meshes:Vec<PickMesh>,
}
fn pick_triangle(origin:Vec3,direction:Vec3,a:Vec3,b:Vec3,c:Vec3)->Option<(f32,f32,f32)>{
    let e1=b-a;let e2=c-a;let p=direction.cross(e2);let det=e1.dot(p);
    // The render pipeline uses clockwise front faces and back-face culling.
    if det<=0.000001{return None}
    let inv=1./det;let s=origin-a;let u=s.dot(p)*inv;
    if !(0.0..=1.).contains(&u){return None}
    let q=s.cross(e1);let v=direction.dot(q)*inv;
    if v<0.||u+v>1.{return None}
    let t=e2.dot(q)*inv;(t>0.000001).then_some((t,u,v))
}

impl Object{
    fn index_capacity(&self)->usize {
        #[cfg(feature = "native")]
        {self.indices.size() as usize / std::mem::size_of::<u32>()}
        #[cfg(not(feature = "native"))]
        {self.index_count}
    }
    pub fn can_switch_player_outfit(&self)->bool{self.has_player_body}
    pub fn draws_player_body(&self)->bool{self.player_view==PlayerView::Full && self.has_player_body && self.player_undressed}
    pub fn draws_player_detail(&self)->bool{
        self.visible(Part::PlayerDetail) && self.draws.iter().any(|d|d.part==Part::PlayerDetail)
    }
    fn visible(&self,part:Part)->bool{
        match self.player_view {
            PlayerView::Hidden=>false,
            PlayerView::DetailOnly=>part==Part::PlayerDetail,
            PlayerView::Full=>!(self.preview_unclothed && matches!(part,Part::Clothing(_))) &&
                part_visible(part,self.style.as_ref(),self.draws_player_body(),self.player_detail_hidden),
        }
    }
    /// Marks belong to skin, not outfits. Persist across tint, expression and
    /// wetness updates, including when the marked draw is currently hidden.
    #[cfg(feature = "native")]
    pub fn marks(&mut self,queue:&w::Queue,marks:crate::intimacy::Marks){
        let legacy=u32::from(marks.blood) | (u32::from(marks.fluid)<<1) | (u32::from(marks.outside)<<2);
        let mut bits=legacy;
        if let Some(layer)=&mut self.stamps{
            layer.update(queue,&marks.spots);
            bits|=(marks.deposits() as u32)<<3;
        }
        if self.surface_marks==bits{return}
        self.surface_marks=bits;
        for d in &self.draws{
            let flags=match d.part{Part::Body=>bits,Part::PlayerDetail=>legacy,_=>continue};
            queue.write_buffer(&d.material,std::mem::offset_of!(Material,marks) as u64,bytemuck::bytes_of(&flags));
        }
    }
    pub fn sample(&mut self) {
        self.rig.update(self.bank.as_deref(), self.motion, self.world);
    }
    /// Nearest visible, front-facing solid surface in the current sampled pose.
    /// Distance is in world units (direction is normalized here). Body, player,
    /// hair and environment surfaces block clothes; shadow/light/effect draws
    /// do not. Cloth and facial inputs are those last submitted for rendering.
    /// No allocations occur during picking. Compare hits across all objects
    /// before treating Part::Clothing as a target.
    pub fn pick_surface(&self,origin:Vec3,direction:Vec3)->Option<(Part,f32)>{
        let surfaces=self.pick_meshes.iter().filter_map(|mesh|{
            let draw=&self.draws[mesh.draw];
            if !self.visible(draw.part){return None}
            let deformed=if draw.part==Part::Head{
                let start=mesh.offset-self.expression.offset;
                Some(&self.expression.rendered_points()[start..start+mesh.vertices.len()])
            }else{self.cloth.rendered_points(mesh.offset)};
            Some(PickSurface{part:draw.part,mesh,deformed,surface:draw.rendered_surface})
        });
        pick_surfaces(origin,direction,&self.rig.matrices,surfaces)
    }
    /// Convenience for a single object; never selects clothes behind its body.
    pub fn pick_clothing(&self,origin:Vec3,direction:Vec3)->Option<(u16,f32)>{
        clothing_hit(self.pick_surface(origin,direction))
    }

    pub fn daylight(&mut self,queue:&Queue,hour:f32){
        let Some(bank)=self.bank.as_ref()else{return};
        // The sunset keys occur around 260, midnight around 500.
        let time=10.+990.*(hour+12.).rem_euclid(24.)/24.;
        self.motion.time_override=Some(time);
        for d in &mut self.draws{
            if let Some(c)=bank.color(&d.name,time){
                let mut surface=d.surface;
                surface.color=(c.truncate()*1.19).min(Vec3::ONE).extend(c.w).to_array();
                d.set_surface(queue,surface);
            }
        }
    }
    pub(crate) fn write_effect_points(&self,queue:&Queue,points:&[Point]){
        write_points(queue,&self.vertices,0,points);
    }
    pub(crate) fn write_effect_color(&mut self,queue:&Queue,color:glam::Vec4){
        for d in &mut self.draws{
            d.set_surface(queue,Surface{color:color.to_array(),..d.surface});
        }
    }
    /// Rebuild from the untinted source, never from the last wet frame. Alpha,
    /// cutouts, clothes, eyes and hair keep their original material response.
    pub fn skin_response(&mut self,queue:&Queue,wet:f32,flush:f32){
        let Some(style)=&self.style else{return};
        let step=|v:f32|(v.clamp(0.,1.)*64.).round()/64.;
        let (wet,flush)=(step(wet),step(flush));
        for d in self.draws.iter_mut().filter(|d|d.skin){
            let mut s=d.tinted(style.skin);
            let face=d.part==Part::Head;
            let shine=wet*if face{0.6}else{1.};
            s.params[2]+=(0.92-s.params[2])*shine;
            s.params[3]+=(38.-s.params[3])*shine;
            let heat=flush*if face{1.}else{0.55};
            s.color[0]*=1.+0.055*heat;
            s.color[1]*=1.-0.14*heat;
            s.color[2]*=1.-0.12*heat;
            d.set_surface(queue,s);
        }
    }
    pub fn apply_style(&mut self,queue:&Queue,look:&crate::world::Appearance){
        self.expression.invalidate();
        self.rig.head_scale=Some(look.head_scale.clamp(0.85,1.15));
        for d in &mut self.draws{
            let tint=match d.part{
                Part::Hair=>look.hair,
                Part::Head if d.name.to_ascii_lowercase().contains("hitomi")=>look.eyes,
                _ if d.skin=>look.skin,
                Part::Clothing(slot)=>match look.clothing_tint(slot){Some(t)=>t,None=>continue},
                _=>continue,
            };
            d.set_surface(queue,d.tinted(tint));
            #[cfg(feature = "native")]
            if let Some(kind)=d.detail{
                let pigment=kind.tints(&look.body);
                if self.style.as_ref().is_none_or(|old|kind.tints(&old.body)!=pigment){
                    queue.write_buffer(&d.material,std::mem::offset_of!(Material,tints) as u64,bytemuck::bytes_of(&pigment));
                }
            }
        }
        self.style=Some(look.clone());
    }
}
#[cfg(feature = "native")]
struct Target{
    size:[u32;2],
    texture:w::Texture,
    resolved:w::TextureView,
    sampled:w::TextureView,
    color:w::TextureView,
    depth:w::TextureView,
}
#[cfg(feature = "native")]
pub struct Renderer{
    pub device:w::Device,
    pub queue:w::Queue,
    camera:w::Buffer,
    group:w::BindGroup,
    poses:w::BindGroupLayout,
    materials:w::BindGroupLayout,
    empty_storage:w::Buffer,
    pipelines:[w::RenderPipeline;4],
    sampler:w::Sampler,
    target:Target,
}


#[cfg(feature = "native")]
impl Target{
    fn new(device:&w::Device,size:[u32;2])->Self{
        let make=|label,format,sample_count,usage|device.create_texture(&w::TextureDescriptor{
            label:Some(label),size:w::Extent3d{width:size[0],height:size[1],depth_or_array_layers:1},
            mip_level_count:1,sample_count,dimension:w::TextureDimension::D2,format,usage,
            view_formats:if sample_count==1{&[w::TextureFormat::Rgba8UnormSrgb]}else{&[]}
        });
        let output=w::TextureUsages::RENDER_ATTACHMENT;
        let texture=make("viewport",COLOR,1,output|w::TextureUsages::TEXTURE_BINDING|w::TextureUsages::COPY_SRC);
        let resolved=texture.create_view(&Default::default());
        // Legacy diffuse values are already in display space. The UI compositor
        // expects sRGB textures and performs the final gamma conversion itself.
        let sampled=texture.create_view(&w::TextureViewDescriptor{
            format:Some(w::TextureFormat::Rgba8UnormSrgb),..Default::default()
        });
        let color=make("color MSAA",COLOR,SAMPLES,output).create_view(&Default::default());
        let depth=make("depth",DEPTH,SAMPLES,output).create_view(&Default::default());
        Self{size,texture,resolved,sampled,color,depth}
    }
}
#[cfg(feature = "native")]
fn buffer_entry(binding:u32,ty:w::BufferBindingType,visibility:w::ShaderStages)->w::BindGroupLayoutEntry{
    w::BindGroupLayoutEntry{binding,visibility,ty:w::BindingType::Buffer{ty,has_dynamic_offset:false,min_binding_size:None},count:None}
}

#[cfg(feature = "native")]
impl Renderer{
    pub fn offscreen(size:[u32;2])->Result<Self>{
        let instance=w::Instance::new(&w::InstanceDescriptor::default());
        let adapter=pollster::block_on(instance.request_adapter(&w::RequestAdapterOptions{
            power_preference:w::PowerPreference::HighPerformance,..Default::default()
        })).ok_or_else(||error("未找到支持 wgpu 的显卡"))?;
        let info=adapter.get_info();
        println!("GPU · {} ({:?})",info.name,info.backend);
        let (device,queue)=pollster::block_on(adapter.request_device(&w::DeviceDescriptor::default(),None))?;
        Ok(Self::new(device,queue,size))
    }
    pub fn new(device:w::Device,queue:w::Queue,size:[u32;2])->Self{
        let layout=|label,entries:&[w::BindGroupLayoutEntry]|device.create_bind_group_layout(&w::BindGroupLayoutDescriptor{label:Some(label),entries});
        let camera_layout=layout("camera",&[buffer_entry(0,w::BufferBindingType::Uniform,w::ShaderStages::VERTEX_FRAGMENT)]);
        let poses=layout("skin",&[
            buffer_entry(0,w::BufferBindingType::Storage{read_only:true},w::ShaderStages::VERTEX),
            buffer_entry(1,w::BufferBindingType::Storage{read_only:true},w::ShaderStages::FRAGMENT),
        ]);
        let image_entry=|binding|w::BindGroupLayoutEntry{binding,visibility:w::ShaderStages::FRAGMENT,
            ty:w::BindingType::Texture{sample_type:w::TextureSampleType::Float{filterable:true},view_dimension:w::TextureViewDimension::D2,multisampled:false},count:None};
        let materials=layout("materials",&[
            image_entry(0),
            w::BindGroupLayoutEntry{binding:1,visibility:w::ShaderStages::FRAGMENT,
                ty:w::BindingType::Sampler(w::SamplerBindingType::Filtering),count:None},
            buffer_entry(2,w::BufferBindingType::Uniform,w::ShaderStages::VERTEX_FRAGMENT),
            image_entry(3),
            buffer_entry(4,w::BufferBindingType::Storage{read_only:true},w::ShaderStages::VERTEX),
        ]);
        let empty_storage=device.create_buffer(&w::BufferDescriptor{label:Some("unused overlay data"),
            size:std::mem::size_of::<Stamp>() as u64,usage:w::BufferUsages::STORAGE,mapped_at_creation:false});


        let shader=device.create_shader_module(w::ShaderModuleDescriptor{
            label:Some("scene.wgsl"),source:w::ShaderSource::Wgsl(Cow::Borrowed(include_str!("game.wgsl")))
        });
        let pipeline_layout=device.create_pipeline_layout(&w::PipelineLayoutDescriptor{
            label:None,bind_group_layouts:&[&camera_layout,&poses,&materials],push_constant_ranges:&[]
        });
        let pipelines=std::array::from_fn(|i|{
            let opaque=i==Pass::Opaque as usize;
            let blend=if i==Pass::Light as usize{
                w::BlendState{color:w::BlendComponent{src_factor:w::BlendFactor::SrcAlpha,dst_factor:w::BlendFactor::One,operation:w::BlendOperation::Add},alpha:w::BlendComponent::OVER}
            }else{w::BlendState::ALPHA_BLENDING};
            device.create_render_pipeline(&w::RenderPipelineDescriptor{
                label:Some("scene"),
                layout:Some(&pipeline_layout),
                vertex:w::VertexState{module:&shader,entry_point:Some("vertex"),compilation_options:Default::default(),
                    buffers:&[w::VertexBufferLayout{array_stride:std::mem::size_of::<Point>() as u64,
                    step_mode:w::VertexStepMode::Vertex,
                    attributes:&w::vertex_attr_array![0=>Float32x3,1=>Float32x3,2=>Float32x2,3=>Uint32x4,4=>Float32x4]}]},
                primitive:w::PrimitiveState{front_face:w::FrontFace::Cw,cull_mode:Some(w::Face::Back),..Default::default()},
                depth_stencil:Some(w::DepthStencilState{
                    format:DEPTH,depth_write_enabled:opaque,depth_compare:w::CompareFunction::LessEqual,
                    stencil:Default::default(),bias:Default::default()
                }),
                multisample:w::MultisampleState{count:SAMPLES,mask:!0,alpha_to_coverage_enabled:opaque},
                fragment:Some(w::FragmentState{module:&shader,entry_point:Some("fragment"),compilation_options:Default::default(),
                    targets:&[Some(w::ColorTargetState{format:COLOR,blend:if opaque{None}else{Some(blend)},write_mask:w::ColorWrites::ALL})]}),
                multiview:None,cache:None,
            })
        });
        let camera=device.create_buffer(&w::BufferDescriptor{label:Some("camera"),size:std::mem::size_of::<Uniform>() as u64,
            usage:w::BufferUsages::UNIFORM|w::BufferUsages::COPY_DST,mapped_at_creation:false});
        let group=device.create_bind_group(&w::BindGroupDescriptor{label:Some("camera"),layout:&camera_layout,
            entries:&[w::BindGroupEntry{binding:0,resource:camera.as_entire_binding()}]});
        let sampler=device.create_sampler(&w::SamplerDescriptor{
            address_mode_u:w::AddressMode::Repeat,address_mode_v:w::AddressMode::Repeat,
            mag_filter:w::FilterMode::Linear,min_filter:w::FilterMode::Linear,mipmap_filter:w::FilterMode::Linear,
            anisotropy_clamp:4,..Default::default()
        });
        let target=Target::new(&device,size);
        Self{device,queue,target,camera,group,poses,materials,empty_storage,pipelines,sampler}
    }
    pub fn view(&self)->&w::TextureView{&self.target.sampled}
    pub fn size(&self)->[u32;2]{self.target.size}
    pub fn resize(&mut self,size:[u32;2])->bool{
        if self.target.size==size || size.contains(&0){return false}
        self.target=Target::new(&self.device,size);
        true
    }
    fn image(&self,source:&RgbaImage)->w::TextureView{
        self.image_levels(source,source.width().max(source.height()).ilog2()+1)
    }
    fn image_levels(&self,source:&RgbaImage,levels:u32)->w::TextureView{
        let tex=self.device.create_texture(&w::TextureDescriptor{
            label:Some("diffuse"),size:w::Extent3d{width:source.width(),height:source.height(),depth_or_array_layers:1},
            dimension:w::TextureDimension::D2,format:COLOR,mip_level_count:levels,sample_count:1,view_formats:&[],
            usage:w::TextureUsages::TEXTURE_BINDING|w::TextureUsages::COPY_DST
        });
        let mut level=Cow::Borrowed(source);
        for i in 0..levels{
            let (width,height)=level.dimensions();
            self.queue.write_texture(w::TexelCopyTextureInfo{texture:&tex,mip_level:i,origin:w::Origin3d::ZERO,aspect:w::TextureAspect::All},
                level.as_raw(),w::TexelCopyBufferLayout{offset:0,bytes_per_row:Some(width*4),rows_per_image:Some(height)},
                w::Extent3d{width,height,depth_or_array_layers:1});
            if i+1<levels{
                level=Cow::Owned(image::imageops::thumbnail(&*level,(width/2).max(1),(height/2).max(1)));
            }
        }
        tex.create_view(&Default::default())
    }


    pub fn upload(&self,scene:Scene,bank:Option<Arc<Animation>>)->Result<Object>{
        let mut images=HashMap::new();
        let mut vertices=vec![];
        let mut indices=vec![];
        let mut draws=vec![];
        let mut pick_meshes=vec![];
        let mut expression=crate::expression::FaceStream::default();
        let mut cloth=crate::cloth::Cloth::default();
        let buffer=|label,usage,contents:&[u8]|self.device.create_buffer_init(&w::util::BufferInitDescriptor{
            label:Some(label),contents,usage});
        // Baked charts share one view. Mip generation would mix unrelated
        // islands across their gutters; the baker already filters the samples.
        let irradiance=scene.lightmap.as_ref().map(|map|self.image_levels(&map.image,1));
        for (index,b) in scene.batches.into_iter().enumerate(){
            if b.indices.is_empty(){continue}
            let key=Arc::as_ptr(&b.texture);
            // Keep the Arc alive until all batches have been uploaded.
            let (view,_)=images.entry(key).or_insert_with(||(self.image(&b.texture),b.texture.clone()));
            let start=indices.len() as u32;
            let base=vertices.len() as u32;
            if b.part==Part::Head{
                if expression.original.is_empty(){expression.offset=vertices.len();}
                debug_assert_eq!(expression.offset+expression.original.len(),vertices.len());
                expression.original.extend_from_slice(&b.vertices);expression.weights.extend(b.facial);
            }
            cloth.attach(b.part,vertices.len(),&b.vertices);
            vertices.extend_from_slice(&b.vertices);
            indices.extend(b.indices.iter().map(|v|v+base));
            // New flowerbeds and interior accents are visual only. In particular,
            // they must not raise the support plane found by table/seat probes.
            if solid_surface(b.pass,b.surface) && !matches!(b.surface.params[1],-18.0|-19.0){
                let deformed=b.part==Part::Head || cloth.rendered_points(base as usize).is_some();
                pick_meshes.push(PickMesh::new(draws.len(),base as usize,b.vertices,b.indices,b.texture.clone(),deformed));
            }
            let mut data=Material{surface:b.surface,player_detail:u32::from(b.part==Part::PlayerDetail),..Material::zeroed()};
            let layer=scene.details.get(&index);
            let overlay=layer.map(|layer|{
                debug_assert_eq!(layer.uv.len(),vertices.len()-base as usize);
                data.tints=layer.kind.tints(&scene.body);
                data.rect=layer.rect;
                data.layer=layer.kind as u32;
                data.origin=base;
                let uv=buffer("skin overlay UV",w::BufferUsages::STORAGE,bytemuck::cast_slice(&layer.uv));
                (layer.image.as_deref().map(|image|self.image(image)),uv)
            });
            let lighting=scene.lightmap.as_ref().and_then(|map|map.uv.get(&index)).map(|coords|{
                debug_assert_eq!(coords.len(),vertices.len()-base as usize);
                data.layer=4;
                data.origin=base;
                buffer("lightmap UV",w::BufferUsages::STORAGE,bytemuck::cast_slice(coords))
            });
            let (mask,uv)=if let (Some(map),Some(uv))=(&irradiance,&lighting){
                (map,uv)
            }else{
                overlay.as_ref().map(|(image,uv)|(image.as_ref().unwrap_or(view),uv)).unwrap_or((view,&self.empty_storage))
            };
            let material=buffer("surface",w::BufferUsages::UNIFORM|w::BufferUsages::COPY_DST,bytemuck::bytes_of(&data));
            let group=self.device.create_bind_group(&w::BindGroupDescriptor{label:Some(&b.name),layout:&self.materials,
                entries:&[w::BindGroupEntry{binding:0,resource:w::BindingResource::TextureView(view)},
                    w::BindGroupEntry{binding:1,resource:w::BindingResource::Sampler(&self.sampler)},
                    w::BindGroupEntry{binding:2,resource:material.as_entire_binding()},
                    w::BindGroupEntry{binding:3,resource:w::BindingResource::TextureView(mask)},
                    w::BindGroupEntry{binding:4,resource:uv.as_entire_binding()}]});
            draws.push(Draw{range:start..indices.len() as u32,pass:b.pass,group,material,
                surface:b.surface,rendered_surface:b.surface,detail:layer.map(|l|l.kind),
                skin:is_skin(b.part,&b.name),name:b.name,part:b.part});
        }
        if indices.is_empty() || scene.rig.matrices.is_empty(){return Err(error("模型没有可显示的三角形"))}
        let vertices=buffer("mesh",w::BufferUsages::VERTEX|w::BufferUsages::COPY_DST,bytemuck::cast_slice(&vertices));
        let indices=buffer("indices",w::BufferUsages::INDEX,bytemuck::cast_slice(&indices));
        let palette=buffer("pose",w::BufferUsages::STORAGE|w::BufferUsages::COPY_DST,bytemuck::cast_slice(&scene.rig.matrices));
        let stamps=scene.accepts_deposits.then(||Box::new(StampLayer{
            buffer:self.device.create_buffer(&w::BufferDescriptor{label:Some("skin deposits"),
                size:std::mem::size_of::<[Stamp;crate::intimacy::MAX_SPOTS]>() as u64,
                usage:w::BufferUsages::STORAGE|w::BufferUsages::COPY_DST,mapped_at_creation:false}),
            last:Default::default(),
        }));
        let deposits=stamps.as_ref().map_or(&self.empty_storage,|s|&s.buffer);
        let group=self.device.create_bind_group(&w::BindGroupDescriptor{label:Some("skeleton"),layout:&self.poses,
            entries:&[w::BindGroupEntry{binding:0,resource:palette.as_entire_binding()},
                w::BindGroupEntry{binding:1,resource:deposits.as_entire_binding()}]});
        let has_player_body=draws.iter().any(|d|d.part==Part::PlayerBody)
            && draws.iter().any(|d|d.part==Part::PlayerOutfit);
        Ok(Object{player_view:PlayerView::Full,player_undressed:false,player_detail_hidden:false,preview_unclothed:false,has_player_body,
            contact_light:[[0.;4];2],surface_marks:0,stamps,rig:scene.rig,effects:scene.effects,cloth,bank,style:None,
            expression,face:Default::default(),light:None,motion:Motion::new(1),world:Mat4::IDENTITY,
            palette,vertices,indices,draws,pick_meshes,group})
    }
    pub fn draw(&self,camera:&Camera,objects:&mut [&mut Object]){
        for object in objects.iter_mut() { object.sample(); }
        self.draw_posed(camera, objects);
    }

    /// Accept poses already sampled and adjusted for contacts by the stage.
    pub fn draw_posed(&self,camera:&Camera,objects:&mut [&mut Object]){
        let [width,height]=self.size();
        let mut state=camera.data(width as f32/height as f32);
        // eye.xyz is the camera position; w is elapsed scene time, not wall time.
        state.eye[3]=objects.first().map_or(0.,|o|o.motion.seconds);
        if let Some(lights)=objects.iter().find_map(|o|o.light.as_deref()){
            for (i,l) in lights.iter().take(4).enumerate(){
                let source=if l.directional{(-l.direction).extend(0.)}else{l.position.extend(1.)};
                state.emitters[i]=source.to_array();
                state.radiance[i]=l.color.extend(1.).to_array();
                if i==0{
                    let key=source.truncate()-camera.focus*source.w;
                    if key.length_squared()>0.001{state.key=key.normalize().extend(0.).to_array();}
                }
            }
        }
        if let Some(g)=objects.iter().filter(|o|o.effects.enabled).find_map(|o|o.effects.glare){
            state.key[3]=g.gain*g.spread;
        }
        // No floating contact shadow when the player layer is hidden.
        if let Some(sx)=objects.iter().find(|o|o.contact_light[1][3]>0. && o.draws_player_detail()){
            state.contact_light=sx.contact_light;
        }
        self.queue.write_buffer(&self.camera,0,bytemuck::bytes_of(&state));
        for o in objects.iter_mut(){
            if let Some(style)=&o.style{o.expression.write(&self.queue,&o.vertices,o.face,style);}
            o.cloth.write(&self.queue,&o.vertices);
            o.effects.update(camera,o.motion.seconds,&o.rig.pose,&mut o.rig.matrices);
            if let Some(idx)=o.rig.shadow{
                let low=(1.-state.daylight[3]).clamp(0.,1.);
                let shift=Vec3::new(-state.key[0],0.,-state.key[2])*(0.6+low);
                o.rig.matrices[idx]=Mat4::from_translation(shift)*o.world*Mat4::from_scale(Vec3::new(1.,1.,1.+0.52*low));
            }
            self.queue.write_buffer(&o.palette,0,bytemuck::cast_slice(&o.rig.matrices));
        }
        let mut encoder=self.device.create_command_encoder(&Default::default());
        {
            let mut pass=encoder.begin_render_pass(&w::RenderPassDescriptor{
                label:Some("3D"),color_attachments:&[Some(w::RenderPassColorAttachment{
                    view:&self.target.color,resolve_target:Some(&self.target.resolved),ops:w::Operations{
                        load:w::LoadOp::Clear(w::Color{r:state.fog[0] as f64,g:state.fog[1] as f64,b:state.fog[2] as f64,a:1.}),
                        store:w::StoreOp::Discard}
                })],depth_stencil_attachment:Some(w::RenderPassDepthStencilAttachment{
                    view:&self.target.depth,depth_ops:Some(w::Operations{load:w::LoadOp::Clear(1.),store:w::StoreOp::Discard}),stencil_ops:None
                }),occlusion_query_set:None,timestamp_writes:None
            });
            pass.set_bind_group(0,&self.group,&[]);
            for (i,pipeline) in self.pipelines.iter().enumerate(){
                pass.set_pipeline(pipeline);
                for obj in objects.iter(){
                    pass.set_bind_group(1,&obj.group,&[]);
                    pass.set_vertex_buffer(0,obj.vertices.slice(..));
                    pass.set_index_buffer(obj.indices.slice(..),w::IndexFormat::Uint32);
                    for b in &obj.draws{
                        if b.pass as usize!=i{continue}
                        if !obj.visible(b.part){continue}
                        pass.set_bind_group(2,&b.group,&[]);
                        pass.draw_indexed(b.range.clone(),0,0..1);
                    }
                }
            }
        }
        self.queue.submit(Some(encoder.finish()));
    }


    pub fn snapshot(&self)->Result<RgbaImage>{
        let [width,height]=self.size();
        let stride=(width*4).div_ceil(256)*256;
        let dst=self.device.create_buffer(&w::BufferDescriptor{label:Some("capture"),size:u64::from(height)*u64::from(stride),
            usage:w::BufferUsages::MAP_READ|w::BufferUsages::COPY_DST,mapped_at_creation:false});
        let mut encoder=self.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(self.target.texture.as_image_copy(),w::TexelCopyBufferInfo{
            buffer:&dst,layout:w::TexelCopyBufferLayout{offset:0,bytes_per_row:Some(stride),rows_per_image:Some(height)}
        },self.target.texture.size());
        self.queue.submit(Some(encoder.finish()));
        let (tx,rx)=std::sync::mpsc::channel();
        dst.slice(..).map_async(w::MapMode::Read,move |v|{let _=tx.send(v);});
        self.device.poll(w::Maintain::Wait);
        rx.recv()??;
        let bytes=dst.slice(..).get_mapped_range();
        let mut image=RgbaImage::new(width,height);
        for (src,dst) in bytes.chunks_exact(stride as usize).zip(image.as_mut().chunks_exact_mut(width as usize*4)){
            dst.copy_from_slice(&src[..width as usize*4]);
            for p in dst.chunks_exact_mut(4){p[3]=255;}
        }
        drop(bytes);
        dst.unmap();
        Ok(image)
    }
}


#[cfg(all(test,feature = "native"))]
mod tests {
    use super::*;
    use glam::{Quat,Vec2};

    fn surface()->Surface{Surface{color:[1.;4],params:[0.,1.,0.,0.]}}
    fn triangle(z:f32)->Vec<Point>{
        [([-1.,-1.,z],[0.,1.]),([0.,1.,z],[0.5,0.]),([1.,-1.,z],[1.,1.])].into_iter()
            .map(|(position,uv)|Point{position,uv,normal:[0.,0.,-1.],indices:[0;4],weights:[1.,0.,0.,0.]}).collect()
    }
    #[test]
    #[ignore="requires a local WGPU adapter"]
    fn skin_highlights_are_visible_reversible_and_do_not_change_clothes()->Result<()>{
        let gpu=Renderer::offscreen([96,96])?;
        let camera=Camera{eye:Vec3::ZERO,focus:Vec3::Z,fov:50.,hour:12.,inside:true};
        for part in [Part::Body,Part::Head,Part::Clothing(201)]{
            let mut scene=Scene::default();
            scene.rig.matrices.push(Mat4::IDENTITY);
            let mut vertices=triangle(2.);
            for p in &mut vertices{p.normal=Vec3::new(0.4,0.78,-0.48).normalize().to_array();}
            scene.batches.push(crate::scene::Batch{part,vertices,indices:vec![0,1,2],name:"A01_M_KAO_01".into(),
                pass:Pass::Opaque,texture:Arc::new(RgbaImage::from_pixel(1,1,image::Rgba([115,110,105,255]))),
                surface:Surface{color:[1.;4],params:[0.,2.,0.04,10.]},facial:vec![]});
            let mut object=gpu.upload(scene,None)?;
            object.apply_style(&gpu.queue,&crate::world::Appearance{skin:[0.88,0.92,0.98],..Default::default()});
            let mut sample=|wet|{
                object.skin_response(&gpu.queue,wet,wet);
                gpu.draw_posed(&camera,&mut [&mut object]);
                gpu.snapshot()
            };
            let dry=sample(0.)?;
            let damp=sample(0.45)?;
            let wet=sample(1.)?;
            if part==Part::Clothing(201){assert_eq!(dry,wet);}else{
                let red=|pic:&RgbaImage|pic.get_pixel(48,48)[0];
                assert!(red(&dry)<red(&damp) && red(&damp)<red(&wet),"{part:?} {} / {} / {}",red(&dry),red(&damp),red(&wet));
            }
            assert_eq!(wet,sample(1.)?);assert_eq!(dry,sample(0.)?);
        }
        Ok(())
    }
    #[test]
    #[ignore="requires a local WGPU adapter"]
    fn localized_deposits_follow_synthetic_skin_and_never_tint_clothes()->Result<()>{
        use crate::intimacy::Marks;
        let gpu=Renderer::offscreen([160,160])?;
        let camera=Camera{eye:Vec3::ZERO,focus:Vec3::Z,fov:90.,hour:12.,inside:true};
        let mut scene=Scene::default();
        scene.accepts_deposits=true;
        // Two flat triangles with identical bind coordinates. Only their
        // joints separate them, so a misplaced clothing mask is observable.
        for (part,z) in [(Part::Body,0.),(Part::Clothing(201),-0.25)]{
            let mut vertices=triangle(2.);
            for p in &mut vertices{p.indices=[scene.rig.matrices.len() as u32;4];}
            scene.rig.matrices.push(Mat4::from_translation(Vec3::Z*z));
            scene.batches.push(crate::scene::Batch{part,vertices,indices:vec![0,1,2],name:"swatch".into(),
                pass:Pass::Opaque,texture:Arc::new(RgbaImage::from_pixel(1,1,image::Rgba([115,90,80,255]))),
                surface:surface(),facial:vec![]});
        }
        let mut obj=gpu.upload(scene,None)?;
        let look=crate::world::Appearance{skin:[0.9,0.85,0.8],..Default::default()};
        let sample=|o:&mut Object,m:Marks,covered:bool|{
            o.preview_unclothed=!covered;
            o.marks(&gpu.queue,m);
            o.apply_style(&gpu.queue,&look);
            o.skin_response(&gpu.queue,0.4,0.3);
            gpu.draw_posed(&camera,&mut [o]);
            gpu.snapshot()
        };
        let clean=Marks::default();
        let bare=sample(&mut obj,clean,false)?;
        let clothes=sample(&mut obj,clean,true)?;
        let mut marks=clean;
        for x in [-0.375,0.375]{
            let (_,rest)=obj.pick_meshes[0].pick(Vec3::new(x,-0.25,0.),Vec3::Z,
                f32::INFINITY,&obj.rig.matrices,None,surface()).unwrap();
            marks.deposit(rest);
        }
        assert_eq!(sample(&mut obj,marks,true)?,clothes);
        let wet=sample(&mut obj,marks,false)?;
        marks.dry(60.);
        let dry=sample(&mut obj,marks,false)?;
        for x in [65,95]{
            let blue=|pic:&RgbaImage|pic.get_pixel(x,90)[2];
            assert!(blue(&wet)>blue(&dry) && blue(&dry)>blue(&bare));
        }
        for x in [80,85]{
            assert_eq!(bare.get_pixel(x,90),wet.get_pixel(x,90));
            assert_eq!(bare.get_pixel(x,90),dry.get_pixel(x,90));
        }
        obj.rig.matrices[0]=Mat4::from_translation(Vec3::X*0.3);
        let moved=sample(&mut obj,marks,false)?;
        assert_eq!(moved.get_pixel(77,90),dry.get_pixel(65,90));
        assert_eq!(moved.get_pixel(95,90),bare.get_pixel(95,90));
        obj.rig.matrices[0]=Mat4::IDENTITY;
        assert_eq!(sample(&mut obj,clean,false)?,bare);
        Ok(())
    }

    fn installed_skin()->Result<(crate::library::Library,Scene)>{
        let root=std::env::var("RGSN3_ROOT").unwrap_or_else(|_|crate::DEFAULT_ROOT.into());
        let lib=crate::library::Library::open(std::path::Path::new(&root))?;
        let look=crate::world::Appearance{model:"sample_004".into(),..Default::default()};
        let mut source=Scene::default();
        source.add(&lib.body_model(&look)?,Part::Body,None)?;
        assert!(source.body_topology().closed_below_neck());
        Ok((lib,source))
    }

    // Project a single bind point to one flat pixel using four rigid joints.
    // No actor is rendered. Different poses must retain the same skin mark.
    fn swatch(scene:&mut Scene,b:&crate::scene::Batch,point:Point,x:f32,z:f32){
        let vertices=[(-2.,-2.),(-2.,2.),(2.,2.),(2.,-2.)].into_iter().map(|(dx,dy)|{
            let center=Vec3::new(x+dx,dy,2.)*(z*0.5);
            let joint=scene.rig.matrices.len() as u32;
            scene.rig.matrices.push(Mat4::from_translation(center-Vec3::from_array(point.position)));
            Point{normal:[0.,0.,-1.],indices:[joint;4],weights:[1.,0.,0.,0.],..point}
        }).collect();
        scene.batches.push(crate::scene::Batch{part:b.part,vertices,indices:vec![0,1,2,0,2,3],name:b.name.clone(),
            pass:b.pass,texture:b.texture.clone(),surface:b.surface,facial:vec![]});
    }

    #[test]
    #[ignore="requires the local JS3 installation and WGPU adapter"]
    fn installed_skin_detail_swatches()->Result<()>{
        use detail::Kind::{Areola,Hair};
        let (_,source)=installed_skin()?;

        // Numerical probe only: one pixel each for plain skin, center, outer
        // pigment and a strand, using the installed materials on flat swatches.
        let mut scene=Scene::default();
        for (i,kind) in [None,Some(Areola),Some(Areola),Some(Hair)].into_iter().enumerate(){
            let (idx,b)=source.batches.iter().enumerate().find(|(idx,b)|
                b.part==Part::Body && source.details.get(idx).map(|d|d.kind)==kind).unwrap();
            let mut point=b.vertices[0];
            if let Some(layer)=source.details.get(&idx){
                assert_eq!(layer.uv.len(),b.vertices.len());
                let center=layer.uv.iter().enumerate()
                    .min_by(|(_,a),(_,b)|Vec2::from_array(**a).length_squared().total_cmp(&Vec2::from_array(**b).length_squared())).unwrap().0;
                point=b.vertices[center];
                let probe=if layer.kind==Areola{
                    for side in [-1.,1.]{
                        assert!(b.vertices.iter().zip(&layer.uv).any(|(v,&uv)|
                            v.position[0]*side>0.25 && v.position[1]>14. && Vec2::from_array(uv).length()<0.01));
                    }
                    if i==1 {layer.uv[center]} else {[0.11,0.]}
                }else{
                    assert!(b.vertices.iter().all(|v|v.position[0].abs()<1. && (10.5..12.5).contains(&v.position[1]) && v.position[2]>0.));
                    let [x,y,w,h]=layer.rect;
                    let image=layer.image.as_ref().unwrap();
                    image.enumerate_pixels().filter_map(|(u,v,p)|{
                        let dx=((u as f32+0.5)/image.width() as f32-x)/w;
                        let dy=((v as f32+0.5)/image.height() as f32-y)/h;
                        (dx.abs().max(dy.abs())<0.4).then_some((p[3],[dx,dy]))
                    }).max_by_key(|(a,_)|*a).unwrap().1
                };
                scene.details.insert(i,detail::Layer{kind:layer.kind,image:layer.image.clone(),rect:layer.rect,uv:vec![probe;4]});
            }
            swatch(&mut scene,b,point,i as f32*4.-6.,2.);
        }
        let gpu=Renderer::offscreen([4,1])?;
        let mut object=gpu.upload(scene,None)?;
        let camera=Camera{eye:Vec3::ZERO,focus:Vec3::Z,fov:90.,hour:12.,inside:true};
        let mut sample=|look:&crate::world::Appearance|->Result<[[u8;4];4]>{
            object.apply_style(&gpu.queue,look);
            object.skin_response(&gpu.queue,0.5,0.2);
            gpu.draw_posed(&camera,&mut [&mut object]);
            let pixels=gpu.snapshot()?;
            Ok(std::array::from_fn(|i|pixels.get_pixel(i as u32,0).0))
        };
        let mut look=crate::world::Appearance{skin:[1.;3],..Default::default()};
        look.body.pubic_hair=0.;
        look.body.areola=0.65;
        let bare=sample(&look)?;
        assert!(bare[1][0]>bare[1][1] && bare[1][2]>100);
        look.body.pubic_tint=[0.08,0.14,0.10];
        assert_eq!(sample(&look)?,bare);
        look.body.areola=1.45;
        let large=sample(&look)?;
        assert_ne!(bare[2],large[2]);
        assert_eq!(bare[3],large[3]);
        look.body.nipple=[0.2,0.9,0.3];
        look.body.pubic_hair=0.5;
        let half=sample(&look)?;
        assert!(half[1][1]>half[1][0]);
        look.body.pubic_hair=1.;
        let full=sample(&look)?;
        assert!(bare[3][0]>half[3][0] && half[3][0]>full[3][0]);
        look.body.pubic_tint=[0.9,0.1,0.2];
        let red=sample(&look)?;
        assert!(red[3][0]>full[3][0]);
        assert_eq!(red[0],bare[0]);
        assert_eq!(red[..3],half[..3]);
        Ok(())
    }

    #[test]
    #[ignore="requires the local JS3 installation and WGPU adapter"]
    fn installed_insert_tints_are_independent_and_leave_the_rim_untouched()->Result<()>{
        let (_,mut source)=installed_skin()?;
        let mut look=crate::world::Appearance{skin:[1.;3],..Default::default()};
        look.body.hips=*crate::profile::Body::HIPS.end();
        crate::fitting::shape(&mut source.batches,&look.body);
        let (&index,layer)=source.details.iter().find(|(_,layer)|layer.kind==detail::Kind::Insert).unwrap();
        let b=&source.batches[index];
        let mut scene=Scene::default();
        // Center, two flanks, seam, and an unpainted copy of the center.
        // Sample actual bind coordinates after reshaping and rigid posing.
        for (i,x) in [0.,-0.62,0.62,1.8,0.].into_iter().enumerate(){
            let (idx,&uv)=layer.uv.iter().enumerate().min_by_key(|(_,uv)|
                Vec2::from_array(**uv).distance_squared(Vec2::new(x,0.)).to_bits()).unwrap();
            if i!=4{
                scene.details.insert(i,detail::Layer{kind:layer.kind,image:None,rect:layer.rect,uv:vec![uv;4]});
            }
            swatch(&mut scene,b,b.vertices[idx],i as f32*4.-8.,2.);
        }
        let gpu=Renderer::offscreen([5,1])?;
        let mut object=gpu.upload(scene,None)?;
        let camera=Camera{eye:Vec3::ZERO,focus:Vec3::Z,fov:90.,hour:12.,inside:true};
        let mut sample=|look:&crate::world::Appearance|->Result<[[u8;4];5]>{
            object.apply_style(&gpu.queue,look);
            object.skin_response(&gpu.queue,0.5,0.2);
            gpu.draw_posed(&camera,&mut [&mut object]);
            let pixels=gpu.snapshot()?;
            Ok(std::array::from_fn(|i|pixels.get_pixel(i as u32,0).0))
        };
        let original=sample(&look)?;
        assert_eq!(original[0],original[4]);
        look.body.labia_tint=[0.1,1.,0.1];
        let inner=sample(&look)?;
        assert!(inner[0][0]<original[0][0]);
        assert_eq!(inner[1..],original[1..]);
        look.body.vulva_tint=[1.,0.1,0.1];
        let both=sample(&look)?;
        assert_eq!(both[0],inner[0]);
        for i in [1,2]{assert!(both[i][1]<original[i][1]);}
        assert_eq!(both[3..],original[3..]);
        look.body.labia_tint=[1.;3];
        let outer=sample(&look)?;
        assert_eq!(outer[0],original[0]);
        assert_eq!(outer[1..],both[1..]);
        Ok(())
    }

    #[test]
    #[ignore="requires the local JS3 installation and WGPU adapter"]
    fn installed_skin_marks_and_preview()->Result<()>{
        use crate::intimacy::Marks;
        let (lib,actor)=installed_skin()?;
        let mut player=Scene::default();
        player.add(&lib.model(crate::library::BASE,"s15_01.xx")?,Part::Player,None)?;
        let mut scene=Scene::default();
        // Groin, both inner thighs, both outer streaks, abdomen, unrelated skin.
        for (i,at) in [[0.,10.85,0.8],[0.33,10.37,0.67],[-0.33,10.37,0.67],
            [0.55,10.1,0.89],[-0.55,10.1,0.89],[0.,11.99,1.15],[0.,14.,1.]].into_iter().enumerate(){
            let (b,point)=actor.batches.iter().flat_map(|b|b.vertices.iter().map(move|v|(b,v)))
                .min_by_key(|(_,v)|Vec3::from_array(v.position).distance_squared(Vec3::from_array(at)).to_bits()).unwrap();
            swatch(&mut scene,b,*point,i as f32*4.-16.,2.);
            if i==0{
                swatch(&mut scene,b,*point,-16.,1.);
                let cloth=scene.batches.last_mut().unwrap();
                cloth.part=Part::Clothing(201);
                cloth.surface.color=[0.1,0.2,1.,1.];
            }
        }
        for part in [Part::PlayerDetail,Part::PlayerBody,Part::PlayerOutfit]{
            let b=player.batches.iter().find(|b|b.part==part).unwrap();
            let point=b.vertices.iter().min_by_key(|v|Vec2::from_array(v.uv)
                .distance_squared(Vec2::new(0.29,0.202)).to_bits()).unwrap();
            swatch(&mut scene,b,*point,if part==Part::PlayerDetail{12.}else{16.},2.);
        }
        let gpu=Renderer::offscreen([9,1])?;
        let camera=Camera{eye:Vec3::ZERO,focus:Vec3::Z,fov:90.,hour:12.,inside:true};
        let mut obj=gpu.upload(scene,None)?;
        obj.player_undressed=true;
        let look=crate::world::Appearance{skin:[1.;3],..Default::default()};
        let sample=|o:&mut Object,marks:Marks|->Result<[[u8;4];9]>{
            o.marks(&gpu.queue,marks);
            o.apply_style(&gpu.queue,&look);
            o.skin_response(&gpu.queue,0.4,0.2);
            gpu.draw_posed(&camera,&mut [o]);
            let p=gpu.snapshot()?;
            Ok(std::array::from_fn(|i|p.get_pixel(i as u32,0).0))
        };
        let blood=Marks{blood:true,..Default::default()};
        let clean=Marks::default();
        let front=|o:&Object|o.pick_surface(Vec3::ZERO,Vec3::new(-15.7,0.2,2.)).unwrap().0;
        let clothed=sample(&mut obj,clean)?;
        assert_eq!(front(&obj),Part::Clothing(201));
        assert_eq!(sample(&mut obj,blood)?[0],clothed[0]);
        obj.preview_unclothed=true;
        let red=sample(&mut obj,blood)?;
        assert_eq!(front(&obj),Part::Body);
        let bare=sample(&mut obj,clean)?;
        for i in [0,1,2,7]{assert!(red[i][1]<bare[i][1],"blood at probe {i}");}
        for i in [3,4,5,6,8]{assert_eq!(red[i],bare[i]);}
        let clear=sample(&mut obj,Marks{fluid:true,..clean})?;
        for i in [0,7]{assert_ne!(clear[i],bare[i]);}
        assert_eq!(clear[1..7],bare[1..7]);
        let outside=sample(&mut obj,Marks{outside:true,..clean})?;
        for i in [3,4,5,7]{assert_ne!(outside[i],bare[i]);}
        assert_eq!(outside[..3],bare[..3]);
        let all=sample(&mut obj,Marks{blood:true,fluid:true,outside:true,..clean})?;
        assert_eq!(all[1..3],red[1..3]);
        assert_eq!(all[3..6],outside[3..6]);
        assert_ne!(all[0],red[0]);
        assert_eq!(all[6],bare[6]);
        assert_eq!(all[8],bare[8]);
        assert_eq!(sample(&mut obj,clean)?,bare);
        obj.preview_unclothed=false;
        assert_eq!(sample(&mut obj,clean)?,clothed);
        assert_eq!(front(&obj),Part::Clothing(201));
        for undressed in [false,true] {
            for preference in [false,true] {
                obj.player_undressed=undressed;
                obj.player_detail_hidden=preference;
                let full=sample(&mut obj,clean)?;
                obj.player_view.toggle_body();
                let hidden=sample(&mut obj,clean)?;
                assert!(hidden.iter().all(|p|*p==hidden[0]));
                obj.player_view.toggle_detail(&mut obj.player_detail_hidden);
                let mut expected=hidden;
                expected[7]=bare[7];
                assert_ne!(expected,hidden);
                assert_eq!(sample(&mut obj,clean)?,expected);
                assert!(obj.pick_surface(Vec3::ZERO,Vec3::new(-15.7,0.2,2.)).is_none());
                assert_eq!(obj.pick_surface(Vec3::ZERO,Vec3::new(12.3,0.2,2.)).unwrap().0,Part::PlayerDetail);
                obj.player_view.toggle_detail(&mut obj.player_detail_hidden);
                assert_eq!(sample(&mut obj,clean)?,hidden);
                assert!(obj.pick_surface(Vec3::ZERO,Vec3::new(12.3,0.2,2.)).is_none());
                obj.player_view.toggle_body();
                assert_eq!(sample(&mut obj,clean)?,full);
                assert_eq!(obj.player_detail_hidden,preference);
            }
        }
        Ok(())
    }

    fn mesh(z:f32)->PickMesh{
        PickMesh::new(0,0,triangle(z),vec![0,1,2],Arc::new(RgbaImage::from_pixel(1,1,image::Rgba([255;4]))),false)
    }
    fn hit(mesh:&PickMesh,origin:Vec3,direction:Vec3)->Option<f32>{
        mesh.pick(origin,direction,f32::INFINITY,&[Mat4::IDENTITY],None,surface()).map(|(distance,_)|distance)
    }
    fn nearest(items:&[(Part,PickMesh)],look:&crate::world::Appearance,player_body:bool,detail_hidden:bool)->Option<(Part,f32)>{
        let surfaces=items.iter().filter(|(part,_)|part_visible(*part,Some(look),player_body,detail_hidden))
            .map(|(part,mesh)|PickSurface{part:*part,mesh,deformed:None,surface:surface()});
        pick_surfaces(Vec3::ZERO,Vec3::Z,&[Mat4::IDENTITY],surfaces)
    }
    #[test]
    fn translated_scaled_and_blended_skin_pick_in_world_space(){
        let mut points=triangle(0.);
        for p in &mut points{p.indices=[0,1,0,0];p.weights=[0.25,0.75,0.,0.];}
        let mesh=PickMesh::new(0,0,points,vec![0,1,2],
            Arc::new(RgbaImage::from_pixel(1,1,image::Rgba([255;4]))),false);
        let world=Mat4::from_scale_rotation_translation(Vec3::new(2.,3.,1.5),Quat::from_rotation_y(0.6),Vec3::new(7.,-2.,12.));
        let matrices=[world*Mat4::from_translation(Vec3::new(-1.,0.,0.)),
            world*Mat4::from_translation(Vec3::new(1.,0.,2.))];
        let center=world.transform_point3(Vec3::new(0.5,0.,1.5));
        let direction=world.transform_vector3(Vec3::Z).normalize();
        let origin=center-direction*8.;
        let (distance,rest)=mesh.pick(origin,direction,f32::INFINITY,&matrices,None,surface()).unwrap();
        assert!(rest.length()<0.0001);
        assert!((distance-8.).abs()<0.0001);
        assert!((origin+direction*distance-center).length()<0.0001);
        // A moved skeleton must invalidate both broad-phase and vertex caches.
        let shift=Mat4::from_translation(direction*3.);
        let moved=matrices.map(|m|shift*m);
        let (distance,rest)=mesh.pick(origin,direction,f32::INFINITY,&moved,None,surface()).unwrap();
        assert!((distance-11.).abs()<0.0001 && rest.length()<0.0001);
    }
    #[test]
    fn nearest_surface_blocks_clothing_and_hidden_layers_do_not(){
        let mut look=crate::world::Appearance::default();
        let clothes=vec![(Part::Clothing(203),mesh(5.)),(Part::Clothing(202),mesh(3.))];
        assert_eq!(clothing_hit(nearest(&clothes,&look,false,false)),Some((202,3.)));
        look.removed_parts.insert(202);
        assert_eq!(clothing_hit(nearest(&clothes,&look,false,false)),Some((203,5.)));
        look.removed_parts.insert(203);
        assert_eq!(nearest(&clothes,&look,false,false),None);
        look.removed_parts.clear();
        for blocker in [Part::Body,Part::Head,Part::Hair,Part::Scene,Part::Prop,Part::Player]{
            let items=[(Part::Clothing(202),mesh(5.)),(blocker,mesh(2.))];
            assert_eq!(nearest(&items,&look,false,false),Some((blocker,2.)));
            assert_eq!(clothing_hit(nearest(&items,&look,false,false)),None);
        }
        let player=[(Part::Clothing(202),mesh(5.)),(Part::PlayerOutfit,mesh(3.)),
            (Part::PlayerBody,mesh(2.)),(Part::PlayerDetail,mesh(1.))];
        assert_eq!(nearest(&player,&look,false,false),Some((Part::PlayerOutfit,3.)));
        assert_eq!(nearest(&player,&look,true,false),Some((Part::PlayerDetail,1.)));
        assert_eq!(nearest(&player,&look,true,true),Some((Part::PlayerBody,2.)));
        for &(slot,_) in crate::profile::PARTS{
            look.inner_layer=matches!(slot,101|102);
            look.removed_parts.clear();
            assert!(part_visible(Part::Clothing(slot),Some(&look),false,false));
            look.removed_parts.insert(slot);
            assert!(!part_visible(Part::Clothing(slot),Some(&look),false,false));
        }
    }
    #[test]
    fn texture_holes_reveal_the_surface_behind_them(){
        let mut front=mesh(2.);
        front.texture=Arc::new(RgbaImage::from_fn(4,1,|x,_|image::Rgba([255,255,255,if x==1{0}else{255}])));
        let back=mesh(5.);
        let hole=Vec3::new(-0.25,0.,0.);
        assert_eq!(hit(&front,hole,Vec3::Z),None);
        assert_eq!(hit(&back,hole,Vec3::Z),Some(5.));
        assert_eq!(hit(&front,Vec3::new(0.25,0.,0.),Vec3::Z),Some(2.));
        // Repeat addressing, including negative UVs, matches the GPU sampler.
        for p in Arc::make_mut(&mut front.vertices){p.uv[0]+=2.;p.uv[1]-=3.;}
        assert_eq!(hit(&front,hole,Vec3::Z),None);
        let mut faded=surface();faded.color[3]=0.01;
        assert_eq!(front.pick(Vec3::new(0.25,0.,0.),Vec3::Z,f32::INFINITY,&[Mat4::IDENTITY],None,faded),None);
        let partial=RgbaImage::from_pixel(1,1,image::Rgba([255,255,255,51]));
        assert!(!visible_alpha(&partial,Vec2::ZERO,surface()));
        let mut skin=surface();skin.params[1]=2.;
        assert!(visible_alpha(&partial,Vec2::ZERO,skin));
        assert!(!solid_surface(Pass::Shadow,surface()));
        assert!(!solid_surface(Pass::Light,surface()));
        let mut effect=surface();effect.params[0]=3.;
        assert!(!solid_surface(Pass::Glass,effect));
    }
    #[test]
    fn rays_miss_parallel_backfacing_and_behind_surfaces(){
        let mesh=mesh(2.);
        assert_eq!(hit(&mesh,Vec3::new(4.,0.,0.),Vec3::Z),None);
        assert_eq!(hit(&mesh,Vec3::ZERO,Vec3::X),None);
        assert_eq!(hit(&mesh,Vec3::ZERO,-Vec3::Z),None);
        assert_eq!(hit(&mesh,Vec3::new(0.,0.,3.),Vec3::Z),None);
        assert_eq!(hit(&mesh,Vec3::new(0.,0.,3.),-Vec3::Z),None);
        // Parallel slab axes at the bounding-box boundary must not produce NaN.
        assert_eq!(hit(&mesh,Vec3::new(-1.,-1.,0.),Vec3::Z),Some(2.));
        let pick=|direction|pick_surfaces(Vec3::ZERO,direction,&[Mat4::IDENTITY],
            [PickSurface{part:Part::Body,mesh:&mesh,deformed:None,surface:surface()}]);
        assert_eq!(pick(Vec3::Z*4.),Some((Part::Body,2.)));
        assert_eq!(pick(Vec3::ZERO),None);
        assert_eq!(pick(Vec3::splat(f32::NAN)),None);
    }
    #[test]
    fn camera_projection_and_ray_agree(){
        let camera=Camera{eye:Vec3::new(13.,6.,-9.),focus:Vec3::new(2.,10.,3.),fov:51.,hour:12.,inside:false};
        for aspect in [0.6,1.,16./9.]{
            for at in [Vec2::splat(0.5),Vec2::new(0.1,0.2),Vec2::new(0.9,0.8)]{
                let (origin,direction)=camera.ray(at,aspect);
                assert_eq!(origin,camera.eye);
                assert!((direction.length()-1.).abs()<0.00001);
                let projected=camera.screen(origin+direction*30.,aspect).unwrap();
                assert!((projected-at).length()<0.00001);
            }
        }
    }
    #[test]
    fn deformed_render_inputs_drive_skin_and_pick_caches(){
        let original=triangle(2.);
        let mesh=PickMesh::new(0,0,original.clone(),vec![0,1,2],
            Arc::new(RgbaImage::from_pixel(1,1,image::Rgba([255;4]))),true);
        let matrices=[Mat4::from_translation(Vec3::new(0.,0.,1.))];
        assert_eq!(mesh.pick(Vec3::ZERO,Vec3::Z,f32::INFINITY,&matrices,Some(&original),surface()),Some((3.,Vec3::Z*2.)));
        let mut deformed=original.clone();
        for p in &mut deformed{p.position[0]+=4.;p.position[2]+=0.25;}
        assert_eq!(mesh.pick(Vec3::ZERO,Vec3::Z,f32::INFINITY,&matrices,Some(&deformed),surface()),None);
        assert_eq!(mesh.pick(Vec3::new(4.,0.,0.),Vec3::Z,f32::INFINITY,&matrices,Some(&deformed),surface()),
            Some((3.25,Vec3::new(4.,0.,2.25))));
        let cache=mesh.cache.borrow();
        for (actual,input) in cache.positions.iter().zip(&deformed){
            let shader_position=(matrices[0]*Vec3::from_array(input.position).extend(1.)).truncate();
            assert_eq!(*actual,shader_position);
        }
        drop(cache);
        assert_eq!(mesh.pick(Vec3::ZERO,Vec3::Z,f32::INFINITY,&matrices,Some(&original),surface()),Some((3.,Vec3::Z*2.)));
    }
    #[test]
    fn simulated_cloth_pick_matches_rendered_vertex_inputs(){
        let mut original=triangle(2.);
        for p in &mut original{p.position[1]+=12.;}
        let mut cloth=crate::cloth::Cloth::default();
        cloth.attach(Part::Clothing(202),17,&original);
        for _ in 0..30{cloth.advance(Vec3::ZERO,0.,3,0.05,1.);}
        cloth.update_buffers();
        let rendered=cloth.rendered_points(17).unwrap();
        assert!(rendered.iter().zip(&original).any(|(a,b)|a.position!=b.position));
        let mesh=PickMesh::new(0,17,original,vec![0,1,2],
            Arc::new(RgbaImage::from_pixel(1,1,image::Rgba([255;4]))),true);
        let matrices=[Mat4::from_scale_rotation_translation(Vec3::splat(1.3),Quat::from_rotation_y(0.4),Vec3::new(6.,0.,9.))];
        let expected:Vec<_>=rendered.iter().map(|p|(matrices[0]*Vec3::from_array(p.position).extend(1.)).truncate()).collect();
        let center=expected.iter().copied().sum::<Vec3>()/3.;
        let direction=matrices[0].transform_vector3(Vec3::Z).normalize();
        let (picked,rest)=mesh.pick(center-direction*10.,direction,f32::INFINITY,&matrices,Some(rendered),surface()).unwrap();
        assert!((picked-10.).abs()<0.0001);
        assert!(matrices[0].transform_point3(rest).distance(center)<0.0001);
        for (actual,expected) in mesh.cache.borrow().positions.iter().zip(expected){
            assert!((*actual-expected).length()<0.00001);
        }
    }
    #[test]
    fn separated_map_blocks_pick_only_the_intersected_geometry(){
        let mut vertices=triangle(4.);
        vertices.extend(triangle(7.).into_iter().map(|mut p|{p.position[0]+=100.;p}));
        let mut indices=vec![];
        for _ in 0..PICK_BLOCK/3{indices.extend([0,1,2]);}
        indices.extend([3,4,5]);
        let map=PickMesh::new(0,0,vertices,indices,Arc::new(RgbaImage::from_pixel(1,1,image::Rgba([255;4]))),false);
        assert_eq!(hit(&map,Vec3::ZERO,Vec3::Z),Some(4.));
        assert_eq!(hit(&map,Vec3::new(100.,0.,0.),Vec3::Z),Some(7.));
        assert_eq!(hit(&map,Vec3::new(50.,0.,0.),Vec3::Z),None);
    }

    #[test]
    fn shader_and_camera_layout_agree(){
        use wgpu::naga::{front::wgsl,valid::{Capabilities,ValidationFlags,Validator},TypeInner};
        let m=wgsl::parse_str(include_str!("game.wgsl")).expect("WGSL parsing");
        Validator::new(ValidationFlags::all(),Capabilities::empty()).validate(&m).expect("shader validation");
        let camera=m.types.iter().find(|(_,t)|t.name.as_deref()==Some("Camera")).unwrap().1;
        let TypeInner::Struct{span,..}=&camera.inner else{panic!("bad Camera")};
        assert_eq!(*span as usize,std::mem::size_of::<super::Uniform>());
        let material=m.types.iter().find(|(_,t)|t.name.as_deref()==Some("Material")).unwrap().1;
        let TypeInner::Struct{span,..}=&material.inner else{panic!("bad Material")};
        assert_eq!(*span as usize,std::mem::size_of::<super::Material>());
        let stamps=m.global_variables.iter().find(|(_,v)|v.name.as_deref()==Some("stamps")).unwrap().1;
        let binding=stamps.binding.as_ref().unwrap();
        assert_eq!((binding.group,binding.binding),(1,1));
        let TypeInner::Array{base,stride,..}=&m.types[stamps.ty].inner else{panic!("bad stamp buffer")};
        let TypeInner::Struct{members,span}=&m.types[*base].inner else{panic!("bad Stamp")};
        assert_eq!(*stride as usize,std::mem::size_of::<Stamp>());
        assert_eq!(*span,*stride);
        let offsets=[std::mem::offset_of!(Stamp,rest),std::mem::offset_of!(Stamp,wet),
            std::mem::offset_of!(Stamp,radius),std::mem::offset_of!(Stamp,lean),
            std::mem::offset_of!(Stamp,run),std::mem::offset_of!(Stamp,side)];
        assert!(members.iter().map(|m|m.offset as usize).eq(offsets));
    }
}
