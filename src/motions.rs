//! Discover action banks by actual PP entries. Identity is (pack, file, slot),
//! never just a slot number: every XA restarts numbering at zero.
use crate::{error,library::{Library,BASE},xa::{Animation,Clip},Result};
use std::{collections::{BTreeMap,BTreeSet},path::Path,sync::Arc};
use serde_json::json;

#[derive(Clone,Debug)]
pub struct Source {
    pub pack:String,
    pub resident:Option<String>,
    pub player:Option<String>,
    pub label:String,
    pub base:bool,
}

pub struct Banks {
    pub ax:Option<Arc<Animation>>,
    pub sx:Option<Arc<Animation>>,
}

pub fn sources(lib:&Library)->Vec<Source>{
    let mut list=vec![Source{pack:BASE.into(),resident:Some("ax01_01_01.xa".into()),player:Some("sx01_01_01.xa".into()),label:"基础 · 住户 / 玩家".into(),base:true}];
    for (pack,a) in &lib.packs{
        if !pack.contains("_08_"){continue}
        let mut used=BTreeSet::new();
        for name in a.entries.keys().filter(|k|k.ends_with("_01_01.xa")){
            if used.contains(name){continue}
            let Some(key)=name.strip_prefix('a').or_else(||name.strip_prefix('s')) else{continue};
            let ax=format!("a{key}");let sx=format!("s{key}");
            used.insert(ax.clone());used.insert(sx.clone());
            let label=format!("双人 · {} / {}",key.trim_end_matches("_01_01.xa").to_uppercase(),pack);
            list.push(Source{pack:pack.clone(),resident:a.has(&ax).then_some(ax),player:a.has(&sx).then_some(sx),label,base:false});
        }
    }
    for (pack,a) in &lib.packs {
        for name in a.entries.keys().filter(|n|n.ends_with(".xa")){
            let category=if pack==BASE && matches!(name.as_str(),"a15_01.xa"|"d15_01.xa"){"造型"}
                else if pack.contains("_07_") && name.starts_with("a40_"){"服装轨道"}else{continue};
            list.push(Source{pack:pack.clone(),resident:Some(name.clone()),player:None,label:format!("{category} · {name} / {pack}"),base:false});
        }
    }
    list
}

pub fn present(c:&Clip)->bool{!c.name.is_empty() || c.end>c.start}
impl Source{
    pub fn motion_group(&self)->String{
        if self.base{return "map".into()}
        if self.pack.contains("_08_"){
            if let Some(name)=self.resident.as_deref().and_then(|n|n.strip_prefix('a')){
                if let Some(code)=name.strip_suffix("_01_01.xa"){return code.into()}
            }
        }
        if self.pack.contains("_07_"){"none".into()}else{"map".into()}
    }
    pub fn paired_catalog(&self,lib:&Library)->Result<[Vec<Clip>;2]>{
        let archive=lib.pack(&self.pack)?;
        let [Some(ax),Some(sx)]=[self.resident.as_deref(),self.player.as_deref()]else{return Err(error("缺少双人轨道"))};
        Ok([Animation::catalog(archive,ax)?,Animation::catalog(archive,sx)?])
    }
    pub fn load(&self,lib:&Library)->Result<Banks>{
        let read=|name:&str,id:&str|->Result<Arc<Animation>>{
            let bytes=if self.base{lib.actor_resource(id,4,name)?}else{lib.bytes(&self.pack,name)?};
            let bank=Animation::parse(bytes).map_err(|e|error(format!("{}/{name}: {e}",self.pack)))?;
            if bank.track_count()==0{return Err(error(format!("{name} 缺少轨道")))}
            Ok(Arc::new(bank))
        };
        Ok(Banks{ax:self.resident.as_deref().map(|name|read(name,"1")).transpose()?,
            sx:self.player.as_deref().map(|name|read(name,"8")).transpose()?})
    }
}
impl Banks{
    pub fn clips(&self,id:usize)->[Option<&Clip>;2]{
        [&self.ax,&self.sx].map(|bank|bank.as_ref()?.clips.get(id).filter(|c|present(c)))
    }
    pub fn ids(&self)->Vec<usize>{
        let count=[&self.ax,&self.sx].into_iter().flatten().map(|b|b.clips.len()).max().unwrap_or(0);
        (0..count).filter(|&i|self.clips(i).iter().any(Option::is_some)).collect()
    }
}

/// Inventory all XA files, including non-actor animation. A missing or invalid
/// action bank is an error, not an empty successful scan.
pub fn audit(lib:&Library)->Result<()>{
    let mut inventory=BTreeMap::new();
    for (pack,archive) in &lib.packs{
        for name in archive.entries.keys().filter(|key|key.ends_with(".xa")){
            let kind=if name=="a01_01.xa"{"facial"}else if pack=="room.pp" || (pack.contains("_01_") && !pack.contains("_08_") && !pack.contains("_07_") && !pack.contains("_02_")) {"scene"}else{"other"};
            inventory.insert(format!("{pack}/{name}"),kind);
        }
    }
    let mut reports=Vec::new();let mut failures=Vec::new();let mut rows=0usize;let mut tracks=0usize;
    let groups=sources(lib);
    for source in &groups{
        let banks=match source.load(lib){Ok(b)=>b,Err(e)=>{failures.push(e.to_string());continue}};
        let mut sides=Vec::new();
        for (file,bank) in [(&source.resident,&banks.ax),(&source.player,&banks.sx)]{
            let (Some(file),Some(bank))=(file,bank) else{continue};
            let key=format!("{}/{file}",source.pack);
            inventory.insert(key.clone(),if source.pack.contains("_07_"){"clothing"}else{"actor"});
            let mut entries=Vec::new();
            for (slot,c) in bank.clips.iter().enumerate().filter(|(_,c)|present(c)){
                let mid=(c.start+c.end)*0.5;
                let ok=c.start<=c.end && (0..bank.track_count()).all(|i|{
                    [c.start,mid,c.end].iter().all(|&frame|bank.sample(i,frame).is_some_and(|p|p.matrix().is_finite()))
                });
                if !ok{failures.push(format!("{key}:{slot} 轨道无效"));}
                tracks+=1;
                entries.push(json!({"slot":slot,"name":c.name,"start":c.start,"end":c.end,"static":c.start==c.end,"valid":ok}));
            }
            sides.push(json!({"file":key,"tracks":bank.track_count(),"entries":entries}));
        }
        let ids=banks.ids();rows+=ids.len();
        reports.push(json!({"group":source.label,"slots":ids.len(),"sides":sides}));
    }
    let count=inventory.values().filter(|v|matches!(**v,"actor"|"clothing")).count();
    println!("XA inventory: {} files; {count} action/garment files in {} groups; {rows} distinct group/slot keys, {tracks} role clips, {} issues",inventory.len(),groups.len(),failures.len());
    for line in failures.iter().take(12){eprintln!("{line}")}
    let report=json!({"files":inventory,"groups":reports,"role_clips":tracks,"slots":rows,"errors":failures});
    crate::store::save(Path::new("logs/motions.json"),&report)?;
    if !failures.is_empty(){return Err(error("动作检查失败，详见 logs/motions.json"))}
    Ok(())
}
