//! Native cell geometry and input translation; lifecycle and terminal content belong to the core.
use super::*;
use gpui::{point, size};
use code_core::terminal::{self, Command as TerminalCommand, Panel, Side};

#[derive(Default)]
pub(super) struct Ui {
    pub marked: Option<(terminal::Id, String)>,
    pub mark_selection: std::ops::Range<usize>,
    pub suppress_commit: Option<(terminal::Id, String)>,
    pub path_context: Option<Result<Command,String>>,
    pub mouse_capture: Option<(terminal::Id,u8)>,
    pub hover: Option<(terminal::Id,usize,usize)>,
    /// The start button under the pointer.
    pub hot: Option<CommandId>,
    /// The button of a heading under the pointer, and where the pointer came onto it.
    pub tip: Option<(Panel, CommandId, gpui::Point<Pixels>)>,
    pub wheel: f32,
    pub external_paths: Option<Vec<PathBuf>>,
    pub explorer_drag: Option<(Arc<str>, f32, f32, bool)>,
}

/// The room of the × in the shown terminal's tab, at a 13 px font.
const CLOSE_W: f32 = 22.0;

pub(super) struct TerminalLayout {
    pub bounds: Bounds<Pixels>,
    /// The height of the heading with the tabs and the buttons.
    pub header: f32,
    pub grid: Bounds<Pixels>,
    pub find: Option<Bounds<Pixels>>,
    pub buttons: Vec<(Bounds<Pixels>, CommandId, &'static str)>,
    pub tabs: Vec<(Bounds<Pixels>, terminal::Id, String, bool)>,
    /// What an empty agents' panel offers.
    pub start: Vec<(Bounds<Pixels>, CommandId)>,
    /// Why one of them cannot start: its lines, beside the button or below it.
    pub reasons: Vec<(gpui::Point<Pixels>, String)>,
}

impl ReaderView {
    /// Gives the agents' panel its part of a view `full` wide when it stands at a side. [`ReaderView::width`] is the rest, from x 0 on: the
    /// panel lies left or right of it, and the files and their bars know nothing of it.
    pub(super) fn place_agents(&mut self, full: f32) {
        let window = self.columns(full);
        if self.session.state().terminal().columns() != window { self.session.dispatch(Command::Terminal(TerminalCommand::Room(window))); }
        if !matches!(self.drag, Some(super::Drag::Agents { .. })) { self.agent_drag = None; }
        self.dock = self.session.state().agent_dock().map(|(side, columns)| {
            let columns = self.agent_drag.map_or(columns, |dragged| terminal::side_columns(dragged, window));
            (side, (columns as f32 * self.char_w).ceil() + EDGE)
        });
        // The tool window stripe at the left edge, while the window has room for it; a host has its own panels.
        self.stripe = if self.session.state().tool_window_bar() && !self.session.state().plain() && full >= frame::STRIPE_MIN_WINDOW { frame::stripe_w() } else { 0.0 };
        self.width = full - self.dock.map_or(0.0, |(_, width)| width) - self.stripe;
    }

    /// The panels at the bottom, in the order of [`Panel::ALL`].
    fn at_the_bottom(&self) -> [bool; 3] { self.session.state().bottom_panels(self.terminal_room().1 >= ROOM * line_h()) }

    /// The height of the panels at the bottom, the Terminal panel and the agents' unless it stands at a side: a third of the room below the toolbar, or the share dragged or remembered
    /// (shared with the terminal editor), in whole rows; the files keep three rows.
    pub(super) fn terminal_height(&self) -> f32 {
        let shown = self.at_the_bottom();
        if shown == [false; 3] { return 0.0; }
        let (bottom, available) = self.terminal_room();
        if available >= ROOM * line_h() {
            let share = self.layout.terminal_permille.map_or(1.0 / 3.0, |k| k as f32 / 1000.0);
            let most = (available / line_h()).floor() - 3.0;
            // Its heading is as tall as every panel's, which is more than a row.
            ((available * share / line_h()).floor().clamp(2.0, most.max(2.0)) * line_h() + tabs_h() - line_h()).min(available - 3.0 * line_h())
        }
        else if self.session.state().terminal().in_use() && shown[self.session.state().terminal().panel() as usize] { (bottom - self.bar_h().min(bottom)).max(line_h().min(bottom)).min(bottom) }
        else { 0.0 }
    }

    /// The bottom of the room the terminal shares with the files, and that room's height below the toolbar.
    pub(super) fn terminal_room(&self) -> (f32, f32) {
        let bottom = (self.height - self.status_h() - self.activity_height()).max(0.0);
        (bottom, (bottom - self.body_y()).max(0.0))
    }

    /// The top edge and the height of the panels at the bottom (`None`: no panel), as [`ReaderView::terminal_layout`] places them.
    fn terminal_top(&self) -> Option<(f32, f32)> {
        let height = self.terminal_height();
        (height > 0.0).then(|| ((self.height - self.status_h() - self.activity_height() - height).max(0.0), height))
    }

    /// Whether `at` is on the panels' top edge, which drags its height. Asked on every pointer move, so it
    /// places only the edge, not the panel's tabs and buttons.
    pub(super) fn on_terminal_edge(&self, at: gpui::Point<Pixels>) -> bool {
        let (x, y) = (f32::from(at.x), f32::from(at.y));
        self.terminal_top().is_some_and(|(top, _)| (y - top).abs() <= 3.0 && (0.0..self.width).contains(&x))
    }

    /// The side the agents' panel stands at and its width, while it is open there.
    fn docked(&self) -> Option<(Side, f32)> { self.dock.filter(|_| self.session.state().terminal().view(Panel::Agents).shown()) }

    /// The height of the heading of a panel at a side: it continues the toolbar, or in a host's window the tabs.
    fn side_head(&self) -> f32 { if self.host_tabs.is_some() { tabs_h() } else { self.bar_h() } }

    /// Whether `at` is on the edge of the agents' panel at a side, which drags its width: the strip its cells leave free, below the
    /// heading, whose tabs and buttons reach the edge.
    fn on_agent_edge(&self, at: gpui::Point<Pixels>) -> bool {
        let x = f32::from(at.x);
        f32::from(at.y) >= self.side_head() && self.docked().is_some_and(|(side, _)| match side { Side::Left => (-EDGE..0.0).contains(&x), _ => (self.width..self.width + EDGE).contains(&x) })
    }

