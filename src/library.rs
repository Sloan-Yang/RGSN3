//! Discover content by inspecting the user-selected data directory and its indexes.
use crate::{io::text, legacy::{self,LegacyWorld}, pp::Archive, xx::Model, Result, error};
use std::{collections::BTreeMap,fs,path::{Path,PathBuf},sync::{Arc,OnceLock}};

pub const LST:&str="js3_00_00_00.pp";
pub const BASE:&str="js3_00_02_00.pp";
pub const MAPS:&str="js3_00_01_00.pp";
pub const SOUND:&str="js3_00_06_00.pp";

pub fn data_root(args:&[String])->PathBuf{
    args.windows(2).find(|p|p[0]=="--root").map(|p|PathBuf::from(&p[1]))
        .or_else(||std::env::var("RGSN3_ROOT").ok().filter(|s|!s.trim().is_empty()).map(PathBuf::from))
        .or_else(||fs::read_to_string("resources.txt").ok().map(|x|PathBuf::from(x.trim().trim_matches('"'))).filter(|p|!p.as_os_str().is_empty()))
        .or_else(||Path::new("data").join(LST).is_file().then(||"data".into()))
        .unwrap_or_else(||crate::DEFAULT_ROOT.into())
}

#[derive(Clone,Debug,Default)]
pub struct Location{
    pub id:u32,
    pub title:String,
    pub pack:String,
    pub mesh:String,
    pub collision:String,
    pub routes:String,
    pub actions:String,
    pub motion:[String;2],
    pub light:[String;2],
    pub glare:[String;2],
    pub ptcl:[String;2],
    pub indoors:bool,
}

pub struct Character{
    pub archive:Archive,
    pub outfits:Vec<String>,
    name:OnceLock<Option<String>>,
}

impl Character{
    pub fn new(archive:Archive,outfits:Vec<String>)->Self{
        Self{archive,outfits,name:OnceLock::new()}
    }
}

/// Character cards and wardrobe presets still identify the original archive.
/// Facial indices belong to a particular head, including borrowed heads.
pub struct CharacterVisual{
    pub archive:Archive,
    shapes:OnceLock<Arc<crate::expression::Shapes>>,
}
impl CharacterVisual{
    fn open(path:impl AsRef<Path>)->Result<Self>{
        let archive=Archive::open(path.as_ref())?;
        if !archive.has("head.xx") || !archive.has("a01_01.xa") ||
            archive.has("outer.xx")==archive.has("body.xx") ||
            (archive.has("contact.bin") && !archive.has("body.xx")){
            return Err(error(format!("角色精修包不完整：{}",archive.path.display())))
        }
        Ok(Self{archive,shapes:OnceLock::new()})
    }
    pub(crate) fn shapes(&self)->Result<Arc<crate::expression::Shapes>>{
        if let Some(s)=self.shapes.get(){return Ok(s.clone())}
        let shapes=crate::expression::Shapes::parse(&self.archive.read("a01_01.xa")?)?;
        Ok(self.shapes.get_or_init(||Arc::new(shapes)).clone())
    }
}

#[derive(Default)]
pub struct Library{
    pub data:PathBuf,
    pub packs:BTreeMap<String,Archive>,
    /// Partial PP archives for display models only; gameplay reads the originals.
    pub refined:BTreeMap<String,Archive>,
    pub characters:BTreeMap<String,Character>,
    pub visuals:BTreeMap<String,CharacterVisual>,
    pub outfits:BTreeMap<String,Archive>,
    pub worlds:Vec<LegacyWorld>,
    pub maps:BTreeMap<u32,Location>,
    /// Original a40_08 model -> pa..pe authored track prefix.
    pub garment_variants:BTreeMap<String,String>,
    pub warnings:Vec<String>,
}

pub fn has_outerwear(a:&Archive)->bool{
    ["_0201.xx","_0203.xx"].iter().all(|suffix|a.entries.keys().any(|k|k.ends_with(suffix)))
}

