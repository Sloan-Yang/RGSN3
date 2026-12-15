//! The LSTs define groups and takes, not a beat map. Map graph edges and the
//! live rhythm to those takes; never queue a previous beat behind a new one.
use super::{subtitles, Envelope, Library, Playing, Sounds, World};
use crate::rhythm::{Pulse, Route};
use rodio::{source::Buffered, Decoder, Sink, Source};
use std::{collections::BTreeMap, io::Cursor};

type Samples = Buffered<Decoder<Cursor<Vec<u8>>>>;

// Buffered shares the decoded frames between the sink and the mouth clock.
// The two cursors release old frames as they advance. Some takes last 30 s;
// decoding them up front (or stopping the envelope at 15 s) is noticeable.
pub(super) struct Stream {
    samples: Samples,
    window: usize,
    frame: usize,
    pub(super) level: f32,
}

impl Stream {
    fn new(samples: Samples) -> Option<Self> {
        let window = (samples.sample_rate() as usize * samples.channels() as usize / 25).max(1);
        let mut stream = Self { samples, window, frame: 0, level: 0. };
        stream.advance(0.).then_some(stream)
    }

    pub(super) fn advance(&mut self, elapsed: f32) -> bool {
        let frame = (elapsed * 25.) as usize;
        while self.frame <= frame {
            let mut sum = 0.;
            let mut n = 0;
            for sample in self.samples.by_ref().take(self.window) {
                sum += (sample as f32 / 32768.).powi(2);
                n += 1;
            }
            if n == 0 { return false; }
            self.level = ((sum / n as f32).sqrt() * 8.).min(1.);
            self.frame += 1;
        }
        true
    }
}

// Match both columns, not the compacted index: js01_08_00 marks the other
// installed rows as 少女/少年. Do not change the everyday dialogue selection.
fn adult(voices: &[(String, String)], index: u8) -> Option<&(String, String)> {
    let allowed = |(key, pack): &(String, String)| matches!((key.as_str(), pack.as_str()),
        ("t", "js3_00_05_03.pp") | ("u", "js3_00_05_04.pp") | ("n", "js3_00_05_02.pp") |
        ("v", "js3_00_05_05.pp") | ("y", "js3_00_05_10.pp") | ("s", "js3_00_05_11.pp"));
    voices.get(index as usize).filter(|row| allowed(row)).or_else(|| {
        ["t", "u"].into_iter().find_map(|key| voices.iter().find(|row| row.0 == key && allowed(row)))
    })
}

// js05_00_nn, zero-based take row, file column after the two control fields.
// Use only the shared non-dialogue families. ns/nr (12/13) are optional,
// absent for most voices and have no established paired phase here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Cue(usize, usize, usize);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase { Entry, Ready, Insert, Withdraw, Hold, React, Motion(usize), Rest, Build, After, Exit, Bridge }

fn phase(p: Pulse) -> Phase {
    use Phase::*;
    let key = (p.code.as_bytes().first().copied().unwrap_or_default(), p.clip);
    if p.active {
        if p.speed <= 0. { return Rest; }
        return Motion(match key {
            (b'p', 32 | 33) => 2,
            (b'a', 10 | 11) | (b'f', 9 | 10) | (b'p', 15 | 16) | (b'q', 14 | 15) => 1,
            _ => 0,
        });
    }
    match key {
        (b'a', 42..=46) | (b'f', 28 | 29) | (b'q', 36 | 37) => Entry,
        (b'a', 24 | 25) | (b'p' | b'q', 1 | 2) => Ready,
        (b'p', 3..=5) | (b'q', 3..=6) => Insert,
        (b'p', 20 | 21 | 40..=44) | (b'q', 25..=29) => Withdraw,
        (b'a', 1 | 2 | 48 | 51) | (b'f', 1 | 31) | (b'p', 6 | 7) | (b'q', 7) => Hold,
        (b'a', 3 | 20 | 26) | (b'f', 2 | 21) | (b'p', 8 | 28 | 52) | (b'q', 8 | 23) => React,
        (b'a', 15) | (b'f', 15 | 16) | (b'p', 22 | 23 | 36 | 37) | (b'q', 18 | 19) => Build,
        (b'a', 16..=19) | (b'f', 17..=20) | (b'p', 24..=27 | 30 | 38 | 39) | (b'q', 20..=22) => After,
        (b'a', 36..=41) | (b'f', 27) | (b'p', 50 | 51) | (b'q', 32..=35) => Exit,
        _ => Bridge,
    }
}