    /// Where `panel` is, if it is on the screen: the agents' at its side with the whole height; at the bottom both side by side, or
    /// the one used last where there is no room for two.
    pub(super) fn panel_bounds(&self, panel: Panel) -> Option<Bounds<Pixels>> {
        if panel == Panel::Agents && let Some((side, width)) = self.docked() {
            let left = if side == Side::Left { -width } else { self.width };
            return Some(Bounds { origin: point(px(left), px(0.0)), size: size(px(width), px((self.height + self.under).max(0.0))) });
        }
        // The Run tab of a debugged program: in the Debug window's body, on its Output tab.
        if panel == Panel::Run && self.session.state().run_hosted() { return self.debug_output_area; }
        let (top, height) = self.terminal_top()?;
        let (shown, width) = (self.at_the_bottom(), self.width.max(0.0));
        if !shown[panel as usize] { return None; }
        let half = (width / 2.0).round();
        // The Terminal or the Run panel beside the agents' when both show.
        let partner = match panel { Panel::Agents => shown[Panel::Shells as usize] || shown[Panel::Run as usize], _ => shown[Panel::Agents as usize] };
        let (left, width) = match panel {
            _ if !partner => (0.0, width),
            Panel::Shells | Panel::Run => (0.0, half),
            Panel::Agents => (half, width - half),
        };
        Some(Bounds { origin: point(px(left), px(top)), size: size(px(width), px(height)) })
    }

    /// The panel at a window point.
    fn panel_at(&self, at: gpui::Point<Pixels>) -> Option<(Panel, TerminalLayout)> {
        let panel = Panel::ALL.into_iter().find(|p| self.panel_bounds(*p).is_some_and(|b| b.contains(&at)))?;
        Some((panel, self.terminal_layout(panel)?))
    }

    /// The panel the keys go to.
    pub(super) fn keyed_layout(&self) -> Option<TerminalLayout> { self.terminal_layout(self.session.state().terminal().panel()) }

    pub(super) fn terminal_layout(&self, panel: Panel) -> Option<TerminalLayout> {
        let bounds = self.panel_bounds(panel)?;
        let (left, top, height) = (f32::from(bounds.left()), f32::from(bounds.top()), f32::from(bounds.size.height));
        // Inside the Debug window: no heading of its own (the window's tabs name it), the cells in its body.
        if panel == Panel::Run && self.session.state().run_hosted() {
            let pad = ui_scale(12.0).min(f32::from(bounds.size.width) / 2.0);
            let grid = Bounds { origin: point(px(left + pad), px(top + ui_scale(4.0))), size: size(bounds.size.width - px(2.0 * pad), px((height - ui_scale(4.0)).max(0.0))) };
            return Some(TerminalLayout { bounds, header: 0.0, grid, find: None, buttons: Vec::new(), tabs: Vec::new(), start: Vec::new(), reasons: Vec::new() });
        }
        let edge = self.docked().filter(|_| panel == Panel::Agents).map(|(side, _)| side);
        let header = if edge.is_some() { self.side_head() } else { tabs_h() }.min(height);
        let state = self.session.state().terminal().view(panel);
        // A test run has a row of tabs of its own, on each of them, so that its program keeps its size.
        let above = header + if panel == Panel::Run && !self.session.state().test_tabs(true).is_empty() { super::debug_panel::window_tabs_h().min(height - header) } else { 0.0 };
        let find_h = if state.find().is_some() { line_h().min((height-above).max(0.0)) } else { 0.0 };
        let find = (find_h > 0.0).then(|| Bounds { origin: point(px(left), px(top+above)), size: size(bounds.size.width, px(find_h)) });
        // At a side the cells leave the edge that drags free.
        let (inset, free) = match edge { Some(Side::Left) => (0.0, EDGE), Some(_) => (EDGE, EDGE), None => { let pad = ui_scale(12.0).min(f32::from(bounds.size.width) / 2.0); (pad, pad) } };
        let grid = Bounds { origin: point(px(left + inset), px(top + above + find_h)), size: size(bounds.size.width - px(free), px((height - above - find_h).max(0.0))) };
        let right = f32::from(bounds.size.width);
        // A narrow heading has signs for its buttons, so that the name in front stays readable.
        // Run's are the debug toolbar's icons at every width: the same two commands (their tooltips name them).
        let words = panel != Panel::Run && self.columns(right) >= WORDS;
        // Run's heading: its programs' tabs, Rerun in the place of a new tab.
        let (hide, new) = match panel { Panel::Shells => (CommandId::ShowTerminal, CommandId::NewTerminal), Panel::Agents => (CommandId::ShowAgentPanel, CommandId::StartAgent), Panel::Run => (CommandId::ShowRunWindow, CommandId::Relaunch) };
        let dock = (panel == Panel::Agents).then_some((CommandId::MoveAgentPanel, "Move", "⇄"));
        let new = if panel == Panel::Run { (new, "↻", "↻") } else { (new, "+", "+") };
        // Run's Stop is its front tab's program's, and asks nothing.
        let stop = if panel == Panel::Run { CommandId::StopLaunch } else { CommandId::StopTerminal };
        let signs: Vec<_> = [(CommandId::PreviousTerminal, "‹", "‹"), (CommandId::NextTerminal, "›", "›"), new].into_iter().chain(dock)
            .chain([(stop, "Stop", "■"), (hide, "×", "×")]).map(|(id, word, sign)| (id, if words { word } else { sign })).collect();
        let mut buttons = self.heading_buttons(left, right, top, signs);
        for (b, ..) in &mut buttons { b.size.height = px(header); }
        // The tabs end where the first button starts.
        let right = buttons.first().map_or(right, |(b, ..)| f32::from(b.left()) - left).max(0.0);
        let active = state.active().map(|t| t.id());
        let labels: Vec<_> = state.tabs().map(|tab| if !tab.running() && !tab.status().is_empty() {format!("{} · {}",tab.title(),tab.status())} else {tab.title().into_owned()}).collect();
        let mut widths = labels.iter().map(|label| (self.ui.width(label, ui_size(), false) + ui_scale(20.0)).min(right.max(self.char_w))).collect::<Vec<_>>();
        let selected = state.tabs().position(|t| Some(t.id()) == active).unwrap_or(0);
        // The shown tab ends in its own ×, as a file's tab does.
        if let Some(w) = widths.get_mut(selected) { *w = (*w + ui_scale(CLOSE_W)).min(right.max(self.char_w)); }
        let end: f32 = widths.iter().take(selected + 1).sum();
        let start: f32 = widths.iter().take(selected).sum();
        let mut x = -(end - right).max(0.0).min(start);
        let tabs = state.tabs().zip(widths).zip(labels).filter_map(|((tab,width),label)| {
            let a = x.max(0.0); let b = (x + width).min(right); x += width;
            if b > a {Some((Bounds { origin: point(px(left+a),px(top)), size: size(px(b-a),px(header)) },tab.id(),label,Some(tab.id()) == active))} else {None}
        }).collect::<Vec<_>>();
        if let Some((b, ..)) = tabs.iter().find(|(b, _, _, on)| *on && f32::from(b.size.width) >= ui_scale(2.0 * CLOSE_W)) {
            let w = px(ui_scale(CLOSE_W));
            buttons.push((Bounds { origin: point(b.right() - w, b.top()), size: size(w, b.size.height) }, CommandId::CloseTerminal, "×"));
        }
        let starts: &[CommandId] = if panel == Panel::Agents && active.is_none() { &[CommandId::StartClaudeCode, CommandId::StartPi] } else { &[] };
        let name = starts.iter().filter_map(|id| id.agent()).map(|(_, name)| lenz_content::wrap::width(name)).max().unwrap_or(0);
        let wide = (name as f32 + 4.0) * self.char_w + super::icon_w(true);
        let (mut start, mut reasons, mut y) = (Vec::new(), Vec::new(), line_h() * 0.5);
        for id in starts {
            let button = Bounds { origin: grid.origin + point(px(2.0 * self.char_w), px(y)), size: size(px(wide), px(line_h() * 1.5)) };
            start.push((button, *id));
            y += line_h() * 2.0;
            let Some(why) = self.session.disabled(*id) else { continue };
            // Why not: beside the button or, where it does not fit there, below it.
            let beside = button.origin + point(px(wide + self.char_w), px(line_h() * 0.25));
            if beside.x + px(lenz_content::wrap::width(why) as f32 * self.char_w) <= grid.right() { reasons.push((beside, why.to_owned())); continue; }
            let columns = self.columns(f32::from(grid.size.width)).saturating_sub(4);
            for line in super::wrap_text(why, columns, usize::MAX) {
                reasons.push((point(button.origin.x, grid.origin.y + px(y)), line));
                y += line_h();
            }
            y += line_h() * 0.5;
        }
        Some(TerminalLayout { bounds, header, grid, find, buttons, tabs, start, reasons })
    }

