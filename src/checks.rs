use crate::{world::*,library::Library,nav::*,store,Result,DEFAULT_ROOT};
use std::{path::Path,sync::OnceLock};
use glam::Vec3;

#[path="gesture_checks.rs"] mod gestures;

pub(crate) fn game()->&'static (Library,Atlas){
    static DATA:OnceLock<(Library,Atlas)>=OnceLock::new();
    DATA.get_or_init(||{
        let root=std::env::var("RGSN3_ROOT").unwrap_or_else(|_|DEFAULT_ROOT.into());
        let lib=Library::open(Path::new(&root)).unwrap();
        let atlas=Atlas::load(&lib).unwrap();
        (lib,atlas)
    })
}

#[test]
#[ignore="requires the local JS3 installation"]
fn neutral_bodies_have_no_open_edges_below_the_neck() -> Result<()> {
    use crate::{scene::Scene, rig::Part};
    let (lib, _) = game();
    let mut failures = vec![];
    let mut sizes = std::collections::BTreeSet::new();
    for id in lib.characters.keys() {
        let mut scene = Scene::default();
        let look=Appearance{model:id.clone(),..Default::default()};
        scene.add(&lib.body_model(&look)?, Part::Body, None)?;
        let report = scene.body_topology();
        sizes.insert((report.triangles, report.neck_edges));
        if !report.closed_below_neck() || report.neck_edges == 0 {
            failures.push((id, report));
        }
    }
    println!("Checked {} bodies, (triangles, neck) {sizes:?}", lib.characters.len());
    assert!(failures.is_empty(), "{} open bodies {failures:?}", failures.len());
    Ok(())
}

#[test]
#[ignore="requires the local JS3 installation"]
fn changing_layers_preserves_the_skinned_body() -> Result<()> {
    use crate::{rig::{Motion, Part}, scene::Scene, xa::Animation};
    let (lib, atlas) = game();
    let bank = Animation::parse(lib.actor_resource("1",4,"ax01_01_01.xa")?)?;
    let mut npc = World::new(lib, atlas)?.residents.remove(0);
    let mut layers = [0; 3];
    let mut reference = None;
    for (id, _) in lib.outfits.iter().filter(|(_, a)| crate::library::has_outerwear(a)) {
        let mut look = Appearance { model: npc.look.model.clone(), outfit: id.clone(), ..Default::default() };
        let jacket = look.has_jacket(lib);
        let inner = look.has_inner(lib);
        for mode in 0..3 {
            if (mode == 1 && !jacket) || (mode == 2 && !inner) { continue; }
            look.show_jacket = mode != 1;
            look.inner_layer = mode == 2;
            npc.look = look.clone();
            npc.store_outfit(0);
            npc.look = Appearance::default();
            npc.look.model.clone_from(&look.model);
            assert_eq!(npc.outfit_at(0,lib)?, look);
            let mut scene = Scene::dressed(lib, &bank, &look)?;
            let shown = |slot| scene.batches.iter().any(|b| b.part == Part::Clothing(slot) && !b.indices.is_empty());
            assert_eq!(shown(201), mode != 2, "{id} top");
            assert_eq!(shown(203), mode != 2, "{id} bottom");
            assert_eq!(shown(202), mode == 0 && jacket, "{id} sleeves");
            assert_eq!(shown(101), look.piece(lib,101).is_some(), "{id} inner 1");
            assert_eq!(shown(102), look.piece(lib,102).is_some(), "{id} inner 2");
            let mut motion = Motion::new(104);
            motion.seconds = 0.35;
            scene.rig.update(Some(&bank), motion, glam::Mat4::IDENTITY);
            let mut mesh = vec![];
            for b in scene.batches.iter().filter(|b| b.part == Part::Body) {
                for &i in &b.indices {
                    let v = b.vertices[i as usize];
                    let p = Vec3::from_array(v.position);
                    let q: Vec3 = v.indices.into_iter().zip(v.weights)
                        .map(|(j, w)| scene.rig.matrices[j as usize].transform_point3(p) * w).sum();
                    assert!(q.is_finite());
                    mesh.push(q);
                }
            }
            assert!(!mesh.is_empty());
            assert!(reference.get_or_insert_with(|| mesh.clone()) == &mesh, "{id} mode {mode} changed skinning");
            layers[mode] += 1;
        }
    }
    println!("Assembled outfits / outer removed / inner: {layers:?}");
    Ok(())
}

mod wardrobe{
    use super::*;
    use crate::{library::Character,pp::{Archive,Entry},profile::{Card,History,PARTS},schedule::{OutfitSchedule,TimePeriod}};

    fn pack(parts:&[u16])->Archive{
        Archive{path:Default::default(),entries:parts.iter().map(|part|{
            let name=format!("a_{part:04}.xx");
            (name.clone(),Entry{name,size:1,offset:0})
        }).collect()}
    }
    fn fixture()->(Library,Npc){
        let mut lib=Library::default();
        lib.characters.insert("demo".into(),Character::new(pack(&[]),
            ["base","base","second","shoes","shoes"].map(String::from).into()));
        let parts:Vec<_>=PARTS.iter().map(|&(slot,_)|slot).collect();
        lib.outfits.insert("base".into(),pack(&parts));
        lib.outfits.insert("second".into(),pack(&parts));
        lib.outfits.insert("shoes".into(),pack(&[302]));
        let n=Npc::new(&lib,"demo",Person::new("测试".into(),4,Vec3::new(3.,0.,7.),0.4),0).unwrap();
        (lib,n)
    }
    fn state(n:&Npc)->serde_json::Value{serde_json::to_value(n).unwrap()}

    #[test]
    fn old_world_and_card_default_to_visible_parts(){
        let (lib,mut n)=fixture();n.store_outfit(0);
        let mut atlas=Atlas::default();atlas.maps.insert(4,Nav::default());
        let mut world=World::new(&Library::default(),&atlas).unwrap();
        world.residents.push(n.clone());
        let mut value=serde_json::to_value(world).unwrap();
        let old=&mut value["residents"][0];
        old.as_object_mut().unwrap().remove("active_outfit");
        old["look"].as_object_mut().unwrap().remove("removed_parts");
        for style in old["styles"].as_array_mut().unwrap(){
            if let Some(style)=style.as_object_mut(){style.remove("removed_parts");style.remove("base_outfit");}
        }
        let saved:World=serde_json::from_value(value).unwrap();
        let old=&saved.residents[0];
        assert_eq!(old.active_outfit,None);
        assert!(old.look.available(&lib) && old.wardrobe_valid(&lib));
        for &(slot,_) in PARTS{assert!(old.look.shows(slot));}

        let mut card=serde_json::to_value(Card::from_npc(&n)).unwrap();
        card.as_object_mut().unwrap().remove("active_outfit");
        card.as_object_mut().unwrap().remove("styles");
        card["look"].as_object_mut().unwrap().remove("removed_parts");
        n.set_part_removed(201,true,&lib).unwrap();
        serde_json::from_value::<Card>(card).unwrap().apply(&mut n,&lib).unwrap();
        assert!(n.look.shows(201));
        assert!(n.styles.iter().all(Option::is_none));
    }

