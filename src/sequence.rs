//! A small transition graph between steady animation poses. Clip numbers refer
//! to the two local locomotion banks; no allocation in the render loop.
#[derive(Clone,Copy,Debug,Default)]
pub struct Route {
    pub target:usize,
    stages:[usize;10],
    cursor:usize,
    count:usize,
}
fn at_desk(id: usize) -> bool {
    matches!(id, 358..=363 | 365 | 431 | 436 | 441 | 446)
}

/// AX only: seated loops and the bridges to and from them.
pub fn desk_motion(id: usize) -> bool {
    matches!(id, 357..=367 | 430..=432 | 435..=437 | 440..=442 | 445..=447)
}

// Each edge joins two *loop* poses. The reverse clips are separately
// authored (not the same frames played backwards). AX and SX reuse IDs.
const FLOOR: [usize; 4] = [313, 315, 324, 333];
const SEAT: [usize; 3] = [6, 8, 310];
fn gesture(id: usize) -> bool { matches!(id, 474 | 477 | 480 | 483 | 486) }

impl Route {
    fn along(&mut self, from: usize, to: usize, poses: &[usize], forward: &[usize], backward: &[usize]) -> bool {
        let index = |id| poses.iter().position(|&p| p == id);
        let (Some(a), Some(b)) = (index(from), index(to)) else { return false };
        if a < b {
            for &clip in &forward[a..b] { self.add(clip); }
        } else {
            for &clip in backward[b..a].iter().rev() { self.add(clip); }
        }
        true
    }

    // Finish only the bridge being displayed, discarding obsolete later
    // steps. This handles rapid sit/recline/stand inputs without looping an
    // entry or blending from an unrelated bank's same-numbered clip.
    pub(crate) fn retarget(self, target: usize, resident: bool) -> Option<Self> {
        if resident {
            if let Some(route) = self.retarget_desk(target) { return Some(route); }
        }
        let current = self.current()?;
        let supported = |id| id == 1 || if resident {
            FLOOR.contains(&id) || SEAT.contains(&id) || gesture(id) || matches!(id,335|338|341)
        } else { matches!(id,6|8|302|305) };
        if !supported(target) || !supported(self.target) { return None; }
        let end = match (resident, current) {
            (_, 5|9) | (true,11) => 6,
            (_, 7) | (true,311) => 8,
            (_, 10|14) | (true,12|319|475|478|481|484|487) | (false,11|303) => 1,
            (true,309) => 310,
            (true,13|312|318) => 313,
            (true,314|317) => 315,
            (true,316|343) => 324,
            (true,328|336|339|342) => 333,
            (true,334|337|340|473|476|479|482|485) => current+1,
            (false,13|301|306) => 302,
            (false,304) => 305,
            _ => return None,
        };
        let mut route = Self { target, ..Self::default() };
        route.add(current);
        let mut tail = Self::between(end, target, resident);
        while let Some(id) = tail.next() { route.add(id); }
        Some(route)
    }

    fn add(&mut self,n:usize){self.stages[self.count]=n;self.count+=1;}
    pub fn next(&mut self)->Option<usize>{
        if self.cursor==self.count{return None}
        let id=self.stages[self.cursor];self.cursor+=1;Some(id)
    }
    pub fn current(&self)->Option<usize>{self.stages.get(self.cursor).copied().filter(|_|self.cursor<self.count)}

    /// Keep the part of a desk action that is already on screen. The clock
    /// retains its progress because the new route begins with the same clip.
    /// A different walking destination must not cut off the stand-up.
    pub(crate) fn retarget_desk(self, target: usize) -> Option<Self> {
        let compatible = |id| matches!(id, 1..=3 | 301..=304 | 307) || at_desk(id) || gesture(id);
        if !compatible(self.target) || !compatible(target) { return None; }
        let current = self.current()?;
        let end_pose = match current {
            357 | 366 | 432 | 437 | 442 | 447 => 358, // sitting upright
            364 => 365,                              // leaning back
            367 => 1,                                // standing
            430 | 435 | 440 | 445 => current + 1,    // ready to eat
            _ => return None,
        };
        let mut route = Self { target, ..Self::default() };
        route.add(current);
        let mut tail = Self::between(end_pose, target, true);
        while let Some(id) = tail.next() {
            route.add(id);
        }
        Some(route)
    }

