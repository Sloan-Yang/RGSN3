//! Convert the visible layers of one or more legacy models into skinned batches.
use crate::{Result,error,library::{Library,BASE,has_outerwear},rig::{Part,Rig},xa::Animation,xx::{Model,Material}};
use bytemuck::{Pod,Zeroable};
use glam::{Mat4,Vec3,Vec4};
use image::RgbaImage;
use std::collections::HashMap;
use std::sync::Arc;

mod ground;
pub(crate) mod detail;

#[repr(C)]
#[derive(Pod,Zeroable,Clone,Copy)]
pub struct Point {
    pub position:[f32;3],
    pub normal:[f32;3],
    pub uv:[f32;2],
    pub indices:[u32;4],
    pub weights:[f32;4],
}

#[repr(C)]
#[derive(Pod,Zeroable,Clone,Copy)]
pub struct Surface{
    pub color:[f32;4],
    pub params:[f32;4],
}

#[derive(Default,Clone,Copy,PartialEq,Eq,Debug)]
pub enum Pass{
    #[default]
    Opaque,
    Shadow,
    Glass,
    Light,
}
pub struct Batch{
    pub name:String,
    pub pass:Pass,
    pub surface:Surface,
    pub texture:Arc<RgbaImage>,
    pub vertices:Vec<Point>,
    pub indices:Vec<u32>,
    pub part:Part,
    pub facial:Vec<crate::expression::Weights>,
}

pub(crate) struct Lightmap {
    pub image:RgbaImage,
    pub uv:HashMap<usize,Vec<[f32;2]>>,
}

#[derive(Default)]
pub struct Scene {
    pub rig:Rig,
    pub batches:Vec<Batch>,
    pub effects:crate::fx::Effects,
    shapes:Option<Arc<crate::expression::Shapes>>,
    pub(crate) details: HashMap<usize, detail::Layer>,
    pub(crate) lightmap: Option<Lightmap>,
    pub(crate) body: crate::profile::Body,
    pub(crate) accepts_deposits:bool,
}

// The neutral body is assembled from several adjacent patches. The other
// variants occupy the same seams, so enabling all of a01_O_* doubles faces.
struct BodyLayers {
    pieces: HashMap<String, usize>,
    torso: &'static str,
    insert: &'static str,
    skin: Option<usize>,
    split_insert: bool,
}

impl BodyLayers {
    fn new(model: &Model) -> Self {
        let skin = model.materials.iter().position(|m| m.name.eq_ignore_ascii_case("a01_m_karada_01"));
        // Editors can append a replacement with the same name. Resolve a
        // single mesh per name, as the rig's joint lookup already does.
        let pieces: HashMap<_, _> = model.frames.iter().enumerate()
            .filter(|(_, f)| !f.meshes.is_empty())
            .map(|(i, f)| (f.name.to_ascii_lowercase(), i)).collect();
        let faces = |name: &str, only_skin: bool| pieces.get(name).map(|&i| &model.frames[i]).into_iter()
            .flat_map(|f| &f.meshes)
            .filter(|m| !only_skin || skin == Some(m.material))
            .map(|m| m.indices.len() / 3).sum::<usize>();
        // A few edited packages put the uncut torso in _02. Other packages
        // overlay the TN panel with custom geometry but keep a stock KN.
        let full = faces("a01_o_hadaka_02", true) > faces("a01_o_hadaka_01", true);
        let tn = faces("a01_o_bodytn", true);
        let kn = faces("a01_o_bodykn", true);
        Self {
            torso: if full { "hadaka_02" } else { "hadaka_01" },
            insert: if kn > 0 && (tn == 0 || (kn == 120 && tn != 108)) { "bodykn" } else { "bodytn" },
            skin,
            split_insert: tn == 28 && faces("a01_o_bodytn", false) == 108,
            pieces,
        }
    }

    fn visible(&self, name: &str) -> bool {
        let Some(piece) = name.strip_prefix("a01_o_") else { return false };
        piece == self.torso || piece == self.insert ||
            matches!(piece, "hadakal_01" | "hadakar_01" | "tanimat_000" | "hesot_000") ||
            (piece.ends_with("_01") && ["ude", "te", "momo", "sune", "asikubi", "asisaki"]
                .iter().any(|prefix| piece.starts_with(prefix)))
    }
}