    #[test]
    fn duplicate_presets_keep_independent_removals(){
        let (lib,mut n)=fixture();
        n.wear_outfit(0,&lib).unwrap();
        n.set_part_removed(201,true,&lib).unwrap();
        n.wear_outfit(1,&lib).unwrap();
        assert!(n.look.shows(201));
        n.set_part_removed(203,true,&lib).unwrap();
        n.wear_outfit(0,&lib).unwrap();
        assert!(!n.look.shows(201));assert!(n.look.shows(203));
        n.wear_outfit(1,&lib).unwrap();
        assert!(n.look.shows(201));assert!(!n.look.shows(203));
        assert_eq!(n.active_outfit,Some(1));
        assert_eq!(n.outfits[0],n.outfits[1]);
    }

    #[test]
    fn legacy_duplicate_identity_uses_the_matching_style(){
        let (lib,mut n)=fixture();
        n.wear_outfit(0,&lib).unwrap();n.set_part_removed(201,true,&lib).unwrap();
        n.wear_outfit(1,&lib).unwrap();n.set_part_removed(203,true,&lib).unwrap();
        let mut old=state(&n);old.as_object_mut().unwrap().remove("active_outfit");
        let mut n:Npc=serde_json::from_value(old).unwrap();
        assert_eq!(n.current_outfit(),Some(1));
        let mut unstyled_duplicate=n.clone();unstyled_duplicate.styles[0]=None;
        assert_eq!(unstyled_duplicate.current_outfit(),Some(1));
        n.set_part_removed(302,true,&lib).unwrap();
        assert_eq!(n.active_outfit,Some(1));
        n.wear_outfit(0,&lib).unwrap();
        assert!(!n.look.shows(201));assert!(n.look.shows(203) && n.look.shows(302));
        n.wear_outfit(1,&lib).unwrap();
        assert!(n.look.shows(201));assert!(!n.look.shows(203) && !n.look.shows(302));
    }

    #[test]
    fn all_present_pieces_remove_and_restore_individually(){
        let (lib,mut n)=fixture();
        let look=n.look.clone();let who=serde_json::to_value(&n.who).unwrap();
        n.following=true;n.task=Some((4,2));n.until=123.;
        for &(slot,_) in PARTS{
            let before:Vec<_>=PARTS.iter().map(|&(id,_)|(id,n.look.shows(id))).collect();
            assert!(n.set_part_removed(slot,true,&lib).unwrap());
            assert!(!n.set_part_removed(slot,true,&lib).unwrap());
            for (id,visible) in before{assert_eq!(n.look.shows(id),id!=slot && visible);}
            assert!(n.look.shows_layer(slot));
        }
        assert!(PARTS.iter().all(|&(slot,_)|!n.look.shows(slot)));
        assert!(n.look.available(&lib));
        for &(slot,_) in PARTS{
            let before:Vec<_>=PARTS.iter().map(|&(id,_)|(id,n.look.shows(id))).collect();
            assert!(n.set_part_removed(slot,false,&lib).unwrap());
            assert!(!n.set_part_removed(slot,false,&lib).unwrap());
            for (id,visible) in before{assert_eq!(n.look.shows(id),id==slot || visible);}
        }
        assert_eq!(n.look,look);
        assert_eq!(serde_json::to_value(&n.who).unwrap(),who);
        assert!(n.following);assert_eq!(n.task,Some((4,2)));assert_eq!(n.until,123.);
    }

    #[test]
    fn restoring_hidden_layers_changes_only_the_requested_piece(){
        for target in [201,202,203,204,401,505]{
            let (lib,mut n)=fixture();
            n.look.inner_layer=true;n.look.show_jacket=false;n.look.accessories=false;
            n.look.removed_parts.insert(301);
            let before:Vec<_>=PARTS.iter().map(|&(id,_)|(id,n.look.shows(id))).collect();
            assert!(n.set_part_removed(target,false,&lib).unwrap());
            for (id,visible) in before{assert_eq!(n.look.shows(id),id==target || visible,"target {target}, part {id}");}
            for &(slot,_) in PARTS{n.set_part_removed(slot,false,&lib).unwrap();}
            assert!(PARTS.iter().all(|&(slot,_)|n.look.shows(slot)));
            assert!(n.look.removed_parts.is_empty());
        }
    }

    #[test]
    fn nonexistent_and_invalid_piece_ids_do_not_mutate_state(){
        let (mut lib,mut n)=fixture();
        lib.outfits.get_mut("base").unwrap().entries.remove("a_0505.xx");
        lib.outfits.get_mut("base").unwrap().entries.get_mut("a_0504.xx").unwrap().size=0;
        let before=state(&n);
        for slot in [0,200,999,504,505]{
            for removed in [false,true]{
                assert!(n.set_part_removed(slot,removed,&lib).is_err());
                assert_eq!(state(&n),before);
            }
        }
        for slot in [7,8,usize::MAX]{
            assert!(n.wear_outfit(slot,&lib).is_err());
            assert_eq!(state(&n),before);
        }
        n.look.removed_parts.insert(999);assert!(!n.look.available(&lib));
        n.look.removed_parts.clear();n.look.removed_parts.insert(505);assert!(!n.look.available(&lib));
        n.look.removed_parts.clear();n.look.extras.insert(999,"base".into());assert!(!n.look.available(&lib));
    }

    #[test]
    fn partial_legacy_presets_do_not_inherit_other_slots_removals(){
        let (lib,mut n)=fixture();
        n.wear_outfit(0,&lib).unwrap();
        n.set_part_removed(201,true,&lib).unwrap();
        n.set_part_removed(302,true,&lib).unwrap();
        n.wear_outfit(3,&lib).unwrap();
        assert!(n.look.shows(201) && n.look.shows(302));
        assert_eq!(n.look.extras[&302],"shoes");
        n.set_part_removed(302,true,&lib).unwrap();
        n.wear_outfit(4,&lib).unwrap();
        assert!(n.look.shows(302));
        n.wear_outfit(2,&lib).unwrap();
        assert_eq!(n.look.outfit,"second");
        n.wear_outfit(3,&lib).unwrap();
        assert_eq!(n.look.outfit,"base");
        assert!(n.look.shows(201));assert!(!n.look.shows(302));
        assert_eq!(n.outfits[3],"shoes");assert_eq!(n.outfits[4],"shoes");
        n.wear_outfit(0,&lib).unwrap();
        assert!(!n.look.shows(201) && !n.look.shows(302));
    }

    #[test]
    fn legacy_partial_identity_keeps_removal_in_one_slot(){
        let (lib,mut n)=fixture();
        n.look=n.outfit_at(3,&lib).unwrap();
        n.active_outfit=None;
        assert_eq!(n.current_outfit(),Some(3));
        n.set_part_removed(302,true,&lib).unwrap();
        assert_eq!(n.active_outfit,Some(3));
        n.wear_outfit(4,&lib).unwrap();
        assert!(n.look.shows(302));
        n.wear_outfit(3,&lib).unwrap();
        assert!(!n.look.shows(302));
        assert_eq!(n.outfits[3],"shoes");
    }

