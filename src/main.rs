use rgsn3::{library::*,xx::Model,Result};
use std::path::Path;
mod app;
mod stage;
mod tour;
mod compat;
mod pair_check;

fn main() {
    if let Err(e)=run(){
        eprintln!("RGSN3 · {e}");
        std::process::exit(1)
    }
}

fn run()->Result<()>{
    let args=std::env::args().collect::<Vec<_>>();
    let root=args.windows(2).find(|p|p[0]=="--root").map(|p|p[1].clone())
        .or_else(||std::env::var("RGSN3_ROOT").ok().filter(|s|!s.trim().is_empty()))
        .or_else(||std::fs::read_to_string("resources.txt").ok().map(|x|x.trim().trim_matches('"').to_owned()).filter(|s|!s.is_empty()))
        .or_else(||Path::new("data").join(LST).is_file().then(||"data".into()))
        .unwrap_or_else(||rgsn3::DEFAULT_ROOT.into());
    let lib=Library::open(Path::new(&root))?;
    println!("{} archives · {} locations · {} characters · {} outfits ({} complete) · {} worlds",
      lib.packs.len(),lib.maps.len(),lib.characters.len(),lib.outfits.len(),lib.outfits.values().filter(|a|has_outerwear(a)).count(),lib.worlds.len());
    if let Some(dir)=lib.refined.values().next().and_then(|a|a.path.parent()){
        println!("精修素材 · {} 个资源包 · {}",lib.refined.len(),dir.display());
    }
    if !lib.visuals.is_empty(){
        println!("精修住户 · {} / {}",lib.visuals.len(),lib.characters.len());
    }
    for w in &lib.worlds {println!("slot {} / {} / {} residents / map {} at {:.1?}",w.slot,w.date,w.roster.len(),w.area,w.position);}
    for w in &lib.warnings{println!("{w}")}
    for (flag,check) in [("--smoke-clothing",app::Check::Clothing),("--smoke-links",app::Check::Links),
        ("--smoke-postures",app::Check::Postures),("--smoke-controls",app::Check::Controls),("--smoke-family",app::Check::Family)]{
        if args.iter().any(|s|s==flag){return app::launch(lib,Some(check))}
    }
    if args.iter().any(|s|s=="--triggers"){return rgsn3::play_check::run(&lib)}
    if args.iter().any(|s|s=="--deck-check"){return app::actions::check(&lib)}
    if args.iter().any(|s|s=="--motions"){return rgsn3::motions::audit(&lib)}
    if args.iter().any(|s|s=="--audit"){return rgsn3::audit::run(&lib)}
    if args.iter().any(|s|s=="--pairs"){return pair_check::run(&lib)}
    if std::env::args().any(|s|s=="--photo"){return photo(&lib)}
    if args.iter().any(|s|s=="--compat"){return compat::run(&lib)}
    if args.iter().any(|s|s=="--tour-night"){return tour::run(&lib,true)}
    if args.iter().any(|s|s=="--tour"){return tour::run(&lib,false)}
    if !args.iter().any(|s|matches!(s.as_str(),"--check"|"--all")){
        return app::launch(lib,args.iter().any(|s|s=="--smoke").then_some(app::Check::Basic));
    }
    let sounds=rgsn3::audio::Sounds::load(&lib,false);
    println!("voices / decoded sound samples / subtitles: {:?}",sounds.check(&lib)?);
    let mut nav_errors=0;
    let mut nav_counts=[0usize;6];
    for map in lib.maps.values(){
        match rgsn3::nav::Nav::load(&lib,map){
            Ok(n)=>{
                let floors=n.floors.len();
                let walls=n.walls.len();
                let routes=n.routes.nodes.len();
                let points=n.anchors.len();
                let doors=n.anchors.iter().filter(|a|matches!(a.kind,rgsn3::nav::Kind::Door(_))).count();
                if floors==0 || walls==0 || routes==0 || points==0{println!("{}: {floors} floors {walls} walls {routes} nodes {points} points",map.id)}
                for (v,d) in nav_counts.iter_mut().zip([1,floors,walls,routes,points,doors]){*v+=d;}
            }
            Err(e)=>{nav_errors+=1;println!("{}: {e}",map.title)},
        }
    }
    println!("areas / floors / walls / route nodes / actions / doors: {nav_counts:?}");
    for file in ["ax01_01_01.xa","sx01_01_01.xa"]{
        let bank=rgsn3::xa::Animation::parse(lib.actor_resource(if file.starts_with("ax"){"1"}else{"8"},4,file)?)?;
        println!("{} · {} tracks · {} clips",file,bank.track_count(),bank.clips.iter().filter(|c|!c.name.is_empty()).count());
    }
    let mut same=0;
    for pack in [LST,BASE]{
        let a=lib.pack(pack)?;
        let dir=a.path.with_extension("");
        for e in a.entries.values(){
            let path=dir.join(&e.name);
            if path.is_file(){
                if a.read(&e.name)?!=std::fs::read(&path)?{return Err(rgsn3::error(format!("{} 与同名条目不一致",path.display())))}
                same+=1;
            }
        }
    }
    println!("{same} exact matches with unpacked files");
    let mut counts=[0;5];
    let mut problems=0;
    let all=std::env::args().any(|s|s=="--all");
    for a in lib.packs.values().chain(lib.refined.values()).chain(lib.characters.values().map(|c|&c.archive))
        .chain(lib.visuals.values().map(|v|&v.archive)).chain(lib.outfits.values()){
        if !all && !a.path.ends_with(MAPS) && !a.path.ends_with(BASE) && !a.path.ends_with("sample_004.pp") && !a.path.ends_with("XF11.pp"){continue}
        for (name,e) in &a.entries {
            if !name.ends_with(".xx"){continue}
            match Model::parse(&a.read(name)?){
                Ok(m)=>{
                    counts[0]+=1;counts[1]+=m.frames.len();counts[2]+=m.triangles();counts[3]+=m.materials.len();counts[4]+=m.textures.len();
                    for (n,t) in &m.textures {
                        if let Err(err)=t.decode(){if problems<15{println!("{} / {n} {err}",e.name)}problems+=1;}
                    }
                },
                Err(err)=>{if problems<15{println!("{} / {} {err}",a.path.display(),e.name)}problems+=1;}
            }
        }
    }
    println!("models / nodes / triangles / materials / textures: {counts:?} · {problems} errors");
    if nav_errors+problems>0{return Err(rgsn3::error(format!("{nav_errors} 个导航错误，{problems} 个模型/纹理错误")))}
    Ok(())
}

