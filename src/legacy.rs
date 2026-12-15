//! Read-only import of the edition's world roster and per-character wardrobe.
use crate::{io::{Reader,inverted},pp::transform, Result,error};
use glam::Vec3;
use std::{fs,path::Path};
use serde::{Deserialize,Serialize};

#[derive(Debug,Clone,Serialize,Deserialize)]
pub struct Resident{
    pub id:String,
    pub display:String,
}

#[derive(Debug,Clone)]
pub struct LegacyWorld {
    pub slot:u32,
    pub name:String,
    pub date:String,
    pub roster:Vec<Resident>,
    pub clocks:[Option<Clock>;2],
    pub player:String,
    pub area:u32,
    pub position:Vec3,
    pub yaw:f32,
}

pub fn read(path:&Path)->Result<Vec<u8>>{
    if fs::metadata(path)?.len()>1024*1024*4{return Err(error("旧存档过大"))}
    let mut bytes=fs::read(path)?;
    transform(&mut bytes);
    Ok(bytes)
}

impl LegacyWorld{
    pub fn open(path:&Path)->Result<Self>{
        let bytes=read(path)?;
        let mut r=Reader::new(&bytes);
        if r.u32()?!=100{return Err(error("无法识别世界存档版本"))}
        let slot=r.u32()?;
        let name=r.name()?;
        let date=r.name()?;
        let count=r.count(128,"角色数量")?;
        let mut roster=Vec::new();
        for _ in 0..count{
            let id=r.name()?;
            let display=r.name()?;
            roster.push(Resident{id,display});
        }
        let clocks=[Clock::read(&mut r)?,Clock::read(&mut r)?];
        r.skip(14)?; // calendar stamp, distinct from both duration records
        let player=r.name()?;
        r.skip(3)?;
        let area=r.u32()?;
        let matrix=r.matrix()?;
        let position=matrix.w_axis.truncate();
        let yaw=crate::nav::yaw(matrix.z_axis.truncate());
        Ok(Self{slot,name,date,roster,clocks,player,area,position,yaw})
    }
}

pub fn wardrobe(path:&Path)->Result<Vec<String>>{
    let bytes=read(path)?;
    let mut r=Reader::new(&bytes);
    let _version=r.u32()?;
    (0..8).map(|_|Ok(inverted(r.take(256)?))).collect()
}


pub struct LegacyState{
    pub area:u32,
    pub pos:Vec3,
    pub details:Details,
    pub yaw:f32,
}
impl LegacyState{
    pub fn open(path:&Path)->Result<Self>{
        let bytes=read(path)?;
        let mut r=Reader::new(&bytes);
        if r.u32()?!=100{return Err(error("未知的角色状态版本"))}
        r.skip(64)?;
        let home=r.u32()?;
        r.skip(8)?;
        let area=r.u32()?;
        let m=r.matrix()?;
        // Extra sections are optional: an unsupported tail must not lose the transform.
        let mut details=Details{home:(home!=u32::MAX).then_some(home),..Default::default()};
        if let Some(bits)=bytes.get(152..182).filter(|bits|bits.iter().all(|&v|v<=1)){
            details.traits=Some(bits.iter().enumerate().fold(0u32,|mask,(i,b)|mask|((*b as u32)<<i)));
        }
        if bytes.get(220..224)==Some(&100u32.to_le_bytes()[..]){
            if let Ok(rel)=relations(&bytes){details.links=rel;}
        }
        Ok(Self{area,details,pos:m.w_axis.truncate(),yaw:crate::nav::yaw(m.z_axis.truncate())})
    }
}

#[derive(Clone,Copy,Debug)]
pub struct Clock{pub days:u32,pub hour:u32,pub minute:u32,second:u32,millis:u32}
impl Clock {
    fn read(r:&mut Reader<'_>)->Result<Option<Self>>{
        let c=Self{days:r.u32()?,hour:r.u32()?,minute:r.u32()?,second:r.u32()?,millis:r.u32()?};
        Ok((c.days<10000 && c.hour<24 && c.minute<60 && c.second<60 && c.millis<1000).then_some(c))
    }
    pub fn minutes(self)->f32{
        (self.days*1440+self.hour*60+self.minute) as f32+(self.second*1000+self.millis) as f32/60000.
    }
}

#[derive(Debug,Clone,Copy,PartialEq)]
pub struct ImportOptions{pub clock:Option<usize>,pub profile:bool,pub relationships:bool}
impl Default for ImportOptions{
    fn default()->Self{Self{clock:None,profile:true,relationships:true}}
}

