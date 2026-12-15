//! Exercise the actual skinned AX/SX poses and measure contact in model units.
//! Three clothed test actors, no user saves, no editing of the source library.
use crate::stage::{Stage, View};
use glam::Vec3;
use rgsn3::{
    error, Result, gpu::{Camera, PlayerView, Renderer}, library::Library,
    world::{Activity, Atlas, Embrace, Input, Interact, Rules, World},
};
use serde_json::{Value, json};
use std::{fs, path::Path};

struct Check<'a> {
    lib: &'a Library,
    atlas: Atlas,
    r: Rules,
    stage: Stage,
    samples: Vec<Value>,
    failed: usize,
}

impl Check<'_> {
    fn sample(&mut self, w: &mut World, dt: f32, clip: usize, shot: Option<&str>) -> Result<()> {
        let input = match clip {
            124 | 126 => Input { direction: Vec3::Z, walk: true, sprint: false },
            125 | 127 => Input { direction: Vec3::Z, walk: false, sprint: false },
            _ => Input::default(),
        };
        let steps = (dt * 60.).ceil().max(1.) as u32;
        for _ in 0..steps { w.tick(&self.atlas, &self.r, input, dt / steps as f32); }
        let hand = (120..=129).contains(&clip);
        let n = &w.residents[0];
        let seated = matches!(clip,166..=192);
        let resting = w.hug.is_some_and(|h|h.kind.resting() || h.kind.bed_pair());
        let front = rgsn3::nav::forward(w.player.yaw);
        let focus = if resting { (n.who.pos + w.player.pos)*0.5 + Vec3::Y*1.5 - front*2. }
            else if seated { (n.who.pos + w.player.pos)*0.5 + Vec3::Y*8. - front*3.5 }
            else if hand { (n.who.pos + w.player.pos) * 0.5 + Vec3::Y * 10. }
            else { w.player.pos + Vec3::new(0., 10., 1.75) };
        let cam = Camera {
            eye: focus + if resting { Vec3::Y*21. - Vec3::Y.cross(front)*13. }
            else if seated { front*22. + Vec3::Y*3. } else if hand {
                Vec3::new(if w.hand_link.other_leads { 19. } else { -19. }, 4., 30.)
            } else { Vec3::new(28., 1.8, -3.) },
            focus, fov: 46., hour: 11., inside: false,
        };
        self.stage.draw(self.lib, View {
            world: w, nav:&self.atlas.maps[&w.player.area], camera: &cam, preview: None, player: PlayerView::Full, environment: resting, dt,
        })?;
        let (p, a) = self.stage.pair_objects(0).ok_or_else(|| error("缺少双人模型"))?;
        let (m1, m2) = if hand {
            (p.rig.hand_marker(true), a.rig.hand_marker(false))
        } else { (p.rig.face_marker(true), a.rig.face_marker(false)) };
        let (player_marker, other_marker) = m1.zip(m2).ok_or_else(|| error("缺少接触关节"))?;
        let delta = player_marker - other_marker;
        let phase = |o: &rgsn3::gpu::Object| {
            let c = o.bank.as_ref()?.clips.get(o.motion.clip)?;
            Some((o.motion.time_override.unwrap_or_else(|| c.frame(o.motion.seconds)) - c.start)
                / (c.end - c.start))
        };
        let sync = phase(p).zip(phase(a)).is_some_and(|(s, t)| (s - t).abs() < 0.001);
        let contact = matches!(clip, 104 | 114 | 152 | 160 | 169 | 178 | 187 | 122..=127);
        let pass = p.motion.clip == clip && a.motion.clip == clip && sync && delta.is_finite()
            && (!contact || delta.length() < 0.20)
            && p.rig.matrices.iter().chain(&a.rig.matrices).all(|m| m.is_finite());
        if !pass {
            self.failed += 1;
            println!("FAIL {clip} vs {}/{} at height {:.2}, gap {:.4}, sync {sync}",
                p.motion.clip, a.motion.clip, n.look.height, delta.length());
        }
        self.samples.push(json!({"clip":clip,"ax":a.motion.clip,"sx":p.motion.clip,"height":n.look.height,
            "width":n.look.width,"contact":contact,"marker_distance":delta.length(),"sync":sync,"pass":pass}));
        if let Some(name) = shot {
            let photo = self.stage.gpu.snapshot()?;
            photo.save(format!("captures/pairs/{name}-{:.0}.png", n.look.height * 100.))?;
        }
        Ok(())
    }
}

