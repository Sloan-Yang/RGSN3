//! XA v2/v3 clip tables and transform tracks. Keep the dense tracks packed so a
//! crowd can share a bank without expanding every key into a 4x4 matrix.
use crate::{Result,error,io::Reader};
use glam::{Mat4,Vec3,Vec4,Quat};
use std::collections::HashMap;

const CLIP_COUNT:usize=1024;
const CLIP_SIZE:usize=108;
const KEY_SIZE:usize=52;

#[derive(Debug,Clone)]
pub struct Clip{
    pub name:String,
    pub speed:f32,
    pub start:f32,
    pub end:f32,
}

impl Clip{
    pub fn frame(&self,seconds:f32)->f32{
        let span=(self.end-self.start).max(0.);
        if span<0.01{return self.start}
        self.start+(seconds*30.0/self.speed.clamp(0.25,4.)).rem_euclid(span)
    }
}

#[derive(Debug,Clone,Copy)]
pub struct Pose {
    pub translation:Vec3,
    pub rotation:Quat,
    pub scale:Vec3,
}
impl Pose{
    pub fn matrix(self)->Mat4{
        Mat4::from_scale_rotation_translation(self.scale,self.rotation,self.translation)
    }
    pub fn mix(&self,other:Self,t:f32)->Self{
        Self{translation:self.translation.lerp(other.translation,t),
             rotation:self.rotation.slerp(other.rotation,t),
             scale:self.scale.lerp(other.scale,t)}
    }
}
struct Track{
    offset:usize,
    len:usize,
    dense:bool,
}
pub struct Animation{
    data:Vec<u8>,
    pub clips:Vec<Clip>,
    ids:HashMap<String,usize>,
    tracks:Vec<Track>,
    pub colors:HashMap<String,Vec<(f32,Vec4)>>,
}

impl Animation{
    pub fn parse(data:Vec<u8>)->Result<Self>{
        Self::with_sections(data,Self::track_section).map(|(bank,())|bank)
    }

    fn track_section(r:&mut Reader<'_>,clip_count:usize)->Result<()>{
        // Scene XA files may carry UV or light data before the clip table.
        if r.take(4)?!=[0,0,0,1]{
            let limit=r.data.len().saturating_sub(clip_count*CLIP_SIZE+4);
            let offset=(r.pos-4..limit).find(|&i|r.data[i]==1
                && r.data[i+1..i+5]==[0x70,0x76,0x75,0x05]
                && r.data[i+10..i+65].iter().all(|&x|x==255));
            r.pos=offset.ok_or_else(||error("XA 没有可识别的骨骼动画段"))?+1;
        }
        Ok(())
    }

    /// The actor banks keep all names and timings ahead of the large key streams.
    pub(crate) fn catalog(archive:&crate::pp::Archive,name:&str)->Result<Vec<Clip>>{
        let bytes=archive.read_prefix(name,CLIP_COUNT*CLIP_SIZE+4096)?;
        let mut r=Reader::new(&bytes);
        let result=Self::header(&mut r).and_then(|(count,_)|{
            Self::track_section(&mut r,count)?;
            Self::read_clips(&mut r,count)
        });
        match result{
            Ok(clips)=>Ok(clips),
            // A custom bank may have a larger material section than the built-ins.
            Err(_) if bytes.len()<archive.entries[&name.to_ascii_lowercase()].size=>Ok(Self::parse(archive.read(name)?)?.clips),
            Err(e)=>Err(e),
        }
    }

