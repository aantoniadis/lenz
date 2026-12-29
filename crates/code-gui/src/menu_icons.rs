//! The icons in Lenz Code's menus: the usual actions carry one, the rest leave its column empty.
use code_core::session::{CommandId as Id, Submenu};
use code_core::actions::CommandGroup;
use lenz_gpui::icons::*;

pub(super) fn command(id: Id) -> Option<char> {
    Some(match id {
        Id::Definition | Id::ShowInSource => GO_TO_FILE,
        Id::Usages => REFERENCES,
        Id::Documentation => BOOK,
        Id::RenameSymbol | Id::RenameExplorerEntry => RENAME,
        Id::CallHierarchy | Id::TypeHierarchy => TYPE_HIERARCHY,
        Id::Copy | Id::CopyExplorerEntry => COPY,
        Id::Paste | Id::PasteExplorerEntry => CLIPPY,
        Id::Delete | Id::DeleteExplorerEntry => TRASH,
        Id::SendSelectionToTerminal | Id::PasteTerminalPath | Id::NewTerminal => TERMINAL,
        Id::AskClaudeAboutThis | Id::AskClaudeAboutEntry => SPARKLE,
        Id::AnnotateBlame | Id::ShowCommit => GIT_COMMIT,
        Id::ShowCommitDiff | Id::CompareWith => DIFF,
        Id::ExplorerHistory => HISTORY,
        Id::LocateFile => TARGET,
        Id::OpenInEditor => EDIT,
        Id::OpenWithDefaultApp => LINK_EXTERNAL,
        Id::SplitRight => SPLIT_HORIZONTAL,
        Id::SplitDown => SPLIT_VERTICAL,
        Id::PreviewBeside => OPEN_PREVIEW,
        Id::ReadOnlyMode => LOCK,
        Id::RunTestAtCaret | Id::RunTestsInFile | Id::RunExplorerTests | Id::RunSelectedTest => PLAY,
        Id::DebugTestAtCaret | Id::DebugSelectedTest => BUG,
        Id::NewExplorerFile | Id::NewDocument => NEW_FILE,
        Id::NewExplorerFolder => NEW_FOLDER,
        Id::RestoreDeleted | Id::Undo => DISCARD,
        Id::Redo => REDO,
        Id::Open => FILE,
        Id::OpenFolder => FOLDER_OPENED,
        Id::OpenRecent => HISTORY,
        Id::Save => SAVE,
        Id::FindInFile | Id::SearchProject | Id::SearchEverywhere => SEARCH,
        Id::GitBranches => GIT_BRANCH,
        Id::EditingPreferences => SETTINGS_GEAR,
        Id::ChooseTheme => SYMBOL_COLOR,
        Id::Keymap => KEYBOARD,
        Id::About => INFO,
        Id::Close | Id::CloseWindow => CLOSE,
        Id::QuitAll => SIGN_OUT,
        _ => return None,
    })
}

pub(super) fn submenu(menu: Submenu) -> Option<char> {
    match menu {
        Submenu::Folding => Some(FOLD),
        Submenu::File => Some(LINK_EXTERNAL),
        Submenu::Split => Some(SPLIT_HORIZONTAL),
        Submenu::GoTo | Submenu::CopyAs => None,
    }
}

pub(super) fn group(group: CommandGroup) -> Option<char> {
    Some(match group {
        CommandGroup::Terminal => TERMINAL,
        CommandGroup::File => FILE,
        CommandGroup::View => EYE,
        CommandGroup::Navigate => GO_TO_FILE,
        CommandGroup::Find => SEARCH,
        CommandGroup::Selection => EDIT,
        CommandGroup::Git | CommandGroup::Branches => GIT_BRANCH,
        CommandGroup::Run => PLAY,
        CommandGroup::LanguageServers => SERVER,
        CommandGroup::Sql => DATABASE,
        CommandGroup::Folding => FOLD,
        CommandGroup::Compare | CommandGroup::GitCompare => DIFF,
        CommandGroup::Appearance => SYMBOL_COLOR,
        _ => return None,
    })
}