// Keep the directional records separately from live social stats. These field
// meanings are hypotheses for this edition, not names stored in the file.
#[derive(Debug,Clone,Default,Serialize,Deserialize)]
pub struct Details{
    #[serde(default)]
    pub birthday:Option<[u8;2]>,
    pub home:Option<u32>,pub voice_id:Option<u32>,pub traits:Option<u32>,pub links:Vec<Link>,
}
#[derive(Debug,Clone,Serialize,Deserialize)]
pub struct Link{pub resident:Option<String>,pub columns:[u16;3]}

fn relations(bytes:&[u8])->Result<Vec<Link>>{
    let mut r=Reader::new(bytes);
    r.skip(624)?;
    if r.u32()?!=5{return Err(error("未识别的住户状态块"))}
    r.skip(10)?;
    let count=r.count(128,"关系记录")?;
    let mut links=Vec::with_capacity(count);
    for _ in 0..count{
        let len=r.count(1024,"关系对象")?;
        let raw=r.take(len)?;
        let name=inverted(raw);
        let sjis:Vec<u8>=raw.iter().take_while(|&&v|v!=255).map(|v|!*v).collect();
        let player=encoding_rs::SHIFT_JIS.decode(&sjis).0=="プレイヤー";
        if name.is_empty() || r.u32()?!=3{return Err(error("无效的关系记录"))}
        let columns=[r.u16()?,r.u16()?,r.u16()?];
        if columns.iter().any(|&v|v>2000){return Err(error("关系值超出范围"))}
        links.push(Link{resident:(!player).then_some(name),columns});
    }
    Ok(links)
}

fn identity_bytes(path:&Path)->Option<Vec<u8>>{
    let data=read(path).ok()?;
    (data.len()==2831 && data[..4]==101u32.to_le_bytes()).then_some(data)
}

pub(crate) fn resident_name(path:&Path)->Option<String>{
    let data=identity_bytes(path)?;
    identity_name(&data[2179..2307])
}

// Version 101 stores two independently terminated, inverted 64-byte fields.
fn identity_name(fields:&[u8])->Option<String>{
    let mut raw=Vec::with_capacity(fields.len());
    for field in fields.chunks_exact(64){
        let end=field.iter().position(|&b|b==255).unwrap_or(field.len());
        let word=&field[..end];
        if !raw.is_empty() && !word.is_empty() && raw.is_ascii() && word.iter().all(|&b|(!b).is_ascii()){
            raw.push(b' ');
        }
        raw.extend(word.iter().map(|&b|!b));
    }
    let mut name=crate::io::text(&raw);
    // Some Japanese cards also decode as valid GBK, but lose all their kana.
    let kana=|c:char|matches!(c,'ぁ'..='ん'|'ァ'..='ヶ');
    if !name.contains(kana) && std::str::from_utf8(&raw).is_err(){
        if let Some(jp)=encoding_rs::SHIFT_JIS.decode_without_bom_handling_and_without_replacement(&raw){
            if jp.contains(kana){name=jp.into_owned();}
        }
    }
    let name=name.trim();
    (!name.is_empty() && !name.contains('�') && !name.contains(char::is_control)).then(||name.to_owned())
}

pub fn read_identity(path:&Path,details:&mut Details){
    let Some(data)=identity_bytes(path) else{return};
    let mut reader=Reader::new(&data[2091..]);
    if let (Ok(month),Ok(day),Ok(_),Ok(voice))=(reader.u32(),reader.u32(),reader.u32(),reader.u32()){
        details.voice_id=voice.checked_add(1);
        if month<=12 && day<=31{
            let date=[month as u8,day as u8];
            details.birthday=crate::events::valid_date(date).then_some(date);
        }
    }
}

