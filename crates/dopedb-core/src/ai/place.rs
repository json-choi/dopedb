//! Which AI tool, working in which folder.

use std::path::{Component, Path, PathBuf};

/// An AI tool in one folder. Both are what the tool says about itself; whoever can run
/// programs as this user could say the same.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Place {
    /// Such as `claude-code`.
    pub client: String,
    /// The project's folder, or empty when the tool works in none.
    pub folder: String,
}

impl Place {
    /// `cwd` is the folder the tool was started in.
    pub(super) fn new(client: &str, cwd: Option<&Path>) -> Self {
        let client: String = client
            .chars()
            .filter(|c| !c.is_control())
            .take(60)
            .collect();
        Self {
            client: if client.trim().is_empty() {
                "unknown".into()
            } else {
                client.trim().into()
            },
            folder: cwd
                .and_then(project_folder)
                .map(|folder| folder.display().to_string())
                .unwrap_or_default(),
        }
    }

    /// The tool's name as people know it.
    pub fn client_name(&self) -> &str {
        Self::name_of(&self.client)
    }

    /// The name people know a client by, when only that was kept.
    pub fn name_of(client: &str) -> &str {
        client_name(client)
    }

    /// Whether a decision about this place also holds for `other`.
    pub fn covers(&self, other: &Self) -> bool {
        self.client == other.client
            && (self.folder == other.folder
                || (!self.folder.is_empty() && Path::new(&other.folder).starts_with(&self.folder)))
    }
}

fn client_name(client: &str) -> &str {
    let lower = client.to_ascii_lowercase();
    let known = [
        ("claude-code", "Claude Code"),
        ("claude", "Claude"),
        ("codex", "Codex"),
        ("cursor", "Cursor"),
        ("gemini", "Gemini CLI"),
        ("windsurf", "Windsurf"),
        ("visual studio code", "VS Code"),
        ("vscode", "VS Code"),
        ("zed", "Zed"),
        ("opencode", "OpenCode"),
    ];
    known
        .iter()
        .find(|(prefix, _)| lower.starts_with(prefix))
        .map_or(client, |(_, name)| name)
}

/// The folder a person would call the project: the repository around `cwd`, and for a
/// linked worktree the repository it belongs to.
fn project_folder(cwd: &Path) -> Option<PathBuf> {
    let cwd = dunce::canonicalize(cwd).ok()?;
    // The top of a disk is where tools start that know no folder.
    if !cwd
        .components()
        .any(|part| matches!(part, Component::Normal(_)))
    {
        return None;
    }
    let repository = cwd.ancestors().find(|folder| folder.join(".git").exists());
    let Some(repository) = repository else {
        return Some(cwd);
    };
    Some(main_worktree(repository).unwrap_or_else(|| repository.to_owned()))
}

/// In a linked worktree, `.git` is a file that names the main repository.
fn main_worktree(folder: &Path) -> Option<PathBuf> {
    let link = std::fs::read_to_string(folder.join(".git")).ok()?;
    let inside = folder.join(link.strip_prefix("gitdir:")?.trim());
    let git = inside.ancestors().find(|part| part.ends_with(".git"))?;
    if inside.parent()? != git.join("worktrees") {
        return None;
    }
    dunce::canonicalize(git.parent()?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_stands_for_its_repository_and_what_is_inside() {
        let root = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(root.path()).unwrap();
        let main = root.join("shop");
        let deep = main.join("src/api");
        let worktree = root.join("elsewhere");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::create_dir_all(main.join(".git/worktrees/elsewhere")).unwrap();
        std::fs::create_dir_all(&worktree).unwrap();
        let link = format!(
            "gitdir: {}\n",
            main.join(".git/worktrees/elsewhere").display()
        );
        std::fs::write(worktree.join(".git"), link).unwrap();

        let place = |folder: &Path| Place::new("claude-code", Some(folder));
        assert_eq!(place(&deep).folder, main.display().to_string());
        assert_eq!(place(&worktree), place(&main));
        assert_eq!(place(Path::new("/")).folder, "");
        assert_eq!(Place::new("a\nb", None).client, "ab");

        let plain = root.join("notes");
        std::fs::create_dir_all(plain.join("today")).unwrap();
        assert!(place(&plain).covers(&place(&plain.join("today"))));
        assert!(!place(&plain).covers(&place(&main)));
        assert!(!place(&plain).covers(&Place::new("codex", Some(&plain))));
        // A name that only starts the same is another folder.
        std::fs::create_dir_all(root.join("notes-old")).unwrap();
        assert!(!place(&plain).covers(&place(&root.join("notes-old"))));
        // An unknown folder is not above every other one.
        assert!(!place(Path::new("/")).covers(&place(&main)));
    }
}
