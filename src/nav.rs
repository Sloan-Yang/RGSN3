//! Map interaction anchors, floor triangles, blockers and original NPC routes.
use crate::{Result,error,io::Reader,library::{Library,Location}};
use glam::{Vec3,Vec2,Vec3Swizzles};

mod collision;
mod water;
#[cfg(test)]
mod tests;
pub(crate) const STANDING_HEIGHT:f32=19.;
pub(crate) const WALK_RADIUS:f32=1.85;

#[derive(Debug,Copy,Clone,PartialEq,Eq)]
pub enum Kind{
    Free, Door(u32), Chair, Bed, Bath, Change, Toilet, Pray, Other,
}
#[derive(Debug,Clone)]
pub struct Anchor{
    pub name:String,
    pub pos:Vec3,
    pub yaw:f32,
    pub other:Vec3,
    pub arrival_yaw:f32,
    pub kind:Kind,
    pub flags:u32,
}
pub fn yaw(direction:Vec3)->f32{direction.x.atan2(direction.z)}
pub fn forward(yaw:f32)->Vec3{Vec3::new(yaw.sin(),0.,yaw.cos())}
pub fn horizontal(v:Vec3)->Vec3{Vec3::new(v.x,0.,v.z)}

fn triple(s:&str)->Option<Vec3>{
    let mut fields=s.split_whitespace().map(|n|n.parse::<f32>().ok());
    let v=Vec3::new(fields.next()??,fields.next()??,fields.next()??);
    v.is_finite().then_some(v)
}

pub fn anchors(bytes:&[u8])->Vec<Anchor>{
    read_anchors(bytes,|_,_,_|{})
}

fn read_anchors(bytes:&[u8],mut bed:impl FnMut(usize,Vec3,Vec3))->Vec<Anchor>{
    let data=String::from_utf8_lossy(bytes);
    let lines=data.lines().map(str::trim).collect::<Vec<_>>();
    let mut a=vec![];
    for r in lines.windows(14){
        let name=r[0].to_ascii_lowercase();
        if !name.contains("_n_"){continue}
        let Some(pos)=triple(r[4]) else{continue};
        let Some(axis)=triple(r[3]) else{continue};
        let Ok(flags)=r[13].parse::<u32>() else{continue};
        let link=r[8].to_ascii_lowercase();
        let target=link.rsplit_once("zzz").and_then(|(_,n)|n.parse().ok());
        let kind=if let Some(id)=target{Kind::Door(id)}
        else if name.contains("_free"){Kind::Free}
        else if name.contains("_isu"){Kind::Chair}
        else if name.contains("_sleep"){Kind::Bed}
        else if name.contains("_shower")||name.contains("_yubune"){Kind::Bath}
        else if name.contains("_datui"){Kind::Change}
        else if name.contains("_toilet"){Kind::Toilet}
        else if name.contains("_inoru"){Kind::Pray}
        else{Kind::Other};
        if kind==Kind::Bed{
            if let (Some(lo),Some(hi))=(triple(r[6]),triple(r[7])){
                bed(a.len(),lo.min(hi),lo.max(hi));
            }
        }
        a.push(Anchor{name,pos,yaw:yaw(axis),other:triple(r[12]).unwrap_or_default(),
            arrival_yaw:yaw(triple(r[11]).unwrap_or(Vec3::Z)),kind,flags});
    }
    a
}