// S15 stores one shared base and two mutually exclusive chains. The D/S/C
// nodes are alternate overlays, not missing segments of the base mesh.
fn player_detail_chain(model:&Model)->Option<char>{
    let names:std::collections::HashSet<_>=model.frames.iter().filter(|f|!f.meshes.is_empty())
        .map(|f|f.name.to_ascii_lowercase()).collect();
    ['k','a'].into_iter().find(|c|(3..=7).all(|i|names.contains(&format!("s01_o_kou{c}_{i:02}"))))
}
fn player_detail(name:&str,chain:Option<char>)->bool{
    if matches!(name,"s01_o_kout_01"|"s01_o_kou_02"){return true}
    let Some(tail)=name.strip_prefix("s01_o_kou") else{return false};
    let Some((variant,segment))=tail.split_once('_') else{return false};
    variant.len()==1 && variant.chars().next()==chain && matches!(segment,"03"|"04"|"05"|"06"|"07")
}
fn visible(part:Part,name:&str,ancestors:&str)->bool{
    match part {
        Part::Player=>name.starts_with("s01_o_"),
        Part::Head=>!["siru","namida","hoho"].iter().any(|s|name.contains(s)),
        Part::Clothing(_)=>!["all_st02","all_st03","all_st04","all_st05","all_st06","datui","_atari"]
            .iter().any(|v|ancestors.contains(v)||name.contains(v)),
        _=>true,
    }
}


fn surface(m:&Material,part:Part,flags:u8)->(Pass,Surface){
    let key=m.name.to_ascii_lowercase();
    let scene=matches!(part,Part::Scene|Part::Prop);
    // The two blend bits on the submesh are authoritative for add-on rooms
    // whose materials are often named numerically. 0xc is an alpha texture.
    let shadow=scene && flags&12==8;
    let light=scene && flags&12==4;
    let pass=if shadow{Pass::Shadow}else if light{Pass::Light}
        else if m.diffuse.w<0.96 || key.contains("matuge") || key.contains("mayu") {Pass::Glass}
        else{Pass::Opaque};
    let mut color=m.diffuse;
    if scene{
        color=(color.truncate().max(m.ambient.truncate()*0.86)*1.19).min(Vec3::ONE).extend(color.w);
    }else if m.name.starts_with("a40_") || key.contains("huku"){
        color=(color.truncate()*1.16).min(Vec3::ONE).extend(color.w)
    }
    let skin=matches!(part,Part::Head|Part::Body) || key.contains("hada") || key.contains("kao");
    let mode=match pass{Pass::Shadow=>1.,Pass::Light=>2.,_=>0.};
    let spec=if scene{0.}else{m.specular.truncate().max_element().min(0.45)};
    (pass, Surface{color:color.to_array(),params:[mode,if scene{0.}else if skin {2.}else{1.},spec,m.power.min(100.)]})
}

