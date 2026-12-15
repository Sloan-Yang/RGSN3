//! Portable character cards contain appearance and preferences, never world progress.
use crate::{error,library::{Library,has_outerwear},world::{Npc,Appearance,Temper},Result};
use serde::{Serialize,Deserialize};
use std::{collections::{BTreeMap,BTreeSet},path::PathBuf};

#[derive(Default,Clone,Debug,PartialEq,Serialize,Deserialize)]
#[serde(default)]
pub struct Habits {
    pub birthday:[u8;2],
    pub tidy:bool, pub foodie:bool, pub nocturnal:bool, pub athletic:bool,
    pub shy:bool, pub sociable:bool, pub address:String,
    pub sleepy:bool, pub slow:bool, pub quiet:bool, pub jealous:bool, pub cook:bool,
    pub clumsy:bool, pub avoid_men:bool,
    pub sensitive:bool, pub anal_sensitivity:bool, pub stimulating:bool,
    /// A configurable first-contact event. Unmarked legacy saves opt out.
    #[serde(default,skip_serializing_if="std::ops::Not::not")]
    pub virgin:bool,
    #[serde(default,skip_serializing_if="crate::schedule::OutfitSchedule::is_disabled")]
    pub schedule:crate::schedule::OutfitSchedule,
}

#[derive(Clone,Debug,PartialEq,Serialize,Deserialize)]
pub struct Style{
    #[serde(default,skip_serializing_if="String::is_empty")]
    pub base_outfit:String,
    #[serde(default="default_drape")]
    pub drape:f32,
    pub extras:BTreeMap<u16,String>,
    pub top:[f32;3], pub bottom:[f32;3], pub jacket:bool, pub accessories:bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub inner_layer:bool,
    #[serde(default,skip_serializing_if="BTreeSet::is_empty")]
    pub removed_parts:BTreeSet<u16>,
}
// Every legacy piece is layered over a complete base. Never replace the
// persistent eight-slot reference with a fallback outfit during import.
fn default_drape()->f32{1.}
pub const PARTS:&[(u16,&str)]=&[
    (101,"内层 1"),(102,"内层 2"),(103,"内层 3"),(104,"内层 4"),
    (201,"上装"),(202,"袖部 / 外层"),(203,"下装"),(204,"衣饰"),
    (301,"袜子"),(302,"鞋履 A"),(303,"鞋履 B"),(304,"鞋饰"),
    (401,"头饰"),(402,"眼镜"),(403,"耳饰"),(404,"饰物 A"),(405,"饰物 B"),
    (501,"配件 1"),(502,"配件 2"),(503,"配件 3"),(504,"配件 4"),(505,"配件 5"),
];
pub fn slots(a:&crate::pp::Archive)->impl Iterator<Item=u16>+'_ {
    a.entries.iter().filter_map(|(name,e)|{
        if e.size==0{return None}
        let (_,id)=name.strip_suffix(".xx")?.rsplit_once('_')?;
        let part=id.parse::<u16>().ok()?;
        (id.len()==4 && PARTS.iter().any(|&(slot,_)|slot==part)).then_some(part)
    })
}
/// Body proportions belong to the resident, never to one of the eight outfits.
#[derive(Clone,Copy,Debug,PartialEq,Serialize,Deserialize)]
#[serde(default)]
pub struct Body{
    pub bust:f32, pub waist:f32, pub hips:f32,
    // Degrees relative to the authored chest axes; mirrored about the sternum.
    pub bust_spread:f32, pub bust_lift:f32,
    pub nipple:[f32;3], pub areola:f32, pub pubic_tint:[f32;3], pub pubic_hair:f32,
    pub labia_tint:[f32;3], pub vulva_tint:[f32;3],
}
impl Default for Body{
    fn default()->Self{
        Self{bust:1.,waist:1.,hips:1.,bust_spread:0.,bust_lift:0.,
            nipple:[0.94,0.60,0.62],areola:1.,pubic_tint:[0.20,0.12,0.11],pubic_hair:0.55,
            labia_tint:[1.;3],vulva_tint:[1.;3]}
    }
}
impl Body{
    pub const BUST:std::ops::RangeInclusive<f32>=0.70..=1.80;
    pub const BUST_ANGLE:std::ops::RangeInclusive<f32>=-15.0..=15.;
    pub const WAIST:std::ops::RangeInclusive<f32>=0.80..=1.20;
    pub const HIPS:std::ops::RangeInclusive<f32>=0.80..=1.55;
    pub const AREOLA:std::ops::RangeInclusive<f32>=0.65..=1.45;
    pub(crate) fn is_default(&self)->bool{*self==Self::default()}
    fn valid(&self)->bool{
        Self::BUST.contains(&self.bust) && Self::WAIST.contains(&self.waist) && Self::HIPS.contains(&self.hips)
            && Self::BUST_ANGLE.contains(&self.bust_spread) && Self::BUST_ANGLE.contains(&self.bust_lift)
            && Self::AREOLA.contains(&self.areola) && (0.0..=1.).contains(&self.pubic_hair)
            && self.nipple.into_iter().chain(self.pubic_tint).chain(self.labia_tint).chain(self.vulva_tint)
                .all(|v|(0.0..=1.).contains(&v))
    }
}

