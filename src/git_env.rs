//! Running `git` to find the repository around a directory.
//!
//! Git exports `GIT_DIR` and `GIT_INDEX_FILE` to the processes it spawns
//! (hooks, `rebase --exec`), and in a linked worktree `GIT_DIR` points at
//! `.git/worktrees/<name>`. A child `git rev-parse` that inherits them ignores
//! its current directory: with `GIT_DIR` alone it reports that directory as
//! the work-tree top, even outside any repository. Dropping these variables
//! makes git discover the repository from `current_dir`, which is what every
//! caller here wants.

use std::process::Command;

/// Variables that make git use another repository, index or work tree than
/// the one found from the current directory.
pub const REPO_ENV_VARS: &[&str] = &[
    "GIT_DIR",
    "GIT_INDEX_FILE",
    "GIT_WORK_TREE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_COMMON_DIR",
    "GIT_NAMESPACE",
    "GIT_PREFIX",
];

/// A `git` command that finds its repository from its current directory only.
pub fn git() -> Command {
    let mut cmd = Command::new("git");
    for var in REPO_ENV_VARS {
        cmd.env_remove(var);
    }
    cmd
}
