//! Render clothed portraits from installed overlays and the corresponding originals.
//! Run from the folder containing refined/; no world or card is opened for writing.
use glam::{vec3, Vec3};
use rgsn3::{error, expression::{Pose, Shapes}, gpu::{Camera, Renderer}, library::Library,
    rig::Part, scene::Scene, world::Appearance, xa::Animation, Result, DEFAULT_ROOT};
use std::{env, fs, path::Path, sync::Arc};

fn main() -> Result<()> {
    let root = env::var("RGSN3_ROOT").unwrap_or_else(|_| DEFAULT_ROOT.to_owned());
    let mut lib = Library::open(Path::new(&root))?;
    if lib.visuals.len() != lib.characters.len() || lib.visuals.is_empty() {
        return Err(error("需要完整的角色覆盖目录"));
    }
    let path = Path::new("portraits");
    fs::create_dir_all(path)?;
    let ax = Arc::new(Animation::parse(lib.actor_resource("1", 4, "ax01_01_01.xa")?)?);
    let bank = Arc::new(Shapes::parse(&lib.actor_resource("5", 11, "a01_01.xa")?)?);
    let gpu = Renderer::offscreen([576, 640])?;
    let mut fitted = 0;
    for (index, id) in lib.characters.keys().enumerate() {
        let look = Appearance { model: id.clone(), outfit: "COS2".into(), ..Default::default() };
        let overlay = lib.visuals.remove(id).unwrap();
        let mut original = Scene::with_shapes(&lib, &ax, &look, Some(bank.clone()))?;
        let has_keys = overlay.archive.has("contact.bin");
        lib.visuals.insert(id.clone(), overlay);
        if lib.contact_pack(&look).is_some() != has_keys {
            return Err(error(format!("{id}: 精修形态来源不匹配")));
        }
        fitted += usize::from(has_keys);
        let current = Scene::with_shapes(&lib, &ax, &look, Some(bank.clone()))?;
        let topo = current.body_topology();
        if !topo.closed_below_neck() || topo.neck_edges == 0 {
            return Err(error(format!("{id}: {topo:?}")));
        }
        // Both sittings use the exact same camera and XA instant. Measure
        // the eyes on the original only; do not hide a change of proportion.
        let mut motion = rgsn3::rig::Motion::new(1);
        motion.seconds = 0.24;
        original.rig.update(Some(&ax), motion, glam::Mat4::IDENTITY);
        let mut sum = Vec3::ZERO;
        let mut count = 0;
        for v in original.batches.iter().filter(|b| b.part == Part::Head &&
            b.name.to_ascii_lowercase().contains("hitomi")).flat_map(|b| &b.vertices) {
            for (j,w) in v.indices.into_iter().zip(v.weights) {
                sum += original.rig.matrices[j as usize].transform_point3(Vec3::from(v.position)) * w;
            }
            count += 1;
        }
        if count == 0 { return Err(error(format!("{id}: 未找到眼部材质"))) }
        let focus = sum / count as f32 + vec3(0., 0.045, -0.3);
        for (edition, scene) in [("original", original), ("refined", current)] {
            let mut obj = gpu.upload(scene, Some(ax.clone()))?;
            obj.apply_style(&gpu.queue, &look);
            obj.motion = motion;
            obj.sample();
            let mut neutral: Option<Vec<u8>> = None;
            for shot in [edition, "turn", "blink", "smile", "speech"] {
                let turn = shot == "turn";
                let camera = Camera { eye: focus + if turn { vec3(4.15,0.32,5.9) } else { vec3(0.,0.27,7.2) },
                    focus, fov: 26., hour: 12., inside: true };
                obj.face = match shot {
                    "turn" => Pose { gaze: 0.24, smile: 0.4, ..Pose::default() },
                    "blink" => Pose { blink: 1., ..Pose::default() },
                    "smile" => Pose { smile: 1., ..Pose::default() },
                    "speech" => Pose { mouth: 0.85, ..Pose::default() },
                    _ => Pose::default(),
                };
                gpu.draw_posed(&camera, &mut [&mut obj]);
                let frame = gpu.snapshot()?;
                if frame.pixels().filter(|p| p.0[..3] != camera.clear_rgb()).count() < 10000 {
                    return Err(error(format!("{id}: {shot} 空画面")));
                }
                if let Some(initial) = &neutral {
                    let changed = frame.as_raw().iter().zip(initial).filter(|(a, b)| a.abs_diff(**b)>4).count();
                    if changed < 100 {return Err(error(format!("{id}: {shot} 表情未生效 ({changed})")))}
                }
                frame.save(path.join(format!("{id}-{shot}.png")))?;
                if edition == "original" { break; }
                if shot == edition { neutral = Some(frame.into_raw()); }
            }
        }
        println!("{}/{} {id} · {} body triangles, {} neck edges",index+1,lib.characters.len(),topo.triangles,topo.neck_edges);
    }
    println!("{} residents: original/refined, three-quarter, blink, smile and speech. {fitted} fitted.",lib.characters.len());
    Ok(())
}
