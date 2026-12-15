use super::*;
use crate::{
    gpu::{Camera, Renderer},
    links,
    profile::Habits,
    rhythm::Session,
};

fn sample(obj: &mut Object, clip: usize, t: f32) {
    let c = &obj.bank.as_ref().unwrap().clips[clip];
    obj.motion.clip = clip;
    obj.motion.time_override = Some(c.start + (c.end - c.start) * t);
    obj.sample();
}

fn skin(ax: &Object) -> Vec<([f32; 3], [f32; 3])> {
    ax.pick_meshes
        .iter()
        .filter(|m| ax.draws[m.draw].part == Part::Body)
        .flat_map(|m| m.vertices.iter().map(|v| (v.position, v.normal)))
        .collect()
}

// Measure the rendered cross sections, not the constraint solver's intended endpoint.
fn miss(contact: &Contact, sx: &Object, target: Vec3) -> f32 {
    let s = &contact.sweep;
    let m = sx.pick_meshes.iter().find(|m| sx.draws[m.draw].part == Part::PlayerDetail).unwrap();
    let mut previous = Vec3::ZERO;
    let mut best = f32::INFINITY;
    for row in m.vertices[s.start..].chunks_exact(s.stride) {
        assert_eq!(row.first().unwrap().position, row.last().unwrap().position, "split UV seam");
        let mut center = Vec3::ZERO;
        for v in &row[..s.stride - 1] {
            assert!(Vec3::from(v.normal).is_normalized());
            center += Vec3::from(v.position);
        }
        center /= (s.stride - 1) as f32;
        let d = center - previous;
        let t = ((target - previous).dot(d) / d.length_squared().max(1e-10)).clamp(0., 1.);
        best = best.min(target.distance(previous + d * t));
        previous = center;
    }
    best
}

