//! Random access to the JS3 variant of PP. No extraction or write access.
use crate::{error, io::{Reader,text}, Result};
use std::{collections::BTreeMap,fs::File,io::{Read,Seek,SeekFrom},path::{Path,PathBuf}};

const ITEM_SIZE:usize=268;
const MAGIC_MASK:u32=0xde02_2c34;
const MAX_ENTRY:usize=256*1024*1024;

#[derive(Debug,Clone)]
pub struct Entry {
    pub name:String,
    pub offset:u64,
    pub size:usize,
}

#[derive(Debug)]
pub struct Archive {
    pub path:PathBuf,
    pub entries:BTreeMap<String,Entry>,
}

fn transform_table(data:&mut [u8]){
    let mut mask=[0x34_u8,0x2c,0x02,0xde,0xb6,0x6b,0x29,0x08];
    let delta=[0x3a,0xe3,0x87,0xc2,0xbd,0x1e,0xa6,0xfe];
    for block in data.chunks_mut(8){
        for (i,byte) in block.iter_mut().enumerate(){
            *byte^=mask[i];
            mask[i]=mask[i].wrapping_add(delta[i]);
        }
    }
}

/// All subfiles and most legacy saves use this transform, reset per file.
/// An odd trailing byte is stored as-is.
pub fn transform(data:&mut [u8]){
    let mut mask=[358_u16,164,43,411];
    let delta=[156,54,30,232];
    for block in data.chunks_mut(8){
        for (i,word) in block.chunks_exact_mut(2).enumerate(){
            let bytes=mask[i].to_le_bytes();
            word[0]^=bytes[0];
            word[1]^=bytes[1];
            mask[i]=mask[i].wrapping_add(delta[i]);
        }
    }
}

impl Archive {
    pub fn open(path:impl AsRef<Path>)->Result<Self>{
        let path=path.as_ref().to_owned();
        let mut file=File::open(&path).map_err(|e|error(format!("{} ({})",path.display(),e)))?;
        let size=file.metadata()?.len();
        let mut prefix=[0;5];
        file.read_exact(&mut prefix)?;
        if prefix[0]!=0x37 {
            return Err(error(format!("无法识别资源包 {}",path.display())));
        }
        let count=(u32::from_le_bytes(prefix[1..].try_into().unwrap())^MAGIC_MASK) as usize;
        if count>65536 || (count*ITEM_SIZE+9) as u64>size {
            return Err(error(format!("资源包目录长度异常 {}",path.display())));
        }
        let mut table=vec![0;count*ITEM_SIZE];
        file.read_exact(&mut table)?;
        let mut tail=[0;4];
        file.read_exact(&mut tail)?;
        let first_data=(count*ITEM_SIZE+9) as u64;
        if (u32::from_le_bytes(tail)^MAGIC_MASK) as u64!=first_data {
            return Err(error(format!("资源包目录结束标记错误 {}",path.display())));
        }
        transform_table(&mut table);
        let mut r=Reader::new(&table);
        let mut entries=BTreeMap::new();
        for _ in 0..count {
            let name=text(r.take(260)?);
            let len=r.u32()? as usize;
            let offset=r.u32()? as u64;
            if name.is_empty() || offset<first_data || offset+len as u64>size {
                return Err(error(format!("{} 中的条目 {name} 范围无效",path.display())));
            }
            entries.insert(name.to_ascii_lowercase(),Entry{name,size:len,offset});
        }
        Ok(Self{path,entries})
    }

    pub fn has(&self,name:&str)->bool {
        self.entries.contains_key(&name.to_ascii_lowercase())
    }
    pub fn read(&self,name:&str)->Result<Vec<u8>>{
        self.read_prefix(name,MAX_ENTRY)
    }
    pub(crate) fn read_prefix(&self,name:&str,limit:usize)->Result<Vec<u8>>{
        let key=name.to_ascii_lowercase();
        let e=self.entries.get(&key).ok_or_else(||error(format!("{} 中缺少 {name}",self.path.display())))?;
        if e.size>MAX_ENTRY{return Err(error(format!("{name} 超过单个资源的读取上限")))}
        let mut f=File::open(&self.path)?;
        f.seek(SeekFrom::Start(e.offset))?;
        // The transform works on 16-bit words. An odd prefix is not an odd file.
        let count=e.size.min(limit);
        let mut b=vec![0;e.size.min(count.next_multiple_of(2))];
        f.read_exact(&mut b)?;
        transform(&mut b);
        b.truncate(count);
        Ok(b)
    }
}

