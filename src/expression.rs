//! Optional facial XA tracks. Apply deltas in bind space, before GPU skinning.
use crate::{io::Reader,scene::Point,world::Appearance,Result,error};
use glam::Vec3;
use std::collections::HashMap;

#[derive(Default)]
pub struct Shapes(HashMap<String,Vec<Vec3>>);
impl Shapes {
    pub fn parse(bytes:&[u8])->Result<Self>{
        let mut r=Reader::new(bytes);
        if r.u32()?!=3 || r.take(4)?!=[0,0,0,1]{return Err(error("不支持的表情库"))}
        for _ in 0..r.count(512,"面部组")?{
            r.skip(1)?;
            let n=r.count(65536,"面部索引")?;
            r.skip(n*4)?;r.name()?;
        }
        let mut shapes=HashMap::new();
        for _ in 0..r.count(4096,"表情")?{
            let n=r.count(65536,"表情顶点")?;
            let xyz=r.take(n*12)?;r.skip(n*12)?;
            let key=r.name()?.to_ascii_lowercase();
            if key.starts_with("00_") || key.starts_with("09_") || key.starts_with("o09_") || key.starts_with("10_") {
                let mut v=Reader::new(xyz);
                let points=(0..n).map(|_|v.vec3()).collect::<Result<Vec<_>>>()?;
                shapes.insert(key,points);
            }
        }
        if !shapes.contains_key("00_kao"){return Err(error("找不到面部基准"))}
        Ok(Self(shapes))
    }
    // Bind a track once per patch, not once per vertex of a subdivided face.
    pub(crate) fn part_weights(&self,name:&str)->impl Fn(u32,Vec3)->Weights + '_ {
        let part=name.strip_prefix("o01_").unwrap_or(name);
        let brow=part=="mayu";
        let eye_part=brow || part.starts_with("me") || part.starts_with("matuge");
        let pupil=part.starts_with("metama") || part.starts_with("mehi");
        let lip_part=part=="kutibiru";
        let face=part=="kao";
        let [rest,open,speak,smile]=["00","09","o09","10"].map(|prefix|
            self.0.get(&format!("{prefix}_{part}")).map_or(&[][..],Vec::as_slice));
        move |index,pos|{
            let delta=|a:&[Vec3],b:&[Vec3]|{
                let i=index as usize;
                a.get(i).zip(b.get(i)).map(|(a,b)|*a-*b)
                    .filter(|v|v.length_squared()<0.36).unwrap_or_default()
            };
            let eye=eye_part || (face && pos.y>18.15 && pos.y<18.85 && pos.z>0.65);
            let lip=lip_part || (face && pos.y<18.12 && pos.z>0.81 && pos.x.abs()<0.39);
            Weights{
                blink:if eye{delta(rest,open)}else{Vec3::ZERO},
                speak:if lip{delta(speak,rest)}else{Vec3::ZERO},
                smile:if lip{delta(smile,rest)}else{Vec3::ZERO},
                eye,lip,brow,pupil,
            }
        }
    }
}
#[derive(Clone,Copy,Default)]
pub struct Weights{blink:Vec3,speak:Vec3,smile:Vec3,eye:bool,lip:bool,brow:bool,pupil:bool}
#[derive(Clone,Copy,Default,PartialEq)]
pub struct Pose{pub blink:f32,pub mouth:f32,pub smile:f32,pub gaze:f32}
#[derive(Default)]
pub struct FaceStream{
    pub offset:usize,
    pub original:Vec<Point>,pub weights:Vec<Weights>,
    output:Vec<Point>,last:Option<Pose>,
}
impl FaceStream{
    /// Bind-space input most recently submitted to the GPU, or the initial mesh.
    pub(crate) fn rendered_points(&self)->&[Point]{
        if self.output.is_empty(){&self.original}else{&self.output}
    }
    pub fn invalidate(&mut self){self.last=None;}
    pub fn write(&mut self,queue:&wgpu::Queue,vertices:&wgpu::Buffer,pose:Pose,style:&Appearance){
        if self.original.is_empty() || self.last==Some(pose){return}
        self.last=Some(pose);
        self.output.clone_from(&self.original);
        for (v,w) in self.output.iter_mut().zip(&self.weights){
            let mut p=Vec3::from_array(v.position);
            p+=w.blink*pose.blink+w.speak*pose.mouth+w.smile*pose.smile;
            if w.brow{p.y+=style.brow_height;}
            if w.pupil{p.x+=pose.gaze*0.04;}
            if w.eye{p.x+=p.x.signum()*0.38*(style.eye_spacing-1.);}
            if w.lip{p.x*=style.lip_width;}
            let f=&style.features;
            // Weight edits in head-local coordinates. Fade at the boundary
            // rather than splitting the face mesh at a hard selection edge.
            let face=((p.z-0.58)/0.36).clamp(0.,1.);
            let chin=((18.04-p.y)/0.58).clamp(0.,1.)*face;
            let cheek=(1.-((p.y-18.15)/0.42).abs()).max(0.)*face;
            let nose=(1.-(p.x/0.23).abs()).max(0.)*(1.-((p.y-18.2)/0.19).abs()).max(0.)*face;
            p.x*=1.+chin*f.jaw*0.10+cheek*f.cheeks*0.055;
            p.y-=chin*f.chin*0.075;
            p.z+=nose*f.nose*0.08;
            if w.eye{
                let side=(p.x.abs()-0.38).clamp(-0.34,0.34);
                p.y+=f.eye_height*0.05+side*f.tilt*0.16;
                if !w.brow{p.y+=(p.y-18.59).clamp(-0.25,0.25)*f.eye_size*0.12;}
            }
            if w.lip{p.y+=f.mouth_height*0.048;}
            p.x*=style.face_width;
            v.position=p.to_array();
        }
        queue.write_buffer(vertices,(self.offset*std::mem::size_of::<Point>()) as u64,bytemuck::cast_slice(&self.output));
    }
}