impl Scene {
    pub fn add(&mut self,model:&Model,part:Part,bank:Option<&Animation>)->Result<()>{
        self.add_inner(model,part,bank,None,visible)
    }
    fn add_inner(&mut self,model:&Model,part:Part,bank:Option<&Animation>,garment:Option<Arc<Animation>>,
        visible:fn(Part,&str,&str)->bool)->Result<()>{
        let link=self.rig.attach_with_garment(model,part,bank,garment);
        let body = (part == Part::Body).then(|| BodyLayers::new(model));
        let chain=if part==Part::Player{player_detail_chain(model)}else{None};
        let first_batch = self.batches.len();
        let mut groups=HashMap::new();
        let mut textures=HashMap::new();
        let mut path:Vec<String>=Vec::with_capacity(model.frames.len());
        for (i,frame) in model.frames.iter().enumerate(){
            let name=frame.name.to_ascii_lowercase();
            let parent=frame.parent.map(|p|path[p].as_str()).unwrap_or("");
            path.push(format!("{parent}/{name}"));
            if frame.meshes.is_empty() || !visible(part,&name,&path[i]){continue}
            if body.as_ref().is_some_and(|b| !b.visible(&name) || b.pieces.get(&name) != Some(&i)) {continue}
            // s15 uses alternate full and cut-down skin meshes. Keep both on
            // one SX skeleton; never mix their shared materials into one draw.
            let layer=if part!=Part::Player{part}
                else if name.starts_with("s01_o_kou"){
                    if !player_detail(&name,chain){continue}
                    Part::PlayerDetail
                }
                else if name.starts_with("s01_o_karada_"){Part::PlayerBody}
                else if path[i].contains("/s01_n_huku_") || name.starts_with("s01_o_hada_"){Part::PlayerOutfit}
                else{Part::Player};
            let rigid=self.rig.influence(link.joints[i],Mat4::IDENTITY);
            let mut palette=[rigid;256];
            for bone in &frame.bones{
                if let Some(&joint)=link.by_name.get(&bone.name.to_ascii_lowercase()){
                    if let Some(index)=palette.get_mut(bone.slot){
                        *index=self.rig.influence(joint,bone.inverse_bind);
                    }
                }
            }
            for mesh in &frame.meshes{
                let mut material = mesh.material;
                if let Some(b) = &body {
                    if let Some(skin) = b.skin {
                        if b.split_insert && name == "a01_o_bodytn" {
                            material = skin;
                        } else if material != skin && frame.meshes.iter().any(|m| m.material == skin) {
                            continue;
                        }
                    }
                }
                let Some(m)=model.materials.get(material) else {continue};
                if m.diffuse.w<0.003 && !bank.is_some_and(|a|a.colors.contains_key(&m.name)){continue}
                // The decal is a second set of UVs on the *same* skin triangles.
                // Keep these islands separate from the rest of the skin draw.
                let detail=body.as_ref().and_then(|_|detail::Kind::on(&name));
                let finish=if matches!(part,Part::Scene|Part::Prop){mesh.finish()}else{0};
                let baked=part==Part::Scene && !mesh.light_uv.is_empty();
                let tag=(material,mesh.flags[0]&12,layer,detail,finish,baked);
                let group=if let Some(&idx)=groups.get(&tag){idx}
                else{
                    let k=&m.textures[0];
                    let (pass,mut surface)=surface(m,part,mesh.flags[0]);
                    if finish!=0 {surface.params[1]=-f32::from(finish);}
                    let tex=if let Some(t)=textures.get(k){Arc::clone(t)}else{
                        let image=match model.textures.get(k) {
                            Some(t)=>t.decode().map_err(|e|error(format!("贴图 {k} 读取失败，{e}")))?,
                            None=>RgbaImage::from_pixel(1,1,image::Rgba([255;4])),
                        };
                        let image=Arc::new(image);
                        textures.insert(k.clone(),image.clone());
                        image
                    };
                    let idx=self.batches.len();
                    self.batches.push(Batch{name:m.name.clone(),pass,surface,texture:tex,vertices:vec![],indices:vec![],part:layer,facial:vec![]});
                    groups.insert(tag,idx);
                    idx
                };
                if let (Some(kind),Some(body))=(detail,&body){
                    let layer=self.details.entry(group).or_insert_with(||detail::Layer::new(kind,model,body));
                    layer.append(&name,mesh,model,body);
                }
                if baked {
                    let lightmap=self.lightmap.as_mut().ok_or_else(||error("场景缺少光照贴图"))?;
                    lightmap.uv.entry(group).or_default().extend_from_slice(&mesh.light_uv);
                }
                let g=&mut self.batches[group];
                let start=g.vertices.len() as u32;
                let morph=if part==Part::Head{self.shapes.as_ref().map(|s|s.part_weights(&name))}else{None};
                for v in &mesh.vertices{
                    let mut indices=[rigid;4];
                    let mut weights=[1.,0.,0.,0.];
                    if !frame.bones.is_empty(){
                        let mut total=0.;
                        for j in 0..4{
                            indices[j]=palette[v.bones[j] as usize];
                            weights[j]=if v.bones[j]==255{0.}else{v.weights[j].clamp(0.,1.)};
                            total+=weights[j];
                        }
                        if total>0.001{
                            for w in &mut weights{*w/=total;}
                        }else{indices[0]=rigid; weights=[1.,0.,0.,0.]}
                    }
                    if part==Part::Head{
                        g.facial.push(morph.as_ref().map(|f|f(v.index,v.pos)).unwrap_or_default());
                    }
                    g.vertices.push(Point{position:v.pos.to_array(),normal:v.normal.to_array(),uv:v.uv.to_array(),indices,weights});
                }
                // Visibility belongs to the garment. Cutting body triangles by
                // height here also cuts them in open, sleeveless and changed outfits.
                g.indices.extend(mesh.indices.iter().map(|&v|start+v as u32));
            }
        }
        if body.is_some() {
            crate::topology::stitch(&mut self.batches[first_batch..]);
        }
        Ok(())
    }
    pub fn environment(m:&Model,bank:Option<&Animation>)->Result<Self>{
        let mut scene=Self::default();
        if let Some(tex)=m.textures.get("rfx_irradiance.png") {
            scene.lightmap=Some(Lightmap{image:tex.decode()?,uv:HashMap::new()});
        }
        scene.add(m,Part::Scene,bank)?;
        Ok(scene)
    }
    pub fn player(lib:&Library,bank:&Animation)->Result<Self>{
        let mut scene=Self::default();
        scene.add(&lib.model(BASE,"s15_01.xx")?,Part::Player,Some(bank))?;
        scene.shadow();
        Ok(scene)
    }

