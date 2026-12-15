//! Native scene effect bindings. Read the PTCL attachment names, not executable
//! expressions. Unresolved emitters are skipped rather than placed at the origin.
use crate::{error,Result,io::Reader,library::{Library,Location},xx::Model,scene::{Scene,Batch,Pass,Surface,Point},rig::Part,gpu::Camera};
use glam::{Vec3,Mat4};
use std::{collections::BTreeSet,sync::Arc};

#[derive(Clone,Copy,Debug)]
pub struct Glare {pub gain:f32,pub spread:f32}
impl Glare{
    pub fn parse(bytes:&[u8])->Result<Self>{
        let mut r=Reader::new(bytes);
        if bytes.len()!=32 || r.u32()?!=1{return Err(error("未知光晕格式"))}
        r.skip(1)?;let scale=r.f32()?;r.skip(1)?;
        let amount=r.f32()?;let wide=r.f32()?;let tall=r.f32()?;
        r.skip(1)?;let radius=r.f32()?;let falloff=r.f32()?;
        let gain=(scale*amount).clamp(0.08,1.4);
        let spread=((wide+tall)*0.35+radius*0.015+falloff*0.04).clamp(0.45,2.4);
        Ok(Self{gain,spread})
    }
}

pub fn bindings(bytes:&[u8])->Result<Vec<String>>{
    let mut r=Reader::new(bytes);
    if r.u32()?!=1{return Err(error("未知粒子版本"))}
    r.skip(1)?;
    let count=r.count(512,"发射器")?;
    if !(1.0..=16.0).contains(&r.f32()?){return Err(error("粒子数据版本异常"))}
    let mut names=BTreeSet::new();
    // A v1 container may carry multiple node references per emitter as well
    // as embedded images. Accept only bounded, length-prefixed ASCII keys.
    for (offset,header) in bytes.windows(4).enumerate().skip(13){
        let len=header[0] as usize;
        if len<6 || len>96 || header[1..]!=[0,0,0]{continue}
        let Some(raw)=bytes.get(offset+4..offset+4+len) else{continue};
        if raw[len-1]!=255 || !raw[..len-1].iter().all(|b|(!*b).is_ascii_alphanumeric() || matches!(!*b,b'_'|b'-')){continue}
        let key=crate::io::inverted(raw).to_ascii_lowercase();
        if key.contains("_n_"){names.insert(key);}
        if names.len()>=256{break}
    }
    Ok(names.into_iter().take(count.saturating_mul(2)).collect())
}

#[derive(Clone,Copy)]
enum Kind{Lamp,Sun,Moon,Petal,Spray,Firefly}
struct Sprite{matrix:usize,frame:Option<usize>,origin:Vec3,kind:Kind,size:f32}
#[derive(Default)]
pub struct Effects{sprites:Vec<Sprite>,pub enabled:bool,pub glare:Option<Glare>}
impl Effects{
    pub fn len(&self)->usize{self.sprites.len()}
    pub fn is_empty(&self)->bool{self.sprites.is_empty()}
    pub fn update(&self,camera:&Camera,clock:f32,poses:&[Mat4],matrices:&mut [Mat4]){
        let front=(camera.focus-camera.eye).normalize_or_zero();
        let right=Vec3::Y.cross(front).normalize_or_zero();
        let up=front.cross(right);
        let daylight=(6.0..18.5).contains(&camera.hour);
        for (i,s) in self.sprites.iter().enumerate(){
            let seed=i as f32*7.13;
            let phase=clock+seed;
            let mut center=s.frame.and_then(|i|poses.get(i)).map_or(s.origin,|pose|pose.w_axis.truncate());let mut size=s.size;
            let mut rotation=0.;let mut aspect=1.;
            match s.kind{
                Kind::Lamp=>size*=1.+0.08*(phase*6.).sin(),
                Kind::Sun|Kind::Moon=>{
                    if daylight!=matches!(s.kind,Kind::Sun){size=0.;}
                    size*=camera.eye.distance(center).clamp(30.,1800.)*0.025;
                }
                Kind::Petal=>{
                    let base=camera.focus;
                    center=Vec3::new(base.x+(seed*31.-base.x+clock*0.7).rem_euclid(62.)-31.,
                        base.y+(seed*7.-base.y-clock*1.4).rem_euclid(33.)-13.,
                        base.z+(seed*13.-base.z).rem_euclid(60.)-30.);
                    center.x+=phase.sin();rotation=phase*1.4;aspect=0.54+0.31*(phase*3.).sin();
                }
                Kind::Spray=>{
                    let age=phase.rem_euclid(1.3);
                    center+=Vec3::new(seed.sin()*age*3.,age*(6.-age*5.),seed.cos()*age*2.);
                    size*=(age/1.3*std::f32::consts::PI).sin();
                }
                Kind::Firefly=>{
                    center+=Vec3::new(phase.sin()*3.,(phase*0.35).sin()*2.,phase.cos());
                    size*=0.65+0.35*(phase*2.).sin();
                }
            }
            if !self.enabled{size=0.;}
            let (sin,cos)=rotation.sin_cos();
            matrices[s.matrix]=Mat4::from_cols(((right*cos+up*sin)*size).extend(0.),
                ((up*cos-right*sin)*size*aspect).extend(0.),front.extend(0.),center.extend(1.));
        }
    }
}

