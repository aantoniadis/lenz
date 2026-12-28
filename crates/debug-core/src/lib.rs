//! Lenz's Debug Adapter Protocol client. Lenz is only a client: the debugger is the adapter, out of process (Ruby's
//! `debug` gem serves the protocol itself). This crate has no editor or UI code: [`wire`] frames messages,
//! [`connection`] reads and writes a socket, or an adapter's input and output, on its own thread, and [`session`] keeps
//! a session's state from the messages, so the editor core decides what to show and both frontends present it.

pub mod connection;
pub mod session;
pub mod wire;

pub use connection::{ConnectError, Connection, Incoming};
pub use session::{FAILED, Adapter, Answer, Breakpoint, Caught, Written, ConsoleKind, ConsoleLine, Debugger, Fold, Frame, Inspected, OPEN_PORT, Paths, Peek, RunRequest, Slot, Spec, Status, Step, Stop, Thread, VariableRow, Watch};