    pub(super) fn terminal_drop_paths(&mut self, paths: &[PathBuf], at: gpui::Point<Pixels>, cx: &mut Context<Self>) -> bool {
        if self.modal.is_some() || paths.is_empty() { return false; }
        let Some((panel, _)) = self.panel_at(at).filter(|(panel, l)| l.grid.contains(&at) && self.session.state().terminal().view(*panel).active().is_some()) else { return false };
        self.dispatch(Command::Terminal(TerminalCommand::Show(panel)),cx);
        self.dispatch(Command::Terminal(TerminalCommand::Paths(paths.to_vec())),cx);
        true
    }
}

impl ReaderView {
    pub(super) fn terminal_marked(&self) -> Option<&str> {
        let id = self.session.state().terminal().active()?.id();
        self.terminal_ui.marked.as_ref().filter(|(old,_)| *old == id && self.terminal_active()).map(|(_,text)| text.as_str())
    }
    pub(super) fn terminal_active(&self) -> bool {
        self.modal.is_none() && self.session.state().terminal().focused()
    }

    pub(super) fn blur_terminal(&mut self, cx: &mut Context<Self>) {
        if self.session.state().terminal().focused() { self.dispatch(Command::Terminal(TerminalCommand::Focus(false)), cx); }
    }

    pub(super) fn sync_terminal_prompt(&mut self) {
        match (self.session.state().terminal().prompt(), &mut self.modal) {
            (Some(prompt), Some(Modal::StatusDetails { kind: Details::Terminal { ticket }, text, .. })) if *ticket == prompt.ticket => {
                *text = prompt.text.clone();
            }
            // A newer question replaces the open one entirely: its title and buttons, and the ticket they answer.
            (Some(prompt), None | Some(Modal::StatusDetails { kind: Details::Terminal { .. }, .. })) => {
                self.modal_scroll.set(0);
                self.modal = Some(Modal::StatusDetails { title: prompt.title, text: prompt.text.clone(), logo: None, kind: Details::Terminal { ticket: prompt.ticket } });
            }
            (None, Some(Modal::StatusDetails { kind: Details::Terminal { .. }, .. })) => self.modal = None,
            _ => {}
        }
    }

    pub(super) fn terminal_prompt_scroll(&self, ev: &KeyDownEvent) {
        if let Some(l) = self.modal_layout() {
            let maximum = l.lines.len().saturating_sub(l.visible);
            let step = l.visible.saturating_sub(1).max(1);
            self.modal_scroll.set(match ev.keystroke.key.as_str() {
                "home" => 0, "end" => maximum,
                "up" => l.first.saturating_sub(1), "down" => (l.first + 1).min(maximum),
                "pageup" => l.first.saturating_sub(step), "pagedown" => (l.first + step).min(maximum),
                _ => l.first,
            });
        }
    }

