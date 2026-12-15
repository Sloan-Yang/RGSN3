//! In-world rest poses. Make room for both sets of limbs before sitting,
//! preserving the original standing locations for a release or interruption.
use crate::{
    error,
    nav::{Nav,forward,horizontal},
    world::{Activity, Atlas, Interact, Mood, Npc, Rules, Temper, World},
    Result,
};

use glam::Vec3;

/// Occupied bands along local +Z, measured at the head, torso and feet of the
/// two XA rigs. Test only on pose changes, never per frame.
#[derive(Clone,Copy)]
pub enum FloorPose { Sit, Stretch, Lie, Pair, StandingPair }

impl FloorPose {
    pub fn fits(self,nav:&Nav,root:Vec3,angle:f32,scale:f32)->bool{
        let (bands,height):(&[(f32,f32)],f32)=match self{
            Self::Sit=>(&[(0.,3.4),(2.6,4.2)],10.),
            Self::Stretch=>(&[(0.,3.),(4.,2.2),(8.5,2.1)],8.),
            Self::Lie=>(&[(-6.6,2.1),(-3.,2.6),(0.,2.5),(4.,2.3),(8.8,2.2)],4.),
            Self::Pair=>(&[(-6.8,2.4),(-3.,4.2),(0.,5.2),(4.,4.2),(8.6,2.5)],12.),
            Self::StandingPair=>(&[(0.,2.85),(3.8,3.),(5.4,2.)],19.),
        };
        let dir=forward(angle);
        let flat=|p:Vec3|nav.floors.is_empty() || nav.floor(p).is_some_and(|h|(h-root.y).abs()<0.47);
        bands.iter().all(|&(along,r)|{
            let centre=root+dir*(along*scale);
            let side=Vec3::Y.cross(dir)*(r*scale*0.76);
            nav.body_clear(centre,r*scale,height) && flat(centre) && flat(centre+side) && flat(centre-side)
        })
    }
}

fn floor_facing(nav:&Nav,pos:Vec3,angle:f32,pose:FloorPose,other:Option<(&Npc,FloorPose)>)->Result<f32>{
    let step=std::f32::consts::FRAC_PI_8;
    // Preserve both origins. A paired turn must still put the two bodies
    // side by side, rather than pointing their legs through one another.
    for turn in [0,1,-1,2,-2,3,-3,4,-4,5,-5,6,-6,7,-7,8]{
        let a=angle+step*(turn as f32);
        if let Some((n,other_pose))=other{
            let across=(n.who.pos-pos).dot(Vec3::Y.cross(forward(a))).abs();
            let clearance=if matches!(pose,FloorPose::Lie){2.55+2.55*n.look.width}else{4.2+3.3*n.look.width};
            if across<clearance || !other_pose.fits(nav,n.who.pos,a,n.look.width){continue}
        }
        if pose.fits(nav,pos,a,1.){return Ok(a)}
    }
    Err(error("周围没有足够平坦的空间，请远离墙角、家具或台阶"))
}

