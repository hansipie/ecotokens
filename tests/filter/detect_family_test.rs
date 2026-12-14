#[path = "../git_env.rs"]
mod git_env;

use ecotokens::filter::{detect_family, project_root_for_cwd};
use ecotokens::metrics::store::CommandFamily;
use std::process::Command;

// --- Cas nominaux (commandes bare) ---

#[test]
fn bare_git() {
    assert_eq!(detect_family("git status"), CommandFamily::Git);
}

#[test]
fn bare_cargo() {
    assert_eq!(detect_family("cargo build"), CommandFamily::Cargo);
}

#[test]
fn bare_python() {
    assert_eq!(detect_family("python3 main.py"), CommandFamily::Python);
    assert_eq!(detect_family("pytest tests/"), CommandFamily::Python);
    assert_eq!(detect_family("uv run pytest"), CommandFamily::Python);
    assert_eq!(detect_family("ruff check ."), CommandFamily::Python);
}

#[test]
fn bare_js() {
    assert_eq!(detect_family("npm test"), CommandFamily::Js);
    assert_eq!(detect_family("npx jest"), CommandFamily::Js);
    assert_eq!(detect_family("pnpm build"), CommandFamily::Js);
}

// --- Chemins absolus ---

#[test]
fn absolute_path_git() {
    assert_eq!(detect_family("/usr/bin/git status"), CommandFamily::Git);
}

#[test]
fn absolute_path_cargo() {
    assert_eq!(
        detect_family("/usr/local/bin/cargo build"),
        CommandFamily::Cargo
    );
}

#[test]
fn absolute_path_python() {
    assert_eq!(
        detect_family("/usr/bin/python3 script.py"),
        CommandFamily::Python
    );
    assert_eq!(
        detect_family("/usr/bin/pytest tests/"),
        CommandFamily::Python
    );
}

// --- Chemins relatifs / venvs ---

#[test]
fn venv_pytest() {
    assert_eq!(
        detect_family(".venv/bin/pytest tests/"),
        CommandFamily::Python
    );
}

#[test]
fn venv_python() {
    assert_eq!(
        detect_family(".venv/bin/python -m pytest"),
        CommandFamily::Python
    );
}

#[test]
fn venv_pip() {
    assert_eq!(
        detect_family(".venv/bin/pip install -r requirements.txt"),
        CommandFamily::Python
    );
}

#[test]
fn venv_ruff() {
    assert_eq!(
        detect_family(".venv/bin/ruff check ."),
        CommandFamily::Python
    );
}

// --- Version managers ---

#[test]
fn pyenv_pip() {
    assert_eq!(
        detect_family("~/.pyenv/shims/pip install requests"),
        CommandFamily::Python
    );
}

#[test]
fn cargo_bin_path() {
    assert_eq!(
        detect_family("~/.cargo/bin/cargo build --release"),
        CommandFamily::Cargo
    );
}

// --- Wrappers poetry / pipx ---

#[test]
fn poetry_run() {
    assert_eq!(detect_family("poetry run pytest"), CommandFamily::Python);
}

#[test]
fn pipx_run() {
    assert_eq!(
        detect_family("pipx run ruff check ."),
        CommandFamily::Python
    );
}

// --- Node modules locaux ---

#[test]
fn local_jest() {
    assert_eq!(
        detect_family("./node_modules/.bin/jest --coverage"),
        CommandFamily::Js
    );
}

#[test]
fn local_eslint() {
    assert_eq!(
        detect_family("./node_modules/.bin/eslint src/"),
        CommandFamily::Js
    );
}

// --- Python version-specific ---

#[test]
fn python_versioned() {
    assert_eq!(detect_family("python3.11 -m pytest"), CommandFamily::Python);
    assert_eq!(
        detect_family("python3.12 -m pip install"),
        CommandFamily::Python
    );
}

// --- bash -c / sh -c wrapping ---

#[test]
fn bash_c_git() {
    assert_eq!(detect_family("bash -c \"git status\""), CommandFamily::Git);
}

#[test]
fn bash_c_cargo() {
    assert_eq!(
        detect_family("bash -c 'cargo build --release'"),
        CommandFamily::Cargo
    );
}

#[test]
fn sh_c_npm() {
    assert_eq!(detect_family("sh -c \"npm test\""), CommandFamily::Js);
}

#[test]
fn zsh_c_python() {
    assert_eq!(
        detect_family("zsh -c \"python3 script.py\""),
        CommandFamily::Python
    );
}

#[test]
fn bash_e_c_git() {
    // Flags supplémentaires avant -c
    assert_eq!(
        detect_family("bash -e -c \"git log --oneline\""),
        CommandFamily::Git
    );
}

#[test]
fn bash_c_unquoted() {
    assert_eq!(detect_family("bash -c cargo test"), CommandFamily::Cargo);
}

#[test]
fn bash_c_unknown_stays_generic() {
    assert_eq!(
        detect_family("bash -c \"bundle exec rspec\""),
        CommandFamily::Generic
    );
}