// Resolve only the model overlay relative to the executable. Changing the
// working directory would silently switch save slots for direct EXE launches.
fn refined_dir()->Option<PathBuf>{
    let exe=std::env::current_exe().ok();
    let bin=exe.as_deref().and_then(Path::parent);
    let project=bin.filter(|dir|dir.ends_with("target/release") || dir.ends_with("target/debug"))
        .and_then(Path::parent).and_then(Path::parent);
    // Cargo build, portable installation, then the launcher's working directory.
    for base in [project,bin,Some(Path::new("."))].into_iter().flatten(){
        let dir=base.join("refined");
        if dir.is_dir(){return Some(dir)}
    }
    None
}

impl Library{
    pub fn open(root:&Path)->Result<Self>{
        let data=if root.join("data").is_dir(){root.join("data")}else{root.to_owned()};
        if !data.join(LST).is_file(){return Err(error(format!("{} 中没有找到 {LST}",data.display())))}
        let mut lib=Self{data:data.clone(),..Default::default()};
        let original=std::env::var_os("RGSN3_ORIGINAL").is_some();
        let visuals=if original{None}else{refined_dir()};
        for entry in fs::read_dir(&data)?{
            let path=entry?.path();
            let name=path.file_name().unwrap().to_string_lossy().to_ascii_lowercase();
            if !name.ends_with(".pp") || matches!(name.as_str(),"base.pp"|"js3sp01.pp"|"js3sp02.pp"|"js3_99_99_99.pp"){continue}
            match Archive::open(&path){
                Ok(a)=>{
                    if let Some(dir)=&visuals{
                        let overlay=dir.join(&name);
                        if overlay.try_exists()?{
                            lib.refined.insert(name.clone(),Archive::open(overlay)?);
                        }
                    }
                    lib.packs.insert(name,a);
                }
                Err(e)=>lib.warnings.push(e.to_string())
            }
        }
        let save=data.join("SAVE");
        for sub in ["M_CHA","M_COS"]{
            let Ok(dirs)=fs::read_dir(save.join(sub)) else {continue};
            for folder in dirs.flatten(){
                let dir=folder.path();
                if !dir.is_dir(){continue}
                let id=folder.file_name().to_string_lossy().into_owned();
                let path=dir.join(format!("{id}.pp"));
                if !path.is_file(){continue}
                let a=match Archive::open(&path){
                    Ok(a)=>a,
                    Err(e)=>{lib.warnings.push(e.to_string());continue}
                };
                if sub=="M_CHA"{
                    if a.has("head.xx") && a.has("body.xx"){
                        let outfits=legacy::wardrobe(&dir.join(format!("{id}.js3cfi"))).unwrap_or_default();
                        lib.characters.insert(id,Character::new(a,outfits));
                    }
                }else{
                    lib.outfits.insert(id,a);
                }
            }
        }
        if !original {
            if let Some(path)=std::env::var_os("RGSN3_PREVIEW_CHARACTER"){
                let visual=CharacterVisual::open(path)?;
                let id=visual.archive.path.file_stem().and_then(|s|s.to_str()).unwrap_or_default();
                if !lib.characters.contains_key(id){return Err(error(format!("没有对应的原版角色：{id}")))}
                println!("单人精修预览 · {id}");
                lib.visuals.insert(id.to_owned(),visual);
            }else if let Some(dir)=visuals{
                let dir=dir.join("characters");
                for id in lib.characters.keys(){
                    let path=dir.join(format!("{id}.pp"));
                    if path.try_exists()?{
                        lib.visuals.insert(id.clone(),CharacterVisual::open(path)?);
                    }
                }
            }
        }
        if let Ok(files)=fs::read_dir(&save){
            for f in files.flatten(){
                let path=f.path();
                if path.extension().is_some_and(|e|e.eq_ignore_ascii_case("js3wrd")){
                    match LegacyWorld::open(&path){
                        Ok(w)=>lib.worlds.push(w),
                        Err(e)=>lib.warnings.push(format!("{} {e}",path.display()))
                    }
                }
            }
            lib.worlds.sort_by_key(|w|w.slot);
        }
        lib.load_maps()?;
        lib.load_garment_variants();
        if lib.maps.is_empty(){return Err(error("地图列表为空，请检查游戏目录"))}
        Ok(lib)
    }
    pub fn resident_name<'a>(&'a self,id:&'a str)->&'a str{
        if id=="sample_004"{return "澪"}
        let Some(c)=self.characters.get(id) else{return id};
        c.name.get_or_init(||legacy::resident_name(&c.archive.path.with_extension("js3csi")))
            .as_deref().unwrap_or(id)
    }
    // Resolve the surface and its vertex-indexed keys together, including
    // after changing only a borrowed face or one of the three hair pieces.
    fn body_visual(&self,look:&crate::world::Appearance)->Option<&Archive>{
        self.visuals.get(&look.model).map(|v| &v.archive)
    }
    pub fn contact_pack(&self,look:&crate::world::Appearance)->Option<&Archive>{
        self.body_visual(look).filter(|a|a.has("contact.bin"))
    }
    pub(crate) fn body_model(&self,look:&crate::world::Appearance)->Result<Model>{
        let id=&look.model;
        let base=&self.characters.get(id).ok_or_else(||error(format!("角色 {id} 不存在")))?.archive;
        let visual=self.body_visual(look);
        if let Some(a)=visual.filter(|a|a.has("body.xx")){
            return Model::parse(&a.read("body.xx")?)
        }
        let mut model=Model::parse(&base.read("body.xx")?)?;
        if let Some(a)=visual.filter(|a|a.has("outer.xx")){
            // Only the everyday exterior was authored. Retain this character's
            // original rig, optional panels, props and material references.
            let outer=Model::parse(&a.read("outer.xx")?)?;
            if outer.frames.len()!=model.frames.len(){return Err(error(format!("{id} 精修骨架不匹配")))}
            for (src,dst) in outer.frames.into_iter().zip(&mut model.frames){
                if src.meshes.is_empty(){continue}
                if src.name!=dst.name || src.bones.len()!=dst.bones.len() ||
                    src.bones.iter().zip(&dst.bones).any(|(a,b)|a.name!=b.name || a.slot!=b.slot){
                    return Err(error(format!("{id} 精修部件不匹配：{}",src.name)))
                }
                dst.meshes=src.meshes;
            }
            model.textures.extend(outer.textures);
        }
        Ok(model)
    }
    pub fn pack(&self,key:&str)->Result<&Archive>{
        self.packs.get(&key.to_ascii_lowercase()).ok_or_else(||error(format!("缺少资源包 {key}")))
    }
    pub fn bytes(&self,pack:&str,name:&str)->Result<Vec<u8>>{
        self.pack(pack)?.read(name)
    }
    pub fn model(&self,pack:&str,name:&str)->Result<Model>{
        let key=pack.to_ascii_lowercase();
        let source=self.refined.get(&key).filter(|a|a.has(name))
            .or_else(||self.packs.get(&key)).ok_or_else(||error(format!("缺少资源包 {pack}")))?;
        Model::parse(&source.read(name)?).map_err(|e|error(format!("{} / {name} 读取失败，{e}",source.path.display())))
    }
    pub fn table(&self,name:&str)->Result<Vec<Vec<String>>>{
        let b=self.bytes(LST,name)?;
        Ok(b.split(|&c| c==b'\n').filter(|row|!row.is_empty()).map(|row|{
            row.strip_suffix(b"\r").unwrap_or(row).split(|&c|c==b'\t').map(|cell|text(cell).trim().to_owned()).collect()
        }).collect())
    }
    fn load_garment_variants(&mut self){
        let keys:Vec<_>=self.packs.get(LST).into_iter().flat_map(|a|a.entries.keys())
            .filter(|k|k.starts_with("js02_")&&k.ends_with(".lst")).cloned().collect();
        let mut found=BTreeMap::new();
        for key in keys{
            if let Ok(rows)=self.table(&key){collect_garment_variants(&rows,&mut found);}
        }
        self.garment_variants=found;
    }
    /// Resolve the authored garment bank from js00_04_01 and the garment XX's
    /// own js02 metadata. Missing optional tracks leave the garment actor-driven.
    pub fn garment_animation(&self,group:&str,name:&str,model:&Model)->Result<Option<Arc<crate::xa::Animation>>>{
        if group.is_empty() || !group.bytes().all(|c|c.is_ascii_alphanumeric()||c==b'_'){return Err(error("服装动作组名称无效"))}
        let key=name.to_ascii_lowercase();
        let prefix=self.garment_variants.get(&key).or_else(||model.materials.iter()
            .find_map(|m|self.garment_variants.get(&format!("{}.xx",m.name.to_ascii_lowercase()))));
        let Some(prefix)=prefix else{return Ok(None)};
        let rows=self.table("js00_04_01.lst")?;
        let Some(header)=rows.first() else{return Ok(None)};
        let Some(column)=(2..header.len()).find(|&i|header[i].eq_ignore_ascii_case(prefix)) else{return Ok(None)};
        let Some(row)=rows.iter().find(|row|row.get(1).is_some_and(|v|v.eq_ignore_ascii_case(group))) else{return Ok(None)};
        let Some(pack_name)=row.get(column).filter(|v|!v.is_empty()&&*v!="0") else{return Ok(None)};
        let pack=self.pack(pack_name)?;
        let file=format!("{prefix}_{group}.xa");
        if !pack.has(&file){return Ok(None)}
        let bytes=pack.read(&file)?;
        Ok(Some(Arc::new(crate::xa::Animation::parse(bytes).map_err(|e|error(format!("{pack_name}/{file}: {e}")))?)))
    }
    pub fn location(&self,id:u32)->Result<&Location>{
        self.maps.get(&id).ok_or_else(||error(format!("找不到区域 {id}")))
    }
    pub fn icon(&self,id:u32,variant:u8)->Result<image::RgbaImage>{
        let key=format!("ai10_01_00_{id:02}_{variant:02}.ema");
        let b=self.bytes("js3_01_04_00.pp",&key).or_else(|_|self.bytes("js3_00_04_00.pp",&key))?;
        if b.get(8..13)!=Some(b".tga\0"){return Err(error("不支持的界面贴图格式"))}
        Ok(image::load_from_memory_with_format(&b[13..],image::ImageFormat::Tga)?.into_rgba8())
    }
    pub fn actor_resource(&self,row_id:&str,column:usize,fallback:&str)->Result<Vec<u8>>{
        for row in self.table("js00_01_00.lst").unwrap_or_default(){
            if row.first().map(String::as_str)!=Some(row_id){continue}
            if let (Some(pack),Some(name))=(row.get(2),row.get(column)){
                if name.to_ascii_lowercase().ends_with(".xa"){
                    if let Ok(bytes)=self.bytes(pack,name){return Ok(bytes)}
                }
            }
        }
        self.bytes(BASE,fallback)
    }
    // Preserve the original table ID: missing voice packs leave holes in this table.
    pub fn voice_catalog(&self)->Vec<(u32,String,String)>{
        self.table("js00_03_08.lst").unwrap_or_default().into_iter().filter_map(|row|{
            let id=row.first()?.parse().ok()?;
            let prefix=row.get(1)?;let pack=row.get(2)?;
            self.pack(pack).ok()?.has(&format!("{prefix}kaw_006.ogg")).then(||(id,prefix.clone(),pack.clone()))
        }).collect()
    }
    pub fn preferred_outfit(&self,id:&str)->Option<String>{
        self.characters.get(id).into_iter().flat_map(|c|c.outfits.iter().map(String::as_str))
            .chain(["XF11","LYQ2","COS2","ZY2"]).find(|&s|self.outfits.get(s).is_some_and(has_outerwear))
            .map(String::from).or_else(||self.outfits.iter().find(|(_,a)|has_outerwear(a)).map(|(n,_)|n.clone()))
    }