    pub fn between(from:usize,to:usize,resident:bool)->Self{
        let mut r=Self{target:to,..Default::default()};
        if from==to{return r}
        let sleep=|id|matches!(id,333|335|338|341);
        if same_hand_route(from, to){return r}
        if resident {
            if r.along(from,to,&FLOOR,&[314,316,328],&[318,317,343])
                || r.along(from,to,&SEAT,&[7,309],&[9,311]) {return r}
            if gesture(from){r.add(from+1);}
            if matches!(from,313|315|324){
                r.along(from,313,&FLOOR,&[314,316,328],&[318,317,343]);
                r.add(319);
            }
            if from==310 {r.add(311);r.add(11);r.add(12);}
        }
        // Return to the common torso pose before turning to the other side.
        if resident && sleep(from){
            match from{335=>r.add(336),338=>r.add(339),341=>r.add(342),_=>{}}
            if !sleep(to){
                // AX 14 ends seated. Use the complete authored sit-up,
                // kneel and stand chain instead of blending straight to idle.
                for id in [343,317,318,319]{r.add(id);}
            }
        }else if resident && at_desk(from){
            match from{431|436|441|446=>r.add(from+1),365=>r.add(366),_=>{}}
            if !at_desk(to){r.add(367);}
        }else{
            match from{
                8=>{r.add(if to==6{9}else{11});if resident && to!=6{r.add(12);}},
                6 if to!=8=>r.add(10),16=>r.add(17),122|124|125=>r.add(128),123|126|127=>r.add(129),
                302 if !resident=>r.add(if to==305{304}else{303}),
                305 if !resident=>r.add(if to==302{306}else{14}),
                322 if resident=>r.add(323),383 if resident=>r.add(384),401 if resident=>r.add(402),_=>{}
            }
        }
        if resident {
            if gesture(to){r.add(to-1);}
            if matches!(to,313|315|324){
                r.add(312);
                r.along(313,to,&FLOOR,&[314,316,328],&[318,317,343]);
            }
            if to==310 {r.add(5);r.add(7);r.add(309);}
        }
        if resident && from==408 {r.add(409);}
        if resident && to==408 {r.add(407);}
        if resident && sleep(to){
            if !sleep(from){for id in [13,314,316,328]{r.add(id);}}
            match to{335=>r.add(334),338=>r.add(337),341=>r.add(340),_=>{}}
        }else if resident && at_desk(to){
            if !at_desk(from){r.add(357);}
            match to{431|436|441|446=>r.add(to-1),365=>r.add(364),_=>{}}
        }else{
            match to{
                6 if from!=8=>r.add(5),8=>{if from!=6{r.add(5);}r.add(7);},
                16=>r.add(15),122|124|125=>r.add(120),123|126|127=>r.add(121),
                302 if !resident && from!=305=>r.add(301),305 if !resident && from!=302=>{r.add(13);r.add(304);},
                322 if resident=>r.add(321),383 if resident=>r.add(382),401 if resident=>r.add(400),_=>{}
            }
        }
        r
    }
}
pub fn same_hand_route(a:usize,b:usize)->bool {
    matches!((a,b),(122|124|125,122|124|125)|(123|126|127,123|126|127))
}
#[cfg(test)]
mod tests{
    use super::*;
    fn path(a:usize,b:usize,npc:bool)->Vec<usize>{let mut r=Route::between(a,b,npc);std::iter::from_fn(||r.next()).collect()}
    #[test]
    fn posture_bridges_use_the_correct_bank(){
        assert_eq!(path(1,436,true),[357,435]);assert_eq!(path(436,1,true),[437,367]);
        assert_eq!(path(335,341,true),[336,340]);assert_eq!(path(338,431,true),[339,343,317,318,319,357,430]);
        assert_eq!(path(8,1,true),[11,12]);assert_eq!(path(8,1,false),[11]);
        assert_eq!(path(1,305,false),[13,304]);assert_eq!(path(305,1,false),[14]);
        assert_eq!(path(1,333,true),[13,314,316,328]);assert_eq!(path(333,1,true),[343,317,318,319]);
        assert!(path(124,125,true).is_empty());
    }

    fn remainder(mut route: Route, target: usize) -> Vec<usize> {
        route = route.retarget_desk(target).unwrap();
        assert_eq!(route.target, target);
        std::iter::from_fn(|| route.next()).collect()
    }