    pub(super) fn terminal_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.terminal_active() { return false; }
        let k = &ev.keystroke;
        // Command (Super on Linux) runs Lenz chords only; programs receive Control alone.
        let command = k.modifiers.control || k.modifiers.platform;
        let ctrl = k.modifiers.control;
        if command && !k.modifiers.alt && matches!(k.key.as_str(), "f" | "F") {
            self.terminal_ui.marked = None;
            self.input_state.stale = true;
            self.run(CommandId::FindTerminal, window, cx);
            self.resize_terminal(cx);
            cx.stop_propagation(); return true;
        }
        if k.key == "f10" {
            self.input_state.stale = true;
            self.terminal_ui.marked = None;
            self.modal = Some(Modal::Commands { at: 0 });
            cx.stop_propagation(); cx.notify(); return true;
        }
        if let Some(id) = self.key_command(ev).filter(|id| self.session.passes_terminal(*id)) {
            self.run(id, window, cx); cx.stop_propagation(); return true;
        }
        if self.session.state().terminal().find().is_some() && command && !k.modifiers.alt && matches!(k.key.as_str(),"v"|"V") {
            if let Some(text)=cx.read_from_clipboard().and_then(|c|c.text()).filter(|s|!s.is_empty()) {
                self.dispatch(Command::Terminal(TerminalCommand::Paste(text)),cx);
            }
            cx.stop_propagation();return true;
        }
        // Plain Ctrl+V stays the program's (quoted insert, visual block), as Ctrl+Shift+C copy implies.
        if ((ctrl && k.modifiers.shift) || k.modifiers.platform) && !k.modifiers.alt && matches!(k.key.as_str(), "v" | "V") {
            self.terminal_ui.marked = None;
            if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                self.dispatch(Command::Terminal(TerminalCommand::Paste(text)), cx);
            }
            cx.stop_propagation(); return true;
        }
        let finding = self.session.state().terminal().find().is_some();
        // Ctrl+Shift+C everywhere; Cmd+C (Super+C on Linux) too, as in macOS terminals. Plain Ctrl+C stays the program's.
        let copy = (command && k.modifiers.shift) || (k.modifiers.platform && !ctrl);
        if !finding && copy && !k.modifiers.alt && matches!(k.key.as_str(), "c" | "C") {
            self.dispatch(Command::Terminal(TerminalCommand::Copy), cx);
            cx.stop_propagation(); return true;
        }
        if !finding && k.modifiers.shift && !command && !k.modifiers.alt {
            let rows = self.keyed_layout().map_or(1,|layout| (f32::from(layout.grid.size.height)/line_h()).floor().max(1.0) as i32);
            let command = match k.key.as_str() {
                "pageup" => Some(TerminalCommand::Scroll {lines:rows,local:true}),
                "pagedown" => Some(TerminalCommand::Scroll {lines:-rows,local:true}),
                "home" => Some(TerminalCommand::ScrollTo {top:true}),
                "end" => Some(TerminalCommand::ScrollTo {top:false}),
                _ => None,
            };
            if let Some(command) = command {
                self.terminal_ui.marked = None; self.input_state.stale = true;
                self.dispatch(Command::Terminal(command),cx);
                cx.stop_propagation(); return true;
            }
        }
        if k.modifiers.platform { cx.stop_propagation(); return true; }
        let printable = !ctrl && !k.modifiers.alt && k.key_char.as_deref().is_some_and(|text| !text.chars().any(char::is_control));
        if printable {
            self.input_state.stale = false;
            self.terminal_ui.suppress_commit = None;
            if !self.input_state.registered.get() {
                self.dispatch(Command::Terminal(TerminalCommand::Text(k.key_char.clone().unwrap_or_default())),cx);
                cx.stop_propagation();
            }
            return true;
        }
        if self.terminal_ui.marked.is_some() {
            match k.key.as_str() {
                "escape" => { self.terminal_ui.marked = None; cx.stop_propagation(); cx.notify(); return true; }
                "enter" => {
                    if let Some((_,text)) = self.terminal_ui.marked.take() { self.dispatch(Command::Terminal(TerminalCommand::Text(text)),cx); }
                    cx.stop_propagation(); return true;
                }
                _ => self.terminal_ui.marked = None,
            }
        }
        if finding { self.input_state.stale = true; }
        if let Some(press) = code_core::keymap::KeyPress::new(&k.key,ctrl,k.modifiers.shift,k.modifiers.alt) {
            self.dispatch(Command::Terminal(TerminalCommand::Key(press)),cx);
        }
        cx.stop_propagation(); true
    }

    pub(super) fn resize_terminal(&mut self, cx: &mut Context<Self>) {
        for panel in Panel::ALL {
            let Some((id, frame)) = self.session.state().terminal().view(panel).active().filter(|t| t.running()).and_then(|t| Some((t.id(), t.frame()?))) else { continue };
            let Some(layout) = self.terminal_layout(panel) else { continue };
            let columns = self.columns(f32::from(layout.grid.size.width)).clamp(2,512);
            let rows = ((f32::from(layout.grid.size.height) / line_h()).floor() as usize).clamp(1,256);
            if frame.columns != columns || frame.rows != rows {
                self.tell_terminal(id, TerminalCommand::Resize { columns,rows }, cx);
            }
        }
    }

    /// Pointer and layout traffic goes to the tab it is over; the keys stay where they are.
    fn tell_terminal(&mut self, id: terminal::Id, command: TerminalCommand, cx: &mut Context<Self>) {
        self.dispatch(Command::Terminal(TerminalCommand::At { id, command: Box::new(command) }),cx);
    }

    /// The tab in front of `panel`, and the cell of it at a window point.
    fn terminal_cell(&self, panel: Panel, at: gpui::Point<Pixels>, captured: bool) -> Option<(terminal::Id,usize,usize)> {
        let layout = self.terminal_layout(panel)?;
        if layout.grid.size.width <= px(0.0) || layout.grid.size.height <= px(0.0) || (!captured && !layout.grid.contains(&at)) { return None; }
        let tab = self.session.state().terminal().view(panel).active()?;
        let frame = tab.frame()?;
        let column = ((f32::from(at.x-layout.grid.left()) / self.char_w).floor() as usize).min(frame.columns.saturating_sub(1));
        let row = ((f32::from(at.y-layout.grid.top()) / line_h()).floor() as usize).min(frame.rows.saturating_sub(1));
        (frame.columns > 0 && frame.rows > 0).then_some((tab.id(),row,column))
    }

    fn terminal_mouse(&mut self, panel: Panel, at: gpui::Point<Pixels>, kind: terminal::MouseKind, modifiers: gpui::Modifiers, captured: bool, cx: &mut Context<Self>) {
        self.terminal_mouse_clicks(panel, at, kind, modifiers, captured, 1, cx);
    }

    #[allow(clippy::too_many_arguments)]
    fn terminal_mouse_clicks(&mut self, panel: Panel, at: gpui::Point<Pixels>, kind: terminal::MouseKind, modifiers: gpui::Modifiers, captured: bool, clicks: usize, cx: &mut Context<Self>) {
        if self.session.state().terminal().view(panel).find().is_some() { return; }
        if let Some((id,row,column)) = self.terminal_cell(panel,at,captured) {
            self.tell_terminal(id, TerminalCommand::Mouse { row,column,kind,ctrl:modifiers.control,alt:modifiers.alt,shift:modifiers.shift,clicks:clicks.min(3) as u8 }, cx);
        }
    }

    pub(super) fn terminal_click(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some((panel, layout)) = self.panel_at(ev.position) else { return false };
        if self.modal.is_some() { return true; }
        // The top edge drags the panels' height, the one beside the files the width of the agents', until the button is released.
        let edge = if self.on_agent_edge(ev.position) { Some(super::Drag::Agents { grab: self.agent_reach(f32::from(ev.position.x)) }) } else { self.on_terminal_edge(ev.position).then_some(super::Drag::Terminal) };
        if ev.button == MouseButton::Left && edge.is_some() {
            self.drag = edge;
            cx.stop_propagation(); return true;
        }
        self.terminal_ui.tip = None;
        self.cancel_input(true,cx);
        self.dispatch(Command::Terminal(TerminalCommand::Show(panel)),cx);
        let buttons = layout.buttons.iter().map(|(b,id,_)| (b,id)).chain(layout.start.iter().map(|(b,id)| (b,id)));
        if let Some((_,id)) = buttons.into_iter().find(|(b,_)| b.size.width > px(0.0) && b.contains(&ev.position)) {
            if ev.button == MouseButton::Left {
                match self.session.panel_disabled(panel,*id) {
                    Some(why) => self.dispatch(Command::Notice(why.into()),cx),
                    None => match id.on(On::Tab).filter(|_| panel == Panel::Run) { Some(command) => self.dispatch(command,cx), None => self.run(*id,window,cx) },
                }
            }
        } else if let Some((_,id,_,_)) = layout.tabs.iter().find(|(b,_,_,_)| b.contains(&ev.position)) {
            if ev.button == MouseButton::Left { self.dispatch(Command::Terminal(TerminalCommand::Activate(*id)),cx); }
        } else if layout.grid.contains(&ev.position)
            && let Some(button) = mouse_button(ev.button)
            && let Some((id,..)) = self.terminal_cell(panel,ev.position,false)
        {
            self.terminal_ui.mouse_capture = Some((id,button));
            self.terminal_mouse_clicks(panel,ev.position,terminal::MouseKind::Press(button),ev.modifiers,false,ev.click_count,cx);
        }
        cx.stop_propagation(); true
    }

    /// How much wider the agents' panel at a side is than it would be with its edge at `x`.
    pub(super) fn agent_reach(&self, x: f32) -> f32 {
        match self.dock { Some((Side::Left, _)) => -x, _ => x - self.width }
    }

    pub(super) fn terminal_wheel(&mut self, ev: &ScrollEvent, cx: &mut Context<Self>) -> bool {
        let Some(panel) = Panel::ALL.into_iter().find(|p| self.panel_bounds(*p).is_some_and(|b| b.contains(&ev.position))) else { return false };
        self.terminal_ui.wheel += match ev.delta { ScrollDelta::Pixels(p) => f32::from(p.y)/(line_h()*3.0), ScrollDelta::Lines(p) => p.y };
        let lines = self.terminal_ui.wheel.trunc().clamp(-64.0,64.0) as i32;
        self.terminal_ui.wheel -= lines as f32;
        let state = self.session.state().terminal().view(panel);
        if ev.modifiers.shift || state.find().is_some() {
            if lines != 0 && let Some(id) = state.active().map(|t| t.id()) { self.tell_terminal(id, TerminalCommand::Scroll { lines:lines*3,local:true }, cx); }
        } else {
            for _ in 0..lines.unsigned_abs() { self.terminal_mouse(panel,ev.position,terminal::MouseKind::Press(if lines > 0 {64} else {65}),ev.modifiers,false,cx); }
        }
        true
    }

    pub(super) fn terminal_drag_move(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) -> bool {
        if let Some((_,x,y,moved)) = &mut self.terminal_ui.explorer_drag {
            if ev.pressed_button == Some(MouseButton::Left) { *moved |= (f32::from(ev.position.x)-*x).hypot(f32::from(ev.position.y)-*y) > 6.0; return true; }
            self.terminal_ui.explorer_drag = None;
        }
        if self.drag.is_some() { return false; }
        if cx.has_active_drag() { return true; }
        let held = self.terminal_ui.mouse_capture.and_then(|(id,_)| self.panel_showing(id));
        let captured = held.is_some();
        if !captured {self.terminal_ui.mouse_capture = None;}
        let under = self.panel_at(ev.position);
        let hot = under.as_ref().and_then(|(_, l)| l.start.iter().find(|(b,_)| b.contains(&ev.position)).map(|(_,id)| *id)).filter(|_| !captured);
        if hot != self.terminal_ui.hot { self.terminal_ui.hot = hot; cx.notify(); }
        let tip = under.as_ref().filter(|_| !captured).and_then(|(panel, l)| l.buttons.iter().find(|(b,..)| b.contains(&ev.position)).map(|(_,id,_)| (*panel,*id,ev.position)));
        if tip.map(|t| (t.0,t.1)) != self.terminal_ui.tip.map(|t| (t.0,t.1)) { self.terminal_ui.tip = tip; cx.notify(); }
        let over = under.as_ref().filter(|(_, l)| l.grid.contains(&ev.position)).map(|(panel,_)| *panel);
        if let Some(button) = ev.pressed_button.and_then(mouse_button) {
            self.terminal_ui.hover = None;
            if let Some(panel) = held {self.terminal_mouse(panel,ev.position,terminal::MouseKind::Move(button),ev.modifiers,true,cx);}
        } else {
            self.terminal_ui.mouse_capture = None;
            // Motion reports name cells; a move within the last reported cell sends nothing.
            let cell = over.and_then(|panel| self.terminal_cell(panel,ev.position,false));
            if let Some(panel) = over.filter(|_| cell.is_some() && cell != self.terminal_ui.hover) {self.terminal_mouse(panel,ev.position,terminal::MouseKind::Move(3),ev.modifiers,false,cx);}
            self.terminal_ui.hover = cell;
        }
        let inside = captured || under.is_some();
        // The panels' edges show the resize cursor, as the editor's dividers do.
        let edge = if !inside || captured { None } else if self.on_agent_edge(ev.position) { Some(super::Drag::Agents { grab: 0.0 }) } else if self.on_test_split(ev.position) { Some(super::Drag::ResultsList) } else { self.on_terminal_edge(ev.position).then_some(super::Drag::Terminal) };
        if inside && edge != self.hover_divider { self.hover_divider = edge; cx.notify(); }
        inside
    }

    pub(super) fn terminal_drag_end(&mut self, ev: &gpui::MouseUpEvent, cx: &mut Context<Self>) -> bool {
        let explorer = self.terminal_ui.explorer_drag.take();
        // A path goes to the tab it is dropped on, which takes the keys.
        let over = self.panel_at(ev.position).filter(|(_, l)| l.grid.contains(&ev.position)).map(|(panel,_)| panel);
        if let Some((path,_,_,true)) = explorer && let Some(panel) = over {
            self.dispatch(Command::Terminal(TerminalCommand::Show(panel)),cx);
            match self.session.terminal_path_command(Some(&path)) {
                Ok(command) => self.dispatch(command,cx), Err(why) => self.dispatch(Command::Notice(why),cx),
            }
            return true;
        }
        if let Some(Drag::Tab { id,moved:true,.. }) = self.drag && let Some(panel) = over {
            self.dispatch(Command::Terminal(TerminalCommand::Show(panel)),cx);
            if self.session.state().active().is_some_and(|t| t.id() == id) {
                match self.session.terminal_path_command(None) {
                    Ok(command) => self.dispatch(command,cx), Err(why) => self.dispatch(Command::Notice(why),cx),
                }
            }
            return true;
        }
        // A divider or tab drag released over the cells still commits through end_drag.
        if self.drag.is_some() { return false; }
        let capture = self.terminal_ui.mouse_capture.take();
        let held = capture.filter(|(_,button)| mouse_button(ev.button) == Some(*button)).and_then(|(id,_)| self.panel_showing(id));
        if let Some(panel) = held && let Some(button) = mouse_button(ev.button) {
            self.terminal_mouse(panel,ev.position,terminal::MouseKind::Release(button),ev.modifiers,true,cx);
        }
        held.is_some() || over.is_some()
    }

    /// The panel `id` is in front of.
    fn panel_showing(&self, id: terminal::Id) -> Option<Panel> {
        Panel::ALL.into_iter().find(|p| self.panel_bounds(*p).is_some() && self.session.state().terminal().view(*p).active().is_some_and(|t| t.id() == id))
    }

    pub(super) fn terminal_input_bounds(&self) -> Option<Bounds<Pixels>> {
        let layout = self.keyed_layout()?;
        if let Some(find) = layout.find {
            return Some(Bounds { origin: find.origin + point(px(self.char_w*6.0), px(0.0)), size: size(px(self.char_w), find.size.height) });
        }
        let (row,column) = self.session.state().terminal().active()?.frame()?.cursor?;
        let at = point(layout.grid.left()+px(column as f32*self.char_w),layout.grid.top()+px(row as f32*line_h()));
        layout.grid.contains(&at).then(|| Bounds { origin: at,size:size(px(self.char_w),px(line_h())) })
    }
}