#[derive(Default)]
struct Events {
    cut: bool,
    voice: Option<Cue>,
    hit: Option<(u8, f32)>, // js00_03_01 row ID (one-based), relative gain
}

#[derive(Default)]
struct Score {
    last: Option<(&'static str, Phase, Option<Route>)>,
    voice_wait: f32,
    hit_wait: f32,
    take: usize,
    beat: usize,
    strength: usize,
    peak: bool,
}

impl Score {
    fn advance(&mut self, p: Pulse, busy: bool) -> Events {
        use Phase::*;
        let mut out = Events::default();
        if p.dt <= 0. { return out; }
        self.voice_wait -= p.dt;
        self.hit_wait -= p.dt;
        // The voice and effects run, but the frozen loop is neither a stop
        // nor a new entrance. A short voice must not restart on resume.
        if p.female_holding && !p.female_peak { return out; }
        let stage = phase(p);
        let key = (p.code, stage, p.route);
        let changed = self.last.is_none_or(|prev| prev.0 != p.code || prev.1 != stage ||
            matches!(stage, Motion(_)) && prev.2 != p.route);
        let bank = self.last.is_none_or(|prev| prev.0 != p.code);
        let stopped = self.last.is_some_and(|prev| matches!(prev.1, Motion(_)) && !matches!(stage, Motion(_)));
        if !p.female_holding || p.male_peak { self.last = Some(key); }
        let oral = p.code.starts_with('f');
        let anal = p.route == Some(Route::Anal);
        let t = self.take;
        let level = p.female.max(0.72 * p.resonance);
        let short = |group| Cue(1, group, t % 9); // several packs omit take 10
        let mut gap = 4. + (t % 3) as f32;

        // The animation may hold its final slot for many frames. Only a real
        // release edge, including an independent peak, starts a release cue.
        if p.female_peak || p.male_peak {
            let outside = p.external;
            self.peak = true;
            out.cut = true;
            out.voice = Some(if p.female_peak {
                Cue(4, (if anal { 6 } else { 2 }) + t % 2, 0)
            } else if oral {
                Cue(4, 0, 6 + t % 2)
            } else {
                Cue(4, t % 2, if anal || outside { 4 } else { 1 })
            });
            let id = if !p.male_peak { 16 } else if anal || oral || outside { 17 } else { 18 };
            out.hit = Some((id, 1.));
            gap = 2.5;
        } else {
            let recovering = p.female_recover || p.male_recover;
            self.peak &= busy && !bank && (recovering || stage == After) && !matches!(stage, Exit | Withdraw | Insert);
            out.cut = !self.peak && (bank || stopped || changed && matches!(stage, Entry | Insert | Withdraw | Motion(_) | Rest | Exit | React));
            let free = out.cut || !busy && self.voice_wait <= 0.;
            match stage {
                Motion(rung) => {
                    let intensity = ((level * 3. + p.speed * 0.36) as usize).max(rung).min(3);
                    let accent = intensity >= 2 && self.strength < 2 && !self.peak;
                    if (changed || p.beat) && (free || accent) {
                        out.cut |= accent;
                        self.strength = intensity;
                        let sustained = accent || t % 3 == 2;
                        out.voice = Some(if oral {
                            if !sustained { Cue(8, (t % 5) + 5 * rung, intensity.min(1)) }
                            else if p.code == "f90" { Cue(10, t % 2, rung) }
                            else if p.code == "f70" { Cue(11, 2 * intensity.min(2) + t % 2, rung) }
                            else if rung == 0 { Cue(7, 2 * intensity + t % 2, (t / 2) % 2) }
                            else { Cue(9, 2 * intensity + t % 2, t % 2) }
                        } else if p.code == "a00" {
                            if sustained { Cue(5, 2 * (1 - rung) + t % 2, intensity) }
                            else { Cue(6, t % 10, rung) }
                        } else {
                            let group = if anal { 6 + rung } else if p.route.is_some() { 2 + rung } else { rung };
                            if sustained { Cue(0, group * 6 + t % 6, intensity) } else { short(group) }
                        });
                        gap = (1.85 - 0.42 * p.speed - 0.2 * level).max(0.55);
                    }
                    if p.beat && self.hit_wait <= 0. && !self.peak {
                        let wet = (p.wet * 3.).min(2.) as u8;
                        let variant = (self.beat % 2) as u8;
                        let id = if oral { 10 + (wet + variant).min(2) }
                            else if p.code == "a00" { 13 + variant }
                            else if rung == 2 { 15 }
                            else { 3 + wet + (rung as u8) + variant };
                        out.hit = Some((id, (0.32 + 0.32 * p.wet + 0.12 * p.speed + 0.08 * p.male).min(1.)));
                        self.beat += 1;
                    }
                }
                Build if changed && !self.peak => {
                    out.cut = true;
                    out.voice = Some(if oral { Cue(8, t % 5, 1) } else { short(if anal { 8 } else { 4 }) });
                    out.hit = Some((15, 0.8));
                }
                Insert | Withdraw if changed => {
                    let row = if anal { 4 } else if level > 0.5 { 2 } else { 0 };
                    out.voice = Some(Cue(3, row + t % 2, if stage == Withdraw { 2 } else { usize::from(anal) }));
                    out.hit = Some((if stage == Insert { 8 } else { 9 }, 0.8 + 0.2 * p.wet));
                }
                Entry | React | Exit if changed => {
                    out.voice = Some(if oral { Cue(8, t % 5, 0) } else { short(usize::from(stage == React)) });
                    out.hit = Some((if stage == Exit { 2 } else { 1 }, 0.52));
                }
                Ready | Hold | After if free => {
                    out.voice = Some(if oral { Cue(8, 5 + t % 5, 0) }
                        else if stage == After || recovering { Cue(6, t % 10, 0) }
                        else { short(0) });
                }
                _ => {}
            }
        }
        if out.voice.is_some() { self.take += 1; self.voice_wait = gap; }
        if out.hit.is_some() { self.hit_wait = 0.16; }
        out
    }
}

struct Effect {
    pack: String,
    file: String,
    decoded: Option<Samples>,
}

#[derive(Default)]
struct Session {
    actor: (usize, u8),
    score: Score,
    counts: (u32, u32),
}

#[derive(Default)]
pub(super) struct Audio {
    groups: [Vec<Vec<String>>; 12],
    effects: BTreeMap<u8, Effect>,
    sink: Option<(Sink, f32)>,
    session: Option<Session>,
    kiss: Option<usize>,
}

impl Audio {
    pub(super) fn load(lib: &Library) -> Self {
        let mut audio = Self {
            groups: std::array::from_fn(|i| lib.table(&format!("js05_00_{i:02}.lst")).unwrap_or_default()),
            ..Self::default()
        };
        for row in lib.table("js00_03_01.lst").unwrap_or_default() {
            let [id, _, pack, file, ..] = row.as_slice() else { continue; };
            if !file.starts_with("hse") || !file.ends_with(".ogg") { continue; }
            if let Ok(id) = id.parse() {
                audio.effects.insert(id, Effect { pack: pack.clone(), file: file.clone(), decoded: None });
            }
        }
        audio
    }