// Standing at conversational distance is too close for crossed knees. On
// invitation, reserve space for the whole cycle if possible. Only consider
// small displacements on the same continuous floor, never across furniture.
fn floor_pair(nav:&Nav,p:Vec3,n:&Npc,facing:Vec3)->Result<(Vec3,Vec3,f32)>{
    let delta=horizontal(n.who.pos-p);
    let width=n.look.width;
    let gap=4.35+4.25*width;
    let axis=delta.normalize();
    let spread=axis*((gap-delta.length()).max(0.)*0.5);
    let mut seated=None;
    let on_floor=|from:Vec3,to:Vec3|from.distance_squared(to)<7.5*7.5
        && (from.y-to.y).abs()<0.47 && nav.walk_clear(from,to);
    for distance in [0.,2.,4.,6.]{
        for offset in 0..if distance==0.{1}else{8}{
            let angle=std::f32::consts::FRAC_PI_4*offset as f32;
            let shift=(facing*angle.cos()+axis*angle.sin())*distance;
            let a=nav.ground(p-spread+shift);
            let b=nav.ground(n.who.pos+spread+shift);
            if !on_floor(p,a) || !on_floor(n.who.pos,b){continue}
            for heading in [facing,-facing]{
                let yaw=crate::nav::yaw(heading);
                if !FloorPose::Sit.fits(nav,a,yaw,1.) || !FloorPose::Sit.fits(nav,b,yaw,width){continue}
                let pose=(a,b,yaw);
                if FloorPose::Lie.fits(nav,a,yaw,1.) && FloorPose::Lie.fits(nav,b,yaw,width)
                    && FloorPose::Stretch.fits(nav,b,yaw,width){return Ok(pose)}
                seated.get_or_insert(pose);
            }
        }
    }
    seated.ok_or_else(||error("周围没有足够两人坐下的空间，请离开墙角或家具"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reaction {
    Glad,
    Upset,
    Sad,
    Cheerful,
    Shy,
}

impl Reaction {
    pub fn clip(self) -> usize {
        match self {
            Self::Glad => 474,
            Self::Upset => 477,
            Self::Sad => 480,
            Self::Cheerful => 483,
            Self::Shy => 486,
        }
    }
}

impl Npc {
    /// Keep a reply's gesture stable even if the interaction changes a stat
    /// across the mood threshold. A loaded save never replays an old gesture.
    pub(crate) fn react(&mut self, action: Interact, rules: &Rules) {
        use Reaction::*;
        self.reaction = Some(match action {
            Interact::Gift => Glad,
            _ if self.mood(rules) == Mood::Jealous => Upset,
            _ if self.needs.fatigue > 70. || self.needs.hunger > 70. => Sad,
            _ if self.temper == Temper::Reserved || self.habits.shy => Shy,
            _ if self.temper == Temper::Active || self.habits.sociable => Cheerful,
            _ => Glad,
        });
    }
}

impl Activity {
    pub fn on_floor(self) -> bool {
        matches!(
            self,
            Self::Crouch | Self::FloorSit | Self::Stretch | Self::FloorLie
        )
    }

    pub fn desk(self) -> bool {
        matches!(
            self,
            Self::Read
                | Self::Write
                | Self::Piano
                | Self::ChinRest
                | Self::DeskNap
                | Self::DeskLean
        )
    }
}

impl World {
    pub fn sit_on_floor(&mut self, atlas:&Atlas) -> Result<String> {
        if self.player.activity.fixed() || self.hug.is_some() || self.hands.is_some() {
            return Err(error("请先结束当前动作"));
        }
        let p=&mut self.player;
        p.yaw=floor_facing(&atlas.maps[&p.area],p.pos,p.yaw,FloorPose::Sit,None)?;
        self.social.invite = None;
        self.player.activity = Activity::FloorSit;
        Ok("席地坐下 · Z 躺下，F 起身".into())
    }

    pub fn invite_floor(&mut self, atlas: &Atlas, rules: &Rules) -> Result<String> {
        let i = self.selected;
        let p = &self.player;
        if self.hug.is_some()
            || self.floor_partner.is_some()
            || (p.activity.fixed() && !p.activity.on_floor())
        {
            return Err(error("请先结束当前动作"));
        }
        if !self.in_reach(atlas, rules, i) {
            return Err(error("请走近同层、无遮挡的住户"));
        }
        let n = &self.residents[i];
        if n.who.activity.fixed() || n.needs.bladder >= 76. {
            return Err(error("对方正在忙，请稍后再试"));
        }
        let delta = n.who.pos - p.pos;
        if delta.y.abs() > 1. || horizontal(delta).length() < 3.5 {
            return Err(error("请在平地上稍微拉开距离"));
        }
        // Sit alongside each other, perpendicular to the line between the
        // two people, so their legs extend in the same direction.
        let mut facing = glam::Vec3::Y.cross(horizontal(delta)).normalize();
        if facing.dot(crate::nav::forward(p.yaw)) < 0. {
            facing = -facing;
        }
        let (mine,guest,yaw)=floor_pair(&atlas.maps[&p.area],p.pos,n,facing)?;
        self.hands = None;
        self.social.invite = None;
        self.floor_partner = Some(i);
        self.player.return_to.get_or_insert(self.player.pos);
        self.player.pos=mine;
        self.player.activity = Activity::FloorSit;
        self.player.yaw = yaw;
        let n = &mut self.residents[i];
        n.redirect();
        n.following = false;
        n.called = false;
        n.who.return_to=Some(n.who.pos);
        n.who.pos=guest;
        n.who.yaw = yaw;
        n.who.activity = Activity::Crouch;
        n.until = self.minutes + 45.;
        Ok(format!("和{}席地休息 · Z 换姿，F 起身", n.who.name))
    }

    pub(crate) fn end_floor(&mut self) {
        if let Some(i) = self.floor_partner.take() {
            if let Some(n) = self
                .residents
                .get_mut(i)
                .filter(|n| n.who.activity.on_floor())
            {
                n.redirect();
                n.delay = 3.;
            }
        }
    }

    pub(crate) fn update_floor(&mut self, moving: bool) {
        if let Some(i) = self.floor_partner {
            let valid = !moving
                && self.player.activity.on_floor()
                && self.residents.get(i).is_some_and(|n| {
                    n.who.area == self.player.area
                        && n.who.activity.on_floor()
                        && n.until > self.minutes
                });
            if !valid {
                self.end_floor();
            }
        }
    }

    /// Z / Shift+Z. The player's bank has sitting and lying, but no crouch
    /// or extended-leg loop. Keep the sitting pose through those two steps.
    pub fn change_posture(&mut self, atlas:&Atlas, reverse: bool) -> Result<String> {
        use Activity::*;
        if let Some(h) = &mut self.hug {
            return h.change_pose(reverse).map(str::to_owned).map_err(error);
        }
        let p = &mut self.player;
        if p.activity.on_floor() {
            if let Some(n) = self
                .floor_partner
                .and_then(|i| self.residents.get_mut(i))
                .filter(|n| n.who.activity.on_floor())
            {
                let poses = [Crouch, FloorSit, Stretch, FloorLie];
                let index = poses.iter().position(|&a| a == n.who.activity).unwrap();
                let next = poses[(index + if reverse { 3 } else { 1 }) % 4];
                let pose=match next{FloorLie=>FloorPose::Lie,Stretch=>FloorPose::Stretch,_=>FloorPose::Sit};
                let mine=if next==FloorLie{FloorPose::Lie}else{FloorPose::Sit};
                let heading=floor_facing(&atlas.maps[&p.area],p.pos,p.yaw,mine,Some((n,pose)))?;
                p.yaw=heading;n.who.yaw=heading;
                n.who.activity = next;
                n.until = self.minutes + 45.;
                p.activity = if next == FloorLie { FloorLie } else { FloorSit };
                return Ok(format!("{} · {}", n.who.name, next.label()));
            }
            let sit=p.activity==FloorLie;
            let pose=if sit{FloorPose::Sit}else{FloorPose::Lie};
            p.yaw=floor_facing(&atlas.maps[&p.area],p.pos,p.yaw,pose,None)?;
            p.activity=if sit{FloorSit}else{FloorLie};
        } else {
            p.activity = match p.activity {
                Sit => Lean,
                Lean => Sit,
                _ => return Err(error("先坐下、席地休息或进入双人动作")),
            };
        }
        Ok(p.activity.label().to_owned())
    }
}
