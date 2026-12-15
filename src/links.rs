//! Extended actor-bank registry. Clip semantics live in `link_graph`; the same
//! slot number means different things in each file and each bank family.
use crate::{duet::{Embrace,Hug},library::Library,link_graph,motions::{Source,Banks},error,Result};
use std::collections::BTreeMap;

#[derive(Clone)]
pub struct Link{
    pub code:String,
    pub source:Source,
    pub intro:usize,
}

pub fn table(lib:&Library)->Result<BTreeMap<String,Source>>{
    let mut out=BTreeMap::new();
    for row in lib.table("js04_00_00.lst")?{
        if row.len()<19{continue}
        let code=row[18].trim().to_ascii_lowercase();
        let pack=row[2].to_ascii_lowercase();
        let ax=row[3].to_ascii_lowercase();let sx=row[4].to_ascii_lowercase();
        if code.is_empty() || !lib.pack(&pack).is_ok_and(|a|a.has(&ax)&&a.has(&sx)){continue}
        out.insert(code.clone(),Source{pack,resident:Some(ax),player:Some(sx),label:code.to_ascii_uppercase(),base:false});
    }
    Ok(out)
}

/// The first entry is the normal doorway. Variants without a matching life
/// state are explicit selections only. P #9 is a start, never an entrance.
pub fn routes(h:Hug)->&'static [(&'static str,usize)]{
    if !h.steady(){return &[]}
    use Embrace::*;
    match h.kind{
        Front if h.kissing()=>&[("a00",42)],
        Invited|Offered if h.kissing()=>&[("f00",28),("f01",28)],
        Behind=>&[("a10",42)],
        BedFront if h.kissing()=>&[("a40",42)],
        BedReply if h.kissing()=>&[("f40",28)],
        BedReply=>&[("q40",36),("q41",36)],
        FacingSeat=>&[("q80",36)],FacingSeatAlt=>&[("q70",36)],
        Seated=>&[("f70",29),("q70",37),("q80",37),("a30",43),("f70",28)],
        ArmRest|SideRest=>&[("a50",44),("f50",29),("f51",29),("f90",29),("q40",37),("q41",37),
            ("a50",42),("a50",43),("f50",28),("f51",28),("f90",28)],
        _=>&[],
    }
}

pub fn can_lie_down(h:Hug)->bool{
    h.steady() && h.kissing() && matches!(h.kind,Embrace::Front|Embrace::Invited|Embrace::Offered)
}

impl Link{
    pub fn find(sources:&BTreeMap<String,Source>,code:&str,intro:usize)->Result<Self>{
        let source=sources.get(code).cloned().ok_or_else(||error(format!("缺少动作组 {code}")))?;
        // Validate the family before a window or GPU object is created.
        link_graph::Machine::enter(code,intro)?;
        Ok(Self{code:code.into(),source,intro})
    }
    pub fn machine(&self)->Result<link_graph::Machine>{link_graph::Machine::enter(&self.code,self.intro)}
    pub fn manual(&self)->bool{
        matches!((self.code.as_str(),self.intro),("a30",43)|("a50",42|43)|("f50"|"f51"|"f70"|"f90",28))
    }
    pub fn duration(banks:&Banks,slot:usize)->Result<f32>{link_graph::clip_duration(banks,slot)}
    pub fn validate(&self,banks:&Banks)->Result<usize>{
        Self::duration(banks,self.intro)?;
        link_graph::validate(&self.code,banks)
    }
}