    pub(super) fn mix(&self, volume: f32, paused: bool) {
        if let Some((sink, gain)) = &self.sink {
            sink.set_volume(volume.clamp(0., 1.) * gain);
            if paused { sink.pause(); } else { sink.play(); }
        }
    }
}

impl Sounds {
    fn native_voice(&mut self, lib: &Library, w: &World, who: usize, cue: Cue) -> Option<()> {
        let n = w.residents.get(who)?;
        let (prefix, pack) = adult(&self.voices, n.voice)?;
        let Cue(group, row, col) = cue;
        let name = self.paired.groups.get(group)?.get(row)?.get(col + 2)?;
        let stem = name.strip_suffix(".ogg")?;
        if !stem.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') { return None; }
        let file = format!("{prefix}{name}");
        let samples = Decoder::new(Cursor::new(lib.bytes(pack, &file).ok()?)).ok()?.buffered();
        let stream = Stream::new(samples.clone())?;
        let lines = std::fs::read(lib.data.join("SUBS").join(format!("{file}.txt")))
            .map(|data| subtitles(&data)).unwrap_or_default();
        if let Some(d) = &mut self.device { d.speak(samples); }
        self.speech = Some(Playing { who, name: n.who.name.clone(), lines, elapsed: 0., energy: Envelope::Native(stream) });
        Some(())
    }