impl Appearance{
    pub fn available(&self,lib:&Library)->bool{
        self.body.valid() && self.features.valid() && self.removed_parts.iter().all(|slot|PARTS.iter().any(|(id,_)|id==slot) && self.piece(lib,*slot).is_some())
        && lib.characters.contains_key(&self.model) && lib.outfits.get(&self.outfit).is_some_and(has_outerwear)
        && (!self.inner_layer || self.has_inner(lib))
        && (self.head_model.is_empty() || lib.characters.contains_key(&self.head_model))
        && self.hair_parts.iter().all(|id|id.is_empty() || lib.characters.contains_key(id))
        && self.extras.iter().all(|(slot,id)|PARTS.iter().any(|(part,_)|part==slot) && lib.outfits.get(id).is_some_and(|a|{
            let suffix=format!("_{slot:04}.xx");
            a.entries.iter().any(|(key,e)|key.ends_with(&suffix)&&e.size>0)
        })) && [self.height,self.width,self.head_scale,self.face_width,self.eye_spacing,self.lip_width]
            .into_iter().all(|v|(0.5..=1.5).contains(&v)) && self.brow_height.abs()<=0.2 && (0.0..=1.5).contains(&self.drape)
    }
}
impl Style{
    fn from_look(a:&Appearance)->Self{
        Self{base_outfit:a.outfit.clone(),drape:a.drape,extras:a.extras.clone(),top:a.top,bottom:a.bottom,
            jacket:a.show_jacket,accessories:a.accessories,inner_layer:a.inner_layer,removed_parts:a.removed_parts.clone()}
    }
}
impl Npc{
    /// Old saves have no slot identity; adopt only one matching slot, never every duplicate.
    pub fn current_outfit(&self)->Option<usize>{
        self.active_outfit.filter(|&i|i<self.outfits.len()).or_else(||{
            self.outfits.iter().enumerate().find_map(|(i,id)|{
                let s=self.styles[i].as_ref()?;
                let matches=(s.base_outfit.is_empty() || s.base_outfit==self.look.outfit)
                    && (id==&self.look.outfit || self.look.extras.values().any(|key|key==id))
                    && s.extras==self.look.extras && s.removed_parts==self.look.removed_parts
                    && s.jacket==self.look.show_jacket && s.accessories==self.look.accessories && s.inner_layer==self.look.inner_layer
                    && s.top==self.look.top && s.bottom==self.look.bottom && s.drape==self.look.drape;
                (matches && !id.is_empty()).then_some(i)
            }).or_else(||self.outfits.iter().enumerate().find_map(|(i,id)|{
                let matches=(id==&self.look.outfit && self.look.extras.is_empty())
                    || (!self.look.extras.is_empty() && self.look.extras.values().all(|key|key==id));
                (self.styles[i].is_none() && matches && !id.is_empty()).then_some(i)
            }))
        })
    }
    pub fn persist_outfit(&mut self){
        if let Some(i)=self.current_outfit(){
            self.styles[i]=Some(Style::from_look(&self.look));
            self.active_outfit=Some(i);
        }
    }
    pub fn store_outfit(&mut self,i:usize){
        if i>=self.outfits.len(){return}
        self.persist_outfit();
        if self.active_outfit!=Some(i){self.dropped.retain(|d|d.preset!=Some(i));}
        self.outfits[i]=self.look.outfit.clone();
        self.styles[i]=Some(Style::from_look(&self.look));
        self.active_outfit=Some(i);
    }
    pub fn set_part_removed(&mut self,slot:u16,removed:bool,lib:&Library)->Result<bool>{
        if self.who.is_minor(){return Err(error("儿童服装随成长阶段自动更换"))}
        if !PARTS.iter().any(|&(id,_)|id==slot) || self.look.piece(lib,slot).is_none(){
            return Err(error("搭配中没有这个部件"))
        }
        let preset=self.current_outfit();
        let changed=if removed{
            self.look.removed_parts.insert(slot)
        }else{
            let a=&mut self.look;
            let hidden=!a.shows_layer(slot);
            if hidden{
                let (inner,jacket,accessories)=(a.inner_layer,a.show_jacket,a.accessories);
                match slot{
                    200..=299=>{a.inner_layer=false;if slot==202{a.show_jacket=true;}},
                    400.. =>a.accessories=true,
                    _=>{},
                }
                // Opening a legacy layer must not reveal its other hidden pieces.
                for &(other,_) in PARTS{
                    let was_shown=crate::pair::layer_visible(other,inner,jacket,accessories);
                    if other!=slot && !was_shown && a.shows_layer(other) && a.piece(lib,other).is_some(){
                        a.removed_parts.insert(other);
                    }
                }
            }
            a.removed_parts.remove(&slot) || hidden
        };
        if changed{self.active_outfit=preset;self.persist_outfit();}
        Ok(changed)
    }
    pub fn wear_outfit(&mut self,slot:usize,lib:&Library)->Result<()>{
        let look=self.outfit_at(slot,lib)?;
        self.accept_outfit(slot,look);
        Ok(())
    }
    /// Commit only after the caller has prepared the candidate's scene successfully.
    pub fn accept_outfit(&mut self,slot:usize,look:Appearance){
        assert!(slot<self.outfits.len(),"validated wardrobe slot");
        self.persist_outfit();
        self.look=look;
        self.active_outfit=Some(slot);
        self.persist_outfit();
    }
    pub fn outfit_at(&self,i:usize,lib:&Library)->Result<Appearance>{
        preset_look(&self.look,&self.outfits,&self.styles,i,lib)
    }
    pub fn wardrobe_valid(&self,lib:&Library)->bool{
        wardrobe_valid(&self.look,&self.outfits,&self.styles,self.active_outfit,lib)
    }
}
fn preset_look(look:&Appearance,outfits:&[String;8],styles:&[Option<Style>;8],i:usize,lib:&Library)->Result<Appearance>{
        let id=outfits.get(i).ok_or_else(||error("搭配编号无效"))?;
        let archive=lib.outfits.get(id).ok_or_else(||error("空格或找不到服装包"))?;
        let mut a=look.clone();
        a.inner_layer=false;a.extras.clear();a.show_jacket=true;a.accessories=true;a.removed_parts.clear();
        if has_outerwear(archive){
            a.outfit=id.clone();
        }else{
            if let Some(s)=&styles[i]{
                if !s.base_outfit.is_empty(){a.outfit=s.base_outfit.clone();}
            }
            if !lib.outfits.get(&a.outfit).is_some_and(has_outerwear){return Err(error("缺少基础套装"))}
            for slot in slots(archive){a.extras.insert(slot,id.clone());}
            if a.extras.is_empty(){return Err(error("没有可用部件"))}
        }
        if let Some(s)=&styles[i]{
            a.drape=s.drape;a.extras=s.extras.clone();a.top=s.top;a.bottom=s.bottom;
            a.show_jacket=s.jacket;a.accessories=s.accessories;a.inner_layer=s.inner_layer;
            a.removed_parts=s.removed_parts.clone();
        }
        if !a.available(lib){return Err(error("搭配中存在缺失部件"))}
        Ok(a)
}
fn wardrobe_valid(look:&Appearance,outfits:&[String;8],styles:&[Option<Style>;8],active:Option<usize>,lib:&Library)->bool{
    active.is_none_or(|i|i<outfits.len() && !outfits[i].is_empty())
        && styles.iter().enumerate().all(|(i,s)|s.as_ref().is_none_or(|s|{
            (s.base_outfit.is_empty() || lib.outfits.get(&s.base_outfit).is_some_and(has_outerwear))
                && preset_look(look,outfits,styles,i,lib).is_ok()
        }))
}
#[derive(Clone,PartialEq,Serialize,Deserialize)]
pub struct Card{
    version:u32,name:String,look:Appearance,voice:u8,temper:Temper,habits:Habits,
    outfits:[String;8],
    #[serde(default)]
    styles:[Option<Style>;8],
    #[serde(default,skip_serializing_if="Option::is_none")]
    active_outfit:Option<usize>,
}
impl Card {
    pub fn path(slot:usize)->PathBuf{PathBuf::from(crate::store::DIR).join("cards").join(format!("card-{slot:02}.json"))}
    pub fn from_npc(n:&Npc)->Self{
        Self{version:1,name:n.who.name.clone(),look:n.look.clone(),
            voice:n.voice,temper:n.temper,habits:n.habits.clone(),outfits:n.outfits.clone(),styles:n.styles.clone(),active_outfit:n.active_outfit}
    }
    pub fn write(n:&Npc,slot:usize)->Result<()>{
        crate::store::save(&Self::path(slot),&Self::from_npc(n))
    }
    pub fn list()->Vec<(usize,String)>{
        (1..=32).filter_map(|slot|{
            let p=Self::path(slot);
            if !p.is_file(){return None}
            let label=match crate::store::load::<Self>(&p){
                Ok(c)=>format!("{slot:02} · {} / {}",c.name,c.look.model),Err(_)=>format!("{slot:02} · 无法读取"),
            };
            Some((slot,label))
        }).collect()
    }
    pub fn spawn(self,w:&mut crate::world::World,atlas:&crate::world::Atlas,lib:&Library)->Result<usize>{
        if self.version!=1 || !self.look.available(lib) || !self.habits.schedule.valid(){return Err(error("角色卡版本、时段换装或资源不匹配"))}
        if !self.wardrobe_valid(lib){return Err(error("角色卡搭配无效"))}
        let index=w.add(lib,atlas,&self.look.model)?;
        self.install(&mut w.residents[index]);
        w.residents[index].reset_desire();
        Ok(index)
    }
    pub fn apply(self,n:&mut Npc,lib:&Library)->Result<()>{
        n.check_appearance()?;
        if self.version!=1 || !self.look.available(lib) || !self.habits.schedule.valid(){return Err(error("角色卡版本、时段换装或资源不匹配"))}
        if !self.wardrobe_valid(lib){return Err(error("角色卡搭配无效"))}
        self.install(n);
        n.reset_desire();
        n.dropped.clear();
        Ok(())
    }
    fn wardrobe_valid(&self,lib:&Library)->bool{
        wardrobe_valid(&self.look,&self.outfits,&self.styles,self.active_outfit,lib)
    }
    fn install(mut self,n:&mut Npc){
        self.look.pregnancy_day=n.look.pregnancy_day;
        n.who.name=self.name;n.look=self.look;n.voice=self.voice;n.temper=self.temper;
        n.habits=self.habits;n.outfits=self.outfits;n.styles=self.styles;n.active_outfit=self.active_outfit;
    }
}

