//! Terminal chrome: shared GUI palette and bounded, keyboard/mouse-accessible toolbars.
use crossterm::event::{Event, KeyCode, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind};
use ratatui::{Frame, buffer::Buffer, layout::Rect, style::{Modifier, Style}};
use unicode_width::UnicodeWidthStr;
use std::borrow::Cow;

#[cfg(test)]
pub fn palette()-> &'static lenz::theme::Palette {
    // Legacy fixture expectation only; production palettes are owned snapshots.
    static PALETTE:std::sync::OnceLock<&'static lenz::theme::Palette>=std::sync::OnceLock::new();
    PALETTE.get_or_init(||if std::env::var("LENZ_APPEARANCE").is_ok_and(|s|s=="light"){&lenz::theme::LIGHT}else{&lenz::theme::DARCULA})
}
pub fn initial_palette()-> &'static lenz::theme::Palette {
    #[cfg(test)] let palette=palette();
    #[cfg(not(test))] let palette=&lenz::theme::DARCULA;
    palette
}
pub use lenz_terminal_ui::frame::color;
pub fn style_with(palette:&lenz::theme::Palette)->Style { Style::default().fg(color(palette.fg)).bg(color(palette.bg)) }

const MENU_HINT:&str="Enter selects · Esc closes";
#[derive(Clone)]
pub struct Item<A> { pub label:Cow<'static,str>, pub action:A, pub active:bool, pub disabled:Option<Cow<'static,str>>, pub choices:Vec<Item<A>>, overflow:bool,at:At,
    /// One of several choices side by side: the current one stays as it is when clicked.
    radio:bool,
    /// A filled button; the window's main one in the accent colour.
    button:Option<bool> }
