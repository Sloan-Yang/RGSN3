//! Optional paired effects. The actors own the clock and attachment transforms;
//! these objects never enter the persistent scene or the clothing picker.
use crate::{
    error, gpu::{jets::Jets,Object,Renderer}, intimacy::Marks, io::Reader, library::Library,
    rhythm::{Pulse,Route}, rig::{Part,Rig}, scene::{Pass,Point,Scene}, xa::{Animation,Clip}, Result,
};
use glam::{Mat4,Quat,Vec3,Vec4};
use std::{collections::{BTreeMap,HashMap},sync::Arc};

const DRIP:usize=2;
const PREPARE:usize=3;
const HAND:usize=4;
const POOL:usize=5;
const SPRAY:usize=6;
const RELEASE:usize=7;

// js10_00_00 has an XX and an XA row per js04 ID. js10_00_01 is a
// different, 35-row numeric table, not another bank or effect clip index.
#[derive(PartialEq,Eq)]
struct Source { xx_pack:String, xx:String, xa_pack:String, xa:String }

#[derive(Default)]
struct Catalog {
    banks:HashMap<String,[Option<usize>;8]>,
    sources:Vec<Source>,
}
impl Catalog {
    fn read(lib:&Library)->Result<Self>{
        let mut out=Self::default();
        let actors=lib.table("js04_00_00.lst")?;
        let rows=lib.table("js10_00_00.lst")?;
        for pair in rows.chunks_exact(2){
            let (xx,xa)=(&pair[0],&pair[1]);
            if xx.len()<2 || xa.len()<2 || xx[0]!=xa[0]{continue}
            let Some(code)=actors.iter().find(|r|r.first()==xx.first()).and_then(|r|r.get(18)) else{continue};
            let slots=out.banks.entry(code.to_ascii_lowercase()).or_default();
            for (index,slot) in slots.iter_mut().enumerate(){
                let col=index+DRIP;
                let Some((model,bank))=xx.get(col).zip(xa.get(col)) else{continue};
                if !model.to_ascii_lowercase().ends_with(".xx") || !bank.to_ascii_lowercase().ends_with(".xa"){continue}
                // The expansion F51 row references the shared pool from the
                // base XX pack. Never substitute a different animation name.
                let pack=if !lib.pack(&xa[1]).is_ok_and(|p|p.has(bank)) && col==POOL{&xx[1]}else{&xa[1]};
                let source=Source{xx_pack:xx[1].clone(),xx:model.clone(),xa_pack:pack.clone(),xa:bank.clone()};
                *slot=Some(out.sources.iter().position(|s|s==&source).unwrap_or_else(||{
                    out.sources.push(source);out.sources.len()-1
                }));
            }
        }
        Ok(out)
    }
    fn index(&self,code:&str,column:usize)->Option<usize>{
        let slot=column.checked_sub(DRIP)?;
        let lookup=|bank:&str|self.banks.get(bank)?.get(slot).copied().flatten();
        // JS10 has empty Q release columns. All P rows share the same three
        // tip-local S01 assets. Prefer a native mapping if one is installed.
        lookup(code).or_else(||{
            if code.starts_with('q') && column>=RELEASE{lookup("p40")}else{None}
        })
    }
}

// Effect XA shapes are absolute vertex positions, not skeletal transforms or
// facial deltas. All these models have a complete one-to-one XX/shape map.
struct Shape {
    positions:Vec<Vec3>,
    normals:Vec<Vec3>,
}
struct Morph {
    shapes:Vec<Shape>,
    keys:Vec<(f32,usize)>,
    points:Vec<Point>,
    runoff:Option<Runoff>,
    sampled:Option<(f32,bool)>,
}
impl Morph {
    fn read(r:&mut Reader<'_>,target:&str,count:usize,stream:bool)->Result<Self>{
        let mut groups=Vec::new();
        for _ in 0..r.count(16,"特效索引组")?{
            r.skip(1)?;
            let n=r.count(65536,"特效索引")?;
            let from=r.take(n*2)?;
            let to=r.take(n*2)?;
            if n!=count || from!=to{return Err(error("特效顶点映射不匹配"))}
            let mut seen=vec![false;n];
            for pair in from.chunks_exact(2){
                let index=u16::from_le_bytes([pair[0],pair[1]]) as usize;
                if index>=n || seen[index]{return Err(error("特效顶点索引无效"))}
                seen[index]=true;
            }
            groups.push(r.name()?);
        }
        let mut ids=HashMap::new();
        let mut shapes=Vec::new();
        for _ in 0..r.count(256,"特效形状")?{
            if r.u32()? as usize!=count{return Err(error("特效形状顶点数不匹配"))}
            let mut vectors=|| (0..count).map(|_|r.vec3()).collect::<Result<Vec<_>>>();
            let positions=vectors()?;
            let normals=if stream{vectors()?}else{r.skip(count*12)?;Vec::new()};
            ids.insert(r.name()?,shapes.len());
            shapes.push(Shape{positions,normals});
        }
        let mut keys=Vec::new();
        for _ in 0..r.count(16,"特效轨道")?{
            let name=r.name()?;
            let group=r.name()?;
            let selected=name.eq_ignore_ascii_case(target) && groups.contains(&group);
            for _ in 0..r.count(4096,"特效关键帧")?{
                r.skip(1)?;
                let time=r.u32()? as f32;
                r.skip(1)?;
                let shape=r.name()?;
                if selected{
                    let id=*ids.get(&shape).ok_or_else(||error("特效形状缺失"))?;
                    if keys.last().is_some_and(|&(prev,_)|prev>=time){return Err(error("特效关键帧顺序错误"))}
                    keys.push((time,id));
                }
            }
            r.skip(4)?;
        }
        if keys.len()<2{return Err(error("特效缺少变形轨道"))}
        Ok(Self{shapes,keys,points:Vec::new(),runoff:None,sampled:None})
    }
    fn sample(&mut self,time:f32,limit:f32)->bool{
        if let Some((previous,visible))=self.sampled{
            if previous==time{return visible}
        }
        self.sampled=Some((time,false));
        let i=self.keys.partition_point(|&(t,_)|t<=time).saturating_sub(1);
        let (a,start)=self.keys[i];
        let (b,end)=self.keys.get(i+1).copied().unwrap_or((a,start));
        let mix=((time-a)/(b-a).max(1.)).clamp(0.,1.);
        let mut min=Vec3::splat(f32::INFINITY);
        let mut max=Vec3::splat(f32::NEG_INFINITY);
        let (start,end)=(&self.shapes[start],&self.shapes[end]);
        for ((point,&x),&y) in self.points.iter_mut().zip(&start.positions).zip(&end.positions){
            // F70 stores collapsed bind-space sentinels around mouth-local
            // keys. Never interpolate through those two coordinate systems.
            if x.abs().max_element()>limit || (mix>0. && y.abs().max_element()>limit){return false}
            let v=x.lerp(y,mix);
            point.position=v.to_array();
            min=min.min(v);max=max.max(v);
        }
        let visible=(max-min).max_element()>0.015;
        // Thin streams otherwise project to less than a pixel at orbit range.
        // Widen along each XA shape's own normals, not around a fixed axis:
        // preserve the moving bends, separation of drops and collapsed keys.
        if visible{
            for ((point,&x),&y) in self.points.iter_mut().zip(&start.normals).zip(&end.normals){
                let normal=x.lerp(y,mix);
                point.normal=normal.to_array();
                point.position=(Vec3::from_array(point.position)+normal*0.05).to_array();
            }
        }
        self.sampled=Some((time,visible));
        visible
    }
}

