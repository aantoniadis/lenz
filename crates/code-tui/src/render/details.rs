//! Details keep their actions visible; narrow terminals stack buttons instead of clipping them away.
use super::*;
use crate::app::Details;

pub(crate) struct Button {
    pub(crate) label: String,
    key: String,
    disabled: bool,
    destructive: bool,
}
impl Button {
    fn new(label: &str, key: &str, disabled: bool, destructive: bool) -> Self {
        Self { label: label.to_owned(), key: key.to_owned(), disabled, destructive }
    }
}
impl App {
    /// The details dialog's focused button: the folder-trust dialog's focused choice, else the first.
    pub(crate) fn details_focus(&self, kind: Details) -> usize {
        match kind {
            Details::Trust => self.session.trust_focus().and_then(|f| self.session.trust_choices().iter().position(|(_, c)| *c == f)).unwrap_or(0),
            _ => 0,
        }
    }

    pub(crate) fn details_buttons(&self) -> Vec<Button> {
        let Some(crate::app::Modal { kind: Prompt::Details { kind, .. }, .. }) = &self.modal else { return Vec::new() };
        let b = Button::new;
        let close = || b("Close", "Esc", false, false);
        match kind {
            Details::Terminal(_) => vec![b(self.session.state().terminal().prompt().map_or("Confirm", |p| p.accept), "Enter", false, true), b("Cancel", "Esc", false, false)],
            Details::Workspace => vec![b("Previous file", "p", false, false), b("Next file", "n", false, false), b("Include/exclude", "Space", self.session.workspace_busy(), false), b("Apply", "a", self.session.disabled(CommandId::ApplyWorkspaceEdit).is_some(), false), b("Cancel", "Esc", false, false)],
            Details::Install => self.session.server_install_actions().iter().map(|id| b(id.label(), "", self.session.disabled(*id).is_some(), false)).chain([close()]).collect(),
            Details::External => code_core::external::Choice::ALL.into_iter().zip(["s", "o", "Esc"]).map(|(c, k)| b(c.label(), k, self.session.external_prompt().is_some_and(|p| p.disabled(c).is_some()), false)).collect(),
            Details::Reconcile => code_core::reconcile::Choice::ALL.into_iter().map(|c| b(c.label(), c.key(), self.session.reconcile_prompt().is_some_and(|p| p.disabled(c).is_some()), matches!(c, code_core::reconcile::Choice::TakeDisk | code_core::reconcile::Choice::SaveDraft))).collect(),
            Details::Replace => code_core::save::ReplaceChoice::ALL.into_iter().zip(["r", "Esc"]).map(|(c, k)| b(c.label(), k, false, c == code_core::save::ReplaceChoice::Replace)).collect(),
            Details::Recovered => code_core::recovery::Choice::ALL.into_iter().zip(["r", "d", "Esc"]).map(|(c, k)| b(c.label(), k, self.session.recovery_prompt().is_some_and(|p| p.disabled(c).is_some()), c == code_core::recovery::Choice::Discard)).collect(),
            Details::Close => [code_core::close::Choice::Save, code_core::close::Choice::Discard, code_core::close::Choice::Cancel].into_iter().zip(["s", "d", "Esc"]).map(|(c, k)| {
                let prompt = self.session.close_prompt();
                let disabled = prompt.as_ref().is_some_and(|p| match c { code_core::close::Choice::Save => p.save_disabled.is_some(), code_core::close::Choice::Discard => p.discard_disabled.is_some(), code_core::close::Choice::Cancel => false });
                b(prompt.map_or(c.label(), |p| p.label(c)), k, disabled, c == code_core::close::Choice::Discard)
            }).collect(),
            Details::Checkout => self.session.checkout_choices().into_iter().map(|(label, c)| {
                use code_core::branches::CheckoutChoice;
                b(label, match c { CheckoutChoice::Smart => "s", CheckoutChoice::Force => "f", CheckoutChoice::ConfirmForce => "y", CheckoutChoice::Cancel => "Esc" }, false, matches!(c, CheckoutChoice::Force | CheckoutChoice::ConfirmForce))
            }).collect(),
            // The focused choice takes Enter; Tab moves the focus to the others (Escape always stays restricted).
            Details::Trust => self.session.trust_choices().into_iter().map(|(label, c)| {
                let focused = self.session.trust_focus() == Some(c);
                b(label, if focused { "Enter" } else if c == code_core::session::TrustChoice::StayRestricted { "Esc" } else { "Tab" }, false, false)
            }).collect(),
            Details::Change => vec![b("Show Diff", "d", false, false), b("Revert Change", "r", false, true), close()],
            Details::Sql => vec![b("SQL menu", "m", false, false), b(self.copy_label("Copy"), "Ctrl+C", false, false), close()],
            Details::Commit => vec![b("Show Diff", "d", false, false), b(self.copy_label("Copy Revision"), "c", false, false), close()],
            Details::Text => vec![b(self.copy_label("Copy"), "Ctrl+C", false, false), close()],
            Details::OpenProject => code_core::projects::OpenChoice::ALL.into_iter().zip(["t", "n", "Esc"]).map(|(c, k)| b(c.label(), k, false, false)).collect(),
        }
    }
}

