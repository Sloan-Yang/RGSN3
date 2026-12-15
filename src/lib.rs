// The desktop binary owns these modules in native builds. An engine host uses
// the same interaction and pose code, without linking eframe or its GPU device.
#[cfg(not(feature = "native"))]
extern crate self as rgsn3;
#[cfg(not(feature = "native"))]
pub mod app;
#[cfg(not(feature = "native"))]
mod stage;

pub mod io;
pub mod pp;
pub mod xx;
pub mod xa;
pub mod rig;
pub mod cloth;
pub mod sequence;
pub mod posture;
pub mod expression;
pub mod scene;
pub mod topology;
mod fitting;
pub mod fx;
pub mod gpu;
pub mod nav;
pub mod world;
pub mod family;
pub mod content_policy;
pub mod spar;
pub mod ground;
pub mod intimacy;
pub mod social;
pub mod pair;
pub mod duet;
pub mod triggers;
pub mod play_check;
pub mod links;
pub mod link_graph;
pub mod rhythm;
pub mod link_effects;
pub mod motions;
pub mod profile;
pub mod schedule;
pub mod life;
pub mod events;
pub mod store;
pub mod audio;
pub mod audit;
#[cfg(test)]
mod checks;
pub mod legacy;
pub mod library;

pub type Result<T> = std::result::Result<T,Box<dyn std::error::Error+Send+Sync>>;

pub fn error(s:impl Into<String>)->Box<dyn std::error::Error+Send+Sync>{
    s.into().into()
}

#[cfg(windows)]
pub const DEFAULT_ROOT:&str=r"D:\Game\AI3_xp_2\rgsn3";
#[cfg(not(windows))]
pub const DEFAULT_ROOT:&str="/mnt/d/Game/AI3_xp_2/rgsn3";