#[derive(Default)]
pub struct Routes{
    pub nodes:Vec<Vec3>,
    paths:Vec<Vec<u16>>,
}
impl Routes{
    pub fn parse(data:&[u8])->Result<Self>{
        let mut r=Reader::new(data);
        let count=r.count(512,"导航点数")?;
        let mut nodes=Vec::new();
        for _ in 0..count{
            nodes.push(r.vec3()?);
            r.skip(10)?;
        }
        let mut paths=vec![];
        for _ in 0..count*count{
            let n=r.count(count,"路径长度")?;
            let mut path=Vec::with_capacity(n);
            for _ in 0..n{
                path.push(r.count(count-1,"路径点索引")? as u16);
            }
            paths.push(path);
        }
        Ok(Self{nodes,paths})
    }
    fn nearest(&self,pos:Vec3)->Option<usize>{
        self.nodes.iter().enumerate().min_by(|(_,a),(_,b)|a.distance_squared(pos).total_cmp(&b.distance_squared(pos))).map(|(idx,_)|idx)
    }
    pub fn path(&self,from:Vec3,to:Vec3)->Vec<Vec3>{
        let mut out=vec![];
        if let (Some(a),Some(b))=(self.nearest(from),self.nearest(to)){
            let ids=&self.paths[a*self.nodes.len()+b];
            for &id in ids{
                out.push(self.nodes[id as usize]);
            }
        }
        out.push(to);
        out
    }
}

#[derive(Clone,Copy)]
pub struct Triangle(pub [Vec3;3]);

impl Triangle{
    pub fn height(&self,p:Vec2)->Option<f32>{
        let [a,b,c]=self.0;
        let u=(b-a).xz();
        let v=(c-a).xz();
        let d=p-a.xz();
        let area=u.perp_dot(v);
        if area.abs()<0.00001{return None}
        let s=d.perp_dot(v)/area;
        let t=u.perp_dot(d)/area;
        if s>=-0.0002 && t>=-0.0002 && s+t<=1.0002{
            Some(a.y+(b.y-a.y)*s+(c.y-a.y)*t)
        }else{None}
    }
    /// Intersection fraction along a segment. Winding doesn't matter.
    pub fn hit(&self,origin:Vec3,dir:Vec3)->Option<f32>{
        let [a,b,c]=self.0;
        let (u,v)=(b-a,c-a);
        let h=dir.cross(v);
        let det=u.dot(h);
        if det.abs()<1e-6{return None}
        let d=origin-a;
        let s=d.dot(h)/det;
        if !(-1e-6..=1.000001).contains(&s){return None}
        let q=d.cross(u);
        let t=dir.dot(q)/det;
        if t< -1e-6 || s+t>1.000001{return None}
        let k=v.dot(q)/det;
        (k>1e-6 && k<=1.).then_some(k)
    }
    // JS3 COL typically stores a wall panel as just its baseline and the
    // height at one end. Do not extend slanted faces, XX meshes or floors.
    fn panel_top(&self)->Option<Self>{
        let [mut a,mut b,mut top]=self.0;
        if a.y>top.y{std::mem::swap(&mut a,&mut top);}
        if b.y>top.y{std::mem::swap(&mut b,&mut top);}
        if top.y<=a.y.max(b.y)+0.01{return None}
        if a.xz().distance_squared(top.xz())>b.xz().distance_squared(top.xz()){
            std::mem::swap(&mut a,&mut b);
        }
        if a.xz().distance_squared(top.xz())>0.01 || a.xz().distance_squared(b.xz())<0.01{return None}
        Some(Self([b,top,Vec3::new(b.x,top.y,b.z)]))
    }
}

#[derive(Default)]
pub struct Nav{
    pub anchors:Vec<Anchor>,
    /// JS3AP bed anchor index and world-space bounds, including side anchors.
    pub beds:Vec<(usize,Vec3,Vec3)>,
    pub routes:Routes,
    pub floors:Vec<Triangle>,
    pub walls:Vec<Triangle>,
    pub bounds:(Vec3,Vec3),
    pub spawns:Vec<Vec3>,
    pub reconstructed:bool,
    water:water::Water,
}

