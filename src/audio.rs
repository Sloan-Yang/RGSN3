//! Play local Ogg streams. Each channel can be muted independently.
//! Subtitles are timed even if opening the audio device failed.
use crate::{Result,io::text,library::{Library,SOUND},world::{World,Interact,Activity}};
use std::{collections::BTreeMap,io::Cursor};
use rodio::{OutputStream,OutputStreamHandle,Sink,Decoder,Source};

mod paired;

struct Channels{
    _output:OutputStream,
    handle:OutputStreamHandle,
    ambient:Sink,
    effects:Sink,
    voice:Sink,
}
impl Channels{
    fn open()->Option<Self>{
        let (stream,handle)=OutputStream::try_default().ok()?;
        let ambient=Sink::try_new(&handle).ok()?;
        let effects=Sink::try_new(&handle).ok()?;
        let voice=Sink::try_new(&handle).ok()?;
        Some(Self{_output:stream,handle,ambient,effects,voice})
    }
    fn ambience(&mut self,data:Option<Vec<u8>>){
        if let Ok(next)=Sink::try_new(&self.handle){
            next.set_volume(self.ambient.volume());
            if let Some(decoder)=data.and_then(|b|Decoder::new_looped(Cursor::new(b)).ok()){next.append(decoder);}
            self.ambient=next;
        }
    }
    fn speak(&mut self,src:impl Source<Item=i16>+Send+'static){
        if let Ok(next)=Sink::try_new(&self.handle){
            next.set_volume(self.voice.volume());
            next.append(src);
            self.voice=next;
        }
    }
}

