//! Assemble linked XX models onto the body skeleton, then sample XA in local space.
use crate::{xa::Animation,xx::Model};
use glam::{Mat4,Vec3,Quat};
use std::{collections::HashMap,sync::Arc};
#[path = "contact.rs"]
mod contact;
#[path = "family_pose.rs"]
pub mod family_pose;
#[path = "spar_pose.rs"]
pub mod spar_pose;

#[derive(Clone,Copy,Debug,PartialEq,Eq,Hash)]
pub enum Part {
    Scene,Player,PlayerOutfit,PlayerBody,PlayerDetail,Body,Head,Hair,Clothing(u16),Prop,
}

#[derive(Clone,Copy,Debug,Default)]
pub struct Motion{
    pub clip:usize,
    pub seconds:f32,
    pub from:Option<(usize,f32)>,
    pub blend:f32,
    pub look:f32,
    pub time_override:Option<f32>,
    pub sequence:Option<crate::sequence::Route>,
    from_end:bool,
    pub sway:f32,
    velocity:f32,
    phase:f32,
}

impl Motion{
    pub fn new(clip:usize)->Self{Self{clip,blend:1.,..Self::default()}}
    /// Carry surplus frame time into the next bridge. Missing optional clips
    /// degrade to the destination pose, not to animation frame zero.
    pub fn sequence(&mut self,target:usize,dt:f32,bank:Option<&Animation>){
        let Some(bank)=bank else{self.tick(target,dt);return};
        let target=if bank.clips.get(target).is_some_and(|c|!c.name.is_empty()){target}else{1};
        if self.sequence.is_none() && self.clip==target{self.tick(target,dt);return}
        let resident=bank.clips.get(431).is_some_and(|c|!c.name.is_empty());
        // Moving must not drag a crouching/lying actor across the floor while
        // a multi-step rise is still playing. Hand release has its own track.
        let moving = matches!(target,2|3) || (resident && matches!(target,301..=304|307));
        // A desk exit has a matching simulation hold. Unlike a free floor
        // pose it must finish lowering the utensils and standing in place.
        if moving && !matches!(self.clip,120..=129) && !(resident && crate::sequence::desk_motion(self.clip)) {
            self.sequence = None;
            self.tick(target,dt);
            return
        }
        let mut route=match self.sequence.take(){
            Some(r) if r.target==target=>r,
            Some(mut r) if crate::sequence::same_hand_route(r.target,target)=>{r.target=target;r},
            // Both actors must reach out, even when rejoining during the
            // previous hand release or interrupting a locomotion bridge.
            Some(_) if matches!(target,122..=127)=>crate::sequence::Route::between(1,target,resident),
            // Finish the visible bridge only. Locomotion remains interruptible.
            Some(r)=>match r.retarget(target,resident){
                Some(route)=>route,
                None=>{self.tick(target,dt);return},
            },
            None=>crate::sequence::Route::between(self.clip,target,resident),
        };
        let mut time=dt;
        let mut carried=false;
        while let Some(id)=route.current(){
            let Some(c)=bank.clips.get(id).filter(|c|!c.name.is_empty()) else{let _=route.next();continue};
            let duration=(c.end-c.start)*c.speed.clamp(0.25,4.)/30.;
            if !(0.001..=8.).contains(&duration){let _=route.next();continue}
            let left=(duration-if self.clip==id{self.seconds}else{0.}).max(0.);
            self.tick(id,time.min(left));
            if carried{self.from_end=true;}
            if time<left{self.sequence=Some(route);return}
            time-=left;let _=route.next();carried=true;
        }
        self.tick(target,time);
        self.from_end=carried;
    }
    pub fn tick(&mut self,clip:usize,dt:f32){
        // Damped hair suspension in neck space. Substeps keep fast-forward stable.
        let (speed,amplitude)=match clip{3|125|127=>(15.,0.055),2|124|126=>(9.,0.032),_=>(2.,0.004)};
        let steps=(dt*90.).ceil().clamp(1.,90.) as usize;
        let h=dt.min(1.)/steps as f32;
        for _ in 0..steps{
            self.phase=(self.phase+speed*h).rem_euclid(std::f32::consts::TAU);
            let target=self.phase.sin()*amplitude;
            self.velocity+=((target-self.sway)*160.-self.velocity*16.)*h;
            self.sway=(self.sway+self.velocity*h).clamp(-0.08,0.08);
        }
        if self.clip!=clip{
            self.from_end=false;
            self.from=Some((self.clip,self.seconds));
            self.seconds=0.;
            self.clip=clip;
            self.blend=0.;
        }
        self.seconds+=dt;
        self.blend=(self.blend+dt*5.5).min(1.);
        if self.blend>=1.{self.from=None}
    }
}

