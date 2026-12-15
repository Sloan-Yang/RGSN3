//! Real adapter/asset sweep; never touches gameplay saves or editable cards.
use crate::stage::{Orbit,Stage,View};
use rgsn3::{error,Result,gpu::Renderer,library::Library,world::{Atlas,World,Appearance},profile::Card};
use image::RgbaImage;
use serde_json::json;
use std::{fs,path::Path,time::Instant};

pub fn run(lib:&Library)->Result<()>{
    let start=Instant::now();
    let atlas=Atlas::load(lib)?;
    let mut w=World::new(lib,&atlas)?;
    let folder=Path::new("captures/compat");
    fs::create_dir_all(folder)?;
    let mut stage=Stage::new(lib,Renderer::offscreen([320,320])?)?;
    let orbit=Orbit::portrait();
    let original=w.npc().ok_or_else(||error("没有可用的测试角色"))?.clone();
    let mut cases=Vec::new();
    for id in lib.characters.keys(){
        let look=Appearance{model:id.clone(),outfit:lib.preferred_outfit(id).unwrap_or_else(||original.look.outfit.clone()),..Default::default()};
        cases.push((format!("model/{id}"),Ok(look)));
    }
    for id in lib.outfits.keys(){
        let mut n=original.clone();n.outfits[0]=id.clone();n.styles[0]=None;
        cases.push((format!("outfit/{id}"),n.outfit_at(0,lib)));
    }
    let total=cases.len();let mut results=Vec::new();let mut failures=0;let mut warnings=0;
    let mut sheet=RgbaImage::new(1280,1280);
    for (j,(label,look)) in cases.into_iter().enumerate(){
        let test=(||->Result<_>{
            let n=&mut w.residents[0];n.look=look?;
            if !n.look.available(lib){return Err(error("测试外观存在无效部件"))}
            // Exercise the same serialization path as the editor, in memory only.
            let encoded=serde_json::to_vec(&Card::from_npc(n))?;
            let mut restored=original.clone();serde_json::from_slice::<Card>(&encoded)?.apply(&mut restored,lib)?;
            if n.look!=restored.look{return Err(error("角色卡往返不一致"))}
            let cam=orbit.camera(lib,&atlas,&w,0.001,43.,false);
            for clip in [1,2,3]{
                stage.draw(lib,View{world:&w,nav:&atlas.maps[&w.player.area],camera:&cam,preview:Some(clip),player:rgsn3::gpu::PlayerView::Hidden,environment:false,dt:0.24})?;
            }
            let photo=stage.gpu.snapshot()?;
            let bg=cam.clear_rgb();
            let visible=photo.pixels().filter(|px|px.0[..3].iter().zip(bg).any(|(a,b)|a.abs_diff(b)>5)).count();
            if visible==0{return Err(error("渲染结果只有背景"))}
            Ok((photo,visible))
        })();
        let cell=j%16;
        match test{
            Ok((photo,visible))=>{
                image::imageops::replace(&mut sheet,&photo,((cell%4)*320) as i64,((cell/4)*320) as i64);
                let review=visible<800 || visible>94000;
                if review{warnings+=1;}
                results.push(json!({"case":label,"visible":visible,"review":review}));
            }
            Err(e)=>{failures+=1;println!("{label}：{e}");results.push(json!({"case":label,"error":e.to_string()}));}
        }
        if cell==15 || j+1==total{
            sheet.save(folder.join(format!("actors-{:02}.png",j/16)))?;
            sheet.fill(0);println!("GPU character sweep {}/{}",j+1,total);
        }
    }
    let report=json!({"platform":std::env::consts::OS,"architecture":std::env::consts::ARCH,
        "seconds":start.elapsed().as_secs_f64(),"cases":total,"errors":failures,"review":warnings,"results":results});
    rgsn3::store::save(Path::new("logs/compat.json"),&report)?;
    println!("GPU: {total} cases, {failures} errors, {warnings} need review");
    if failures!=0{return Err(error("角色或服装测试未通过，见 logs/compat.json"))}
    Ok(())
}
