//! Both rigs share a root. Move/turn the pair together, never correct one
//! skeleton independently or snap the simulation to the still-moving hips.
use super::*;
use rgsn3::posture::FloorPose;
use rgsn3::world::Person;

pub(super) fn on_seat(code:&str)->bool{matches!(code,"f70"|"q70"|"q80")}

// The three seated SX banks use the same local feet as base clip 6,
// including when AX approaches from the front instead of the side. A30
// #43, despite being offered from the sofa, starts on the floor.
pub(super) fn seated_entry(nav:&Nav,p:&Person,seat:Option<crate::stage::Seat>,code:&str,width:f32)->Result<Mat4>{
    if on_seat(code){
        return Ok(seat.map_or_else(||Mat4::from_rotation_translation(Quat::from_rotation_y(p.yaw),p.pos),|s|s.root))
    }
    leave_seat(nav,p,width,true)
}

// The foot marker may be on the COL panel itself. Move out through the
// front, never through the back or across a low table. Check the whole
// landing before changing banks, including the head in A30's prone exit.
pub(super) fn leave_seat(nav:&Nav,p:&Person,width:f32,lying:bool)->Result<Mat4>{
    let dir=forward(p.yaw);
    let centre=nav.ground(p.pos+dir*2.5);
    let size=width.max(1.);
    let step=std::f32::consts::FRAC_PI_8;
    if (centre.y-p.pos.y).abs()<0.5 && nav.walk_clear(p.pos,centre){
        for distance in [1.,3.,5.,7.,9.,11.,13.,15.]{
            for side in [0,1,-1,2,-2,3,-3,4,-4]{
                let at=nav.ground(centre+forward(p.yaw+step*side as f32)*distance);
                let radius=if lying{5.2*size}else{2.85*size};
                if (at.y-centre.y).abs()>0.45 || (at-p.pos).dot(dir)<radius
                    || !nav.body_clear(at,radius,12.) || !nav.walk_clear(centre,at){continue}
                for turn in [0,1,-1,2,-2,3,-3,4,-4,5,-5,6,-6,7,-7,8]{
                    let angle=p.yaw+step*turn as f32;
                    let heading=forward(angle);
                    // Some add-ons have no seat collider at all. Keep the
                    // entire pose on the aisle side of the marker anyway.
                    let reach=if lying{10.5}else{7.5};
                    if (at+heading*reach*size-p.pos).dot(dir)<0.
                        || !FloorPose::StandingPair.fits(nav,at,angle,size){continue}
                    if lying{
                        if !FloorPose::Pair.fits(nav,at,angle,size){continue}
                        let side=Vec3::Y.cross(heading);
                        // A30 #43 begins with AX's bent leg across +X;
                        // both P31 side poses can reach beyond the hip band.
                        if [at-heading*11.5*size,at+side*6.*size,at-side*6.*size].into_iter().any(|q|
                            (q-p.pos).dot(dir)<1.75*size || !nav.body_clear(q,1.75*size,5.) ||
                            !nav.floors.is_empty() && nav.floor(q).is_none_or(|y|(y-at.y).abs()>0.45)){continue}
                    }
                    return Ok(Mat4::from_rotation_translation(Quat::from_rotation_y(angle),at))
                }
            }
        }
    }
    Err(error("座位前没有足够的连续空地，请换到开阔处再试"))
}

// Q carries AX on the lap, not on the floor. Scale about the common
// contact rather than the feet, including the two F↔Q bridge directions.
pub(super) fn seated_scale(scale:Mat4,code:&str,clip:usize,progress:f32)->Mat4{
    let t=match (code,clip){
        ("f70",25|26)|("q70"|"q80",37)=>progress,
        ("q70"|"q80",29|30|32|34)=>1.-progress,
        ("q70"|"q80",33|35)|("f70",_)=>0.,
        _=>1.,
    };
    let pivot=Vec3::new(0.,8.,-2.)*(t*t*(3.-2.*t));
    Mat4::from_translation(pivot-scale.transform_vector3(pivot))*scale
}

pub(super) fn place(nav:&Nav,root:Mat4,width:f32,lying:bool)->Result<Mat4>{
    let origin=root.w_axis.truncate();
    let angle=yaw(root.z_axis.truncate());
    let size=width.max(1.);
    let fits=|at,heading|{
        (!lying || FloorPose::Pair.fits(nav,at,heading,size)) && FloorPose::StandingPair.fits(nav,at,heading,size)
    };
    if fits(origin,angle){return Ok(root)}
    // Start at the contact itself, then try small lateral adjustments. A
    // blocked landing must not move the actors across a room divider.
    let step=std::f32::consts::FRAC_PI_8;
    for radius in [0.,2.,4.,6.]{
        for turn in [0,1,-1,2,-2,3,-3,4,-4]{
            let heading=angle+step*turn as f32;
            for i in 0..if radius==0.{1}else{8}{
                let at=origin+forward(angle+step*(2*i) as f32)*radius;
                if fits(at,heading) && (radius==0. || nav.walk_clear(origin,at)){
                    return Ok(Mat4::from_rotation_translation(Quat::from_rotation_y(heading),at))
                }
            }
        }
    }
    Err(error("这里靠墙、临近台阶或有家具挡住，请到较开阔的平地再试"))
}