fn animation(bytes:Vec<u8>,target:Option<(&str,usize)>,stream:bool)->Result<(Animation,Option<Morph>)>{
    Animation::with_sections(bytes,|r,_|{
        if r.u8()?!=0{
            // The T banks carry one object visibility record before the morphs.
            for _ in 0..r.count(16,"特效显示组")?{
                r.skip(4)?;r.name()?;r.skip(17)?;
            }
        }
        let morph=match (r.u8()?,target){
            (1,Some((name,count)))=>Some(Morph::read(r,name,count,stream)?),
            (0,None)=>None,
            _=>return Err(error("特效模型与动画不匹配")),
        };
        if r.take(2)?!=[0,1]{return Err(error("缺少特效骨骼段"))}
        Ok(morph)
    })
}

struct Asset {
    scene:Scene,
    bank:Arc<Animation>,
    morph:Option<Morph>,
    material:String,
    color:Vec4,
}
impl Source {
    fn load(&self,lib:&Library,column:usize,anal:bool)->Result<Asset>{
        let mut model=lib.model(&self.xx_pack,&self.xx)?;
        if matches!(column,DRIP|PREPARE){
            let part=if anal{"a01_o_siru_a"}else{"a01_o_siru_k"};
            for frame in &mut model.frames{
                if !frame.name.eq_ignore_ascii_case(part){frame.meshes.clear()}
            }
        }
        let target=if column==SPRAY{None}else{
            let mut meshes=model.frames.iter().flat_map(|f|f.meshes.iter().map(move|m|(f,m)));
            let (frame,mesh)=meshes.next().ok_or_else(||error("特效网格缺失"))?;
            if meshes.next().is_some() || mesh.vertices.iter().enumerate().any(|(i,v)|v.index as usize!=i){
                return Err(error("特效网格顺序不符"))
            }
            Some((frame.name.as_str(),mesh.vertices.len()))
        };
        let stream=matches!(column,DRIP|PREPARE) || column>=RELEASE;
        let (bank,mut morph)=animation(lib.bytes(&self.xa_pack,&self.xa)?,target,stream)?;
        let mut scene=Scene::default();
        scene.add(&model,Part::Prop,Some(&bank))?;
        if column==SPRAY{
            let nodes=model.frames.iter().filter(|f|f.name.get(..7).is_some_and(|n|n.eq_ignore_ascii_case("g_n_sio"))).count();
            if nodes==0 || scene.rig.animated_joints()!=nodes{return Err(error("特效缺少骨骼动画"))}
        }
        if scene.batches.len()!=1{
            return Err(error("特效材质或骨骼不匹配"))
        }
        let batch=&mut scene.batches[0];
        if let Some(shapes)=&mut morph{
            shapes.points.clone_from(&batch.vertices);
            if matches!(column,DRIP|PREPARE){
                shapes.runoff=Runoff::reference(shapes,&bank.clips);
            }
        }
        // The flag-4 textures use alpha, not the additive room-light pass.
        batch.pass=Pass::Glass;
        batch.surface.params[0]=if stream{4.}else{3.};
        let color=Vec4::from_array(batch.surface.color);
        let material=batch.name.clone();
        Ok(Asset{scene,bank:Arc::new(bank),morph,material,color})
    }
}

struct Effect {
    object:Object,
    morph:Option<Morph>,
    material:String,
    color:Vec4,
    submitted:Option<(f32,f32)>,
    visible:bool,
}
impl Effect {
    fn upload(asset:Asset,gpu:&Renderer)->Result<Self>{
        let object=gpu.upload(asset.scene,Some(asset.bank))?;
        Ok(Self{object,morph:asset.morph,material:asset.material,color:asset.color,submitted:None,visible:false})
    }
    fn clip(&self,index:usize)->Option<&Clip>{
        effect_clip(&self.object.bank.as_ref()?.clips,index)
    }
    fn pose(&mut self,gpu:&Renderer,world:Mat4,frame:f32,fade:f32){
        if self.submitted==Some((frame,fade)) && self.object.world==world{
            self.visible=true;
            return
        }
        if !world.is_finite() || world.determinant().abs()<1e-6{return}
        let mut color=self.object.bank.as_ref().and_then(|a|a.color(&self.material,frame)).unwrap_or(self.color);
        // F50 uses a black diffuse channel with a separate alpha curve.
        if color.truncate()==Vec3::ZERO{color=Vec3::ONE.extend(color.w)}
        color.w*=fade;
        if color.w<0.035{return}
        self.submitted=None;
        self.object.world=world;
        self.object.motion.time_override=Some(frame);
        self.object.sample();
        if !self.object.rig.matrices.iter().all(|m|m.is_finite()){return}
        if let Some(m)=&self.morph{self.object.write_effect_points(&gpu.queue,&m.points)}
        self.object.write_effect_color(&gpu.queue,color);
        self.submitted=Some((frame,fade));
        self.visible=true;
    }
    fn morph(&mut self,frame:f32,limit:f32)->bool{
        self.morph.as_mut().is_some_and(|m|m.sample(frame,limit))
    }
}