struct Joint{
    parent:Option<usize>,
    local:Mat4,
    track:Option<usize>,
    garment_track:Option<(usize,usize)>,
    head_turn:bool,
    head_mount:bool,
    hair:bool,
    correction:u8,
}
struct Influence{
    joint:usize,
    inverse:Mat4,
}

#[derive(Default)]
pub struct Rig{
    joints:Vec<Joint>,
    bind:HashMap<String,usize>,
    palette:Vec<Influence>,
    pub(crate) pose:Vec<Mat4>,
    pub matrices:Vec<Mat4>,
    pub garment_banks:Vec<Arc<Animation>>,
    pub head_scale:Option<f32>,
    pub shadow:Option<usize>,
}
pub struct Attachment{
    pub joints:Vec<usize>,
    pub by_name:HashMap<String,usize>,
}


impl Rig {
    fn insert(&mut self,parent:Option<usize>,local:Mat4,track:Option<usize>,head_turn:bool)->usize{
        let index=self.joints.len();
        self.joints.push(Joint{parent,local,track,garment_track:None,head_turn,head_mount:false,hair:false,correction:0});
        self.pose.push(parent.map(|p|self.pose[p]*local).unwrap_or(local));
        index
    }
    pub fn attach(&mut self,model:&Model,part:Part,animation:Option<&Animation>)->Attachment{
        self.attach_with_garment(model,part,animation,None)
    }
    pub fn attach_with_garment(&mut self,model:&Model,part:Part,animation:Option<&Animation>,garment:Option<Arc<Animation>>)->Attachment{
        let garment_tracks:HashMap<String,usize>=garment.as_ref().map(|bank|{
            model.frames.iter().filter_map(|f|bank.track(&f.name).map(|track|(f.name.to_ascii_lowercase(),track))).collect()
        }).unwrap_or_default();
        let garment_index=garment.map(|bank|{
            self.garment_banks.push(bank);self.garment_banks.len()-1
        });
        let mount=if matches!(part,Part::Head|Part::Hair|Part::Clothing(401..=405)){
            self.bind.get("a01_j_neck_02").copied().map(|neck|{
                let id=self.insert(Some(neck),self.pose[neck].inverse(),None,false);
                self.joints[id].head_mount=true;
                self.joints[id].hair=part==Part::Hair;
                id
            })
        }else{None};
        let mut joints=Vec::with_capacity(model.frames.len());
        let mut by_name=HashMap::new();
        for f in &model.frames{
            let key=f.name.to_ascii_lowercase();
            let parent=f.parent.map(|i|joints[i]).or(mount);
            let share=matches!(part,Part::Clothing(_)) && (key.starts_with("a01_") || key.starts_with("ac01_n_")) && f.meshes.is_empty();
            let index=if let Some(id)=self.bind.get(&key).copied().filter(|_|share){id}
            else{
                let track=animation.and_then(|b|b.track(&key));
                let id=self.insert(parent,f.local,track,key.ends_with("_j_neck_02"));
                // Shared body joints stay actor-driven. Only garment-owned
                // joints receive the metadata-selected secondary XA track.
                if matches!(part,Part::Clothing(_)){
                    self.joints[id].garment_track=garment_index
                        .and_then(|bank|garment_tracks.get(&key).map(|&track|(bank,track)));
                }
                id
            };
            if matches!(part,Part::Body|Part::Player)
                || (part==Part::Head && (key.starts_with("ac01_n_") || key=="s01_j_kuchtop_01")){
                self.bind.insert(key.clone(),index);
            }
            joints.push(index);
            by_name.insert(key,index);
        }
        Attachment{joints,by_name}
    }
    pub fn influence(&mut self,joint:usize,inverse:Mat4)->u32{
        let id=self.palette.len() as u32;
        self.palette.push(Influence{joint,inverse});
        self.matrices.push(self.pose[joint]*inverse);
        id
    }
    pub fn update(&mut self,bank:Option<&Animation>,motion:Motion,world:Mat4){
        let time=motion.time_override.or_else(||bank?.clips.get(motion.clip).map(|c|c.frame(motion.seconds))).unwrap_or(0.);
        let prev=motion.from.and_then(|(idx,t)|bank?.clips.get(idx).map(|c|if motion.from_end{c.end}else{c.frame(t)}));
        let seconds_at=|clip:&crate::xa::Clip,frame:f32|(frame-clip.start).max(0.)*clip.speed.clamp(0.25,4.)/30.;
        let event_seconds=motion.time_override.and_then(|frame|bank?.clips.get(motion.clip).map(|c|seconds_at(c,frame)))
            .unwrap_or(motion.seconds);
        let previous_seconds=motion.from.and_then(|(idx,t)|{
            let c=bank?.clips.get(idx)?;let frame=if motion.from_end{c.end}else{c.frame(t)};Some(seconds_at(c,frame))
        });
        for (i,joint) in self.joints.iter().enumerate(){
            let mut local=joint.local;
            if joint.head_mount{
                local=Mat4::from_scale(Vec3::splat(self.head_scale.unwrap_or(1.)))*local;
                if joint.hair{local=Mat4::from_rotation_z(motion.sway)*local;}
            }
            if let (Some(b),Some(track))=(bank,joint.track){
                if let Some(p)=b.sample(track,time){
                    local=if let Some(old)=prev.and_then(|t|b.sample(track,t)){
                        old.mix(p,motion.blend).matrix()
                    }else{p.matrix()};
                }
            }
            if let Some((bank_index,track))=joint.garment_track{
                if let Some(garment)=self.garment_banks.get(bank_index){
                    let frame=|clip:&crate::xa::Clip,seconds:f32,wrap:bool|if wrap{clip.frame(seconds)}else{
                        (clip.start+seconds.max(0.)*30./clip.speed.clamp(0.25,4.)).min(clip.end)
                    };
                    if let Some(clip)=garment.clips.get(motion.clip).filter(|c|!c.name.is_empty()){
                        let now=frame(clip,event_seconds,motion.time_override.is_none());
                        if let Some(p)=garment.sample(track,now){
                            let old=motion.from.and_then(|(idx,_)|garment.clips.get(idx)).zip(previous_seconds)
                                .and_then(|(clip,seconds)|garment.sample(track,frame(clip,seconds,false)));
                            local=if let Some(old)=old{old.mix(p,motion.blend).matrix()}else{p.matrix()};
                        }
                    }
                }
            }
            if joint.head_turn && motion.look!=0.{
                local*=Mat4::from_quat(Quat::from_rotation_y(motion.look.clamp(-0.72,0.72)));
            }
            let base=joint.parent.map(|p|self.pose[p]).unwrap_or(world);
            self.pose[i]=base*local;
        }
        self.skin_matrices();
    }
    fn skin_matrices(&mut self) {
        for (i,influence) in self.palette.iter().enumerate(){
            self.matrices[i]=self.pose[influence.joint]*influence.inverse;
        }
    }
    /// Only map frames that cannot be moved by any ancestor may be baked
    /// into a static mesh. Animated doors and particle emitters stay live.
    #[cfg(not(feature = "native"))]
    pub(crate) fn fixed_palette(&self)->Vec<bool>{
        let mut fixed=Vec::with_capacity(self.joints.len());
        for j in &self.joints{
            fixed.push(j.track.is_none() && j.garment_track.is_none() && j.parent.is_none_or(|p|fixed[p]));
        }
        self.palette.iter().map(|p|fixed[p.joint]).collect()
    }
    pub fn animated_joints(&self)->usize{
        self.joints.iter().filter(|joint|joint.track.is_some()).count()
    }
    pub fn authored_garment_joints(&self)->usize{
        self.joints.iter().filter(|joint|joint.garment_track.is_some()).count()
    }
    pub fn authored_garment_matrices(&self)->Vec<Mat4>{
        self.joints.iter().enumerate().filter(|(_,joint)|joint.garment_track.is_some())
            .map(|(i,_)|self.pose[i]).collect()
    }
    /// Attachment points are sampled after the actor, including its world transform.
    pub(crate) fn posed_joint(&self,name:&str)->Option<Mat4>{
        self.bind.get(name).map(|&i|self.pose[i])
    }
    /// Some attached models author vertices in the body's original bind space.
    pub(crate) fn bind_to_world(&self,name:&str)->Option<Mat4>{
        let mut i=*self.bind.get(name)?;
        let posed=self.pose[i];
        let mut bind=self.joints[i].local;
        while let Some(parent)=self.joints[i].parent{
            i=parent;
            bind=self.joints[i].local*bind;
        }
        (bind.determinant().abs()>1e-6).then(||posed*bind.inverse())
    }
    pub fn joint_position(&self,name:&str)->Option<Vec3>{
        self.bind.get(name).or_else(||self.bind.get(&name.to_ascii_lowercase()))
            .map(|&i|self.pose[i].w_axis.truncate())
    }
}