    // Normalize only optional visual references at discovery. Rendering, audit
    // and tests must agree on which effects exist. Do not swallow read/parse
    // errors for present entries or missing required geometry/navigation.
    fn optional_effect(&mut self,id:u32,pack:&str,name:&str)->Result<String>{
        if name.is_empty() || name=="0" {return Ok(String::new())}
        if self.pack(pack)?.has(name){return Ok(name.to_owned())}
        let warning=format!("地图 {id} 缺少可选特效 {pack} / {name}，已停用该特效");
        if !self.warnings.contains(&warning){self.warnings.push(warning);}
        Ok(String::new())
    }

    fn load_maps(&mut self)->Result<()>{
        for row in self.table("js00_00_00.lst")?{
            if row.len()<16 || row[2]=="0" || row[2].eq_ignore_ascii_case("dummy.pp") || row[7]=="0" {continue}
            let Ok(id)=row[3].parse::<u32>() else {continue};
            let Ok(rec)=row[0].parse::<u32>() else {continue};
            let pack=row[2].to_ascii_lowercase();
            if !self.packs.get(&pack).is_some_and(|a|a.has(&row[9])){
                self.warnings.push(format!("地图 {id} 缺少 {pack} / {}",row[9]));
                continue
            }
            let glare=self.optional_effect(id,&pack,&row[12])?;
            let ptcl=self.optional_effect(id,&pack,&row[13])?;
            let map=self.maps.entry(id).or_insert_with(||Location{
                id,title:map_title(id,&row[9]),pack,mesh:row[9].clone(),
                actions:row[6].clone(), collision:row[7].clone(),routes:row[8].clone(),
                indoors:row[5]=="1",..Default::default()
            });
            let mode=usize::from(rec%2==0);
            map.motion[mode]=row[10].clone();
            map.light[mode]=row[11].clone();
            map.glare[mode]=glare;
            map.ptcl[mode]=ptcl;
        }
        Ok(())
    }
}

