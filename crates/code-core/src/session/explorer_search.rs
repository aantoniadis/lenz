//! Explorer speed search only visits the cached, visible rows; it never opens a candidate while typing.
use super::*;
pub use lenz_content::tree::{Search as ExplorerSearch, SearchInput as ExplorerSearchInput};
use lenz_content::tree::Found;

impl Session {
    pub(super) fn explorer_search(&mut self, input: ExplorerSearchInput) -> Effect {
        let repaint = Effect { repaint: true, ..Effect::default() };
        let selected = self.state.explorer.selected.as_deref().map(Arc::<str>::from);
        // The search reads the rows it is part of: it steps out of the state while it does.
        let mut search = std::mem::take(&mut self.state.explorer_search);
        let found = search.input(input, self.state.tree_rows(), selected);
        self.state.explorer_search = search;
        match found {
            Found::Show(path) => self.show_created(path),
            Found::Activate(path) => return self.activate_tree(path, false),
            Found::Nothing => {}
        }
        repaint
    }
}
