//! Lenz SQL's one-line text fields through [`Command::Edit`]: a caret and a selection in the connection form,
//! Export's path, Compare's folder, Allow Writes' name and the filters, each field's own checks kept.
use super::*;
use lenz_content::field_edit::Command as FieldEdit;
use lenz_content::line_edit::Edit;

fn key(edit: Edit, extend: bool) -> FieldEdit { FieldEdit::Edit { edit, extend } }

impl Fixture {
    fn edit(&mut self, edit: FieldEdit) -> Result<Effect, &'static str> { self.sql.run(Command::Edit(edit), &mut self.editor) }
    fn view(&self) -> TextView<'_> { self.sql.text_field(&self.editor).expect("a text field takes the keys") }
    /// The shown text's selection.
    fn selected(&self) -> Option<String> {
        let view = self.view();
        view.cursor.selection(&view.shown).map(|r| view.shown[r].to_owned())
    }
}

#[test]
fn a_form_field_edits_at_its_caret_selects_copies_and_keeps_its_checks() {
    let mut f = fixture(&[]);
    f.sql.run(Command::AddConnection, &mut f.editor).unwrap();
    assert_eq!(f.view(), TextView { field: TextField::Form(Field::Name), shown: "".into(), cursor: Cursor::default(), keys: true });
    // Typing goes in at the caret, which starts at the end.
    f.edit(FieldEdit::Insert("Sals".into())).unwrap();
    f.edit(key(Edit::Left, false)).unwrap();
    f.edit(FieldEdit::Insert("e".into())).unwrap();
    assert_eq!((f.form().value(Field::Name), f.view().cursor.caret(&f.view().shown)), ("Sales", 4));
    // Shift+Home selects to the start; Copy leaves it for the clipboard; typing replaces it.
    f.edit(key(Edit::Start, true)).unwrap();
    assert_eq!(f.selected().as_deref(), Some("Sale"));
    f.edit(FieldEdit::Copy).unwrap();
    assert_eq!(f.sql.take_clipboard().as_deref(), Some("Sale"));
    f.edit(FieldEdit::Insert("Cake".into())).unwrap();
    assert_eq!(f.form().value(Field::Name), "Cakes");
    // A double click selects a word; Cut takes it.
    f.edit(key(Edit::End, false)).unwrap();
    f.edit(FieldEdit::Insert(" and pies".into())).unwrap();
    let view = f.view();
    let click = view.cursor.click(&view.shown, 7, 2, false);
    f.edit(click).unwrap();
    assert_eq!(f.selected().as_deref(), Some("and"));
    f.edit(FieldEdit::Cut).unwrap();
    assert_eq!((f.sql.take_clipboard().as_deref(), f.form().value(Field::Name)), (Some("and"), "Cakes  pies"));
    // A paste of several lines joins them on one line.
    f.edit(FieldEdit::SelectAll).unwrap();
    f.edit(FieldEdit::Insert("one\r\ntwo".into())).unwrap();
    assert_eq!(f.form().value(Field::Name), "onetwo");
    // A caret move leaves Save's reasons; an edit clears its field's.
    f.sql.run(Command::FormSave, &mut f.editor).unwrap();
    assert_eq!(f.form().error(Field::Path), Some("Required"));
    f.sql.run(Command::FormFocus(Stop::Field(Field::Path)), &mut f.editor).unwrap();
    assert_eq!(f.view().cursor, Cursor::default(), "another field starts at its end");
    f.edit(key(Edit::Start, false)).unwrap();
    assert_eq!(f.form().error(Field::Path), Some("Required"));
    f.edit(FieldEdit::Insert("a.db".into())).unwrap();
    assert_eq!(f.form().error(Field::Path), None);
    // Focus again on the same field (a click's mouse-up) keeps its caret.
    f.edit(key(Edit::Left, false)).unwrap();
    f.sql.run(Command::FormFocus(Stop::Field(Field::Path)), &mut f.editor).unwrap();
    assert_eq!(f.view().cursor.caret(&f.view().shown), 3);
    // A field with choices takes none of it; nor does the Kind row.
    f.sql.run(Command::FormKind(connections::Kind::Postgresql), &mut f.editor).unwrap();
    f.sql.run(Command::FormFocus(Stop::Field(Field::Tls)), &mut f.editor).unwrap();
    assert_eq!(f.sql.text_field(&f.editor), None);
    assert_eq!(f.edit(FieldEdit::Insert("x".into())), Err("Choose one of the field's values (Left, Right or Space)"));
    assert_eq!(f.form().value(Field::Tls), "verify-full");
    f.sql.run(Command::FormFocus(Stop::Kind), &mut f.editor).unwrap();
    assert_eq!(f.edit(FieldEdit::Insert("x".into())), Err("No field has the focus"));
}