#[derive(Default,Clone,Debug,PartialEq,Serialize,Deserialize)]
#[serde(default)]
pub struct Features{
    pub jaw:f32,pub chin:f32,pub cheeks:f32,pub nose:f32,
    pub eye_height:f32,pub eye_size:f32,pub tilt:f32,pub mouth_height:f32,
}
impl Features{
    fn valid(&self)->bool{
        [self.jaw,self.chin,self.cheeks,self.nose,self.eye_height,self.eye_size,self.tilt,self.mouth_height]
            .into_iter().all(|v|(-1.0..=1.0).contains(&v))
    }
}

/// Edits store only editable fields. Undo never rewinds the simulation, the
/// original import metadata or the resident's movement task.
#[derive(Default)]
pub struct History{snapshots:Vec<(Card,u32)>,index:usize}
impl History{
    pub fn record(&mut self,n:&Npc){
        if let Some((c,home))=self.snapshots.get(self.index){
            if *home==n.home && c.look==n.look && c.name==n.who.name && c.temper==n.temper && c.voice==n.voice
                && c.habits==n.habits && c.outfits==n.outfits && c.styles==n.styles && c.active_outfit==n.active_outfit{return}
        }
        let next=(Card::from_npc(n),n.home);
        self.snapshots.truncate(self.index+1);
        if self.snapshots.len()==32{self.snapshots.remove(0);}
        self.index=self.snapshots.len();self.snapshots.push(next);
    }
    pub fn can_undo(&self)->bool{self.index>0}
    pub fn can_redo(&self)->bool{self.index+1<self.snapshots.len()}
    fn restore(&self,n:&mut Npc){
        let (card,home)=self.snapshots[self.index].clone();card.install(n);n.home=home;
    }
    pub fn undo(&mut self,n:&mut Npc){if self.can_undo(){self.index-=1;self.restore(n);}}
    pub fn redo(&mut self,n:&mut Npc){if self.can_redo(){self.index+=1;self.restore(n);}}
}