    #[test]
    fn desk_entry_keeps_the_seat_and_drops_obsolete_actions() {
        let entry = Route::between(1, 436, true);
        assert_eq!(remainder(entry, 360), [357]);
        assert_eq!(remainder(entry, 441), [357, 440]);
        assert_eq!(remainder(entry, 1), [357, 367]);
        assert_eq!(remainder(Route::between(1, 360, true), 361), [357]);
        assert_eq!(remainder(Route::between(1, 359, true), 363), [357]);
        assert!(path(360, 359, true).is_empty());
        assert!(path(361, 360, true).is_empty());
    }

    #[test]
    fn desk_meals_finish_the_current_gesture_before_switching() {
        for meal in [431, 436, 441, 446] {
            let mut entry = Route::between(1, meal, true);
            assert_eq!(entry.next(), Some(357));
            assert_eq!(remainder(entry, 1), [meal - 1, meal + 1, 367]);
            assert_eq!(remainder(entry, 359), [meal - 1, meal + 1]);
            let mut exit = Route::between(meal, 1, true);
            assert_eq!(remainder(exit, 360), [meal + 1]);
            assert_eq!(remainder(exit, meal), [meal + 1, meal - 1]);
            assert_eq!(exit.next(), Some(meal + 1));
            assert_eq!(remainder(exit, meal), [367, 357, meal - 1]);
        }
    }

    #[test]
    fn desk_retarget_is_bounded_and_stands_before_walking() {
        let poses = [1, 2, 3, 301, 302, 303, 304, 307, 358, 359, 360, 361, 362, 363, 365, 431, 436, 441, 446];
        for from in poses {
            for to in poses {
                let mut route = Route::between(from, to, true);
                while let Some(current) = route.current() {
                    for target in poses {
                        let resumed = remainder(route, target);
                        assert_eq!(resumed[0], current);
                        assert!(resumed.len() <= 3);
                    }
                    assert_eq!(remainder(route, 2).last(), Some(&367));
                    assert_eq!(remainder(route, 307).last(), Some(&367));
                    route.next();
                }
            }
        }
        assert!(Route::between(1, 6, true).retarget_desk(359).is_none());
        assert!(Route::between(1, 360, false).retarget_desk(359).is_none());
    }
}

#[cfg(test)]
mod posture_tests {
    use super::*;
    fn collect(mut route: Route) -> Vec<usize> {
        std::iter::from_fn(||route.next()).collect()
    }
    #[test]
    fn floor_and_side_lean_use_directional_bridges() {
        let path = |a,b|collect(Route::between(a,b,true));
        assert_eq!(path(1,324), [312,314,316]);
        assert_eq!(path(324,1), [317,318,319]);
        assert_eq!(path(313,333), [314,316,328]);
        assert_eq!(path(333,313), [343,317,318]);
        assert_eq!(path(1,310), [5,7,309]);
        assert_eq!(path(310,1), [311,11,12]);
        assert_eq!(path(310,6), [311,9]);
        assert_eq!(collect(Route::between(302,305,false)), [304]);
        assert_eq!(collect(Route::between(305,302,false)), [306]);
        assert!(path(302,305).is_empty());
        for id in [474,477,480,483,486] {
            assert_eq!(path(1,id),[id-1]);
            assert_eq!(path(id,1),[id+1]);
        }
    }
    #[test]
    fn retarget_keeps_only_the_current_step_and_a_valid_tail() {
        let mut r=Route::between(1,324,true);
        assert_eq!(collect(r.retarget(1,true).unwrap()),[312,319]);
        r.next();
        assert_eq!(collect(r.retarget(333,true).unwrap()),[314,316,328]);
        let r=Route::between(302,305,false);
        assert_eq!(collect(r.retarget(302,false).unwrap()),[304,306]);
        assert!(r.retarget(2,false).is_none());
        let poses=[1,6,8,310,313,315,324,333,335,338,341,474,477,480,483,486];
        for a in poses { for b in poses {
            let mut route=Route::between(a,b,true);
            while let Some(id)=route.current(){
                for target in poses {
                    let r=route.retarget(target,true).unwrap();
                    assert_eq!(r.current(),Some(id));
                    assert_eq!(r.target,target);
                }
                route.next();
            }
        }}
    }
}
