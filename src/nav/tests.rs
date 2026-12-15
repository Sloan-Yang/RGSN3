use super::*;

fn wall(nav:&mut Nav,a:Vec3,b:Vec3,height:f32){
    let up=Vec3::Y*height;
    nav.walls.extend([Triangle([a,b,a+up]),Triangle([b,b+up,a+up])]);
}

fn floor(nav:&mut Nav,x0:f32,x1:f32,y:f32){
    let [a,b,c,d]=[(x0,-20.),(x0,20.),(x1,20.),(x1,-20.)].map(|(x,z)|Vec3::new(x,y,z));
    nav.floors.extend([Triangle([a,b,c]),Triangle([a,c,d])]);
}

#[test]
fn sight_is_not_body_clearance(){
    let mut nav=Nav::default();
    wall(&mut nav,Vec3::new(4.,1.2,-6.),Vec3::new(4.,1.2,6.),0.5);
    wall(&mut nav,Vec3::new(-4.,14.2,-6.),Vec3::new(-4.,14.2,6.),0.5);
    for side in [Vec3::X,-Vec3::X]{
        assert!(nav.clear(Vec3::ZERO,side*8.));
        assert!(!nav.walk_clear(Vec3::ZERO,side*8.));
        let p=nav.travel(Vec3::ZERO,side*8.,1.5);
        assert!((p.dot(side)-2.5).abs()<0.01);
    }
    let feet=Vec3::new(-4.,10.,0.);
    assert!(nav.body_clear(feet,1.,4.));
    assert!(!nav.body_clear(feet,1.,5.));
    assert!(nav.body_clear(feet+Vec3::Y*5.,1.,19.));
}

#[test]
fn movement_keeps_its_side_and_slides_into_corners(){
    let mut nav=Nav::default();
    wall(&mut nav,Vec3::new(4.,0.,-12.),Vec3::new(4.,0.,12.),20.);
    let tiny=nav.travel(Vec3::X*3.7,Vec3::X*2.,0.05);
    assert!((3.94..=3.95).contains(&tiny.x));
    for d in [Vec3::ZERO,Vec3::X*8.]{
        let recovered=nav.travel(Vec3::X*3.8,d,1.5);
        assert!((2.49..=2.5).contains(&recovered.x));
    }
    wall(&mut nav,Vec3::new(-10.,0.,6.),Vec3::new(10.,0.,6.),20.);
    for _ in 0..2{
        let p=nav.travel(Vec3::ZERO,Vec3::new(10.,0.,7.),1.25);
        assert!((p-Vec3::new(2.75,0.,4.75)).length()<0.02,"corner: {p:?}");
        nav.walls.reverse();
    }
}

#[test]
fn an_overlap_correction_cannot_escape_through_a_second_wall(){
    let mut nav=Nav::default();
    for x in [0.,0.8]{
        wall(&mut nav,Vec3::new(x,0.,-4.),Vec3::new(x,0.,4.),20.);
    }
    let p=Vec3::X*0.1;
    let q=nav.travel(p,Vec3::ZERO,1.);
    assert!(q.x>0. && q.x<0.8,"pushed out through a wall: {q:?}");
}

#[test]
fn steps_require_support_and_headroom(){
    let mut nav=Nav::default();
    floor(&mut nav,-10.,2.,0.);
    floor(&mut nav,2.,6.,2.);
    floor(&mut nav,6.,15.,7.);
    wall(&mut nav,Vec3::new(2.,0.,-12.),Vec3::new(2.,0.,12.),2.);
    let p=nav.travel(Vec3::ZERO,Vec3::X*9.,1.);
    assert_eq!(p.y,2.);
    assert!((4.99..=5.).contains(&p.x),"raised ledge: {p:?}");
    assert!(nav.walk_clear(Vec3::ZERO,Vec3::new(4.,2.,0.)));
    let down=nav.travel(p,-Vec3::X*4.,1.);
    assert!(down.x<1.1 && down.y==0.);
    wall(&mut nav,Vec3::new(3.,20.,-6.),Vec3::new(3.,20.,6.),2.);
    let blocked=nav.travel(Vec3::ZERO,Vec3::X*6.,1.);
    assert!(blocked.y==0. && blocked.x<=2.);
}