    #[test]
    fn removals_and_active_slot_roundtrip_save_card_and_history(){
        let (lib,mut n)=fixture();
        let mut history=History::default();
        n.wear_outfit(0,&lib).unwrap();n.set_part_removed(201,true,&lib).unwrap();history.record(&n);
        let first=Card::from_npc(&n);
        n.wear_outfit(1,&lib).unwrap();n.set_part_removed(203,true,&lib).unwrap();history.record(&n);
        let second=Card::from_npc(&n);
        let mut atlas=Atlas::default();atlas.maps.insert(4,Nav::default());
        let mut world=World::new(&Library::default(),&atlas).unwrap();world.residents.push(n.clone());
        let saved:World=serde_json::from_slice(&serde_json::to_vec(&world).unwrap()).unwrap();
        assert!(Card::from_npc(&saved.residents[0])==second);
        let card:Card=serde_json::from_slice(&serde_json::to_vec(&second).unwrap()).unwrap();
        n.wear_outfit(2,&lib).unwrap();card.apply(&mut n,&lib).unwrap();
        assert!(Card::from_npc(&n)==second);
        history.undo(&mut n);assert!(Card::from_npc(&n)==first);
        history.redo(&mut n);assert!(Card::from_npc(&n)==second);
        n.wear_outfit(0,&lib).unwrap();assert!(!n.look.shows(201) && n.look.shows(203));
        n.wear_outfit(1,&lib).unwrap();assert!(n.look.shows(201) && !n.look.shows(203));
    }

    #[test]
    fn body_follows_the_resident_across_presets_cards_worlds_and_undo(){
        use crate::profile::Body;
        let (lib,mut n)=fixture();
        n.wear_outfit(0,&lib).unwrap();
        let mut history=History::default();history.record(&n);
        let old=serde_json::to_value(Card::from_npc(&n)).unwrap();
        assert!(old["look"].get("body").is_none());
        let mut previous=old.clone();
        previous["look"]["body"]=serde_json::json!({"bust":1.2,"pubic_hair":0.25});
        let previous=serde_json::from_value::<Card>(previous).unwrap();
        let edited=Body{bust:*Body::BUST.end(),waist:0.80,hips:*Body::HIPS.end(),nipple:[1.,0.3,0.6],areola:1.45,
            bust_spread:*Body::BUST_ANGLE.start(),bust_lift:*Body::BUST_ANGLE.end(),
            labia_tint:[0.86,0.35,0.45],vulva_tint:[0.91,0.72,0.67],pubic_tint:[0.05,0.10,0.24],pubic_hair:0.};
        n.look.body=edited;
        n.wear_outfit(1,&lib).unwrap();history.record(&n);
        assert_eq!(n.look.body,edited);
        let card=serde_json::to_value(Card::from_npc(&n)).unwrap();
        let mut atlas=Atlas::default();atlas.maps.insert(4,Nav::default());
        let mut world=World::new(&Library::default(),&atlas).unwrap();
        world.residents.push(n.clone());
        let saved:World=serde_json::from_slice(&serde_json::to_vec(&world).unwrap()).unwrap();
        assert_eq!(saved.residents[0].look.body,edited);
        history.undo(&mut n);assert_eq!(n.look.body,Body::default());
        history.redo(&mut n);assert_eq!(n.look.body,edited);
        previous.apply(&mut n,&lib).unwrap();
        assert_eq!(n.look.body,Body{bust:1.2,pubic_hair:0.25,bust_spread:0.,bust_lift:0.,
            labia_tint:[1.;3],vulva_tint:[1.;3],..Body::default()});
        serde_json::from_value::<Card>(old).unwrap().apply(&mut n,&lib).unwrap();
        assert_eq!(n.look.body,Body::default());
        serde_json::from_value::<Card>(card.clone()).unwrap().apply(&mut n,&lib).unwrap();
        assert_eq!(n.look.body,edited);
        let snapshot=state(&n);
        for (key,v) in [("waist",0.01),("hips",Body::HIPS.end()+0.01),("areola",2.),("pubic_hair",-0.1),
            ("bust",Body::BUST.end()+0.01),("bust_spread",Body::BUST_ANGLE.start()-0.1),("bust_lift",Body::BUST_ANGLE.end()+0.1)]{
            let mut bad=card.clone();bad["look"]["body"][key]=serde_json::json!(v);
            assert!(serde_json::from_value::<Card>(bad).unwrap().apply(&mut n,&lib).is_err());
            assert_eq!(state(&n),snapshot);
        }
        for (key,v) in [("labia_tint",-0.1),("vulva_tint",1.1)]{
            let mut bad=card.clone();bad["look"]["body"][key][1]=serde_json::json!(v);
            assert!(serde_json::from_value::<Card>(bad).unwrap().apply(&mut n,&lib).is_err());
            assert_eq!(state(&n),snapshot);
        }
    }

    #[test]
    fn malformed_card_wardrobe_is_rejected_atomically(){
        let (lib,mut n)=fixture();n.store_outfit(0);
        let original=state(&n);
        for (field,bad) in [("active_outfit",serde_json::json!(8)),("styles",{
            let mut styles=serde_json::to_value(&n.styles).unwrap();
            styles[0]["removed_parts"]=serde_json::json!([999]);styles
        })]{
            let mut value=serde_json::to_value(Card::from_npc(&n)).unwrap();value[field]=bad;
            assert!(serde_json::from_value::<Card>(value).unwrap().apply(&mut n,&lib).is_err());
            assert_eq!(state(&n),original);
        }
    }

    #[test]
    fn schedules_retain_duplicate_slot_removals(){
        let (lib,mut n)=fixture();
        n.habits.schedule=OutfitSchedule{morning:Some(1),day:Some(2),night:Some(4)};
        n.wear_outfit(0,&lib).unwrap();n.set_part_removed(201,true,&lib).unwrap();
        assert!(!n.apply_scheduled_outfit(TimePeriod::Morning,&lib).unwrap());
        assert!(!n.look.shows(201));
        assert!(n.apply_scheduled_outfit(TimePeriod::Day,&lib).unwrap());
        assert_eq!(n.active_outfit,Some(1));assert!(n.look.shows(201));
        n.set_part_removed(203,true,&lib).unwrap();
        assert!(!n.apply_scheduled_outfit(TimePeriod::Day,&lib).unwrap());
        assert!(n.apply_scheduled_outfit(TimePeriod::Night,&lib).unwrap());
        n.set_part_removed(302,true,&lib).unwrap();
        assert!(n.apply_scheduled_outfit(TimePeriod::Morning,&lib).unwrap());
        assert!(!n.look.shows(201));assert!(n.look.shows(203));
        assert!(n.apply_scheduled_outfit(TimePeriod::Day,&lib).unwrap());
        assert!(n.look.shows(201));assert!(!n.look.shows(203));
        assert!(n.apply_scheduled_outfit(TimePeriod::Night,&lib).unwrap());
        assert!(!n.look.shows(302));assert!(n.look.shows(201) && n.look.shows(203));
    }
}

#[test]
fn clipping_and_steps(){
    let mut nav=Nav::default();
    nav.floors.push(Triangle([Vec3::new(-20.,0.,-20.),Vec3::new(20.,0.,-20.),Vec3::new(0.,0.,20.)]));
    nav.walls.push(Triangle([Vec3::new(4.,0.,-8.),Vec3::new(4.,0.,8.),Vec3::new(4.,32.,0.)]));
    assert!(nav.travel(Vec3::ZERO,Vec3::X*8.,1.5).x<=2.501);
    assert_eq!(nav.ray(Vec3::Y*8.,Vec3::X*8.),0.5);
    assert!(nav.floor(Vec3::new(30.,0.,0.)).is_none());
}