#[test]
fn the_password_shows_as_dots_its_caret_moves_among_them_and_it_is_never_copied() {
    let mut f = fixture(&[]);
    f.sql.run(Command::AddConnection, &mut f.editor).unwrap();
    f.sql.run(Command::FormKind(connections::Kind::Postgresql), &mut f.editor).unwrap();
    f.sql.run(Command::FormFocus(Stop::Field(Field::Password)), &mut f.editor).unwrap();
    f.edit(FieldEdit::Insert("pä55".into())).unwrap();
    assert_eq!(f.view().shown, "••••");
    f.edit(key(Edit::Left, false)).unwrap();
    assert_eq!(f.view().cursor.caret(&f.view().shown), "•••".len(), "the caret among the dots");
    f.edit(FieldEdit::Insert("x".into())).unwrap();
    assert_eq!(f.form().value(Field::Password), "pä5x5");
    // A click places the caret by the dots: after the second one, past the two-byte ä.
    f.edit(FieldEdit::Select { anchor: 0, caret: "••".len() }).unwrap();
    assert_eq!(f.selected().as_deref(), Some("••"));
    f.edit(FieldEdit::Insert("P".into())).unwrap();
    assert_eq!(f.form().value(Field::Password), "P5x5");
    // Copy and Cut are refused: nothing reaches the clipboard and the text stays.
    f.edit(FieldEdit::SelectAll).unwrap();
    assert_eq!(f.edit(FieldEdit::Copy), Err(NO_PASSWORD_COPY));
    assert_eq!(f.edit(FieldEdit::Cut), Err(NO_PASSWORD_COPY));
    assert_eq!((f.sql.take_clipboard(), f.form().value(Field::Password)), (None, "P5x5"));
    f.edit(FieldEdit::Edit { edit: Edit::Backspace, extend: false }).unwrap();
    assert_eq!(f.form().value(Field::Password), "");
}

#[test]
fn exports_path_and_the_filters_edit_at_their_caret_and_keep_their_rows() {
    let mut f = fixture(&[("a", NUMBERS)]);
    let console = f.console("a");
    f.open(&console, "select x, label from t;\n");
    f.caret(0);
    f.run(Command::Run);
    f.sql.run(Command::ExportResult, &mut f.editor).unwrap();
    let Some(Dialog::Export(e)) = f.sql.dialog().cloned() else { panic!() };
    let path = e.path.clone();
    assert!(path.ends_with("console-1.csv"), "{path}");
    // Typing reaches the path from the Export row, which stays selected; the arrows are the row's own there.
    assert_eq!((f.view().field, f.view().keys), (TextField::ExportPath, false));
    for _ in 0..4 { f.edit(key(Edit::Left, false)).unwrap(); }
    f.edit(FieldEdit::Insert("-2".into())).unwrap();
    let Some(Dialog::Export(e)) = f.sql.dialog().cloned() else { panic!() };
    assert_eq!((e.path, e.selected), (path.replace("console-1.csv", "console-1-2.csv"), 3));
    // A click in it selects its row, where the arrows move its caret.
    f.edit(FieldEdit::Select { anchor: 1, caret: 1 }).unwrap();
    assert!(matches!(f.sql.dialog(), Some(Dialog::Export(e)) if e.selected == 0));
    assert!(f.view().keys);
    f.sql.run(Command::Dismiss, &mut f.editor).unwrap();
    // The grid's filter: a caret move keeps the rows' order and the cursor; an edit narrows them.
    f.sql.run(Command::EditFilter, &mut f.editor).unwrap();
    f.edit(FieldEdit::Insert("ab".into())).unwrap();
    f.edit(key(Edit::Left, false)).unwrap();
    f.edit(FieldEdit::Insert("x".into())).unwrap();
    assert_eq!(f.sql.filtering(&f.editor), Some("axb"));
    // History's filter selects its first entry again only when its text changes.
    f.sql.run(Command::EndFilter, &mut f.editor).unwrap();
    f.sql.run(Command::History, &mut f.editor).unwrap();
    assert_eq!(f.view().field, TextField::HistoryFilter);
    f.edit(FieldEdit::Insert("select".into())).unwrap();
    f.sql.run(Command::MenuMove(Move::Down), &mut f.editor).unwrap();
    f.edit(key(Edit::Start, false)).unwrap();
    assert!(matches!(f.sql.dialog(), Some(Dialog::History { filter, .. }) if filter == "select"));
    f.edit(FieldEdit::Insert("x".into())).unwrap();
    assert!(matches!(f.sql.dialog(), Some(Dialog::History { selected: 0, filter }) if filter == "xselect"));
}

#[test]
fn compares_folder_takes_typing_only_on_the_folder_side_and_a_click_selects_its_row() {
    let mut f = fixture(&[("a", NUMBERS)]);
    f.sql.run(Command::CompareSchemas, &mut f.editor).unwrap();
    // A connection on the right: no field, and typing says why.
    if let Some(Dialog::Compare(c)) = &mut f.sql.dialog { c.right = 0; }
    assert_eq!(f.sql.text_field(&f.editor), None);
    assert_eq!(f.edit(FieldEdit::Insert("x".into())), Err(RIGHT_CONNECTION));
    // The folder side: typing from any row, the arrows its own on its row, a click selecting that row.
    if let Some(Dialog::Compare(c)) = &mut f.sql.dialog { (c.right, c.selected) = (1, 3); }
    assert_eq!((f.view().field, f.view().keys), (TextField::CompareFolder, false));
    f.edit(FieldEdit::Insert("snp".into())).unwrap();
    f.edit(FieldEdit::Select { anchor: 2, caret: 2 }).unwrap();
    assert!(f.view().keys);
    f.edit(FieldEdit::Insert("a".into())).unwrap();
    assert!(matches!(f.sql.dialog(), Some(Dialog::Compare(c)) if c.folder == "snap" && c.selected == 2), "{:?}", f.sql.dialog());
}