fn raised_bed()->Nav{
    let mut nav=Nav::default();
    // The room continues under the platform; don't select that lower floor
    // at the seam just because it is nearer to the old foot height.
    floor(&mut nav,-20.,32.,0.);
    floor(&mut nav,2.,14.,5.);
    nav.anchors.push(Anchor{name:"room_n_sleep".into(),kind:Kind::Bed,pos:Vec3::new(8.,5.,0.),
        yaw:0.,other:Vec3::ZERO,arrival_yaw:0.,flags:0});
    nav.beds.push((0,Vec3::new(2.,4.,-20.),Vec3::new(14.,7.,20.)));
    nav
}

#[test]
fn walkers_and_routes_cross_mattress_edges_at_any_stride(){
    let nav=raised_bed();
    let start=-Vec3::X*2.;
    let mut p=start;
    for sign in [1.,-1.]{
        for _ in 0..500{
            p=nav.travel(p,Vec3::X*(0.02*sign),2.05);
            if p.x>2.05{assert_eq!(p.y,5.);}
            if p.x<1.95{assert_eq!(p.y,0.);}
        }
        let target=if sign>0.{Vec3::new(8.,5.,0.)}else{start};
        assert!(p.distance(target)<0.01,"slow step: {p:?}");
    }
    let across=Vec3::new(20.,0.,7.);
    let other=nav.travel(start,across,2.05);
    assert!(other.distance(start+across)<0.01);
    assert!(nav.travel(other,-across,2.05).distance(start)<0.01);
    let top=nav.anchors[0].pos;
    assert!(nav.travel(start,across,WALK_RADIUS).distance(other)<0.01);
    for (from,to) in [(start,top),(top,start),(start,other)]{
        assert!(nav.walk_clear(from,to));
        assert!(nav.travel(from,to-from,WALK_RADIUS).distance(to)<0.01);
    }
    assert!(!nav.walk_clear(start,top.with_y(0.)));
    let focus=Vec3::new(8.,15.,0.);
    assert!(nav.camera(focus,focus-Vec3::Y*20.).y>5.);
}

#[test]
fn player_bed_step_keeps_headboard_clearance_and_unrelated_floors_solid(){
    let mut nav=raised_bed();
    let start=-Vec3::X*2.;
    let across=Vec3::X*24.;
    wall(&mut nav,Vec3::new(10.,0.,-20.),Vec3::new(10.,0.,20.),10.);
    assert!(!nav.walk_clear(start,start+across));
    let stopped=nav.travel(start,across,2.);
    assert_eq!(stopped.y,5.);
    assert!((stopped.x-8.).abs()<0.01,"headboard: {stopped:?}");
    nav.walls.clear();
    wall(&mut nav,Vec3::new(2.,21.,-20.),Vec3::new(2.,21.,20.),2.);
    assert!(!nav.walk_clear(start,nav.anchors[0].pos));
    let low=nav.travel(start,across,2.);
    assert!(low.y==0. && low.x<2.,"overhang: {low:?}");
    nav.walls.clear();
    floor(&mut nav,19.,30.,5.);
    let table=nav.travel(start,across,2.);
    assert!(table.y==0. && (table.x-17.).abs()<0.01,"table: {table:?}");

    // A floor covering the whole room at the anchor height isn't a mattress.
    nav.floors.truncate(2);
    floor(&mut nav,2.,32.,5.);
    assert!(nav.travel(start,across,2.).x<=0.);
    let mut nav=raised_bed();
    nav.beds[0].1.x=-100.;
    assert!(nav.travel(start,across,2.).x<=0.);
}

#[test]
fn camera_does_not_cross_a_close_panel_or_floor(){
    let mut nav=Nav::default();
    wall(&mut nav,Vec3::new(0.4,0.,-5.),Vec3::new(0.4,0.,5.),22.);
    floor(&mut nav,-8.,8.,0.);
    let focus=Vec3::Y*10.;
    let eye=nav.camera(focus,focus+Vec3::X*80.);
    assert!(eye.x>0. && eye.x<0.4);
    assert!(nav.camera(focus,Vec3::Y* -20.).y>0.);
}