/// Installed Nerd Font and Powerline families, for the glyphs shell prompts use; read once, when a terminal first
/// paints. `None` when none is installed.
fn symbol_fallbacks(cx: &App) -> Option<gpui::FontFallbacks> {
    static FALLBACKS: std::sync::OnceLock<Option<gpui::FontFallbacks>> = std::sync::OnceLock::new();
    FALLBACKS.get_or_init(|| {
        let names = symbol_families(cx.text_system().all_font_names());
        (!names.is_empty()).then(|| gpui::FontFallbacks::from_fonts(names))
    }).clone()
}

/// The families among `installed` that carry prompt symbols: the symbols-only Nerd Font first, then patched fonts,
/// at most four.
pub(super) fn symbol_families(mut installed: Vec<String>) -> Vec<String> {
    let symbols = |n: &str| n.contains("Nerd Font") || n.ends_with(" NF") || n.ends_with(" NFM") || n.ends_with(" NFP") || n.contains("Powerline");
    installed.retain(|n| symbols(n));
    installed.sort_by_key(|n| (!n.starts_with("Symbols Nerd Font"), !n.contains("Mono"), n.clone()));
    installed.dedup();
    installed.truncate(4);
    installed
}

/// Paints a Powerline separator (U+E0B0–U+E0B3: solid and thin right and left arrows) filling its cell, as terminals
/// with built-in Powerline glyphs do, so prompts join their segments without a patched font. False for other text.
fn powerline_separator(window: &mut Window, c: char, x: f32, y: f32, w: f32, h: f32, color: u32) -> bool {
    if !('\u{E0B0}'..='\u{E0B3}').contains(&c) { return false; }
    let color = lenz_gpui::color(color);
    let (left, right, mid) = (x, x + w, y + h / 2.0);
    let (tip, base) = if matches!(c, '\u{E0B0}' | '\u{E0B1}') { (right, left) } else { (left, right) };
    let mut path = if matches!(c, '\u{E0B0}' | '\u{E0B2}') { gpui::PathBuilder::fill() } else { gpui::PathBuilder::stroke(px(1.0)) };
    path.move_to(point(px(base), px(y)));
    path.line_to(point(px(tip), px(mid)));
    path.line_to(point(px(base), px(y + h)));
    if matches!(c, '\u{E0B0}' | '\u{E0B2}') { path.close(); }
    if let Ok(path) = path.build() { window.paint_path(path, color); }
    true
}