    pub fn resident(lib:&Library,bank:&Animation,id:&str,outfit:&str)->Result<Self>{
        Self::dressed(lib,bank,&crate::world::Appearance{model:id.into(),outfit:outfit.into(),..Default::default()})
    }
    pub fn dressed(lib:&Library,bank:&Animation,look:&crate::world::Appearance)->Result<Self>{
        Self::with_shapes(lib,bank,look,None)
    }
    pub fn dressed_group(lib:&Library,bank:&Animation,look:&crate::world::Appearance,group:&str)->Result<Self>{
        Self::with_shapes_group(lib,bank,look,None,group)
    }
    pub fn with_shapes(lib:&Library,bank:&Animation,look:&crate::world::Appearance,shapes:Option<Arc<crate::expression::Shapes>>)->Result<Self>{
        Self::with_shapes_group(lib,bank,look,shapes,"map")
    }
    pub fn with_shapes_group(lib:&Library,bank:&Animation,look:&crate::world::Appearance,shapes:Option<Arc<crate::expression::Shapes>>,group:&str)->Result<Self>{
        let (id,outfit)=(&look.model,&look.outfit);
        let own=lib.characters.get(id).ok_or_else(||error(format!("角色 {id} 不存在")))?;
        let part_source=|source:&str|{
            let (key,base)=lib.characters.get_key_value(source).unwrap_or((id,own));
            (&base.archive,lib.visuals.get(key))
        };
        let (head,visual)=part_source(&look.head_model);
        let head=visual.map_or(head,|v|&v.archive);
        let shapes=match visual{
            Some(v) if shapes.is_some()=>Some(v.shapes()?),
            _=>shapes,
        };
        let mut scene=Self{shapes,body:look.body,accepts_deposits:lib.contact_pack(look).is_some(),..Default::default()};
        if !lib.outfits.get(outfit).is_some_and(has_outerwear) {
            return Err(error(format!("没有可用的完整套装 {outfit}")));
        }
        if look.inner_layer && !look.has_inner(lib) {
            return Err(error("内搭部件不完整，已保留原搭配"));
        }
        scene.add(&lib.body_model(look)?,Part::Body,Some(bank))?;
        scene.add(&Model::parse(&head.read("head.xx")?)?,Part::Head,Some(bank))?;
        for (key,source) in ["hairF.xx","hairB.xx","hairS.xx"].into_iter().zip(&look.hair_parts){
            let (base,visual)=part_source(source);
            let hair=visual.filter(|v|v.archive.has(key)).map_or(base,|v|&v.archive);
            if hair.has(key){scene.add(&Model::parse(&hair.read(key)?)?,Part::Hair,Some(bank))?;}
        }
        for &(slot,_) in crate::profile::PARTS{
            if !look.shows_layer(slot) {continue}
            if let Some((clothes, name))=look.piece(lib,slot){
                let model=Model::parse(&clothes.read(name)?)?;
                let garment=lib.garment_animation(group,name,&model)?;
                scene.add_inner(&model,Part::Clothing(slot),Some(bank),garment,visible)?;
            }
        }
        crate::fitting::shape(&mut scene.batches,&look.body);
        let day=look.pregnancy_day;
        crate::fitting::fit(&mut scene.batches,day);
        scene.shadow();
        Ok(scene)
    }
    fn shadow(&mut self){
        let idx=self.rig.influence(0,Mat4::IDENTITY);
        self.rig.shadow=Some(idx as usize);
        let vertices=[(-1.,-1.),(-1.,1.),(1.,1.),(1.,-1.)].into_iter().map(|(x,z)|{
            Point{position:[x*4.9,0.07,z*3.6],uv:[x*0.5+0.5,z*0.5+0.5],normal:[0.,1.,0.],indices:[idx;4],weights:[1.,0.,0.,0.]}
        }).collect();
        let t=RgbaImage::from_fn(64,64,|x,y|{
            let d=((x as f32-31.5).powi(2)+(y as f32-31.5).powi(2))/1024.;
            let a=((1.-d).max(0.).powi(2)*130.) as u8;
            image::Rgba([a,a,a,255])
        });
        self.batches.push(Batch{name:"footprint".into(),part:Part::Prop,facial:vec![],vertices,indices:vec![0,1,2,0,2,3],
            texture:Arc::new(t),pass:Pass::Shadow,surface:Surface{color:Vec4::ONE.to_array(),params:[1.,0.,0.,0.]}});
    }
}