fn external(p:Pulse)->bool{
    matches!((p.code,p.clip),("p10"|"p11"|"p30"|"p31"|"p40"|"p41",30)|("f00"|"f40"|"f90",17))
        || (p.external && p.code.starts_with('q'))
}
fn release_mount(rig:&Rig)->Option<Mat4>{
    let mut world=rig.posed_joint("s01_n_siruk_01").or_else(||rig.posed_joint("s01_n_sirua_01"))?;
    // Both Q and P40 can compress the final SX segments to zero length.
    // Keep the sampled tip and roll without crushing the emitted geometry.
    let z=world.x_axis.truncate().cross(world.y_axis.truncate()).try_normalize()?;
    world.z_axis=z.extend(0.);
    Some(world)
}
#[derive(Clone,Copy)]
struct Runoff { origin:Vec3, axis:Vec3 }
impl Runoff {
    // The A/F banks target their own floor markers. In P/Q the same vector
    // can point *into* the actor. Use the extended shape as a fixed reference
    // so the attached end follows the chosen outlet but the tail can detach.
    fn reference(morph:&Morph,clips:&[Clip])->Option<Self>{
        let onset=effect_clip(clips,2)?.start;
        let &(_,shape)=morph.keys.iter().find(|&&(t,_)|t==onset)?;
        let points=&morph.shapes[shape].positions;
        let origin=*points.first()?;
        Some(Self{origin,axis:*points.last()? - origin})
    }
    fn mount(self,rig:&Rig)->Option<Mat4>{
        let mount=rig.bind_to_world("a01_j_kokan_02")?;
        let axis=mount.transform_vector3(self.axis);
        let outward=mount.transform_vector3(Vec3::NEG_Y).try_normalize()?;
        // Keep gravity tangent to upturned skin, with some outward clearance.
        let fall=(Vec3::NEG_Y+outward*(0.55+outward.y.max(0.))).try_normalize()?;
        let turn=Quat::from_rotation_arc(axis.try_normalize()?,fall);
        let scale=(2.3/axis.length()).max(1.);
        let mut world=Mat4::from_scale_rotation_translation(Vec3::splat(scale),turn,Vec3::ZERO)*mount;
        world.w_axis=(mount.transform_point3(self.origin)-world.transform_vector3(self.origin)).extend(1.);
        Some(world)
    }
}
fn drip(p:Pulse)->Option<(usize,usize)>{
    let (column,first)=match (p.code,p.clip){
        ("a10"|"a30"|"a50",47..=49)=>(DRIP,47),
        ("a10"|"a30"|"a50",50..=52)=>(PREPARE,50),
        ("f50"|"f51"|"f70",30..=32)=>(DRIP,30),
        _=>return None,
    };
    Some((column,[1,2,6][p.clip-first]))
}
fn effect_clip(clips:&[Clip],index:usize)->Option<&Clip>{
    clips.get(index).filter(|c|!c.name.is_empty() && c.end>c.start && c.speed>0.)
}
fn duration(c:&Clip)->f32{(c.end-c.start)*c.speed.clamp(0.25,4.)/30.}
fn frame(c:&Clip,progress:f32)->f32{c.start+(c.end-c.start)*progress.clamp(0.,1.)}

#[derive(Clone,Copy)]
struct Spill {
    code:&'static str,
    column:usize,
    route:Route,
    elapsed:f32,
}
impl Spill {
    fn start(p:Pulse,route:Route)->Option<Self>{
        // The P/Q rows carry no drip. Use their authored return pose's XA,
        // retaining that choice and the original opening across bank changes.
        let code=match p.code{
            "p10"|"p11"=>"a10", "p30"|"p31"=>"a30", "p40"|"p41"=>"a50",
            "q40"=>"f50", "q41"=>"f51", "q70"|"q80"=>"f70",
            "a10"|"a30"|"a50"|"f50"|"f51"|"f70"=>p.code,
            _=>return None,
        };
        let column=if p.code.starts_with('p') && matches!(p.clip,1|2|40..=42){PREPARE}else{DRIP};
        Some(Self{code,column,route,elapsed:p.dt})
    }
    fn sample(self,clips:&[Clip])->Option<(f32,f32)>{
        // Keep a full cycle visible after the moving withdrawal bridge.
        // The separate floor track only exists in the manual A/F poses.
        let mut t=self.elapsed;
        for id in [1,2,3,6]{
            let clip=effect_clip(clips,id)?;
            let span=duration(clip);
            if t<span{
                let progress=t/span;
                // F70's A track retains a noncollapsed final shape.
                let fade=if id==6{((1.-progress)*4.).min(1.)}else{1.};
                return Some((frame(clip,progress),fade))
            }
            t-=span;
        }
        None
    }
}

#[derive(Default)]
struct Cues {
    code:&'static str,
    route:Option<Route>,
    release:Option<f32>,
    spill:Option<Spill>,
    spray:Option<(usize,f32)>,
    pool:f32,
}
impl Cues {
    fn tick(&mut self,p:Pulse){
        if self.code!=p.code{*self=Self{code:p.code,route:self.route,spill:self.spill,..Self::default()}}
        if p.route.is_some(){self.route=p.route}
        // Q has no dedicated release clip; the tip animation continues during
        // the return to preparation even after the command flag clears.
        if !external(p) && !p.code.starts_with('q'){self.release=None}
        let manual=drip(p);
        if manual.is_none(){self.pool=0.}
        if p.dt<=0.{return}
        if let Some(t)=&mut self.release{*t+=p.dt}
        if let Some((_,t))=&mut self.spray{*t+=p.dt}
        if let Some(route)=p.spill{
            self.spill=Spill::start(p,route);
            self.route=Some(route);
        }else if let Some(spill)=&mut self.spill{spill.elapsed+=p.dt}
        // An explicit A/F action takes over the same mesh and its clock.
        if manual.is_some(){self.spill=None}
        if p.male_peak && external(p){self.release=Some(0.)}
        if p.female_peak && p.code.starts_with('p'){
            let variant=match p.code{"p10"|"p11"=>0,"p30"|"p31"=>1,_=>2};
            self.spray=Some((variant+if p.wet>=0.7{5}else{2},0.));
        }
        if matches!(manual,Some((_,2))){self.pool+=p.dt}
    }
}