/// Where on the bar an item sits: from the left, in the middle (a pull request's tabs), at the right end, or the command
/// field, which takes the free middle and gives way first.
#[derive(Clone,Copy,PartialEq,Eq)]
enum At {Left,Center,Right,Field}
impl<A> Item<A> {
    pub fn new(label:impl Into<Cow<'static,str>>,action:A)->Self {Self{label:label.into(),action,active:false,disabled:None,choices:Vec::new(),overflow:false,at:At::Left,radio:false,button:None}}
    pub fn center(mut self)->Self {self.at=At::Center;self}
    pub fn right(mut self)->Self {self.at=At::Right;self}
    pub fn field(mut self)->Self {self.at=At::Field;self}
    pub fn radio(mut self)->Self {self.radio=true;self}
    pub fn button(mut self,main:bool)->Self {self.button=Some(main);self.at=At::Right;self}
    pub fn active(mut self,on:bool)->Self {self.active=on;self}
    pub fn disabled(mut self,why:Option<&'static str>)->Self {self.disabled=why.map(Cow::Borrowed);self}
    pub fn disabled_message(mut self,why:Option<String>)->Self {self.disabled=why.map(Cow::Owned);self}
    pub fn choices(mut self,choices:Vec<Item<A>>)->Self {self.choices=choices;self}
    pub fn overflow(mut self)->Self {self.overflow=true;self}
}
pub struct Bar<A> {
    items:Vec<Item<A>>, hits:Vec<(usize,Rect)>, selected:Option<usize>,
    /// What the window looks at (its name, then the branch or selection), after the left items.
    pub title:(String,String),
    /// Between the two: a filled label for what needs attention, and its fill.
    pub badge:Option<(String,u32)>,
    dropdown:Option<usize>, path:Vec<usize>, row:usize, menu_first:usize, popup:Rect, bounds:Rect, notice:Option<Cow<'static,str>>,
    painted:Option<Buffer>,paint_revision:u64,paint_focus:Option<usize>,paint_title:(String,String),paint_badge:Option<(String,u32)>,
}
impl<A> Default for Bar<A> {
    fn default()->Self {Self{items:Vec::new(),hits:Vec::new(),selected:None,title:Default::default(),badge:None,dropdown:None,path:Vec::new(),row:0,menu_first:0,popup:Rect::default(),bounds:Rect::default(),notice:None,painted:None,paint_revision:0,paint_focus:None,paint_title:Default::default(),paint_badge:None}}
}
impl<A:Copy> Bar<A> {
    pub fn focused(&self)->bool {self.selected.is_some()}
    pub fn menu_open(&self)->bool { self.dropdown.is_some() || self.notice.is_some() }
    pub fn draw_with_theme(&mut self,frame:&mut Frame,area:Rect,items:Vec<Item<A>>,palette:&lenz::theme::Palette,revision:u64)->Rect {
        let items=compact(items,area.width);
        // A file switch can replace text controls with image controls while a menu is open.
        if self.dropdown.is_some_and(|i|self.items.get(i).zip(items.get(i)).is_none_or(|(old,new)|old.label!=new.label||old.choices.iter().map(|r|&r.label).ne(new.choices.iter().map(|r|&r.label)))) || self.selected.is_some_and(|i|i>=items.len()){self.close();}
        let reuse=self.paint_revision==revision&&self.bounds==area&&self.paint_focus==self.selected&&self.paint_title==self.title&&self.paint_badge==self.badge&&self.items.len()==items.len()
            &&self.items.iter().zip(&items).all(|(old,new)|old.label==new.label&&old.active==new.active&&old.disabled==new.disabled);
        self.paint_revision=revision;self.bounds=area;self.items=items;
        if area.width==0||area.height==0{self.painted=None;self.hits.clear();return area;}
        if reuse && let Some(painted)=&self.painted {
            // Only the bar's one cell row is cached, never a document.
            copy_rows(painted,frame.buffer_mut(),painted.area);
            return Rect::new(area.x,area.y+1,area.width,area.height-1);
        }
        self.hits.clear();
        let header=style_with(palette).bg(color(palette.header_bg));let dim=header.fg(color(palette.dim));
        frame.buffer_mut().set_style(Rect{height:1,..area},header);
        let total=|items:&[Item<A>],at:At|items.iter().filter(|i|i.at==at).map(width_of).sum::<u16>();
        let mut put=|items:&[Item<A>],at:At,mut x:u16|{
            for (i,item) in items.iter().enumerate().filter(|(_,item)|item.at==at) {
                let w=width_of(item).min(area.right().saturating_sub(x));
                if w==0 {break;}
                self.hits.push((i,Rect::new(x,area.y,w,1)));x+=w;
            }
            x
        };
        let mut x=put(&self.items,At::Left,area.x);
        let end=area.right().saturating_sub(total(&self.items,At::Right)).max(x);
        put(&self.items,At::Right,end);
        // the title keeps a quarter of the bar; tabs in the middle come before it, the command field after
        let tabs=total(&self.items,At::Center);
        let room=(area.width/4).clamp(14,40).min(end.saturating_sub(x+tabs+4));
        if room>=4 {
            let buf=frame.buffer_mut();
            let name=lenz_terminal_ui::frame::fit(&self.title.0,room);
            let limit=x+1+room;
            x=lenz_terminal_ui::frame::text(buf,x+1,area.y,limit,&name,header.add_modifier(Modifier::BOLD));
            let limit=if let Some((label,fill))=&self.badge {
                let w=label.width() as u16+2;
                if x+w+2<=end {x=lenz_terminal_ui::frame::text(buf,x+2,area.y,end,&format!(" {label} "),header.bg(color(*fill)).fg(color(palette.readable_on(palette.fg,*fill))));}
                // whole or not at all beside it
                let whole=x+2+self.title.1.width() as u16;if whole<end {whole}else{x}
            }else{limit};
            if limit>=x+6 {x=lenz_terminal_ui::frame::text(buf,x+2,area.y,limit,&lenz_terminal_ui::frame::fit(&self.title.1,limit-x-2),dim);}
        }
        let middle=|w:u16|(area.x+area.width.saturating_sub(w)/2).min(end.saturating_sub(w+2)).max(x+2);
        if tabs>0 {put(&self.items,At::Center,middle(tabs));}
        else if let Some(i)=self.items.iter().position(|item|item.at==At::Field) {
            let w=end.saturating_sub(x+4).min(46);
            if w>=20 {self.hits.push((i,Rect::new(middle(w),area.y,w,1)));}
        }
        self.hits.sort_by_key(|(i,_)|*i);
        // the keyboard moves over what is on screen
        if self.selected.is_some_and(|at|!self.hits.iter().any(|(i,_)|*i==at)) {self.selected=self.hits.first().map(|(i,_)|*i);}
        for &(index,rect) in &self.hits {
            let Some(item)=self.items.get(index)else{continue;};let selected=self.selected==Some(index);
            let bg=if selected {palette.menu_selected(palette.header_bg)}else if item.active {palette.selected_bg}else if item.at==At::Field {palette.bg}else{palette.header_bg};
            let plain=if item.active {lenz_terminal_ui::frame::on(palette)}else{style_with(palette)};
            let s=plain.bg(color(bg)).fg(color(if item.disabled.is_some()||item.at==At::Field{palette.dim}else{palette.fg})).add_modifier(if selected{Modifier::BOLD|Modifier::UNDERLINED}else{Modifier::empty()});
            // buttons stand one column apart
            let (rect,s)=if let Some(main)=item.button {
                let fill=if main&&item.disabled.is_none() {palette.accent}else{lenz::theme::blend(palette.fg,palette.header_bg,if selected {30}else{16})};
                let ink=if item.disabled.is_some() {palette.dim}else if main {palette.bg}else{palette.fg};
                (Rect{width:rect.width.saturating_sub(1),..rect},s.bg(color(fill)).fg(color(palette.readable_on(ink,fill))).add_modifier(if main {Modifier::BOLD}else{Modifier::empty()}))
            }else{(rect,s)};
            frame.buffer_mut().set_style(rect,s);
            crate::visual::safe_text(frame.buffer_mut(),rect,&format!(" {} ",item.label),s);
            if item.at==At::Field {crate::visual::safe_text(frame.buffer_mut(),Rect::new(rect.right()-4,rect.y,3,1),"F10",s);}
        }
        let rect=Rect{height:1,..area};let mut painted=Buffer::empty(rect);
        copy_rows(frame.buffer_mut(),&mut painted,rect);self.painted=Some(painted);self.paint_focus=self.selected;self.paint_title.clone_from(&self.title);self.paint_badge.clone_from(&self.badge);
        Rect::new(area.x,area.y+1,area.width,area.height-1)
    }
    fn activate(&mut self,index:usize)->Option<A> {
        let item=self.items.get(index)?;
        if item.radio&&item.active {self.close();return None;}
        if let Some(reason)=&item.disabled {self.selected=Some(index);self.notice=Some(reason.clone());return None;}
        self.notice=None;
        if !item.choices.is_empty() {
            self.selected=Some(index);self.dropdown=Some(index);self.path.clear();
            self.row=item.choices.iter().position(|r|r.active).unwrap_or(0);self.menu_first=0;None
        } else {let action=item.action;self.close();Some(action)}
    }
    /// Open the dropdown of the drawn item labelled `label`, as a click on it would; false when it is not drawn.
    pub fn open(&mut self,label:&str)->bool {
        let Some(index)=self.hits.iter().map(|&(i,_)|i).find(|&i|self.items.get(i).is_some_and(|item|item.label==label&&!item.choices.is_empty()))else{return false;};
        self.activate(index);self.dropdown==Some(index)
    }
    pub fn close(&mut self) {self.selected=None;self.dropdown=None;self.path.clear();self.notice=None;self.popup=Rect::default();}
    fn menu_rows(&self)->&[Item<A>] {
        let Some(mut item)=self.dropdown.and_then(|index|self.items.get(index))else{return &[];};
        for &index in &self.path {let Some(child)=item.choices.get(index)else{return &[];};item=child;}
        &item.choices
    }
    fn choose_row(&mut self,index:usize)->Option<A> {
        let row=self.menu_rows().get(index)?.clone();
        if let Some(reason)=row.disabled {self.row=index;self.notice=Some(reason);return None;}
        if row.radio&&row.active {self.close();return None;}
        self.notice=None;
        if !row.choices.is_empty(){self.path.push(index);self.row=row.choices.iter().position(|r|r.active).unwrap_or(0);self.menu_first=0;return None;}
        let action=row.action;self.close();Some(action)
    }
    fn menu_back(&mut self) {if let Some(index)=self.path.pop(){self.row=index;self.menu_first=0;self.notice=None;}else{self.close();}}
    pub fn handle(&mut self,event:&Event)->(bool,Option<A>) {
        match event {
            Event::Key(key) if key.kind!=KeyEventKind::Release => {
                if key.code==KeyCode::F(10) {if self.selected.is_some(){self.close();}else{self.selected=Some(0);}return(true,None);}
                let Some(at)=self.selected else{return(false,None)};
                if self.dropdown.is_some() {
                    let last_row=self.menu_rows().len().saturating_sub(1);
                    match key.code {
                        KeyCode::Esc=>self.close(),
                        KeyCode::Left|KeyCode::BackTab=>self.menu_back(),
                        KeyCode::Up=>self.row=self.row.saturating_sub(1),
                        KeyCode::Down=>self.row=(self.row+1).min(last_row),
                        KeyCode::Home=>self.row=0,KeyCode::End=>self.row=last_row,
                        KeyCode::PageUp=>self.row=self.row.saturating_sub(8),KeyCode::PageDown=>self.row=(self.row+8).min(last_row),
                        KeyCode::Enter|KeyCode::Right|KeyCode::Char(' ')=>return(true,self.choose_row(self.row)),
                        _=>{}
                    }
                } else {
                    let step=|forward:bool|{let mut shown=self.hits.iter().map(|(i,_)|*i);if forward{shown.find(|&i|i>at)}else{shown.rfind(|&i|i<at)}};
                    match key.code {
                        KeyCode::Esc=>self.close(),
                        KeyCode::Left|KeyCode::BackTab=>self.selected=step(false).or(Some(at)),
                        KeyCode::Right|KeyCode::Tab=>self.selected=step(!key.modifiers.contains(KeyModifiers::SHIFT)).or(Some(at)),
                        KeyCode::Home=>self.selected=self.hits.first().map(|(i,_)|*i).or(Some(at)),KeyCode::End=>self.selected=self.hits.last().map(|(i,_)|*i).or(Some(at)),
                        KeyCode::Enter|KeyCode::Down|KeyCode::Char(' ')=>return(true,self.activate(at)),
                        _=>{}
                    }
                }
                (true,None)
            }
            Event::Mouse(mouse) if mouse.kind==MouseEventKind::Down(MouseButton::Left)=>{
                let point=(mouse.column,mouse.row).into();
                if self.dropdown.is_some() && self.popup.contains(point) {
                    if mouse.row>self.popup.y&&mouse.row<self.popup.bottom().saturating_sub(if self.popup.height>=4{2}else{1}) {
                        let row=self.menu_first+usize::from(mouse.row-self.popup.y-1);return(true,self.choose_row(row));
                    }
                    return(true,None);
                }
                if let Some(&(index,_))=self.hits.iter().find(|(_,rect)|rect.contains(point)) {return(true,self.activate(index));}
                if self.selected.is_some(){self.close();return(true,None);}
                (false,None)
            }
            Event::Mouse(mouse) if self.dropdown.is_some() || self.notice.is_some()=>{
                if self.dropdown.is_some() {let last=self.menu_rows().len().saturating_sub(1);match mouse.kind {MouseEventKind::ScrollUp=>self.row=self.row.saturating_sub(3),MouseEventKind::ScrollDown=>self.row=(self.row+3).min(last),_=>{}}}
                (true,None)
            }
            Event::Paste(_) if self.dropdown.is_some()=>(true,None),
            _=>(false,None)
        }
    }
    pub fn draw_menu_with_theme(&mut self,frame:&mut Frame,palette:&lenz::theme::Palette) {
        let Some(index)=self.dropdown else{
            if let Some(reason)=&self.notice {let area=self.bounds;if area.width>2&&area.height>2{let height=area.height.min(3);let rect=Rect::new(area.x,area.y+area.height-height,area.width,height);lenz_terminal_ui::frame::popup(frame.buffer_mut(),rect,"",palette);crate::visual::safe_text(frame.buffer_mut(),Rect::new(rect.x+1,rect.y+1,rect.width-2,1),reason,style_with(palette).bg(color(palette.status_bg)));}}
            return;
        };
        if self.items.get(index).is_none(){self.close();return;}
        let rows=self.menu_rows().to_vec();
        let mut title=match self.items[index].label.trim_end_matches(" ▾") {"☰"=>"Lenz",label=>label}.to_string();
        let mut item=&self.items[index];for &index in &self.path {if let Some(child)=item.choices.get(index){title.push_str(" / ");title.push_str(child.label.trim_end_matches(" ▾"));item=child;}}
        let area=self.bounds;if area.width<4||area.height<4{return;}
        let width=(rows.iter().map(|r|r.label.width()).max().unwrap_or(0).max(MENU_HINT.width())as u16+6).min(area.width);
        let height=(rows.len()as u16+3).min(area.height.saturating_sub(1));
        let anchor=self.hits.iter().find(|(i,_)|*i==index).map_or(area,|(_,r)|*r);
        self.popup=Rect::new(anchor.x.min(area.right()-width),(anchor.y+1).min(area.bottom()-height),width,height);
        lenz_terminal_ui::frame::popup(frame.buffer_mut(),self.popup,&title,palette);
        let visible=height.saturating_sub(3).max(1)as usize;
        self.menu_first=if self.row<self.menu_first{self.row}else if self.row>=self.menu_first+visible{self.row.saturating_add(1).saturating_sub(visible)}else{self.menu_first};
        self.menu_first=self.menu_first.min(rows.len().saturating_sub(visible));
        for (i,row) in rows.iter().enumerate().skip(self.menu_first).take(visible) {
            let rect=Rect::new(self.popup.x+1,self.popup.y+1+(i-self.menu_first) as u16,width-2,1);
            let bg=if self.row==i{palette.menu_selected(palette.status_bg)}else{palette.status_bg};
            let s=style_with(palette).bg(color(bg)).fg(color(if row.disabled.is_some(){palette.dim}else{palette.fg}));
            frame.buffer_mut().set_style(rect,s);
            crate::visual::safe_text(frame.buffer_mut(),rect,&format!(" {} {}",if row.active{"✓"}else{" "},row.label),s);
            if self.row==i {lenz_terminal_ui::frame::mark(frame.buffer_mut(),rect.x,rect.y,palette);}
        }
        lenz_terminal_ui::scroll_thumb(frame.buffer_mut(),self.popup.right()-1,self.popup.y+1,visible.min(usize::from(height.saturating_sub(2))) as u16,(rows.len(),self.menu_first,visible),Style::default().fg(color(palette.fg)).bg(color(palette.status_bg)));
        if height>=4 {let reason=rows.get(self.row).and_then(|r|r.disabled.as_deref()).unwrap_or(MENU_HINT);crate::visual::safe_text(frame.buffer_mut(),Rect::new(self.popup.x+2,self.popup.bottom()-2,width-3,1),reason,style_with(palette).bg(color(palette.status_bg)).fg(color(palette.dim)));}
    }
}

fn width_of<A>(item:&Item<A>)->u16 {if item.at==At::Field {0}else{item.label.width() as u16+2+u16::from(item.button.is_some())}}
// What does not fit moves into ⋯ from the end. Hidden controls retain their short submenus; direct actions take two
// clicks and settings keep their hierarchy.
fn compact<A:Copy>(mut items:Vec<Item<A>>,width:u16)->Vec<Item<A>> {
    if width==0||!items.last().is_some_and(|item|item.overflow) {return items;}
    let Some(mut more)=items.pop()else{return items;};
    let total=|items:&[Item<A>]|items.iter().map(width_of).sum::<u16>();
    let mut keep=items.len();
    if total(&items)+if more.choices.is_empty(){0}else{width_of(&more)}>width {while keep>0&&total(items.get(..keep).unwrap_or_default())+width_of(&more)>width {keep-=1;}}
    let mut hidden=items.split_off(keep);hidden.retain(|item|item.at!=At::Field);
    // ⋯ appears only when something is folded into it
    if hidden.is_empty() && more.choices.is_empty() {return items;}
    // a ⋯ that runs something itself keeps that as its last row once it holds the hidden items
    if more.choices.is_empty() && !hidden.is_empty() {hidden.push(Item::new("All commands…",more.action));}
    hidden.append(&mut more.choices);more.choices=hidden;items.push(more);items

}

pub(crate) fn copy_rows(from:&Buffer,to:&mut Buffer,area:Rect){
    for y in area.y..area.bottom(){let source=from.index_of(area.x,y);let dest=to.index_of(area.x,y);let width=usize::from(area.width);to.content[dest..dest+width].clone_from_slice(&from.content[source..source+width]);}
}
