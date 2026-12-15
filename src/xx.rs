//! Version 1 XX scene graph, meshes, skin palettes, materials and textures.
use std::collections::HashMap;
use crate::{error, io::Reader, Result};
use glam::{Mat4, Vec2, Vec3, Vec4};
use image::{ImageFormat, RgbaImage};

#[derive(Debug)]
pub struct Vertex{
    pub index:u32,
    pub pos:Vec3,
    pub normal:Vec3,
    pub uv:Vec2,
    pub bones:[u8;4],
    pub weights:[f32;4],
}
#[derive(Debug)]
pub struct Mesh{
    pub material:usize,
    pub flags:[u8;16],
    pub indices:Vec<u16>,
    pub vertices:Vec<Vertex>,
    pub light_uv:Vec<[f32;2]>,
}

impl Mesh {
    // Only the refined scenery exporter owns these reserved bytes. Stock XX
    // meshes also use extra UV channels, for entirely different purposes.
    pub(crate) fn finish(&self)->u8 {
        if &self.flags[12..]==b"RFX1" {self.flags[11]} else {0}
    }
}
#[derive(Debug)]
pub struct Bone {
    pub name:String,
    pub slot:usize,
    pub inverse_bind:Mat4,
}
#[derive(Debug)]
pub struct Frame{
    pub name:String,
    pub parent:Option<usize>,
    pub local:Mat4,
    pub world:Mat4,
    pub meshes:Vec<Mesh>,
    pub bones:Vec<Bone>,
}
pub struct Material{
    pub name:String,
    pub diffuse:Vec4,
    pub ambient:Vec4,
    pub specular:Vec4,
    pub emissive:Vec4,
    pub power:f32,
    pub textures:[String;4],
    pub flags:[u8;88],
}
pub struct Texture{
    pub width:u32,
    pub height:u32,
    pub data:Vec<u8>,
    pub kind:u32,
}

impl Texture {
    pub fn decode(&self)->Result<RgbaImage>{
        let d=&self.data;
        let fmt=if d.starts_with(b"\x89PNG"){ImageFormat::Png}
            else if d.starts_with(b"\xff\xd8"){ImageFormat::Jpeg}
            // Several mod packs swap the BMP/TGA metadata. Check the DIB instead.
            else if d.starts_with(b"BM") || (d.starts_with(&[0,0]) && d.len()>=30
                && matches!(u32::from_le_bytes(d[14..18].try_into().unwrap()),12|40|52|56|108|124)
                && d[26..28]==[1,0]){ImageFormat::Bmp}
            else{ImageFormat::Tga};
        let mut data;
        let bytes=if fmt==ImageFormat::Bmp && d.starts_with(&[0,0]){
            data=d.clone();
            data[..2].copy_from_slice(b"BM");
            &data[..]
        }else{&d[..]};
        let mut reader=image::ImageReader::with_format(std::io::Cursor::new(bytes),fmt);
        let mut limits=image::Limits::default();
        limits.max_image_width=Some(8192);
        limits.max_image_height=Some(8192);
        limits.max_alloc=Some(256*1024*1024);
        reader.limits(limits);
        Ok(reader.decode()?.into_rgba8())
    }
}

#[derive(Default)]
pub struct Model{
    pub frames:Vec<Frame>,
    pub materials:Vec<Material>,
    pub textures:HashMap<String,Texture>,
}