#[derive(Default)]
pub struct LinkEffects {
    cues:Cues,
    jets:Jets,
    catalog:Option<Catalog>,
    cache:BTreeMap<(usize,bool),Option<Effect>>,
    pool_track:Option<usize>,
    mouth_track:Option<usize>,
}
impl LinkEffects {
    fn effect(&mut self,lib:&Library,gpu:&Renderer,column:usize)->Option<&mut Effect>{
        self.mapped(lib,gpu,self.cues.code,column,self.cues.route)
    }
    fn mapped(&mut self,lib:&Library,gpu:&Renderer,code:&str,column:usize,route:Option<Route>)->Option<&mut Effect>{
        let catalog=self.catalog.get_or_insert_with(||Catalog::read(lib).unwrap_or_default());
        let id=catalog.index(code,column)?;
        let anal=matches!(column,DRIP|PREPARE) && route==Some(Route::Anal);
        self.cache.entry((id,anal)).or_insert_with(||{
            let asset=catalog.sources[id].load(lib,column,anal).ok()?;
            Effect::upload(asset,gpu).ok()
        }).as_mut()
    }
    /// Keep the paired pose available through the last flight and splash.
    pub fn has_jets(&self)->bool{self.jets.active()}
    pub fn visible(&mut self)->impl Iterator<Item=&mut Object>{
        self.cache.values_mut().flatten().filter(|fx|fx.visible).map(|fx|&mut fx.object)
            .chain(self.jets.visible())
    }
    /// Only the paired contact layer supplies shots. It owns the release window,
    /// including the first pulse; a held XA or a peak alone cannot fire a jet.
    pub fn update_interactive(&mut self,lib:&Library,gpu:&Renderer,ax:&Object,sx:&Object,p:Pulse,
        shots:usize,marks:&mut Marks)->Result<()>{
        if !p.code.starts_with(['p','q']){
            self.update(lib,gpu,ax,sx,p);
            return Ok(())
        }
        // Replace just the tip-local release sequence. In particular, a
        // simultaneous female peak and retained internal runoff are independent.
        self.cues.release=None;
        self.update_cues(lib,gpu,ax,sx,Pulse{male_peak:false,..p});
        self.jets.update(gpu,ax,sx,p.dt,shots,marks)
    }
    pub fn update(&mut self,lib:&Library,gpu:&Renderer,ax:&Object,sx:&Object,p:Pulse){
        self.jets.clear();
        self.update_cues(lib,gpu,ax,sx,p);
    }
    fn update_cues(&mut self,lib:&Library,gpu:&Renderer,ax:&Object,sx:&Object,p:Pulse){
        for fx in self.cache.values_mut().flatten(){fx.visible=false}
        if p.code!=self.cues.code{
            self.pool_track=ax.bank.as_ref().and_then(|a|a.track("a01_n_siru_01"));
            self.mouth_track=ax.bank.as_ref().and_then(|a|a.track("a01_n_kutisiru_01"));
        }
        // Clothing slots are not coverage masks (e.g. 101 can be an upper
        // layer). Only real scene depth should obscure an action effect.
        self.cues.tick(p);
        if let Some(mut t)=self.cues.release{
            let mut playing=false;
            // Three distinct tip-local, non-looping external-release shapes.
            for column in RELEASE..=RELEASE+2{
                let Some(fx)=self.effect(lib,gpu,column)else{continue};
                let Some(clip)=fx.clip(1)else{continue};
                let span=duration(clip);
                if t>=span{t-=span;continue}
                let time=frame(clip,t/span);
                if let Some(world)=release_mount(&sx.rig){
                    if fx.morph(time,12.){fx.pose(gpu,world,time,1.)}
                }
                playing=true;
                break
            }
            if !playing{self.cues.release=None}
        }
        if p.clip==23 && p.code.starts_with('f') && sx.draws_player_detail(){
            let mount=actor_track(ax,self.mouth_track);
            if let Some(fx)=self.effect(lib,gpu,HAND){
                if let Some(clip)=fx.clip(23){
                    let time=frame(clip,p.progress);
                    if fx.morph(time,4.){
                        if let Some(world)=mouth_mount(ax,mount,fx,p.code){fx.pose(gpu,world,time,1.)}
                    }
                }
            }
        }
        let flow=drip(p);
        if let Some(spill)=self.cues.spill{
            let sample=self.mapped(lib,gpu,spill.code,spill.column,Some(spill.route)).and_then(|fx|{
                let (time,fade)=spill.sample(&fx.object.bank.as_ref()?.clips)?;
                Some((fx,time,fade))
            });
            if let Some((fx,time,fade))=sample{
                if let Some(world)=fx.morph.as_ref().and_then(|m|m.runoff?.mount(&ax.rig)){
                    if fx.morph(time,16.){fx.pose(gpu,world,time,fade)}
                }
            }else{self.cues.spill=None}
        }
        if let Some((id,t))=self.cues.spray{
            if let Some(fx)=self.effect(lib,gpu,SPRAY){
                if let Some(clip)=fx.clip(id).filter(|clip|t<duration(clip)){
                    let time=frame(clip,t/duration(clip));
                    if let Some(world)=ax.rig.posed_joint("a01_n_sio_01"){fx.pose(gpu,world,time,1.)}
                    return
                }
            }
            self.cues.spray=None;
        }
        let Some((column,id))=flow else{return};
        let Some(world)=ax.rig.bind_to_world("a01_j_kokan_02") else{return};
        let Some(fx)=self.effect(lib,gpu,column)else{return};
        let Some(clip)=fx.clip(id)else{return};
        let time=frame(clip,p.progress);
        if fx.morph(time,16.){fx.pose(gpu,world,time,1.)}
        // The spreading mesh is authored in floor-local space. Its anchor is
        // a separate AX track, not a joint on all customized body models.
        let mut elapsed=self.cues.pool;
        if elapsed<=0.{return}
        let Some(landing)=actor_track(ax,self.pool_track)else{return};
        let Some(pool)=self.effect(lib,gpu,POOL)else{return};
        for i in 2..=5{
            let Some(clip)=pool.clip(i)else{return};
            let span=duration(clip);
            if elapsed>=span && i<5{elapsed-=span;continue}
            let time=frame(clip,elapsed/span);
            if pool.morph(time,5.){pool.pose(gpu,landing,time,if id==6{1.-p.progress}else{1.})}
            break
        }
    }
}

