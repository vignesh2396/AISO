#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if std::env::args().any(|argument| argument == "--mcp") {
        if let Err(error) = aiso_desktop_lib::run_mcp() {
            eprintln!("AISO MCP server error: {error}");
            std::process::exit(1);
        }
    } else {
        aiso_desktop_lib::run();
    }
}