    fn hit(&mut self, lib: &Library, (id, gain): (u8, f32), volume: f32) -> Option<()> {
        let effect = self.paired.effects.get_mut(&id)?;
        // Keep the head cursor only for the small, frequently reused HSEs.
        if effect.decoded.is_none() {
            let bytes = lib.bytes(&effect.pack, &effect.file).ok()?;
            let src = Decoder::new(Cursor::new(bytes)).ok()?.buffered();
            src.clone().next()?;
            effect.decoded = Some(src);
        }
        if let Some(d) = &self.device {
            let sink = Sink::try_new(&d.handle).ok()?;
            sink.set_volume(volume.clamp(0., 1.) * gain);
            sink.append(effect.decoded.as_ref()?.clone());
            self.paired.sink = Some((sink, gain));
        }
        Some(())
    }

    pub(super) fn tick_kiss(&mut self, lib: &Library, w: &World, volume: f32) {
        let kiss = w.hug.filter(|h| h.kissing()).map(|h| h.partner);
        if kiss == self.paired.kiss { return; }
        self.paired.kiss = kiss;
        self.paired.sink = None;
        if matches!(self.speech.as_ref().map(|s| &s.energy), Some(Envelope::Native(_))) { self.end_speech(); }
        if let Some(who) = kiss {
            if self.speech.is_none() { let _ = self.native_voice(lib, w, who, Cue(2, 0, 0)); }
            let _ = self.hit(lib, (13, 0.45), volume);
        }
    }

    pub fn tick_link(&mut self, lib: &Library, w: &World, partner: usize, pulse: Pulse, volumes: [f32; 3]) {
        let Some(n) = w.residents.get(partner).filter(|n| n.who.area == w.player.area) else {
            self.end_link();
            return;
        };
        let actor = (partner, n.voice);
        if self.paired.session.as_ref().is_none_or(|s| s.actor != actor) {
            self.end_speech();
            self.paired.sink = None;
            self.paired.session = Some(Session { actor, ..Session::default() });
            // Cancel can restore exactly this kiss; that is not a new onset.
            self.paired.kiss = w.hug.filter(|h| h.kissing()).map(|h| h.partner);
        }
        self.mix(lib, w, volumes, pulse.dt <= 0.);
        if pulse.dt <= 0. { return; }
        if self.speech.as_mut().is_some_and(|s| !s.advance(pulse.dt)) { self.speech = None; }
        let events = self.paired.session.as_mut().unwrap().score.advance(pulse, self.speech.is_some());
        if events.cut {
            self.end_speech();
            self.paired.sink = None;
        }
        let voice = events.voice.and_then(|cue| self.native_voice(lib, w, partner, cue));
        let effect = events.hit.and_then(|hit| self.hit(lib, hit, volumes[1]));
        let counts = &mut self.paired.session.as_mut().unwrap().counts;
        counts.0 += u32::from(voice.is_some());
        counts.1 += u32::from(effect.is_some());
    }

    pub fn link_counts(&self) -> (u32, u32) {
        self.paired.session.as_ref().map_or((0, 0), |s| s.counts)
    }