fn collect_garment_variants(rows:&[Vec<String>],out:&mut BTreeMap<String,String>){
    for row in rows{
        for (i,cell) in row.iter().enumerate(){
            let model=cell.to_ascii_lowercase();
            if !model.starts_with("a40_08_")||!model.ends_with(".xx"){continue}
            if let Some(prefix)=row[i+1..].iter().find(|v|matches!(v.to_ascii_lowercase().as_str(),
                "a40_08_pa"|"a40_08_pb"|"a40_08_pc"|"a40_08_pd"|"a40_08_pe")){
                out.insert(model,prefix.to_ascii_lowercase());
            }
        }
    }
}

fn map_title(id:u32,mesh:&str)->String{
    // Descriptive labels for this installation, based on the actual area icons.
    const MAIN:[&str;78]=[
        "樱花街道","家中走廊","更衣间","浴室","客厅","我的房间","卧室","双人房","和室","大宅门厅",
        "洋室","学校走廊","保健室","楼梯间","教室","神社","海边","白色房间","商业街","站前广场",
        "月面","空间站","白色舞台","购物中心","地铁站","林间小径","石室","旅馆客厅","圆浴池","车厢",
        "石像公园","办公室","淋浴间","讲堂","仪式厅","书房","篮球馆","露天温泉","榻榻米房","校门口",
        "游戏厅","红色房间","瀑布海滩","木屋","街机室","便利店","公寓","热带泳池","火车站","地下月台",
        "庭院","起居室","琴房","橙色卧室","餐厅","盥洗室","厨房","室内温泉","淋浴房","水渠",
        "溪流","礼堂","露营地","绿色卧室","紫色卧室","月夜","森林","天空","酒馆","石厅",
        "金色大厅","花园","挂毯厅","地牢","洞窟","遗迹","游泳池","星空平台",
    ];
    const EXTRA:[&str;10]=["石室卧房","樱花公园","教学楼","玻璃门厅","课室","画室","长廊","木制教室","社殿","钢琴房"];
    MAIN.get(id as usize).or_else(||EXTRA.get(id.checked_sub(98)? as usize))
        .map(|s|s.to_string()).unwrap_or_else(||format!("区域 {id:02} · {mesh}"))
}