impl Nav{
    pub fn load(lib:&Library,map:&Location)->Result<Self>{
        let actions=lib.bytes(&map.pack,&map.actions)?;
        let mut nav=Self::from_col(&lib.bytes(&map.pack,&map.collision)?)?;
        nav.anchors=read_anchors(&actions,|i,lo,hi|nav.beds.push((i,lo,hi)));
        if let Ok(data)=lib.bytes(&map.pack,&map.routes){
            nav.routes=Routes::parse(&data)?;
        }
        // These add-ons reuse another map's collision and placement records.
        // Use nearby horizontal XX faces and opaque barriers in those scenes.
        let rebuild=matches!(map.id,26|31|32|40|42|65..=75|101|103);
        let surfaces=water::frames(map.id);
        if rebuild || !surfaces.is_empty() || nav.missing_mattress(){
            // Visual bevels and set dressing must not become collision or new seats.
            if let Ok(model)=lib.bytes(&map.pack,&map.mesh).and_then(|data|crate::xx::Model::parse(&data)){
                if rebuild{nav.recover_geometry(&model);}
                nav.recover_mattresses(&model);
                if !surfaces.is_empty(){nav.water=water::Water::load(&model,surfaces);}
            }
        }
        if nav.anchors.is_empty() && nav.floors.is_empty(){return Err(error("该地图缺少站立点和地面"))}
        nav.find_spawns(map.id);
        Ok(nav)
    }
    fn recover_geometry(&mut self,model:&crate::xx::Model){
        let (mut floors,mut walls)=(Vec::new(),Vec::new());
        for f in &model.frames {
            let base=water::floor_limit(&f.name);
            for mesh in &f.meshes{
                if matches!(mesh.flags[0]&12,4|8){continue}
                if model.materials.get(mesh.material).is_none_or(|m|m.diffuse.w<0.65){continue}
                let pts=mesh.vertices.iter().map(|v|f.world.transform_point3(v.pos)).collect::<Vec<_>>();
                for tri in mesh.indices.chunks_exact(3){
                    let [a,b,c]=[tri[0],tri[1],tri[2]].map(|i|pts[i as usize]);
                    let normal=(b-a).cross(c-a);
                    let twice_area=normal.length();
                    if twice_area<4.0{continue}
                    let y=normal.y.abs()/twice_area;
                    let min=a.y.min(b.y).min(c.y);
                    let max=a.y.max(b.y).max(c.y);
                    if y>0.76 && min>=base && max<=4.{
                        floors.push(Triangle([a,b,c]));
                    }else if y<0.32 && min<STANDING_HEIGHT+4. && max>1.6 && max-min>1.6{
                        walls.push(Triangle([a,b,c]));
                    }
                }
            }
        }
        if floors.len()>=2 && floors.iter().any(|t|t.height(Vec2::ZERO).is_some() || t.0[0].length()<100.){
            self.bounds=(Vec3::splat(f32::INFINITY),Vec3::splat(f32::NEG_INFINITY));
            for p in floors.iter().flat_map(|t|t.0){
                self.bounds.0=self.bounds.0.min(p);
                self.bounds.1=self.bounds.1.max(p);
            }
            self.floors=floors;
            self.walls=walls;
            self.reconstructed=true;
        }
    }
    fn find_spawns(&mut self,id:u32){
        let mut candidates=Vec::new();
        let base=match id{
            // The first street anchor is a dead end facing a hedge. Stand on
            // the section of the cherry walk with space for the camera behind.
            0=>Vec3::new(-130.,0.,-55.),
            4=>Vec3::new(2.,0.,23.),
            12=>Vec3::new(-14.6,0.,-32.3),
            // Start on the west platform, not in the gap between platforms.
            22=>Vec3::new(-86.,0.,17.),
            // These rooms share oversized collision bounds. Keep the first
            // candidate inside the rendered floor, away from partitions.
            26 if self.reconstructed=>Vec3::new(41.,0.,-41.),
            // The original center is directly under the hanging whiteboard.
            31=>Vec3::new(14.,0.,-50.),
            32 if self.reconstructed=>Vec3::new(12.,0.,-34.),
            36=>Vec3::new(0.,0.,160.),
            // The school pool is fenced off from the unrelated default floor.
            37=>Vec3::new(-390.,5.2,-245.),
            // Use the courtyard and platform anchors, not the origin inside
            // the school or behind the wall of the carriage.
            39=>Vec3::new(300.,0.,-200.),
            40 if self.reconstructed=>Vec3::new(57.,0.07,-41.),
            48=>Vec3::new(10.9,0.35,30.8),
            // The floor at (0,0) extends underneath a low table, a raised
            // bed and a school desk. Start in the adjacent aisle instead.
            58=>Vec3::new(-13.,0.,13.),
            72 if self.reconstructed=>Vec3::new(-26.,0.,39.),
            77=>Vec3::new(0.,0.,-840.),
            102=>Vec3::new(-65.,0.,0.),
            _=>Vec3::ZERO,
        };
        // In the small changing room the first free anchor puts the camera
        // outside the walls. Try the center first but keep the original routes.
        if id>=17 || matches!(id,0|2|4|12){candidates.push(base);}
        // The second candidate also sets the preferred initial view. Look
        // down the central aisle rather than at an unlit side wall.
        if id==40 && self.reconstructed{candidates.push(base+Vec3::X*8.);}
        if !self.reconstructed{
            candidates.extend(self.anchors.iter().filter(|a|a.kind==Kind::Free).map(|a|a.pos));
        }
        let authored=candidates.len();
        candidates.push(base);
        for i in 0..20{
            let d=forward(i as f32*2.4);
            candidates.push(base+d*(8.+(i/4) as f32*6.));
        }
        let mut centers:Vec<_>=self.floors.iter().map(|t|{
            let [a,b,c]=t.0;
            ((b-a).cross(c-a).length_squared(),(a+b+c)/3.)
        }).collect();
        centers.sort_by(|a,b|b.0.total_cmp(&a.0));
        candidates.extend(centers.iter().take(24).map(|(_,p)|*p));
        for radius in [2.4,WALK_RADIUS]{
            if radius==WALK_RADIUS{
                candidates.extend(centers.iter().skip(24).map(|(_,p)|*p));
                candidates.extend_from_slice(&self.routes.nodes);
            }
            for (i,&p) in candidates.iter().enumerate(){
                let p=if self.floors.is_empty(){p}else{
                    let Some(y)=self.floor(p) else{continue};
                    Vec3::new(p.x,y,p.z)
                };
                if self.spawns.iter().any(|q|q.distance_squared(p)<25.){continue}
                if !self.body_clear(p,radius,STANDING_HEIGHT){continue}
                // A floor often continues straight through a closed table or
                // an exterior wall. Don't seed a second actor inside that loop.
                if i>=authored && !self.spawns.is_empty(){
                    let nearest=self.spawns.iter().min_by(|a,b|a.distance_squared(p).total_cmp(&b.distance_squared(p))).unwrap();
                    if !self.walk_clear(*nearest,p){continue}
                }
                self.spawns.push(p);
                if self.spawns.len()>=24{return}
            }
            if !self.spawns.is_empty(){return}
        }
    }
    pub fn open_heading(&self,p:Vec3,prefer:f32)->f32{
        let focus=p+Vec3::Y*11.;
        let score=|angle:f32|{
            let ahead=forward(angle);
            let back=self.ray(focus,-ahead*28.+Vec3::Y*5.);
            let front=self.ray(focus,ahead*36.);
            back.min(0.95)*2.+front*0.75+(angle-prefer).cos()*0.12
        };
        let mut best=(prefer,score(prefer));
        for i in 1..16{
            let a=prefer+i as f32*std::f32::consts::TAU/16.;
            let s=score(a);
            if s>best.1{best=(a,s)}
        }
        best.0
    }
    pub fn from_col(data:&[u8])->Result<Self>{
        let mut r=Reader::new(data);
        if r.u32()?!=100{return Err(error("不支持的碰撞数据版本"))}
        let mut nav=Self::default();
        let mut min=Vec3::splat(f32::INFINITY);
        let mut max=-min;
        for wall in [false,true]{
            let groups=r.count(1024,"碰撞组")?;
            for _ in 0..groups{
                let _name=r.name()?;
                if wall{r.skip(4)?;}
                r.skip(1)?;
                let n=r.count(65536,"碰撞顶点")?;
                let mut points=Vec::with_capacity(n);
                for _ in 0..n{
                    let p=r.vec3()?;
                    if !wall{min=min.min(p);max=max.max(p);}
                    points.push(p);
                }
                let count=r.count(1_000_000,"碰撞三角形")?;
                // Three separate arrays hold each triangle's A, B and C index.
                let mut triangles=vec![Triangle([Vec3::ZERO;3]);count];
                for axis in 0..3{
                    for tri in &mut triangles{
                        let id=r.u16()? as usize;
                        tri.0[axis]=*points.get(id).ok_or_else(||error("碰撞三角形索引无效"))?;
                    }
                }
                // Sorted indices, normals, plane coefficients and group bounds.
                r.skip(count*22+24)?;
                if wall{
                    // A few add-ons also supply explicit upper halves. Leave
                    // those pairs intact rather than overlapping their faces.
                    let upper:Vec<_>=triangles.iter().filter(|t|{
                        let [a,b,c]=t.0;
                        let top=a.y.max(b.y).max(c.y);
                        t.0.iter().filter(|p|p.y>=top-0.01).count()==2
                    }).collect();
                    nav.walls.reserve(count*2);
                    for &t in &triangles{
                        nav.walls.push(t);
                        if let Some(other)=t.panel_top(){
                            let [a,b,_]=other.0;
                            if !upper.iter().any(|u|u.0.contains(&a) && u.0.contains(&b)){
                                nav.walls.push(other);
                            }
                        }
                    }
                }else{nav.floors.extend(triangles)}
            }
        }
        if min.is_finite(){nav.bounds=(min,max)}
        Ok(nav)
    }
    // Some add-ons mark a whole room or reuse another bed's box. A fallback
    // interaction range can be useful there, but must never unlock geometry.
    fn valid_bed(&self,index:usize,lo:Vec3,hi:Vec3)->bool{
        let size=hi-lo;
        (2.0..=44.).contains(&size.x) && (2.0..=44.).contains(&size.z)
            && self.anchors.get(index).is_some_and(|a|a.kind==Kind::Bed
                && horizontal(a.pos.clamp(lo,hi)-a.pos).length_squared()<1.)
    }
    pub(crate) fn bed_bounds(&self,index:usize)->Option<(Vec3,Vec3)>{
        self.beds.iter().find(|&&(i,lo,hi)|i==index && self.valid_bed(i,lo,hi))
            .map(|&(_,lo,hi)|(lo,hi))
    }
    pub fn floor(&self,p:Vec3)->Option<f32>{
        self.support(p,false)
    }
    pub fn ground(&self,mut p:Vec3)->Vec3{
        if let Some(y)=self.floor(p){p.y=y;}
        p
    }
    pub fn spawn(&self,index:usize)->Vec3{
        if let Some(p)=self.spawns.get(index%self.spawns.len().max(1)){return *p}
        let mut free=self.anchors.iter().filter(|a|a.kind==Kind::Free);
        let n=free.clone().count();
        let p=free.nth(index%n.max(1)).map(|a|a.pos)
            .or_else(||self.routes.nodes.get(index%self.routes.nodes.len().max(1)).copied())
            .or_else(||self.floors.first().map(|t|(t.0[0]+t.0[1]+t.0[2])/3.))
            .or_else(||self.anchors.first().map(|a|a.pos)).unwrap_or_default();
        self.travel(self.ground(p),Vec3::ZERO,WALK_RADIUS)
    }


    pub fn ray(&self,origin:Vec3,dir:Vec3)->f32{
        self.walls.iter().chain(&self.floors).filter_map(|tri|tri.hit(origin,dir)).fold(1.,f32::min)
    }
    pub fn clear(&self,from:Vec3,to:Vec3)->bool{
        let dir=to-from;
        let right=dir.cross(Vec3::Y).normalize_or_zero()*1.6;
        [Vec3::ZERO,right,-right].into_iter().all(|side|{
            let start=from+side+Vec3::Y*5.;
            !self.walls.iter().any(|t|t.hit(start,dir).is_some())
        })
    }
    pub fn route(&self,start:Vec3,end:Vec3)->Vec<Vec3>{
        if self.walk_clear(start,end){return vec![end]}
        let mut path=self.routes.path(start,end);
        while path.len()>1 && self.walk_clear(start,path[1]){path.remove(0);}
        path
    }
}

