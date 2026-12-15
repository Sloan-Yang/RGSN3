//! A walking body is a vertical cylinder. Clip each nearby face to the body
//! interval first: a single horizontal slice misses low rails and overhangs.
use super::{Nav,Triangle,STANDING_HEIGHT,WALK_RADIUS};
use glam::{Vec2,Vec3,Vec3Swizzles};

const STEP:f32=3.;
// Native raised mattresses are roughly five units above the surrounding floor.
const BED_STEP:f32=6.;
const SKIN:f32=0.001;

#[derive(Clone,Copy)]
struct Hit{
    time:f32,
    normal:Vec2,
    depth:f32,
}

impl Hit{
    fn earlier(self,b:Self)->Self{
        if b.time<self.time || b.depth>self.depth{b}else{self}
    }
}

// Two parallel planes can clip a triangle into at most a pentagon. Its XZ
// projection is convex, often just a line segment for an upright wall.
#[derive(Default)]
struct Footprint{
    points:[Vec2;5],
    len:usize,
}
impl Footprint{
    fn push(&mut self,p:Vec3){
        self.points[self.len]=p.xz();
        self.len+=1;
    }
    fn clip(t:&Triangle,lo:f32,hi:f32)->Self{
        let mut poly=Self::default();
        let mut a=t.0[2];
        for b in t.0{
            let levels=if a.y<b.y{[lo,hi]}else{[hi,lo]};
            for y in levels{
                if a.y.min(b.y)<y && y<a.y.max(b.y){
                    poly.push(a.lerp(b,(y-a.y)/(b.y-a.y)));
                }
            }
            if b.y>=lo && b.y<=hi{poly.push(b);}
            a=b;
        }
        poly
    }

    // Swept disk vs. each edge's strip and round ends. Resolve existing
    // overlaps from the *start* side, never from an endpoint past the wall.
    fn sweep(&self,p:Vec2,v:Vec2,r:f32)->Option<Hit>{
        if self.len==0{return None}
        let mut hit=Hit{time:1.,normal:Vec2::ZERO,depth:0.};
        let mut nearest=Vec2::splat(f32::INFINITY);
        let mut outward=Vec2::X;
        let (mut pos,mut neg)=(false,false);
        let speed2=v.length_squared();
        let mut a=self.points[self.len-1];
        for &b in &self.points[..self.len]{
            let edge=b-a;
            let d=p-a;
            a=b;
            let len2=edge.length_squared();
            if len2<1e-10{continue}
            let sign=edge.perp_dot(d);
            pos|=sign>0.;neg|=sign<0.;
            let off=d-edge*(d.dot(edge)/len2).clamp(0.,1.);
            let mut n=edge.perp()/len2.sqrt();
            if n.dot(v)>0.{n=-n;}
            if off.length_squared()<nearest.length_squared(){
                nearest=off;
                // Right on the plane there is no previous side. Prefer the
                // direction of escape, including a preceding correction.
                outward=if n.dot(v)<0.{-n}else{n};
            }
            if speed2==0.{continue}
            let approach=-v.dot(n);
            let gap=d.dot(n)-r;
            if gap>=-SKIN && gap<approach*hit.time && approach>0.{
                let time=(gap/approach).max(0.);
                let along=(d+v*time).dot(edge);
                if (0.0..=len2).contains(&along){hit=Hit{time,normal:n,depth:0.};}
            }
            let toward=-d.dot(v);
            if toward<=0.{continue}
            let disc=toward*toward-speed2*(d.length_squared()-r*r);
            if disc<=0.{continue}
            let time=((toward-disc.sqrt())/speed2).max(0.);
            if time<hit.time{
                hit=Hit{time,normal:(d+v*time).normalize_or_zero(),depth:0.};
            }
        }
        let inside=pos!=neg;
        let distance=nearest.length();
        if inside || distance<r-SKIN*0.1{
            let mut normal=if distance>1e-5{nearest/distance}else{outward};
            if inside && distance>1e-5{normal=-normal;}
            let depth=if inside{r+distance}else{r-distance};
            return Some(Hit{time:0.,normal,depth})
        }
        (hit.time<1.).then_some(hit)
    }
}

