//! A pinned, damped chain down the length of an outer layer. Motion is in
//! garment-local space and applied to bind vertices before skinning. The GPU
//! buffer is never read back, and seams at equal heights share the same offset.
use crate::{rig::Part,scene::Point};
use glam::{Vec2,Vec3};

const LEVELS:usize=7;
#[derive(Default)]
struct Chain { x:[Vec2;LEVELS],v:[Vec2;LEVELS] }
impl Chain {
    fn step(&mut self,dt:f32,target:Vec2,stiffness:f32){
        let n=(dt*120.).ceil().clamp(1.,48.) as usize;
        let h=dt.clamp(0.,0.4)/n as f32;
        for _ in 0..n{
            let old=self.x;
            for j in 1..LEVELS{
                let t=j as f32/(LEVELS-1) as f32;
                let curve=old[j-1]+old[(j+1).min(LEVELS-1)]-old[j]*2.;
                let force=(target*t*t-old[j])*(64.*stiffness)+curve*142.-self.v[j]*12.;
                self.v[j]=(self.v[j]+force*h).clamp_length_max(5.);
                self.x[j]=(old[j]+self.v[j]*h).clamp_length_max(0.38*t);
            }
        }
    }
    fn sample(&self,t:f32)->Vec2{
        let u=t.clamp(0.,1.)*(LEVELS-1) as f32;let j=(u as usize).min(LEVELS-2);
        self.x[j].lerp(self.x[j+1],u-j as f32)
    }
}
struct Panel{offset:usize,base:Vec<Point>,buffer:Vec<Point>,depth:Vec<f32>,coat:bool}
#[derive(Default)]
pub struct Cloth{
    panels:Vec<Panel>,hem:Chain,coat:Chain,phase:f32,previous:Option<(Vec3,f32)>,
    velocity:Vec2,dirty:bool,disabled:bool,
}
impl Cloth {
    pub fn attach(&mut self,part:Part,offset:usize,points:&[Point]){
        if !matches!(part,Part::Clothing(202|203)) || points.len()<3{return}
        let coat=part==Part::Clothing(202);
        // Use shared height thresholds, not per-material extrema (split seams).
        let (waist,drop)=if coat{(14.6,3.2)}else{(10.4,4.8)};
        let depth:Vec<_>=points.iter().map(|v|{
            let p=v.position;
            let free=((waist-p[1])/drop).clamp(0.,1.);
            let cuff=((p[1]-1.6)/3.).clamp(0.,1.);
            let sleeve=if coat{((3.25-p[0].abs())/1.35).clamp(0.,1.)}else{1.};
            // Short jackets can consist solely of shoulder-height sleeves.
            // Their inner seam stays fixed; only the cuff receives a slight lag.
            let arm=if coat && p[1]>14.6{((p[0].abs()-2.6)/4.).clamp(0.,1.)*0.40}else{0.};
            (free*cuff*sleeve).max(arm)
        }).collect();
        if depth.iter().any(|&v|v>0.001){self.panels.push(Panel{offset,base:points.to_vec(),buffer:points.to_vec(),depth,coat});}
    }
    pub fn advance(&mut self,pos:Vec3,yaw:f32,clip:usize,dt:f32,amount:f32){
        if self.panels.is_empty(){return}
        let last=self.previous.replace((pos,yaw));
        let (prev,angle)=last.unwrap_or((pos,yaw));
        let delta=pos-prev;
        if amount<=0. && self.disabled{return}
        self.disabled=amount<=0.;
        if dt<=0. || delta.length_squared()>144. || amount<=0.{
            if dt>0. || amount<=0.{self.hem=Chain::default();self.coat=Chain::default();self.velocity=Vec2::ZERO;self.dirty=true;}
            return
        }
        let (s,c)=yaw.sin_cos();let local=Vec2::new(delta.x*c-delta.z*s,delta.x*s+delta.z*c);
        let v=(local/dt.max(0.001)).clamp_length_max(48.);
        let dv=(v-self.velocity).clamp_length_max(26.);self.velocity=v;
        let turn=((yaw-angle).sin()/dt.max(0.001)).clamp(-5.,5.);
        let (rate,gait)=match clip{3|125=>(11.,0.13),2|124=>(7.,0.075),_=>(1.7,0.009)};
        self.phase=(self.phase+dt*rate).rem_euclid(std::f32::consts::TAU);
        let wind=Vec2::new(gait*self.phase.sin()-0.042*turn,0.45*gait*(self.phase*2.).cos());
        let target=((wind-v*0.005-dv*0.015)*amount.clamp(0.,1.5)).clamp_length_max(0.36);
        self.hem.step(dt,target,1.);self.coat.step(dt,target*0.85,0.68);self.dirty=true;
    }
    /// The exact bind-space vertices last submitted to the renderer.
    pub(crate) fn rendered_points(&self,offset:usize)->Option<&[Point]>{
        self.panels.iter().find(|p|p.offset==offset).map(|p|p.buffer.as_slice())
    }
    /// Evaluate the pending simulation into the shared CPU/render vertex input.
    pub(crate) fn update_buffers(&mut self){
        for panel in &mut self.panels{
            let chain=if panel.coat{&self.coat}else{&self.hem};
            for ((p,orig),&t) in panel.buffer.iter_mut().zip(&panel.base).zip(&panel.depth){
                let d=chain.sample(t);let [x,y,z]=orig.position;
                // Keep a small outward allowance at the hem during abrupt turns.
                let radial=Vec2::new(x,z).normalize_or_zero();
                let d=d+radial*(-d.dot(radial)).max(0.)*0.8;
                p.position=[x+d.x,y+0.16*d.length_squared(),z+d.y];
            }
        }
    }
    pub fn write(&mut self,q:&wgpu::Queue,gpu:&wgpu::Buffer){
        if !self.dirty{return}
        self.dirty=false;
        self.update_buffers();
        for panel in &self.panels{
            q.write_buffer(gpu,(panel.offset*std::mem::size_of::<Point>()) as u64,bytemuck::cast_slice(&panel.buffer));
        }
    }
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn rendered_inputs_keep_pins_and_follow_cloth_until_reset(){
        let points:Vec<_>=[14.6,12.,9.].into_iter().map(|y|Point{
            position:[0.,y,0.],normal:[0.,0.,1.],uv:[0.;2],indices:[0;4],weights:[1.,0.,0.,0.],
        }).collect();
        let mut cloth=Cloth::default();
        cloth.attach(Part::Clothing(202),17,&points);
        for _ in 0..30{cloth.advance(Vec3::ZERO,0.,3,0.05,1.);}
        // Before submission, picking still sees the last rendered inputs.
        assert_eq!(cloth.rendered_points(17).unwrap()[2].position,points[2].position);
        cloth.update_buffers();
        let rendered=cloth.rendered_points(17).unwrap();
        assert_eq!(rendered[0].position,points[0].position);
        let hem=Vec3::from_array(rendered[2].position)-Vec3::from_array(points[2].position);
        assert!(hem.length()>0.001 && hem.length()<0.39);
        // Deformation must preserve the skinning inputs as the hem moves.
        assert_eq!(rendered[2].indices,points[2].indices);
        assert_eq!(rendered[2].weights,points[2].weights);
        cloth.advance(Vec3::ZERO,0.,3,0.05,0.);
        cloth.update_buffers();
        for (rendered,base) in cloth.rendered_points(17).unwrap().iter().zip(points){
            assert_eq!(rendered.position,base.position);
        }
    }
    #[test]
    fn pinned_bounded_and_damped(){
        let mut c=Chain::default();
        for _ in 0..100{c.step(0.4,Vec2::new(1.,-1.),1.);assert_eq!(c.sample(0.),Vec2::ZERO);assert!(c.sample(1.).length()<0.381);}
        assert!(c.sample(1.).length()>0.1);
        for _ in 0..60{c.step(0.05,Vec2::ZERO,1.);}
        assert!(c.sample(1.).length()<0.001);
    }
}
