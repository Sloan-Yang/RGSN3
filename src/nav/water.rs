//! Water is a rendered XX surface over a separate, walkable COL/XX bottom.
//! Neither a low world Y nor a COL surface number alone identifies it.
use super::{Kind,Nav,Triangle,STANDING_HEIGHT,WALK_RADIUS};
use crate::xx::Model;
use glam::{Vec2,Vec3,Vec3Swizzles};

// The shallow lane in the main pool is 10.58 deep. The wading shelves,
// park fountain and stream are shallower than ten, even at their low points.
const SWIM_DEPTH:f32=10.;

// Only request a model on maps with a usable basin. Match the actual upper
// sheet, not foam, reflected sky, underside, falling water or a distant sea.
pub(super) fn frames(id:u32)->&'static [&'static str]{
    match id{
        15=>&["mz00_o_mkawa"],
        16|30=>&["mb00_o_kaimenbase"],
        37=>&["mg06_o_pool_water"],
        42=>&["m05_02_p_water_01"],
        47=>&["ms00_o_cen_park_water"],
        59=>&["n_p_lake01u","n_p_lake02u"],
        65=>&["mi00_o_water_bump"],
        71=>&["mh00_o_water_up"],
        75=>&["md00_o_mizu_iro"],
        76=>&["g_p_suimen1"],
        _=>&[],
    }
}

// These maps reuse an unrelated park COL. Extend floor recovery only on the
// actual basin meshes. On the waterfall map the ocean backdrop runs beneath
// the entire pool; the tiled bottom is at -23.79, above that second sheet.
pub(super) fn floor_limit(frame:&str)->f32{
    if frame.eq_ignore_ascii_case("m05_02_p_field_03"){-24.}
    else if frame.eq_ignore_ascii_case("mi00_o_ground"){-12.}
    else if ["mi00_o_underwater_g","mh00_o_ground_jimen","mh00_o_butai","md00_o_yuka"]
        .iter().any(|name|frame.eq_ignore_ascii_case(name)){f32::NEG_INFINITY}
    else{-8.}
}

#[derive(Default)]
pub(super) struct Water{
    faces:Vec<Triangle>,
    // Maximum deck height above the local sheet. Natural shores must use
    // ordinary slope/step rules, even on the very deep side of the beach.
    lip:Option<f32>,
}

impl Water{
    pub(super) fn load(model:&Model,names:&[&str])->Self{
        let mut water=Self::default();
        for f in &model.frames{
            let Some(&name)=names.iter().find(|n|f.name.eq_ignore_ascii_case(n)) else{continue};
            water.lip=match name{
                "mg06_o_pool_water"|"m05_02_p_water_01"|"ms00_o_cen_park_water"|"g_p_suimen1"=>Some(4.),
                "mh00_o_water_up"=>Some(9.), // raised stone garden walkway
                _=>None,
            };
            for mesh in &f.meshes{
                for face in mesh.indices.chunks_exact(3){
                    let [a,b,c]=[face[0],face[1],face[2]].map(|i|f.world.transform_point3(mesh.vertices[i as usize].pos));
                    let n=(b-a).cross(c-a);
                    if n.y*n.y>0.5*n.length_squared(){water.faces.push(Triangle([a,b,c]));}
                }
            }
        }
        water
    }

    fn height(&self,at:Vec2)->Option<f32>{
        self.faces.iter().find_map(|t|t.height(at))
    }
}

impl Nav{
    /// `feet` stays on the physical bottom. Return the world-space waterline
    /// independently of the actor's motion, scale or render-root offset.
    pub fn swim_surface(&self,feet:Vec3)->Option<f32>{
        let surface=self.water.height(feet.xz())?;
        if surface-feet.y<SWIM_DEPTH || !self.floor(feet).is_some_and(|y|(feet.y-y).abs()<0.1)
            || self.under_cover(feet,surface) || !self.body_clear(feet,WALK_RADIUS,STANDING_HEIGHT)
            || self.anchors.iter().any(|a|matches!(a.kind,Kind::Bath|Kind::Chair) && a.pos.distance_squared(feet)<1.){
            return None
        }
        Some(surface)
    }

