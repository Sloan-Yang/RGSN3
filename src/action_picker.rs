//! Index names once; only the selected bank needs full tracks and GPU objects.
use super::*;
use rgsn3::{links,link_graph,rhythm::Route};

fn posture(code:&str)->&'static str{
    match code{
        "a00"=>"站立 · 正面亲昵", "a10"=>"站立 · 背后亲昵", "a30"=>"俯身 · 背后亲昵",
        "a40"=>"卧姿 · 侧卧亲昵", "a50"=>"卧姿 · 仰卧亲昵",
        "f00"=>"女方主动 · 站立", "f01"=>"女方主动 · 跪姿", "f40"=>"女方主动 · 并卧",
        "f50"=>"女方主动 · 俯卧", "f51"=>"女方主动 · 俯身", "f70"=>"女方主动 · 椅座",
        "f90"=>"女方主动 · 反向卧姿",
        "p10"=>"男方主动 · 站立后入", "p11"=>"男方主动 · 站立抱起",
        "p30"=>"男方主动 · 跪姿后入", "p31"=>"男方主动 · 抱起后入",
        "p40"=>"男方主动 · 正面仰卧", "p41"=>"男方主动 · 正面抱坐",
        "q40"=>"女方在上 · 正面", "q41"=>"女方在上 · 反向",
        "q70"=>"椅座 · 双腿抬起", "q80"=>"椅座 · 双脚落地",
        _=>"双人互动",
    }
}