fn actor_track(actor:&Object,id:Option<usize>)->Option<Mat4>{
    let bank=actor.bank.as_ref()?;
    let time=actor.motion.time_override?;
    Some(actor.world*bank.sample(id?,time)?.matrix())
}
fn mouth_mount(ax:&Object,mount:Option<Mat4>,fx:&Effect,code:&str)->Option<Mat4>{
    let mouth=ax.rig.joint_position("s01_j_kuchtop_01")?;
    let points=&fx.morph.as_ref()?.points;
    let first=Vec3::from_array(points.first()?.position);
    if let Some(world)=mount{
        return (world.transform_point3(first).distance(mouth)<1.).then_some(world)
    }
    // F70 omits the detached mouth XA node. Align its authored local stream
    // between the actual lips and right palm; no guessed world-space offset.
    if code!="f70"{return None}
    let palm=ax.rig.joint_position("a01_j_nakar_01")?;
    let tail=Vec3::from_array(points.last()?.position);
    let direction=ax.world.transform_vector3(tail-first).try_normalize()?;
    let rotation=Quat::from_rotation_arc(direction,(palm-mouth).try_normalize()?);
    let mut world=Mat4::from_quat(rotation)*ax.world;
    world.w_axis=(mouth-world.transform_vector3(first)).extend(1.);
    Some(world)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{library::{BASE,LST}, pp::Archive, rig::Motion};

    #[test]
    fn only_external_clips_fire_and_pause_preserves_the_burst(){
        let mut cues=Cues::default();
        for (code,clip) in [("p10",24),("p41",38),("q70",20),("a10",16),("f01",17),("f51",17),("f70",23)]{
            cues.tick(Pulse{code,clip,dt:0.1,male_peak:true,..Pulse::default()});
            assert_eq!(cues.release,None,"{code} #{clip}");
        }
        for (code,clip) in [("f00",17),("f40",17),("f90",17),("p31",30)]{
            let p=Pulse{code,clip,dt:0.125,..Pulse::default()};
            cues.tick(p);
            assert_eq!(cues.release,None);
            cues.tick(Pulse{male_peak:true,..p});
            cues.tick(p);
            cues.tick(Pulse{dt:0.,..p});
            assert_eq!(cues.release,Some(0.125));
            cues.tick(Pulse{clip:clip+1,..p});
            assert_eq!(cues.release,None);
        }
    }

    #[test]
    fn route_survives_withdrawal_but_spray_and_pool_do_not_cross_banks(){
        let mut cues=Cues::default();
        let p=Pulse{code:"p31",clip:15,dt:0.25,wet:1.,..Pulse::default()};
        cues.tick(Pulse{route:Some(Route::Anal),female_peak:true,..p});
        cues.tick(p);
        assert_eq!(cues.spray,Some((6,0.25)));
        let a=Pulse{code:"a30",clip:48,..p};
        cues.tick(a);
        assert_eq!(cues.spray,None);
        assert_eq!(cues.route,Some(Route::Anal));
        assert_eq!(drip(a),Some((DRIP,2)));
        assert_eq!(drip(Pulse{clip:52,..a}),Some((PREPARE,6)));
        assert_eq!(drip(Pulse{code:"f50",clip:30,..a}),Some((DRIP,1)));
        cues.tick(Pulse{dt:0.,..a});
        assert_eq!(cues.pool,0.25);
        cues.tick(Pulse{code:"f50",clip:31,..a});
        assert_eq!(cues.pool,0.25);
        cues.tick(Pulse{code:"p30",route:Some(Route::Vaginal),..p});
        assert_eq!(cues.route,Some(Route::Vaginal));
        assert_eq!(cues.pool,0.);
    }

    #[test]
    fn withdrawal_pins_the_original_route_until_a_manual_action_takes_over(){
        for (code,clip,target,route) in [
            ("p31",44,"a30",Route::Anal),("q41",29,"f51",Route::Vaginal),
        ]{
            let mut cues=Cues::default();
            let p=Pulse{code,clip,dt:0.125,..Pulse::default()};
            cues.tick(Pulse{male_peak:true,route:Some(route),..p});
            assert!(cues.spill.is_none());
            cues.tick(Pulse{spill:Some(route),..p});
            let other=if route==Route::Anal{Route::Vaginal}else{Route::Anal};
            let next=Pulse{code:target,clip:1,route:Some(other),..p};
            cues.tick(next);
            cues.tick(Pulse{dt:0.,spill:Some(other),..next});
            let spill=cues.spill.unwrap();
            assert_eq!((spill.code,spill.column,spill.route,spill.elapsed),(target,DRIP,route,0.25));
            cues.tick(next);
            assert_eq!(cues.spill.unwrap().elapsed,0.375);
            let manual=Pulse{clip:if target=="a30"{47}else{30},..next};
            cues.tick(manual);
            assert!(cues.spill.is_none());
            cues.tick(next);
            assert!(cues.spill.is_none());
        }
    }

    #[test]
    fn automatic_runoff_uses_clip_speeds_once_and_fades_even_an_uncollapsed_tail(){
        let mut clips=vec![Clip{name:String::new(),speed:1.,start:0.,end:0.};7];
        for (id,start,end,speed) in [(1,10.,20.,0.75),(2,20.,40.,1.5),(3,20.,40.,1.5),(6,40.,70.,2.25)]{
            clips[id]=Clip{name:id.to_string(),speed,start,end};
        }
        let p=Pulse{code:"p11",clip:42,dt:0.125,..Pulse::default()};
        let spill=Spill::start(p,Route::Vaginal).unwrap();
        assert_eq!(spill.column,PREPARE);
        let at=|elapsed|Spill{elapsed,..spill}.sample(&clips);
        assert_eq!(at(0.125),Some((15.,1.)));
        assert_eq!(at(0.75),Some((30.,1.)));
        assert_eq!(at(1.25),Some((20.,1.)));
        assert_eq!(at(2.25),Some((40.,1.)));
        let (time,fade)=at(4.375).unwrap();
        assert!(time>68. && (0.1..0.3).contains(&fade));
        assert_eq!(at(4.5),None);
        assert_eq!(at(30.),None);
    }

    #[test]
    fn q_external_requires_a_peak_and_runs_through_preparation(){
        for code in ["q40","q41","q70","q80"]{
            for clip in [26,27]{
                let mut cues=Cues::default();
                let p=Pulse{code,clip,dt:0.125,..Pulse::default()};
                cues.tick(Pulse{male_peak:true,..p});
                cues.tick(Pulse{external:true,..p});
                assert_eq!(cues.release,None);
                let edge=Pulse{external:true,male_peak:true,..p};
                cues.tick(edge);
                assert_eq!(cues.release,Some(0.));
                cues.tick(p);
                cues.tick(Pulse{clip:1,..p});
                cues.tick(Pulse{dt:0.,..edge});
                assert_eq!(cues.release,Some(0.25));
                assert!(cues.spill.is_none());
                cues.tick(Pulse{clip:2,..p});
                assert_eq!(cues.release,Some(0.375));
            }
        }
    }

    // Open only the original PP archives, never a world or a character save.
    fn local()->Result<Library>{
        let root=std::env::var("RGSN3_ROOT").unwrap_or_else(|_|crate::DEFAULT_ROOT.into());
        let mut path=std::path::PathBuf::from(root);
        if path.join("data").is_dir(){path.push("data")}
        let mut lib=Library::default();
        for name in [LST,BASE]{
            lib.packs.insert(name.into(),Archive::open(path.join(name))?);
        }
        for row in lib.table("js10_00_00.lst")?{
            let name=row[1].to_ascii_lowercase();
            if !lib.packs.contains_key(&name){
                lib.packs.insert(name.clone(),Archive::open(path.join(name))?);
            }
        }
        Ok(lib)
    }

    #[test]
    #[ignore="requires the local JS3 installation"]
    fn mapped_meshes_animate_and_both_drip_routes_resolve()->Result<()>{
        let lib=local()?;
        let catalog=Catalog::read(&lib)?;
        let mut loaded=std::collections::BTreeSet::new();
        for (code,slots) in &catalog.banks{
            for (i,&slot) in slots.iter().enumerate(){
                let Some(index)=slot else{continue};
                let column=i+DRIP;
                if !loaded.insert(index){continue}
                let source=&catalog.sources[index];
                let mut asset=source.load(&lib,column,false).map_err(|e|error(format!("{}: {e}",source.xa)))?;
                if column==SPRAY{
                    let mut motion=Motion::new(5);
                    motion.time_override=Some(asset.bank.clips[5].start);
                    asset.scene.rig.update(Some(&asset.bank),motion,Mat4::IDENTITY);
                    let start=asset.scene.rig.matrices.clone();
                    motion.time_override=Some(frame(&asset.bank.clips[5],0.5));
                    asset.scene.rig.update(Some(&asset.bank),motion,Mat4::IDENTITY);
                    assert!(asset.scene.rig.matrices.iter().zip(start)
                        .any(|(a,b)|a.w_axis.distance(b.w_axis)>1.));
                    continue
                }
                let (time,limit)=match column{
                    HAND=>(840.,4.),POOL=>(50.,5.),DRIP|PREPARE=>(20.,16.),_=>(22.,12.),
                };
                let morph=asset.morph.as_mut().unwrap();
                assert!(morph.sample(time,limit),"{code} {}",source.xa);
                let first=Vec3::from_array(morph.points[0].position);
                assert!(morph.sample(time+2.,limit));
                assert!(morph.points.iter().zip(&asset.scene.batches[0].vertices)
                    .any(|(a,b)|Vec3::from_array(a.position).distance(Vec3::from_array(b.position))>0.01));
                if matches!(column,DRIP|PREPARE){
                    let mut other=source.load(&lib,column,true)?;
                    let alt=other.morph.as_mut().unwrap();
                    assert!(alt.sample(time,limit));
                    assert!(first.distance(Vec3::from_array(alt.points[0].position))>0.25,"{}",source.xa);
                }
                if code=="f70" && column==HAND{assert!(!morph.sample(865.,limit))}
            }
        }
        for (code,column) in [("p10",RELEASE),("a30",PREPARE),("f51",POOL),("f70",HAND),("p41",SPRAY)]{
            assert!(catalog.index(code,column).is_some());
        }
        Ok(())
    }

    #[test]
    #[ignore="requires the local JS3 installation"]
    fn withdrawal_assets_follow_both_openings_in_every_paired_bank()->Result<()>{
        let lib=local()?;
        let catalog=Catalog::read(&lib)?;
        let actors=lib.table("js04_00_00.lst")?;
        let body=lib.model(BASE,"d15_01.xx")?;
        let world=Mat4::from_rotation_translation(Quat::from_rotation_y(1.3),Vec3::new(17.,3.,-8.));
        for (code,target) in [("p10","a10"),("p11","a10"),("p30","a30"),("p31","a30"),
            ("p40","a50"),("p41","a50"),("q40","f50"),("q41","f51"),("q70","f70"),("q80","f70")]{
            let actor=actors.iter().find(|r|r[18]==code).unwrap();
            let bank=Animation::parse(lib.bytes(&actor[2],&actor[3])?)?;
            let mut rig=Rig::default();
            rig.attach(&body,Part::Body,Some(&bank));
            let slots:&[_]=if code.starts_with('p'){
                &[(30,DRIP),(41,PREPARE),(42,PREPARE),(43,DRIP),(44,DRIP),(51,DRIP)]
            }else{&[(26,DRIP),(27,DRIP),(28,DRIP),(29,DRIP),(34,DRIP)]};
            for &(clip,column) in slots{
                let p=Pulse{code,clip,dt:0.25,..Pulse::default()};
                let mut roots=[[Vec3::ZERO;5];2];
                for (i,route) in [Route::Vaginal,Route::Anal].into_iter().enumerate(){
                    let spill=Spill::start(p,route).unwrap();
                    assert_eq!((spill.code,spill.column),(target,column));
                    let source=&catalog.sources[catalog.index(spill.code,spill.column).unwrap()];
                    let mut asset=source.load(&lib,column,spill.route==Route::Anal)?;
                    let (time,fade)=spill.sample(&asset.bank.clips).unwrap();
                    assert!(asset.color.is_finite() && asset.color.w*fade>0.035);
                    assert!(Spill{elapsed:4.5,..spill}.sample(&asset.bank.clips).is_none());
                    let morph=asset.morph.as_mut().unwrap();
                    assert!(morph.sample(time,16.),"{code} #{clip} {route:?}");
                    let mut motion=Motion::new(clip);
                    // A returning pose (P11) or pivot in place (P30) has no
                    // minimum travel. Check for sliding in joint space instead.
                    let mut local_origin=None;
                    for (step,root_at) in roots[i].iter_mut().enumerate(){
                        motion.time_override=Some(frame(&bank.clips[clip],step as f32/4.));
                        rig.update(Some(&bank),motion,world);
                        let runoff=morph.runoff.unwrap();
                        let mount=runoff.mount(&rig).unwrap();
                        assert!(mount.is_finite() && mount.determinant().abs()>1e-6);
                        let root=mount.transform_point3(runoff.origin);
                        let axis=mount.transform_vector3(runoff.axis);
                        let outward=rig.bind_to_world("a01_j_kokan_02").unwrap().transform_vector3(Vec3::NEG_Y);
                        assert!(axis.dot(outward)>0. && axis.length()>2.2,"{code} #{clip} {route:?} buried stream");
                        let distance=root.distance(rig.joint_position("a01_n_sio_01").unwrap());
                        assert!(distance<1.25,"{code} #{clip} {route:?} root error {distance}");
                        let joint=rig.posed_joint("a01_j_kokan_02").unwrap();
                        let origin=local_origin.get_or_insert_with(||joint.inverse().transform_point3(root));
                        let drift=joint.transform_point3(*origin).distance(root);
                        assert!(drift<0.0001,"{code} #{clip} {route:?} attachment drift at {step}/4: {drift}");
                        assert!(morph.points.iter().all(|v|mount.transform_point3(Vec3::from_array(v.position)).is_finite()));
                        *root_at=root;
                    }
                }
                for (v,a) in roots[0].into_iter().zip(roots[1]){
                    assert!(v.distance(a)>0.25,"{code} #{clip} coincident outlets");
                }
            }
        }
        Ok(())
    }

    // Compare each frame against the exact same actors, pose, wardrobe and
    // camera without FX. Keep only a numeric coverage mask; no files or UI.
    #[cfg(feature = "native")]
    fn coverage(gpu:&Renderer,ax:&mut Object,sx:&mut Object,fx:&mut LinkEffects,
        external:bool,hide_player:bool)->Result<Vec<bool>>{
        let (focus,offset)=if external{
            (release_mount(&sx.rig).unwrap().w_axis.truncate(),Vec3::new(20.,2.,-4.))
        }else{
            (ax.rig.joint_position("a01_n_sio_01").unwrap(),Vec3::new(0.,1.,20.))
        };
        let camera=crate::gpu::Camera{eye:focus+offset,focus,fov:43.,hour:12.,inside:true};
        let mut objects=vec![ax];
        if !hide_player{objects.push(sx)}
        gpu.draw_posed(&camera,&mut objects);
        let baseline=gpu.snapshot()?;
        objects.extend(fx.visible());
        gpu.draw_posed(&camera,&mut objects);
        let image=gpu.snapshot()?;
        Ok(image.pixels().zip(baseline.pixels()).map(|(a,b)|
            (0..3).any(|i|a[i].abs_diff(b[i])>=12)).collect())
    }

    #[test]
    #[cfg(feature = "native")]
    #[ignore="requires installed actors, clothing, paired XA and a WGPU adapter"]
    fn installed_manual_releases_move_on_screen_after_separation()->Result<()>{
        use crate::{link_graph,links,profile::Habits,rhythm::{Control,Session},world::Appearance};
        let root=std::env::var("RGSN3_ROOT").unwrap_or_else(|_|crate::DEFAULT_ROOT.into());
        let lib=Library::open(std::path::Path::new(&root))?;
        let sources=links::table(&lib)?;
        let model=lib.characters.keys().next().expect("installed actor");
        // COS2 includes a chest-only 101 and lower 102. Neither slot is a
        // reason to suppress all fragments, even with SX fully dressed.
        let look=Appearance{model:model.clone(),outfit:"COS2".into(),inner_layer:true,..Default::default()};
        let gpu=Renderer::offscreen([640,400])?;
        for code in ["p10","p30","p40"]{
            let banks=sources[code].load(&lib)?;
            let resident=Scene::dressed_group(&lib,banks.ax.as_deref().unwrap(),&look,code)?;
            let mut ax=gpu.upload(resident,banks.ax.clone())?;
            ax.apply_style(&gpu.queue,&look);
            let mut sx=gpu.upload(Scene::player(&lib,banks.sx.as_deref().unwrap())?,banks.sx.clone())?;
            assert!(!sx.draws_player_detail());
            let mut effects=LinkEffects::default();
            for route in [Route::Vaginal,Route::Anal]{
                for finish in [None,Some(false),Some(true)]{
                    let mut s=Session::direct(code,7,route,model,&Habits::default())?;
                    if let Some(external)=finish{s.control(Control::Release{external})?}
                    else{s.control(Control::Withdraw)?}
                    let mut previous:Option<Vec<bool>>=None;
                    let mut frames=0;
                    let mut withdrawing=finish.is_none();
                    let external=finish==Some(true);
                    for _ in 0..500{
                        let dt=0.05;
                        assert_eq!(s.advance(dt,&banks)?,None);
                        let pulse=s.pulse(dt,s.graph().progress(&banks)?);
                        for obj in [&mut ax,&mut sx]{
                            let c=&obj.bank.as_ref().unwrap().clips[pulse.clip];
                            obj.motion.clip=pulse.clip;
                            obj.motion.seconds=pulse.seconds;
                            obj.motion.time_override=Some(link_graph::frame_at(c,pulse.seconds));
                            obj.sample();
                        }
                        effects.update(&lib,&gpu,&ax,&sx,pulse);
                        if !external && !withdrawing{
                            assert!(effects.visible().next().is_none(),"premature runoff");
                            if s.ready(){
                                assert_eq!(s.retained(),Some(route));
                                s.control(Control::Withdraw)?;
                                withdrawing=true;
                            }
                            continue
                        }
                        if finish.is_none(){
                            assert!(effects.visible().next().is_none(),"clean withdrawal");
                            if s.ready(){break}
                            continue
                        }
                        if frames==0 && !(pulse.male_peak || pulse.spill.is_some()){continue}
                        frames+=1;
                        // The preparation loop takes 0.5 s. Compare the same
                        // actor phase half a stream cycle apart, not two
                        // different poses that could move a static sticker.
                        let samples=if external{[4,9]}else{[20,30]};
                        if samples.contains(&frames){
                            if !external{assert!(s.choosing())}
                            let mask=coverage(&gpu,&mut ax,&mut sx,&mut effects,external,!external && code!="p10")?;
                            let pixels=mask.iter().filter(|&&on|on).count();
                            assert!(pixels>=16,"{code} {route:?} {finish:?} frame {frames}: {pixels} visible pixels");
                            if let Some(first)=previous.take(){
                                let moved=mask.iter().copied().zip(first).filter(|(a,b)|a!=b).count();
                                println!("{code} {route:?} external={external}: {pixels} visible pixels, {moved} moved");
                                assert!(moved>=6,"{code} {route:?} {finish:?}: only {moved} pixels moved");
                            }else{previous=Some(mask)}
                        }
                        if frames==(if external{40}else{96}){
                            assert!(effects.visible().next().is_none(),"release did not expire");
                            break
                        }
                    }
                    if finish.is_none(){assert!(s.choosing())}
                    else{assert!(frames>=40 && previous.is_none(),"{code} {route:?} {finish:?}: missing cue")}
                }
            }
        }
        Ok(())
    }

    #[test]
    #[ignore="requires the local JS3 installation"]
    fn q_external_shapes_follow_a_nonsingular_tip_even_during_compression()->Result<()>{
        let lib=local()?;
        let catalog=Catalog::read(&lib)?;
        let actors=lib.table("js04_00_00.lst")?;
        let body=lib.model(BASE,"s15_01.xx")?;
        let world=Mat4::from_rotation_translation(Quat::from_rotation_y(-0.75),Vec3::new(-8.,1.,11.));
        for code in ["q40","q41","q70","q80"]{
            let actor=actors.iter().find(|r|r[18]==code).unwrap();
            let bank=Animation::parse(lib.bytes(&actor[2],&actor[4])?)?;
            let mut rig=Rig::default();
            rig.attach(&body,Part::Player,Some(&bank));
            let mut span=0.;
            for column in RELEASE..=RELEASE+2{
                let source=&catalog.sources[catalog.index(code,column).unwrap()];
                let mut asset=source.load(&lib,column,false)?;
                let c=effect_clip(&asset.bank.clips,1).unwrap();
                span+=duration(c);
                let time=frame(c,0.5);
                let morph=asset.morph.as_mut().unwrap();
                assert!(morph.sample(time,12.));
                let color=asset.bank.color(&asset.material,time).unwrap_or(asset.color);
                assert!(color.is_finite() && color.w>0.035);
                for clip in [26,27,1,2]{
                    let mut motion=Motion::new(clip);
                    motion.time_override=Some(frame(&bank.clips[clip],0.5));
                    rig.update(Some(&bank),motion,world);
                    let mount=release_mount(&rig).unwrap();
                    assert!(mount.is_finite() && mount.determinant()>0.9,"{code} #{clip}");
                    let tip=rig.joint_position("s01_j_kouk_07").unwrap();
                    assert!(mount.w_axis.truncate().distance(tip)<0.01);
                    assert!(morph.points.iter().all(|v|mount.transform_point3(Vec3::from_array(v.position)).is_finite()));
                }
            }
            assert!((1.7..1.8).contains(&span),"{code} release duration {span}");
        }
        Ok(())
    }

    #[test]
    #[ignore="requires the local JS3 installation"]
    fn authored_drip_lands_at_the_actor_floor_track_after_world_transform()->Result<()>{
        let lib=local()?;
        let catalog=Catalog::read(&lib)?;
        let source=&catalog.sources[catalog.index("a10",DRIP).unwrap()];
        let mut asset=source.load(&lib,DRIP,false)?;
        let morph=asset.morph.as_mut().unwrap();
        assert!(morph.sample(20.,16.));
        let actor=lib.table("js04_00_00.lst")?.into_iter().find(|r|r[18]=="a10").unwrap();
        let bank=Animation::parse(lib.bytes(&actor[2],&actor[3])?)?;
        let mut rig=Rig::default();
        rig.attach(&lib.model(BASE,"d15_01.xx")?,Part::Body,Some(&bank));
        let mut motion=Motion::new(48);
        let time=bank.clips[48].start;
        motion.time_override=Some(time);
        let world=Mat4::from_rotation_translation(Quat::from_rotation_y(1.),Vec3::new(27.,4.,31.));
        rig.update(Some(&bank),motion,world);
        let mount=rig.bind_to_world("a01_j_kokan_02").unwrap();
        let floor=world.transform_point3(bank.sample(bank.track("a01_n_siru_01").unwrap(),time).unwrap().translation);
        let nearest=morph.points.iter().map(|p|mount.transform_point3(Vec3::from_array(p.position)).distance(floor))
            .fold(f32::INFINITY,f32::min);
        assert!(nearest<0.6,"landing error: {nearest}");
        let root=mount.transform_point3(Vec3::from_array(morph.points[0].position));
        assert!(root.distance(rig.joint_position("a01_n_sio_01").unwrap())<0.8);
        Ok(())
    }
}