pub fn binding(model:&Model,name:&str)->Option<usize>{
    model.frames.iter().position(|f|{
        let p=f.world.w_axis.truncate();
        f.name.eq_ignore_ascii_case(name) && p.is_finite() && p.length_squared()>=0.001
    })
}

pub fn attach(scene:&mut Scene,model:&Model,lib:&Library,map:&Location,night:bool){
    let choice=usize::from(night);
    let read=|name:&str|if name=="0" || name.is_empty(){None}else{lib.bytes(&map.pack,name).ok()};
    let glare=read(&map.glare[choice]).and_then(|b|Glare::parse(&b).ok());
    let nodes=read(&map.ptcl[choice]).and_then(|b|bindings(&b).ok()).unwrap_or_default();
    scene.effects.glare=glare;scene.effects.enabled=true;
    let mut sparks=Vec::new();
    for name in nodes{
        let Some(frame)=binding(model,&name) else{continue};
        let center=model.frames[frame].world.w_axis.truncate();
        let (kind,size,copies)=if name.ends_with("_sun"){(Kind::Sun,1.,1)}
            else if name.ends_with("_moon"){(Kind::Moon,0.7,1)}
            else if name.contains("shibuki")||name.contains("nami")||name.contains("taki"){(Kind::Spray,0.42,6)}
            else if name.contains("hoshi")||name.contains("kirari"){(Kind::Firefly,0.28,2)}
            else{(Kind::Lamp,1.55,1)};
        for _ in 0..copies{sparks.push((center,kind,size,Some(frame)));}
    }
    if matches!(map.id,0|15|51|71|99){for _ in 0..62{sparks.push((Vec3::ZERO,Kind::Petal,0.13,None));}}
    if sparks.is_empty(){return}
    let image=image::RgbaImage::from_fn(32,32,|x,y|{
        let d=((x as f32-15.5).powi(2)+(y as f32-15.5).powi(2))/240.;
        let alpha=(1.-d).max(0.).powi(3);
        image::Rgba([255,255,255,(alpha*255.) as u8])
    });
    let texture=Arc::new(image);
    for (kind_id,color) in [[1.,0.73,0.39,0.22],[1.,0.88,0.58,0.35],[0.64,0.8,1.,0.26],
        [1.,0.72,0.78,0.88],[0.51,0.78,1.,0.45],[1.,0.94,0.68,0.68]].into_iter().enumerate(){
        let mut batch=Batch{name:format!("ambient_fx_{kind_id}"),pass:if kind_id==3{Pass::Glass}else{Pass::Light},
            surface:Surface{color,params:[3.,0.,0.,0.]},texture:texture.clone(),vertices:vec![],indices:vec![],part:Part::Prop,facial:vec![]};
        for &(origin,kind,size,frame) in sparks.iter().filter(|v|v.1 as usize==kind_id){
            if scene.effects.len()>=256{break}
            let index=scene.rig.influence(0,Mat4::IDENTITY);
            scene.effects.sprites.push(Sprite{matrix:index as usize,frame,origin,kind,size});
            let first=batch.vertices.len() as u32;
            for (x,y) in [(-1.,-1.),(-1.,1.),(1.,1.),(1.,-1.)]{
                batch.vertices.push(Point{position:[x,y,0.],normal:[0.,0.,-1.],uv:[0.5+0.5*x,0.5-0.5*y],
                    indices:[index;4],weights:[1.,0.,0.,0.]});
            }
            batch.indices.extend([first,first+1,first+2,first,first+2,first+3]);
        }
        if !batch.indices.is_empty(){scene.batches.push(batch);}
    }
}