    fn header(r:&mut Reader<'_>)->Result<(usize,HashMap<String,Vec<(f32,Vec4)>>)>{
        let clip_count=match r.u32()?{
            2=>512,3=>CLIP_COUNT,
            version=>return Err(error(format!("不支持的 XA 版本 {version}"))),
        };
        r.skip(1)?;
        let mut colors=HashMap::new();
        if r.u8()?!=0{
            let materials=r.count(16384,"动画材质数量")?;
            for _ in 0..materials{
                let name=r.name()?;
                let count=r.count(1_000_000,"材质关键帧数量")?;
                let mut curve=Vec::new();
                for _ in 0..count{
                    let color=r.vec3()?.extend(r.f32()?).abs();
                    r.skip(52)?;
                    let frame=r.u32()? as f32;
                    curve.push((frame,color));
                }
                if !curve.is_empty(){colors.insert(name,curve);}
            }
        }
        Ok((clip_count,colors))
    }
    fn read_clips(r:&mut Reader<'_>,clip_count:usize)->Result<Vec<Clip>>{
        let mut clips=Vec::with_capacity(clip_count);
        for _ in 0..clip_count{
            let raw=r.take(64)?;
            let name=raw.iter().take_while(|&&x|x!=255).map(|x|!x).collect::<Vec<_>>();
            let name=encoding_rs::SHIFT_JIS.decode(&name).0.into_owned();
            let speed=r.f32()?;
            r.skip(4)?;
            let start=r.f32()?;
            let end=r.f32()?;
            r.skip(28)?;
            clips.push(Clip{name,speed,start,end});
        }
        Ok(clips)
    }

    /// Optional sections differ by asset type, but the material and track
    /// encodings are shared. Read the actual slot count without padding a bank.
    pub(crate) fn with_sections<T>(data:Vec<u8>,sections:impl FnOnce(&mut Reader<'_>,usize)->Result<T>)->Result<(Self,T)>{
        let mut r=Reader::new(&data);
        let (clip_count,colors)=Self::header(&mut r)?;
        let extra=sections(&mut r,clip_count)?;
        let clips=Self::read_clips(&mut r,clip_count)?;
        let count=r.count(8192,"动画轨道数量")?;
        let mut tracks=Vec::new();
        let mut ids=HashMap::new();
        for _ in 0..count{
            let key=r.name()?.to_ascii_lowercase();
            let len=r.count(2_000_000,"关键帧数量")?;
            r.skip(4)?;
            let offset=r.pos;
            let bytes=r.take(len*KEY_SIZE)?;
            if len==0{continue}
            let mut dense=true;
            let mut last=0;
            for (i,frame) in bytes.chunks_exact(KEY_SIZE).enumerate(){
                let index=u32::from_le_bytes(frame[..4].try_into().unwrap());
                if index<last{return Err(error("XA 关键帧顺序错误"))}
                dense&=index as usize==i;
                last=index;
            }
            ids.insert(key,tracks.len());
            tracks.push(Track{offset,len,dense});
        }
        if r.left()!=0{return Err(error(format!("XA 文件末尾多出 {} 字节",r.left())))}
        Ok((Self{data,clips,tracks,ids,colors},extra))
    }
    pub fn color(&self,name:&str,t:f32)->Option<Vec4>{
        let curve=self.colors.get(name)?;
        let i=curve.partition_point(|(time,_)|*time<=t);
        let (a,c)=curve[i.saturating_sub(1)];
        Some(if let Some(&(b,d))=curve.get(i){c.lerp(d,((t-a)/(b-a).max(1.)).clamp(0.,1.))}else{c})
    }
    pub fn track_count(&self)->usize{self.tracks.len()}
    pub fn track(&self,name:&str)->Option<usize>{self.ids.get(&name.to_ascii_lowercase()).copied()}
    pub fn sample(&self,id:usize,time:f32)->Option<Pose>{
        let tr=self.tracks.get(id)?;
        let at=|i:usize|&self.data[tr.offset+i*KEY_SIZE..tr.offset+(i+1)*KEY_SIZE];
        let index=|i:usize|u32::from_le_bytes(at(i)[..4].try_into().unwrap()) as f32;
        let pose=|i:usize|->Option<Pose>{
            let mut r=Reader::new(at(i));
            r.skip(4).ok()?;
            let q=r.quat().ok()?;
            let rotation=if q.length_squared()>0.000001{q.normalize()}else{Quat::IDENTITY};
            r.skip(8).ok()?;
            Some(Pose{translation:r.vec3().ok()?,rotation,scale:r.vec3().ok()?})
        };
        let t=time.max(0.);
        let i=if tr.dense{(t as usize).min(tr.len-1)}else{
            let (mut low,mut high)=(0,tr.len);
            while low<high{
                let mid=(high+low)/2;
                if index(mid)<=t{low=mid+1}else{high=mid}
            }
            low.saturating_sub(1)
        };
        let a=pose(i)?;
        if i+1>=tr.len || t<=index(i){return Some(a)}
        let amount=((t-index(i))/(index(i+1)-index(i)).max(1.)).clamp(0.,1.);
        Some(a.mix(pose(i+1)?,amount))
    }
}

#[cfg(test)]
mod desk_tests {
    use super::*;
    use crate::rig::Motion;