#[test]
#[ignore = "requires installed adult character surfaces, paired banks and a WGPU adapter"]
fn installed_paired_surfaces_follow_both_routes_and_reset() -> Result<()> {
    let root = std::env::var("RGSN3_ROOT").unwrap_or_else(|_| crate::DEFAULT_ROOT.into());
    let lib = Library::open(std::path::Path::new(&root))?;
    let table = links::table(&lib)?;
    let gpu = Renderer::offscreen([320, 256])?;
    let mut worst = 0.0_f32;
    let models: Vec<_> = lib.visuals.keys().filter(|id| {
        lib.contact_pack(&Appearance { model: (*id).clone(), ..Default::default() }).is_some()
    }).collect();
    assert!(models.iter().any(|s| s.as_str() == "sample_004"));
    let banks = ["p10", "p11", "p30", "p31", "p40", "p41", "q40", "q41", "q70", "q80"];
    for (model, code) in models.iter().flat_map(|id| banks.map(|code| (id.as_str(), code))) {
        let source = &table[code];
        assert_eq!(source.motion_group(), code);
        let banks = source.load(&lib)?;
        let mut look = Appearance { model: model.into(), outfit: "COS2".into(), ..Default::default() };
        if code == "p11" {
            look.body.hips = 1.45;
            look.width = 1.08;
        }
        if code == "q80" {
            look.body.hips = 0.83;
            look.height = 0.96;
        }
        let resident = Scene::dressed_group(&lib, banks.ax.as_deref().unwrap(), &look, code)?;
        let topo = resident.body_topology();
        assert!(topo.closed_below_neck() && topo.neck_edges > 0, "{topo:?}");
        let mut ax = gpu.upload(resident, banks.ax.clone())?;
        ax.apply_style(&gpu.queue, &look);
        ax.preview_unclothed = true;
        let mut player = Scene::player(&lib, banks.sx.as_deref().unwrap())?;
        if code == "p10" {
            let other = Appearance {
                model: lib.visuals.keys().find(|id| {
                    lib.contact_pack(&Appearance { model: (*id).clone(), ..Default::default() }).is_none()
                }).cloned().expect("a character without a fitted surface"),
                ..look.clone()
            };
            let indices = |s: &Scene| {
                s.batches.iter().filter(|b| b.part == Part::PlayerDetail).map(|b| b.indices.len()).sum::<usize>()
            };
            let original = indices(&player);
            assert!(Contact::load(&lib, &other, &mut ax, &mut player)?.is_none());
            assert_eq!(original, indices(&player));
        }
        let mut pair = Contact::load(&lib, &look, &mut ax, &mut player)?.expect("preview contact key");
        let mut sx = gpu.upload(player, banks.sx.clone())?;
        sx.player_undressed = true;
        sx.world = Mat4::from_translation(Vec3::new(48., 1.8, -80.)) * Mat4::from_rotation_y(1.17);
        ax.world = sx.world * Mat4::from_scale(Vec3::new(look.width, look.height, look.width));
        let initial = skin(&ax);
        let mut centers = [Vec3::ZERO; 2];
        for (side, route) in [Route::Vaginal, Route::Anal].into_iter().enumerate() {
            let entry = if side == 0 { 4 } else { 3 };
            let session = Session::direct(code, entry, route, &look.model, &Habits::default())?;
            for t in [0., 0.3, 0.6, 1.] {
                sample(&mut ax, entry, t);
                sample(&mut sx, entry, t);
                pair.update(&gpu.queue, &mut ax, &mut sx, session.pulse(0., t), 1.);
                if t == 0. {
                    assert!(skin(&ax) == initial, "{code}: opening before contact");
                }
                if t == 1. {
                    assert!(skin(&ax) != initial, "{code}: no response on {route:?}");
                }
            }
            for (clip, t) in [(7, 0.25), (10, 0.1), (10, 0.72), (15, 0.38)] {
                sample(&mut ax, clip, t);
                sample(&mut sx, clip, t);
                let pulse = Session::direct(code, clip, route, &look.model, &Habits::default())?.pulse(0., t);
                pair.update(&gpu.queue, &mut ax, &mut sx, pulse, 1.);
                let root = sx.rig.matrices[pair.sweep.root];
                let (target, normal, _) = pair.shapes[side].frame(&ax, root.inverse());
                let deviation = miss(&pair, &sx, target);
                assert!(deviation < 0.045, "{code} #{clip} {route:?}: {deviation}");
                worst = worst.max(deviation);
                if clip != 7 {
                    continue;
                }
                let frozen = skin(&ax);
                pair.update(&gpu.queue, &mut ax, &mut sx, pulse, 1.);
                assert!(frozen == skin(&ax), "paused mesh drifted");
                let focus = root.transform_point3(target);
                centers[side] = focus;
                let eye = focus + root.transform_vector3(normal) * 2.9 + Vec3::X * 0.17;
                let camera = Camera { eye, focus, hour: 12., fov: 36., inside: true };
                gpu.draw_posed(&camera, &mut [&mut ax, &mut sx]);
                let frame = gpu.snapshot()?;
                assert!(frame.pixels().filter(|p| p.0[..3] != camera.clear_rgb()).count() > 1500);
                // Same pose, camera and lighting; isolate the local surface change.
                if code == "p40" {
                    gpu.draw_posed(&camera, &mut [&mut ax]);
                    let fit = gpu.snapshot()?;
                    // Same opening, pose, camera and light: the local relief
                    // itself must be visible, not just the large shape key.
                    let (_, weight, tilt, _) = pair.applied.unwrap();
                    pair.shapes[side].apply(&gpu.queue, &mut ax, weight, tilt, 0.);
                    gpu.draw_posed(&camera, &mut [&mut ax]);
                    let unrolled = gpu.snapshot()?;
                    let relief = fit.pixels().zip(unrolled.pixels())
                        .filter(|(a,b)| (0..3).any(|i| a[i].abs_diff(b[i]) > 5)).count();
                    assert!(relief > 30, "{model} {route:?}: unresolved relief ({relief} pixels)");
                    pair.update(&gpu.queue, &mut ax, &mut sx, pulse, 0.);
                    gpu.draw_posed(&camera, &mut [&mut ax]);
                    let rest = gpu.snapshot()?;
                    let coverage = fit
                        .pixels()
                        .zip(rest.pixels())
                        .filter(|(a, b)| (0..3).any(|i| a[i].abs_diff(b[i]) > 6))
                        .count();
                    assert!(coverage > 100, "no visible {route:?} deformation: {coverage}");
                    println!("{model} {code} {route:?} changed pixels: {coverage}, relief: {relief}");
                }
            }
            let leave = if code.starts_with('p') {
                40
            } else if side == 0 {
                27
            } else {
                26
            };
            for t in [0.35, 0.7, 1.] {
                sample(&mut ax, leave, t);
                sample(&mut sx, leave, t);
                pair.update(
                    &gpu.queue,
                    &mut ax,
                    &mut sx,
                    Pulse { code, clip: leave, progress: t, route: Some(route), ..Default::default() },
                    1.,
                );
            }
            assert!(skin(&ax) == initial, "{code} {route:?}: incomplete reset");
        }
        assert!(centers[0].distance(centers[1]) > 0.35, "merged targets for {code}");
    }
    println!("{} models × 10 banks × 2 routes; maximum centerline error {worst:.5} model units",models.len());
    Ok(())
}
