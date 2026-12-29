use super::*;
use code_core::terminal::{self, Command as T, Panel};

impl App {
    /// The tool window stripe at the screen's left edge (Tool Window Bar, from 100 columns on), as the desktop's: the
    /// Explorer at the top, the windows that share the bottom at its foot; returns the rest of the `screen`.
    pub(super) fn draw_stripe(&self, frame: &mut ratatui::Frame, geometry: &mut Geometry, screen: Rect, p: &Palette) -> Rect {
        use code_core::session::ToolWindow as W;
        let state = self.session.state();
        if !state.tool_window_bar() || state.plain() || screen.width < 100 || screen.height < 8 { return screen }
        const WIDTH: u16 = 3;
        let strip = Rect { width: WIDTH, ..screen };
        fill(frame.buffer_mut(), strip, style(p.fg, p.header_bg));
        for y in strip.top()..strip.bottom() { frame.buffer_mut()[(strip.x + WIDTH - 1, y)].set_symbol("│").set_style(style(p.border, p.header_bg)); }
        let nerd = self.nerd_icons();
        let glyph = |w: Option<W>| match (w, nerd) {
            (None, true) => "\u{f07b}", (None, false) => "≡",
            (Some(W::Terminal), true) => "\u{f120}", (Some(W::Terminal), false) => "$",
            (Some(W::Run), true) => "\u{f04b}", (Some(W::Run), false) => "▶",
            (Some(W::Debug), true) => "\u{f188}", (Some(W::Debug), false) => "◉",
            (Some(W::Agents), true) => "\u{f0e7}", (Some(W::Agents), false) => "✦",
        };
        let mut button = |y: u16, item: Option<W>, shown: bool, id: CommandId, geometry: &mut Geometry| {
            let r = Rect::new(strip.x, y, WIDTH - 1, 1);
            let hot = self.tool_hover == Some(id);
            let st = if shown { lenz_terminal_ui::frame::on(p) } else if hot { style(p.fg, p.selected_bg) } else { style(p.fg, p.header_bg) };
            line(frame.buffer_mut(), r, &format!("{} ", glyph(item)), st);
            geometry.controls.push((id, r));
            geometry.stripe.push((id, r));
        };
        button(strip.y + 1, None, self.tree_shown && state.shows_explorer(), CommandId::ToggleExplorer, geometry);
        let tools = state.tool_windows();
        let mut y = strip.bottom().saturating_sub(1 + 2 * tools.len() as u16);
        for (tool, shown) in tools {
            button(y, Some(tool), shown, tool.command(), geometry);
            y += 2;
        }
        Rect { x: screen.x + WIDTH, width: screen.width - WIDTH, ..screen }
    }

    /// The cells of the agents' panel at the side it is moved to and of the line beside it, and what they leave of `screen`.
    pub(crate) fn place_agents(&mut self, screen: Rect) -> (Option<(Rect, Rect)>, Rect) {
        let columns = usize::from(screen.width);
        if self.session.state().terminal().columns() != columns { self.session.dispatch(Command::Terminal(T::Room(columns))); }
        let Some((side, width)) = self.session.state().agent_dock() else { return (None, screen) };
        let width = self.agent_drag.map_or(width, |dragged| terminal::side_columns(dragged.into(), columns)) as u16;
        let left = side == terminal::Side::Left;
        let area = Rect { x: if left { screen.x } else { screen.right() - width }, width, ..screen };
        // The line between belongs to the rest: the cell to drag.
        let edge = Rect { x: if left { area.right() } else { area.x - 1 }, width: 1, ..screen };
        (Some((area, edge)), Rect { x: if left { edge.right() } else { screen.x }, width: screen.width - width - 1, ..screen })
    }

    /// The agents' panel at the side it is moved to, with the whole height of the `screen`; returns what is left of it for the rest.
    pub(super) fn draw_agents(&mut self, frame: &mut ratatui::Frame, geometry: &mut Geometry, screen: Rect, p: &Palette) -> Rect {
        let (Some((area, edge)), rest) = self.place_agents(screen) else { return screen };
        for y in edge.top()..edge.bottom() { frame.buffer_mut()[(edge.x, y)].set_symbol("│").set_style(style(p.border, p.bg)); }
        geometry.agent_edge = edge;
        if let Some(resized) = self.draw_terminal(frame, geometry, Panel::Agents, area, true, p) { self.session.dispatch(Command::Terminal(resized)); }
        rest
    }