fn photo(lib:&Library)->Result<()>{
    use rgsn3::{gpu::{Camera,Renderer},xa::Animation,scene::Scene};
    use std::sync::Arc;
    use glam::{Mat4,Vec3};
    let gpu=Renderer::offscreen([1280,800])?;
    let ax=Arc::new(Animation::parse(lib.actor_resource("1",4,"ax01_01_01.xa")?)?);
    let sx=Arc::new(Animation::parse(lib.actor_resource("8",4,"sx01_01_01.xa")?)?);
    let map=lib.location(4)?;
    let mut environment=gpu.upload(Scene::environment(&lib.model(&map.pack,&map.mesh)?,None)?,None)?;
    let mut actor=gpu.upload(Scene::resident(lib,&ax,"sample_004","COS2")?,Some(ax))?;
    let mut player=gpu.upload(Scene::player(lib,&sx)?,Some(sx))?;
    let base=Vec3::new(12.,0.,14.);
    actor.world=Mat4::from_translation(base);
    player.world=Mat4::from_translation(base+Vec3::new(-8.,0.,0.));
    let mut camera=Camera{eye:base+Vec3::new(-3.,15.,28.),focus:base+Vec3::new(-3.,10.,0.),fov:44.,hour:11.,inside:true};
    std::fs::create_dir_all("captures")?;
    for (i,name) in ["pair","face","walk","room"].into_iter().enumerate(){
        if i==1{camera.eye=base+Vec3::new(1.,18.5,7.);camera.focus=base+Vec3::new(0.,17.8,0.);camera.fov=37.;}
        if i==2{
            camera.eye=base+Vec3::new(-19.,14.,21.);camera.focus=base+Vec3::new(-4.,10.,0.);camera.fov=46.;
            actor.motion.clip=2;player.motion.clip=2;
            actor.motion.seconds=0.32;player.motion.seconds=0.19;
        }
        if i==3{camera.eye=Vec3::new(-16.,17.,66.);camera.focus=Vec3::new(17.,10.,-12.);camera.fov=60.;}
        gpu.draw(&camera,&mut [&mut environment,&mut actor,&mut player]);
        gpu.snapshot()?.save(format!("captures/{name}.png"))?;
    }
    Ok(())
}
