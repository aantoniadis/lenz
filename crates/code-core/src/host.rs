//! What a host app (Lenz SQL) keeps of Lenz Code's view: the commands it hides from both menus and keys, and whether
//! Lenz Code's own status items and start text show. Lenz Code itself runs without a host.
use crate::{actions::CommandGroup, session::CommandId};
#[cfg(all(feature = "ai", unix))]
pub use lenz_agent::companion::{Agent, Note, Offer, Reply, Skill, Tool};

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

/// What the host says at the end of a line, faint, where Lenz Code writes a debugger's values (Lenz SQL: what a step of
/// a plan did there). A problem on the line is said in its place. The text never moves for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostNote {
    /// 0-based line it follows.
    pub line: usize,
    pub text: String,
    /// It stands out: drawn in the accent colour.
    pub loud: bool,
}

/// The agents of a host: what it offers them. Their commands show once AI Features are on, and every file the user has
/// open there counts as theirs to point at.
#[cfg(all(feature = "ai", unix))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Agents {
    pub offer: Offer,
    /// What turning AI Features on says: who hears what.
    pub notice: &'static str,
    /// Where their panel stands until the user moves it.
    pub side: crate::terminal::Side,
}

/// What an agent says to a host, which collects it ([`crate::session::Session::agent_words`]).
#[cfg(all(feature = "ai", unix))]
#[derive(Debug)]
pub enum AgentWord {
    /// A call of one of the host's tools; its answer is due within the tool's wait.
    Call { agent: Agent, tool: &'static str, given: serde_json::Value, reply: Reply<Result<String, String>> },
    /// The user sent a prompt; the answer goes along with it, after `unsaved`, what Lenz Code itself has to say.
    Prompt { agent: Agent, unsaved: String, reply: Reply<String> },
    /// The answer to the prompt ended, or was interrupted.
    Rested(Agent),
    Gone(Agent),
}

/// A command of the host's in Search Everywhere. The one chosen there is the host's to run
/// ([`crate::session::State::host_action`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostAction {
    pub label: &'static str,
    pub group: &'static str,
    pub shortcut: Option<&'static str>,
    /// Why it cannot run now.
    pub disabled: Option<&'static str>,
}

/// What the host adds to Search Everywhere: its commands, and files of its own outside the open folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HostSearch {
    pub actions: Vec<HostAction>,
    pub files: Vec<std::path::PathBuf>,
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
    #[cfg(all(feature = "ai", unix))]
    pub agents: Option<Agents>,
}

impl Host {
    pub fn hides(&self, id: CommandId) -> bool {
        self.hidden.contains(&id) || self.hidden_groups.contains(&id.group())
    }

    /// Whether agents work in it.
    pub fn has_agents(&self) -> bool {
        #[cfg(all(feature = "ai", unix))]
        return self.agents.is_some();
        #[cfg(not(all(feature = "ai", unix)))]
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hides_groups_and_single_commands() {
        let host = Host { hidden_groups: vec![CommandGroup::Git], hidden: vec![CommandId::About], plain: true, ..Host::default() };
        assert!(host.hides(CommandId::About));
        assert!(CommandId::ALL.iter().any(|&id| id.group() == CommandGroup::Git && host.hides(id)));
        assert!(!host.hides(CommandId::Open));
    }
}
