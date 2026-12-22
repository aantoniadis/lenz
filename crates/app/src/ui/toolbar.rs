//! Diff's frame: the top bar, the panel headers with their own tools, the status bar with the panel switches, the
//! View options popover and the comparison header's mode switch. One slot list feeds rendering and the adapter tests.
use super::*;
use crate::catalog::{self, Availability};
use crate::layout::LayoutCommand;
use lenz_gpui::{icons, ui::{self, Chrome, Look}};
use std::borrow::Cow;

/// Where a button sits.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(super) enum At {
    /// The top bar: its start, the Overview | Focus switch, a pull request's tabs, beside the place, its end.
    Start, Switch, Tabs, Place, End,
    /// The Changes, comparison, merge Result and History headers.
    Changes, Comparison, Result, History,
}

/// One button of the frame. An icon without a label says what it does in its tooltip.
pub(super) struct Slot { pub id:&'static str, pub icon:Option<char>, pub label:Cow<'static,str>, pub tip:String, pub active:bool, pub dim:bool, pub tool:Tool, pub at:At,
    /// The part of a switch that is on: it does nothing.
    pub current:bool,
    /// The view's main action, ready to run: filled.
    pub primary:bool }

fn slot(id:&'static str,icon:char,tip:&str,tool:Tool,at:At)->Slot{Slot{id,icon:Some(icon),label:"".into(),tip:tip.into(),active:false,dim:false,tool,at,current:false,primary:false}}
fn labelled(id:&'static str,label:&'static str,tip:&str,tool:Tool,at:At)->Slot{Slot{icon:None,label:label.into(),..slot(id,' ',tip,tool,at)}}

/// The status bar's text and icons at a 13 px font.
const STATUS_TEXT:f32=12.;
const STATUS_ICON:f32=14.;
const STATUS_PAD:f32=8.;
/// The arrows and "1 of 7" over the connectors.
const NAV_W:f32=132.;
/// The narrowest Result pane that holds its own tools.
const RESULT_TOOLS_W:f32=260.;
const PALETTE_KEY:&str=if cfg!(target_os="macos") {"Cmd+Shift+P"} else {"Ctrl+Shift+P"};
const PALETTE_TIP:&str=if cfg!(target_os="macos") {"Search or run a command (Cmd+Shift+P)"} else {"Search or run a command (Ctrl+Shift+P)"};

/// Each popover row's choices as (x, width).
type Cells = Vec<Vec<(f32,f32)>>;
type PaintRow = (&'static str,Vec<PaintChoice>);

/// The Diff popover: the focused row and choice, and where the button was.
#[derive(Clone,Copy,Debug,Default)]
pub(super) struct DiffOptions { pub row: usize, pub col: usize, pub x: f32 }

/// A title's sides joined by a word: the interface font has no `⟷`, and looking for one loads the installed fonts.
fn worded(title:String)->String {title.replace(" ⟷ "," and ")}

impl Viewer {
    /// Every button the frame shows at the current size, in reading order.
    pub(super) fn slots(&self)->Vec<Slot>{
        let width=self.panes.viewport[0];
        let mut out=Vec::new();
        let app_menu_open=self.menu.as_ref().is_some_and(|m|matches!(m.items.first(),Some((_,MenuAction::Run(catalog::Action::NewComparison | catalog::Action::Help(catalog::HelpAction::Settings))))));
        out.push(Slot{active:app_menu_open,..slot("app-menu",icons::MENU,"Settings, theme, keyboard shortcuts, about",Tool::AppMenu,At::Start)});
        if self.repo.is_some() {
            out.push(slot("nav-back",icons::ARROW_LEFT,"Back to the previous place (Alt+Left)",Tool::Back,At::Start));
            out.push(slot("nav-forward",icons::ARROW_RIGHT,"Forward again (Alt+Right)",Tool::Forward,At::Start));
        }
        if self.command_field_w().is_none() {out.push(slot("commands",icons::SEARCH,PALETTE_TIP,Tool::Palette,At::End));}
        if let Some(s)=&self.merge {
            use crate::merge_session::Act;
            // a Result pane too narrow for its own tools leaves them to the top bar
            let result=if self.result_w()>=RESULT_TOOLS_W {At::Result} else {At::End};
            let mut acts=Vec::new();
            if width>=640. {acts.extend([("m-prev-c",icons::ARROW_UP,"","Previous unresolved conflict (Shift+P)",Act::PrevConflict,At::Place),("m-next-c",icons::ARROW_DOWN,"","Next unresolved conflict (Shift+N)",Act::NextConflict,At::Place)]);}
            acts.extend([("m-undo",icons::DISCARD,"","Undo (Ctrl/Cmd+Z)",Act::Undo,result),("m-redo",icons::REDO,"","Redo (Ctrl/Cmd+Shift+Z)",Act::Redo,result)]);
            if width>=640.&&result==At::Result {acts.extend([("m-prev",icons::ARROW_UP,"","Previous change (P)",Act::PrevChange,At::Result),("m-next",icons::ARROW_DOWN,"","Next change (N)",Act::NextChange,At::Result)]);}
            acts.extend([("m-cancel",' ',"Cancel","Close merge view (Esc)",Act::Cancel,At::End),("m-save",' ',"Save","Save result (Ctrl/Cmd+S)",Act::Save,At::End),("m-done",' ',"Done","Save and finish / next unresolved file (Ctrl/Cmd+Enter)",Act::Done,At::End)]);
            for (id,icon,label,tip,act,at) in acts {
                let why=s.disabled(act);
                out.push(Slot{icon:(icon!=' ').then_some(icon),label:label.into(),dim:why.is_some(),primary:act==Act::Done&&s.m.unresolved()==0,tip:why.map_or_else(||tip.to_string(),|why|format!("{tip} — {why}")),..slot(id,icon,"",Tool::Merge(act),at)});
            }
        } else if let Some(s)=&self.picker_v {
            use version_picker::PickAct;
            let mut acts=vec![("p-undo",icons::DISCARD,"",PickAct::Undo),("p-redo",icons::REDO,"",PickAct::Redo)];
            if !s.mergetool && width>=640. {acts.push(("p-mark",' ',"Mark resolved",PickAct::MarkResolved));}
            acts.extend([("p-cancel",' ',"Cancel",PickAct::Cancel),("p-save",' ',"Save",PickAct::Save),("p-done",' ',"Done",PickAct::Done)]);
            for (id,icon,label,act) in acts {let why=s.disabled(act);out.push(Slot{icon:(icon!=' ').then_some(icon),label:label.into(),dim:why.is_some(),primary:act==PickAct::Done,tip:why.map_or_else(||act.label().to_string(),|why|format!("{} — {why}",act.label())),..slot(id,icon,"",Tool::Pick(act),At::End)});}
        } else {
            if self.repo.is_some() {
                let focused=self.layout.focused(self.repo.as_ref());
                out.push(Slot{current:!focused,active:!focused,..labelled("overview","Overview","Branches, history and the changes (Esc)",Tool::Layout(LayoutCommand::LeaveFocus),At::Switch)});
                out.push(Slot{current:focused,active:focused,..labelled("focus","Focus","Only this selection's files and changes (F, Enter, double-click)",Tool::Layout(LayoutCommand::ToggleFocus),At::Switch)});
            }
            for (n,e) in catalog::pr_tabs(&self.scope()).into_iter().enumerate() {
                let id=["pr-tab-conversation","pr-tab-commits","pr-tab-files"].get(n).copied().unwrap_or("pr-tab");
                out.push(Slot{label:e.label.clone(),active:e.current,..labelled(id,"",&e.label,Tool::Run(e.action),At::Tabs)});
            }
            // a details tab hides the diff: its controls wait for the Diff tab
            let diff=!self.pr_details_shown();
            if diff && width>=640. && self.image_doc().is_none() {
                out.push(Slot{active:self.diff_options.is_some(),label:"View".into(),..slot("diff-options",icons::SETTINGS,"Layout, whitespace, highlighting, scrolling, context, case and blame",Tool::DiffOptions,At::End)});
            }
            out.push(slot("help",icons::QUESTION,"Keyboard shortcuts (?)",Tool::Help,At::End));
            if self.log_h()>0. && let Some(p)=self.repo.as_ref().map(|r|&r.picker) {
                let walking=match &p.branches {
                    crate::history::Branches::All=>"All branches".to_string(),
                    crate::history::Branches::Current=>"Current branch".to_string(),
                    crate::history::Branches::One(r)=>r.trim_start_matches("refs/heads/").trim_start_matches("refs/remotes/").to_string(),
                };
                if p.merge_parents()>1 {
                    out.push(Slot{label:format!("Against parent {} of {}",p.merge_parent+1,p.merge_parents()).into(),..labelled("log-parent","","Compare this merge with its next parent (Ctrl/Cmd+M)",Tool::Run(catalog::Action::Repository(catalog::RepoAction::NextParent)),At::History)});
                }
                out.push(Slot{label:walking.into(),..slot("log-branches",icons::GIT_BRANCH,"Which branches the history shows (Ctrl/Cmd+B)",Tool::Run(catalog::Action::Repository(catalog::RepoAction::Branches)),At::History)});
                out.push(slot("log-filter",icons::FILTER,"Filter the history by message, author, path or date",Tool::Run(catalog::Action::Repository(catalog::RepoAction::Filter)),At::History));
            }
            if diff {
                let files=if self.sidebar_w()>=160. {At::Changes} else {At::Comparison};
                if width>=640. {
                    let [up,down]=if files==At::Changes {[icons::CHEVRON_UP,icons::CHEVRON_DOWN]} else {[icons::CHEVRON_LEFT,icons::CHEVRON_RIGHT]};
                    out.push(slot("prev-file",up,"Previous file (Ctrl/Cmd+[)",Tool::PrevFile,files));out.push(slot("next-file",down,"Next file (Ctrl/Cmd+])",Tool::NextFile,files));
                }
                out.push(slot("prev-change",icons::ARROW_UP,"Previous change (P / Shift+F7)",Tool::PrevChange,At::Comparison));
                out.push(slot("next-change",icons::ARROW_DOWN,"Next change (N / F7)",Tool::NextChange,At::Comparison));
            }
        }
        // a button that can do nothing now looks it, and says why
        for s in out.iter_mut().filter(|s|!s.dim&&!s.current) {
            if let Some(why)=self.slot_disabled(s.tool) {s.dim=true;s.tip=format!("{} — {why}",s.tip);}
        }
        out
    }

    /// The merge Result pane's width (0 outside a merge).
    fn result_w(&self)->f32 {if self.merge.is_some() {self.merge_widths(self.panes.viewport[0]-self.diff_x())[1]} else {0.}}

    /// The top bar's command field, where there is room for it: its width.
    fn command_field_w(&self)->Option<f32> {
        let tabs=!catalog::pr_tabs(&self.scope()).is_empty();
        let w=self.panes.viewport[0]/ui_scale(1.);
        (w>=if tabs {1240.} else {860.}).then(||ui_scale(if w>=1100. {340.} else {240.}))
    }

    /// The status bar's panel switches; narrow Focus omits the disabled repository switches.
    pub(super) fn panel_switch(&self)->Vec<SwitchCell>{
        let panels=self.layout.panels(self.repo.as_ref());
        let mut cells=Vec::new();
        if self.repo.is_some() && !(self.layout.focused(self.repo.as_ref()) && self.panes.viewport[0]<600.) {cells.extend([("Branches",icons::GIT_BRANCH,panels.branches,catalog::Action::Layout(LayoutCommand::ToggleBranches)),("History",icons::HISTORY,panels.history,catalog::Action::Layout(LayoutCommand::ToggleHistory))]);}
        cells.push(("Files",icons::FILES,panels.files,catalog::Action::Layout(LayoutCommand::ToggleFiles)));
        if self.layout.focused(self.repo.as_ref()) && let Some(r)=self.repo.as_ref().filter(|r|r.message_panel().is_some()) {
            cells.push((catalog::COMMIT_PANEL_LABEL,icons::GIT_COMMIT,!r.message_collapsed(),catalog::Action::Repository(catalog::RepoAction::ToggleMessage)));
        }
        let y=self.panes.viewport[1];
        let mut x=ui_scale(STATUS_PAD);
        let limit=self.panes.viewport[0]-4.;
        cells.into_iter().map(|(label,icon,on,command)|{
            let w=ui_scale(2.*STATUS_PAD+STATUS_ICON+ui::ICON_GAP)+self.ui.width(label,ui_scale(STATUS_TEXT),false);
            let cell=SwitchCell{x,y,w,label,icon,on,enabled:self.disabled(command).is_none(),command};
            x+=w+2.;cell
        }).take_while(|c|c.x+c.w<=limit).collect()
    }

    /// A click in the status bar; true when it was there.
    pub(super) fn panel_switch_click(&mut self,x:f32,y:f32,window:&mut Window,cx:&mut Context<Self>)->bool{
        if y<self.panes.viewport[1] {return false;}
        if let Some(c)=self.panel_switch().into_iter().find(|c|x>=c.x&&x<c.x+c.w&&y>=c.y) {
            self.run_action(c.command,window,cx);
        }
        true
    }

    /// The status bar: the panel switches where `panel_switch` places them, and what differs from the defaults.
    pub(super) fn footer(&self,status:String)->gpui::AnyElement{
        let p=&self.palette;let c=Chrome::new(p);
        let mut bar=div().h(px(footer_h())).w_full().flex_shrink_0().relative().bg(rgb(c.bar)).border_t_1().border_color(rgb(c.line))
            .text_size(px(ui_scale(STATUS_TEXT))).font(self.ui.font.clone());
        let cells=self.panel_switch();
        let end=cells.last().map_or(0.,|c|c.x+c.w);
        for cell in cells {
            let ink=if !cell.enabled {c.ink.disabled} else if cell.on {c.ink.strong} else {c.ink.secondary};
            bar=bar.child(div().absolute().left(px(cell.x)).top(px(ui_scale(3.))).w(px(cell.w)).h(px(footer_h()-ui_scale(7.))).flex().items_center().justify_center().gap(px(ui_scale(ui::ICON_GAP))).rounded(px(4.))
                .when(cell.on,|d|d.bg(rgb(c.on)))
                .when(cell.enabled,|d|d.cursor_pointer().hover(|d|d.bg(rgb(if cell.on {c.on} else {c.hover}))))
                .text_color(rgb(ink)).child(ui::glyph(&self.ui,ui_scale(1.),cell.icon,STATUS_ICON)).child(cell.label));
        }
        let status=if status.is_empty() {self.change_kinds()} else {status};
        let room=self.panes.viewport[0]-end-ui_scale(24.);
        let shown=self.ui.fit(&status,ui_scale(STATUS_TEXT),false,room);
        bar=bar.child(div().absolute().right(px(ui_scale(12.))).top_0().h(px(footer_h()-1.)).flex().items_center().whitespace_nowrap().text_color(rgb(c.ink.secondary)).child(shown.into_owned()));
        bar.into_any_element()
    }

    /// "4 modified · 3 inserted" for the comparison on screen.
    fn change_kinds(&self)->String {
        if self.merge.is_some()||self.picker_v.is_some()||self.pr_details_shown()||self.summary_shown()||self.doc().is_none() {return String::new();}
        let mut n=[0usize;4];
        for b in self.comparison.view.source_changes() {n[if b.ignored {3} else if b.left.is_empty() {1} else if b.right.is_empty() {2} else {0}]+=1;}
        ["modified","inserted","deleted","ignored"].iter().zip(n).filter(|(_,n)|*n>0).map(|(name,n)|format!("{n} {name}")).collect::<Vec<_>>().join("  ·  ")
    }

    /// What the window looks at, at the start of the top bar: a project (or the merged file, or the two things
    /// compared), then the branch or the selection, with the full revisions for a tooltip.
    pub(super) fn place(&self)->(String,Option<(char,String)>,String){
        let file=|path:&str|(path.rsplit('/').next().unwrap_or(path).to_string(),None,path.to_string());
        if let Some(s)=&self.merge {return file(&s.path);}
        if let Some(r)=&self.repo {
            let name=r.picker.root.file_name().map_or_else(||r.picker.root.display().to_string(),|n|n.to_string_lossy().into_owned());
            if let Some(t)=self.focus_title() {
                let icon=if r.pr.is_some() {icons::GIT_PULL_REQUEST} else {icons::GIT_COMMIT};
                return (name,Some((icon,worded(t.text))),worded(t.detail));
            }
            let branch=(!r.picker.title_branch.is_empty()).then(||(icons::GIT_BRANCH,r.picker.title_branch.clone()));
            return (name,branch,r.picker.root.display().to_string());
        }
        // two versions of one file: its name, then where each is
        if let Spec::Plain{left,right}=&self.spec && let (Some(name),true)=(right.file_name(),left.file_name()==right.file_name()) {
            let dir=|p:&std::path::Path|p.parent().filter(|d|!d.as_os_str().is_empty()).map_or_else(||".".to_string(),|d|d.display().to_string());
            return (name.to_string_lossy().into_owned(),Some((icons::DIFF,format!("{} and {}",dir(left),dir(right)))),format!("{} and {}",left.display(),right.display()));
        }
        crate::selection_title::title(&self.spec,None,&[],None).map_or_else(||("Lenz Diff".into(),None,String::new()),|t|(worded(t.text),None,worded(t.detail)))
    }

    /// The selection the top bar names; local changes go by their branch.
    pub(super) fn focus_title(&self)->Option<crate::selection_title::SelectionTitle>{
        let local=matches!(&self.spec,Spec::Git{revs,cached:false,..} if revs.len()==1&&revs[0]=="HEAD");
        self.repo.as_ref().filter(|r|!local||r.pr.is_some())?.selection_title()
    }

    /// A toolbar click: with a dropdown open it only closes it (so its own button toggles it); unavailable buttons
    /// do nothing; otherwise the button's tool runs.
    pub(super) fn toolbar_click(&mut self,tool:Tool,x:f32,window:&mut Window,cx:&mut Context<Self>){
        if self.menu.is_some()||self.command_palette.is_some()||self.diff_options.is_some() {
            (self.menu,self.command_palette,self.diff_options)=(None,None,None);
            cx.notify();return;
        }
        if self.resize_blocked()||self.slot_disabled(tool).is_some() {return;}
        self.tool(tool,x,window,cx);
    }

    /// Why a toolbar button can do nothing now, from the shared catalog's availability.
    pub(super) fn slot_disabled(&self,tool:Tool)->Option<std::borrow::Cow<'static,str>>{
        use crate::commands::Command as C;
        let action=match tool {
            Tool::PrevChange=>catalog::Action::Comparison(C::PreviousChange),
            Tool::NextChange=>catalog::Action::Comparison(C::NextChange),
            Tool::PrevFile=>catalog::Action::Comparison(C::PreviousFile),
            Tool::NextFile=>catalog::Action::Comparison(C::NextFile),
            Tool::Merge(act)=>catalog::Action::Merge(act),
            Tool::Pick(act)=>catalog::Action::Pick(act),
            Tool::Back=>catalog::Action::Repository(catalog::RepoAction::Back),
            Tool::Forward=>catalog::Action::Repository(catalog::RepoAction::Forward),
            Tool::Layout(command)=>catalog::Action::Layout(command),
            Tool::Run(action)=>action,
            Tool::DiffOptions|Tool::AppMenu|Tool::Palette|Tool::Help=>return None,
            #[cfg(all(test,feature="gui-test"))]
            Tool::About|Tool::Theme=>return None,
        };
        Availability::disabled(self,action)
    }

    #[cfg(all(test,feature="gui-test"))]
    pub(super) fn toolbar_ids(&self)->Vec<&'static str>{self.slots().iter().map(|s|s.id).collect()}

    /// One slot as an element: its look, tooltip and click.
    fn slot_button(&self,s:Slot,small:bool,cx:&mut Context<Self>)->gpui::Stateful<gpui::Div>{
        let palette=self.palette.clone();let chrome=Chrome::new(&palette);
        let (tool,tip,tip_font)=(s.tool,s.tip,self.ui.font.clone());
        // under an open menu, palette or popup the pointer belongs to that
        let covered=self.resize_blocked();
        let look=Look{on:s.active,disabled:s.dim,primary:s.primary,small};
        let outlined=s.at==At::End&&!s.primary&&matches!(s.id,"m-done"|"m-save"|"p-save"|"p-done");
        ui::button(&self.ui,&chrome,&palette,ui_scale(1.),s.id,s.icon,SharedString::from(s.label),look)
            .when(outlined,|d|d.border_1().border_color(rgb(chrome.line)))
            .when(!covered||(s.active&&!s.current),|d|d
                .when(!s.active&&!covered,|d|d.tooltip(move|_,cx|cx.new(|_|Tip(tip.clone().into(),palette.clone(),tip_font.clone())).into()))
                .when(!s.current,|d|d.on_mouse_down(MouseButton::Left,cx.listener(move|v,ev:&MouseDownEvent,w,cx|{cx.stop_propagation();v.toolbar_click(tool,f32::from(ev.position.x),w,cx);}))))
    }

    /// The buttons of one place, in a row.
    fn slot_row(&self,slots:&mut Vec<Slot>,at:At,small:bool,cx:&mut Context<Self>)->Vec<gpui::AnyElement>{
        let (here,rest):(Vec<_>,Vec<_>)=std::mem::take(slots).into_iter().partition(|s|s.at==at);
        *slots=rest;
        here.into_iter().map(|s|self.slot_button(s,small,cx).into_any_element()).collect()
    }

    /// Buttons that are one choice, in one outline.
    fn segments(&self,cells:Vec<gpui::AnyElement>)->gpui::Div{
        div().flex().flex_shrink_0().p(px(1.)).gap(px(1.)).rounded(px(6.)).border_1().border_color(rgb(self.palette.border)).children(cells)
    }

    /// The top bar; `slots` keeps the buttons that belong to the panel headers.
    pub(super) fn toolbar(&self,slots:&mut Vec<Slot>,cx:&mut Context<Self>)->gpui::AnyElement{
        let p=&self.palette;let c=Chrome::new(p);let k=ui_scale(1.);
        let w=self.panes.viewport[0]/k;
        let mut left=div().flex().flex_1().flex_basis(px(0.)).items_center().gap(px(2.*k)).children(self.slot_row(slots,At::Start,false,cx));
        if w>=640. {
            let (name,detail,tip)=self.place();
            let (palette,font)=(p.clone(),self.ui.font.clone());
            let mut place=div().id("place").debug_selector(||"place".into()).ml(px(6.*k)).mr(px(6.*k)).flex().items_center().gap(px(8.*k)).max_w(px(if w>=1100. {320.} else {200.}*k)).overflow_hidden().whitespace_nowrap()
                .child(div().font(self.ui.strong.clone()).text_color(rgb(c.ink.strong)).flex_shrink_0().max_w(px(200.*k)).overflow_hidden().text_ellipsis().child(name));
            if let Some((icon,detail))=detail {
                place=place.child(div().flex().min_w_0().items_center().gap(px(4.*k)).text_color(rgb(c.ink.secondary)).child(ui::glyph(&self.ui,k,icon,14.)).child(div().min_w_0().overflow_hidden().text_ellipsis().child(detail)));
            }
            left=left.child(place.when(!tip.is_empty()&&!self.resize_blocked(),|d|d.tooltip(move|_,cx|cx.new(|_|Tip(tip.clone().into(),palette.clone(),font.clone())).into())));
        }
        if let Some(s)=&self.merge && w>=640. {
            let open=s.m.unresolved();
            let (label,fill)=match open {0=>("All conflicts resolved".to_string(),p.block[0]),1=>("1 conflict left".to_string(),p.block[3]),n=>(format!("{n} conflicts left"),p.block[3])};
            left=left.child(self.chip(label,Some(if open==0 {icons::CHECK} else {icons::WARNING}),fill)).children(self.slot_row(slots,At::Place,false,cx));
            if w>=900. {let n=s.m.blocks().len();left=left.child(div().ml(px(4.*k)).flex_shrink_0().text_color(rgb(c.ink.secondary)).child(format!("{n} change{}",if n==1 {""} else {"s"})));}
        }
        let switch=self.slot_row(slots,At::Switch,true,cx);
        if !switch.is_empty() {left=left.child(self.segments(switch));}
        let tabs=self.slot_row(slots,At::Tabs,false,cx);
        if !tabs.is_empty() {left=left.child(div().ml(px(8.*k)).flex().flex_shrink_0().gap(px(2.*k)).children(tabs));}
        let field=self.command_field_w().map(|w|{
            let covered=self.resize_blocked()&&self.command_palette.is_none();
            ui::command_field(&self.ui,&c,p,k,w,if w>=ui_scale(300.) {"Search or run a command"} else {"Run a command"},PALETTE_KEY).when(!covered,|d|d.on_mouse_down(MouseButton::Left,cx.listener(|v,_:&MouseDownEvent,w,cx|{cx.stop_propagation();v.toolbar_click(Tool::Palette,0.,w,cx);})))
        });
        let right=div().flex().flex_1().flex_basis(px(0.)).items_center().justify_end().gap(px(4.*k)).children(self.slot_row(slots,At::End,false,cx));
        div().h(px(toolbar_h())).w_full().flex_shrink_0().flex().items_center().gap(px(8.*k)).px(px(8.*k)).bg(rgb(c.bar)).border_b_1().border_color(rgb(c.line))
            .text_color(rgb(c.ink.normal)).text_size(px(ui_size())).font(self.ui.font.clone()).child(left).children(field).child(right).into_any_element()
    }

    /// A small tag: a revision, a count that needs attention.
    fn chip(&self,label:String,icon:Option<char>,fill:u32)->gpui::Div{
        let k=ui_scale(1.);
        div().flex().flex_shrink_0().items_center().gap(px(4.*k)).h(px(18.*k)).px(px(7.*k)).rounded(px(4.)).bg(rgb(fill)).text_size(px(12.*k)).whitespace_nowrap()
            .text_color(rgb(self.palette.readable_on(self.palette.fg,fill))).when_some(icon,|d,i|d.child(ui::glyph(&self.ui,k,i,12.))).child(label)
    }

    /// The panel headers over the canvas, which paints their backgrounds: a title, what it holds, its own tools.
    pub(super) fn headers(&self,slots:&mut Vec<Slot>,cx:&mut Context<Self>)->Vec<gpui::AnyElement>{
        let p=&self.palette;let c=Chrome::new(p);let k=ui_scale(1.);
        let (picker_w,nav_w,log_h,vw)=(self.picker_w(),self.sidebar_w(),self.log_h(),self.panes.viewport[0]);
        let row=|x:f32,y:f32,w:f32|div().absolute().left(px(x)).top(px(y)).w(px(w.max(0.))).h(px(hdr_h())).flex().items_center().gap(px(6.*k)).pl(px(12.*k)).pr(px(6.*k)).overflow_hidden().whitespace_nowrap()
            .text_size(px(ui_size())).font(self.ui.font.clone()).text_color(rgb(c.ink.secondary));
        // the panel with the keyboard has the brighter title
        let focused=self.repo.as_ref().map(|r|&r.picker).filter(|p|p.shown).map(|p|p.focus);
        let title=|s:String,on:bool|div().flex_shrink_0().font(self.ui.strong.clone()).text_color(rgb(if on {c.ink.strong} else {c.ink.normal})).child(s);
        let detail=|s:String|div().flex_1().min_w_0().overflow_hidden().text_ellipsis().child(s);
        let mut out=Vec::new();
        if picker_w>0. && let Some(picker)=self.repo.as_ref().map(|r|&r.picker) {
            let filter=&picker.sources.filter;
            let row=row(0.,0.,picker_w-1.);
            out.push(if filter.is_empty() {
                row.child(title("Branches".into(),focused==Some(Pane::Sidebar))).child(detail(if picker.focus==Pane::Sidebar&&picker_w>=200. {"type to filter".into()} else {String::new()}))
            } else {row.child(ui::glyph(&self.ui,k,icons::SEARCH,14.)).child(detail(filter.clone()).text_color(rgb(c.ink.strong)))}.into_any_element());
        }
        // while its filter is typed, the canvas paints the field there
        if log_h>0. && let Some(picker)=self.repo.as_ref().map(|r|&r.picker).filter(|p|!p.filter_editing) {
            let (name,about)=self.log_title(picker);
            let tools=self.slot_row(slots,At::History,true,cx);
            out.push(row(picker_w,0.,vw-picker_w).child(title(name,focused==Some(Pane::Log))).child(detail(about)).when(vw-picker_w>=560.,|d|d.children(tools)).into_any_element());
        }
        if nav_w>0. {
            let (name,about)=self.file_search_header();
            let tools=self.slot_row(slots,At::Changes,true,cx);
            out.push(row(self.nav_x(),log_h,nav_w-1.).child(title(name,self.nav_focused)).child(detail(about)).children(tools).into_any_element());
        }
        let (x0,w)=(self.diff_x(),(vw-self.diff_x()).max(0.));
        if self.merge.is_some() {
            let widths=self.merge_widths(w);
            let xs=[x0,x0+widths[0]+GUTTER_W,x0+widths[0]+widths[1]+2.*GUTTER_W];
            let mut tools=Some(self.slot_row(slots,At::Result,true,cx));
            for (i,(name,about)) in self.merge_heads().into_iter().enumerate() {
                out.push(row(xs[i],log_h,widths[i]).child(title(name,true)).child(detail(about)).when(i==1,|d|d.children(tools.take().unwrap_or_default())).into_any_element());
            }
        } else if !self.pr_details_shown() && !self.summary_shown() && !self.set.comparisons.is_empty() {out.extend(self.comparison_header(slots,cx));}
        out
    }

    /// The comparison's header: the file and its two versions, the way through its changes, and its mode switch.
    fn comparison_header(&self,slots:&mut Vec<Slot>,cx:&mut Context<Self>)->Vec<gpui::AnyElement>{
        let p=&self.palette;let c=Chrome::new(p);let k=ui_scale(1.);
        let (x0,y,vw)=(self.diff_x(),self.log_h(),self.panes.viewport[0]);
        let widths=self.comparison_widths(vw-x0);
        let labels=self.labels(self.comparison.current);
        let encodings=self.doc().map_or([None,None],|d|d.encodings.clone());
        let revs=crate::selection_title::sides(&self.spec,self.repo.as_ref().and_then(|r|r.picker.refs.as_ref()));
        let side=|x:f32,w:f32|div().absolute().left(px(x)).top(px(y)).w(px(w.max(0.))).h(px(hdr_h())).flex().items_center().gap(px(8.*k)).px(px(12.*k)).overflow_hidden().whitespace_nowrap()
            .text_size(px(ui_size())).font(self.ui.font.clone()).text_color(rgb(c.ink.secondary));
        // a narrow pane keeps the name and the version, and leaves the folder to the Files panel
        let room=widths[1]>=ui_scale(320.);
        let path=|d:gpui::Div,s:&str|{
            let (dir,name)=s.rsplit_once('/').unwrap_or(("",s));
            d.child(div().flex_shrink_0().max_w(px(360.*k)).overflow_hidden().text_ellipsis().font(self.ui.strong.clone()).text_color(rgb(c.ink.strong)).child(name.to_string()))
                .when(!dir.is_empty()&&room,|d|d.child(div().min_w_0().overflow_hidden().text_ellipsis().child(dir.to_string())))
        };
        let version=|d:gpui::Div,n:usize|d.when_some(revs.as_ref(),|d,r|d.child(self.chip(r[n].clone(),None,c.on))).when_some(encodings[n].clone(),|d,e|d.child(div().flex_shrink_0().text_size(px(12.*k)).child(e)));
        let named=|s:&str|!s.is_empty()&&!s.starts_with('(');
        let missing=|d:gpui::Div,s:&str|d.when(s.starts_with('('),|d|d.child(div().flex_shrink_0().child(if s=="(deleted)" {"deleted"} else {"not there yet"})));
        // the way through the changes sits over the connectors; one-column layouts have none, so in the middle
        let nav=self.slot_row(slots,At::Comparison,true,cx);
        let nav_w=ui_scale(NAV_W)+if nav.len()>2 {ui_scale(56.)} else {0.};
        let single=widths[0]<=0.;
        let middle=if single {x0+(vw-x0)/2.} else {x0+widths[0]+GUTTER_W/2.};
        let (nav_x,nav_end)=((middle-nav_w/2.).max(x0),middle+nav_w/2.);
        let switch=self.header_switch();
        let end=switch.first().map_or(vw,|s|s.0-4.);
        let mut out=Vec::new();
        if !labels.left.is_empty()||!labels.right.is_empty() {
            let shown=if named(&labels.left) {&labels.left} else {&labels.right};
            let left=version(path(side(x0,nav_x-x0).child(ui::glyph(&self.ui,k,icons::FILE_CODE,16.)),shown),0);
            let left=missing(left,&labels.left);
            // one column says both versions at its start
            let other=named(&labels.right)&&labels.right!=labels.left&&named(&labels.left);
            out.push(if single && (revs.is_some()||other) {
                let left=left.child(ui::glyph(&self.ui,k,icons::ARROW_RIGHT,14.));
                if other {path(left,&labels.right)} else {left}.when_some(revs.as_ref(),|d,r|d.child(self.chip(r[1].clone(),None,c.on)))
            } else {left}.into_any_element());
            if !single {
                let right=version(side(nav_end,end-nav_end),1);
                let right=if other||revs.is_none()&&named(&labels.right) {path(right,&labels.right)} else {right};
                out.push(missing(right,&labels.right).into_any_element());
            }
        }
        let changes=self.comparison.view.change_count();
        if nav_end<=end+1. && nav.len()>=2 {
            let at=self.comparison.view.current_change().map(|j|j+1);
            let count=match (changes,at) {(0,_)=>div().child("No changes"),(n,None)=>div().child(format!("{n} change{}",if n==1 {""} else {"s"})),(n,Some(at))=>div().flex().child(div().font(self.ui.strong.clone()).text_color(rgb(c.ink.strong)).child(at.to_string())).child(format!("\u{a0}of {n}"))};
            let mut nav=nav;let next=nav.pop();
            out.push(div().absolute().left(px(nav_x)).top(px(y)).w(px(nav_w)).h(px(hdr_h())).flex().items_center().justify_center().gap(px(2.*k)).whitespace_nowrap()
                .text_size(px(ui_size())).font(self.ui.font.clone()).text_color(rgb(c.ink.secondary)).children(nav).child(div().min_w(px(44.*k)).flex().justify_center().child(count)).children(next).into_any_element());
        }
        if let (Some(first),Some(last))=(switch.first(),switch.last()) {
            let h=ui_scale(ui::SMALL_BUTTON_H);
            out.push(div().absolute().left(px(first.0-2.)).top(px(y+(hdr_h()-h)/2.-2.)).w(px(last.0+last.1-first.0+4.)).h(px(h+4.)).rounded(px(6.)).border_1().border_color(rgb(c.line)).into_any_element());
            for (x,w,label,on,_) in switch {
                out.push(div().absolute().left(px(x)).top(px(y+(hdr_h()-h)/2.)).w(px(w)).h(px(h)).flex().items_center().justify_center().rounded(px(4.)).whitespace_nowrap().cursor_pointer()
                    .text_size(px(ui_size())).font(self.ui.font.clone()).text_color(rgb(if on {c.ink.strong} else {c.ink.normal})).when(on,|d|d.bg(rgb(c.on))).when(!on,|d|d.hover(|d|d.bg(rgb(c.hover)))).child(label).into_any_element());
            }
        }
        out
    }

    /// Each merge pane's name and what it holds.
    pub(super) fn merge_heads(&self)->[(String,String);3]{
        let Some(s)=&self.merge else {return Default::default()};
        s.headers().map(|h|h.split_once(" · ").map_or((h.clone(),String::new()),|(a,b)|(a.to_string(),b.to_string())))
    }

    pub(super) fn open_diff_options(&mut self,cx:&mut Context<Self>){self.toggle_diff_options(self.panes.viewport[0]/2.,cx);}

    pub(super) fn toggle_diff_options(&mut self,x:f32,cx:&mut Context<Self>){
        if self.diff_options.take().is_some(){cx.notify();return;}
        if self.modal().is_some_and(|m|m!=Modal::Menu){return;}
        let rows=catalog::diff_options(&self.scope());
        let Some(first)=rows.first() else {return};
        self.menu=None;
        self.diff_options=Some(DiffOptions{row:0,col:first.choices.iter().position(|c|c.current).unwrap_or(0),x});
        cx.notify();
    }

    /// Box x, y, width, height, and each row's choices as (x, width).
    pub(super) fn diff_options_layout(&self)->Option<(f32,f32,f32,f32,Cells)>{
        let state=self.diff_options?;
        let rows=catalog::diff_options(&self.scope());
        let label_w=ui_scale(92.);
        let widths:Vec<Vec<f32>>=rows.iter().map(|r|r.choices.iter().map(|c|self.ui.width(choice_label(c),ui_size(),false)+ui_scale(if toggle(c) {20.+BOX_W} else {20.})).collect()).collect();
        let inner=widths.iter().map(|w|w.iter().sum::<f32>()+w.len() as f32*6.).fold(0.,f32::max);
        let [vw,vh]=self.panes.viewport;
        let width=(label_w+inner+24.).min((vw-8.).max(0.));
        let height=rows.len() as f32*ui_scale(OPTION_H)+8.;
        let (x,y)=(state.x.clamp(4.,(vw-width-4.).max(4.)),(toolbar_h()+2.).min((vh-height-1.).max(0.)));
        let cells=widths.iter().map(|w|{let mut at=x+12.+label_w;w.iter().map(|&cw|{let cell=(at,cw);at+=cw+6.;cell}).collect()}).collect();
        Some((x,y,width,height,cells))
    }

    #[cfg(all(test,feature="gui-test"))]
    pub(super) fn diff_option_point(&self,row:usize,col:usize)->(f32,f32){
        let (_,y,_,_,cells)=self.diff_options_layout().expect("popover open");
        let (x,w)=cells[row][col];(x+w/2.,y+4.+(row as f32+0.5)*ui_scale(OPTION_H))
    }

    fn choose_diff_option(&mut self,row:usize,col:usize,window:&mut Window,cx:&mut Context<Self>){
        let rows=catalog::diff_options(&self.scope());
        let Some(choice)=rows.get(row).and_then(|r|r.choices.get(col)) else {return};
        let action=choice.action;
        if let Some(reason)=Availability::disabled(&*self,action){self.toast(reason.into_owned(),cx);return;}
        self.run_action(action,window,cx);
        // stays open for more changes
        self.diff_options=Some(DiffOptions{row,col,x:self.diff_options.map_or(self.panes.viewport[0]/2.,|s|s.x)});
        cx.notify();
    }

    pub(super) fn diff_options_key(&mut self,ev:&KeyDownEvent,window:&mut Window,cx:&mut Context<Self>)->bool{
        let Some(mut state)=self.diff_options else {return false};
        let rows=catalog::diff_options(&self.scope());
        let count=|r:usize|rows.get(r).map_or(1,|row|row.choices.len().max(1));
        // a row is entered at its current value
        let current=|r:usize|rows.get(r).and_then(|row|row.choices.iter().position(|c|c.current)).unwrap_or(0);
        match ev.keystroke.key.as_str() {
            "escape"=>{self.diff_options=None;cx.notify();return true;}
            "up"=>{state.row=state.row.saturating_sub(1);state.col=current(state.row);}
            "down"=>{state.row=(state.row+1).min(rows.len().saturating_sub(1));state.col=current(state.row);}
            "left"=>state.col=state.col.saturating_sub(1),
            "right"=>state.col=(state.col+1).min(count(state.row)-1),
            "enter"|"space"=>{self.diff_options=Some(state);self.choose_diff_option(state.row,state.col,window,cx);return true;}
            _=>{}
        }
        self.diff_options=Some(state);cx.notify();true
    }

    /// A click on a choice chooses it; a click outside closes. True when the popover was open.
    pub(super) fn diff_options_click(&mut self,x:f32,y:f32,window:&mut Window,cx:&mut Context<Self>)->bool{
        let Some((bx,by,bw,bh,cells))=self.diff_options_layout() else {return false};
        if !(x>=bx&&x<bx+bw&&y>=by&&y<by+bh) {self.diff_options=None;cx.notify();return true;}
        let row=((y-by-4.)/ui_scale(OPTION_H)).floor();
        if row>=0. && let Some(col)=cells.get(row as usize).and_then(|r|r.iter().position(|&(cx_,w)|x>=cx_&&x<cx_+w)) {
            self.choose_diff_option(row as usize,col,window,cx);
        }
        true
    }

    /// Lines to paint: box, and per row its label and (choice, x, current, focused).
    pub(super) fn diff_options_paint(&self)->Option<DiffOptionsPaint>{
        let state=self.diff_options?;
        let (x,y,width,height,cells)=self.diff_options_layout()?;
        let rows=catalog::diff_options(&self.scope()).into_iter().zip(cells).enumerate().map(|(r,(row,cells))|{
            (row.label,row.choices.iter().zip(cells).enumerate().map(|(c,(choice,(x,w)))|PaintChoice{label:choice_label(choice).to_string(),x,w,on:choice.current,toggle:toggle(choice),focused:state.row==r&&state.col==c}).collect())
        }).collect();
        Some(DiffOptionsPaint{x,y,width,height,rows})
    }

    /// The diff header's switch at its right end: Source | Preview for Markdown, the image modes for images.
    /// Each cell: x, width, label, current, action.
    pub(super) fn header_switch(&self)->Vec<(f32,f32,String,bool,catalog::Action)>{
        let mut entries=catalog::header_switch(&self.scope());
        let pr=|e:&catalog::Entry|matches!(e.action,catalog::Action::Pr(_));
        // nothing of the file's until it is read, so a non-Markdown file never flashes Source | Preview
        if self.doc().is_none() {entries.retain(pr);}
        let room=self.panes.viewport[0]-8.-(self.diff_x()+8.);
        let width=|es:&[catalog::Entry]|es.iter().map(|e|self.switch_w(&e.label)+1.).sum::<f32>();
        // too narrow: the PR tabs give way first (the palette lists them), then everything
        if width(&entries)>room {entries.retain(|e|!pr(e));}
        if width(&entries)>room {entries.clear();}
        // the PR's tabs sit in the middle of the header, the file's own modes at its right end
        let (tabs,modes):(Vec<_>,Vec<_>)=entries.into_iter().partition(|e|pr(e));
        let lay=|es:Vec<catalog::Entry>,mut x:f32|->Vec<(f32,f32,String,bool,catalog::Action)>{
            es.into_iter().enumerate().map(|(n,e)|{if n>0{x+=1.;}let w=self.switch_w(&e.label);let cell=(x,w,e.label.into_owned(),e.current,e.action);x+=w;cell}).collect()
        };
        let right=self.panes.viewport[0]-8.;
        let modes_x=right-width(&modes)+(modes.len() as f32).min(1.);
        let tabs_w=width(&tabs)-(tabs.len() as f32).min(1.);
        let middle=(self.diff_x()+right-tabs_w)/2.;
        let mut cells=lay(tabs,middle.min(modes_x-8.-tabs_w).max(self.diff_x()+8.));
        cells.extend(lay(modes,modes_x));
        cells
    }

    fn switch_w(&self,label:&str)->f32 {self.ui.width(label,ui_size(),false)+ui_scale(2.*ui::BUTTON_PAD)}

    #[cfg(all(test,feature="gui-test"))]
    pub(super) fn header_switch_labels(&self)->Vec<String>{self.header_switch().into_iter().map(|c|c.2).collect()}

    /// A click on the header switch; true when it was one.
    pub(super) fn header_switch_click(&mut self,x:f32,y:f32,window:&mut Window,cx:&mut Context<Self>)->bool{
        if !(self.top()-hdr_h()..self.top()).contains(&y) {return false;}
        let Some(action)=self.header_switch().into_iter().find(|c|x>=c.0&&x<c.0+c.1).map(|c|c.4) else {return false};
        if let Some(reason)=Availability::disabled(&*self,action){self.toast(reason.into_owned(),cx);return true;}
        self.run_action(action,window,cx);true
    }
}

/// One panel switch in the bottom bar.
pub(super) struct SwitchCell { pub x:f32, pub y:f32, pub w:f32, pub label:&'static str, pub icon:char, pub on:bool, pub enabled:bool, pub command:catalog::Action }

pub(super) struct DiffOptionsPaint { pub x:f32, pub y:f32, pub width:f32, pub height:f32, pub rows:Vec<PaintRow> }

/// One choice of a View row.
pub(super) struct PaintChoice { pub label:String, pub x:f32, pub w:f32, pub on:bool, pub toggle:bool, pub focused:bool }

/// A View row's height, and a toggle's box with the space after it, at a 13 px font.
pub(super) const OPTION_H:f32=28.;
pub(super) const BOX_W:f32=18.;

/// "Whitespace: Trim" and "Split" are one of their row's choices; the others are on or off by themselves.
fn toggle(choice:&catalog::Entry)->bool {!choice.label.contains(": ")&&!matches!(choice.action,catalog::Action::Comparison(crate::commands::Command::SetDiffLayout(_)))}

/// "Whitespace: Trim" shows as "Trim" in its row.
fn choice_label(choice:&catalog::Entry)->&str{
    choice.label.split_once(": ").map_or(&choice.label,|(_,value)|value)
}