#[test]
fn truncated_resources_are_rejected(){
    assert!(crate::xx::Model::parse(&[1,0,0,0,0]).is_err());
    assert!(crate::xa::Animation::parse(vec![3,0,0,0,0,0,0,0,0,1]).is_err());
    assert!(Nav::from_col(&[100,0,0,0,1,0,0,0,255,255,255,255]).is_err());
}

#[test]
#[ignore="requires the local JS3 installation"]
fn legacy_to_new_save()->Result<()>{
    let (lib,atlas)=game();
    let mut w=World::import(lib,atlas,&lib.worlds[0])?;
    assert_eq!(w.residents.len(),lib.worlds[0].roster.len());
    assert_eq!(w.player.area,lib.worlds[0].area);
    w.validate(lib,atlas)?;
    let f=Path::new("target").join("test-legacy-roundtrip.json");
    store::save(&f,&w)?;
    let loaded:World=store::load(&f)?;
    assert_eq!(w.residents[0].look,loaded.residents[0].look);
    w.minutes+=25.;
    store::save(&f,&w)?;
    assert_eq!(store::load::<World>(&f)?.minutes,w.minutes);
    assert_eq!(store::load::<World>(&f.with_extension("bak"))?.minutes,loaded.minutes);
    Ok(())
}


#[test]
#[ignore="requires the local JS3 installation"]
fn world_actions_and_day()->Result<()>{
    let (lib,atlas)=game();
    assert_eq!(atlas.maps.len(),lib.maps.len());
    let r=Rules::default();
    let mut w=World::new(lib,atlas)?;
    let start=(w.player.pos,w.residents[0].who.pos);
    assert!(w.in_reach(atlas,&r,0),"new world: no clear interaction from {:?} to {:?}",start.0,start.1);
    w.interact(Interact::Meal,atlas,&r)?;
    assert_eq!(w.player.activity,Activity::Eat);
    assert_eq!(w.residents[0].who.activity,Activity::Eat);
    let chair=w.residents[0].who.pos;
    assert_eq!(w.use_environment(atlas,&r)?,Action::Stand);
    w.residents[0].redirect();
    let exit=w.residents[0].who.pos;
    let nav=&atlas.maps[&4];
    assert_eq!(w.player.pos,start.0);
    assert!(exit.distance(chair)<2. && exit.distance(start.1)>5.);
    assert!(nav.floor(exit).is_some_and(|y|(y-exit.y).abs()<0.01));
    assert!(nav.body_clear(exit,w.residents[0].radius(),crate::nav::STANDING_HEIGHT));
    // The resident no longer teleports back to the player. Meet in the
    // aisle beside her chair before inviting her along.
    w.player.pos=nav.travel(exit,-crate::nav::forward(w.residents[0].who.yaw)*6.,crate::life::PLAYER_RADIUS);
    assert!(w.in_reach(atlas,&r,0));
    w.interact(Interact::Follow,atlas,&r)?;
    assert!(w.residents[0].following);
    let door=atlas.maps[&4].anchors.iter().find(|a|a.kind==Kind::Door(1)).unwrap();
    w.player.pos=door.pos;
    assert_eq!(w.use_environment(atlas,&r)?,Action::Door);
    assert_eq!(w.player.area,1);
    assert_eq!(w.residents[0].who.area,1);
    w.interact(Interact::Goodbye,atlas,&r)?;
    w.change_map(atlas,5,None,&r)?;
    w.player.pos=atlas.maps[&5].anchors.iter().find(|a|a.kind==Kind::Bed).unwrap().pos;
    assert_eq!(w.use_environment(atlas,&r)?,Action::Bed);
    w.sleep(atlas,&r);
    assert_eq!(w.clock(),"07:00");
    assert_eq!(w.day(),2);
    for _ in 0..14400{
        w.tick(atlas,&r,Input::default(),1./15.);
        assert!(w.residents[0].who.pos.is_finite());
    }
    assert!(w.day()>=3);
    w.validate(lib,atlas)
}


#[test]
#[ignore="requires the local JS3 installation"]
fn room_spawns_stay_on_rendered_floors() {
    let (_, atlas) = game();
    for id in [0, 2, 12, 22, 26, 32, 39, 40, 48, 58, 72, 102] {
        let nav = &atlas.maps[&id];
        assert_eq!(nav.reconstructed, matches!(id, 26 | 32 | 40 | 72), "{id}: unexpected floor source");
        let p = nav.spawn(0);
        assert_eq!(nav.floor(p), Some(p.y), "{id}: floating spawn");
        if id == 2 { assert!(p.x.abs() < 1. && p.z.abs() < 1.); }
        if id == 22 { assert!((-126.0..-46.0).contains(&p.x) && (-11.0..48.0).contains(&p.z)); }
        for axis in [Vec3::X, -Vec3::X, Vec3::Z, -Vec3::Z] {
            let next = nav.travel(p, axis * 2., 2.4);
            assert!((next - p).dot(axis) > 1.9, "{id}: blocked at {p:?}");
        }
    }
}

#[test]
fn interrupted_approach_retraces_the_current_frame() {
    for kind in [Embrace::Front,Embrace::Behind,Embrace::Invited,Embrace::Seated,Embrace::ArmRest] {
        let mut h=Hug::new(0,kind);
        h.advance();
        h.tick(0.15);
        let before=h.pose();
        h.release();
        assert_eq!(before,h.pose());
        h.advance();
        assert!(!h.tick(0.1).done);
        assert!(h.pose().1 < before.1);
        let events=h.tick(0.1);
        assert!(events.done && !events.contact && !events.kiss);
    }
}

#[test]
fn hug_phases_do_not_loop_the_transitions() {
    let mut h = Hug::new(0, Embrace::Front);
    assert_eq!(h.pose(), (101, 0.));
    h.tick(1.85);
    let (clip, phase) = h.pose();
    assert_eq!(clip, 102);
    assert!((phase - 0.5).abs() < 0.001);
    h.release();
    assert!(h.tick(1.85).done);
    assert_eq!(h.pose(), (106, 1.));
}

