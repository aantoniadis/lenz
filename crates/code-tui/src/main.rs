#![forbid(unsafe_code)]

fn main() -> std::process::ExitCode {
    // Started by a command-line agent during an AI run: relays its MCP messages; no terminal UI.
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    if let Some(code) = code_core::mcp_command(&args) { return code; }
    code_tui::main()
}