    /// The panels at the bottom: the Terminal panel and, unless it stands at a side, the agents', side by side or the one used last.
    pub(super) fn draw_terminals(&mut self, frame: &mut ratatui::Frame, geometry: &mut Geometry, body: &mut Rect, p: &Palette) {
        let terminal = self.session.state().terminal();
        let shown = self.session.state().bottom_panels(body.height >= 6);
        if shown == [false; 3] { return; }
        let used = terminal.in_use() && Panel::ALL.into_iter().zip(shown).any(|(panel, shown)| shown && panel == terminal.panel());
        // A third of the room, or the share dragged or remembered (shared with the GUI); the files keep 3 rows.
        let height = if body.height < 6 { if used { body.height } else { 0 } } else {
            match self.terminal_resize.or(self.session.state().layout().terminal_permille) {
                Some(k) => (((u32::from(body.height) * k + 500) / 1000) as u16).clamp(3, body.height - 3),
                None => (body.height / 3).max(3),
            }
        };
        for (panel, shown) in Panel::ALL.into_iter().zip(shown) { if shown { geometry.panel_mut(panel).room = *body; } }
        let area = Rect::new(body.x, body.bottom().saturating_sub(height), body.width, height);
        body.height = body.height.saturating_sub(height);
        // The Terminal or the Run panel beside the agents' when both show.
        let left = if (shown[Panel::Shells as usize] || shown[Panel::Run as usize]) && shown[Panel::Agents as usize] { area.width / 2 } else { 0 };
        if left > 0 {
            for y in area.y..area.bottom() { frame.buffer_mut()[(area.x + left, y)].set_symbol("│").set_style(style(p.border, p.bg)); }
        }
        let mut resized = Vec::new();
        for (panel, shown) in Panel::ALL.into_iter().zip(shown) {
            let area = match panel {
                _ if left == 0 => area,
                Panel::Shells | Panel::Run => Rect { width: left, ..area },
                Panel::Agents => Rect { x: area.x + left + 1, width: area.width - left - 1, ..area },
            };
            if shown { resized.extend(self.draw_terminal(frame, geometry, panel, area, true, p)); }
            // A test run's tab: its own tabs below the heading, and its tests in the place of its text.
            if shown && panel == Panel::Run && !self.session.state().test_tabs(true).is_empty() {
                self.draw_tests(frame, geometry, Rect { y: area.y + 1.min(area.height), height: area.height.saturating_sub(1), ..area }, false, p);
            }
        }
        for command in resized { self.session.dispatch(Command::Terminal(command)); }
    }