/// The panels stand beside the files from this many lines on; with fewer one takes all of them.
const ROOM: f32 = 6.0;
/// The strip beside the files that drags the width of the agents' panel at a side.
pub(super) const EDGE: f32 = 6.0;
/// A heading has words on its buttons from this many columns on.
const WORDS: usize = 44;

fn mouse_button(button: MouseButton) -> Option<u8> {
    match button { MouseButton::Left => Some(0),MouseButton::Middle => Some(1),MouseButton::Right => Some(2),_ => None }
}

pub(super) struct Paint {
    layout: TerminalLayout,
    frame: Option<Arc<terminal::Frame>>,
    pub(super) notice: String,
    pub(super) error: bool,
    disabled: Vec<CommandId>,
    /// Whether each agent of an empty panel can be started.
    starts: Vec<bool>,
    focused: bool,
    hot: Option<CommandId>,
    marked: Option<String>,
    find: Option<(String, String)>,
    find_cursor:lenz_content::field_edit::Cursor,
    char_w: f32,
}
impl ReaderView {
    pub(super) fn terminal_paint(&self, panel: Panel) -> Option<Paint> {
        let layout = self.terminal_layout(panel)?;
        let (all, state) = (self.session.state().terminal(), self.session.state().terminal().view(panel));
        // Behind the list of its tests nothing of the program is drawn.
        let tab = state.active().filter(|_| panel != Panel::Run || !self.session.state().tests_in_run_window());
        let columns = (f32::from(layout.bounds.size.width)/self.char_w).floor().max(0.0) as usize;
        let disabled = layout.buttons.iter().filter(|(_,id,_)| self.session.panel_disabled(panel,*id).is_some()).map(|(_,id,_)| *id).collect();
        let starts = layout.start.iter().map(|(_,id)| self.session.disabled(*id).is_none()).collect();
        Some(Paint {
            layout, frame: tab.and_then(|t| t.frame()).cloned(),
            notice: tab.map_or_else(|| match panel { Panel::Shells => "New Terminal (+)".into(), Panel::Agents | Panel::Run => String::new() },|t| t.error().unwrap_or(t.status()).to_owned()),
            error: tab.is_some_and(|t| t.error().is_some()),
            disabled, starts,
            focused: self.terminal_active() && state.focused(),
            hot: self.terminal_ui.hot,
            marked: self.terminal_ui.marked.as_ref().filter(|(id,_)| tab.is_some_and(|t| t.id() == *id)).map(|(_,text)| text.clone()),
            find_cursor:all.find_cursor(),
            find: state.find().map(|query| (query.to_owned(),all.find_label(columns,self.terminal_marked().unwrap_or("")).unwrap_or_default())),
            char_w: self.char_w,
        })
    }
}
impl Paint {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn paint(&self, window: &mut Window, cx: &mut App, m: Metrics<'_>, palette: &lenz_content::theme::Palette, x0: f32, y0: f32, nerd: Option<&gpui::Font>, logos: &super::Logos, bars: &frame::Bars) {
        let offset = |b: Bounds<Pixels>| Bounds { origin: b.origin + point(px(x0),px(y0)),size:b.size };
        let bounds = offset(self.layout.bounds);
        window.with_content_mask(Some(gpui::ContentMask { bounds }),|window| {
            let (x,y,w,h) = (f32::from(bounds.left()),f32::from(bounds.top()),f32::from(bounds.size.width),f32::from(bounds.size.height));
            lenz_gpui::fill(window,x,y,w,h,palette.bg);
            let header = self.layout.header;
            bars.paint_heading(window,cx,(x,y,w,header),palette.header_bg);
            lenz_gpui::fill(window,x,y,w,1.0,if self.focused {palette.accent} else {palette.border});
            if self.layout.bounds.left() > px(0.0) { lenz_gpui::fill(window,x,y+1.0,1.0,h,palette.border); }
            if self.layout.bounds.left() < px(0.0) { lenz_gpui::fill(window,x+w-1.0,y+1.0,1.0,h,palette.border); }
            for ((b,id),on) in self.layout.start.iter().zip(&self.starts) {
                let b = offset(*b);
                let (fill,edge) = (if self.hot == Some(*id) && *on {palette.selected_bg} else {palette.header_bg}, gpui::rgb(palette.border));
                window.paint_quad(gpui::quad(b,px(6.0),gpui::rgb(fill),px(1.0),edge,Default::default()));
                if let Some((icon,name)) = id.agent() {
                    let (x,y) = (f32::from(b.left())+2.0*self.char_w,f32::from(b.top())+line_h()*0.25);
                    super::paint_icon(window,cx,nerd,logos,b,palette,super::icons::adapt(icon),x,y,line_h());
                    // One that cannot start has a faint icon too.
                    if !on { window.paint_quad(gpui::fill(Bounds { origin: point(px(x),px(y)), size: size(px(super::icons::SIZE),px(line_h())) },gpui::rgba(palette.header_bg << 8 | 0x99))); }
                    lenz_gpui::text(window,cx,m,x+super::icon_w(true),y,name,if *on {palette.fg} else {palette.dim});
                }
            }
            for (at,line) in &self.layout.reasons { lenz_gpui::text(window,cx,m,x0+f32::from(at.x),y0+f32::from(at.y),line,palette.fg); }
            for (b,_,label,active) in &self.layout.tabs {
                let b = offset(*b);
                window.with_content_mask(Some(gpui::ContentMask { bounds:b }),|window| {
                    let (x,y,w) = (f32::from(b.left()),f32::from(b.top()),f32::from(b.size.width));
                    if *active { lenz_gpui::fill(window,x,y+1.0,w,header-1.0,palette.bg); }
                    let ink = if *active { palette.ink(palette.bg).strong } else { bars.chrome.ink.normal };
                    bars.ui.text(window,cx,x+ui_scale(10.0),y,header,label,ui_size(),false,ink);
                });
            }
            for (b,id,label) in &self.layout.buttons {
                bars.paint_heading_button(window,cx,x0,y0,*b,*id,label,!self.disabled.contains(id));
            }
            if let Some((query,label)) = &self.find && let Some(find) = self.layout.find {
                let find = offset(find);
                window.with_content_mask(Some(gpui::ContentMask { bounds:find }), |window| {
                    lenz_gpui::fill(window,f32::from(find.left()),f32::from(find.top()),f32::from(find.size.width),f32::from(find.size.height),palette.header_bg);
                    lenz_gpui::text(window,cx,m,f32::from(find.left()),f32::from(find.top()),"Find: ",palette.accent);
                    let hint=label.rsplit_once('▏').map_or("",|(_,hint)|hint);
                    let hint_w=(lenz_content::wrap::width(hint) as f32*self.char_w).min((f32::from(find.size.width)-14.0*self.char_w).max(0.0));
                    let bounds=Bounds{origin:gpui::point(find.left()+px(6.0*self.char_w),find.top()),size:gpui::size(px((f32::from(find.size.width)-6.0*self.char_w-hint_w).max(0.0)),find.size.height)};
                    if hint_w>0.0 {lenz_gpui::text(window,cx,m,f32::from(find.right())-hint_w,f32::from(find.top()),hint,palette.dim);}
                    lenz_gpui::field::paint(lenz_gpui::field::View{text:query,cursor:self.find_cursor,bounds,char_w:self.char_w,active:self.focused},window,cx,m,palette);
                });
            }
            let grid = offset(self.layout.grid);
            window.with_content_mask(Some(gpui::ContentMask { bounds:grid }),|window| {
                let (x,y) = (f32::from(grid.left()),f32::from(grid.top()));
                if let Some(frame) = &self.frame {
                    // Prompts (oh-my-zsh, Powerlevel10k, Starship) use Nerd Font and Powerline glyphs the editor font
                    // lacks: installed fonts that have them back it up.
                    let cell_font = |bold: bool, italic: bool| Font {
                        weight: if bold { gpui::FontWeight::BOLD } else { m.font.weight },
                        style: if italic { gpui::FontStyle::Italic } else { m.font.style },
                        fallbacks: symbol_fallbacks(cx), ..m.font.clone()
                    };
                    let [plain, bold, italic, bold_italic] = [cell_font(false, false), cell_font(true, false), cell_font(false, true), cell_font(true, true)];
                    let rows = frame.rows.min((f32::from(grid.size.height)/line_h()).ceil() as usize);
                    let columns = frame.columns.min((f32::from(grid.size.width)/self.char_w).ceil() as usize);
                    for row in 0..rows {
                        let mut column = 0;
                        while column < columns {
                            let Some(cell) = frame.cells.get(row*frame.columns+column) else { break };
                            let start = column;
                            let mut text = String::new();
                            while column < columns {
                                let Some(next) = frame.cells.get(row*frame.columns+column) else { break };
                                if !same_style(cell,next) { break; }
                                // Fallback-font and bidi glyphs advance by their own metrics: each starts at its cell.
                                let own = !next.text.is_ascii();
                                if own && column > start { break; }
                                if !next.wide_spacer { text.push_str(if next.text.is_empty() { " " } else { &next.text }); }
                                column += 1;
                                if own {
                                    while frame.cells.get(row*frame.columns+column).is_some_and(|c| c.wide_spacer) && column < columns { column += 1; }
                                    break;
                                }
                            }
                            let fg = if cell.dim { lenz_content::theme::mix(cell.fg.unwrap_or(palette.fg),palette.bg,0.5) } else {cell.fg.unwrap_or(palette.fg)};
                            let bg = if cell.search_match && self.find.as_ref().is_some_and(|(query,_)| frame.search.as_ref().is_some_and(|(q,result)| q == query && result == &Some(true))) {palette.found_bg} else if cell.selected {palette.selected_bg} else {cell.bg.unwrap_or(palette.bg)};
                            let (tx,ty,tw) = (x+start as f32*self.char_w,y+row as f32*line_h(),(column-start) as f32*self.char_w);
                            if bg != palette.bg {lenz_gpui::fill(window,tx,ty,tw,line_h(),bg);}
                            let font = match (cell.bold, cell.italic) { (false, false) => &plain, (true, false) => &bold, (false, true) => &italic, (true, true) => &bold_italic };
                            let mut chars = text.chars();
                            let drawn = matches!((chars.next(), chars.next()), (Some(c), None) if powerline_separator(window,c,tx,ty,self.char_w,line_h(),fg));
                            if !drawn && !text.trim().is_empty() {lenz_gpui::text(window,cx,Metrics {font,..m},tx,ty,&text,fg);}
                            if cell.underline {lenz_gpui::fill(window,tx,ty+line_h()-2.0,tw,1.0,fg);}
                            if cell.strikeout {lenz_gpui::fill(window,tx,ty+line_h()*0.5,tw,1.0,fg);}
                        }
                    }
                    if self.focused && self.find.is_none() && let Some((row,column)) = frame.cursor.filter(|(r,c)| *r < rows && *c < columns) {
                        let (tx,ty) = (x+column as f32*self.char_w,y+row as f32*line_h());
                        lenz_gpui::fill(window,tx,ty,2.0,line_h(),palette.caret);
                        if let Some(marked) = &self.marked {
                            lenz_gpui::text(window,cx,m,tx,ty,marked,palette.fg);
                            lenz_gpui::fill(window,tx,ty+line_h()-2.0,lenz_content::wrap::width(marked) as f32*self.char_w,1.0,palette.accent);
                        }
                    }
                } else if !self.error {
                    let shown = code_core::chrome::ellipsize(&self.notice,(w/self.char_w).max(0.0) as usize);
                    lenz_gpui::text(window,cx,m,x+4.0,y,&shown,palette.dim);
                }
                if self.error && grid.size.height > px(0.0) {
                    let bottom = (f32::from(grid.bottom())-line_h()).max(y);
                    lenz_gpui::fill(window,x,bottom,w,line_h(),palette.header_bg);
                    let shown = code_core::chrome::ellipsize(&self.notice,((w-8.0)/self.char_w).max(0.0) as usize);
                    lenz_gpui::text(window,cx,m,x+4.0,bottom,&shown,palette.error);
                }
            });
        });
    }
}
fn same_style(a: &terminal::Cell,b: &terminal::Cell) -> bool {
    a.fg == b.fg && a.bg == b.bg && a.bold == b.bold && a.italic == b.italic && a.underline == b.underline && a.strikeout == b.strikeout && a.dim == b.dim && a.selected == b.selected && a.search_match == b.search_match
}