#[test]
#[ignore="requires the local JS3 installation"]
fn hug_proximity_release_and_save() -> Result<()> {
    let (lib, original) = game();
    let mut w = World::new(lib, original)?;
    let r = Rules::default();
    let mut atlas = Atlas::default();
    let area = w.player.area;
    atlas.maps.insert(area, Nav::default());
    w.player.pos = Vec3::ZERO;
    w.residents[0].who.pos = Vec3::Z * 8.;
    assert!(!w.toggle_hug(&atlas, &r));
    w.residents[0].who.pos = Vec3::Z * 4.;
    w.residents[0].who.activity = Activity::Sit;
    assert!(!w.toggle_hug(&atlas, &r));
    w.residents[0].who.stand();
    atlas.maps.get_mut(&area).unwrap().walls.push(Triangle([
        Vec3::new(-10., 0., 2.), Vec3::new(10., 0., 2.), Vec3::new(0., 20., 2.),
    ]));
    assert!(!w.toggle_hug(&atlas, &r));
    atlas.maps.get_mut(&area).unwrap().walls.clear();
    assert!(w.toggle_hug(&atlas, &r));
    w.tick(&atlas, &r, Input::default(), 0.5);
    assert_eq!(w.hug.unwrap().pose().0, 102);
    assert_eq!(w.residents[0].who.pos, Vec3::Z * 4.);
    let saved: World = serde_json::from_slice(&serde_json::to_vec(&w)?)?;
    assert!(saved.hug.is_none());
    assert!(w.toggle_hug(&atlas, &r));
    assert_eq!(w.hug.unwrap().pose(), (106, 0.));
    w.tick(&atlas, &r, Input::default(), 0.81);
    assert!(w.hug.is_none());
    assert!(w.toggle_hug(&atlas, &r));
    w.tick(&atlas, &r, Input {direction: Vec3::X, ..Default::default()}, 0.02);
    assert!(w.hug.is_none());
    Ok(())
}

