//! Independent test runner for Windows when the main executable is in use.
//! Shared source, no copy of the game logic. Never start a second live world.
#[path = "../src/stage.rs"] mod stage;
#[path = "../src/compat.rs"] mod compat;
#[path = "../src/tour.rs"] mod tour;
#[path = "../src/pair_check.rs"] mod pair_check;
#[path = "../src/app.rs"] mod app;
use rgsn3::{library::Library,Result,error};
use std::path::Path;
fn main()->Result<()>{
    let root=std::env::var("RGSN3_ROOT").ok().filter(|s|!s.trim().is_empty())
        .or_else(||std::fs::read_to_string("resources.txt").ok().map(|x|x.trim().trim_matches('"').to_owned()).filter(|s|!s.is_empty()))
        .or_else(||Path::new("data").join(rgsn3::library::LST).is_file().then(||"data".into()))
        .unwrap_or_else(||rgsn3::DEFAULT_ROOT.into());
    let lib=Library::open(Path::new(&root))?;
    match std::env::args().nth(1).as_deref(){
        Some("--full")=>{
            rgsn3::play_check::run(&lib)?;
            rgsn3::audit::run(&lib)?;
            rgsn3::motions::audit(&lib)?;
            app::actions::check(&lib)?;
            pair_check::run(&lib)?;
            tour::run(&lib,false)?;
            tour::run(&lib,true)?;
            compat::run(&lib)?;
            app::launch(lib,true)
        }
        Some("--deck-check")=>app::actions::check(&lib),
        Some("--pairs")=>pair_check::run(&lib),
        Some("--smoke")=>app::launch(lib,true),
        Some("--compat")=>compat::run(&lib),
        Some("--reports")=>{rgsn3::motions::audit(&lib)?;rgsn3::audit::run(&lib)},
        Some("--maps")=>{tour::run(&lib,false)?;tour::run(&lib,true)},
        _=>Err(error("choose --full, --reports, --deck-check, --pairs, --smoke, --compat or --maps")),
    }
}
