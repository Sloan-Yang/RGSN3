//! Original companion actions. Use the actual partner, even if the HUD selection changes.
use crate::{error, library::Library, Result, world::{Appearance, Rules, Temper, World}};

#[derive(Clone, Copy, Debug)]
pub enum PairAction { Chat, Walk }

#[derive(Clone, Copy, Debug)]
pub enum Wardrobe { Jacket, Inner, Preset(usize) }

impl Appearance {
    // Resolve partial outfit overrides exactly once for the UI, validation and renderer.
    pub fn piece<'a>(&self, lib: &'a Library, slot: u16) -> Option<(&'a crate::pp::Archive, &'a str)> {
        let key = self.extras.get(&slot).unwrap_or(&self.outfit);
        let archive = lib.outfits.get(key)?;
        let suffix = format!("_{slot:04}.xx");
        let entry = archive.entries.iter().find(|(k,e)| k.ends_with(&suffix) && e.size > 0)?;
        Some((archive, entry.0.as_str()))
    }
    pub fn has_jacket(&self, lib: &Library) -> bool {
        !self.inner_layer && [201, 202, 203].into_iter().all(|s| self.piece(lib,s).is_some())
    }
    pub fn has_inner(&self, lib: &Library) -> bool {
        [101, 102].into_iter().all(|s| self.piece(lib,s).is_some())
    }
    pub fn shows(&self, slot: u16) -> bool {
        self.shows_layer(slot) && !self.removed_parts.contains(&slot)
    }
    pub fn shows_layer(&self, slot: u16) -> bool {
        layer_visible(slot,self.inner_layer,self.show_jacket,self.accessories)
    }
}

impl crate::profile::Style{
    pub(crate) fn shows(&self,slot:u16)->bool{
        layer_visible(slot,self.inner_layer,self.jacket,self.accessories) && !self.removed_parts.contains(&slot)
    }
}

pub(crate) fn layer_visible(slot:u16,inner:bool,jacket:bool,accessories:bool)->bool{
    // Keep the lining behind cutouts in the outer texture.
    match slot{
        200..=299=>!inner && (slot!=202 || jacket),
        400.. =>accessories,
        _=>true,
    }
}

impl World {
    pub fn held_partner(&self) -> Option<usize> {
        let h=self.hug?;
        if !h.steady() {return None;}
        self.residents.get(h.partner).filter(|n| n.who.area==self.player.area).map(|_|h.partner)
    }

    pub fn pair_action(&mut self, action:PairAction, r:&Rules) -> Result<String> {
        let i=self.held_partner().ok_or_else(||error("请等两人站稳再互动"))?;
        if self.player.activity==crate::world::Activity::Rest {return Err(error("请先起身"));}
        let now=self.minutes;
        let n=&mut self.residents[i];
        let tired=n.needs.fatigue>=75.;
        let hungry=n.needs.hunger>=65.;
        let reply=match action {
            PairAction::Chat => {
                if now-n.last_chat<1. {return Ok(format!("{}：嗯，我在听。",n.who.name));}
                if tired {"有点累了，陪我找个地方坐一会儿吧。"}
                else if hungry {"闻到饭香了吗？我想去吃点东西。"}
                else { match n.temper {
                    Temper::Active=>"下次一起去海边吧，我想看日落。",
                    Temper::Reserved=>"有些话，靠近一点才说得出口。",
                    Temper::Independent=>"今天的路线让我来选，怎么样？",
                    Temper::Calm=>"这样安静地待一会儿也很好。",
                }}
            }
            PairAction::Walk => {
                if self.player.activity.fixed() {return Err(error("请先松开并起身再去散步"));}
                if tired || hungry || n.needs.bladder>=70. {
                    let reason=if tired {"我想先休息一下"} else if hungry {"我想先吃点东西"} else {"等我先去一下洗手间"};
                    return Ok(format!("{}：{reason}，下次再走吧。",n.who.name));
                }
                // Walking is an invitation, not a toggle: an existing follower stays with us.
                self.selected=i;
                n.following=true;
                n.called=false;
                n.delay=0.;
                if let Some(h)=&mut self.hug {h.release();}
                "好，走吧。"
            }
        };
        if now-n.last_chat>=5. {n.friendship=(n.friendship+r.social.friend_gain).min(r.max_stat);}
        n.last_chat=now;
        let line=match action {
            PairAction::Walk=>format!("和{}相约散步",n.who.name),
            PairAction::Chat=>format!("{}：{reply}",n.who.name),
        };
        n.remember(line.clone());
        self.social.record(now,line);
        Ok(format!("{}：{reply}",n.who.name))
    }

    /// Construct a candidate without touching the live resident or modifying presets.
    pub fn pair_look(&self, lib:&Library, choice:Wardrobe) -> Result<(usize,Appearance)> {
        let i=self.held_partner().ok_or_else(||error("当前没有可换装的同行住户"))?;
        if self.player.activity==crate::world::Activity::Rest {return Err(error("请先起身"));}
        let n=&self.residents[i];
        let mut next=n.look.clone();
        match choice {
            Wardrobe::Jacket=>{
                if !next.has_jacket(lib) {return Err(error("这套搭配没有可独立收起的袖部或外层"));}
                next.show_jacket=!next.shows(202);
                if next.show_jacket{next.removed_parts.remove(&202);}
            }
            Wardrobe::Inner=>{
                if !next.inner_layer && !next.has_inner(lib) {
                    return Err(error("缺少内搭部件，可在 F2 单独指定内层 1 和 2"));
                }
                next.inner_layer=!next.inner_layer;
            }
            Wardrobe::Preset(slot)=>{
                next=n.outfit_at(slot,lib)?;
            }
        }
        Ok((i,next))
    }
}
