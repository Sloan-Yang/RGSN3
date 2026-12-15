//! Session-only paired motion. AX and SX use the same clip IDs, but their
//! frame offsets differ. One clock drives both actors, including transitions.
use crate::nav::{forward, horizontal, Anchor, Kind, Nav};
use crate::world::{Activity, Atlas, Person, World};
use glam::Vec3;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Embrace {
    Front,
    Behind,
    Invited,
    Offered,
    Seated,
    FacingSeat,
    FacingSeatAlt,
    BedFront,
    BedReply,
    WashBack,
    WashFront,
    TogetherSoak,
    ArmRest,
    SideRest,
}

impl Embrace {
    pub fn seated(self) -> bool {
        matches!(self, Self::Seated | Self::FacingSeat | Self::FacingSeatAlt)
    }
    pub fn facing_seat(self) -> bool {
        matches!(self,Self::FacingSeat | Self::FacingSeatAlt)
    }
    pub fn bed_pair(self)->bool{matches!(self,Self::BedFront|Self::BedReply)}
    pub fn bath(self)->bool{matches!(self,Self::WashBack|Self::WashFront|Self::TogetherSoak)}
    pub fn alternate_exit(self)->bool{self.seated() || self.bed_pair() || self.bath()}
    fn response(self) -> Option<Self> {
        match self {
            Self::Front => Some(Self::Invited),
            Self::Invited | Self::Offered => Some(Self::Front),
            Self::Seated => Some(Self::FacingSeat),
            Self::FacingSeat => Some(Self::FacingSeatAlt),
            Self::FacingSeatAlt => Some(Self::Seated),
            Self::BedFront => Some(Self::BedReply),
            Self::BedReply => Some(Self::BedFront),
            _ => None,
        }
    }
    pub fn resting(self) -> bool {
        matches!(self, Self::ArmRest | Self::SideRest)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Approach {
    Hug(Embrace),
    Accept,
    Hand,
}

#[derive(Clone, Copy, Default, Debug)]
pub struct HandLink {
    pub other_leads: bool,
    origin: Vec3,
    seconds: f32,
    stride: f32,
}

impl HandLink {
    pub fn new(origin: Vec3, other_leads: bool) -> Self {
        Self { origin, other_leads, ..Default::default() }
    }

    pub fn clip(self, activity: Activity) -> usize {
        match (self.other_leads, activity) {
            (false, Activity::Walk) => 124,
            (false, Activity::Run) => 125,
            (false, _) => 122,
            (true, Activity::Walk) => 126,
            (true, Activity::Run) => 127,
            (true, _) => 123,
        }
    }

    pub fn progress(self) -> f32 {
        let t = (self.seconds * if self.other_leads { 3. } else { 1.5 }).min(1.);
        t * t * (3. - 2. * t)
    }

    pub fn position(&mut self, p: &Person, width: f32, dt: f32) -> Vec3 {
        self.seconds += dt;
        let running = p.activity == Activity::Run;
        self.stride = (self.stride + if running { dt * 5.5 } else { -dt * 5.5 }).clamp(0., 1.);
        // Separation of the two palm anchors in AX/SX, in player space.
        let along = if self.other_leads { 5.22 + 2.43 * self.stride }
            else { -4.35 - 2.59 * self.stride };
        let side = -2.65 - 2.58 * width;
        let offset = forward(p.yaw) * along
            + forward(p.yaw + std::f32::consts::FRAC_PI_2) * side;
        let t = self.progress();
        if t >= 1. { return p.pos + offset; }
        let from = horizontal(self.origin);
        let start = crate::nav::yaw(from);
        let angle = crate::nav::yaw(offset) - start;
        let dir = forward(start + angle.sin().atan2(angle.cos()) * t);
        p.pos + dir * (from.length() * (1. - t) + offset.length() * t)
    }
}

impl Approach {
    pub fn between(player: &Person, other: &Person) -> Self {
        let to_other = horizontal(other.pos - player.pos).normalize_or_zero();
        let direction = forward(other.yaw);
        let along = to_other.dot(direction);
        if along > 0.60 {
            Self::Hug(Embrace::Behind)
        } else if along.abs() < 0.48 && forward(player.yaw).dot(direction) > 0.6 {
            Self::Hand
        } else {
            Self::Hug(Embrace::Front)
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Accept => "接受拥抱",
            Self::Hug(Embrace::Behind) => "背后拥抱",
            Self::Hug(Embrace::Seated) => "并肩依偎",
            Self::Hug(Embrace::FacingSeat|Embrace::FacingSeatAlt)=>"面对面相拥",
            Self::Hug(Embrace::BedFront|Embrace::BedReply)=>"床边相伴",
            Self::Hug(Embrace::WashFront|Embrace::WashBack)=>"一起洗漱",
            Self::Hug(Embrace::TogetherSoak)=>"一起泡澡",
            Self::Hug(_) => "拥抱",
            Self::Hand => "牵手",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Phase { Enter, Hold, Lean, Kiss, Return, Exit, ExitKiss, LieDown }

#[derive(Clone, Copy, Debug)]
struct Clip(usize, f32);

// Durations in seconds. Keep the existing standing approach and short exits,
// use the paired banks' own timings for the middle of each sequence.
const FRONT: [Clip; 7] = [
    Clip(101, 0.35), Clip(102, 1.), Clip(103, 20./30.), Clip(104, 1.),
    Clip(105, 20./30.), Clip(106, 0.8), Clip(107, 0.8),
];
const INVITED: [Clip; 7] = [
    Clip(156, 0.35), Clip(150, 0.8), Clip(151, 0.8), Clip(152, 40./30.),
    Clip(153, 0.8), Clip(154, 1.), Clip(155, 0.8),
];
const BEHIND: [Clip; 3] = [Clip(108, 0.35), Clip(109, 1.), Clip(110, 1.)];
const SEATED: [Clip; 7] = [
    Clip(166, 1.), Clip(167, 40./30.), Clip(168, 28./30.), Clip(169, 2.8),
    Clip(170, 28./30.), Clip(173, 1.), Clip(174, 26./30.),
];
// The two facing-seat poses start with the player seated. AX walks up
// from the front. Exit 182/183 or 191/192 leaves SX seated again.
const FACING: [Clip; 7] = [
    Clip(175, 40./30.), Clip(176, 20./30.), Clip(177, 20./30.), Clip(178, 40./30.),
    Clip(179, 20./30.), Clip(182, 40./30.), Clip(183, 40./30.),
];
const FACING_ALT: [Clip; 7] = [
    Clip(184, 40./30.), Clip(185, 20./30.), Clip(186, 20./30.), Clip(187, 40./30.),
    Clip(188, 20./30.), Clip(191, 40./30.), Clip(192, 40./30.),
];
const BED_FRONT:[Clip;7]=[
    Clip(111,40./30.),Clip(112,20./30.),Clip(113,20./30.),Clip(114,40./30.),
    Clip(115,20./30.),Clip(116,40./30.),Clip(117,40./30.),
];
const BED_REPLY:[Clip;7]=[
    Clip(157,40./30.),Clip(158,20./30.),Clip(159,20./30.),Clip(160,40./30.),
    Clip(161,20./30.),Clip(162,40./30.),Clip(163,40./30.),
];
const WASH_BACK:[Clip;4]=[Clip(138,20./30.),Clip(139,40./30.),Clip(140,20./30.),Clip(144,1.)];
const WASH_FRONT:[Clip;4]=[Clip(141,20./30.),Clip(142,40./30.),Clip(143,20./30.),Clip(145,1.)];
const SOAK:[Clip;4]=[Clip(146,20./30.),Clip(147,20./30.),Clip(148,20./30.),Clip(149,40./30.)];
const ARM_REST: [Clip; 4] = [Clip(130, 1.), Clip(131, 1.), Clip(132, 100./30.), Clip(133, 100./30.)];
const SIDE_REST: [Clip; 4] = [Clip(134, 1.), Clip(135, 1.), Clip(136, 100./30.), Clip(137, 100./30.)];

pub fn paired_clips() -> impl Iterator<Item = usize> {
    FRONT.iter().chain(&INVITED).chain(&BEHIND).chain(&SEATED)
        .chain(&FACING).chain(&FACING_ALT).chain(&ARM_REST).chain(&SIDE_REST)
        .chain(&BED_FRONT).chain(&BED_REPLY).chain(&WASH_BACK).chain(&WASH_FRONT).chain(&SOAK)
        .map(|clip| clip.0).chain([118,119,164,165,171,172,180,181,189,190,193])
}

#[derive(Debug, Clone, Copy)]
pub struct Hug {
    pub partner: usize,
    pub kind: Embrace,
    phase: Phase,
    seconds: f32,
    queued: bool,
    kissed: bool,
    rewinding: bool,
    pub(crate) take_hand: Option<bool>,
    // One response per uninterrupted kiss. A new deliberate kiss rearms it.
    next_pose: Option<(Embrace, bool)>,
    contacted: bool,
    pub(crate) intimate: bool,
    /// The resident was already awake and lying down before the approach.
    pub reclining: bool,
    side_seat: bool,
    responding: bool,
    responded: bool,
    stand_together: bool,
}

#[derive(Default)]
pub(crate) struct Changes {
    pub contact: bool,
    pub kiss: bool,
    pub done: bool,
}

impl Hug {
    pub fn new(partner: usize, kind: Embrace) -> Self {
        let phase = if kind.resting() { Phase::LieDown } else { Phase::Enter };
        Self { partner, kind, phase, seconds: 0., queued: false, kissed: false, rewinding: false, take_hand: None,
            next_pose:None, contacted:false, intimate:false, reclining:false, side_seat:kind==Embrace::Seated, responding:false, responded:false, stand_together:false }
    }
    pub(crate) fn from_recline(partner:usize)->Self{
        Self{reclining:true,..Self::new(partner,Embrace::BedFront)}
    }
    pub fn bed_front_gap(width:f32)->f32{
        4.42-6.88*(width-1.)
    }

    fn clip(self) -> Clip {
        if self.kind.bath(){
            let row=match self.kind{Embrace::WashBack=>&WASH_BACK,Embrace::WashFront=>&WASH_FRONT,_=>&SOAK};
            return row[match self.phase{Phase::Enter=>0,Phase::Hold=>1,_ if self.stand_together=>3,_=>2}]
        }
        if self.stand_together {
            let first=match self.kind {Embrace::BedFront=>118,Embrace::BedReply=>164,Embrace::FacingSeat=>180,Embrace::FacingSeatAlt=>189,_=>171};
            return Clip(first+usize::from(self.phase==Phase::ExitKiss),40./30.);
        }
        match self.kind {
            Embrace::ArmRest | Embrace::SideRest => {
                let row = if self.kind == Embrace::ArmRest { &ARM_REST } else { &SIDE_REST };
                match self.phase {
                    Phase::LieDown => Clip(13, 34./30.),
                    Phase::Enter => row[0],
                    Phase::Hold => row[1],
                    Phase::Exit => row[2],
                    _ => row[3],
                }
            }
            Embrace::BedFront=>BED_FRONT[self.phase as usize],
            Embrace::BedReply=>BED_REPLY[self.phase as usize],
            Embrace::WashBack|Embrace::WashFront|Embrace::TogetherSoak=>unreachable!(),
            Embrace::Front => FRONT[self.phase as usize],
            Embrace::Offered if self.phase == Phase::Enter => Clip(193, 0.2),
            Embrace::Invited | Embrace::Offered => INVITED[self.phase as usize],
            Embrace::Seated => SEATED[self.phase as usize],
            Embrace::FacingSeat => FACING[self.phase as usize],
            Embrace::FacingSeatAlt => FACING_ALT[self.phase as usize],
            Embrace::Behind => BEHIND[match self.phase {
                Phase::Enter => 0,
                Phase::Hold => 1,
                _ => 2,
            }],
        }
    }

    pub fn pose(self) -> (usize, f32) {
        let Clip(id, duration) = self.clip();
        let t = self.seconds / duration;
        (id, if self.steady() { t.fract() } else { t.min(1.) })
    }

    pub fn steady(self) -> bool {
        matches!(self.phase, Phase::Hold | Phase::Kiss)
    }

    pub fn releasing(self) -> bool {
        self.rewinding || matches!(self.phase, Phase::Exit | Phase::ExitKiss)
    }

    pub fn suspend_auto_response(&mut self){self.responded=true;self.queued=false;}
    pub fn kissing(self) -> bool { self.phase==Phase::Kiss }
    pub fn kiss_progress(self,limit:f32)->Option<f32>{
        (self.kissing() && !self.responded && limit>0.).then(||(self.seconds/limit).clamp(0.,1.))
    }
    fn next_kind(self, reverse: bool) -> Option<Embrace> {
        use Embrace::*;
        match self.kind {
            WashBack => Some(WashFront),
            WashFront => Some(WashBack),
            // A single seat has no reserved neighbour. Never synthesize one
            // just because the last facing pose can normally cycle to it.
            FacingSeat if !self.side_seat => Some(FacingSeatAlt),
            FacingSeatAlt if !self.side_seat => Some(FacingSeat),
            Seated if reverse => Some(FacingSeatAlt),
            FacingSeatAlt if reverse => Some(FacingSeat),
            FacingSeat if reverse => Some(Seated),
            _ => self.kind.response(),
        }
    }
    pub fn can_change(self) -> bool { self.steady() && self.next_kind(false).is_some() }
    pub fn change_pose(&mut self, reverse: bool) -> Result<&'static str, &'static str> {
        if !self.steady() { return Err("请等当前过渡结束"); }
        let next = self.next_kind(reverse).ok_or("当前姿势没有可切换的分支")?;
        let kissing = self.kissing();
        self.next_pose = Some((next, kissing));
        self.responding = false;
        self.play(if kissing { Phase::ExitKiss } else { Phase::Exit });
        Ok("正在切换姿势")
    }
    pub fn continue_kiss(&mut self)->bool{
        self.kissing() && self.change_pose(false).is_ok()
    }
    pub(crate) fn with_seat(mut self, has_side: bool) -> Self {
        self.side_seat = has_side;
        self
    }
    pub fn rise_together(&mut self){
        if self.kind.alternate_exit() && self.steady(){self.release();self.stand_together=true;}
    }
    pub fn label(self) -> &'static str {
        if self.next_pose.is_some(){return "准备接续"}
        if self.responding{return "回应中"}
        if self.stand_together{return "起身中"}
        if self.rewinding { return "取消中"; }
        match self.phase {
            Phase::LieDown => "并排躺下",
            Phase::Enter => "靠近中",
            Phase::Hold => match self.kind {
                Embrace::Front => "拥抱",
                Embrace::Behind => "背后拥抱",
                Embrace::Invited | Embrace::Offered => "对方主动拥抱",
                Embrace::Seated => "并肩依偎",
                Embrace::FacingSeat => "面对面相拥",
                Embrace::FacingSeatAlt => "换姿相拥",
                Embrace::BedFront=>"俯身相伴",
                Embrace::BedReply=>"对方俯身相伴",
                Embrace::WashBack=>"背面洗漱",
                Embrace::WashFront=>"正面洗漱",
                Embrace::TogetherSoak=>"一起泡澡",
                Embrace::ArmRest => "枕臂休息",
                Embrace::SideRest => "侧身相拥",
            },
            Phase::Lean => "靠近中",
            Phase::Kiss => "亲吻",
            Phase::Return if self.kind == Embrace::Seated => "回到依偎",
            Phase::Return => "回到拥抱",
            Phase::Exit if self.kind.resting() => "起身中",
            Phase::ExitKiss if self.kind.resting() => "对方起身中",
            Phase::Exit | Phase::ExitKiss if self.take_hand.is_some() => "准备牵手",
            Phase::Exit | Phase::ExitKiss => "松开中",
        }
    }

    pub fn next_label(self) -> &'static str {
        if self.releasing() { "松开中" }
        else if self.queued { "已接续" }
        else if self.kind.resting() { "请她起身" }
        else if self.kind.bath() { "结束洗漱" }
        else if self.kind == Embrace::Behind { "松开" }
        else if matches!(self.phase, Phase::Lean | Phase::Kiss) {
            if self.kind == Embrace::Seated { "回到依偎" } else { "回到拥抱" }
        }
        else { "亲吻" }
    }

    pub fn weight(self) -> f32 {
        if self.phase == Phase::LieDown { return 0.; }
        let t = self.pose().1;
        let w = match self.phase {
            Phase::Enter => t,
            Phase::Exit | Phase::ExitKiss => 1. - t,
            _ => 1.,
        };
        w * w * (3. - 2. * w)
    }

    pub fn kiss_weight(self) -> f32 {
        if self.kind.resting() { return 0.; }
        match self.phase {
            Phase::Kiss => 1.,
            Phase::Lean => self.pose().1,
            Phase::Return | Phase::ExitKiss => 1. - self.pose().1,
            _ => 0.,
        }
    }

    fn play(&mut self, next: Phase) {
        self.phase = next;
        self.seconds = 0.;
        self.queued = false;
    }

    /// One input can be buffered while approaching or changing pose. Repeated
    /// mouse events cannot skip a bridge or restart an exit.
    pub fn advance(&mut self) {
        if self.releasing() { return; }
        self.responding=false;
        if self.phase==Phase::Hold || self.phase==Phase::Return{self.responded=false;}
        match self.phase {
            Phase::LieDown | Phase::Enter | Phase::Lean | Phase::Return => self.queued = true,
            Phase::Hold if self.kind.resting() => self.play(Phase::ExitKiss),
            Phase::Hold if self.kind == Embrace::Behind || self.kind.bath() => self.release(),
            Phase::Hold => self.play(Phase::Lean),
            Phase::Kiss => self.play(Phase::Return),
            Phase::Exit | Phase::ExitKiss => (),
        }
    }

    pub fn release(&mut self) {
        self.next_pose=None;
        self.responding=false;
        if self.releasing() { return; }
        if matches!(self.phase, Phase::LieDown | Phase::Enter | Phase::Lean | Phase::Return) {
            // An exit begins at full contact. Cancelling halfway through an
            // approach instead retraces exactly the frames already sampled.
            self.rewinding = true;
            self.queued = false;
            return;
        }
        let phase = if self.kiss_weight() >= 0.5 { Phase::ExitKiss } else { Phase::Exit };
        self.play(phase);
    }

    #[cfg(test)]
    pub(crate) fn tick(&mut self, dt: f32) -> Changes {self.step(dt,3.)}

    fn step(&mut self, dt: f32, limit:f32) -> Changes {
        let mut changed = Changes::default();
        let mut dt = dt;
        while self.rewinding {
            if dt < self.seconds {
                self.seconds -= dt;
                return changed;
            }
            dt -= self.seconds;
            self.seconds = 0.;
            // Retrace a partial bridge back to its source. Unlike an ordinary
            // forward transition, this must not award the destination event.
            match self.phase {
                Phase::Enter if self.kind.resting() => {
                    self.play(Phase::LieDown);
                    self.seconds = self.clip().1;
                }
                Phase::Lean | Phase::Return => {
                    let exit = if self.phase == Phase::Lean { Phase::Exit } else { Phase::ExitKiss };
                    self.rewinding = false;
                    self.play(exit);
                }
                _ => {
                    changed.done = true;
                    return changed;
                }
            }
        }
        self.seconds += dt;
        loop {
            if self.steady() {
                if self.kind == Embrace::Behind && self.seconds >= 2. {
                    let remainder = self.seconds - 2.;
                    self.release();
                    self.seconds = remainder;
                    continue;
                }
                if self.phase==Phase::Kiss && !self.responded && limit>0. {
                    if self.seconds>=limit {
                        let carry=self.seconds-limit;
                        if self.continue_kiss(){self.seconds=carry;continue}
                    }
                    // Do not wrap the hold clock when the animation loops.
                    break;
                }
                if self.phase==Phase::Hold && self.responding {
                    if self.seconds<0.72{break}
                    let carry=self.seconds-0.72;
                    self.play(Phase::Lean);self.seconds=carry;continue
                }
                if self.kind != Embrace::Behind { self.seconds %= self.clip().1; }
                break;
            }
            let duration = self.clip().1;
            if self.seconds < duration { break; }
            let remainder = self.seconds - duration;
            if self.phase == Phase::LieDown {
                self.phase = Phase::Enter;
                self.seconds = remainder;
                continue;
            }
            if let Some((next, resume_kiss))=self.next_pose.take(){
                self.kind=next;self.responding=resume_kiss;self.responded=resume_kiss;
                self.play(Phase::Enter);self.seconds=remainder;continue
            }
            let next = match self.phase {
                Phase::Enter => { changed.contact |= !self.contacted; self.contacted=true; Phase::Hold },
                Phase::Lean => {
                    changed.kiss |= !self.kissed;
                    self.responding=false;
                    self.kissed = true;
                    Phase::Kiss
                }
                Phase::Return => Phase::Hold,
                _ => { changed.done = true; self.seconds = duration; break; },
            };
            let queued = self.queued;
            self.play(next);
            if queued { self.advance(); }
            self.seconds = remainder;
        }
        changed
    }
}

/// Paired seats in the original JS3AP tables are named *_s and *_a with
/// a shared stem. Only use same-facing, side-by-side pairs within reach.
pub fn companion_seat<'a>(nav: &'a Nav, seat: &Anchor) -> Option<&'a Anchor> {
    let stem = seat.name.strip_suffix("_s")?;
    if seat.kind != Kind::Chair { return None; }
    let front = forward(seat.yaw);
    nav.anchors.iter().find(|a| {
        let delta = a.pos - seat.pos;
        let side = delta.dot(Vec3::Y.cross(front));
        a.kind == Kind::Chair && a.name.strip_suffix("_a") == Some(stem)
            && (3.5..7.5).contains(&side) && delta.dot(front).abs() < 1.6
            && delta.y.abs() < 1. && front.dot(forward(a.yaw)) > 0.97
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkedExit {
    StandBoth,
    PlayerSit,
    PlayerRest,
    PlayerStandNpcRest,
}

impl World {
    /// Commit the result of an authored extended-bank exit. Cancellation does
    /// not call this method: it restores the original base `Hug` instead.
    pub fn finish_linked(&mut self, exit: LinkedExit) {
        let Some(h) = self.hug.take() else { return; };
        if let Some(n)=self.residents.get_mut(h.partner){n.redress();}
        self.hands = None;
        self.social.invite = None;
        // A standing pair can lower to the floor via A50 without ever
        // occupying a bed. A floor exit must not start sleep or reserve a bed.
        let on_bed=self.player.activity==Activity::Rest || !h.reclining && h.kind.bed_pair() || h.kind.resting();
        let rest=if on_bed{Activity::Rest}else{Activity::FloorLie};
        if exit != LinkedExit::PlayerStandNpcRest {
            if let Some(n) = self.residents.get_mut(h.partner) {
                n.redirect();
                n.delay = 1.;
            }
        }
        match exit {
            LinkedExit::StandBoth => self.player.stand(),
            LinkedExit::PlayerSit => {
                if !matches!(self.player.activity, Activity::Sit | Activity::Lean) {
                    self.player.activity = Activity::Sit;
                }
            }
            LinkedExit::PlayerRest => self.player.activity = rest,
            LinkedExit::PlayerStandNpcRest => {
                self.player.stand();
                if let Some(n) = self.residents.get_mut(h.partner) {
                    // Keep the occupied bed and its original return position.
                    // Clearing a task must not move the resident back to the floor.
                    n.path.clear();n.task=None;n.called=false;n.following=false;
                    n.reaction=None;n.trip_seconds=0.;n.stuck=0.;n.delay=1.;
                    if !on_bed && !h.reclining{n.who.stand();}
                    n.who.activity=if h.reclining{Activity::FloorLie}else{rest};
                    n.until = self.minutes + 8.;
                }
            }
        }
    }

    /// Explicit invitation from the bed menu. Don't wake an occupied
    /// neighbour or use an unrelated bed on the other side of a wall.
    pub fn rest_seat<'a>(&self, i: usize, kind: Embrace, atlas: &'a Atlas, r: &crate::world::Rules)
        -> Result<&'a Anchor, String>
    {
        let p = &self.player;
        if !(kind.resting() || kind.bed_pair()) || p.activity != Activity::Rest || self.hug.is_some() {
            return Err("先在有并排位置的床边按 F".into());
        }
        let n = self.residents.get(i).ok_or("请先选择住户")?;
        if !n.who.can_date_player(p){return Err("可以一起用餐或散步".into())}
        if n.who.activity.fixed() || !self.in_reach(atlas,r,i) {
            return Err("请让空闲的住户先走到床边".into());
        }
        let nav = &atlas.maps[&p.area];
        let base = nav.anchors.iter().find(|a| a.kind == Kind::Bed && a.pos.distance(p.pos)<0.1)
            .ok_or("当前位置没有床位标记")?;
        let stem = |name: &str| name.trim_end_matches("_l").trim_end_matches("_r").to_owned();
        let group = stem(&base.name);
        let dir = forward(base.yaw);
        let sign = if matches!(kind,Embrace::ArmRest|Embrace::BedFront){ 1. } else { -1. };
        let book = crate::life::Reservations::snapshot(self,atlas);
        nav.anchors.iter().find(|other| {
            let d = other.pos - base.pos;
            other.kind == Kind::Bed && stem(&other.name)==group && d.y.abs()<0.8
                && d.dot(dir).abs()<1. && (3.8..6.4).contains(&(d.dot(Vec3::Y.cross(dir))*sign))
                && dir.dot(forward(other.yaw))>0.97 && !book.busy(p.area,other.pos,Some(i))
        }).ok_or_else(|| "这一侧没有空闲的相邻床位".into())
    }

    pub(crate) fn start_side_rest(&mut self, i: usize, kind: Embrace, atlas: &Atlas,
        rules: &crate::world::Rules) -> Result<(),String>
    {
        let seat = self.rest_seat(i,kind,atlas,rules)?;
        let n = &mut self.residents[i];
        n.redirect();
        n.called=false;
        n.following=false;
        n.who.use_anchor(seat,Activity::Rest);
        n.until=self.minutes+8.;
        self.selected=i;
        self.hands=None;
        self.social.invite=None;
        self.hug=Some(Hug::new(i,kind));
        Ok(())
    }

    pub(crate) fn start_bath(&mut self,i:usize,kind:Embrace,atlas:&Atlas,r:&crate::world::Rules)->Result<(),String>{
        let p=&self.player;
        let nav=atlas.maps.get(&p.area).ok_or("地图不可用")?;
        let soak=kind==Embrace::TogetherSoak;
        let anchor=nav.anchors.iter().any(|a|a.pos.distance(p.pos)<0.1 && if soak{
            a.kind==Kind::Bath && a.name.contains("yubune")
        }else{a.kind==Kind::Chair});
        if !anchor || !nav.anchors.iter().any(|a|a.kind==Kind::Bath)
            || (soak && p.activity!=Activity::Soak) || (!soak && p.activity!=Activity::Sit){return Err("请先坐在浴室椅子上或进入浴池".into())}
        if !self.in_reach(atlas,r,i) || self.residents[i].who.activity.fixed(){return Err("请让空闲的住户先走近".into())}
        let n=&mut self.residents[i];
        n.redirect();n.called=false;n.following=false;n.delay=1.;
        self.selected=i;self.hands=None;self.social.invite=None;self.hug=Some(Hug::new(i,kind));Ok(())
    }

    pub fn seated_partner(&self, atlas: &Atlas) -> Option<usize> {
        let p = &self.player;
        if !matches!(p.activity, Activity::Sit | Activity::Lean) { return None; }
        let nav = atlas.maps.get(&p.area)?;
        let seat = nav.anchors.iter().find(|a| a.kind == Kind::Chair && a.pos.distance(p.pos) < 0.1 &&
            a.name.ends_with("_s"))?;
        let other = companion_seat(nav, seat)?;
        self.residents.iter().position(|n| n.who.can_date_player(p) && n.who.area == p.area && n.who.pos.distance(other.pos) < 0.1 &&
            matches!(n.who.activity, Activity::Sit | Activity::Lean | Activity::SideLean))
    }

    /// Uncommitted bed entries temporarily occupy both anchors. Walking away
    /// or opening a menu must release them, just like cancelling with J.
    pub fn interrupt_pair(&mut self) {
        let Some(h) = self.hug.take() else { return };
        if h.reclining {
            self.player.stand();
            if let Some(n)=self.residents.get_mut(h.partner){n.until=self.minutes+8.;}
            return
        }
        if (h.kind.resting() || h.kind.bed_pair()) && matches!(h.phase, Phase::LieDown | Phase::Enter) {
            self.player.stand();
            if let Some(n) = self.residents.get_mut(h.partner).filter(|n| n.who.area == self.player.area) {
                n.redirect();
            }
        }
    }

    pub(crate) fn tick_hug(&mut self, moving: bool, dt: f32, rules: &crate::world::Rules) {
        let Some(h) = &mut self.hug else { return };
        if moving || self.residents.get(h.partner).is_none_or(|n| n.who.area != self.player.area) {
            self.interrupt_pair();
            return;
        }
        let changes = h.step(dt,rules.social.kiss_hold_seconds);
        let n = &mut self.residents[h.partner];
        // Award only the first completed hold and the first completed kiss,
        // regardless of how many times the player loops the same sequence.
        if changes.contact {
            n.friendship = (n.friendship + rules.social.friend_gain).min(rules.max_stat);
            n.affection = (n.affection + rules.social.friend_gain).min(rules.max_stat);
            if n.habits.tidy && !h.kind.bath(){n.needs.hygiene=(n.needs.hygiene+12.).min(100.);}
        }
        if changes.kiss { n.affection = (n.affection + rules.social.friend_gain).min(rules.max_stat); }
        let seated = h.kind.seated();
        let contact = if h.kind.bath(){"一起洗漱"} else if h.kind.bed_pair(){"在床边相伴"} else if seated { "并肩依偎了一会儿" } else if h.kind.resting() {
            "并排休息了一会儿"
        } else { "拥抱了一会儿" };
        for (happened, action) in [(changes.contact, contact), (changes.kiss, "亲吻了彼此")] {
            if happened {
                let line = format!("和{}{action}", n.who.name);
                n.remember(line.clone());
                self.social.record(self.minutes, line);
            }
        }
        if changes.done {
            if h.kind.bath(){
                n.redirect();n.delay=1.;
                if !h.rewinding{
                    n.needs.hygiene=0.;
                    n.who.marks=Default::default();
                    self.player.marks=Default::default();
                }
                if h.stand_together{self.player.stand();}
            }else if h.kind.bed_pair(){
                let player_stays=(h.kind==Embrace::BedReply)!=h.stand_together;
                if h.rewinding || !player_stays{self.player.stand();}
                let resident_stays=if h.rewinding{h.reclining}else{!player_stays};
                if resident_stays{n.until=self.minutes+8.;}else{n.redirect();n.delay=1.;}
            }else if h.phase == Phase::LieDown && h.rewinding {
                n.redirect();
                self.player.stand();
            } else if h.kind.resting() {
                if h.phase == Phase::ExitKiss {
                    n.redirect();
                    n.delay=1.;
                } else {
                    self.player.stand();
                    n.until=self.minutes+8.;
                }
            }
            if seated && h.stand_together {
                self.player.stand();n.redirect();n.delay=1.;
            } else if seated && !h.rewinding {
                // AX 173/174 stands up; SX ends seated, ready for F to stand.
                n.redirect();
                n.delay = 1.;
                self.player.activity = Activity::Sit;
            }
            let (i, hand) = (h.partner, h.take_hand);
            self.hug = None;
            if let Some(lead) = hand { self.link_hands(i, lead); }
        }
    }
}