impl Nav{
    fn missing_tread(&self,(i,lo,hi):(usize,Vec3,Vec3))->bool{
        if !self.valid_bed(i,lo,hi){return false}
        let pos=self.anchors[i].pos;
        self.floor(pos).is_some_and(|y|pos.y-y>STEP && pos.y-y<=BED_STEP)
    }

    pub(super) fn missing_mattress(&self)->bool{
        self.beds.iter().any(|&bed|self.missing_tread(bed))
    }

    // Some add-ons leave the room floor intact underneath a rotated bed and
    // omit the tread from COL. A sleep marker alone is insufficient (benches,
    // tables and open ground also have them). Retain the actual XX outline.
    pub(super) fn recover_mattresses(&mut self,model:&crate::xx::Model){
        for k in 0..self.beds.len(){
            let slot=self.beds[k];
            if !self.missing_tread(slot){continue}
            let center=self.anchors[slot.0].pos;
            let bed_frames=model.frames.iter().filter(|f|!f.meshes.is_empty()
                && f.name.as_bytes().windows(4).any(|s|s.eq_ignore_ascii_case(b"_bed")));
            'search:for frame in bed_frames{
                for mesh in &frame.meshes{
                    if mesh.flags[0]&12!=0 || model.materials.get(mesh.material).is_none_or(|m|m.diffuse.w<0.65){continue}
                    let mut lo=Vec3::splat(f32::INFINITY);
                    let mut hi=-lo;
                    let mut covered=false;
                    let mut top=Vec::new();
                    for face in mesh.indices.chunks_exact(3){
                        let tri=Triangle([face[0],face[1],face[2]].map(|i|frame.world.transform_point3(mesh.vertices[i as usize].pos)));
                        let [a,b,c]=tri.0;
                        let min=a.min(b).min(c);
                        let max=a.max(b).max(c);
                        if min.y<center.y-0.6 || max.y>center.y+0.6 || max.y-min.y>0.2{continue}
                        if (b-a).cross(c-a).y.abs()<0.01{continue}
                        covered|=tri.height(center.xz()).is_some();
                        lo=lo.min(min);hi=hi.max(max);
                        top.push(tri);
                    }
                    if !covered || !self.valid_bed(slot.0,lo,hi){continue}
                    // One shared footprint for the centre and the two sides.
                    for (_,l,h) in &mut self.beds{
                        if (*l,*h)==(slot.1,slot.2){*l=lo;*h=hi;}
                    }
                    self.floors.extend(top);
                    break 'search
                }
            }
        }
    }

    // Match actual, nearly level COL faces to JS3AP sleep slots. The boxes
    // can be inset from the frame and a single face can span two beds. Check
    // every vertex, not just the contact: a storey crossing a bed isn't a bed.
    fn mattress(&self,t:&Triangle)->bool{
        let [a,b,c]=t.0;
        let min=a.min(b).min(c);
        let max=a.max(b).max(c);
        if max.y-min.y>0.2{return false}
        t.0.iter().all(|p|self.beds.iter().any(|&(i,lo,hi)|{
            // A narrow table just outside the box is not part of the bed,
            // even when its top lies within the frame's alignment tolerance.
            if min.x>=hi.x || min.z>=hi.z || max.x<=lo.x || max.z<=lo.z
                || !self.valid_bed(i,lo,hi) || (self.anchors[i].pos.y-p.y).abs()>0.6{return false}
            let margin=(hi-lo).xz()*0.25;
            (p.xz()-p.xz().clamp(lo.xz(),hi.xz())).abs().cmple(margin).all()
        }))
    }

    pub(crate) fn on_mattress(&self,feet:Vec3)->bool{
        !self.beds.is_empty() && self.floors.iter().any(|t|t.height(feet.xz()).is_some_and(|y|(y-feet.y).abs()<SKIN)
            && self.mattress(t))
    }

    // Normally use the nearest level. For walking, prefer the actual
    // mattress over any room floor continuing underneath it at the seam.
    pub(super) fn support(&self,p:Vec3,beds:bool)->Option<f32>{
        let mut nearest:Option<f32>=None;
        for t in &self.floors{
            let Some(y)=t.height(p.xz()) else{continue};
            if beds && y>p.y+STEP && y<=p.y+BED_STEP && self.mattress(t){return Some(y)}
            if nearest.is_none_or(|old|(y-p.y).abs()<(old-p.y).abs()){nearest=Some(y);}
        }
        nearest
    }

    // A short vertical face is a riser only if a tread actually meets its
    // upper edge. A low freestanding wall on level ground still blocks.
    fn riser(&self,t:&Triangle,feet:Vec3,v:Vec2,hit:Hit,r:f32)->bool{
        let [a,b,c]=t.0;
        let top=a.y.max(b.y).max(c.y);
        if top>feet.y+STEP || self.floors.is_empty(){return false}
        let contact=feet.xz()+v*hit.time-hit.normal*(r-hit.depth);
        [-0.1,0.1].into_iter().any(|offset|{
            let q=contact+hit.normal*offset;
            self.floor(Vec3::new(q.x,top,q.y)).is_some_and(|y|(y-top).abs()<0.05)
        })
    }

    fn sweep(&self,feet:Vec3,v:Vec2,r:f32,height:f32,beds:bool)->Option<Hit>{
        let p=feet.xz();
        let min=p.min(p+v)-r;
        let max=p.max(p+v)+r;
        let hi=feet.y+height-SKIN;
        let mut first:Option<Hit>=None;
        // Higher floor faces are solid platforms, not a path through a bed
        // base or the ceiling. A walkable step must stay available.
        for (faces,lo,is_wall) in [(&self.walls,feet.y+SKIN,true),(&self.floors,feet.y+STEP+SKIN,false)]{
            if hi<=lo{continue}
            for t in faces{
                let [a,b,c]=t.0;
                // A ramp starts within stepping distance even if its uphill
                // end rises above the knees (the main hall staircase does).
                let bottom=a.y.min(b.y).min(c.y);
                if (!is_wall && bottom<lo) || a.y.max(b.y).max(c.y)<lo || bottom>hi
                    || a.x.max(b.x).max(c.x)<min.x || a.x.min(b.x).min(c.x)>max.x
                    || a.z.max(b.z).max(c.z)<min.y || a.z.min(b.z).min(c.z)>max.y{continue}
                let Some(hit)=Footprint::clip(t,lo,hi).sweep(p,v,r) else{continue};
                if !is_wall && self.pool_rim(feet,t){continue}
                // The disk meets the edge a radius before its centre, and
                // overlaps it for another radius after stepping down. Allow
                // only that tread, never its headboard, walls or overheads.
                if beds && !is_wall && a.y.max(b.y).max(c.y)<=feet.y+BED_STEP && self.mattress(t){continue}
                if is_wall && self.riser(t,feet,v,hit,r){continue}
                if hit.depth>0. && v.dot(hit.normal)>=hit.depth{continue}
                first=Some(first.map_or(hit,|old|old.earlier(hit)));
            }
        }
        first
    }

    /// Obstacle clearance only; a raised/lying body need not stand on a floor.
    /// Height is measured upwards from `feet`, not from the map origin.
    pub fn body_clear(&self,feet:Vec3,radius:f32,height:f32)->bool{
        self.sweep(feet,Vec2::ZERO,radius,height,false).is_none()
    }

    fn landing(&self,from:Vec3,at:Vec2,beds:bool)->Option<Vec3>{
        let mut q=Vec3::new(at.x,from.y,at.y);
        if self.floors.is_empty(){return Some(q)}
        q.y=self.support(q,beds)?;
        if self.covered_water(q){return None}
        let rise=q.y-from.y;
        if rise.abs()<=STEP || self.pool_step(from,q){return Some(q)}
        (beds && rise.abs()<=BED_STEP && self.on_mattress(if rise>0.{q}else{from})).then_some(q)
    }

    /// Shortcut test for the NPC route graph, separate from interaction sight.
    pub fn walk_clear(&self,from:Vec3,to:Vec3)->bool{
        self.walk_clear_for(from,to,WALK_RADIUS)
    }

    pub(crate) fn walk_clear_for(&self,from:Vec3,to:Vec3,radius:f32)->bool{
        self.walk_segment(from,to,radius).is_some_and(|p|self.floors.is_empty() || (to.y-p.y).abs()<=STEP)
    }

    /// Trace an unobstructed stride without sliding. Route planning must see
    /// the same treads, headroom and body width as the eventual movement.
    pub(crate) fn walk_segment(&self,from:Vec3,to:Vec3,radius:f32)->Option<Vec3>{
        let beds=!self.beds.is_empty();
        let v=to.xz()-from.xz();
        let mut start=from;
        let mut last=from;
        if !self.floors.is_empty(){
            let steps=(v.length().ceil() as usize).max(1);
            for i in 1..=steps{
                let next=self.landing(last,from.xz()+v*(i as f32/steps as f32),beds)?;
                // Sweep level stretches together rather than rechecking every
                // wall at each floor sample on a long corridor.
                if (next.y-start.y).abs()>0.1{
                    // A sweep that starts inside a panel can legally move
                    // out of it. Check the raised landing before that sweep,
                    // exactly as step() does for the physical walker.
                    if self.sweep(start,next.xz()-start.xz(),radius,STANDING_HEIGHT,beds).is_some()
                        || self.sweep(next,Vec2::ZERO,radius,STANDING_HEIGHT,beds).is_some(){return None}
                    start=next;
                }
                last=next;
            }
        }
        self.sweep(start,to.xz()-start.xz(),radius,STANDING_HEIGHT,beds).is_none()
            .then_some(to.with_y(last.y))
    }

    fn step(&self,start:Vec3,mut v:Vec2,r:f32,beds:bool)->Option<Vec3>{
        let mut p=start;
        for _ in 0..6{
            let Some(hit)=self.sweep(p,v,r,STANDING_HEIGHT,beds) else{
                let q=self.landing(start,p.xz()+v,beds)?;
                if (q.y-start.y).abs()>SKIN && self.sweep(q,Vec2::ZERO,r,STANDING_HEIGHT,beds).is_some(){return None}
                return Some(q)
            };
            if hit.depth>0.{
                // Sweep corrections too: applying a push directly could
                // teleport a trapped actor through the opposite thin wall.
                v+=hit.normal*(hit.depth+SKIN-v.dot(hit.normal));
                continue
            }
            let move_to_contact=v*hit.time+hit.normal*SKIN;
            p.x+=move_to_contact.x;p.z+=move_to_contact.y;
            v*=1.-hit.time;
            v-=hit.normal*v.dot(hit.normal).min(0.);
        }
        // An impossible squeeze or competing normals must not push us through
        // the other wall. Keep the last supported position instead.
        None
    }

    pub fn travel(&self,start:Vec3,delta:Vec3,radius:f32)->Vec3{
        let beds=!self.beds.is_empty();
        let mut p=start;
        let steps=(delta.xz().length().ceil() as usize).max(1);
        let v=delta.xz()/steps as f32;
        for _ in 0..steps{
            let next=self.step(p,v,radius,beds).or_else(||{
                // Slide along a floor boundary when only one axis loses support.
                if v.x==0. || v.y==0.{return None}
                let x=Vec2::X*v.x;let z=Vec2::Y*v.y;
                let [a,b]=if v.x.abs()>v.y.abs(){[x,z]}else{[z,x]};
                self.step(p,a,radius,beds).or_else(||self.step(p,b,radius,beds))
            });
            let Some(q)=next else{break};
            if q==p{break}
            p=q;
        }
        p
    }

    pub fn camera(&self,focus:Vec3,eye:Vec3)->Vec3{
        let d=eye-focus;
        let length=d.length();
        if length<SKIN{return eye}
        let dir=d/length;
        let right=dir.any_orthonormal_vector()*0.22;
        let up=dir.cross(right);
        // Protect the near plane at grazing angles too. Never impose a minimum
        // fraction of the boom: a wall can be closer than that to the focus.
        let reach=length+0.6;
        let t=[Vec3::ZERO,right,-right,up,-up].into_iter()
            .map(|offset|self.ray(focus,dir*reach+offset)).fold(1.,f32::min);
        if t>=1.{eye}else{focus+dir*(reach*t-0.6).max(reach*t*0.05)}
    }
}