#[derive(Debug,Clone)]
pub struct Subtitle{
    pub start:f32,pub end:f32,pub line:String,
}
pub fn subtitles(data:&[u8])->Vec<Subtitle>{
    text(data).lines().filter_map(|l|{
        let mut cols=l.split_whitespace();
        let start=cols.next()?.parse::<u32>().ok()? as f32*0.001;
        let end=cols.next()?.parse::<u32>().ok()? as f32*0.001;
        let line=cols.collect::<Vec<_>>().join(" ");
        (end>start && !line.is_empty()).then_some(Subtitle{start,end,line})
    }).collect()
}
enum Envelope{
    Ordinary(Vec<f32>),
    Native(paired::Stream),
}
struct Playing{
    who:usize,name:String,lines:Vec<Subtitle>,elapsed:f32,
    energy:Envelope,
}
impl Playing{
    fn advance(&mut self,dt:f32)->bool{
        self.elapsed+=dt;
        match &mut self.energy{
            Envelope::Native(stream)=>stream.advance(self.elapsed),
            Envelope::Ordinary(_)=>self.lines.last().is_some_and(|l|self.elapsed<=l.end),
        }
    }
}
#[derive(Default)]
pub struct Sounds{
    device:Option<Channels>,
    files:BTreeMap<u32,(String,String)>,
    pub voices:Vec<(String,String)>,
    last:Option<(u32,u32)>,
    step:f32,
    foot:Vec<Vec<u8>>,
    speech:Option<Playing>,
    paired:paired::Audio,
}
pub fn cue(w:&World,action:Interact)->Option<&'static str>{
    let n=w.npc()?;
    Some(match action{
        Interact::Call=>return None,
        Interact::Greet if crate::events::date(w.day())==[1,1]=>"kaw_023",
        Interact::Greet if crate::events::date(w.day())==[12,25]=>"kaw_021",
        Interact::Greet if (5.0..11.).contains(&w.hour())=>"kaw_006",
        Interact::Greet if w.hour()<18.=>"kaw_017",
        Interact::Greet=>"kaw_031",
        Interact::Follow if n.following=>"rak_006",
        Interact::Meal=>"kaw_014",
        Interact::Gift=>"kaw_052",
        Interact::Goodbye if w.hour()>=21.=>"kaw_008",
        Interact::Chat if n.needs.fatigue>70.=>"kaw_026",
        Interact::Chat if n.jealousy>=1000.=>"kaw_042",
        Interact::Chat if n.habits.tidy=>"kaw_028",
        Interact::Chat if n.habits.athletic=>"kaw_037",
        Interact::Chat if n.habits.shy=>"kaw_034",
        Interact::Chat if n.habits.foodie=>"kaw_038",
        Interact::Chat if n.habits.nocturnal=>"kaw_031",
        Interact::Chat=>["kaw_002_02","kaw_001","kaw_017"][n.memory.len()%3],
        _=>return None,
    })
}
// 25 Hz envelope; bounded read, independent of whether an output device exists.
fn envelope(bytes:&[u8])->Vec<f32>{
    let Ok(decoder)=Decoder::new(Cursor::new(bytes.to_vec())) else{return vec![]};
    let window=(decoder.sample_rate() as usize*decoder.channels() as usize/25).clamp(1,16384);
    let mut levels=Vec::new();let mut sum=0.;
    for (i,sample) in decoder.take(window*375).enumerate(){
        let amplitude=sample as f32/32768.;sum+=amplitude*amplitude;
        if (i+1)%window==0 {levels.push(((sum/window as f32).sqrt()*8.).min(1.));sum=0.;}
    }
    levels
}
impl Sounds{
    pub fn load(lib:&Library,output:bool)->Self{
        let mut s=Self{device:if output{Channels::open()}else{None},..Self::default()};
        for r in lib.table("js00_03_00.lst").unwrap_or_default(){
            if r.len()>=4 && r[3].to_ascii_lowercase().ends_with(".ogg") && lib.pack(&r[2]).is_ok_and(|p|p.has(&r[3])){
                if let Ok(idx)=r[0].parse(){s.files.insert(idx,(r[2].clone(),r[3].clone()));}
            }
        }
        s.voices=lib.voice_catalog().into_iter().map(|(_,prefix,pack)|(prefix,pack)).collect();
        s.paired=paired::Audio::load(lib);
        for n in ["00","03","06","07"]{
            s.foot.push(lib.bytes(SOUND,&format!("dse00_01_00_{n}.ogg")).unwrap_or_default());
        }
        s
    }
    pub fn enabled(&self)->bool{self.device.is_some()}
    pub fn active_line(&self)->Option<(&str,&str)>{
        let s=self.speech.as_ref()?;
        let line=s.lines.iter().find(|l|s.elapsed>=l.start && s.elapsed<=l.end)?;
        Some((&s.name,&line.line))
    }
    pub fn speaker(&self)->Option<(usize,f32)>{
        let s=self.speech.as_ref()?;
        let mouth=match &s.energy{
            Envelope::Native(stream)=>stream.level,
            Envelope::Ordinary(energy) if energy.is_empty()=>{
                self.active_line()?;
                0.25+0.5*(s.elapsed*15.).sin().abs()
            }
            Envelope::Ordinary(energy)=>energy.get((s.elapsed*25.) as usize).copied().unwrap_or(0.),
        };
        Some((s.who,mouth))
    }
    pub fn text(&mut self,world:&World,who:usize,line:&str){
        let Some(n)=world.residents.get(who) else{return};
        self.end_speech();
        let end=(line.chars().count() as f32*0.16).clamp(2.,8.);
        self.speech=Some(Playing{who,name:n.who.name.clone(),elapsed:0.,energy:Envelope::Ordinary(vec![]),lines:vec![Subtitle{start:0.,end,line:line.to_owned()}]});
    }
    pub fn end_speech(&mut self){
        self.speech=None;
        if let Some(d)=&self.device{d.voice.stop();}
    }
    pub fn say(&mut self,lib:&Library,world:&World,id:&str,fallback:&str){
        self.say_for(lib,world,world.selected,id,fallback);
    }
    pub fn say_for(&mut self,lib:&Library,world:&World,who:usize,id:&str,fallback:&str){
        let Some(n)=world.residents.get(who) else{return};
        self.end_speech();
        let mut lines=vec![];let mut energy=vec![];
        if let Some((prefix,pack))=self.voices.get(n.voice as usize){
            let file=format!("{prefix}{id}.ogg");
            if file.bytes().all(|c|c.is_ascii_alphanumeric() || matches!(c,b'_'|b'.')){
                let path=lib.data.join("SUBS").join(format!("{file}.txt"));
                if let Ok(data)=std::fs::read(path){lines=subtitles(&data);}
                if let Ok(bytes)=lib.bytes(pack,&file){
                    energy=envelope(&bytes);
                    if let Some(d)=&mut self.device{
                        if let Ok(src)=Decoder::new(Cursor::new(bytes)){d.speak(src);}
                    }
                }
            }
        }
        if lines.is_empty(){lines.push(Subtitle{start:0.,end:3.6f32.max(energy.len() as f32/25.),line:fallback.to_owned()});}
        self.speech=Some(Playing{who,name:n.who.name.clone(),lines,elapsed:0.,energy:Envelope::Ordinary(energy)});
    }
    fn mix(&mut self,lib:&Library,w:&World,volumes:[f32;3],paused:bool){
        let Some(dev)=&mut self.device else{return};
        let id=w.player.area;
        let part=match w.hour() as u32{6..=15=>0,16..=18=>1,_=>2};
        if self.last!=Some((id,part)){
            self.last=Some((id,part));
            let start=id*10;
            let fallback=if lib.maps[&id].indoors{40}else{10};
            let bytes=[start+part,start,start+1,start+2,fallback+part,fallback].iter()
                .filter_map(|i|self.files.get(i)).find_map(|(pack,name)|lib.bytes(pack,name).ok());
            dev.ambience(bytes);
        }
        for (ch,v) in [&dev.ambient,&dev.effects,&dev.voice].into_iter().zip(volumes){
            ch.set_volume(v.clamp(0.,1.));
            if paused{ch.pause();}else{ch.play();}
        }
        self.paired.mix(volumes[1],paused);
    }
    pub fn tick(&mut self,lib:&Library,w:&World,dt:f32,volumes:[f32;3],moving:bool){
        self.end_link();
        if self.speech.as_ref().is_some_and(|s|w.residents.get(s.who).is_none_or(|n|n.who.area!=w.player.area || n.who.name!=s.name)){self.end_speech();}
        let paused=dt<=0.;
        self.mix(lib,w,volumes,paused);
        if paused{return}
        if self.speech.as_mut().is_some_and(|s|!s.advance(dt)){self.speech=None;}
        self.tick_kiss(lib,w,volumes[1]);
        let Some(dev)=&mut self.device else{return};
        if let Some(n)=self.speech.as_ref().and_then(|s|w.residents.get(s.who)){
            dev.voice.set_volume(volumes[2].clamp(0.,1.)/(1.+(n.who.pos.distance(w.player.pos)-8.).max(0.)*0.06));
        }
        let id=w.player.area;
        if moving && w.player.jump_phase().is_none() && matches!(w.player.activity,Activity::Walk|Activity::Run){
            self.step-=dt;
            if self.step<=0. && dev.effects.len()<2{
                let material=if id==16{2}else if id==3{3}else if lib.maps[&id].indoors{0}else{1};
                if let Ok(source)=Decoder::new(Cursor::new(self.foot[material].clone())){dev.effects.append(source);}
                self.step=if w.player.activity==Activity::Run{0.22}else{0.36};
            }
        }else{self.step=0.;}
    }
    pub fn check(&self,lib:&Library)->Result<(usize,usize,usize)>{
        let mut unique=self.files.values().collect::<Vec<_>>();
        unique.sort_unstable();unique.dedup();
        let mut sounds=self.foot.clone();
        for (pack,key) in &unique{sounds.push(lib.bytes(pack,key)?);}
        let mut translations=0;
        for (prefix,pack) in &self.voices{
            for id in ["kaw_001","kaw_006","kaw_014","kaw_017","kaw_038","kaw_052","rak_006"]{
                let file=format!("{prefix}{id}.ogg");
                if let Ok(data)=lib.bytes(pack,&file){
                    sounds.push(data);
                    if let Ok(bytes)=std::fs::read(lib.data.join("SUBS").join(format!("{file}.txt"))){
                        translations+=usize::from(!subtitles(&bytes).is_empty());
                    }
                }
            }
        }
        for data in &sounds{
            let mut d=Decoder::new(Cursor::new(data.clone()))?;
            if d.next().is_none(){return Err(crate::error("无声的音频条目"))}
        }
        Ok((self.voices.len(),sounds.len(),translations))
    }
}

