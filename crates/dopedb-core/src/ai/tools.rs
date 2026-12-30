//! Telling the AI tools on this computer about DopeDB.
//!
//! The tools keep their own settings. DopeDB only runs the command each of them
//! offers for adding a server, and only when a person asks for it.

use std::path::{Path, PathBuf};

use crate::error::{Error, Result};
use crate::process::{find, quiet};
use crate::text;

/// An AI tool with a command of its own for adding servers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tool {
    ClaudeCode,
    Codex,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolState {
    /// Its command is not on this computer.
    NotFound,
    /// It does not know this DopeDB yet. It may know one that was moved or removed since.
    Available,
    Connected,
}

impl Tool {
    pub const ALL: [Self; 2] = [Self::ClaudeCode, Self::Codex];

    pub fn name(self) -> &'static str {
        match self {
            Self::ClaudeCode => "Claude Code",
            Self::Codex => "Codex",
        }
    }

    fn program(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude",
            Self::Codex => "codex",
        }
    }

    fn add(self) -> &'static [&'static str] {
        match self {
            Self::ClaudeCode => &["mcp", "add", "--scope", "user", "dopedb", "--"],
            Self::Codex => &["mcp", "add", "dopedb", "--"],
        }
    }

    fn remove(self) -> &'static [&'static str] {
        match self {
            Self::ClaudeCode => &["mcp", "remove", "--scope", "user", "dopedb"],
            Self::Codex => &["mcp", "remove", "dopedb"],
        }
    }

    /// The command a person can run in a terminal instead.
    pub fn command(self, command_line: &Path) -> String {
        let path = command_line.display().to_string();
        let path = if path.contains(' ') {
            format!("\"{path}\"")
        } else {
            path
        };
        format!("{} {} {path} mcp", self.program(), self.add().join(" "))
    }

    pub async fn state(self, command_line: &Path) -> ToolState {
        let Some(program) = find(self.program()).await else {
            return ToolState::NotFound;
        };
        // Both tools write a line `command: <path>`, and fail when there is no entry.
        let entry = run(&program, &["mcp", "get", "dopedb"]).await;
        let path = command_line.display().to_string();
        let starts_this_app = entry.is_ok_and(|entry| {
            let mut settings = entry.lines().filter_map(|line| line.split_once(": "));
            settings.any(|(_, value)| value.trim() == path)
        });
        if starts_this_app {
            ToolState::Connected
        } else {
            ToolState::Available
        }
    }

    /// Add DopeDB to the tool, replacing an entry that points somewhere else.
    pub async fn connect(self, command_line: &Path) -> Result<()> {
        let program = self.find().await?;
        let path = command_line.display().to_string();
        let mut args = self.add().to_vec();
        args.extend([path.as_str(), "mcp"]);
        let _ = run(&program, self.remove()).await;
        run(&program, &args).await.map(|_| ())
    }

    pub async fn disconnect(self) -> Result<()> {
        run(&self.find().await?, self.remove()).await.map(|_| ())
    }

    async fn find(self) -> Result<PathBuf> {
        let name = self.name();
        let program = self.program();
        find(program).await.ok_or_else(|| {
            Error::not_found(text!(
                "이 컴퓨터에서 {name}({program} 명령)을 찾지 못했습니다.",
                "{name} (the {program} command) was not found on this computer."
            ))
        })
    }
}

/// Settings for any other tool that takes a list of MCP servers.
pub fn settings(command_line: &Path) -> String {
    let settings = serde_json::json!({
        "mcpServers": { "dopedb": { "command": command_line, "args": ["mcp"] } }
    });
    serde_json::to_string_pretty(&settings).unwrap_or_default()
}

/// The `dopedb` command that belongs to this app.
pub fn command_line() -> PathBuf {
    let app = std::env::current_exe().unwrap_or_default();
    let folder = app.parent().unwrap_or(Path::new(""));
    // Next to the app in a macOS bundle, where file names ignore case.
    if folder.ends_with("Contents/MacOS") {
        return folder.with_file_name("Helpers").join("dopedb");
    }
    folder.join(format!("dopedb{}", std::env::consts::EXE_SUFFIX))
}

async fn run(program: &Path, args: &[&str]) -> Result<String> {
    let mut command = quiet(program).await;
    // Neither tool should pick up settings of whatever folder the app started in.
    command
        .args(args)
        .current_dir(dirs::home_dir().unwrap_or_else(|| "/".into()));
    let output = tokio::time::timeout(std::time::Duration::from_secs(30), command.output())
        .await
        .map_err(|_| Error::timed_out(std::time::Duration::from_secs(30)))??;
    let said = |bytes: &[u8]| String::from_utf8_lossy(bytes).trim().to_owned();
    if output.status.success() {
        return Ok(said(&output.stdout));
    }
    let mut message = said(&output.stderr);
    if message.is_empty() {
        message = said(&output.stdout);
    }
    Err(Error::local(text!(
        "명령이 실패했습니다: {message}",
        "The command failed: {message}"
    )))
}