    pub fn end_link(&mut self) {
        if self.paired.session.take().is_some() {
            self.end_speech();
            self.paired.sink = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moving() -> Pulse {
        Pulse { code: "p10", clip: 10, dt: 0.05, active: true, beat: true, speed: 1.,
            route: Some(Route::Vaginal), ..Default::default() }
    }

    #[test]
    fn beat_clock_does_not_queue_or_catch_up() {
        let mut score = Score::default();
        let p = moving();
        let first = score.advance(p, false);
        assert!(first.voice.is_some() && first.hit.is_some());
        for _ in 0..100 {
            let silent = score.advance(Pulse { dt: 0., male_peak: true, ..p }, true);
            assert!(silent.voice.is_none() && silent.hit.is_none() && !silent.cut);
        }
        let resume = score.advance(Pulse { clip: 11, ..p }, true);
        assert!(resume.voice.is_none() && resume.hit.is_none() && !resume.cut);
        assert!(score.advance(Pulse { dt: 0.3, beat: false, ..p }, true).hit.is_none());
        let next = score.advance(p, true);
        assert!(next.hit.is_some() && next.voice.is_none());
        let stop = score.advance(Pulse { speed: 0., ..p }, true);
        assert!(stop.cut && stop.hit.is_none() && stop.voice.is_none());
    }

    #[test]
    fn a_short_peak_voice_does_not_retrigger_on_the_frozen_half_or_resume() {
        let mut score = Score::default();
        let p = moving();
        score.advance(p, false);
        let peak = Pulse { female_peak: true, female_recover: true, female_holding: true,
            active: false, speed: 0., beat: false, female: 1., ..p };
        let cue = score.advance(peak, true);
        assert!(cue.cut && cue.voice.is_some() && cue.hit.is_some());
        for _ in 0..39 {
            let hold = score.advance(Pulse { female_peak: false, ..peak }, false);
            assert!(!hold.cut && hold.hit.is_none() && hold.voice.is_none());
        }
        let resume = score.advance(Pulse { female: 1., female_recover: true, beat: false, ..p }, false);
        assert!(!resume.cut && resume.hit.is_none() && resume.voice.is_none());
    }

    #[test]
    fn motion_responds_to_tempo_route_and_peak_edges() {
        let mut score = Score::default();
        let p = moving();
        let dry = score.advance(p, false);
        let accent = score.advance(Pulse { dt: 0.25, resonance: 1., wet: 1., ..p }, true);
        assert_ne!(dry.voice, accent.voice);
        assert!(accent.cut && accent.hit.unwrap().1 > dry.hit.unwrap().1);
        let high = score.advance(Pulse { clip: 15, dt: 0.25, ..p }, true);
        assert_ne!(dry.voice, high.voice);
        let insert = Pulse { clip: 4, active: false, beat: false, ..p };
        let first = score.advance(insert, true);
        assert!(first.voice.is_some() && first.hit.is_some());
        assert!(score.advance(Pulse { clip: 5, ..insert }, true).hit.is_none());
        let other = Score::default().advance(Pulse { clip: 3, route: Some(Route::Anal), ..insert }, true);
        assert_ne!(first.voice.unwrap().2, other.voice.unwrap().2);
        let withdraw = score.advance(Pulse { clip: 40, ..insert }, true);
        assert_ne!(first.hit, withdraw.hit);
        assert!(score.advance(Pulse { clip: 41, route: None, ..insert }, true).hit.is_none());
        let finish = Pulse { clip: 24, ..insert };
        let release = score.advance(Pulse { male_peak: true, ..finish }, true);
        assert!(release.cut && release.hit.is_some());
        assert!(score.advance(finish, true).hit.is_none());
        let independent = score.advance(Pulse { female_peak: true, ..finish }, true);
        assert_ne!(release.voice, independent.voice);
        assert_ne!(release.hit, independent.hit);
        let exit = score.advance(Pulse { clip: 51, ..finish }, true);
        assert!(exit.cut && exit.hit.is_some());
    }

    #[test]
    fn external_release_uses_the_same_sound_on_both_banks_not_the_ordinary_withdrawal(){
        let p=Pulse{code:"q40",clip:27,route:Some(Route::Vaginal),dt:0.05,..Pulse::default()};
        let result=|p|Score::default().advance(p,false).hit;
        let outside=Pulse{external:true,male_peak:true,..p};
        assert_eq!(result(outside),result(Pulse{code:"p40",clip:30,..outside}));
        assert_ne!(result(outside),result(Pulse{clip:20,male_peak:true,..p}));
        assert_ne!(result(outside),result(p));
    }

    #[test]
    fn adult_selection_checks_pack_and_prefix_even_when_rows_are_missing() {
        let mut voices = vec![("c".into(), "js3_00_05_00.pp".into()), ("t".into(), "js3_00_05_00.pp".into())];
        assert!(adult(&voices, 0).is_none() && adult(&voices, 1).is_none());
        voices.push(("u".into(), "js3_00_05_04.pp".into()));
        assert_eq!(adult(&voices, 0), voices.get(2));
        assert_eq!(adult(&voices, 90), voices.get(2));
    }

    #[test]
    #[ignore = "requires the local JS3 installation"]
    fn local_voices_effects_and_kiss_without_output() -> crate::Result<()> {
        use crate::{duet::{Embrace, Hug}, library::{LST, SOUND}, pp::Archive, world::{Atlas, Npc, Person, Temper}};
        use std::path::PathBuf;
        let root = PathBuf::from(std::env::var("RGSN3_ROOT").unwrap_or_else(|_| crate::DEFAULT_ROOT.into()));
        let data = if root.join("data").is_dir() { root.join("data") } else { root };
        let mut lib = Library { data, ..Default::default() };
        for name in [LST, SOUND] {
            lib.packs.insert(name.into(), Archive::open(lib.data.join(name))?);
        }
        for row in lib.table("js00_03_08.lst")? {
            let file = &row[2];
            let path = lib.data.join(file);
            if file.ends_with(".pp") && path.is_file() {
                lib.packs.insert(file.clone(), Archive::open(path)?);
            }
        }
        let mut atlas = Atlas::default();
        atlas.maps.insert(4, Default::default());
        let mut w = World::new(&lib, &atlas)?;
        w.residents.push(Npc {
            who: Person::new("测试".into(), 4, glam::Vec3::ZERO, 0.), look: Default::default(),
            needs: Default::default(), friendship: 100., affection: 0., jealousy: 0., desire: 0.,
            temper: Temper::Calm, home: 4, voice: 0, outfits: Default::default(), styles: Default::default(),
            active_outfit: None, dropped: vec![], habits: Default::default(), milestones: 0, origin: None,
            last_chat: -100., following: false, called: false, memory: vec![], task: None, until: 0.,
            path: Default::default(), delay: 0., stuck: 0., reaction: None, trip_wait: 0., trip_seconds: 0.,
        });
        let mut s = Sounds::load(&lib, false);
        let expected = ["t","t","t","v","u","n","t","t","y","t","s"];
        assert_eq!(s.voices.len(), expected.len());
        for (i, prefix) in expected.into_iter().enumerate() {
            w.residents[0].voice = i as u8;
            assert_eq!(adult(&s.voices, i as u8).unwrap().0, prefix);
            s.tick_link(&lib, &w, 0, moving(), [0.; 3]);
            assert_eq!(s.link_counts(), (1, 1));
            assert_eq!(s.speaker().unwrap().0, 0);
            s.end_link();
            assert!(s.speaker().is_none() && s.active_line().is_none());
        }
        w.residents[0].voice = 2;
        for id in 1..=18 { assert!(s.hit(&lib, (id, 1.), 0.).is_some(), "HSE {id}"); }
        for i in 0..12 { assert!(s.native_voice(&lib, &w, 0, Cue(i, 0, 0)).is_some(), "group {i}"); }
        s.tick_link(&lib, &w, 0, moving(), [0.; 3]);
        let still = s.speaker();
        for _ in 0..60 { s.tick_link(&lib, &w, 0, Pulse { dt: 0., ..moving() }, [0.; 3]); }
        assert_eq!(s.speaker(), still);
        assert_eq!(s.link_counts(), (1, 1));
        let mut max = 0.0_f32;
        for _ in 0..50 {
            s.tick_link(&lib, &w, 0, Pulse { beat: false, ..moving() }, [1.; 3]);
            if let Some((_, level)) = s.speaker() { max = max.max(level); }
        }
        assert!(max > 0.01 && s.speaker().is_none());
        s.end_link();

        let mut hug = Hug::new(0, Embrace::Front);
        hug.advance();
        hug.tick(1.1);
        assert!(hug.kissing());
        w.hug = Some(hug);
        s.text(&w, 0, "测试");
        s.tick(&lib, &w, 0.1, [1.; 3], false);
        assert_eq!(s.active_line().unwrap().1, "测试");
        s.end_speech();
        s.tick(&lib, &w, 0.1, [1.; 3], false);
        assert!(s.speaker().is_none());
        w.hug = None;
        s.tick(&lib, &w, 0.1, [1.; 3], false);
        w.hug = Some(hug);
        s.tick(&lib, &w, 0.1, [1.; 3], false);
        assert!(s.speaker().is_some());
        w.hug = None;
        s.tick(&lib, &w, 0.1, [1.; 3], false);
        assert!(s.speaker().is_none());
        Ok(())
    }
}