    // A bridge may be above the cylinder standing on the bottom, but below
    // the head of a surface swimmer. Do not let the lower route sneak under it.
    fn under_cover(&self,feet:Vec3,surface:f32)->bool{
        self.floors.iter().any(|t|t.height(feet.xz()).is_some_and(|y|
            y>feet.y+3. && (y-surface).abs()<STANDING_HEIGHT && !self.pool_rim(feet,t)))
    }

    pub(super) fn covered_water(&self,feet:Vec3)->bool{
        self.water.height(feet.xz()).is_some_and(|surface|
            surface-feet.y>=SWIM_DEPTH && self.under_cover(feet,surface))
    }

    fn pool_edge(&self,lower:Vec3,upper:f32)->bool{
        let Some(lip)=self.water.lip else{return false};
        upper-lower.y<=24. && self.water.height(lower.xz()).is_some_and(|surface|
            surface-lower.y>=0.5 && upper<=surface+lip)
    }

    pub(super) fn pool_step(&self,from:Vec3,to:Vec3)->bool{
        if from.y<to.y{self.pool_edge(from,to.y)}else{self.pool_edge(to,from.y)}
    }

    // A disk touches the pool lip before its centre crosses the seam. Only
    // waive the upper tread, never a wall or a floating platform (the pool
    // bottom continues underneath the raft in map 76).
    pub(super) fn pool_rim(&self,feet:Vec3,t:&Triangle)->bool{
        let [a,b,c]=t.0;
        let top=a.y.max(b.y).max(c.y);
        if !self.pool_edge(feet,top){return false}
        let center=(a+b+c)/3.;
        !self.floors.iter().any(|f|f.height(center.xz()).is_some_and(|y|y<center.y-3.))
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    use crate::{library::Library,Result};

    fn strip(lo:f32,hi:f32,y:f32)->[Triangle;2]{
        let [a,b,c,d]=[(lo,-20.),(hi,-20.),(hi,20.),(lo,20.)].map(|(x,z)|Vec3::new(x,y,z));
        [Triangle([a,b,c]),Triangle([a,c,d])]
    }

    #[test]
    fn water_requires_a_bottom_depth_and_open_surface(){
        let mut nav=Nav::default();
        nav.water.faces.push(Triangle([Vec3::new(-20.,2.,-20.),Vec3::new(20.,4.,-20.),Vec3::new(-20.,2.,20.)]));
        nav.floors.extend(strip(-20.,20.,-12.));
        let wet=Vec3::new(-10.,-12.,0.);
        assert_eq!(nav.swim_surface(wet),Some(2.5));
        assert_eq!(nav.swim_surface(Vec3::new(10.,-12.,0.)),None); // outside the triangle
        assert_eq!(nav.swim_surface(wet-Vec3::Y*2.),None); // no such floor
        nav.floors.extend(strip(-14.,-6.,9.));
        assert_eq!(nav.swim_surface(wet),None); // bridge above the walking cylinder
        assert_eq!(nav.swim_surface(wet+Vec3::Y*21.),None);
        nav.floors.truncate(2);
        nav.floors.extend(strip(-14.,-6.,-3.));
        assert_eq!(nav.swim_surface(wet+Vec3::Y*9.),None); // shallow shelf
    }

    #[test]
    fn pool_rims_do_not_unlock_beach_cliffs_rafts_or_walls(){
        let mut nav=Nav::default();
        nav.water.faces.extend(strip(0.,30.,-2.));
        nav.floors.extend(strip(-20.,0.,0.));
        nav.floors.extend(strip(0.,30.,-15.));
        let start=-Vec3::X*8.;
        let across=Vec3::X*16.;
        // A natural shore requires a walkable slope in both directions.
        assert!(nav.travel(start,across,2.).x<=0.01);
        let deep=Vec3::new(8.,-15.,0.);
        assert!(nav.travel(deep,-across,2.).x>=1.99);
        nav.water.lip=Some(4.);
        let mut p=start;
        for _ in 0..256{p=nav.travel(p,Vec3::X/16.,2.);}
        assert!(p.distance(deep)<0.01);
        assert_eq!(nav.swim_surface(p),Some(-2.));
        assert!(nav.travel(p,-across,2.).distance(start)<0.01);
        nav.floors.extend(strip(14.,22.,0.));
        assert!(nav.travel(p,across,2.).x<=12.01);
        assert_eq!(nav.swim_surface(Vec3::new(18.,-15.,0.)),None);
        nav.walls.push(Triangle([Vec3::new(0.,-16.,-20.),Vec3::new(0.,-16.,20.),Vec3::new(0.,28.,0.)]));
        assert!(nav.travel(start,across,2.).x<=-1.99);
        assert!(nav.travel(deep,-across,2.).x>=1.99);
    }

    #[test]
    #[ignore="requires the local JS3 installation"]
    fn installed_swim_routes_and_dry_fixtures()->Result<()>{
        let root=std::env::var("RGSN3_ROOT").unwrap_or_else(|_|crate::DEFAULT_ROOT.into());
        let lib=Library::open(std::path::Path::new(&root))?;
        let load=|id|->Result<Nav>{Nav::load(&lib,lib.location(id)?)};
        for (id,x,z,dx,dz,surface) in [
            (15,232.,165.,0.,-60.,-11.43),
            (16,130.,0.,-230.,0.,3.97),
            (30,130.,0.,-230.,0.,3.97),
            (37,-390.,-245.,0.,-72.,2.86),
            (42,-110.,0.,60.,0.,-2.95),
            (47,-140.,10.,140.,0.,-3.17),
            (59,350.,-500.,-270.,0.,-38.26),
            (71,0.,-50.,0.,-70.,-8.67),
            (75,20.,-80.,0.,-150.,-3.23),
            (76,-80.,15.,80.,0.,-2.87),
        ]{
            let nav=load(id)?;
            let start=nav.ground(Vec3::new(x,0.,z));
            let delta=Vec3::new(dx,0.,dz);
            assert_eq!(nav.swim_surface(start),None,"{id}: dry approach");
            let wet=nav.travel(start,delta,2.05);
            assert!(wet.xz().distance((start+delta).xz())<0.02,"{id}: entry stopped at {wet:?}");
            assert!(nav.swim_surface(wet).is_some_and(|y|(y-surface).abs()<0.1),"{id}: {wet:?}");
            assert_eq!(nav.floor(wet),Some(wet.y));
            let back=nav.travel(wet,-delta,2.05);
            assert!(back.distance(start)<0.02,"{id}: exit stopped at {back:?}");
            assert_eq!(nav.swim_surface(back),None);
            if id==15{
                let bridge=Vec3::new(51.,0.,65.);
                for p in [bridge,bridge-Vec3::Y*27.]{assert_eq!(nav.swim_surface(nav.ground(p)),None);}
            }
            if id==16{assert_eq!(nav.swim_surface(nav.ground(Vec3::ZERO)),None);}
            if id==76{
                let lane=nav.travel(wet,Vec3::Z*45.,2.05);
                assert!(lane.y< -18. && nav.swim_surface(lane).is_some());
                let marker=|name:&str|nav.anchors.iter().find(|a|a.name.ends_with(name)).unwrap().pos;
                assert!(nav.swim_surface(marker("free02")).is_some());
                assert_eq!(nav.swim_surface(marker("free09")),None);
                assert_eq!(nav.swim_surface(marker("isu03")),None);
                assert_eq!(nav.swim_surface(nav.ground(Vec3::new(70.,0.,0.))),None);
            }
        }
        let bath=load(57)?;
        assert_eq!(bath.swim_surface(bath.ground(Vec3::new(0.,0.,30.))),None);
        Ok(())
    }
}
