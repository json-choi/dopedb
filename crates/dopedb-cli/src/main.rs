//! The `dopedb` command.
//!
//! An AI tool starts `dopedb mcp` and talks to it over standard input and output. The
//! command holds no connection details and decides nothing: it hands every call to the
//! running DopeDB app and gives back what the app says.

mod app;
mod mcp;

use std::process::ExitCode;

const HELP: &str = "\
The command line of DopeDB.

  dopedb mcp        Serve the databases of the running DopeDB app to an AI tool (MCP over stdio)
  dopedb --version  Print the version

Add it to an AI tool:

  claude mcp add --scope user dopedb -- dopedb mcp
  codex mcp add dopedb -- dopedb mcp
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["mcp"] => mcp::serve(),
        ["--version" | "-V"] => {
            println!("dopedb {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        ["--help" | "-h" | "help"] | [] => {
            print!("{HELP}");
            ExitCode::SUCCESS
        }
        _ => {
            eprint!("{HELP}");
            ExitCode::from(2)
        }
    }
}
