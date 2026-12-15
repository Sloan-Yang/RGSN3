//! The original game's directory is never used for new saves.
use crate::{Result,error,world::{Atlas,World},library::Library};
use std::{fs,path::{Path,PathBuf},io::Write};
use serde::{de::DeserializeOwned,Serialize};

pub fn load<T:DeserializeOwned>(path:&Path)->Result<T>{
    if fs::metadata(path)?.len()>16*1024*1024{return Err(error("存档文件过大"))}
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}

pub fn save<T:Serialize>(path:&Path,value:&T)->Result<()>{
    commit(path,value,true)
}
fn commit<T:Serialize>(path:&Path,value:&T,rotate:bool)->Result<()>{
    if let Some(dir)=path.parent(){fs::create_dir_all(dir)?}
    let bytes=serde_json::to_vec_pretty(value)?;
    let tmp=path.with_extension("tmp");
    let mut f=fs::File::create(&tmp)?;
    f.write_all(&bytes)?;
    f.sync_all()?;
    drop(f);
    if rotate && path.is_file(){
        if fs::read(path)?==bytes {fs::remove_file(tmp)?;return Ok(())}
        let bak=path.with_extension("bak");
        let next=path.with_extension("backup-tmp");
        fs::copy(path,&next)?;
        if bak.is_file(){fs::copy(&bak,path.with_extension("bak2"))?;}
        fs::rename(next,bak)?;
    }
    fs::rename(tmp,path)?;
    Ok(())
}

pub const DIR:&str=if cfg!(feature="native"){"userdata"}else{"userdata-bevy"};
pub fn path(slot:usize)->PathBuf{Path::new(DIR).join(format!("world-{slot}.json"))}
#[cfg(not(feature="native"))]
pub fn desktop_slot(slot:usize)->Option<PathBuf>{
    ["userdata","target/release/userdata"].map(|base|Path::new(base).join(format!("world-{slot}.json")))
        .into_iter().filter(|p|p.is_file()).max_by_key(|p|p.metadata().and_then(|m|m.modified()).ok())
}
pub fn world(slot:usize,lib:&Library,atlas:&Atlas)->Result<World>{
    world_file(&path(slot),lib,atlas)
}
pub fn world_file(path:&Path,lib:&Library,atlas:&Atlas)->Result<World>{
    let mut w:World=load(path)?;
    w.restore_family()?;
    w.validate(lib,atlas)?;
    Ok(w)
}

pub fn write_world(slot:usize,w:&World,lib:&Library,atlas:&Atlas)->Result<()>{
    w.validate(lib,atlas)?;
    let dest=path(slot);
    // A corrupt slot is not a new backup. Preserve both previous generations.
    if dest.is_file() && world(slot,lib,atlas).is_err(){
        let now=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos();
        fs::copy(&dest,dest.with_extension(format!("unreadable-{now}")))?;
        return commit(&dest,w,false)
    }
    save(&dest,w)
}

