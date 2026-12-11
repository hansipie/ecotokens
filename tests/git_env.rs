//! Keeps the git commands that tests spawn inside their own temporary
//! repository (issue #169).
//!
//! When `cargo test` runs from a git hook, git exports variables that point at
//! the repository being committed. Under `git commit -a`, `GIT_INDEX_FILE` is
//! the absolute path of its `index.lock`: a child `git add` or `git diff` that
//! inherits it reads or writes the real index instead of the temporary one.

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

/// Removes [`REPO_ENV_VARS`] from `cmd`, so git (or a binary that runs git)
/// works on the repository of its current directory.
pub fn without_repo_env(cmd: &mut Command) -> &mut Command {
    for var in REPO_ENV_VARS {
        cmd.env_remove(var);
    }
    cmd
}
