//! What a host app (Lenz SQL) keeps of Lenz Code's view: the commands it hides from both menus and keys, and whether
//! Lenz Code's own status items and start text show. Lenz Code itself runs without a host.
use crate::{actions::CommandGroup, session::CommandId};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Host {
    /// Command groups hidden from both menus and refused from keys.
    pub hidden_groups: Vec<CommandGroup>,
    /// Further commands hidden the same way.
    pub hidden: Vec<CommandId>,
    /// Lenz Code's language server, SQL, folder trust and log status items and its start text stay hidden: the host
    /// presents its own.
    pub plain: bool,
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
        let host = Host { hidden_groups: vec![CommandGroup::Git], hidden: vec![CommandId::About], plain: true };
        assert!(host.hides(CommandId::About));
        assert!(CommandId::ALL.iter().any(|&id| id.group() == CommandGroup::Git && host.hides(id)));
        assert!(!host.hides(CommandId::Open));
    }
}