/// XL v2/v3 lights. Byte 9 belongs to the scene header, not the light count.
/// All installed maps use between one and four records. The extra fields of
/// each light are left uninterpreted; never trust an oversized count or NaN.
#[derive(Clone,Copy,Debug)]
pub struct Light {
    pub color:glam::Vec3,
    pub position:glam::Vec3,
    pub direction:glam::Vec3,
    pub directional:bool,
}

pub fn light(bytes:&[u8])->Result<Vec<Light>>{
    let mut r=crate::io::Reader::new(bytes);
    match r.u32()?{
        2=>r.skip(9)?,3=>r.skip(25)?,_=>return Err(error("未知的 XL 灯光版本")),
    }
    let count=r.u8()?;
    if !(1..=32).contains(&count){return Err(error("XL 灯光数量越界"))}
    let mut lights=Vec::new();
    for _ in 0..count{
        r.name()?;r.name()?;r.skip(1)?;
        let kind=r.u32()?;
        let color=r.vec3()?;r.skip(36)?;
        let position=r.vec3()?;let direction=r.vec3()?;r.skip(96)?;
        if !matches!(kind,1|3) || color.min_element()<0. || color.max_element()>8.
            || direction.length()>2. || position.abs().max_element()>1e7{continue}
        lights.push(Light{color,position,direction,directional:kind==3});
    }
    if lights.is_empty(){return Err(error("无可用光源"))}
    Ok(lights)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn garment_variant_comes_from_model_metadata_not_slot(){
        let rows=vec![
            vec!["3".into(),"a40_08_01_01.xx".into(),"a40_08_pa".into()],
            vec!["4".into(),"a40_08_03_04.xx".into(),"0".into(),"a40_08_pc".into()],
            vec!["5".into(),"a40_06_01_01.xx".into(),"a40_08_pb".into()],
        ];
        let mut map=BTreeMap::new();collect_garment_variants(&rows,&mut map);
        assert_eq!(map.get("a40_08_01_01.xx").map(String::as_str),Some("a40_08_pa"));
        assert_eq!(map.get("a40_08_03_04.xx").map(String::as_str),Some("a40_08_pc"));
        assert_eq!(map.len(),2);
    }

    #[test]
    fn optional_effects_distinguish_missing_from_unreadable()->Result<()>{
        let mut lib=Library::default();
        let mut archive=Archive{path:PathBuf::new(),entries:Default::default()};
        archive.entries.insert("present.ptcl".into(),crate::pp::Entry{
            name:"present.ptcl".into(),size:4,offset:0,
        });
        lib.packs.insert(MAPS.into(),archive);
        for key in ["","0"]{assert!(lib.optional_effect(11,MAPS,key)?.is_empty());}
        assert!(lib.warnings.is_empty());
        for _ in 0..2{assert!(lib.optional_effect(11,MAPS,"missing.ptcl")?.is_empty());}
        assert_eq!(lib.warnings.len(),1);
        assert!(lib.warnings[0].contains("missing.ptcl"));
        let name=lib.optional_effect(11,MAPS,"PRESENT.ptcl")?;
        assert_eq!(name,"PRESENT.ptcl");
        assert!(lib.bytes(MAPS,&name).is_err());
        assert!(lib.optional_effect(11,"absent.pp","missing.ptcl").is_err());
        Ok(())
    }
}
