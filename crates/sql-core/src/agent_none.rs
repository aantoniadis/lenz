//! A build without agents: nothing to offer, and none of their code.
use code_core::session::Session;

use crate::{Command, connections::Connection, Editor, Ready, Sql, db::Event};

impl Sql {
    pub(crate) fn agent_sync(&mut self, _: &mut dyn Editor) {}
    pub(crate) fn agent_leaves(&mut self, _: &str) {}
    pub(crate) fn agent_event(&mut self, event: Event) -> Option<Event> { Some(event) }
    pub(crate) fn agent_busy(&self) -> bool { false }
    pub(crate) fn agent_status(&self) -> Option<String> { None }
    pub(crate) fn agent_ready(&self, _: &Command, _: &Session) -> Ready { Err("This build of Lenz SQL has no AI Features") }
    pub(crate) fn agent_run(&mut self, _: &Command, _: &Session) {}
    pub(crate) fn agent_fetch(&mut self, _: u64, _: u64, _: u64) {}
    pub(crate) fn agent_stop_fetch(&mut self, _: u64, _: u64) {}
    pub fn answer_waiting(&self) -> Option<String> { None }
    pub(crate) fn agent_rewrote(&mut self, _: &str, _: &str) {}
    pub fn agent_about(&self) -> Option<String> { None }
    pub(crate) fn agent_ask_about(&mut self, _: &mut dyn Editor) {}
    pub fn agent_connections(&self, _: &Session) -> Option<String> { None }
    pub(crate) fn agent_reaches(&self, _: &str, _: &Session) -> bool { false }
    pub(crate) fn agent_reach_row(&self, _: &Connection, _: &Session) -> String { String::new() }
    pub(crate) fn agent_reach_toggle(&mut self, _: &str, _: &Session) {}
    pub(crate) fn agent_close(&self, _: u64) {}
}
