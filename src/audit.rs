//! Read-only compatibility report. Parsed assets and gameplay bindings are distinct.
use crate::{library::{Library,LST,has_outerwear,light},world::{World,Atlas,Activity},nav::Kind,xa::Animation,Result,error};
use serde_json::json;
use std::{collections::BTreeMap,fs,path::Path};

pub fn run(lib:&Library)->Result<()>{
    let mut tables=BTreeMap::new();
    let mut issues=lib.warnings.clone();
    for key in lib.pack(LST)?.entries.keys().filter(|k|k.ends_with(".lst")){
        match lib.table(key){
            Ok(rows)=>{tables.insert(key,json!({"rows":rows.len(),"columns":rows.iter().map(Vec::len).max().unwrap_or(0)}));}
            Err(e)=>issues.push(e.to_string()),
        }
    }
    let mut banks=BTreeMap::new();
    let mut paired_ids:Vec<_>=crate::duet::paired_clips().chain(120..=129).collect();
    paired_ids.sort_unstable();paired_ids.dedup();
    let mut incomplete=false;
    for (name,player) in [("ax01_01_01.xa",false),("sx01_01_01.xa",true)]{
        let bank=Animation::parse(lib.actor_resource(if player{"8"}else{"1"},4,name)?)?;
        let mut clips=BTreeMap::new();
        for (i,c) in bank.clips.iter().enumerate().filter(|(_,c)|!c.name.is_empty()){
            clips.insert(i,json!({"name":c.name,"frames":c.end-c.start}));
        }
        use Activity::*;
        let mut bound:Vec<_>=[Idle,Walk,Run,Sit,Lean,Rest,Eat,Wash,Read,Pray,Toilet,Talk,Hand,Write,Piano,Soak,Swim]
            .iter().map(|a|a.clip(player)).chain(122..=127).chain(crate::duet::paired_clips()).collect();
        if !player{bound.extend([335,338,341,361,408,436,441,446]);}
        let mut bridges=std::collections::BTreeSet::new();
        for &from in &bound{for &to in &bound{
            let mut route=crate::sequence::Route::between(from,to,!player);
            while let Some(part)=route.next(){bridges.insert(part);}
        }}
        for id in &bridges{if !clips.contains_key(id){issues.push(format!("{name} 缺少过渡 {id}"));}}
        bound.sort_unstable();bound.dedup();
        for id in &bound{if !clips.contains_key(id){issues.push(format!("{name} 缺少动作 {id}"));}}
        let missing_pair_clips:Vec<_>=paired_ids.iter().copied().chain([13]).filter(|&id|{
            !bank.clips.get(id).is_some_and(|c|!c.name.is_empty() && c.end>c.start)
        }).collect();
        if !missing_pair_clips.is_empty(){
            incomplete=true;
            issues.push(format!("{name} 缺少有效的双人片段：{missing_pair_clips:?}"));
        }
        let assigned:std::collections::BTreeSet<_> = bound.iter().chain(&bridges).copied().collect();
        let unbound:Vec<_> = clips.keys().filter(|i| !assigned.contains(i)).copied().collect();
        banks.insert(name,json!({"named":clips.len(),"clips":clips,"activity_and_pair_ids":bound,"bridges":bridges,
            "bound_unique":assigned.len(),"unbound":unbound,"missing_pair_clips":missing_pair_clips}));
    }
    let atlas=Atlas::load(lib)?;
    let mut ptcl_count=0;let mut glare_count=0;let mut node_count=0;let mut bound_count=0;
    let mut locations=BTreeMap::new();let mut points=0;let mut doors=0;let mut light_files=0;let mut emitters=0;
    for (&id,map) in &lib.maps{
        let Some(nav)=atlas.maps.get(&id) else{issues.push(format!("地图 {id} 无导航"));continue};
        let exits:Vec<_>=nav.anchors.iter().filter_map(|a|if let Kind::Door(k)=a.kind{Some(k)}else{None}).collect();
        for to in &exits{if !atlas.maps.contains_key(to){issues.push(format!("无效出口 {id}->{to}"));}}
        let accessible=id==4 || atlas.next_door(4,id).is_some();
        let mut lighting=0;
        for key in &map.light{
            match lib.bytes(&map.pack,key).and_then(|b|light(&b)){
                Ok(lamps)=>{lighting+=1;light_files+=1;emitters+=lamps.len();}
                Err(e)=>issues.push(format!("{id}/{key} 光照回退: {e}")),
            }
        }
        let mut effects=vec![];
        for name in &map.glare{
            if name=="0" || name.is_empty(){continue}
            match lib.bytes(&map.pack,name).and_then(|b|crate::fx::Glare::parse(&b)){
                Ok(_)=>glare_count+=1,Err(e)=>issues.push(format!("{id}/{name}: {e}")),
            }
        }
        let mesh=if map.ptcl.iter().any(|k|k!="0" && !k.is_empty()){Some(lib.model(&map.pack,&map.mesh)?)}else{None};
        for key in &map.ptcl{
            if key=="0" || key.is_empty(){continue}
            match lib.bytes(&map.pack,key).and_then(|b|crate::fx::bindings(&b)){
                Ok(names)=>{
                    ptcl_count+=1;node_count+=names.len();
                    let bound=names.iter().filter(|name|mesh.as_ref().is_some_and(|m|crate::fx::binding(m,name).is_some())).count();
                    bound_count+=bound;
                    if bound==0{issues.push(format!("{id}/{key} 无匹配粒子挂点"));}
                    effects.push(json!({"file":key,"names":names.len(),"bound":bound}));
                }
                Err(e)=>issues.push(format!("{id}/{key}: {e}")),
            }
        }
        doors+=exits.len();points+=nav.anchors.len();
        let seats = nav.anchors.iter().filter(|a|crate::duet::companion_seat(nav,a).is_some()).count();
        locations.insert(id,json!({"name":map.title,"points":nav.anchors.len(),"doors":exits,"from_living_room":accessible,"light_records":lighting,"effects":effects,"paired_seats":seats,"rebuilt_collision":nav.reconstructed}));
    }
    let mut old=vec![];
    for source in &lib.worlds{
        match World::import(lib,&atlas,source).and_then(|w|{w.validate(lib,&atlas)?;Ok(w)}){
            Ok(w)=>old.push(json!({"slot":source.slot,"imported":w.residents.len(),"expected":source.roster.len(),"notes":w.import_notes,
                "clock_minutes":source.clocks.map(|c|c.map(|v|v.minutes())),
                "player_links":w.residents.iter().filter(|n|n.origin.as_ref().and_then(|o|o.player()).is_some()).count(),
                "peer_pairs":w.social.bonds.len()})),
            Err(e)=>issues.push(format!("存档 {}: {e}",source.slot)),
        }
    }
    let mut captions=0;let mut malformed=0;
    if let Ok(files)=fs::read_dir(lib.data.join("SUBS")){
        for f in files.flatten(){
            if !f.file_name().to_string_lossy().to_ascii_lowercase().ends_with(".ogg.txt"){continue}
            captions+=1;
            if !f.metadata().is_ok_and(|m|m.len()<1024*1024) || !fs::read(f.path()).is_ok_and(|b|!crate::audio::subtitles(&b).is_empty()){malformed+=1;}
        }
    }
    let voices=crate::audio::Sounds::load(lib,false).voices.len();
    let outfits=lib.outfits.values().filter(|a|has_outerwear(a)).count();
    let mut additional = BTreeMap::new();
    for (name, package) in &lib.packs {
        if !name.contains("_08_") { continue; }
        let files: Vec<_> = package.entries.keys().filter(|n| n.ends_with(".xa")).collect();
        if files.is_empty() { continue; }
        // File pairs are resource candidates. They are not ordinary AX/SX
        // clips and do not count towards the bound IDs above.
        let pairs: Vec<_> = files.iter().filter_map(|n| {
            let id = n.strip_prefix('a')?.strip_suffix("_01_01.xa")?;
            let other = format!("s{id}_01_01.xa");
            package.has(&other).then_some([n.to_string(),other])
        }).collect();
        additional.insert(name,json!({"files":files.len(),"paired_by_name":pairs,"manual_player":"F7","automatic_trigger_verified":false}));
    }
    let mut bodies = BTreeMap::new();
    for id in lib.characters.keys() {
        let mut body = crate::scene::Scene::default();
        let scan = lib.body_model(&crate::world::Appearance{model:id.clone(),..Default::default()})
            .and_then(|m|body.add(&m,crate::rig::Part::Body,None));
        if let Err(e)=scan { issues.push(format!("{id} 身体网格读取失败，{e}")); continue; }
        let report = body.body_topology();
        if !report.closed_below_neck() { issues.push(format!("{id} 身体边界异常，{report:?}")); }
        bodies.insert(id,report);
    }
    let looks = lib.outfits.iter().filter(|(_,a)|has_outerwear(a))
        .map(|(id,_)|crate::world::Appearance{outfit:id.clone(),..Default::default()}).collect::<Vec<_>>();
    let paired_seats:usize=locations.values().filter_map(|m|m["paired_seats"].as_u64()).sum::<u64>() as usize;
    let wardrobe:BTreeMap<_,_>=lib.outfits.iter().map(|(id,archive)|{
        let look=crate::world::Appearance{outfit:id.clone(),..Default::default()};
        let mut slots:Vec<_>=crate::profile::slots(archive).collect();
        slots.sort_unstable();slots.dedup();
        (id,json!({"complete":has_outerwear(archive),"slots":slots,
            "can_hide_0202":look.has_jacket(lib),"can_switch_inner":has_outerwear(archive) && look.has_inner(lib)}))
    }).collect();
    let summary=json!({"archives":lib.packs.len(),"locations":locations.len(),"anchors":points,"doors":doors,"light_files":light_files,"emitters":emitters,
        "ptcl":ptcl_count,"glare":glare_count,"particle_nodes":node_count,"bound_nodes":bound_count,
        "characters":lib.characters.len(),"outfits":lib.outfits.len(),"complete":outfits,"voices":voices,
        "bodies_closed_below_neck":bodies.values().filter(|b|b.closed_below_neck()).count(),
        "separate_0202":looks.iter().filter(|b|b.has_jacket(lib)).count(),
        "inner_sets":looks.iter().filter(|b|b.has_inner(lib)).count(),
        "paired_seats":paired_seats,"paired_seat_areas":locations.values().filter(|m|m["paired_seats"].as_u64().unwrap_or(0)>0).count(),
        "paired_ids":paired_ids.len(),
        "subtitle_files":captions,"subtitle_unreadable":malformed,"tables":tables.len(),"imports":old.len()});
    println!("{}",serde_json::to_string_pretty(&summary)?);
    for note in issues.iter().skip(lib.warnings.len()){eprintln!("{note}");}
    let report=json!({"summary":summary,"tables":tables,"locations":locations,"banks":banks,"worlds":old,
        "paired_ids":paired_ids,"additional_banks":additional,"bodies":bodies,"wardrobe":wardrobe,"warnings":issues});
    crate::store::save(Path::new("logs/resources.json"),&report)?;
    if locations.len()!=lib.maps.len() || old.len()!=lib.worlds.len(){return Err(error("地图或旧世界导入不完整，请检查 logs/resources.json"))}
    if incomplete || bodies.len()!=lib.characters.len() || bodies.values().any(|b|!b.closed_below_neck() || b.neck_edges==0){
        return Err(error("人物网格或双人动画检查未通过，详见 logs/resources.json"))
    }
    Ok(())
}