impl Model{
    pub fn parse(bytes:&[u8])->Result<Self>{
        let mut r=Reader::new(bytes);
        let version=r.u32()?;
        if version!=1{return Err(error(format!("暂不支持 XX 版本 {version}")))}
        r.skip(22)?;
        let mut m=Self::default();
        m.add_frame(&mut r,None,0)?;
        r.skip(4)?;
        let mats=r.count(16384,"材质数量")?;
        for _ in 0..mats{
            let name=r.name()?;
            let mut color=||->Result<Vec4>{Ok(r.vec3()?.extend(r.f32()?).abs())};
            let (diffuse,ambient,specular,emissive)=(color()?,color()?,color()?,color()?);
            let power=r.f32()?;
            let mut textures=std::array::from_fn(|_|String::new());
            for slot in &mut textures{
                *slot=r.name()?.to_ascii_lowercase();
                r.skip(16)?;
            }
            let flags=r.take(88)?.try_into().unwrap();
            m.materials.push(Material{name,diffuse,ambient,specular,emissive,power,textures,flags});
        }
        let count=r.count(16384,"贴图数量")?;
        for _ in 0..count{
            let name=r.name()?.to_ascii_lowercase();
            r.skip(4)?;
            let width=r.u32()?;
            let height=r.u32()?;
            r.skip(16)?;
            let kind=r.u32()?;
            r.skip(1)?;
            let len=r.count(128*1024*1024,"贴图长度")?;
            let data=r.take(len)?.to_vec();
            m.textures.insert(name,Texture{width,height,kind,data});
        }
        if r.left()!=0{return Err(error(format!("XX 文件尾部仍有 {} 个字节",r.left())))}
        Ok(m)
    }

    fn add_frame(&mut self,r:&mut Reader<'_>,parent:Option<usize>,depth:usize)->Result<()>{
        if depth>256 || self.frames.len()>65535{return Err(error("节点层级或数量异常"))}
        let name=r.name()?;
        let children=r.count(65535,"子节点数量")?;
        let local=r.matrix()?;
        let world=parent.map(|p|self.frames[p].world*local).unwrap_or(local);
        r.skip(16)?;
        let mesh_count=r.count(16384,"网格数量")?;
        r.skip(40)?;
        let mut meshes=Vec::new();
        let mut bones=Vec::new();
        if mesh_count!=0{
            let extra_uv=r.u8()? as usize;
            for _ in 0..mesh_count {
                let flags:[u8;16]=r.take(16)?.try_into().unwrap();
                let material=r.u32()? as usize;
                let count=r.count(6_000_000,"三角形索引数量")?;
                if count%3!=0{return Err(error("三角形索引不完整"))}
                let indices:Vec<_>=r.take(count*2)?.chunks_exact(2).map(|p|u16::from_le_bytes([p[0],p[1]])).collect();
                let vertex_count=r.count(65536,"顶点数量")?;
                if indices.iter().any(|&i|i as usize>=vertex_count){return Err(error(format!("{name} 的三角形索引越界")))}
                let mut vertices=Vec::with_capacity(vertex_count);
                for _ in 0..vertex_count{
                    let index=r.u32()?;
                    let pos=r.vec3()?;
                    let w=r.vec3()?;
                    let weights=[w.x,w.y,w.z,(1.-w.element_sum()).max(0.)];
                    let ids=r.take(4)?.try_into().unwrap();
                    let normal=r.vec3()?;
                    let uv=r.vec2()?;
                    vertices.push(Vertex{index,pos,normal,uv,bones:ids,weights});
                }
                let mut mesh=Mesh{vertices,indices,material,flags,light_uv:vec![]};
                if mesh.finish()!=0 && flags[10]==1 && extra_uv==1 {
                    mesh.light_uv.reserve_exact(vertex_count);
                    for _ in 0..vertex_count {mesh.light_uv.push(r.vec2()?.to_array());}
                }else{
                    r.skip(vertex_count*extra_uv*8)?;
                }
                meshes.push(mesh);
            }
            let shared=r.u16()? as usize;
            r.skip(8+shared*52)?;
            let palette=r.count(4096,"骨骼数量")?;
            for _ in 0..palette {
                let name=r.name()?;
                let slot=r.count(4096,"骨骼索引")?;
                let inverse_bind=r.matrix()?;
                bones.push(Bone{name,slot,inverse_bind});
            }
        }
        let id=self.frames.len();
        self.frames.push(Frame{name,parent,local,world,meshes,bones});
        for _ in 0..children { self.add_frame(r,Some(id),depth+1)?; }
        Ok(())
    }
    pub fn triangles(&self)->usize{
        self.frames.iter().flat_map(|f|&f.meshes).map(|m|m.indices.len()/3).sum()
    }
}
