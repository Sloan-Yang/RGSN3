//! Exercise the actual timing of both XA tracks. No fixture animations or
//! game saves are created by these checks.
use super::game;
use crate::{links,link_graph::{Event,Machine,Stage},motions::{Banks,Source},rhythm::{Session,Control,Route},Result};
use std::collections::BTreeMap;

fn open(code:&str,slot:usize,route:Route)->Result<Session>{
    Session::direct(code,slot,route,"adult-01",&Default::default())
}

#[test]
#[ignore="requires the local JS3 installation"]
fn releases_and_route_specific_separation_across_all_partner_poses()->Result<()>{
    let (lib,_)=game();
    let mut poses=0;
    for (code,source) in links::table(lib)?{
        if !code.starts_with(['p','q']){continue}
        poses+=1;
        let p=code.starts_with('p');
        let banks=source.load(lib)?;
        let starts:&[usize]=if p{&[6,7,10,11,15,16,26,32,33]}else{&[7,10,11,14,15,22]};
        for (route,leave) in [(Route::Vaginal,if p{42}else{27}),(Route::Anal,if p{41}else{26})]{
            assert!(!open(&code,1,route)?.allows(Control::Release{external:false}));
            for &slot in starts{
                let mut clean=open(&code,slot,route)?;
                clean.control(Control::Withdraw)?;
                assert_eq!(clean.graph().sequence().nth(1),Some(leave));
                for _ in 0..100{
                    assert!(clean.advance(0.05,&banks)?.is_none());
                    assert!(clean.pulse(0.05,0.).spill.is_none());
                    if clean.ready(){break}
                }
                assert!(clean.choosing() && clean.route().is_none() && clean.peaks()==(0,0));
                for external in [false,true]{
                    let mut s=open(&code,slot,route)?;
                    s.control(Control::Release{external})?;
                    assert!(!s.allows(Control::Release{external:!external}));
                    s.advance(0.,&banks)?;
                    assert_eq!(s.peaks(),(0,0));
                    let cue=match (p,external){(true,true)=>30,(true,false) if slot>=32=>38,(true,false)=>24,(false,true)=>leave,(false,false)=>20};
                    let mut remote=None;
                    for frame in 0..1500{
                        remote=s.advance(0.05,&banks)?;
                        let sample=s.pulse(0.05,s.graph().progress(&banks)?);
                        assert_eq!(sample.male_peak,frame==0,"{code}/{slot}/{route:?}");
                        if frame==0{
                            assert_eq!((sample.clip,sample.external,sample.male,sample.route),(cue,external,1.,Some(route)));
                            assert_eq!(s.retained(),(!external).then_some(route));
                            assert!(!s.pulse(0.,0.).male_peak);
                        }
                        assert_eq!(sample.spill,None);
                        if remote.is_some() || s.ready(){break}
                    }
                    assert_eq!(s.peaks(),(0,1));
                    if external{
                        if p{assert!(matches!(remote,Some(Event::Remote{stage:Stage::After,..})));}
                        else{assert!(s.choosing() && s.route().is_none());}
                        continue
                    }
                    assert!(s.ready() && s.graph().stage()==Stage::After && s.route()==Some(route));
                    s.control(Control::Withdraw)?;
                    let mut flows=0;
                    for _ in 0..100{
                        assert!(s.advance(0.05,&banks)?.is_none());
                        let sample=s.pulse(0.05,0.);
                        if sample.spill.is_some(){
                            assert_eq!((sample.spill,sample.clip),(Some(route),leave));
                            assert!(s.pulse(0.,0.).spill.is_none());
                            flows+=1;
                        }
                        assert!(!sample.male_peak);
                        if s.ready(){break}
                    }
                    assert_eq!(flows,1,"{code}/{slot}/{route:?}");
                    assert!(s.choosing() && s.retained().is_none() && s.route().is_none());
                }
            }
        }
    }
    assert_eq!(poses,10);
    Ok(())
}

fn settle(s:&mut Session,banks:&mut Banks,table:&BTreeMap<String,Source>)->Result<()>{
    for _ in 0..500{
        if s.ready(){return Ok(())}
        if let Some(event)=s.advance(0.05,banks)?{
            let Event::Remote{code,stage,intro}=event else{panic!("unexpected exit at {:?}",s.graph())};
            *banks=table[code].load(&game().0)?;
            s.arrive(Machine::arrive(code,stage,intro)?,false)?;
        }
    }
    panic!("did not settle at {:?}",s.graph());
}

#[test]
#[ignore="requires the local JS3 installation"]
fn one_step_at_a_time_in_both_directions_without_replaying_peaks()->Result<()>{
    let (lib,_)=game();
    let table=links::table(lib)?;
    use Stage::*;
    for (code,target) in [("a00","a50"),("f00","a50"),("f01","a50"),("a10","p10"),("a30","p30"),
        ("a40","p40"),("a50","p40"),("f40","q40"),("f50","q40"),("f51","q41"),("f70","q70"),("f90","q40")]{
        let mut s=open(code,1,Route::Anal)?;
        let mut banks=table[code].load(lib)?;
        s.control(s.next_step().unwrap())?;settle(&mut s,&mut banks,&table)?;
        assert_eq!((s.graph().code(),s.graph().stage(),s.route(),s.pace()),(target,Prepare,None,0.),"{code}");
        if target=="a50"{
            s.control(s.next_step().unwrap())?;settle(&mut s,&mut banks,&table)?;
            assert!(s.choosing() && s.graph().code()=="p40");
            assert!(s.previous_step()?);settle(&mut s,&mut banks,&table)?;
            assert_eq!((s.graph().code(),s.graph().stage()),("a50",Prepare));
        }
        assert!(s.previous_step()?);
        if target=="a50"{assert!(s.graph().rising());}
        settle(&mut s,&mut banks,&table)?;
        assert_eq!((s.graph().code(),s.graph().stage(),s.peaks()),(code,Wait,(0,0)));
    }
    for (code,source) in &table{
        if !code.starts_with(['p','q']){continue}
        let mut banks=source.load(lib)?;
        for route in [Route::Vaginal,Route::Anal]{
            let mut s=open(code,1,route)?;
            s.control(Control::Insert(route))?;settle(&mut s,&mut banks,&table)?;
            for expected in [Primary,Secondary]{
                s.control(s.next_step().unwrap())?;settle(&mut s,&mut banks,&table)?;
                assert_eq!((s.graph().stage(),s.route()),(expected,Some(route)));
            }
            for expected in [Primary,Wait,Prepare]{
                assert!(s.previous_step()?);settle(&mut s,&mut banks,&table)?;
                assert_eq!((s.graph().stage(),s.route()),(expected,(expected!=Prepare).then_some(route)));
            }
            assert_eq!(s.peaks(),(0,0));
        }
    }
    Ok(())
}