// --- Cas qui doivent rester Generic ---

#[test]
fn unknown_stays_generic() {
    assert_eq!(detect_family("bundle exec rspec"), CommandFamily::Generic);
    assert_eq!(detect_family("./myscript.sh"), CommandFamily::Generic);
}

#[test]
fn temp_non_git_cwd_has_no_project_root() {
    let dir = tempfile::tempdir().unwrap();

    assert_eq!(project_root_for_cwd(dir.path()), None);
}

/// Set in the child process of `project_root_ignores_inherited_git_dir`.
const INHERITED_GIT_DIR_CHILD: &str = "ECOTOKENS_TEST_INHERITED_GIT_DIR_CHILD";

/// Git exports `GIT_DIR` to hooks and `rebase --exec` run in a linked
/// worktree. Inherited, it made `git rev-parse --show-toplevel` report any
/// directory as a work-tree top, so a temporary directory became a project.
/// The test process cannot safely change its own environment, so it reruns
/// itself with `GIT_DIR` set.
#[test]
fn project_root_ignores_inherited_git_dir() {
    if std::env::var_os(INHERITED_GIT_DIR_CHILD).is_some() {
        assert!(std::env::var_os("GIT_DIR").is_some());
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(project_root_for_cwd(dir.path()), None);
        return;
    }

    let repo = tempfile::tempdir().unwrap();
    let init = git_env::without_repo_env(&mut Command::new("git"))
        .args(["init", "-q"])
        .current_dir(repo.path())
        .output()
        .expect("git init should run");
    assert!(init.status.success(), "git init should succeed");

    let child = git_env::without_repo_env(&mut Command::new(std::env::current_exe().unwrap()))
        .args(["--exact", "project_root_ignores_inherited_git_dir"])
        .env(INHERITED_GIT_DIR_CHILD, "1")
        .env("GIT_DIR", repo.path().join(".git"))
        .output()
        .expect("test binary should rerun");
    let stdout = String::from_utf8_lossy(&child.stdout);
    assert!(
        child.status.success() && stdout.contains("1 passed"),
        "child run failed:\n{stdout}\n{}",
        String::from_utf8_lossy(&child.stderr)
    );
}

#[test]
fn temp_git_repo_keeps_project_root() {
    let dir = tempfile::tempdir().unwrap();
    let output = git_env::without_repo_env(&mut Command::new("git"))
        .args(["init"])
        .current_dir(dir.path())
        .output()
        .expect("git init should run");
    assert!(
        output.status.success(),
        "git init should succeed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    assert_eq!(
        project_root_for_cwd(dir.path()).as_deref(),
        Some(dir.path().to_str().unwrap())
    );
}

// --- Hermes Agent tool labels (hermes-tool:<name>) ---

#[test]
fn hermes_tool_read_file_is_fs() {
    assert_eq!(detect_family("hermes-tool:read_file"), CommandFamily::Fs);
    assert_eq!(
        detect_family("hermes-tool:list_directory"),
        CommandFamily::Fs
    );
    assert_eq!(detect_family("hermes-tool:create_file"), CommandFamily::Fs);
    assert_eq!(detect_family("hermes-tool:edit_file"), CommandFamily::Fs);
    assert_eq!(detect_family("hermes-tool:delete_file"), CommandFamily::Fs);
}

#[test]
fn hermes_tool_search_files_is_grep() {
    assert_eq!(
        detect_family("hermes-tool:search_files"),
        CommandFamily::Grep
    );
    assert_eq!(detect_family("hermes-tool:find_files"), CommandFamily::Grep);
    assert_eq!(
        detect_family("hermes-tool:search_in_file"),
        CommandFamily::Grep
    );
}

#[test]
fn hermes_tool_browser_is_network() {
    assert_eq!(
        detect_family("hermes-tool:browser_snapshot"),
        CommandFamily::Network
    );
    assert_eq!(
        detect_family("hermes-tool:browser_navigate"),
        CommandFamily::Network
    );
    assert_eq!(
        detect_family("hermes-tool:web_fetch"),
        CommandFamily::Network
    );
    assert_eq!(
        detect_family("hermes-tool:web_search"),
        CommandFamily::Network
    );
}

#[test]
fn hermes_tool_python_is_python() {
    assert_eq!(
        detect_family("hermes-tool:run_python_code"),
        CommandFamily::Python
    );
    assert_eq!(
        detect_family("hermes-tool:execute_python"),
        CommandFamily::Python
    );
}

#[test]
fn hermes_tool_unknown_is_generic() {
    assert_eq!(
        detect_family("hermes-tool:delegate_task"),
        CommandFamily::Generic
    );
    assert_eq!(
        detect_family("hermes-tool:custom_mcp_tool"),
        CommandFamily::Generic
    );
    assert_eq!(
        detect_family("hermes-tool:run_shell_command"),
        CommandFamily::Generic
    );
}