impl Details{
    pub fn player(&self)->Option<[u16;3]>{self.links.iter().find(|v|v.resident.is_none()).map(|v|v.columns)}
    fn peer(&self,id:&str)->Option<u16>{
        self.links.iter().find(|v|v.resident.as_deref().is_some_and(|k|k.eq_ignore_ascii_case(id))).map(|v|v.columns[1])
    }
    pub fn apply(&self,n:&mut crate::world::Npc,options:ImportOptions,atlas:&crate::world::Atlas,voices:&[(u32,String,String)])->String{
        let mut notes=Vec::new();
        if options.profile{
            // No verified first-contact flag in the imported identity block.
            n.habits.virgin=false;
            if let Some([month,day])=self.birthday{
                n.habits.birthday=[month,day];notes.push(format!("生日候选 {month}/{day}"));
            }
            if let Some(home)=self.home.filter(|id|atlas.maps.get(id).is_some_and(|a|a.anchors.iter().any(|v|v.kind==crate::nav::Kind::Bed))){
                n.home=home;notes.push(format!("住所 {home}"));
            }
            if let Some((index,(_,prefix,_)))=voices.iter().enumerate().find(|(_,v)|Some(v.0)==self.voice_id){
                n.voice=index as u8;notes.push(format!("声线 {prefix}"));
            }else{notes.push("声线回退".into());}
            if let Some(bits)=self.traits{
                let has=|i:u32|bits&(1u32<<i)!=0;
                let h=&mut n.habits;
                h.foodie=has(3);h.tidy=has(4);h.nocturnal=has(7);h.shy=has(8);h.athletic=has(22);
                h.sleepy=has(2);h.slow=has(5);h.quiet=has(10);h.jealous=has(18);h.cook=has(23);
                h.clumsy=has(9);h.avoid_men=has(16);
                h.stimulating=has(12);h.sensitive=has(13);h.anal_sensitivity=has(14);
                notes.push("偏好".into());
            }
        }
        if options.relationships{
            if let Some([j,f,a])=self.player(){
                n.friendship=f as f32;n.affection=a as f32;n.jealousy=j as f32;
                // Treat a relationship already present in the source as history.
                let threshold=crate::world::Rules::default().mood_threshold;
                if n.friendship>=threshold*0.35{n.milestones|=1;}
                if n.friendship>=threshold{n.milestones|=2;}
                if n.affection>=threshold{n.milestones|=4;}
                notes.push(format!("关系 {j}/{f}/{a}"));
            }else{notes.push("关系回退".into());}
        }
        notes.join(" · ")
    }
}

pub fn restore_bonds(w:&mut crate::world::World){
    for (i,a) in w.residents.iter().enumerate(){
        for (j,b) in w.residents.iter().enumerate().skip(i+1){
            let Some(ab)=a.origin.as_ref().and_then(|o|o.peer(&b.look.model)) else{continue};
            let Some(ba)=b.origin.as_ref().and_then(|o|o.peer(&a.look.model)) else{continue};
            w.social.bonds.push(crate::social::Bond{a:i,b:j,meetings:0,friendship:(ab as f32+ba as f32)*0.5});
        }
    }
    w.import_notes.push(format!("从双向记录建立 {} 组住户关系，原始三列保留在住户资料中。",w.social.bonds.len()));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resident_card_names_keep_both_fields_and_ignore_padding(){
        for (encoding,a,b,expected) in [
            (encoding_rs::GBK,"斉藤","莉央",Some("斉藤莉央")),
            (encoding_rs::GBK,"赤夜","萌香",Some("赤夜萌香")),
            (encoding_rs::SHIFT_JIS,"小山","エルスティン",Some("小山エルスティン")),
            (encoding_rs::GBK,"Mitsuru","Kirijo",Some("Mitsuru Kirijo")),
            (encoding_rs::GBK,"","澪",Some("澪")),
            (encoding_rs::GBK," ","",None),
        ]{
            let mut fields=[255;128];
            for (offset,word) in [(0,a),(64,b)]{
                for (slot,byte) in fields[offset..].iter_mut().zip(encoding.encode(word).0.iter()){*slot=!*byte;}
            }
            assert_eq!(identity_name(&fields).as_deref(),expected);
        }
    }
    #[test]
    fn clocks_are_independently_validated(){
        let bytes:Vec<_>=[2u32,24,0,0,0,4,19,24,30,0].into_iter().flat_map(u32::to_le_bytes).collect();
        let mut r=Reader::new(&bytes);
        assert!(Clock::read(&mut r).unwrap().is_none());
        assert_eq!(Clock::read(&mut r).unwrap().unwrap().minutes(),6924.5);
        assert!(Clock::read(&mut r).is_err());
    }
    #[test]
    fn relation_records_are_bounded_and_use_player_marker(){
        let mut bytes=vec![0u8;624];
        bytes.extend(5u32.to_le_bytes());bytes.extend([0;10]);bytes.extend(1u32.to_le_bytes());
        let marker=encoding_rs::SHIFT_JIS.encode("プレイヤー").0;
        bytes.extend((marker.len() as u32+1).to_le_bytes());
        bytes.extend(marker.iter().map(|b|!*b));bytes.push(255);
        bytes.extend(3u32.to_le_bytes());
        for n in [0u16,1500,40]{bytes.extend(n.to_le_bytes());}
        let links=relations(&bytes).unwrap();assert_eq!(links.len(),1);
        assert_eq!(links[0].columns,[0,1500,40]);assert_eq!(links[0].resident,None);
        bytes.pop();assert!(relations(&bytes).is_err());
        bytes[638..642].copy_from_slice(&u32::MAX.to_le_bytes());assert!(relations(&bytes).is_err());
    }
}
