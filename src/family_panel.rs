use super::*;
use rgsn3::family::{Father, DAY};

fn time_stamp(minutes: f32) -> String {
    let m = minutes as u32;
    format!("第 {} 天 {:02}:{:02}", m / 1440 + 1, m / 60 % 24, m % 60)
}

pub(super) fn pregnancy_status(ui: &mut Ui, who: &Person, now: f32) {
    if who.is_minor() { return; }
    if let Some(p) = &who.family.pregnancy {
        ui.colored_label(PEACH, format!("已怀孕 · 第 {} / 3 天 · 预产 {}", p.day(now), time_stamp(p.due())));
    } else {
        ui.colored_label(SOFT, "未怀孕");
    }
}

fn family_row(ui: &mut Ui, w: &World, p: &Person, index: Option<usize>) -> bool {
    let selected = index == Some(w.selected);
    let name = Text::new(&p.name).color(if selected { ACCENT } else { WHITE });
    let clicked = if index.is_some() {
        ui.add_sized([122., 24.], egui::SelectableLabel::new(selected, name)).clicked()
    } else {
        ui.label(name);
        false
    };
    ui.label(format!("{} 岁", p.family.age));
    let f = &p.family;
    ui.label(if index.is_none() { "男 · 玩家".to_owned() } else { format!("女 · {}", f.stage()) });
    if let Some(b) = &f.birth {
        hint(ui, format!("第 {} 天出生", b.at as u32 / 1440 + 1));
        ui.label(b.mother_name(w));
        ui.label(b.father_name(w));
    } else {
        hint(ui, "原生代"); ui.label(""); ui.label("");
    }
    ui.end_row();
    clicked
}

impl Game {
    fn watch_relative(&mut self) {
        let Some(n) = self.world.npc() else { return };
        let area = n.who.area;
        if self.world.player_undressed { self.set_player_outfit(false); }
        if self.world.player.area == area { self.page(Page::Play); } else { self.visit(area); }
        if self.page != Page::Play { return; }
        let i = self.world.selected;
        let q = &self.world.residents[i].who;
        let carried = self.world.carried_by(i).is_some();
        let h = if q.is_minor() { rgsn3::rig::family_pose::child_height(q.family.age as u8) } else { 19. };
        self.orbit = Orbit {
            yaw: q.yaw + std::f32::consts::PI + 0.32, pitch: 0.12,
            distance: if carried { 17. } else { (h * 1.6).max(12.) },
            height: if carried { 13.5 } else { h * 0.52 }, first_person: false, watch: true,
        };
    }

    pub(super) fn family_panel(&mut self, ui: &mut Ui) {
        let w = &self.world;
        let births = w.places_used() - w.residents.len();
        ui.horizontal(|ui| {
            caption(ui, format!("{} 位住户    ·    {} 位待出生", w.residents.len(), births));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                hint(ui, time_stamp(w.minutes));
            });
        });
        let mut select = None;
        ScrollArea::vertical().id_salt("relatives").max_height(224.).auto_shrink([false,true]).show(ui, |ui| {
            egui::Grid::new("family-grid").spacing([18.,5.]).min_col_width(62.).max_col_width(128.).striped(true).show(ui, |ui| {
                for title in ["姓名", "年龄", "阶段", "来源", "母亲", "父亲"] { caption(ui, title); }
                ui.end_row();
                family_row(ui,w,&w.player,None);
                for (i,n) in w.residents.iter().enumerate() {
                    if family_row(ui,w,&n.who,Some(i)) { select = Some(i); }
                }
            });
        });
        ui.add_space(6.);
        ui.separator();
        if let Some(i) = select {
            self.world.selected = i;
            self.family_name.clear();
        }
        let w = &self.world;
        let i = w.selected;
        let Some(n) = w.npc() else { return; };
        let f = &n.who.family;
        let minor = n.who.is_minor();
        let mut focus = false;
        let mut nurse = false;
        let mut plan = false;
        let mut rename = false;
        let mut jump = None;
        ui.horizontal(|ui| {
            ui.heading(&n.who.name);
            hint(ui, format!("{} 岁   ·   {}   ·   {}", f.age, self.place(n.who.area), n.label()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                focus = button(ui,"跟拍住户",110.,true);
            });
        });
        ui.horizontal_wrapped(|ui| {
            pregnancy_status(ui, &n.who, w.minutes);
            if let Some(p) = &f.pregnancy {
                for day in 1..=3 {
                    ui.add(egui::ProgressBar::new(((w.minutes - p.due())/DAY + (4-day) as f32).clamp(0.,1.))
                        .desired_width(101.).desired_height(7.).fill(PEACH));
                }
            }
        });
        if let Some(b) = &f.birth {
            ui.horizontal_wrapped(|ui| {
                hint(ui, format!("出生于 {}",time_stamp(b.at)));
                if let Some(m) = w.relative(b.mother) {
                    if ui.link(format!("母亲  {}", b.mother_name(w))).clicked() { jump = Some(m); }
                } else { hint(ui,format!("母亲  {}（已迁出）", b.mother_name(w))); }
                hint(ui, format!("父亲  {}{}", b.father_name(w), if matches!(b.father, Father::Player) { "" } else { "（岛外）" }));
            });
            if minor {
                let next = b.at + (f.age+1) as f32 * DAY;
                caption(ui,format!("下一岁  {}    ·    5 岁开始独立活动，12 岁进入青少年期，18 岁成年",time_stamp(next)));
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.family_name).desired_width(130.).char_limit(16).hint_text("给她取个名字"));
                    rename = ui.add_enabled(!self.family_name.trim().is_empty(), Button::new("改名")).clicked();
                    if n.who.infant() {
                        let held = w.carried_by(i).is_some();
                        let feeding = held && w.feeding(i);
                        let state = if feeding { "妈妈正在喂奶" } else if held { "妈妈抱着" } else { "在摇篮里休息" };
                        hint(ui,format!("{state}   ·   饥饿 {:.0}",n.needs.hunger));
                        if !feeding { nurse = ui.button("请妈妈抱喂").clicked(); }
                    }
                });
            } else if n.who.content_scope().can_plan_family() {
                ui.horizontal(|ui| {
                    hint(ui,format!("成年伴侣  {}（岛外）",n.partner_name()));
                    if f.pregnancy.is_none() {
                        let tried = f.last_plan == Some(w.day());
                        let label = if tried { "今天已商量过" } else { "与伴侣计划要孩子" };
                        plan = ui.add_enabled(!tried,Button::new(label)).clicked();
                        hint(ui,format!("每天一次，成功率 {:.0}%",self.rules.conception_chance*100.));
                    }
                });
            }
        }
        ui.horizontal_wrapped(|ui| {
            let mut count = 0;
            for (j,child) in w.residents.iter().enumerate() {
                if child.who.family.birth.as_ref().is_some_and(|b|b.mother == f.id) {
                    if count == 0 { caption(ui,"女儿"); }
                    if ui.link(format!("{}  {} 岁",child.who.name,child.who.family.age)).clicked() { jump = Some(j); }
                    count += 1;
                }
            }
            if count == 0 && !minor { hint(ui,"尚无子女"); }
        });
        if let Some(j) = jump { self.world.selected = j; self.family_name.clear(); }
        if rename {
            self.world.residents[i].who.name = self.family_name.trim().to_owned();
            self.family_name.clear();
        }
        if nurse {
            let answer = self.world.nurse(i);
            focus = answer.is_ok();
            self.show(answer);
        }
        if plan {
            let answer = self.world.plan_family(i, &self.rules);
            self.show(answer);
        }
        if focus { self.watch_relative(); }
    }
}