    // One second per synthetic clip makes elapsed and remaining time exact
    // at quarter-second boundaries. No files, animation tracks or GPU needed.
    fn bank() -> Animation {
        let clips = (0..448).map(|id| Clip {
            name: if matches!(id, 1..=3 | 357..=367 | 430..=447) {
                id.to_string()
            } else {
                String::new()
            },
            start: 0., end: 30., speed: 1.,
        }).collect();
        Animation {
            clips, data: Vec::new(), tracks: Vec::new(),
            ids: HashMap::new(), colors: HashMap::new(),
        }
    }

    #[test]
    fn desk_clock_preserves_partial_entry_and_carries_time_into_reading() {
        let bank = bank();
        let mut motion = Motion::new(1);
        for (id, elapsed) in [(436, 0.25), (360, 0.50), (359, 0.75)] {
            motion.sequence(id, 0.25, Some(&bank));
            assert_eq!((motion.clip, motion.seconds), (357, elapsed));
        }
        motion.sequence(441, 0.50, Some(&bank));
        assert_eq!((motion.clip, motion.seconds), (440, 0.25));
        motion.sequence(360, 2., Some(&bank));
        assert_eq!((motion.clip, motion.seconds), (360, 0.25));
        assert!(motion.sequence.is_none());
    }

    #[test]
    fn desk_clock_finishes_lowering_utensils_and_standing_before_running() {
        let bank = bank();
        for meal in [431, 436, 441, 446] {
            let mut motion = Motion::new(meal);
            motion.sequence(1, 0.25, Some(&bank));
            assert_eq!(motion.clip, meal + 1);
            motion.sequence(359, 1., Some(&bank));
            assert_eq!((motion.clip, motion.seconds), (359, 0.25));
            motion.sequence(1, 0.25, Some(&bank));
            assert_eq!(motion.clip, 367);
            motion.sequence(3, 0.25, Some(&bank));
            assert_eq!((motion.clip, motion.seconds), (367, 0.5));
            motion.sequence(2, 0.75, Some(&bank));
            assert_eq!((motion.clip, motion.seconds), (2, 0.25));
            assert!(motion.sequence.is_none());

            let mut early = Motion::new(meal);
            early.sequence(3, 0.25, Some(&bank));
            assert_eq!((early.clip, early.seconds), (meal + 1, 0.25));
            early.sequence(2, 1., Some(&bank));
            assert_eq!((early.clip, early.seconds), (367, 0.25));
            early.sequence(3, 1., Some(&bank));
            assert_eq!((early.clip, early.seconds), (3, 0.25));
        }
    }

    #[test]
    fn desk_clock_skips_a_missing_return_clip_without_losing_time() {
        let mut bank = bank();
        bank.clips[437].name.clear();
        let mut motion = Motion::new(1);
        motion.sequence(436, 1.75, Some(&bank));
        motion.sequence(1, 0.5, Some(&bank));
        assert_eq!((motion.clip, motion.seconds), (367, 0.25));
    }
}