#[test]
fn save_rotation_skips_duplicates()->Result<()>{
    let dir=std::env::temp_dir().join(format!("rgsn3-save-{}-{}",std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos()));
    let path=dir.join("slot.json");
    for value in [1,2,3,3]{store::save(&path,&value)?;}
    assert_eq!(store::load::<i32>(&path)?,3);
    assert_eq!(store::load::<i32>(&path.with_extension("bak"))?,2);
    assert_eq!(store::load::<i32>(&path.with_extension("bak2"))?,1);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn bad_effect_assets_rejected(){
    assert!(crate::expression::Shapes::parse(&[3;16]).is_err());
    assert!(crate::library::light(&[0;7]).is_err());
    assert_eq!(Activity::Read.clip(false),360);
    assert_eq!(Activity::Pray.clip(false),401);
    assert_ne!(Activity::Rest.clip(false),Activity::Rest.clip(true));
    let mut m=crate::rig::Motion::new(1);
    for _ in 0..100{m.tick(3,0.5);assert!(m.sway.abs()<=0.08);}
}

#[test]
#[ignore="requires the local JS3 installation"]
fn all_worlds_and_wardrobes_roundtrip()->Result<()>{
    let (lib,atlas)=game();
    assert!(!lib.worlds.is_empty());
    for src in &lib.worlds{
        let w=World::import(lib,atlas,src)?;
        let restored:World=serde_json::from_slice(&serde_json::to_vec(&w)?)?;
        restored.validate(lib,atlas)?;
        assert_eq!(restored.residents.len(),src.roster.len());
        assert_eq!(restored.player.yaw,src.yaw);
        for n in &restored.residents{
            let reference=&lib.characters[&n.look.model].outfits;
            for (slot,key) in n.outfits.iter().enumerate(){
                assert_eq!(key.as_str(),reference.get(slot).map(String::as_str).unwrap_or(""));
                if !key.is_empty(){assert!(n.outfit_at(slot,lib)?.available(lib));}
            }
        }
    }
    let _=crate::expression::Shapes::parse(&lib.bytes(crate::library::BASE,"a01_01.xa")?)?;
    Ok(())
}

#[test]
fn both_lighting_headers_support_multiple_sources(){
    for version in [2u32,3]{
        let mut b=version.to_le_bytes().to_vec();
        b.resize(if version==2{13}else{29},0);b.push(2);
        for kind in [1u32,3]{
            for _ in 0..2{b.extend(1u32.to_le_bytes());b.push(255);}
            b.push(1);b.extend(kind.to_le_bytes());
            let mut params=[0f32;42];params[0]=0.5;params[12]=12.;params[17]=1.;
            for x in params{b.extend(x.to_le_bytes());}
        }
        let parsed=crate::library::light(&b).unwrap();
        assert_eq!(parsed.len(),2);
        assert_eq!(parsed[0].position.x,12.);assert_eq!(parsed[1].direction.z,1.);
        assert!(!parsed[0].directional && parsed[1].directional);
        b.pop();assert!(crate::library::light(&b).is_err());
    }
}

#[test]
#[ignore="requires the local JS3 installation"]
fn local_light_and_legacy_profiles()->Result<()>{
    let (lib,atlas)=game();
    for map in lib.maps.values(){
        for key in &map.light{
            if key.is_empty() || key=="0"{continue}
            let parsed=crate::library::light(&lib.bytes(&map.pack,key)?)?;
            assert!((1..=4).contains(&parsed.len()),"area {}",map.id);
        }
    }
    let voices=lib.voice_catalog();
    for world in &lib.worlds{
        let mut opts=crate::legacy::ImportOptions{clock:Some(1),..Default::default()};
        let restored=World::import_with(lib,atlas,world,opts)?;
        if let Some(c)=world.clocks[1]{assert_eq!(restored.minutes,c.minutes());}
        for n in &restored.residents{
            let origin=n.origin.as_ref().unwrap();
            if let Some([j,f,a])=origin.player(){
                assert_eq!([n.jealousy,n.friendship,n.affection],[j as f32,f as f32,a as f32]);
            }
            if let Some(id)=origin.voice_id.filter(|id|voices.iter().any(|v|v.0==*id)){
                assert_eq!(voices[n.voice as usize].0,id);
            }
        }
        opts.clock=None;opts.profile=false;opts.relationships=false;
        let plain=World::import_with(lib,atlas,world,opts)?;
        assert_eq!(plain.minutes,540.);assert!(plain.social.bonds.is_empty());
        for n in &plain.residents{assert_eq!(n.friendship,100.);}
        restored.validate(lib,atlas)?;
    }
    Ok(())
}

#[test]
fn malformed_fx_and_garbage_in_textures_are_ignored(){
    assert!(crate::fx::Glare::parse(&[1;32]).is_err());
    assert!(crate::fx::bindings(&[1;10]).is_err());
    let mut b=vec![1,0,0,0,0,1,0,0,0];b.extend(5.0_f32.to_le_bytes());
    b.extend(b"noise_n_fake");
    for key in ["sky_N_Sun","sky_N_Sun","texture.tga"]{
        b.extend(((key.len()+1) as u32).to_le_bytes());b.extend(key.bytes().map(|v|!v));b.push(255);
    }
    assert_eq!(crate::fx::bindings(&b).unwrap(),vec![String::from("sky_n_sun")]);
}

#[test]
#[ignore="requires the local JS3 installation"]
fn installed_transitions_and_scene_effects()->Result<()>{
    let (lib,_)=game();
    let bank=crate::xa::Animation::parse(lib.actor_resource("1",4,"ax01_01_01.xa")?)?;
    let mut motion=crate::rig::Motion::new(1);
    motion.sequence(436,0.1,Some(&bank));assert_eq!(motion.clip,357);
    motion.sequence(436,1.4,Some(&bank));assert_eq!(motion.clip,435);
    motion.sequence(436,1.0,Some(&bank));assert_eq!(motion.clip,436);
    motion.sequence(1,0.1,Some(&bank));assert_eq!(motion.clip,437);
    motion.sequence(3,0.7,Some(&bank));assert_eq!(motion.clip,367);
    motion.sequence(2,1.1,Some(&bank));assert_eq!(motion.clip,2);assert!(motion.sequence.is_none());
    for map in lib.maps.values(){
        for key in &map.glare{
            if !key.is_empty() && key!="0"{crate::fx::Glare::parse(&lib.bytes(&map.pack,key)?)?;}
        }
        if !map.ptcl.iter().any(|k|k!="0" && !k.is_empty()){continue}
        let mesh=lib.model(&map.pack,&map.mesh)?;
        for key in &map.ptcl{
            if key.is_empty() || key=="0"{continue}
            let nodes=crate::fx::bindings(&lib.bytes(&map.pack,key)?)?;
            assert!(nodes.iter().any(|k|crate::fx::binding(&mesh,k).is_some()),"no bindings for {key}");
        }
    }
    Ok(())
}

#[test]
fn releasing_mid_bridge_rewinds_without_scoring_the_target() {
    for (kind, back, normal_exit, kiss_exit) in [
        (Embrace::Front,105,106,107), (Embrace::Invited,153,154,155),
        (Embrace::Offered,153,154,155), (Embrace::Seated,170,173,174),
    ] {
        let mut h=Hug::new(0,kind);
        assert!(h.tick(1.1).contact);
        h.advance();
        h.tick(0.25);
        let mut cancelled=h;
        let pose=h.pose();
        cancelled.release();cancelled.advance();
        assert_eq!(cancelled.pose(),pose);
        assert_eq!(cancelled.weight(),1.);
        let changes=cancelled.tick(0.35);
        assert!(!changes.kiss && !changes.contact && !changes.done);
        assert_eq!(cancelled.pose().0,normal_exit);
        assert!(cancelled.tick(2.).done);
        assert!(h.tick(1.).kiss);
        h.advance();h.tick(0.2);
        assert_eq!(h.pose().0,back);
        let before=h.pose();h.release();assert_eq!(before,h.pose());
        let changes=h.tick(0.3);
        assert_eq!(h.pose().0,kiss_exit);assert!(!changes.kiss);
    }
}

#[test]
fn both_bed_entries_rewind_across_the_lie_down_boundary() {
    for kind in [Embrace::ArmRest, Embrace::SideRest]{
        let mut h=Hug::new(0,kind);
        h.tick(1.4);let before=h.pose();
        h.release();assert_eq!(h.pose(),before);
        assert!(!h.tick(0.4).done);assert_eq!(h.pose().0,13);
        assert!((h.pose().1-30./34.).abs()<0.0001);
        let end=h.tick(1.1);assert!(end.done && !end.contact && !end.kiss);
    }
}

#[test]
#[ignore="requires the local JS3 installation"]
fn authored_garment_tracks_follow_base_and_extended_clocks() -> Result<()> {
    use crate::{rig::Motion,scene::Scene,world::Appearance,xa::Animation};
    let (lib,atlas)=game();
    let model=World::new(lib,atlas)?.residents[0].look.model.clone();
    let base=Animation::parse(lib.actor_resource("1",4,"ax01_01_01.xa")?)?;
    for outfit in lib.outfits.keys(){
        let look=Appearance{model:model.clone(),outfit:outfit.clone(),..Default::default()};
        let Ok(mut scene)=Scene::dressed(lib,&base,&look) else{continue};
        if scene.rig.authored_garment_joints()==0{continue}
        scene.rig.update(Some(&base),Motion::new(1),glam::Mat4::IDENTITY);
        let idle=scene.rig.authored_garment_matrices();
        let mut walk=Motion::new(2);walk.seconds=0.37;
        scene.rig.update(Some(&base),walk,glam::Mat4::IDENTITY);
        let walked=scene.rig.authored_garment_matrices();
        assert_eq!(idle.len(),walked.len());
        assert!(idle.iter().zip(&walked).any(|(a,b)|a!=b),"authored garment did not move in {outfit}");
        assert!(walked.iter().all(|m|m.is_finite()));

        let source=crate::links::table(lib)?.get("a00").unwrap().clone();
        let banks=source.load(lib)?;
        let actor=banks.ax.as_ref().unwrap();
        let mut extended=Scene::dressed_group(lib,actor,&look,"a00")?;
        assert!(extended.rig.authored_garment_joints()>0,"extended garment bank missing in {outfit}");
        let mut motion=Motion::new(5);motion.time_override=Some(actor.clips[5].start+8.);motion.seconds=8.*actor.clips[5].speed/30.;
        extended.rig.update(Some(actor),motion,glam::Mat4::IDENTITY);
        assert!(extended.rig.matrices.iter().all(|m|m.is_finite()));
        println!("Authored garment {}: {} joints, map + A00",outfit,idle.len());
        return Ok(())
    }
    Err(crate::error("no installed outfit exposed an authored pa..pe garment track"))
}

#[test]
#[ignore="requires the local JS3 installation"]
fn extended_graph_commands_and_crosses_resolve() -> Result<()> {
    use crate::{link_graph::{Command,Machine,Stage},links};
    let (lib,_) = game();
    let table = links::table(lib)?;
    assert_eq!(table.len(),22);
    let mut paths=0;
    let mut transfers=std::collections::BTreeSet::new();
    for (code,source) in &table{
        let banks=source.load(lib)?;
        crate::link_graph::validate(code,&banks)?;
        for stage in Stage::LOOPS{
            let Ok(mut machine)=Machine::at(code,stage)else{continue};
            let first=machine.clip();
            loop{
                for command in Command::ALL.into_iter().filter(|&c|machine.allows(c)){
                    let mut next=machine.clone();
                    next.command(command)?;
                    let event=run_extended(&mut next,&banks)?;
                    assert!(!matches!(event,Some(crate::link_graph::Event::Remote{..})));
                    paths+=1;
                }
                for (index,edge) in machine.crosses().enumerate(){
                    let mut next=machine.clone();
                    next.cross(index)?;
                    let Some(crate::link_graph::Event::Remote{code:dest,stage:arrival,intro})=run_extended(&mut next,&banks)? else{
                        return Err(crate::error(format!("{code}/{stage:?} cross {index} did not change bank")))
                    };
                    assert_eq!((dest,arrival,intro),(edge.target,edge.target_stage,edge.intro));
                    transfers.insert((dest,arrival,intro));
                    paths+=1;
                }
                let length=crate::link_graph::clip_duration(&banks,machine.clip())?;
                machine.advance(length,&banks)?;
                if machine.clip()==first{break}
            }
        }
    }
    for (code,stage,intro) in transfers{
        let banks=table[code].load(lib)?;
        let mut machine=Machine::arrive(code,stage,intro)?;
        crate::link_graph::clip_duration(&banks,machine.clip())?;
        assert_eq!(run_extended(&mut machine,&banks)?,None);
        assert_eq!(machine.stage(),stage);
    }
    println!("Extended graph paths: {paths}");
    Ok(())
}

fn run_extended(machine:&mut crate::link_graph::Machine,banks:&crate::motions::Banks)
    -> Result<Option<crate::link_graph::Event>> {
    let mut elapsed = 0.;
    while elapsed < 90. {
        if let Some(event) = machine.advance(0.1,banks)? { return Ok(Some(event)); }
        if machine.stable() { return Ok(None); }
        elapsed += 0.1;
    }
    Err(crate::error(format!("{} / #{} did not settle",machine.code(),machine.clip())))
}

#[test]
#[ignore="requires the local JS3 installation"]
fn standing_kiss_reaches_both_lying_variants_with_both_roles()->Result<()>{
    use crate::{link_graph::{Command,Event,Machine,Stage},rhythm::{Control,Route,Session,MAX_SPEED}};
    let (lib,_)=game();
    let table=crate::links::table(lib)?;
    for (index,target) in ["p40","p41"].into_iter().enumerate(){
        for (route,enter,leave) in [(Route::Vaginal,4,42),(Route::Anal,3,41)]{
            let mut session=Session::new(Machine::enter("a00",42)?,"adult-01",&Default::default(),true);
            let mut banks=table["a00"].load(lib)?;
            let mut trace=vec![];
            let mut releases=0;
            let mut run=|s:&mut Session,code,stage,hold:usize|->Result<()>{
                let mut held=0;
                for _ in 0..1600{
                    let m=s.graph();
                    let current=(m.code(),m.clip());
                    if trace.last()!=Some(&current){trace.push(current);}
                    if s.ready() && m.code()==code && m.stage()==stage{
                        if held==hold{return Ok(())}
                        held+=1;
                    }else{assert_eq!(held,0,"left a decision without input: {trace:?}");}
                    if let Some(event)=s.advance(0.04,&banks)?{
                        let Event::Remote{code,stage,intro}=event else{panic!("unexpected exit")};
                        banks=table[code].load(lib)?;
                        s.arrive(Machine::arrive(code,stage,intro)?,false)?;
                    }
                    let p=s.pulse(0.04,s.graph().progress(&banks)?);
                    if p.male_peak{
                        assert_eq!((p.code,p.clip,p.route),(target,30,Some(route)));
                        assert_eq!(p.male,1.);
                        releases+=1;
                    }
                }
                Err(crate::error(format!("never reached {code}/{stage:?}: {trace:?}")))
            };
            run(&mut session,"a50",Stage::Prepare,80)?;
            session.control(Control::Cross(index))?;
            run(&mut session,target,Stage::Prepare,40)?;
            session.wheel(25,24)?;
            assert!(session.choosing() && session.route().is_none());
            session.control(Control::Insert(route))?;
            run(&mut session,target,Stage::Wait,60)?;
            assert_eq!(session.route(),Some(route));
            assert_eq!(session.pace(),0.);
            session.control(Control::Withdraw)?;
            run(&mut session,target,Stage::Prepare,5)?;
            assert_eq!(session.route(),None);
            session.control(Control::Insert(route))?;
            run(&mut session,target,Stage::Wait,0)?;
            session.control(Control::Outside(true))?;
            session.wheel(1,24)?;
            run(&mut session,target,Stage::Primary,0)?;
            assert!(!session.allows(Control::Pose(Command::Finish)) && !session.allows(Control::Cross(0)));
            let start=session.graph().seconds();
            run(&mut session,target,Stage::Primary,2)?;
            assert!((session.graph().seconds()-start-0.04).abs()<1e-5);
            session.wheel(120,24)?;
            assert_eq!(session.pace(),MAX_SPEED);
            let start=session.graph().seconds();
            run(&mut session,target,Stage::Primary,2)?;
            assert!((session.graph().seconds()-start-0.2).abs()<1e-5);
            run(&mut session,"a50",Stage::After,100)?;
            assert_eq!(releases,1);
            assert_eq!(session.route(),None);
            assert_eq!(session.peaks(),(0,1));
            let mut clips=trace.iter();
            for expected in [("a00",42),("a00",8),("a50",45),("a50",24),("a50",30),("a50",31),
                (target,1),(target,enter),(target,5),(target,6),(target,40),(target,leave),
                (target,enter),(target,9),(target,10),(target,14),(target,20),(target,30),(target,49),("a50",18)]{
                assert!(clips.any(|&clip|clip==expected),"missing {expected:?} in {trace:?}");
            }
        }
    }
    Ok(())
}

#[test]
#[ignore="requires the local JS3 installation"]
fn paired_reaction_moves_the_resident_only_then_resumes_the_exact_loop()->Result<()>{
    use crate::{links,rig::Motion,rhythm::{Control,Route,Session},scene::Scene};
    let (lib,atlas)=game();
    let look=&World::new(lib,atlas)?.residents[0].look;
    let sources=links::table(lib)?;
    for (code,slot) in [("a00",5),("p40",11),("p30",16),("p10",33),("q40",10),("q80",15)]{
        let banks=sources[code].load(lib)?;
        let ax=banks.ax.as_deref().unwrap();
        let mut scene=Scene::dressed_group(lib,ax,look,code)?;
        let mut s=Session::direct(code,slot,Route::Anal,&look.model,&Default::default())?;
        for _ in 0..600{
            s.control(Control::Tempo(s.preferred()))?;
            assert_eq!(s.advance(0.05,&banks)?,None);
            if s.female_holding(){break}
        }
        let peak=s.pulse(0.05,s.graph().progress(&banks)?);
        assert!(peak.female_peak && !peak.active && !peak.beat && !peak.male_peak,"{code}");
        let mut expected=s.graph().clone();
        let pace=s.pace();
        let mut motion=Motion::new(peak.clip);
        motion.time_override=Some(crate::link_graph::frame_at(&ax.clips[peak.clip],peak.seconds));
        let rig=&mut scene.rig;
        rig.update(Some(ax),motion,glam::Mat4::IDENTITY);
        let hip=rig.joint_position("a01_j_hip_01").unwrap();
        let head=rig.face_marker(false).unwrap();
        let mut displacement=0_f32;
        for _ in 0..6{
            s.advance(0.25,&banks)?;
            let sample=s.pulse(0.25,s.graph().progress(&banks)?);
            assert_eq!((sample.clip,sample.seconds,sample.male),(peak.clip,peak.seconds,peak.male));
            assert!(!sample.active && !sample.beat && !sample.female_peak && !sample.male_peak);
            let (layer,t)=s.female_reaction().unwrap();
            rig.update(Some(ax),motion,glam::Mat4::IDENTITY);
            rig.female_reaction(ax,layer,t);
            assert_eq!(rig.joint_position("a01_j_hip_01"),Some(hip));
            assert!(rig.matrices.iter().all(|m|m.is_finite()));
            displacement=displacement.max(head.distance(rig.face_marker(false).unwrap()));
        }
        assert!(displacement>0.02,"{code}: no visible reaction");
        // A tick spanning the end of the reaction advances only the excess.
        expected.advance(0.125*pace,&banks)?;
        s.advance(0.625,&banks)?;
        let resumed=s.pulse(0.625,s.graph().progress(&banks)?);
        assert!(resumed.active && !resumed.female_holding && !resumed.female_peak);
        assert_eq!((resumed.clip,resumed.seconds,resumed.speed,resumed.route),(expected.clip(),expected.seconds(),pace,peak.route));
        assert_eq!((s.graph().stage(),s.peaks()),(expected.stage(),(1,0)));
        if resumed.route.is_some(){
            s.control(Control::Release{external:false})?;
            s.advance(0.01,&banks)?;
            let manual=s.pulse(0.01,0.);
            assert!(manual.male_peak && !manual.female_peak && !manual.female_holding);
            assert_eq!(s.peaks(),(1,1));
        }
    }
    Ok(())
}

#[test]
#[ignore="requires the local JS3 installation"]
fn linked_first_entry_stops_in_every_bank_and_never_self_starts()->Result<()>{
    use crate::{link_graph::{Machine,Stage},rhythm::Session};
    let (lib,_)=game();let table=crate::links::table(lib)?;
    for (code,entry) in [("a00",42),("a10",42),("a30",43),("a40",42),("a50",44),("f00",28),("f01",28),
        ("f40",28),("f50",29),("f51",29),("f70",29),("f90",29),("q40",36),("q41",37),("q70",36),("q80",37)]{
        let banks=table[code].load(lib)?;
        let mut s=Session::new(Machine::enter(code,entry)?,"adult-01",&Default::default(),false);
        for _ in 0..600{
            assert_eq!(s.advance(0.05,&banks)?,None);
            let p=s.pulse(0.05,0.);
            assert!(!p.active && !p.beat && p.female==0. && p.male==0. && p.route.is_none(),"{code}");
        }
        let expected=if code.starts_with('q'){Stage::Prepare}else{Stage::Wait};
        assert_eq!((s.graph().stage(),s.ready()),(expected,true),"{code}");
    }
    Ok(())
}

#[test]
fn paired_bank_has_no_unregistered_slots(){
    let mut ids=crate::duet::paired_clips().chain(120..=129).collect::<Vec<_>>();
    ids.sort_unstable();
    assert_eq!(ids,(101..=193).collect::<Vec<_>>());
}

#[test]
fn player_outfit_is_saved_but_old_worlds_start_dressed(){
    let mut atlas=Atlas::default();atlas.maps.insert(4,Nav::default());
    let mut w=World::new(&Library::default(),&atlas).unwrap();
    let old=serde_json::to_value(&w).unwrap();
    assert!(old.get("player_undressed").is_none());
    let original:World=serde_json::from_value(old).unwrap();
    assert!(!original.player_undressed && !original.player_detail_hidden);
    for (body,hidden) in [(false,true),(true,true),(true,false)]{
        w.player_undressed=body;
        w.player_detail_hidden=hidden;
        let restored:World=serde_json::from_slice(&serde_json::to_vec(&w).unwrap()).unwrap();
        assert_eq!((restored.player_undressed,restored.player_detail_hidden),(body,hidden));
    }
}

#[test]
#[ignore="requires the local JS3 installation"]
fn player_layers_share_a_skeleton_and_have_an_intact_torso()->Result<()>{
    use crate::{scene::Scene,rig::{Part,Motion},xa::Animation};
    let (lib,_)=game();
    let bank=Animation::parse(lib.actor_resource("8",4,"sx01_01_01.xa")?)?;
    let mut player=Scene::player(lib,&bank)?;
    for layer in [Part::Player,Part::PlayerBody,Part::PlayerOutfit,Part::PlayerDetail]{
        assert!(player.batches.iter().any(|b|b.part==layer && !b.indices.is_empty()),"missing {layer:?}");
    }
    for id in [1,2,3,101,104,169]{
        let mut motion=Motion::new(id);motion.seconds=0.32;
        player.rig.update(Some(&bank),motion,glam::Mat4::IDENTITY);
        for b in player.batches.iter().filter(|b|matches!(b.part,Part::PlayerBody|Part::PlayerOutfit|Part::PlayerDetail)){
            for v in &b.vertices{
                let point:Vec3=v.indices.into_iter().zip(v.weights).map(|(idx,w)|{
                    player.rig.matrices[idx as usize].transform_point3(Vec3::from_array(v.position))*w
                }).sum();
                assert!(point.is_finite());
                if b.part==Part::PlayerDetail{
                    let hip=player.rig.joint_position("s01_j_hip_01").unwrap();
                    assert!(hip.distance(point)<6.,"detached player part at clip {id}: {point:?} vs {hip:?}");
                }
            }
        }
    }
    // The torso material excludes separate wrist accessories and the head.
    player.batches.retain(|b|b.part==Part::PlayerBody && b.name.eq_ignore_ascii_case("s01_m_karada_01"));
    for b in &mut player.batches{b.part=Part::Body;}
    let report=player.body_topology();
    println!("Player body: {report:?}");
    assert!(report.closed_below_neck() && report.neck_edges>0,"{report:?}");
    Ok(())
}

#[test]
#[ignore="requires the local JS3 installation"]
fn live_floor_gestures_and_desk_transitions() -> Result<()> {
    use crate::rig::Motion;
    use crate::xa::Animation;
    let (lib,atlas)=game();
    let mut w=World::new(lib,atlas)?;
    let mut rules=Rules::default();
    rules.social.enabled=false;
    let ax=Animation::parse(lib.actor_resource("1",4,"ax01_01_01.xa")?)?;
    let sx=Animation::parse(lib.actor_resource("8",4,"sx01_01_01.xa")?)?;
    let mut a=Motion::new(1);
    let mut s=Motion::new(1);
    let mut play=|w:&mut World, expected_a:&[usize],expected_s:&[usize]|{
        let mut traces=[vec![],vec![]];
        for _ in 0..240 {
            w.tick(atlas,&rules,Input::default(),1./60.);
            let npc=&w.residents[0];
            a.sequence(npc.daily_clip(w.minutes,0),1./60.,Some(&ax));
            s.sequence(w.player.activity.clip(true),1./60.,Some(&sx));
            for (trace,id) in traces.iter_mut().zip([a.clip,s.clip]){
                if trace.last()!=Some(&id) { trace.push(id); }
            }
            if a.sequence.is_none() && s.sequence.is_none() {break}
        }
        assert_eq!(traces[0],expected_a);
        assert_eq!(traces[1],expected_s);
    };
    w.invite_floor(atlas,&rules)?;
    play(&mut w,&[312,313],&[301,302]);
    for (reverse,ids,sids) in [(false,[314,315],&[302][..]),(false,[316,324],&[302]),
        (false,[328,333],&[304,305]),(true,[343,324],&[306,302]),(true,[317,315],&[302]),(true,[318,313],&[302])]{
        w.change_posture(atlas,reverse)?;
        play(&mut w,&ids,sids);
    }
    w.use_environment(atlas,&rules)?;
    play(&mut w,&[319,1],&[303,1]);
    for id in [474,477,480,483,486] {
        let n=&mut w.residents[0];
        n.temper=match id {483=>Temper::Active,486=>Temper::Reserved,_=>Temper::Calm};
        n.jealousy=if id==477{rules.max_stat}else{0.};
        n.needs.fatigue=if id==480{80.}else{10.};
        w.interact(Interact::Chat,atlas,&rules)?;
        play(&mut w,&[id-1,id],&[1]);
        w.residents[0].delay=0.95;
        play(&mut w,&[id+1,1],&[1]);
    }
    for id in [301,302,303,304,307,309,310,311,361,362,364,365,366] {
        let c=&ax.clips[id];
        assert!(!c.name.is_empty() && c.end>c.start,"missing AX {id}");
    }
    Ok(())
}