struct Group{code:String,title:String}
struct Item{group:usize,slot:usize,label:String,search:String}
pub(super) struct Picker{
    groups:Vec<Group>,items:Vec<Item>,filtered:Vec<usize>,group:Option<usize>,query:String,
    route:Route,selected:Option<usize>,launch:bool,
}
impl Picker{
    pub(super) fn load(lib:&Library)->Result<Self>{
        let mut groups=Vec::new();
        let mut items=Vec::new();
        for (code,source) in links::table(lib)?{
            let slots=link_graph::direct_slots(&code)?;
            let title=format!("{}   {}",code.to_ascii_uppercase(),posture(&code));
            let [a,s]=source.paired_catalog(lib)?;
            for slot in slots{
                let clips=[a.get(slot),s.get(slot)];
                if !clips.iter().all(|entry|entry.is_some_and(|c|length(c)>0.)){
                    return Err(error(format!("{title} · #{slot} 缺少有效的双人轨道")))
                }
                let label=format!("{}  {}",code.to_ascii_uppercase(),clip_label(slot,clips,Side::Both));
                let search=format!("{title} {label} #{slot} {} {}",a[slot].name,s[slot].name).to_lowercase();
                items.push(Item{group:groups.len(),slot,label,search});
            }
            groups.push(Group{code,title});
        }
        if items.is_empty(){return Err(error("没有找到可用的双人互动"))}
        Ok(Self{groups,filtered:(0..items.len()).collect(),items,group:None,query:String::new(),
            route:Route::Vaginal,selected:None,launch:false})
    }
    fn filter(&mut self){
        let query=self.query.to_lowercase();
        let group=query.split_whitespace().find_map(|part|self.groups.iter().position(|g|g.code==part));
        self.filtered.clear();
        self.filtered.extend(self.items.iter().enumerate().filter_map(|(i,row)|{
            if self.group.is_some_and(|g|g!=row.group) || group.is_some_and(|g|g!=row.group){return None}
            query.split_whitespace().all(|part|{
                if let Some(slot)=part.strip_prefix('#').and_then(|s|s.parse::<usize>().ok()){return slot==row.slot}
                row.search.contains(part)
            }).then_some(i)
        }));
    }
    pub(super) fn take(&mut self)->Option<(&str,usize,Route)>{
        if !std::mem::take(&mut self.launch){return None}
        let item=&self.items[self.selected?];
        Some((&self.groups[item.group].code,item.slot,self.route))
    }
    pub(super) fn show(&mut self,ui:&mut egui::Ui,height:f32)->bool{
        let previous=self.group;
        let all="全部体位";
        egui::ComboBox::from_id_salt("direct-group").width(342.)
            .selected_text(self.group.map_or(all,|g|&self.groups[g].title)).show_ui(ui,|ui|{
                ui.selectable_value(&mut self.group,None,all);
                for (i,g) in self.groups.iter().enumerate(){ui.selectable_value(&mut self.group,Some(i),&g.title);}
            });
        let edited=ui.horizontal(|ui|{
            let changed=ui.add(egui::TextEdit::singleline(&mut self.query).hint_text("体位、编号、中文名或原名，如 P10 准备").desired_width(280.)).changed();
            if ui.small_button("清空").clicked(){self.query.clear();true}else{changed}
        }).inner;
        let changed=edited || previous!=self.group;
        if changed{self.filter();}
        ui.horizontal(|ui|{
            ui.label("共用片段路线");
            for route in [Route::Vaginal,Route::Anal]{ui.selectable_value(&mut self.route,route,route.label());}
        });
        ui.small("只影响已进入的共用动作。准备姿势仍需手动选择。 ");
        ui.label(format!("{} 个体位组  ·  {} / {} 段",self.groups.len(),self.filtered.len(),self.items.len()));
        let mut list=ScrollArea::vertical().id_salt("interactive-rows").max_height((height-354.).clamp(115.,520.)).auto_shrink([false,false]);
        if changed{list=list.vertical_scroll_offset(0.);}
        let row_height=29.;
        list.show_rows(ui,row_height,self.filtered.len(),|ui,range|{
            for &idx in &self.filtered[range]{
                let row=&self.items[idx];
                let title=&self.groups[row.group].title;
                let button=Button::new(&row.label).selected(self.selected==Some(idx)).truncate();
                if ui.add_sized([336.,row_height],button).on_hover_ui(|ui|{ui.label(title);ui.label(&row.label);}).clicked(){
                    self.selected=Some(idx);self.launch=true;
                }
            }
        });
        if self.filtered.is_empty(){ui.label("没有匹配的片段，请更换体位或搜索词。");}
        ui.small("点击即进入互动 · F1 操作面板 · J / Esc 返回列表");
        ui.small("试用期间暂停原场景，不改变衣着、关系或存档。");
        ui.add_sized([342.,31.],Button::new("返回片段预览")).clicked()
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    #[ignore="requires the local JS3 installation"]
    fn translated_catalog_matches_live_banks_and_searches_both_languages()->Result<()>{
        let root=std::env::var("RGSN3_ROOT").unwrap_or_else(|_|rgsn3::DEFAULT_ROOT.into());
        let lib=Library::open(Path::new(&root))?;
        let mut picker=Picker::load(&lib)?;
        let mut unique=std::collections::BTreeSet::new();
        let mut paired=0;
        let sources=motions::sources(&lib);
        for source in &sources{
            let banks=source.load(&lib)?;
            let code=source.motion_group();
            let group=picker.groups.iter().position(|g|g.code==code);
            for slot in banks.ids(){
                let clips=banks.clips(slot);
                for clip in clips.iter().flatten(){
                    if clip.name.is_empty(){continue}
                    let translated=clip_names::chinese(&clip.name);
                    assert_ne!(translated,clip.name,"untranslated {code} #{slot}");
                    assert!(!translated.chars().any(|c|('\u{3041}'..='\u{3096}').contains(&c)||('\u{30a1}'..='\u{30fa}').contains(&c)),"{translated}");
                    unique.insert(clip.name.clone());
                }
                if let Some(group)=group{
                    let direct=picker.items.iter().find(|v|v.group==group && v.slot==slot);
                    assert_eq!(direct.is_some(),link_graph::clip_duration(&banks,slot).is_ok(),"{code} #{slot}");
                    if let Some(row)=direct{
                        assert!(row.label.ends_with(&clip_label(slot,clips,Side::Both)));
                        paired+=1;
                    }
                }
            }
        }
        assert_eq!(paired,picker.items.len());
        for q in ["P10 准备", "p10 準備", "站立后入 #1"]{
            picker.query=q.into();picker.filter();
            assert!(picker.filtered.iter().any(|&i|picker.items[i].slot==1 && picker.items[i].label.starts_with("P10")),"{q}");
        }
        picker.query="P10 #1".into();picker.filter();
        assert_eq!(picker.filtered.len(),1);
        let row=&picker.items[picker.filtered[0]];
        assert_eq!((picker.groups[row.group].code.as_str(),row.slot),("p10",1));
        assert_eq!(clip_names::chinese("custom_track"),"custom_track");
        println!("F7: {} banks, {} distinct translations; {} paired groups, {paired} live slots",sources.len(),unique.len(),picker.groups.len());
        Ok(())
    }
}