/// The buttons side by side with their keys.
fn in_a_row(buttons: &[Button], width: u16) -> bool {
    buttons.iter().map(|b| b.label.width() + b.key.width() + 6).sum::<usize>() <= usize::from(width) + 1
}

fn columns(buttons: &[Button], width: u16, max_rows: u16) -> usize {
    let desired = buttons.iter().map(|b| b.label.width() + b.key.width() + 3).max().unwrap_or(1);
    ((width as usize + 1) / (desired + 1)).max(buttons.len().div_ceil(max_rows.max(1) as usize)).clamp(1, buttons.len().max(1))
}

pub(super) fn footer_rows(buttons: &[Button], width: u16, max_rows: u16) -> u16 {
    if in_a_row(buttons, width) { return u16::from(!buttons.is_empty()); }
    buttons.len().div_ceil(columns(buttons, width, max_rows)) as u16
}

pub(super) fn paint_footer(frame: &mut ratatui::Frame, geometry: &mut Geometry, area: Rect, buttons: &[Button], kind: Details, focus: usize, p: &Palette) {
    use parts::Button as Look;
    // The focused choice, or the one Enter takes, stands out.
    let look = |i: usize, b: &Button| if b.disabled { Look::Off } else if b.destructive { Look::Danger } else if b.key == "Enter" || kind == Details::Trust && i == focus { Look::Main } else { Look::Plain };
    let row = in_a_row(buttons, area.width);
    let looks: Vec<_> = buttons.iter().enumerate().map(|(i, b)| (b.label.as_str(), b.key.as_str(), look(i, b))).collect();
    let cols = columns(buttons, area.width, area.height);
    let width = area.width.saturating_sub(cols.saturating_sub(1) as u16) / cols as u16;
    let mut rects = Vec::new();
    if row && area.height > 0 { rects = parts::buttons(frame.buffer_mut(), Rect { height: 1, ..area }, &looks, p); }
    for (i, button) in buttons.iter().enumerate().filter(|_| !row) {
        let x = area.x.saturating_add((i % cols) as u16 * (width + 1)).min(area.right());
        let y = area.y.saturating_add((i / cols) as u16).min(area.bottom());
        let rect = Rect::new(x, y, width.min(area.right() - x), u16::from(y < area.bottom()));
        let key = if button.key.is_empty() { String::new() } else { format!(" {}", button.key) };
        let label = code_core::chrome::ellipsize(&button.label, (width as usize).saturating_sub(key.width() + 2));
        let (fg, bg) = match look(i, button) { Look::Off => (p.dim, p.fold_bg), Look::Plain => (p.fg, p.fold_bg), Look::Main => (p.bg, p.accent), Look::Danger => (p.bg, p.error) };
        fill(frame.buffer_mut(), rect, style(fg, bg));
        line(frame.buffer_mut(), rect, &code_core::chrome::ellipsize(&format!(" {label}{key} "), width as usize), style(p.readable_on(fg, bg), bg).add_modifier(Modifier::BOLD));
        rects.push(rect);
    }
    match kind {
        Details::Text => { geometry.details_copy = rects.first().copied().unwrap_or_default(); geometry.details_close = rects.get(1).copied().unwrap_or_default(); }
        Details::Change | Details::Sql | Details::Commit => { geometry.details_diff = rects.first().copied().unwrap_or_default(); geometry.details_copy = rects.get(1).copied().unwrap_or_default(); geometry.details_close = rects.get(2).copied().unwrap_or_default(); }
        Details::Workspace | Details::Terminal(_) | Details::Install | Details::External | Details::Reconcile | Details::Replace | Details::Recovered | Details::Close | Details::Checkout | Details::Trust | Details::OpenProject => geometry.details_choices = rects,
    }
}