#[test]
#[ignore="requires the local JS3 installation"]
fn missing_bed_collision_uses_the_rotated_mesh_not_a_sleep_rectangle()->Result<()>{
    let root=std::env::var("RGSN3_ROOT").unwrap_or_else(|_|crate::DEFAULT_ROOT.into());
    let lib=Library::open(std::path::Path::new(&root))?;
    let room=Nav::load(&lib,lib.location(27)?)?;
    let aisle=room.ground(Vec3::new(20.,0.,-9.));
    let delta=-Vec3::Z*26.;
    let top=room.travel(aisle,delta,2.05);
    assert!(room.on_mattress(top) && top.y>4.6 && top.z< -34.9,"missing top: {top:?}");
    assert!(room.travel(top,-delta,2.05).distance(aisle)<0.02);
    // A bounding rectangle around the tilted mattress would lift both
    // unoccupied corners; the actual top intersects neither of them.
    for pos in [Vec3::new(4.,5.,-51.),Vec3::new(33.,5.,-20.)]{
        assert!(room.ground(pos).y<1.);
    }
    let park=Nav::load(&lib,lib.location(18)?)?;
    let bench=park.anchors[park.beds[0].0].pos;
    assert!(bench.y-park.ground(bench).y>4.);
    Ok(())
}

#[test]
#[ignore="requires the local JS3 installation"]
fn installed_panels_stairs_and_overhangs()->Result<()>{
    let root=std::env::var("RGSN3_ROOT").unwrap_or_else(|_|crate::DEFAULT_ROOT.into());
    let lib=Library::open(std::path::Path::new(&root))?;
    let load=|id|->Result<Nav>{Nav::load(&lib,lib.location(id)?)};
    // Map 8 has a 2.87-high table edge at z=0. A waist ray passes over it.
    let room=load(8)?;
    let start=room.ground(Vec3::Z*6.);
    let end=room.ground(-Vec3::Z*6.);
    assert!(room.clear(start,end) && !room.walk_clear(start,end));
    let stopped=room.travel(start,end-start,WALK_RADIUS);
    assert!((stopped.z-WALK_RADIUS).abs()<0.02,"table: {stopped:?}");

    // Near the low end of the authored COL triangle the visible panel must
    // still occlude a camera above its diagonal, all the way to x=10.65.
    let lounge=load(4)?;
    let focus=Vec3::new(16.,5.5,65.);
    let camera=lounge.camera(focus,focus-Vec3::Z*10.);
    assert!((60.19..61.).contains(&camera.z),"panel: {camera:?}");

    // The first stair into the west ramp rises by 2.25 before the slope.
    let hall=load(1)?;
    let foot=hall.ground(Vec3::new(-18.,2.,-25.));
    let landing=hall.travel(foot,-Vec3::X*72.,WALK_RADIUS);
    assert!(landing.x< -89. && (landing.y-35.63).abs()<0.1,"ramp: {landing:?}");

    let bedroom=load(5)?;
    let &(index,lo,hi)=bedroom.beds.first().unwrap();
    let bed=&bedroom.anchors[index];
    let aisle=Vec3::new(1.,0.,10.);
    assert_eq!(bed.kind,Kind::Bed);
    assert!(lo.cmple(bed.pos).all() && hi.cmpge(bed.pos).all());
    assert!(bedroom.clear(aisle,bed.pos));
    let top=bedroom.travel(aisle,Vec3::Z*10.,WALK_RADIUS);
    assert!(bedroom.on_mattress(top) && (top.z-20.).abs()<0.05,"mattress: {top:?}");
    assert!(bedroom.walk_clear(aisle,top));
    assert!(bedroom.travel(top,-Vec3::Z*10.,WALK_RADIUS).distance(aisle)<0.05);

    // Map 31 reuses unrelated COL. The actual whiteboard starts at y=7.74.
    let addon=load(31)?;
    let under=Vec3::new(32.,0.,-50.);
    assert!(addon.body_clear(under,1.5,7.));
    assert!(!addon.body_clear(under,1.5,STANDING_HEIGHT));
    let p=addon.spawn(0);
    assert!(p.x<20. && addon.floor(p)==Some(p.y));
    assert!(addon.body_clear(p,2.4,STANDING_HEIGHT));
    Ok(())
}