pub fn run(lib: &Library) -> Result<()> {
    let mut atlas = Atlas::load(lib)?;
    let mut original = World::new(lib, &atlas)?;
    let p = &mut original.player;
    p.pos = Vec3::ZERO;
    p.yaw = 0.;
    // Empty walkable test lane for repeatable movement, independent of room layout.
    let nav = atlas.maps.get_mut(&p.area).unwrap();
    nav.floors.clear();
    nav.walls.clear();
    let n = original.residents.first_mut().ok_or_else(|| error("没有可测试的角色"))?;
    n.who.pos = Vec3::Z * 5.;
    n.who.yaw = std::f32::consts::PI;
    n.who.activity = Activity::Idle;
    n.delay = 60.;
    fs::create_dir_all("captures/pairs")?;
    let mut check = Check {
        lib, atlas, r: Rules::default(), stage: Stage::new(lib, Renderer::offscreen([576, 576])?)?,
        samples: vec![], failed: 0,
    };
    for (height, width) in [(0.89, 0.87), (1., 1.), (1.12, 1.15)] {
        original.residents[0].look.height = height;
        original.residents[0].look.width = width;
        for (kind, ids, title) in [
            (Embrace::Front, [101,102,103,104,105,106,107], "front"),
            (Embrace::Invited,[156,150,151,152,153,154,155], "invited"),
            (Embrace::Offered,[193,150,151,152,153,154,155], "accepted"),
            (Embrace::Seated,[166,167,168,169,170,173,174], "seated"),
        ] {
            let mut w = original.clone();
            if kind == Embrace::Seated {
                w.interact(Interact::Relax,&check.atlas,&check.r)?;
                if w.seated_partner(&check.atlas) != Some(0) { return Err(error("未找到相邻双人座位")); }
            }
            w.start_embrace(0,kind,&check.atlas,&check.r)?;
            check.sample(&mut w,0.15,ids[0],None)?;
            check.sample(&mut w,0.95,ids[1],Some(title))?;
            w.hug.as_mut().unwrap().advance();
            check.sample(&mut w,0.32,ids[2],None)?;
            check.sample(&mut w,0.74,ids[3],Some(&format!("{title}-kiss")))?;
            for _ in 0..6 { check.sample(&mut w,0.18,ids[3],None)?; }
            let mut exit = w.clone();
            exit.hug.as_mut().unwrap().release();
            check.sample(&mut exit,0.3,ids[6],None)?;
            w.hug.as_mut().unwrap().advance();
            check.sample(&mut w,0.35,ids[4],None)?;
            check.sample(&mut w,0.74,ids[1],None)?;
            w.hug.as_mut().unwrap().release();
            check.sample(&mut w,0.3,ids[5],None)?;
        }
        let mut w = original.clone();
        w.start_embrace(0,Embrace::Behind,&check.atlas,&check.r)?;
        check.sample(&mut w,0.18,108,None)?;
        check.sample(&mut w,0.5,109,Some("behind"))?;
        check.sample(&mut w,1.9,110,None)?;
        for (kind,entry,label) in [(Embrace::ArmRest,130,"arm-rest"),(Embrace::SideRest,134,"side-rest")] {
            let mut w = original.clone();
            let nav = check.atlas.maps.get(&6).ok_or_else(||error("缺少测试卧室"))?;
            let bed = nav.anchors.iter().find(|a| a.kind == rgsn3::nav::Kind::Bed && a.name.ends_with("sleep01"))
                .ok_or_else(||error("缺少测试床位"))?;
            let foot = nav.ground(bed.pos + rgsn3::nav::forward(bed.yaw)*8.);
            w.player.area=6;
            w.player.pos=foot;
            w.player.use_anchor(bed,Activity::Rest);
            w.residents[0].who.area=6;
            w.residents[0].who.pos=foot;
            w.start_embrace(0,kind,&check.atlas,&check.r)?;
            check.sample(&mut w,0.4,13,None)?;
            check.sample(&mut w,1.,entry,None)?;
            check.sample(&mut w,0.99,entry+1,Some(label))?;
            let mut other=w.clone();
            w.hug.as_mut().unwrap().release();
            other.hug.as_mut().unwrap().advance();
            check.sample(&mut w,0.4,entry+2,None)?;
            check.sample(&mut other,0.4,entry+3,None)?;
            w.tick(&check.atlas,&check.r,Input::default(),3.1);
            other.tick(&check.atlas,&check.r,Input::default(),3.1);
            if w.hug.is_some() || other.hug.is_some() || w.player.activity!=Activity::Idle ||
                w.residents[0].who.activity!=Activity::Rest || other.player.activity!=Activity::Rest ||
                other.residents[0].who.activity!=Activity::Idle {
                return Err(error("并排休息的退出姿势不正确"));
            }
        }
        // Actual uninterrupted hold, not a direct jump to the destination.
        let hold_seconds=check.r.social.kiss_hold_seconds;
        check.r.social.kiss_hold_seconds=3.;
        for (start,first,second) in [(Embrace::Front,104,152),(Embrace::Invited,152,104),
            (Embrace::Seated,169,178),(Embrace::FacingSeat,178,187),(Embrace::FacingSeatAlt,187,169)]{
            let mut w=original.clone();
            if start.seated(){w.interact(Interact::Relax,&check.atlas,&check.r)?;}
            w.start_embrace(0,start,&check.atlas,&check.r)?;
            w.hug.as_mut().unwrap().advance();
            check.sample(&mut w,2.2,first,None)?;
            check.sample(&mut w,7.5,second,None)?;
            if start.seated(){
                w.hug.as_mut().unwrap().rise_together();
                check.sample(&mut w,0.25,match second{169=>172,178=>181,_=>190},None)?;
                w.tick(&check.atlas,&check.r,Input::default(),1.25);
                if w.hug.is_some() || w.player.activity.fixed() || w.residents[0].who.activity.fixed(){return Err(error("共同起身未释放座位"))}
            }
        }
        check.r.social.kiss_hold_seconds=hold_seconds;
        for (kind,id) in [(Embrace::Seated,166),(Embrace::FacingSeat,175),(Embrace::FacingSeatAlt,184),
            (Embrace::BedFront,111),(Embrace::BedReply,157)]{
            let mut w=original.clone();
            if kind.seated(){w.interact(Interact::Relax,&check.atlas,&check.r)?;}
            else{
                let nav=&check.atlas.maps[&6];
                let bed=nav.anchors.iter().find(|a|a.name.ends_with("sleep01")).ok_or_else(||error("缺少床"))?;
                let pos=nav.ground(bed.pos+rgsn3::nav::forward(bed.yaw)*8.);
                w.player.area=6;w.player.pos=pos;w.player.use_anchor(bed,Activity::Rest);
                w.residents[0].who.area=6;w.residents[0].who.pos=pos;
            }
            w.start_embrace(0,kind,&check.atlas,&check.r)?;
            check.sample(&mut w,0.25,id,None)?;
            check.sample(&mut w,1.2,id+1,None)?;
            for kiss in [false,true]{
                if kiss{
                    w.hug.as_mut().unwrap().advance();
                    check.sample(&mut w,0.26,id+2,None)?;
                    check.sample(&mut w,0.87,id+3,None)?;
                    check.sample(&mut w,0.5,id+3,None)?;
                    let mut back=w.clone();back.hug.as_mut().unwrap().advance();
                    check.sample(&mut back,0.23,id+4,None)?;
                }
                for alternate in [false,true]{
                    let mut exit=w.clone();let h=exit.hug.as_mut().unwrap();
                    if alternate{h.rise_together();}else{h.release();}
                    let offset=if alternate==kind.seated(){5}else{7};
                    check.sample(&mut exit,0.2,id+offset+usize::from(kiss),None)?;
                }
            }
        }
        for (kind,ids) in [(Embrace::WashBack,[138,139,140,144]),(Embrace::WashFront,[141,142,143,145]),
                           (Embrace::TogetherSoak,[146,147,148,149])]{
            let mut w=original.clone();let nav=&check.atlas.maps[&3];let soak=kind==Embrace::TogetherSoak;
            let seat=nav.anchors.iter().find(|a|a.name.ends_with(if soak{"yubune01"}else{"isu01"})).ok_or_else(||error("缺少洗漱位置"))?;
            w.player.area=3;w.player.pos=seat.pos;w.player.use_anchor(seat,if soak{Activity::Soak}else{Activity::Sit});
            w.residents[0].who.area=3;w.residents[0].who.pos=seat.pos;
            w.start_embrace(0,kind,&check.atlas,&check.r)?;
            check.sample(&mut w,0.2,ids[0],None)?;
            check.sample(&mut w,0.7,ids[1],None)?;
            let mut leave=w.clone();leave.hug.as_mut().unwrap().rise_together();
            check.sample(&mut leave,0.2,ids[3],None)?;
            w.hug.as_mut().unwrap().advance();check.sample(&mut w,0.2,ids[2],None)?;
        }
        for lead in [false,true] {
            let mut w = original.clone();
            let ids = if lead { [121,123,126,127,129] } else { [120,122,124,125,128] };
            w.hold_hands(&check.atlas,&check.r,lead)?;
            check.sample(&mut w,0.20,ids[0],None)?;
            for &clip in &ids[1..4] {
                check.sample(&mut w,0.85,clip,Some(&format!("hands-{clip}")))?;
                for _ in 0..5 { check.sample(&mut w,0.16,clip,None)?; }
            }
            w.toggle_hands(&check.atlas,&check.r)?;
            check.sample(&mut w,0.2,ids[4],None)?;
        }
    }
    let total = check.samples.len();
    let missing:Vec<_>=(101u64..=193).filter(|id|!check.samples.iter().any(|s|s["clip"].as_u64()==Some(*id))).collect();
    if !missing.is_empty(){check.failed+=missing.len();println!("Unsampled paired IDs: {missing:?}");}
    let report = json!({"samples":total,"errors":check.failed,"unsampled":missing,"results":check.samples});
    rgsn3::store::save(Path::new("logs/pairs.json"), &report)?;
    println!("Paired poses · {total} samples, {} errors",check.failed);
    if check.failed != 0 { return Err(error("双人动作未通过，见 logs/pairs.json")); }
    Ok(())
}
