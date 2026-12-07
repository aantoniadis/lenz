//! What a host app (Lenz SQL) keeps of Lenz Code's view: the commands it hides from both menus and keys, and whether
//! Lenz Code's own status items and start text show. Lenz Code itself runs without a host.
use crate::{actions::CommandGroup, session::CommandId};

/// A run control the host puts in a file's gutter, in the column of Lenz Code's test controls (Lenz SQL: one per
/// statement). A click on it is the host's ([`crate::session::State::host_run_click`]), never a test run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostRun {
    /// 0-based line it sits on.
    pub line: usize,
    pub mark: crate::test_results::Mark,
    /// What pointing at it says.
    pub tip: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Host {
    /// Command groups hidden from both menus and refused from keys.
    pub hidden_groups: Vec<CommandGroup>,
    /// Further commands hidden the same way.
    pub hidden: Vec<CommandId>,
    /// Lenz Code's language server, SQL, folder trust and log status items and its start text stay hidden: the host
    /// presents its own.
    pub plain: bool,
    /// The host draws its own panel on the left: Lenz Code's explorer, its toggle and its commands stay hidden.
    pub panel: bool,
}

impl Host {
    pub fn hides(&self, id: CommandId) -> bool {
        self.hidden.contains(&id) || self.hidden_groups.contains(&id.group())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hides_groups_and_single_commands() {
        let host = Host { hidden_groups: vec![CommandGroup::Git], hidden: vec![CommandId::About], plain: true, panel: false };
        assert!(host.hides(CommandId::About));
        assert!(CommandId::ALL.iter().any(|&id| id.group() == CommandGroup::Git && host.hides(id)));
        assert!(!host.hides(CommandId::Open));
    }
}