pub(super) fn finish(w:&mut World,nav:&Nav,root:Mat4,exit:LinkedExit){
    let Some(h)=w.hug else{return};
    w.finish_linked(exit);
    if h.reclining && exit==LinkedExit::PlayerStandNpcRest{return}
    let n=&mut w.residents[h.partner].who;
    let (lying,standing)=if w.player.activity==Activity::FloorLie{(&mut w.player,n)}
        else if n.activity==Activity::FloorLie{(n,&mut w.player)}else{return};
    let centre=root.w_axis.truncate();
    let dir=root.z_axis.truncate();
    lying.pos=centre;
    lying.yaw=yaw(dir);
    let side=Vec3::Y.cross(dir);
    let d=standing.pos-centre;
    if d.dot(side).abs()>=5. || !(-11.0..13.5).contains(&d.dot(dir)){return}
    let prefer=if d.dot(side)<0.{-side}else{side};
    for along in [0.,-3.,3.,6.]{
        for across in [prefer,-prefer]{
            let at=centre+across*5.25+dir*along;
            if nav.walk_clear(centre,at) && nav.body_clear(at,2.1,19.){
                standing.pos=nav.ground(at);
                standing.yaw=yaw(centre-at);
                return
            }
        }
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    use rgsn3::nav::Triangle;
    use crate::stage::Seat;
    use rgsn3::{library::BASE,rig::{Motion,Part},scene::Scene,xx::Model};

    #[test]
    fn leaving_seat_does_not_cross_a_table_or_drop_to_a_lower_floor(){
        let mut nav=Nav::default();
        let p=Person::new(String::new(),4,Vec3::Y*8.,0.);
        let [a,b,c,d]=[(-30.,-30.),(30.,-30.),(30.,30.),(-30.,30.)].map(|(x,z)|Vec3::new(x,8.,z));
        nav.floors.extend([Triangle([a,b,c]),Triangle([a,c,d])]);
        let landing=leave_seat(&nav,&p,1.,true).unwrap();
        assert_eq!(landing.w_axis.y,8.);
        assert!(landing.transform_point3(-Vec3::Z*12.5).z>0.);
        for z in [0.,8.]{
            let a=Vec3::new(-30.,8.,z);
            let b=Vec3::new(30.,8.,z);
            let up=Vec3::Y*5.;
            nav.walls.extend([Triangle([a,b,b+up]),Triangle([a,b+up,a+up])]);
        }
        assert!(leave_seat(&nav,&p,1.,true).is_err());
        nav.walls.clear();
        assert!(leave_seat(&nav,&Person::new(String::new(),4,Vec3::Y*14.,0.),1.,true).is_err());
    }

    #[test]
    #[ignore="requires the local JS3 installation"]
    fn sofa_bridges_keep_the_authored_facing_and_support() -> Result<()>{
        let path=std::env::var("RGSN3_ROOT").unwrap_or_else(|_|rgsn3::DEFAULT_ROOT.into());
        let lib=Library::open(std::path::Path::new(&path))?;
        let sources=links::table(&lib)?;
        let mut seats=Vec::new();
        for room in [4,6,7]{
            let map=lib.location(room)?;
            let nav=Nav::load(&lib,map)?;
            let room_model=lib.model(&map.pack,&map.mesh)?;
            for marker in &nav.anchors{
                let (width,height)=match marker.name.as_str(){
                    "mj02_n_isu05_s"=>(0.87,0.89),
                    "mj02_n_isu07_s"|"mh01_n_isu03_s"=>(1.15,1.12),
                    "mh01_n_isu02_s"|"mh05_n_isu04_s"=>(1.,1.),
                    _=>continue,
                };
                assert!(rgsn3::duet::companion_seat(&nav,marker).is_some());
                let mut p=Person::new(String::new(),room,marker.pos,marker.yaw);
                p.use_anchor(marker,Activity::Sit);
                let hit=|o:Vec3,d:Vec3|{
                    let mut nearest=None;
                    for f in &room_model.frames{
                        for m in &f.meshes{
                            if m.flags[0]&12!=0{continue}
                            for face in m.indices.chunks_exact(3){
                                let tri=Triangle([face[0],face[1],face[2]].map(|i|f.world.transform_point3(m.vertices[i as usize].pos)));
                                if let Some(t)=tri.hit(o,d*12.){
                                    nearest=Some(nearest.unwrap_or(12f32).min(12.*t));
                                }
                            }
                        }
                    }
                    nearest
                };
                let seat=Seat::measure(p.pos,p.yaw,hit).expect("rendered cushion");
                let back=hit(p.pos+Vec3::Y*7.,-forward(p.yaw)).unwrap_or(f32::INFINITY);
                assert!((4.55..5.15).contains(&(seat.rim.y-p.pos.y)));
                let floor=if room==6{
                    let m=seated_entry(&nav,&p,Some(seat),"a30",width)?;
                    let at=m.w_axis.truncate();
                    assert!(nav.walk_clear(p.pos,at) && (at-p.pos).dot(forward(p.yaw))>3.);
                    assert!(FloorPose::Pair.fits(&nav,at,yaw(m.z_axis.truncate()),width));
                    Some(m)
                }else{None};
                seats.push((p,seat,back,Mat4::from_scale(Vec3::new(width,height,width)),floor));
            }
        }
        assert_eq!(seats.len(),5);
        let ax=Model::parse(&lib.bytes(BASE,"a15_01.xx")?)?;
        let sx=Model::parse(&lib.bytes(BASE,"s15_01.xx")?)?;
        for (code,clips) in [
            ("f70",&[29,4,7,9,14,1,25,26,28][..]),
            ("q70",&[36,37,1,7,10,13,14,15,20,25,28,29,30]),
            ("q80",&[36,37,1,7,10,13,14,15,20,25,28,29,30]),
            ("a30",&[43,5,11,32,38,39]),
        ]{
            let banks=sources[code].load(&lib)?;
            for (model,bank,part) in [(&ax,banks.ax.as_deref().unwrap(),Part::Body),(&sx,banks.sx.as_deref().unwrap(),Part::Player)]{
                let mut scene=Scene::default();
                scene.add(model,part,Some(bank))?;
                let player=part==Part::Player;
                for (p,seat,back,scale,floor) in &seats{
                    let root=if on_seat(code){
                        seated_entry(&Nav::default(),p,Some(*seat),code,scale.x_axis.x)?
                    }else if let Some(m)=floor{*m}else{continue};
                    let dir=forward(p.yaw);
                    let side=Vec3::Y.cross(dir);
                    for &clip in clips{
                        let c=&bank.clips[clip];
                        for t in [0.,0.5,1.]{
                            let mut motion=Motion::new(clip);
                            motion.time_override=Some(c.start+(c.end-c.start)*t);
                            let world=if player{root}else if on_seat(code){root*seated_scale(*scale,code,clip,t)}else{root* *scale};
                            scene.rig.update(Some(bank),motion,world);
                            if on_seat(code){scene.rig.support_seat(seat.rim,dir,player);}
                            if player && on_seat(code){
                                let get=|name|scene.rig.joint_position(name).unwrap();
                                let hip=get("s01_j_hip_01");
                                let knees=centre(get("s01_j_legl_01"),get("s01_j_legr_01"));
                                assert!((knees-hip).dot(dir)>2.5 && (hip-seat.rim).dot(dir)< -1.,
                                    "{code} #{clip} {t} facing away from the aisle");
                            }
                            let mut low=f32::INFINITY;
                            for v in scene.batches.iter().filter(|b|matches!(b.part,Part::PlayerBody|Part::Body)).flat_map(|b|&b.vertices){
                                let point=Vec3::from_array(v.position);
                                let at:Vec3=v.indices.into_iter().zip(v.weights).filter(|(_,w)|*w>0.)
                                    .map(|(i,w)|scene.rig.matrices[i as usize].transform_point3(point)*w).sum();
                                let d=at-p.pos;
                                if d.y<10. && d.dot(side).abs()<4.5{
                                    assert!(d.dot(dir)> -back-0.2,"{} {code} #{clip} {t} backrest {at:?}",p.area);
                                }
                                if (at-seat.rim).dot(dir)< -0.55 && (!player || d.dot(side).abs()<1.2){
                                    low=low.min(at.y-seat.rim.y);
                                }
                            }
                            assert!(low> -0.4 && (!player || !on_seat(code) || low<0.65),
                                "{} {code} #{clip} {part:?} t={t} cushion gap {low}",p.area);
                        }
                    }
                }
            }
        }
        Ok(())
    }
    #[test]
    fn lying_turns_clear_of_a_headboard_and_requires_support(){
        let mut nav=Nav::default();
        let a=Vec3::new(-24.,0.,-7.);let b=Vec3::new(24.,0.,-7.);
        let up=Vec3::Y*22.;
        nav.walls.extend([Triangle([a,b,b+up]),Triangle([a,b+up,a+up])]);
        let adjusted=place(&nav,Mat4::IDENTITY,1.,true).unwrap();
        let head=adjusted.transform_point3(-Vec3::Z*8.9);
        assert!(head.z> -7. && adjusted!=Mat4::IDENTITY);
        let [a,b,c,d]=[(-5.,-5.),(5.,-5.),(5.,5.),(-5.,5.)].map(|(x,z)|Vec3::new(x,0.,z));
        nav.floors.extend([Triangle([a,b,c]),Triangle([a,c,d])]);
        assert!(place(&nav,Mat4::IDENTITY,1.,true).is_err());
    }
}