    /// Draws `panel` (`heading`: with its row of tabs and buttons; inside the Debug window without), and returns the
    /// size its program has to take.
    pub(super) fn draw_terminal(&self, frame: &mut ratatui::Frame, geometry: &mut Geometry, panel: Panel, area: Rect, heading: bool, p: &Palette) -> Option<T> {
        let (all, terminal) = (self.session.state().terminal(), self.session.state().terminal().view(panel));
        geometry.panel_mut(panel).area = area;
        if area.is_empty() { return None; }
        fill(frame.buffer_mut(), area, style(p.fg, p.bg));
        if heading { fill(frame.buffer_mut(), Rect { height: 1, ..area }, style(p.fg, p.header_bg)); }
        // Run's heading: its programs' tabs, Rerun in the place of a new tab.
        let (hide, new) = match panel { Panel::Shells => (CommandId::ShowTerminal, CommandId::NewTerminal), Panel::Agents => (CommandId::ShowAgentPanel, CommandId::StartAgent), Panel::Run => (CommandId::ShowRunWindow, CommandId::Relaunch) };
        let new_label = if panel == Panel::Run { ("↻", "Rerun") } else { ("+", "+ New") };
        let mut x = area.right();
        // A cell of air at the window's edge, where there is room.
        if area.width >= 64 { x -= 1; }
        let dock = (panel == Panel::Agents).then_some((CommandId::MoveAgentPanel,"⇄","Move"));
        // Run's Stop is its front tab's program's, and asks nothing.
        let stop = if panel == Panel::Run { CommandId::StopLaunch } else { CommandId::StopTerminal };
        let buttons = if heading { vec![(stop,"!","Stop"), (CommandId::CloseTerminal,"×","Close"), (hide,"_","Hide")] } else { Vec::new() };
        let more = if heading { vec![(new,new_label.0,new_label.1), (CommandId::NextTerminal,">",">"), (CommandId::PreviousTerminal,"<","<")] } else { Vec::new() };
        for (id,short,long) in buttons.into_iter().chain(dock.filter(|_| heading)).chain(more) {
            let label = if area.width >= 64 { long } else { short };
            let gap = if area.width >= 64 { 2 } else { 1 };
            let width = (label.width() as u16 + gap).min(x.saturating_sub(area.x));
            if width == 0 { break; }
            x -= width;
            let rect = Rect::new(x,area.y,width,1);
            let fg = if self.session.panel_disabled(panel,id).is_some() { p.dim } else { p.fg };
            line(frame.buffer_mut(),rect,&format!("{:gap$}{label}", "", gap = usize::from(gap)),style(fg,p.header_bg));
            geometry.controls.push((id,rect));
        }
        let active_id = terminal.active().map(|t|t.id());
        // Always reveal the active tab; Previous/Next and F10 reach tabs that do not fit.
        let active_index = terminal.tabs().position(|t|Some(t.id()) == active_id).unwrap_or(0);
        let width = x.saturating_sub(area.x);
        let start = if terminal.tabs().take(active_index + 1).map(|t|t.title().width() + t.error().map_or(0, UnicodeWidthStr::width) + 4).sum::<usize>() > width as usize { active_index } else { 0 };
        let mut at = area.x;
        for tab in terminal.tabs().skip(start).filter(|_| heading) {
            if at >= x { break; }
            let label = if let Some(error) = tab.error() { format!(" {}: {error} ",tab.title()) } else { format!(" {}{} ",tab.title(),if tab.running() { "" } else if tab.starting() { "…" } else { " ·" }) };
            let w = (label.width() as u16).min(x - at);
            let rect = Rect::new(at,area.y,w,1);
            let selected = Some(tab.id()) == active_id;
            line(frame.buffer_mut(),rect,&code_core::chrome::ellipsize(&label,w as usize),style(if tab.error().is_some() { p.error } else if selected { p.accent } else { p.fg },if selected { p.selected_bg } else { p.header_bg }).add_modifier(if selected { Modifier::BOLD } else { Modifier::empty() }));
            geometry.panel_mut(panel).tabs.push((tab.id(),rect));
            at += w;
        }
        let finding = terminal.find().is_some();
        // A test run's own tabs are a second row, on each of them: its program keeps its size.
        let own_tabs = heading && panel == Panel::Run && !self.session.state().test_tabs(true).is_empty();
        let head = u16::from(heading) + u16::from(own_tabs);
        let find_rows = u16::from(finding && area.height > head);
        if find_rows > 0 && let Some(query) = terminal.find() {
            line(frame.buffer_mut(),Rect::new(area.x,area.y+head,area.width,1),"Find: ",style(p.accent,p.header_bg));
            let label=all.find_label(area.width as usize,"").unwrap_or_default();
            let hint=label.rsplit_once('▏').map_or("",|(_,hint)|hint);
            let hint_w=(lenz_content::wrap::width(hint) as u16).min(area.width.saturating_sub(14));
            if hint_w>0 {line(frame.buffer_mut(),Rect::new(area.right()-hint_w,area.y+head,hint_w,1),hint,style(p.dim,p.header_bg));}
            lenz_terminal_ui::paint(frame,lenz_terminal_ui::Field{text:query,cursor:all.find_cursor(),area:Rect::new(area.x+6.min(area.width),area.y+head,area.width.saturating_sub(6+hint_w),1),active:terminal.focused()},style(p.fg,p.header_bg),style(p.fg,p.selected_bg));
        }
        let cells = Rect::new(area.x,area.y.saturating_add(head+find_rows),area.width,area.height.saturating_sub(head+find_rows));
        let behind = own_tabs && self.session.state().tests_in_run_window();
        let layout = geometry.panel_mut(panel);
        (layout.cells, layout.active) = (if behind { Rect::default() } else { cells }, active_id);
        if behind {
            // Its tests are drawn there.
        } else if let Some(tab) = terminal.active() {
            if let Some(screen) = tab.frame() {
                layout.frame = Some(screen.clone());
                for row in 0..screen.rows.min(cells.height as usize) {
                    for column in 0..screen.columns.min(cells.width as usize) {
                        let Some(cell) = screen.cells.get(row.saturating_mul(screen.columns).saturating_add(column)) else { continue };
                        if cell.wide_spacer { continue; }
                        let mut st = style(cell.fg.unwrap_or(p.fg),cell.bg.unwrap_or(p.bg));
                        if cell.search_match && terminal.find().is_some_and(|query| screen.search.as_ref().is_some_and(|(q,result)| q == query && result == &Some(true))) { st = st.bg(color(p.found_bg)); }
                        else if cell.selected { st = st.bg(color(p.selected_bg)); }
                        for (enabled,modifier) in [(cell.bold,Modifier::BOLD),(cell.italic,Modifier::ITALIC),(cell.underline,Modifier::UNDERLINED),(cell.strikeout,Modifier::CROSSED_OUT),(cell.dim,Modifier::DIM)] { if enabled { st = st.add_modifier(modifier); } }
                        line(frame.buffer_mut(),Rect::new(cells.x + column as u16,cells.y + row as u16,(cells.width - column as u16).min(2),1),if cell.text.is_empty() { " " } else { &cell.text },st);
                    }
                }
                if terminal.focused() && !finding && self.modal.is_none() && let Some((row,column)) = screen.cursor
                    && row < cells.height as usize && column < cells.width as usize {
                    frame.set_cursor_position((cells.x + column as u16,cells.y + row as u16));
                }
            } else {
                line(frame.buffer_mut(),cells,tab.error().unwrap_or(tab.status()),style(if tab.error().is_some() { p.error } else { p.dim },p.bg));
            }
        } else if panel == Panel::Agents {
            let (agents,mut row) = ([CommandId::StartClaudeCode, CommandId::StartPi],cells.y);
            for (n,id) in agents.into_iter().enumerate() {
                if row >= cells.bottom() { break; }
                let Some((icon,name)) = id.agent() else { continue };
                let (label,off) = (format!("[ {} {name:<11} ]",icon.glyph),self.session.disabled(id));
                let button = Rect::new(cells.x,row,label.width() as u16,1).intersection(cells);
                line(frame.buffer_mut(),button,&label,style(if off.is_some() { p.dim } else { p.fg },p.bg));
                let sign = Rect::new(cells.x + 2,row,1,1).intersection(button);
                if off.is_none() && !sign.is_empty() { line(frame.buffer_mut(),sign,&icon.glyph.to_string(),style(icon.color_on(p,p.bg),p.bg)); }
                if !button.is_empty() { geometry.controls.push((id,button)); }
                let rest = Rect::new(button.right(),row,cells.right() - button.right(),1);
                row += 1;
                let Some(why) = off else { continue };
                // Why not, beside the button or, where it does not fit there, below it while the next agents keep their rows.
                let below = if why.width() < rest.width as usize { Vec::new() } else { wrap_text(why,cells.width.saturating_sub(2).into()) };
                if below.is_empty() || below.len() + agents.len() - n - 1 > usize::from(cells.bottom() - row) {
                    line(frame.buffer_mut(),rest,&code_core::chrome::ellipsize(&format!(" {why}"),rest.width as usize),style(p.fg,p.bg));
                } else {
                    for text in below { line(frame.buffer_mut(),Rect::new(cells.x,row,cells.width,1),&format!("  {text}"),style(p.fg,p.bg)); row += 1; }
                }
            }
        } else { line(frame.buffer_mut(),cells,"Terminal · + New · F10 commands",style(p.dim,p.bg)); }
        let columns = (cells.width as usize).clamp(2, 512);
        let rows = (cells.height as usize).clamp(1, 256);
        // A stopped tab keeps its last screen but has no process to resize.
        let tab = terminal.active().filter(|t| !cells.is_empty() && t.running())?;
        tab.frame().filter(|screen| screen.columns != columns || screen.rows != rows)?;
        Some(T::At { id: tab.id(), command: Box::new(T::Resize { columns, rows }) })
    }
}
