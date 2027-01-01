use clap::{CommandFactory, Parser, Subcommand};
use clap_complete::{generate, Shell};
use ratatui::backend::CrosstermBackend;
use ratatui::crossterm::event::{poll, read, Event, KeyCode, KeyEventKind, KeyModifiers};
use ratatui::crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::crossterm::ExecutableCommand;
use ratatui::Terminal;
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::config::default_index_dir;

mod abbreviations;
mod config;
mod daemon;
mod debuglog;
mod doctor;
mod duplicates;
mod embed;
mod filter;
mod git_env;
mod handoff;
mod hook;
mod http;
mod install;
mod install_wizard;
mod jev;
mod masking;
mod mcp;
mod metrics;
mod rawstore;
#[cfg(feature = "rewrite")]
mod rewrite;
mod router;
mod search;
mod tokens;
mod trace;
mod tui;

#[derive(Parser)]
#[command(
    name = "ecotokens",
    version,
    about = "Token-saving companion for AI coding agents"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Intercept a bash command via PreToolUse hook (reads JSON from stdin)
    Hook,
    /// Intercept a Gemini CLI tool call via BeforeTool hook (reads JSON from stdin)
    HookGemini,
    /// Intercept an Antigravity tool call via PreToolUse hook (reads JSON from stdin)
    HookAntigravity,
    /// Intercept a Qwen Code tool call via PreToolUse hook (reads JSON from stdin)
    HookQwen,
    /// Intercept a native Claude Code tool result via PostToolUse hook (reads JSON from stdin)
    HookPost {
        /// Harness that triggered this hook (claude, pi, opencode). Default: claude
        #[arg(long, default_value = "claude")]
        agent: String,
    },
    /// Intercept a Gemini CLI tool result via AfterTool hook (reads JSON from stdin)
    HookPostGemini,
    /// Intercept a Qwen Code tool result via PostToolUse hook (reads JSON from stdin)
    HookPostQwen,
    /// Intercept a Codex Bash tool call via PreToolUse hook (reads JSON from stdin)
    HookCodex,
    /// Intercept a Codex Bash tool result via PostToolUse hook (reads JSON from stdin)
    HookPostCodex,
    /// Model router: size a Claude Code message with Jev via UserPromptSubmit hook (reads JSON from stdin)
    HookPrompt,
    /// Model router: SessionStart / SessionEnd hook that measures delegated jobs and reminds of
    /// unjudged ones (reads JSON from stdin; argument: start | end)
    HookRouterSession {
        /// Which event triggered the hook: start or end
        event: String,
    },
    /// Model router: Jev sizes each message and small jobs go to cheaper helper agents
    Router {
        #[command(subcommand)]
        action: RouterAction,
    },
    /// Session handoff: SessionStart hook that re-injects a saved state (reads JSON from stdin)
    HookHandoff,
    /// Session handoff: save the state of a session and carry it across /clear or a compaction
    Handoff {
        #[command(subcommand)]
        action: HandoffAction,
    },
    /// Execute a command, filter its output, record metrics
    Filter {
        #[arg(last = true)]
        args: Vec<String>,
        #[arg(long)]
        debug: bool,
        /// Working directory for git root detection (used by Pi extension)
        #[arg(long)]
        cwd: Option<PathBuf>,
        /// Harness that triggered this filter (claude, antigravity, gemini, qwen, pi, codex, opencode, cli). Default: cli
        #[arg(long, default_value = "cli")]
        agent: String,
        /// Claude Code subagent type that ran the command (set by the hook inside a subagent)
        #[arg(long)]
        agent_type: Option<String>,
        /// Claude Code subagent instance that ran the command (set by the hook inside a subagent)
        #[arg(long)]
        agent_id: Option<String>,
    },
    /// Filter an already captured tool output from stdin, record metrics
    FilterOutput {
        /// Original command or tool label associated with the captured output
        #[arg(long)]
        command: String,
        /// Original exit code associated with the captured output
        #[arg(long, default_value_t = 0)]
        exit_code: i32,
        #[arg(long)]
        debug: bool,
        /// Working directory for git root detection
        #[arg(long)]
        cwd: Option<PathBuf>,
        /// Hermes hook type for metrics: transform-terminal-output (default) or transform-tool-result
        #[arg(long, default_value = "transform-terminal-output")]
        hook_type: String,
    },
    /// Show token savings report
    Gain {
        #[arg(
            long,
            default_value_t,
            value_name = "PERIOD",
            conflicts_with = "history"
        )]
        period: metrics::report::Period,
        /// Output as JSON
        #[arg(long)]
        json: bool,
        /// Show savings for last 24h, 7 days, and 30 days at once
        #[arg(long)]
        history: bool,
        /// Only this project (a directory inside it: its git root is used)
        #[arg(long, value_name = "PATH")]
        project: Option<PathBuf>,
        #[command(subcommand)]
        action: Option<GainAction>,
    },
    /// Show detailed Jev usage: calls, fallbacks, latency, tokens and cost
    Jev {
        #[arg(long, default_value_t, value_name = "PERIOD")]
        period: metrics::report::Period,
        /// Output as JSON
        #[arg(long)]
        json: bool,
        /// Only the calls made in this project (a directory inside it: its git root is used)
        #[arg(long, value_name = "PATH")]
        project: Option<PathBuf>,
    },
    /// Play a Space Invaders mini-game where each filtered command spawns an enemy
    Game {
        /// Period of filtered commands used to spawn enemies
        #[arg(long, default_value_t, value_name = "PERIOD")]
        period: metrics::report::Period,
    },
    /// Install ecotokens hook in ~/.claude/settings.json, ~/.gemini/config/hooks.json, ~/.gemini/settings.json, ~/.qwen/settings.json, ~/.pi/agent/extensions/, ~/.hermes/plugins/, ~/.codex/plugins/, or ~/.config/opencode/plugins/
    Install {
        /// Target AI tool to install for: claude, antigravity, gemini, qwen, pi, hermes, codex, opencode, or all (default: claude).
        /// Without any option on a terminal, `install` starts a setup assistant instead.
        #[arg(long)]
        target: Option<String>,
        /// Enable AI-powered output summarization via Ollama
        #[arg(long)]
        ai_summary: bool,
        /// Ollama model to use for AI summary (implies --ai-summary)
        #[arg(long)]
        ai_summary_model: Option<String>,
        /// (Hermes) Add ecotokens to plugins.enabled in ~/.hermes/config.yaml directly, without calling hermes CLI
        #[arg(long)]
        enable_plugin: bool,
    },
    /// Reconfigure ecotokens in the full-screen setup assistant (needs a terminal)
    Setup,
    /// Remove ecotokens hook from ~/.claude/settings.json, ~/.gemini/config/hooks.json, ~/.gemini/settings.json, ~/.qwen/settings.json, ~/.pi/agent/extensions/, ~/.hermes/plugins/, ~/.codex/plugins/, or ~/.config/opencode/plugins/
    Uninstall {
        /// Target to uninstall from: claude, antigravity, gemini, qwen, pi, hermes, codex, opencode, or all (default: claude)
        #[arg(long, default_value = "claude")]
        target: String,
    },
    /// Show or update configuration
    Config {
        /// Output as JSON
        #[arg(long)]
        json: bool,
        /// Set global debug mode
        #[arg(long, value_name = "true|false")]
        debug: Option<bool>,
        /// Enable or disable debug logging to ~/.config/ecotokens/debug.log
        #[arg(long, value_name = "true|false")]
        debuglog: Option<bool>,
        /// Enable or disable TypeSafe Jev judgments (requires TYPESAFE_API_KEY)
        #[arg(long, value_name = "true|false")]
        jev: Option<bool>,
        /// Enable or disable Jev line selection in the generic filter
        #[arg(long, value_name = "true|false")]
        jev_line_select: Option<bool>,
        /// Set embed provider: candle, ollama, none
        #[arg(long, value_parser = ["candle", "ollama", "none"])]
        embed_provider: Option<String>,
        /// Model name for the embeddings provider (e.g. sentence-transformers/all-MiniLM-L6-v2)
        #[arg(long)]
        embed_model: Option<String>,
        /// Base URL for the Ollama embedding API (e.g. http://localhost:11434)
        #[arg(long)]
        embed_url: Option<String>,
        /// Model used by `ecotokens rewrite` and the rewrite pipeline stage (empty string resets it)
        #[arg(long, value_name = "MODEL")]
        rewrite_model: Option<String>,
    },
    /// Diagnose common ecotokens setup issues without changing files
    Doctor {
        /// Output as JSON
        #[arg(long)]
        json: bool,
    },
    /// Index a directory for BM25 + symbolic search
    Index {
        #[arg(long)]
        path: Option<PathBuf>,
        #[arg(long)]
        index_dir: Option<PathBuf>,
        #[arg(long)]
        reset: bool,
    },
    /// List symbols in a file or directory
    Outline {
        path: PathBuf,
        #[arg(long, value_delimiter = ',')]
        kinds: Option<Vec<String>>,
        #[arg(long)]
        depth: Option<u32>,
        /// Output as JSON
        #[arg(long)]
        json: bool,
    },
    /// Look up a symbol by its stable ID
    Symbol {
        id: String,
        #[arg(long)]
        index_dir: Option<PathBuf>,
    },
    /// Search the indexed codebase
    Search {
        query: String,
        #[arg(long, default_value = "5")]
        top_k: usize,
        #[arg(long)]
        index_dir: Option<PathBuf>,
        /// Lines of context to show around each match (default: 2)
        #[arg(long, default_value = "2")]
        context: usize,
        /// Only return results from files matching this glob (repeatable)
        #[arg(long = "include", value_name = "GLOB")]
        include: Vec<String>,
        /// Skip results from files matching this glob (repeatable)
        #[arg(long = "exclude", value_name = "GLOB")]
        exclude: Vec<String>,
        /// Disable automatic trace augmentation for symbol queries
        #[arg(long)]
        no_trace: bool,
        /// Output as JSON
        #[arg(long)]
        json: bool,
    },
    /// Trace callers or callees of a symbol
    Trace {
        #[command(subcommand)]
        action: TraceAction,
    },
    /// Watch a directory and keep the index up to date automatically
    Watch {
        #[arg(long)]
        path: Option<PathBuf>,
        #[arg(long)]
        index_dir: Option<PathBuf>,
        /// Run in background (no TUI, log events to stdout)
        #[arg(long)]
        background: bool,
        /// Internal worker mode used by auto-watch supervisors.
        #[arg(long, hide = true)]
        background_worker: bool,
        /// Show status of background watch process
        #[arg(long)]
        status: bool,
        /// Stop the background watch process
        #[arg(long)]
        stop: bool,
        /// Output status as JSON
        #[arg(long)]
        json: bool,
    },
    /// Detect code duplications in the indexed codebase and propose refactoring
    Duplicates {
        #[arg(long, default_value = "70.0", help = "Minimum similarity %")]
        threshold: f32,
        #[arg(long, default_value = "5", help = "Minimum block size in lines")]
        min_lines: usize,
        #[arg(long)]
        index_dir: Option<PathBuf>,
        /// Output as JSON
        #[arg(long)]
        json: bool,
    },
    /// Called by SessionStart hook (Claude Code, Qwen Code, Codex) or Hermes on_session_start — starts watch if auto-watch is enabled
    SessionStart,
    /// Called by SessionEnd hook (Claude Code, Qwen Code) or Hermes on_session_end — stops watch if auto-watch is enabled
    SessionEnd,
    /// Enable or disable automatic watch on Claude Code session start/end
    AutoWatch {
        #[command(subcommand)]
        action: AutoWatchAction,
    },
    /// Enable, disable or inspect the word abbreviations token-saving feature
    Abbreviations {
        #[command(subcommand)]
        action: AbbreviationsAction,
    },
    /// Print the full (secret-masked) output behind a filtered result
    Show {
        /// Id printed after filtered output ("Full output saved: ecotokens show <id>")
        id: String,
    },
    /// Delete recorded interceptions (selective or total), or mask the secrets
    /// older versions stored in clear (--scrub-secrets)
    Clear {
        /// Delete ALL interceptions (required when no other filter is given)
        #[arg(long)]
        all: bool,
        /// Instead of deleting, mask secrets left in clear by older versions in
        /// the recorded commands, paths and content snapshots, then compact the
        /// database (VACUUM) and empty its WAL so the old bytes are gone from
        /// metrics.db and metrics.db-wal. No backup is made: a backup would keep
        /// the secrets. Copies made outside ecotokens (file backups, filesystem
        /// snapshots) are not affected.
        #[arg(
            long,
            conflicts_with_all = ["all", "before", "older_than", "family", "project"]
        )]
        scrub_secrets: bool,
        /// With --scrub-secrets: report what would change and write nothing
        #[arg(
            long,
            requires = "scrub_secrets",
            conflicts_with_all = ["all", "before", "older_than", "family", "project"]
        )]
        dry_run: bool,
        /// Delete interceptions recorded before DATE (format: YYYY-MM-DD)
        #[arg(long, value_name = "DATE")]
        before: Option<String>,
        /// Delete interceptions older than DURATION (e.g. 30d, 2w, 1m)
        #[arg(long, value_name = "DURATION")]
        older_than: Option<String>,
        /// Delete only interceptions of a specific command family (e.g. git, cargo, python)
        #[arg(long, value_name = "FAMILY")]
        family: Option<String>,
        /// Delete only interceptions for a specific project (git root path, or "[undefined]" for entries without a git root)
        #[arg(long, value_name = "PATH")]
        project: Option<String>,
        /// Skip the confirmation prompt (required with --scrub-secrets when
        /// standard input is not a terminal)
        #[arg(long, short = 'y')]
        yes: bool,
    },
    /// Check for and install the latest ecotokens version
    Update {
        /// Only check for updates, do not install
        #[arg(long)]
        check: bool,
    },
    /// Start the MCP server (stdio transport — for Claude Code mcpServers registration)
    McpServer {
        #[arg(long)]
        index_dir: Option<PathBuf>,
    },
    /// Generate shell completion script (bash, zsh, fish, powershell, elvish)
    Completions {
        /// Target shell
        shell: Shell,
    },
    /// Rewrite, retone, simplify, or translate prose using the local model
    #[cfg(feature = "rewrite")]
    Rewrite {
        /// Rewrite mode
        //
        // Not restricted by clap: a mismatch would exit 2, overriding the
        // contract's exit code 1 for "unknown mode" (contracts/cli-rewrite.md).
        // `LenientPossibleValues` only advertises the values to the completion
        // generators; validation still happens in `Mode::parse`.
        #[arg(long, default_value = "paraphrase", value_parser = LenientPossibleValues(&["paraphrase", "tone", "reading-level", "translate"]))]
        mode: String,
        /// Target for tone/reading-level/translate (forbidden for paraphrase)
        #[arg(long = "to")]
        to: Option<String>,
        /// Read input from a file instead of stdin
        #[arg(long)]
        file: Option<PathBuf>,
        /// Override the configured model
        #[arg(long)]
        model: Option<String>,
        /// Whole-operation timeout in milliseconds
        #[arg(long, default_value = "30000")]
        timeout_ms: u64,
        /// Force diff saving on for this run
        #[arg(long)]
        save_diff: bool,
        /// Force diff saving off for this run (wins over config and --save-diff)
        #[arg(long)]
        no_save_diff: bool,
        /// Output as JSON
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum GainAction {
    /// Set the model price used for cost estimates (USD per million tokens)
    Price {
        #[arg(long)]
        input: Option<f64>,
        #[arg(long)]
        output: Option<f64>,
    },
}

#[derive(Subcommand)]
enum RouterAction {
    /// Turn the router on: hook + helper agents in ~/.claude
    On {
        /// Max time Jev may add to each message, in ms (saved as router_timeout_ms)
        #[arg(long)]
        timeout_ms: Option<u64>,
    },
    /// Turn the router off and remove the hook and helper agents
    Off,
    /// Show messages per size, decisions and what Jev has cost
    Status {
        /// Output as JSON
        #[arg(long)]
        json: bool,
    },
    /// Size sample messages with Jev (live, not recorded, works while off)
    Try {
        /// Messages to size
        #[arg(required = true)]
        messages: Vec<String>,
        /// Output as JSON
        #[arg(long)]
        json: bool,
        /// Override router_timeout_ms for this run
        #[arg(long)]
        timeout_ms: Option<u64>,
    },
    /// Set the Jev price, or with --tier a helper tier's price, used for cost estimates (USD per million tokens)
    Price {
        #[arg(long)]
        input: Option<f64>,
        #[arg(long)]
        output: Option<f64>,
        /// Set or show the helper price of this router tier instead of the Jev price
        /// (unset parts fall back to the global `gain price`)
        #[arg(long, value_parser = ["tiny", "everyday", "large", "hardest"])]
        tier: Option<String>,
        /// With --tier: unset that tier's price, so the global price applies again
        #[arg(long, requires = "tier", conflicts_with_all = ["input", "output"])]
        clear: bool,
    },
    /// Record how a delegated job went, or list the jobs that await a judgment
    Outcome {
        /// Job id (from `--pending`)
        id: Option<i64>,
        /// List the delegated jobs that have no judgment yet
        #[arg(long)]
        pending: bool,
        /// Did the job succeed on the first attempt, verified?
        #[arg(long, value_parser = ["yes", "no"])]
        success: Option<String>,
        /// How much you had to correct the result
        #[arg(long, value_parser = ["none", "minor", "major"])]
        correction: Option<String>,
        /// Number of regressions the job introduced
        #[arg(long)]
        regressions: Option<i64>,
        /// Output as JSON
        #[arg(long)]
        json: bool,
    },
    /// Write the dossier of a helper that stops (JSON on stdin: goal, constraints,
    /// commands, errors, discarded)
    Dossier {
        /// Print {"path", "chars"} instead of the Markdown
        #[arg(long)]
        json: bool,
    },
    /// Delete the recorded routing decisions and their outcomes (keeps the Jev
    /// call log, settings, locations and rules)
    Reset {
        /// Skip the confirmation prompt (required when stdin is not a terminal)
        #[arg(long, short = 'y')]
        yes: bool,
        /// Copy router.db to router.db.bak-<timestamp> before deleting
        #[arg(long)]
        backup: bool,
        /// Output as JSON
        #[arg(long)]
        json: bool,
    },
    /// List the routing rules in evaluation order (user rules first)
    Rules {
        /// Output as JSON
        #[arg(long)]
        json: bool,
    },
    /// Private locations: messages from these folders are never sent to Jev
    Private {
        #[command(subcommand)]
        action: PrivateAction,
    },
    /// Strict-mode allow list: with strict mode on, only these folders are routed
    Allow {
        #[command(subcommand)]
        action: AllowAction,
    },
    /// Strict mode: route only the allowed locations
    Strict {
        #[command(subcommand)]
        action: StrictAction,
    },
}

#[derive(Subcommand)]
enum PrivateAction {
    /// Add a folder or glob pattern (default: the current folder)
    Add {
        path: Option<String>,
        /// Output as JSON
        #[arg(long)]
        json: bool,
    },
    /// Remove a folder or pattern (default: the current folder)
    Remove {
        path: Option<String>,
        /// Output as JSON
        #[arg(long)]
        json: bool,
    },
    /// List the private locations
    List {
        /// Output as JSON
        #[arg(long)]
        json: bool,
    },
    /// Say whether a folder is private, and why (default: the current folder)
    Check {
        path: Option<String>,
        /// Output as JSON
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum AllowAction {
    /// Add a folder or glob pattern (default: the current folder)
    Add {
        path: Option<String>,
        /// Output as JSON
        #[arg(long)]
        json: bool,
    },
    /// Remove a folder or pattern (default: the current folder)
    Remove {
        path: Option<String>,
        /// Output as JSON
        #[arg(long)]
        json: bool,
    },
    /// List the allowed locations
    List {
        /// Output as JSON
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum StrictAction {
    /// Route only the allowed locations
    On {
        /// Output as JSON
        #[arg(long)]
        json: bool,
    },
    /// Route every location that is not private
    Off {
        /// Output as JSON
        #[arg(long)]
        json: bool,
    },
    /// Show whether strict mode is on
    Status {
        /// Output as JSON
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum HandoffAction {
    /// Install the SessionStart hook and the /handoff skills in ~/.claude
    On {
        /// Age in hours after which an injected handoff is flagged as stale (saved as handoff_stale_hours)
        #[arg(long)]
        stale_hours: Option<u64>,
        /// Size limit of a handoff in characters, at most 9000 (saved as handoff_max_chars)
        #[arg(long)]
        max_chars: Option<usize>,
    },
    /// Remove the hook and the skills (saved handoffs are kept)
    Off,
    /// Show the setup, the thresholds and what has been injected
    Status {
        /// Output as JSON
        #[arg(long)]
        json: bool,
    },
    /// Step 1: write the handoff of a session from its transcript (no model call)
    Write {
        /// Session id (${CLAUDE_SESSION_ID} in the skill)
        #[arg(long)]
        session: String,
        /// Working directory the handoff belongs to (default: current directory)
        #[arg(long)]
        cwd: Option<PathBuf>,
        /// Output as JSON
        #[arg(long)]
        json: bool,
    },
    /// Step 2: fill the model-written fields of a handoff
    Set {
        #[arg(long)]
        session: String,
        #[arg(long)]
        objective: Option<String>,
        #[arg(long)]
        problem: Option<String>,
        /// Planned next steps
        #[arg(long = "next")]
        next_steps: Option<String>,
        /// An abandoned hypothesis (repeatable)
        #[arg(long)]
        abandoned: Vec<String>,
        /// Read a JSON object {objective, problem, next_steps, abandoned} from stdin
        #[arg(long)]
        stdin: bool,
        /// Output as JSON
        #[arg(long)]
        json: bool,
    },
    /// List the saved handoffs of this directory
    List {
        /// Every directory, not only this one
        #[arg(long)]
        all: bool,
        /// Output as JSON
        #[arg(long)]
        json: bool,
    },
    /// Print a saved handoff (used by /handoff-load) and mark it consumed
    Load {
        /// Session id; without it, the newest pending handoff of this directory
        id: Option<String>,
        /// Output as JSON
        #[arg(long)]
        json: bool,
    },
    /// Delete handoffs past handoff_retention_days or handoff_consumed_retention_hours
    Clean {
        /// Also delete every consumed handoff, whatever its age
        #[arg(long)]
        consumed: bool,
        /// Show what would be removed without removing it
        #[arg(long)]
        dry_run: bool,
        /// Output as JSON
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum TraceAction {
    /// Find callers of a symbol
    Callers {
        symbol: String,
        #[arg(long)]
        index_dir: Option<PathBuf>,
        /// Output as JSON
        #[arg(long)]
        json: bool,
    },
    /// Find callees of a symbol
    Callees {
        symbol: String,
        #[arg(long, default_value = "1")]
        depth: u32,
        #[arg(long)]
        index_dir: Option<PathBuf>,
        /// Output as JSON
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum AutoWatchAction {
    /// Start watch automatically on each Claude Code session
    Enable,
    /// Disable automatic watch
    Disable,
}

#[derive(Subcommand)]
enum AbbreviationsAction {
    /// Turn on word abbreviation replacement in filtered outputs
    Enable,
    /// Turn off word abbreviation replacement
    Disable,
    /// List the active abbreviation dictionary (defaults merged with custom)
    List,
}

/// RAII guard that restores terminal state when dropped, even on panic.
struct TerminalGuard;

impl TerminalGuard {
    fn stdout() -> Self {
        Self
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = std::io::stdout().execute(LeaveAlternateScreen);
        let _ = disable_raw_mode();
    }
}

fn is_quit_key(key: &ratatui::crossterm::event::KeyEvent) -> bool {
    matches!(
        key.code,
        KeyCode::Char('q') | KeyCode::Char('Q') | KeyCode::Esc
    ) || (key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL))
}

fn default_settings_path() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".claude")
        .join("settings.json")
}

fn default_claude_json_path() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".claude.json")
}

fn cmd_filter(
    args: Vec<String>,
    debug: bool,
    cwd: Option<PathBuf>,
    agent: String,
    subagent: metrics::store::AgentContext,
) {
    if args.is_empty() {
        eprintln!("ecotokens filter: no command given");
        std::process::exit(1);
    }
    let settings = config::Settings::load();
    let logger = debuglog::DebugLogger::new(settings.debuglog);
    let uid = debuglog::gen_uid();

    let command = args.join(" ");
    logger.log(
        &uid,
        "filter",
        "input",
        &serde_json::json!({"cmd": command, "cwd": cwd.as_ref().map(|p| p.display().to_string())}),
    );

    let start = std::time::Instant::now();

    // stderr is forwarded live and unfiltered, but it reaches the model as
    // stdout does: the runner masks it so a secret printed there is not
    // leaked. stdout is captured whole for the filter pipeline (issue #89).
    let mut child_cmd = std::process::Command::new(&args[0]);
    child_cmd.args(&args[1..]);
    let heartbeat = std::time::Duration::from_secs(settings.stream_heartbeat_secs);
    let output =
        filter::stream::run_streaming(child_cmd, Some(heartbeat), filter::stream::stderr_sink());

    let (raw, exit_code) = match output {
        Ok(o) => {
            let stdout = String::from_utf8_lossy(&o.stdout).into_owned();
            let code = o.status.code().unwrap_or(1);
            (stdout, code)
        }
        Err(e) => {
            eprintln!("ecotokens filter: failed to run command: {e}");
            std::process::exit(1);
        }
    };

    let duration_ms = start.elapsed().as_millis().min(u32::MAX as u128) as u32;
    let hook_type = metrics::store::agent_to_hook_type_pre(&agent);
    let (filtered, tokens_before, tokens_after) = filter::run_filter_pipeline_with_context(
        &command,
        &raw,
        duration_ms,
        cwd.as_deref(),
        hook_type,
        &subagent,
    );

    if debug || settings.debug {
        // stderr reaches the model: the command line is user input and may carry a secret.
        let (command, _) = masking::mask(&command);
        eprintln!("[ecotokens debug] command={command} tokens_before={tokens_before} tokens_after={tokens_after}");
    }
    logger.log(
        &uid,
        "filter",
        "output",
        &serde_json::json!({"filtered": filtered, "tokens_before": tokens_before, "tokens_after": tokens_after}),
    );

    print!("{filtered}");
    if exit_code != 0 {
        std::process::exit(exit_code);
    }
}

fn cmd_filter_output(
    command: String,
    exit_code: i32,
    debug: bool,
    cwd: Option<PathBuf>,
    hook_type: String,
) {
    let settings = config::Settings::load();
    let logger = debuglog::DebugLogger::new(settings.debuglog);
    let uid = debuglog::gen_uid();

    let mut raw = String::new();
    if let Err(e) = std::io::stdin().read_to_string(&mut raw) {
        eprintln!("ecotokens filter-output: failed to read stdin: {e}");
        std::process::exit(1);
    }

    logger.log(
        &uid,
        "filter-output",
        "input",
        &serde_json::json!({"cmd": command, "exit_code": exit_code, "cwd": cwd.as_ref().map(|p| p.display().to_string()), "hook_type": hook_type}),
    );

    let resolved_hook_type = if hook_type == "transform-tool-result" {
        metrics::store::HookType::HermesTransformToolResult
    } else {
        metrics::store::HookType::HermesTransformTerminalOutput
    };

    let (filtered, tokens_before, tokens_after) = filter::run_filter_pipeline_with_cwd(
        &command,
        &raw,
        0u32,
        cwd.as_deref(),
        resolved_hook_type,
    );

    if debug || settings.debug {
        // stderr reaches the model: the command line is user input and may carry a secret.
        let (command, _) = masking::mask(&command);
        eprintln!("[ecotokens debug] command={command} exit_code={exit_code} tokens_before={tokens_before} tokens_after={tokens_after}");
    }
    logger.log(
        &uid,
        "filter-output",
        "output",
        &serde_json::json!({"filtered": filtered, "tokens_before": tokens_before, "tokens_after": tokens_after}),
    );

    print!("{filtered}");
}

fn format_thousands(n: u64) -> String {
    let s = n.to_string();
    let mut result = String::new();
    for (i, c) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            result.push(' ');
        }
        result.push(c);
    }
    result.chars().rev().collect()
}

const NO_PRICE_HINT: &str =
    "n/a (set with: ecotokens gain price --input <usd/Mtok> --output <usd/Mtok>)";

fn cmd_gain_price(input: Option<f64>, output: Option<f64>) {
    let mut settings = config::Settings::load();
    for (name, value) in [("--input", input), ("--output", output)] {
        if let Err(e) = config::validate_price(name, value) {
            eprintln!("gain price error: {e}");
            std::process::exit(1);
        }
    }
    if input.is_some() {
        settings.price_input_usd_per_mtok = input;
    }
    if output.is_some() {
        settings.price_output_usd_per_mtok = output;
    }
    if let Err(e) = settings.save() {
        eprintln!("gain price error: {e}");
        std::process::exit(1);
    }
    println!(
        "Price: input {} · output {} (USD per million tokens)",
        config::fmt_price(settings.price_input_usd_per_mtok),
        config::fmt_price(settings.price_output_usd_per_mtok)
    );
}

fn print_history_table(report: &metrics::report::HistoryReport) {
    println!("Savings History");
    println!("{}", "─".repeat(65));
    println!(
        "{:<14} {:>6}  {:>14}  {:>9}  {:>12}",
        "Period", "Runs", "Tokens saved", "Savings", "Cost avoided"
    );
    for (label, r) in [
        ("Last 24h", &report.day),
        ("Last 7 days", &report.week),
        ("Last 30 days", &report.month),
    ] {
        let tokens_saved = r.total_tokens_before.saturating_sub(r.total_tokens_after);
        println!(
            "{:<14} {:>6}  {:>14}  {:>8.1}%  {}",
            label,
            r.total_interceptions,
            format_thousands(tokens_saved),
            r.total_savings_pct,
            r.cost_avoided_usd
                .map_or_else(|| "n/a".to_string(), |c| format!("${c:.2}"))
        );
    }
    println!("{}", "─".repeat(65));
}

fn run_gain_tui<B: ratatui::backend::Backend>(
    terminal: &mut Terminal<B>,
    period: &metrics::report::Period,
    path: &std::path::Path,
    project: Option<&str>,
) {
    use metrics::report::{aggregate, filter_by_period, keep_project};
    use metrics::store::read_from;
    let read_items = || {
        let mut items = read_from(path).unwrap_or_default();
        if let Some(key) = project {
            keep_project(&mut items, key);
        }
        items
    };
    let mut items = read_items();
    let mut report = aggregate(&items, period.clone());
    let mut filtered_items = filter_by_period(&items, period);
    let mut gain_mode = tui::gain::GainMode::default();
    let mut sparkline_mode = tui::gain::SparklineMode::default();
    let mut detail_mode = tui::gain::DetailMode::default();
    let mut selected_family: Option<usize> = None;
    let mut selected_project: Option<usize> = None;
    let mut project_filter: Option<String> = None;
    let mut history_scroll: usize = 0;
    let mut log_scroll: usize = 0;
    let mut log_selected: Option<usize> = None;
    let mut gauge_scroll: usize = 0;
    let mut split_raw_after_scroll: usize = 0;
    let mut last_reload = std::time::Instant::now();
    // Precomputed once at load time, updated only on reload.
    let mut sorted_projects: Vec<(String, f32)> = sorted_projects_from(&report);
    loop {
        // Reload data every 10 seconds regardless of incoming key events
        if last_reload.elapsed() >= std::time::Duration::from_secs(10) {
            items = read_items();
            report = aggregate(&items, period.clone());
            filtered_items = filter_by_period(&items, period);
            sorted_projects = sorted_projects_from(&report);
            last_reload = std::time::Instant::now();
        }
        let ts = chrono::Utc::now().format("%H:%M:%S").to_string();
        let family_count = match project_filter.as_deref() {
            Some(proj) => tui::gain::sorted_family_keys_for_project(&filtered_items, proj).len(),
            None => report.by_family.len(),
        };
        let project_count = report.by_project.len();
        let _ = terminal.draw(|f| {
            tui::gain::render_gain(
                f,
                f.area(),
                &report,
                &filtered_items,
                Some(&ts),
                gain_mode,
                sparkline_mode,
                selected_family,
                detail_mode,
                selected_project,
                project_filter.as_deref(),
                &mut history_scroll,
                &mut log_scroll,
                log_selected,
                &mut gauge_scroll,
                &mut split_raw_after_scroll,
            );
        });
        if poll(std::time::Duration::from_millis(500)).unwrap_or(false) {
            if let Ok(Event::Key(key)) = read() {
                if key.kind != KeyEventKind::Press {
                    continue;
                }
                if is_quit_key(&key) {
                    break;
                }
                if key.code == KeyCode::Char('v') {
                    tui::jev::run(terminal, period, project);
                    continue;
                }
                let switch_mode = (key.code == KeyCode::Char('p')
                    && gain_mode == tui::gain::GainMode::Family)
                    || (key.code == KeyCode::Char('f')
                        && gain_mode == tui::gain::GainMode::Project);
                if switch_mode {
                    project_filter = None;
                    gain_mode = gain_mode.toggle();
                    history_scroll = 0;
                    log_scroll = 0;
                    log_selected = None;
                    gauge_scroll = 0;
                }
                if key.code == KeyCode::Char('s') {
                    sparkline_mode = sparkline_mode.next();
                }
                if key.code == KeyCode::Char('d') {
                    detail_mode = detail_mode.toggle();
                    history_scroll = 0;
                    log_scroll = 0;
                    split_raw_after_scroll = 0;
                }
                // Maj+O/Maj+L scrollent le panneau APRÈS en mode SplitRaw.
                if detail_mode == tui::gain::DetailMode::SplitRaw {
                    match key.code {
                        KeyCode::Char('L') => {
                            split_raw_after_scroll = split_raw_after_scroll.saturating_add(1);
                        }
                        KeyCode::Char('O') => {
                            split_raw_after_scroll = split_raw_after_scroll.saturating_sub(1);
                        }
                        _ => {}
                    }
                }
                if gain_mode == tui::gain::GainMode::Family && family_count > 0 {
                    match key.code {
                        KeyCode::Char('j') => {
                            selected_family = Some(match selected_family {
                                None => 0,
                                Some(i) => (i + 1) % family_count,
                            });
                            history_scroll = 0;
                            log_scroll = 0;
                            log_selected = None;
                        }
                        KeyCode::Char('u') => {
                            selected_family = Some(match selected_family {
                                None => family_count - 1,
                                Some(i) => {
                                    if i == 0 {
                                        family_count - 1
                                    } else {
                                        i - 1
                                    }
                                }
                            });
                            history_scroll = 0;
                            log_scroll = 0;
                            log_selected = None;
                        }
                        _ => {}
                    }
                }
                if gain_mode == tui::gain::GainMode::Project && project_count > 0 {
                    match key.code {
                        KeyCode::Char('j') => {
                            selected_project = Some(match selected_project {
                                None => 0,
                                Some(i) => (i + 1) % project_count,
                            });
                            history_scroll = 0;
                            log_scroll = 0;
                            log_selected = None;
                        }
                        KeyCode::Char('u') => {
                            selected_project = Some(match selected_project {
                                None => project_count - 1,
                                Some(i) => {
                                    if i == 0 {
                                        project_count - 1
                                    } else {
                                        i - 1
                                    }
                                }
                            });
                            history_scroll = 0;
                            log_scroll = 0;
                            log_selected = None;
                        }
                        KeyCode::Char('l') => {
                            history_scroll = history_scroll.saturating_add(1);
                        }
                        KeyCode::Char('o') => {
                            history_scroll = history_scroll.saturating_sub(1);
                        }
                        _ => {}
                    }
                }
                // o/l scroll the active detail panel in Family mode.
                if gain_mode == tui::gain::GainMode::Family {
                    match key.code {
                        KeyCode::Char('l') => {
                            history_scroll = history_scroll.saturating_add(1);
                        }
                        KeyCode::Char('o') => {
                            history_scroll = history_scroll.saturating_sub(1);
                        }
                        _ => {}
                    }
                }
                // i/k move the selected line in the History panel.
                match key.code {
                    KeyCode::Char('k') => {
                        let count = tui::gain::log_item_count(
                            &filtered_items,
                            gain_mode,
                            selected_family,
                            selected_project,
                            project_filter.as_deref(),
                            &report,
                            &sorted_projects,
                        );
                        if count > 0 {
                            log_selected = Some(log_selected.map_or(0, |i| (i + 1).min(count - 1)));
                        }
                        history_scroll = 0;
                    }
                    KeyCode::Char('i') => {
                        log_selected = Some(log_selected.map_or(0, |i| i.saturating_sub(1)));
                        history_scroll = 0;
                    }
                    _ => {}
                }
                if gain_mode == tui::gain::GainMode::Project
                    && key.code == KeyCode::Enter
                    && project_count > 0
                {
                    if let Some(idx) = selected_project {
                        if let Some((name, _)) = sorted_projects.get(idx) {
                            project_filter = Some(name.clone());
                            gain_mode = tui::gain::GainMode::Family;
                            selected_family = None;
                            history_scroll = 0;
                            gauge_scroll = 0;
                        }
                    }
                }
            }
        }
    }
}

fn cmd_gain(period: metrics::report::Period, json: bool, history: bool, project: Option<PathBuf>) {
    use metrics::report::{aggregate, aggregate_history};
    use metrics::store::read_from;

    let path = match metrics::store::metrics_path() {
        Some(p) => p,
        None => {
            eprintln!("Cannot locate metrics file");
            std::process::exit(1);
        }
    };
    let key = project.as_deref().map(jev::stats::project_key);
    let mut items = read_from(&path).unwrap_or_default();
    if let Some(key) = &key {
        metrics::report::keep_project(&mut items, key);
    }

    if history {
        let hist = aggregate_history(&items);
        if json {
            println!("{}", serde_json::to_string_pretty(&hist).unwrap());
        } else {
            print_history_table(&hist);
        }
        return;
    }

    let report = aggregate(&items, period.clone());

    if json {
        println!("{}", serde_json::to_string_pretty(&report).unwrap());
    } else if std::io::IsTerminal::is_terminal(&std::io::stdout()) {
        if let Err(e) = enable_raw_mode() {
            eprintln!("failed to enable raw mode: {e}");
        }
        if let Err(e) = std::io::stdout().execute(EnterAlternateScreen) {
            eprintln!("failed to enter alternate screen: {e}");
        }
        let _guard = TerminalGuard::stdout();
        let backend = CrosstermBackend::new(std::io::stdout());
        if let Ok(mut terminal) = Terminal::new(backend) {
            run_gain_tui(&mut terminal, &period, &path, key.as_deref());
        }
    } else {
        println!("=== ecotokens gain ({period}) ===");
        println!("Total commands : {}", report.total_interceptions);
        println!("Tokens before  : {}", report.total_tokens_before);
        println!("Tokens after   : {}", report.total_tokens_after);
        println!("Savings        : {:.1}%", report.total_savings_pct);
        match report.cost_avoided_usd {
            Some(cost) if cost > 0.0 => println!("Cost avoided   : ${cost:.4} USD"),
            Some(_) => {}
            None => println!("Cost avoided   : {NO_PRICE_HINT}"),
        }
        if report.rewrite_overhead_tokens > 0 {
            println!(
                "Rewrite overhead: {} tokens (automatic pipeline transformation)",
                format_thousands(report.rewrite_overhead_tokens)
            );
        }
        if !report.by_agent.is_empty() {
            println!("By agent       :");
            let mut agents: Vec<_> = report.by_agent.iter().collect();
            agents.sort_by_key(|(k, _)| k.as_str());
            for (agent, stats) in agents {
                println!(
                    "  {:<12} {:>6} runs  {:.1}% savings",
                    agent, stats.count, stats.savings_pct
                );
            }
        }
        for line in metrics::report::subagent_lines(&report) {
            println!("{line}");
        }
    }
}

fn cmd_jev(period: metrics::report::Period, json: bool, project: Option<PathBuf>) {
    let settings = config::Settings::load();
    let key = project.as_deref().map(jev::stats::project_key);
    let summary = tui::jev::load_summary(&settings, &period, key.as_deref());
    if json {
        println!("{}", serde_json::to_string_pretty(&summary).unwrap());
    } else if std::io::IsTerminal::is_terminal(&std::io::stdout()) {
        if let Err(e) = enable_raw_mode() {
            eprintln!("failed to enable raw mode: {e}");
        }
        if let Err(e) = std::io::stdout().execute(EnterAlternateScreen) {
            eprintln!("failed to enter alternate screen: {e}");
        }
        let _guard = TerminalGuard::stdout();
        let backend = CrosstermBackend::new(std::io::stdout());
        if let Ok(mut terminal) = Terminal::new(backend) {
            if tui::jev::run(&mut terminal, &period, key.as_deref()) {
                if let Some(path) = metrics::store::metrics_path() {
                    run_gain_tui(&mut terminal, &period, &path, key.as_deref());
                }
            }
        }
    } else {
        println!("=== ecotokens jev ({period}) ===");
        println!("Calls          : {}", summary.calls);
        println!("Success        : {}", summary.ok);
        println!("Fell back      : {}", summary.fallbacks);
        println!(
            "Latency        : avg {} ms, p95 {} ms",
            summary.avg_latency_ms, summary.p95_latency_ms
        );
        println!(
            "Tokens         : {} in, {} out",
            summary.input_tokens, summary.output_tokens
        );
        if let Some(c) = summary.cost_usd {
            println!("Cost           : ${c:.4} USD");
        }
        for (purpose, st) in summary.by_purpose.iter().filter(|(_, st)| st.calls > 0) {
            println!(
                "  {purpose:<13} {} calls, {} ok, avg {} ms",
                st.calls, st.ok, st.avg_latency_ms
            );
        }
        for (kind, n) in &summary.errors {
            println!("  failure {kind}: {n}");
        }
    }
}

/// Compute projects sorted by savings percentage (descending).
fn cmd_game(period: metrics::report::Period) {
    let path = match metrics::store::metrics_path() {
        Some(p) => p,
        None => {
            eprintln!("Cannot locate metrics file");
            std::process::exit(1);
        }
    };
    if !std::io::IsTerminal::is_terminal(&std::io::stdout()) {
        eprintln!("ecotokens game requires an interactive terminal");
        std::process::exit(1);
    }
    if let Err(e) = enable_raw_mode() {
        eprintln!("failed to enable raw mode: {e}");
    }
    if let Err(e) = std::io::stdout().execute(EnterAlternateScreen) {
        eprintln!("failed to enter alternate screen: {e}");
    }
    let _guard = TerminalGuard::stdout();
    let backend = CrosstermBackend::new(std::io::stdout());
    if let Ok(mut terminal) = Terminal::new(backend) {
        tui::game::run(&mut terminal, &path, &period);
    }
}

fn sorted_projects_from(report: &metrics::report::Report) -> Vec<(String, f32)> {
    let mut projects: Vec<(String, f32)> = report
        .by_project
        .iter()
        .map(|(k, v)| {
            let pct = if v.tokens_before == 0 {
                0.0f32
            } else {
                ((1.0 - v.tokens_after as f64 / v.tokens_before as f64) * 100.0) as f32
            };
            (k.clone(), pct)
        })
        .collect();
    projects.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    projects
}

fn cmd_doctor(json: bool) {
    let report = doctor::run();
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&report).expect("doctor report should serialize")
        );
    } else {
        println!("ecotokens doctor");
        for check in &report.checks {
            let status = match check.status {
                doctor::DoctorStatus::Ok => "OK",
                doctor::DoctorStatus::Warning => "WARN",
                doctor::DoctorStatus::Error => "ERROR",
            };
            match &check.path {
                Some(path) => println!("{status:<5} {:<18} {} ({path})", check.name, check.message),
                None => println!("{status:<5} {:<18} {}", check.name, check.message),
            }
        }
    }
    if report.has_errors() {
        std::process::exit(1);
    }
}

fn print_install_section(first: &mut bool, title: &str) {
    if !*first {
        println!();
    }
    *first = false;
    println!("{title}");
}

fn print_install_item(status: &str, action: &str, path: &Path) {
    println!("  {status:<7} {action:<22} {}", path.display());
}

fn print_install_note(message: &str) {
    println!("  note    {message}");
}

/// How long the optional Hermes CLI call may take before we give up.
const HERMES_CLI_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

/// Run `hermes <args>` without ever blocking the install for long.
///
/// Registering the plugin through the CLI is a convenience (callers fail open),
/// and `hermes` may start a slow first-run bootstrap, e.g. when `HERMES_HOME`
/// points at a fresh directory. On timeout the child is killed and a
/// `TimedOut` error is returned, which callers treat like a missing CLI.
fn run_hermes_cli(args: &[&str]) -> std::io::Result<std::process::Output> {
    use std::process::Stdio;
    let mut child = std::process::Command::new("hermes")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let deadline = std::time::Instant::now() + HERMES_CLI_TIMEOUT;
    loop {
        if child.try_wait()?.is_some() {
            return child.wait_with_output();
        }
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "hermes did not finish in time",
            ));
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

fn cmd_install(
    target: String,
    ai_summary: bool,
    ai_summary_model: Option<String>,
    enable_plugin: bool,
) {
    cmd_install_targets(
        &[target.as_str()],
        ai_summary,
        ai_summary_model,
        enable_plugin,
    );
}

/// Install for every target in `targets` (each a `--target` value, `all`
/// included). Shared by `install --target` and the setup assistant.
fn cmd_install_targets(
    targets: &[&str],
    ai_summary: bool,
    ai_summary_model: Option<String>,
    enable_plugin: bool,
) {
    let claude_path = default_settings_path();
    let claude_json = default_claude_json_path();
    let gemini_path = install::default_gemini_settings_path();
    let antigravity_hooks_path = install::default_antigravity_hooks_path();
    let antigravity_mcp_path = install::default_antigravity_mcp_path();
    let qwen_path = install::default_qwen_settings_path();
    let hermes_plugin_dir = install::default_hermes_plugin_dir();
    let codex_plugin_dir = install::default_codex_plugin_dir();

    const VALID: [&str; 9] = [
        "claude",
        "antigravity",
        "gemini",
        "qwen",
        "pi",
        "hermes",
        "codex",
        "opencode",
        "all",
    ];
    if let Some(bad) = targets.iter().find(|t| !VALID.contains(t)) {
        eprintln!(
            "unknown target '{bad}'. Valid values: claude, antigravity, gemini, qwen, pi, hermes, codex, opencode, all"
        );
        std::process::exit(1);
    }
    let wants = |name: &str| targets.iter().any(|t| *t == name || *t == "all");
    let install_claude = wants("claude");
    let install_antigravity = wants("antigravity");
    let install_gemini = wants("gemini");
    let install_qwen = wants("qwen");
    let install_pi = wants("pi");
    let install_hermes = wants("hermes");
    let install_codex = wants("codex");
    let install_opencode = wants("opencode");

    let mut first_section = true;

    if install_claude {
        print_install_section(&mut first_section, "Install Claude Code");
        match install::install_hook(&claude_path, &claude_json) {
            Ok(()) => {
                print_install_item("ok", "hook", &claude_path);
            }
            Err(e) => {
                eprintln!("install error (claude): {e}");
                std::process::exit(1);
            }
        }
        match install::install_post_hook(&claude_path) {
            Ok(()) => {
                print_install_item("ok", "post-hook", &claude_path);
            }
            Err(e) => {
                eprintln!("install error (post hook): {e}");
                std::process::exit(1);
            }
        }
        match install::install_mcp_server(&claude_path) {
            Ok(()) => {
                print_install_item("ok", "MCP server", &claude_path);
            }
            Err(e) => {
                eprintln!("install error (mcp server): {e}");
                std::process::exit(1);
            }
        }
        // `uninstall` removes the session hooks too, so a reinstall must restore
        // them when auto-watch is enabled, otherwise SessionStart never fires.
        let settings = config::Settings::load();
        if settings.auto_watch && !install::are_session_hooks_installed(&claude_path) {
            match install::install_session_hooks(&claude_path) {
                Ok(()) => print_install_item("ok", "session hooks", &claude_path),
                Err(e) => {
                    eprintln!("install error (claude session hooks): {e}");
                    std::process::exit(1);
                }
            }
        }
    }

    if install_antigravity {
        print_install_section(&mut first_section, "Install Antigravity");
        match (antigravity_hooks_path, antigravity_mcp_path) {
            (Some(ref hooks_p), Some(ref mcp_p)) => {
                match install::install_antigravity_hook(hooks_p) {
                    Ok(()) => print_install_item("ok", "hook", hooks_p),
                    Err(e) => {
                        eprintln!("install error (antigravity hook): {e}");
                        std::process::exit(1);
                    }
                }
                match install::install_antigravity_mcp(mcp_p) {
                    Ok(()) => print_install_item("ok", "MCP server", mcp_p),
                    Err(e) => {
                        eprintln!("install error (antigravity mcp server): {e}");
                        std::process::exit(1);
                    }
                }
            }
            _ => {
                eprintln!("cannot determine Antigravity config path on this system");
                std::process::exit(1);
            }
        }
    }

    if install_gemini {
        print_install_section(&mut first_section, "Install Gemini CLI");
        match gemini_path {
            Some(ref p) => {
                match install::install_gemini_hook(p) {
                    Ok(()) => print_install_item("ok", "hook", p),
                    Err(e) => {
                        eprintln!("install error (gemini hook): {e}");
                        std::process::exit(1);
                    }
                }
                match install::install_gemini_post_hook(p) {
                    Ok(()) => print_install_item("ok", "post-hook", p),
                    Err(e) => {
                        eprintln!("install error (gemini post-hook): {e}");
                        std::process::exit(1);
                    }
                }
                match install::install_mcp_server(p) {
                    Ok(()) => print_install_item("ok", "MCP server", p),
                    Err(e) => {
                        eprintln!("install error (gemini mcp server): {e}");
                        std::process::exit(1);
                    }
                }
            }
            None => {
                eprintln!("cannot determine Gemini settings path on this system");
                std::process::exit(1);
            }
        }
    }

    if install_qwen {
        print_install_section(&mut first_section, "Install Qwen Code");
        match qwen_path {
            Some(ref p) => {
                match install::install_qwen_hook(p) {
                    Ok(()) => print_install_item("ok", "hook", p),
                    Err(e) => {
                        eprintln!("install error (qwen hook): {e}");
                        std::process::exit(1);
                    }
                }
                match install::install_qwen_post_hook(p) {
                    Ok(()) => print_install_item("ok", "post-hook", p),
                    Err(e) => {
                        eprintln!("install error (qwen post-hook): {e}");
                        std::process::exit(1);
                    }
                }
                match install::install_mcp_server(p) {
                    Ok(()) => print_install_item("ok", "MCP server", p),
                    Err(e) => {
                        eprintln!("install error (qwen mcp server): {e}");
                        std::process::exit(1);
                    }
                }
                let settings = config::Settings::load();
                if settings.auto_watch && !install::are_session_hooks_installed(p) {
                    match install::install_session_hooks(p) {
                        Ok(()) => print_install_item("ok", "session hooks", p),
                        Err(e) => {
                            eprintln!("install error (qwen session hooks): {e}");
                            std::process::exit(1);
                        }
                    }
                }
            }
            None => {
                eprintln!("cannot determine Qwen settings path on this system");
                std::process::exit(1);
            }
        }
    }

    if install_pi {
        print_install_section(&mut first_section, "Install Pi");
        match install::default_pi_extension_path() {
            Some(ref p) => match install::install_pi_extension(p) {
                Ok(()) => {
                    print_install_item("ok", "extension", p);
                    print_install_note("reload in Pi with: /reload");
                }
                Err(e) => {
                    eprintln!("install error (pi): {e}");
                    std::process::exit(1);
                }
            },
            None => {
                eprintln!("cannot determine Pi extension path on this system");
                std::process::exit(1);
            }
        }
    }

    if install_hermes {
        print_install_section(&mut first_section, "Install Hermes Agent");
        match hermes_plugin_dir {
            Some(ref p) => match install::install_hermes_plugin(p) {
                Ok(()) => {
                    print_install_item("ok", "plugin", p);
                    if enable_plugin {
                        // Edit config.yaml directly — no Hermes CLI required.
                        match install::default_hermes_config_path() {
                            Some(ref cfg) => {
                                let already = install::is_hermes_plugin_enabled_in_config(cfg);
                                match install::enable_hermes_plugin_in_config(cfg) {
                                    Ok(()) => {
                                        if already {
                                            print_install_item("skip", "already enabled", cfg);
                                        } else {
                                            print_install_item("ok", "enabled", cfg);
                                            print_install_note("restart Hermes to load the plugin");
                                        }
                                    }
                                    Err(e) => {
                                        eprintln!("  Warning: could not update config.yaml: {e}");
                                        print_install_note(
                                            "enable manually: hermes plugins enable ecotokens",
                                        );
                                    }
                                }
                            }
                            None => {
                                eprintln!("  Warning: cannot determine Hermes config path.");
                                print_install_note(
                                    "enable manually: hermes plugins enable ecotokens",
                                );
                            }
                        }
                    } else {
                        // Try via the Hermes CLI (fail-open).
                        let result = run_hermes_cli(&["plugins", "enable", "ecotokens"]);
                        match result {
                            Ok(out) => {
                                let msg = String::from_utf8_lossy(&out.stdout);
                                if msg.contains("already enabled") {
                                    print_install_note("plugin already enabled in Hermes");
                                } else if out.status.success() {
                                    print_install_note("plugin enabled in Hermes");
                                } else {
                                    print_install_note(
                                        "enable manually: hermes plugins enable ecotokens",
                                    );
                                }
                            }
                            Err(_) => {
                                print_install_note(
                                    "enable manually: hermes plugins enable ecotokens",
                                );
                            }
                        }
                    }
                }
                Err(e) => {
                    eprintln!("install error (hermes): {e}");
                    std::process::exit(1);
                }
            },
            None => {
                eprintln!("cannot determine Hermes plugin path on this system");
                std::process::exit(1);
            }
        }
    }

    if install_codex {
        print_install_section(&mut first_section, "Install Codex");
        match codex_plugin_dir {
            Some(ref p) => match install::install_codex_plugin(p) {
                Ok(()) => {
                    print_install_item("ok", "plugin", p);
                }
                Err(e) => {
                    eprintln!("install error (codex): {e}");
                    std::process::exit(1);
                }
            },
            None => {
                eprintln!("cannot determine Codex plugin path on this system");
                std::process::exit(1);
            }
        }
        match install::default_codex_hooks_path() {
            Some(ref h) => {
                match install::install_codex_hook(h) {
                    Ok(()) => print_install_item("ok", "hook", h),
                    Err(e) => {
                        eprintln!("install error (codex hook): {e}");
                        std::process::exit(1);
                    }
                }
                match install::install_codex_post_hook(h) {
                    Ok(()) => print_install_item("ok", "post-hook", h),
                    Err(e) => {
                        eprintln!("install error (codex post-hook): {e}");
                        std::process::exit(1);
                    }
                }
            }
            None => {
                eprintln!("cannot determine Codex hooks path on this system");
                std::process::exit(1);
            }
        }
        match install::default_codex_config_path() {
            Some(ref c) => match install::install_codex_mcp_server(c) {
                Ok(()) => print_install_item("ok", "MCP server", c),
                Err(e) => {
                    eprintln!("install error (codex mcp server): {e}");
                    std::process::exit(1);
                }
            },
            None => {
                eprintln!("cannot determine Codex config path on this system");
                std::process::exit(1);
            }
        }
    }

    if install_opencode {
        print_install_section(&mut first_section, "Install OpenCode");
        match install::default_opencode_plugin_path() {
            Some(ref p) => match install::install_opencode_plugin(p) {
                Ok(()) => {
                    print_install_item("ok", "plugin", p);
                    print_install_note("restart OpenCode to load the plugin");
                }
                Err(e) => {
                    eprintln!("install error (opencode): {e}");
                    std::process::exit(1);
                }
            },
            None => {
                eprintln!("cannot determine OpenCode plugin path on this system");
                std::process::exit(1);
            }
        }
    }

    post_install_completions(&mut first_section);

    let enable_ai = ai_summary || ai_summary_model.is_some();
    if enable_ai {
        let mut settings = config::Settings::load();
        settings.ai_summary_enabled = true;
        if let Some(model) = ai_summary_model {
            settings.ai_summary_model = Some(model);
        }
        if let Err(e) = settings.save() {
            eprintln!("failed to save config: {e}");
            std::process::exit(1);
        }
        print_install_section(&mut first_section, "Configure ecotokens");
        print_install_note("AI summary configured in ~/.config/ecotokens/config.json");
    }
}

/// What is on this machine for each harness, in `Harness::ALL` order.
fn wizard_harness_states() -> [install_wizard::HarnessState; 8] {
    use install_wizard::{Harness, HarnessState};
    let home = dirs::home_dir();
    let under_home = |rel: &str| home.as_ref().is_some_and(|h| h.join(rel).is_dir());
    let file_under_home = |rel: &str| home.as_ref().is_some_and(|h| h.join(rel).is_file());
    let check = |p: Option<std::path::PathBuf>, f: fn(&Path) -> bool| p.is_some_and(|p| f(&p));
    let claude_settings = default_settings_path();
    Harness::ALL.map(|h| match h {
        Harness::Claude => HarnessState {
            detected: under_home(".claude"),
            installed: install::is_hook_installed(&claude_settings),
        },
        Harness::Gemini => HarnessState {
            detected: file_under_home(".gemini/settings.json"),
            installed: check(
                install::default_gemini_settings_path(),
                install::is_gemini_hook_installed,
            ),
        },
        Harness::Qwen => HarnessState {
            detected: under_home(".qwen"),
            installed: check(
                install::default_qwen_settings_path(),
                install::is_qwen_hook_installed,
            ),
        },
        Harness::Pi => HarnessState {
            detected: under_home(".pi"),
            installed: check(
                install::default_pi_extension_path(),
                install::is_pi_extension_installed,
            ),
        },
        Harness::Hermes => HarnessState {
            detected: install::default_hermes_home().is_some_and(|h| h.is_dir()),
            installed: check(
                install::default_hermes_plugin_dir(),
                install::is_hermes_plugin_installed,
            ),
        },
        Harness::Codex => HarnessState {
            detected: under_home(".codex"),
            installed: check(
                install::default_codex_plugin_dir(),
                install::is_codex_plugin_installed,
            ),
        },
        Harness::OpenCode => HarnessState {
            detected: dirs::config_dir().is_some_and(|d| d.join("opencode").is_dir()),
            installed: check(
                install::default_opencode_plugin_path(),
                install::is_opencode_plugin_installed,
            ),
        },
        Harness::Antigravity => HarnessState {
            detected: under_home(".gemini/antigravity-cli")
                || under_home(".gemini/antigravity")
                || under_home(".gemini/antigravity-ide")
                || under_home(".gemini/config"),
            installed: check(
                install::default_antigravity_hooks_path(),
                install::is_antigravity_hook_installed,
            ),
        },
    })
}

/// Where `TYPESAFE_API_KEY` comes from. The `.env` file is loaded into the
/// environment at startup without overriding it, so a value equal to the
/// file's came from the file; any other value was exported by the shell.
fn wizard_key_source() -> install_wizard::KeySource {
    use install_wizard::KeySource;
    let key = crate::jev::API_KEY_ENV;
    let Some(value) = std::env::var(key).ok().filter(|v| !v.trim().is_empty()) else {
        return KeySource::Missing;
    };
    let from_file =
        config::env_file::env_file_path().and_then(|p| config::env_file::read_value(&p, key));
    if from_file.as_deref() == Some(value.as_str()) {
        KeySource::EnvFile
    } else {
        KeySource::Shell
    }
}

/// Whether a full-screen assistant can run: both ends are a terminal.
fn is_interactive() -> bool {
    std::io::IsTerminal::is_terminal(&std::io::stdin())
        && std::io::IsTerminal::is_terminal(&std::io::stdout())
}

/// `ecotokens setup`: the assistant on the current configuration.
fn cmd_setup() {
    if !is_interactive() {
        eprintln!(
            "setup error: `ecotokens setup` needs an interactive terminal. \
             In scripts, use `ecotokens install --target ...` and `ecotokens config`."
        );
        std::process::exit(1);
    }
    cmd_install_wizard(install_wizard::Mode::Setup);
}

/// `ecotokens install` with no option on a terminal, or `ecotokens setup`:
/// ask, then apply through the regular install, uninstall, `auto-watch`,
/// `router` and `handoff` code paths.
fn cmd_install_wizard(mode: install_wizard::Mode) {
    use config::settings::EmbedProvider;
    use install_wizard::{AiSummary, EmbedChoice, Harness, Mode};

    let setup = mode == Mode::Setup;
    let name = if setup { "setup" } else { "install" };
    let settings = config::Settings::load();
    let harnesses = wizard_harness_states();
    let is_installed = |h: Harness| {
        Harness::ALL
            .iter()
            .zip(harnesses)
            .any(|(x, st)| *x == h && st.installed)
    };
    // `uninstall` drops the router and handoff hooks but keeps their settings:
    // after a plain reinstall only the hook tells whether they really run.
    let claude_settings = default_settings_path();
    let hook_in_place = |check: fn(&Path) -> bool| {
        !setup || !is_installed(Harness::Claude) || check(&claude_settings)
    };
    let ctx = install_wizard::WizardContext {
        mode,
        harnesses,
        auto_watch: settings.auto_watch,
        router_enabled: settings.router_enabled && hook_in_place(install::is_prompt_hook_installed),
        handoff_enabled: settings.handoff_enabled
            && hook_in_place(install::is_handoff_hook_installed),
        hermes_plugin_enabled: setup
            && is_installed(Harness::Hermes)
            && install::default_hermes_config_path()
                .is_some_and(|p| install::is_hermes_plugin_enabled_in_config(&p)),
        jev_key: wizard_key_source(),
        jev_enabled: settings.jev_enabled,
        jev_line_select: settings.jev_line_select_enabled,
        ai_summary_enabled: settings.ai_summary_enabled,
        // On without a model means the default one: show it as current.
        ai_summary_model: settings.ai_summary_model.clone().or_else(|| {
            (setup && settings.ai_summary_enabled)
                .then(|| install_wizard::DEFAULT_AI_SUMMARY_MODEL.to_string())
        }),
        rewrite_auto: settings.rewrite_auto_enabled,
        rewrite_model: settings.rewrite_model.clone(),
        embed: match &settings.embed_provider {
            EmbedProvider::None => install_wizard::EmbedChoice::None,
            EmbedProvider::Ollama { model, .. } => {
                install_wizard::EmbedChoice::Ollama(model.clone())
            }
            EmbedProvider::Candle { model } => install_wizard::EmbedChoice::Candle(model.clone()),
            // Legacy configs are migrated to the default Candle model at load.
            EmbedProvider::Legacy => install_wizard::EmbedChoice::Candle(
                config::settings::DEFAULT_CANDLE_EMBED_MODEL.to_string(),
            ),
        },
        // Probed once before the screen opens; a short timeout keeps the
        // start instant when nothing listens.
        ollama: install_wizard::detect_ollama(
            &config::settings::resolve_ollama_url(settings.ai_summary_url.as_deref()).0,
            std::time::Duration::from_millis(800),
        ),
    };

    // The screen is torn down (guard dropped) before anything is applied, so
    // the install output prints on the normal terminal.
    let exit = {
        if let Err(e) = enable_raw_mode() {
            eprintln!("{name} error: cannot enable raw mode: {e}");
            std::process::exit(1);
        }
        let _guard = TerminalGuard::stdout();
        if let Err(e) = std::io::stdout().execute(EnterAlternateScreen) {
            eprintln!("{name} error: cannot enter the alternate screen: {e}");
            std::process::exit(1);
        }
        // Bracketed paste delivers a pasted API key as one event.
        let _ = std::io::stdout().execute(ratatui::crossterm::event::EnableBracketedPaste);
        let result = Terminal::new(CrosstermBackend::new(std::io::stdout()))
            .and_then(|mut terminal| tui::install::run(&mut terminal, ctx.clone()));
        let _ = std::io::stdout().execute(ratatui::crossterm::event::DisableBracketedPaste);
        result
    };
    let plan = match exit {
        Ok(tui::install::Exit::Apply(plan)) => plan,
        Ok(tui::install::Exit::Cancel) => {
            println!("Cancelled. Nothing was changed.");
            return;
        }
        Err(e) => {
            eprintln!("{name} error: {e}");
            std::process::exit(1);
        }
    };
    let plan = if setup {
        match plan.only_changes(&ctx) {
            Some(diff) => diff,
            None => {
                println!("No change: the configuration was left as is.");
                return;
            }
        }
    } else {
        plan
    };

    // The completion script stays: at least one harness is kept.
    for h in &plan.remove {
        uninstall_target(h.target());
        println!();
    }

    // Auto-watch first: the harness install adds the session hooks only when
    // the setting is already on.
    if let Some(on) = plan.auto_watch {
        let mut s = config::Settings::load();
        if s.auto_watch != on {
            s.auto_watch = on;
            if let Err(e) = s.save() {
                eprintln!("failed to save config: {e}");
                std::process::exit(1);
            }
        }
    }

    let (ai_on, ai_model) = match &plan.ai_summary {
        Some(AiSummary::On(model)) => (true, Some(model.clone())),
        _ => (false, None),
    };
    let targets: Vec<&str> = plan.harnesses.iter().map(|h| h.target()).collect();
    if !targets.is_empty() {
        cmd_install_targets(&targets, ai_on, ai_model, plan.hermes_enable_plugin);
    } else if let Some(model) = ai_model {
        // `setup` with no harness to write to.
        let mut s = config::Settings::load();
        s.ai_summary_enabled = true;
        s.ai_summary_model = Some(model.clone());
        if let Err(e) = s.save() {
            eprintln!("failed to save config: {e}");
            std::process::exit(1);
        }
        println!("AI summary: ON ({model})");
    }

    if plan.ai_summary == Some(AiSummary::Off) {
        let mut s = config::Settings::load();
        s.ai_summary_enabled = false;
        if let Err(e) = s.save() {
            eprintln!("failed to save config: {e}");
            std::process::exit(1);
        }
        println!("\nAI summary turned off.");
    }

    // Jev key first: `router on` below warns when it is missing.
    if let Some(key) = plan.jev_api_key.as_deref() {
        let var = crate::jev::API_KEY_ENV;
        let Some(path) = config::env_file::env_file_path() else {
            eprintln!("{name} error: cannot locate the configuration directory");
            std::process::exit(1);
        };
        // Written to a mode-600 temporary file, then renamed over the target.
        if let Err(e) = config::env_file::set_value(&path, var, key) {
            eprintln!("{name} error: cannot save {var} to {}: {e}", path.display());
            std::process::exit(1);
        }
        println!("\nJev API key saved to {} (mode 600).", path.display());
        if ctx.jev_key == install_wizard::KeySource::Shell {
            println!(
                "  note: your shell also exports {var}; that value keeps winning over the file."
            );
        } else {
            // Single-threaded here; lets the router setup below see the key.
            std::env::set_var(var, key);
        }
    }

    let mut s = config::Settings::load();
    let mut changed: Vec<String> = Vec::new();
    if let Some(on) = plan.jev {
        if s.jev_enabled != on {
            s.jev_enabled = on;
            changed.push(format!("Jev judgments: {}", if on { "ON" } else { "OFF" }));
        }
    }
    if let Some(on) = plan.jev_line_select {
        if s.jev_line_select_enabled != on {
            s.jev_line_select_enabled = on;
            changed.push(format!(
                "Jev line selection: {}",
                if on { "ON" } else { "OFF" }
            ));
        }
    }
    if let Some(on) = plan.rewrite_auto {
        if s.rewrite_auto_enabled != on {
            s.rewrite_auto_enabled = on;
            changed.push(format!(
                "automatic rewrite: {}",
                if on { "ON" } else { "OFF" }
            ));
        }
    }
    if let Some(model) = &plan.rewrite_model {
        s.rewrite_model = model.clone();
        changed.push(match model {
            Some(m) => format!("rewrite model: {m}"),
            None => "rewrite model: same as AI summary".to_string(),
        });
    }
    let mut reindex = false;
    if let Some(embed) = &plan.embed {
        // Keep the Ollama URL already in use, else the AI summary one if it is
        // configured. Empty = resolved at use time, so OLLAMA_HOST is not saved.
        let url = match &s.embed_provider {
            EmbedProvider::Ollama { url, .. } => url.clone(),
            _ => s.ai_summary_url.clone().unwrap_or_default(),
        };
        s.embed_provider = match embed {
            EmbedChoice::None => EmbedProvider::None,
            EmbedChoice::Candle(model) => EmbedProvider::Candle {
                model: model.clone(),
            },
            EmbedChoice::Ollama(model) => EmbedProvider::Ollama {
                url,
                model: model.clone(),
            },
        };
        changed.push(format!("semantic search: {}", embed.describe()));
        reindex = *embed != EmbedChoice::None;
    }
    if !changed.is_empty() {
        if let Err(e) = s.save() {
            eprintln!("failed to save config: {e}");
            std::process::exit(1);
        }
        println!();
        for line in &changed {
            println!("{line}");
        }
        if reindex {
            println!("  run `ecotokens index` in your projects to rebuild their index");
        }
    }

    if let Some(on) = plan.auto_watch {
        println!("\nauto-watch: {}", if on { "ON" } else { "OFF" });
    }

    // Both are only ever set when Claude Code is chosen.
    if plan.router.is_some() || plan.handoff.is_some() {
        let settings_path = default_settings_path();
        // "Yes" always (re)installs, which also repairs a feature kept on;
        // "no" acts only when the feature was on.
        let router_on = match plan.router {
            Some(true) => Some(true),
            Some(false) if ctx.router_enabled => Some(false),
            _ => None,
        };
        if let Some(on) = router_on {
            let Some(agents_dir) = router::agents::default_agents_dir() else {
                eprintln!("error: cannot locate the home directory");
                std::process::exit(1);
            };
            println!();
            let result = if on {
                router::cli::on(&settings_path, &agents_dir, None)
            } else {
                router::cli::off(&settings_path, &agents_dir)
            };
            if let Err(e) = result {
                eprintln!("router error: {e}");
                std::process::exit(1);
            }
        }
        if plan.handoff == Some(true) || (plan.handoff == Some(false) && ctx.handoff_enabled) {
            let Some(skills_dir) = handoff::skills::default_skills_dir() else {
                eprintln!("error: cannot locate the home directory");
                std::process::exit(1);
            };
            let mut s = config::Settings::load();
            let outcome = if plan.handoff == Some(true) {
                handoff::cli::on(&mut s, &settings_path, &skills_dir, None, None)
            } else {
                handoff::cli::off(&mut s, &settings_path, &skills_dir)
            };
            if outcome.code == 0 {
                if let Err(e) = s.save() {
                    eprintln!("error: could not save settings: {e}");
                    std::process::exit(1);
                }
            }
            println!();
            print!("{}", outcome.out);
            eprint!("{}", outcome.err);
            if outcome.code != 0 {
                std::process::exit(outcome.code);
            }
        }
    }
}

fn cmd_uninstall(target: String) {
    uninstall_target(&target);
    post_uninstall_completions(&mut false);
}

/// Remove ecotokens from `target` (a `--target` value, `all` included), leaving
/// the shell completions. Shared by `uninstall` and `setup`.
fn uninstall_target(target: &str) {
    let claude_path = default_settings_path();
    let claude_json = default_claude_json_path();
    let gemini_path = install::default_gemini_settings_path();
    let antigravity_hooks_path = install::default_antigravity_hooks_path();
    let antigravity_mcp_path = install::default_antigravity_mcp_path();
    let qwen_path = install::default_qwen_settings_path();
    let hermes_home = install::default_hermes_home();
    let codex_plugin_dir = install::default_codex_plugin_dir();

    let uninstall_claude = matches!(target, "claude" | "all");
    let uninstall_antigravity = matches!(target, "antigravity" | "all");
    let uninstall_gemini = matches!(target, "gemini" | "all");
    let uninstall_qwen = matches!(target, "qwen" | "all");
    let uninstall_pi = matches!(target, "pi" | "all");
    let uninstall_hermes = matches!(target, "hermes" | "all");
    let uninstall_codex = matches!(target, "codex" | "all");
    let uninstall_opencode = matches!(target, "opencode" | "all");

    if !uninstall_claude
        && !uninstall_antigravity
        && !uninstall_gemini
        && !uninstall_qwen
        && !uninstall_pi
        && !uninstall_hermes
        && !uninstall_codex
        && !uninstall_opencode
    {
        eprintln!(
            "unknown target '{}'. Valid values: claude, antigravity, gemini, qwen, pi, hermes, codex, opencode, all",
            target
        );
        std::process::exit(1);
    }

    let mut first_section = true;

    if uninstall_claude {
        print_install_section(&mut first_section, "Uninstall Claude Code");
        let had_hook = install::is_hook_installed(&claude_path);
        let had_post_hook = install::is_post_hook_installed(&claude_path);
        let had_mcp = install::is_mcp_registered(&claude_path);
        let had_session = install::are_session_hooks_installed(&claude_path);
        let had_router = install::is_prompt_hook_installed(&claude_path);
        let had_handoff = install::is_handoff_hook_installed(&claude_path);
        match install::uninstall_hook(&claude_path, &claude_json) {
            Ok(()) => {
                if had_handoff {
                    print_install_item("removed", "handoff hook", &claude_path);
                }
                if let Some(dir) = handoff::skills::default_skills_dir() {
                    if let Ok(removed) = handoff::skills::remove_skills(&dir) {
                        for path in removed {
                            print_install_item("removed", "handoff skill", &path);
                        }
                    }
                }
                if had_router {
                    print_install_item("removed", "router hook", &claude_path);
                }
                if let Some(dir) = router::agents::default_agents_dir() {
                    if let Ok(removed) = router::agents::remove_agents(&dir) {
                        for path in removed {
                            print_install_item("removed", "router agent", &path);
                        }
                    }
                }
                if had_hook {
                    print_install_item("removed", "hook", &claude_path);
                }
                if had_post_hook {
                    print_install_item("removed", "post-hook", &claude_path);
                }
                if had_mcp {
                    print_install_item("removed", "MCP server", &claude_path);
                }
                if had_session {
                    print_install_item("removed", "session hooks", &claude_path);
                }
                if !had_hook && !had_post_hook && !had_mcp && !had_session && !had_router {
                    print_install_note("nothing to uninstall");
                }
            }
            Err(e) => {
                eprintln!("uninstall error (claude): {e}");
                std::process::exit(1);
            }
        }
    }

    if uninstall_antigravity {
        print_install_section(&mut first_section, "Uninstall Antigravity");
        match (antigravity_hooks_path, antigravity_mcp_path) {
            (Some(ref hooks_p), Some(ref mcp_p)) => {
                let had_hook = install::is_antigravity_hook_installed(hooks_p);
                let had_mcp = install::is_antigravity_mcp_registered(mcp_p);
                match install::uninstall_antigravity(hooks_p, mcp_p) {
                    Ok(()) => {
                        if had_hook {
                            print_install_item("removed", "hook", hooks_p);
                        }
                        if had_mcp {
                            print_install_item("removed", "MCP server", mcp_p);
                        }
                        if !had_hook && !had_mcp {
                            print_install_note("nothing to uninstall");
                        }
                    }
                    Err(e) => {
                        eprintln!("uninstall error (antigravity): {e}");
                        std::process::exit(1);
                    }
                }
            }
            _ => {
                eprintln!("cannot determine Antigravity config path on this system");
                std::process::exit(1);
            }
        }
    }

    if uninstall_gemini {
        print_install_section(&mut first_section, "Uninstall Gemini CLI");
        match gemini_path {
            Some(ref p) => {
                let had_hook = install::is_gemini_hook_installed(p);
                let had_post_hook = install::is_gemini_post_hook_installed(p);
                let had_mcp = install::is_gemini_mcp_registered(p);
                match install::uninstall_gemini(p) {
                    Ok(()) => {
                        if had_hook {
                            print_install_item("removed", "hook", p);
                        }
                        if had_post_hook {
                            print_install_item("removed", "post-hook", p);
                        }
                        if had_mcp {
                            print_install_item("removed", "MCP server", p);
                        }
                        if !had_hook && !had_post_hook && !had_mcp {
                            print_install_note("nothing to uninstall");
                        }
                    }
                    Err(e) => {
                        eprintln!("uninstall error (gemini): {e}");
                        std::process::exit(1);
                    }
                }
            }
            None => {
                eprintln!("cannot determine Gemini settings path on this system");
                std::process::exit(1);
            }
        }
    }

    if uninstall_qwen {
        print_install_section(&mut first_section, "Uninstall Qwen Code");
        match qwen_path {
            Some(ref p) => {
                let had_hook = install::is_qwen_hook_installed(p);
                let had_post_hook = install::is_qwen_post_hook_installed(p);
                let had_mcp = install::is_qwen_mcp_registered(p);
                let had_session = install::are_session_hooks_installed(p);
                match install::uninstall_qwen(p) {
                    Ok(()) => {
                        if had_hook {
                            print_install_item("removed", "hook", p);
                        }
                        if had_post_hook {
                            print_install_item("removed", "post-hook", p);
                        }
                        if had_mcp {
                            print_install_item("removed", "MCP server", p);
                        }
                        if !had_hook && !had_post_hook && !had_mcp && !had_session {
                            print_install_note("nothing to uninstall");
                        }
                    }
                    Err(e) => {
                        eprintln!("uninstall error (qwen): {e}");
                        std::process::exit(1);
                    }
                }
                if had_session {
                    match install::uninstall_session_hooks(p) {
                        Ok(()) => {
                            print_install_item("removed", "session hooks", p);
                        }
                        Err(e) => {
                            eprintln!("uninstall error (qwen session hooks): {e}");
                            std::process::exit(1);
                        }
                    }
                }
            }
            None => {
                eprintln!("cannot determine Qwen settings path on this system");
                std::process::exit(1);
            }
        }
    }

    if uninstall_pi {
        print_install_section(&mut first_section, "Uninstall Pi");
        match install::default_pi_extension_path() {
            Some(ref p) => {
                let had = install::is_pi_extension_installed(p);
                match install::uninstall_pi(p) {
                    Ok(()) => {
                        if had {
                            print_install_item("removed", "extension", p);
                        } else {
                            print_install_note("nothing to uninstall");
                        }
                    }
                    Err(e) => {
                        eprintln!("uninstall error (pi): {e}");
                        std::process::exit(1);
                    }
                }
            }
            None => {
                eprintln!("cannot determine Pi extension path on this system");
                std::process::exit(1);
            }
        }
    }

    if uninstall_hermes {
        print_install_section(&mut first_section, "Uninstall Hermes Agent");
        match hermes_home {
            // Each Hermes profile (`profiles/<name>/`) carries its own plugins
            // directory and config, so the root home alone is not enough.
            Some(ref home) => match install::uninstall_hermes_all_profiles(home) {
                Ok(report) => {
                    for p in &report.removed_plugins {
                        print_install_item("removed", "plugin", p);
                    }
                    for c in &report.disabled_configs {
                        print_install_item("removed", "enabled entry", c);
                    }
                    if report.removed_plugins.is_empty() && report.disabled_configs.is_empty() {
                        print_install_note("nothing to uninstall");
                    } else {
                        print_install_note("restart the Hermes gateway so it unloads the plugin");
                    }
                }
                Err(e) => {
                    eprintln!("uninstall error (hermes): {e}");
                    std::process::exit(1);
                }
            },
            None => {
                eprintln!("cannot determine Hermes home directory on this system");
                std::process::exit(1);
            }
        }
    }

    if uninstall_codex {
        print_install_section(&mut first_section, "Uninstall Codex");
        let codex_hooks_path = install::default_codex_hooks_path();
        let codex_config_path = install::default_codex_config_path();

        let had_plugin = codex_plugin_dir
            .as_ref()
            .map(|p| install::is_codex_plugin_installed(p))
            .unwrap_or(false);
        let had_hook = codex_hooks_path
            .as_deref()
            .map(install::is_codex_hook_installed)
            .unwrap_or(false);
        let had_post = codex_hooks_path
            .as_deref()
            .map(install::is_codex_post_hook_installed)
            .unwrap_or(false);
        let had_mcp = codex_config_path
            .as_deref()
            .map(install::is_codex_mcp_registered)
            .unwrap_or(false);

        match codex_plugin_dir {
            Some(ref p) => match install::uninstall_codex_plugin(p) {
                Ok(()) => {
                    if had_plugin {
                        print_install_item("removed", "plugin", p);
                    }
                }
                Err(e) => {
                    eprintln!("uninstall error (codex): {e}");
                    std::process::exit(1);
                }
            },
            None => {
                eprintln!("cannot determine Codex plugin path on this system");
                std::process::exit(1);
            }
        }
        match codex_hooks_path {
            Some(ref h) => match install::uninstall_codex_hooks(h) {
                Ok(()) => {
                    if had_hook {
                        print_install_item("removed", "hook", h);
                    }
                    if had_post {
                        print_install_item("removed", "post-hook", h);
                    }
                }
                Err(e) => {
                    eprintln!("uninstall error (codex hooks): {e}");
                    std::process::exit(1);
                }
            },
            None => {
                eprintln!("cannot determine Codex hooks path on this system");
                std::process::exit(1);
            }
        }
        match codex_config_path {
            Some(ref c) => match install::uninstall_codex_mcp_server(c) {
                Ok(()) => {
                    if had_mcp {
                        print_install_item("removed", "MCP server", c);
                    }
                }
                Err(e) => {
                    eprintln!("uninstall error (codex mcp server): {e}");
                    std::process::exit(1);
                }
            },
            None => {
                eprintln!("cannot determine Codex config path on this system");
                std::process::exit(1);
            }
        }
        if !had_plugin && !had_hook && !had_post && !had_mcp {
            print_install_note("nothing to uninstall");
        }
    }

    if uninstall_opencode {
        print_install_section(&mut first_section, "Uninstall OpenCode");
        match install::default_opencode_plugin_path() {
            Some(ref p) => {
                let had = install::is_opencode_plugin_installed(p);
                match install::uninstall_opencode_plugin(p) {
                    Ok(()) => {
                        if had {
                            print_install_item("removed", "plugin", p);
                        } else {
                            print_install_note("nothing to uninstall");
                        }
                    }
                    Err(e) => {
                        eprintln!("uninstall error (opencode): {e}");
                        std::process::exit(1);
                    }
                }
            }
            None => {
                eprintln!("cannot determine OpenCode plugin path on this system");
                std::process::exit(1);
            }
        }
    }
}

fn cmd_handoff(action: HandoffAction) {
    let Some(dir) = handoff::store::default_dir() else {
        eprintln!("error: cannot locate the configuration directory");
        std::process::exit(1);
    };
    let settings_path = default_settings_path();
    let Some(skills_dir) = handoff::skills::default_skills_dir() else {
        eprintln!("error: cannot locate the home directory");
        std::process::exit(1);
    };
    let mut settings = config::Settings::load();
    let now = chrono::Utc::now();
    let cwd_now = std::env::current_dir()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let (outcome, save) = match action {
        HandoffAction::On {
            stale_hours,
            max_chars,
        } => (
            handoff::cli::on(
                &mut settings,
                &settings_path,
                &skills_dir,
                stale_hours,
                max_chars,
            ),
            true,
        ),
        HandoffAction::Off => (
            handoff::cli::off(&mut settings, &settings_path, &skills_dir),
            true,
        ),
        HandoffAction::Status { json } => (
            handoff::cli::status(
                &settings,
                &settings_path,
                &skills_dir,
                &dir,
                &cwd_now,
                handoff::stats::handoff_db_path().as_deref(),
                json,
                now,
            ),
            false,
        ),
        HandoffAction::Write { session, cwd, json } => {
            let cwd = cwd
                .map(|p| p.to_string_lossy().into_owned())
                .or_else(|| Some(cwd_now.clone()));
            (
                handoff::cli::write(&dir, &settings, &session, cwd.as_deref(), json, now),
                false,
            )
        }
        HandoffAction::Set {
            session,
            objective,
            problem,
            next_steps,
            abandoned,
            stdin,
            json,
        } => {
            let stdin_json = if stdin {
                let mut buf = String::new();
                let limit = hook::MAX_STDIN_BYTES as u64;
                match std::io::stdin().take(limit + 1).read_to_string(&mut buf) {
                    Ok(_) if buf.len() as u64 <= limit => Some(buf),
                    _ => {
                        eprintln!("error: stdin is unreadable or larger than {limit} bytes");
                        std::process::exit(1);
                    }
                }
            } else {
                None
            };
            let input = handoff::cli::SetInput {
                objective,
                problem,
                next_steps,
                abandoned,
            };
            (
                handoff::cli::set(
                    &dir,
                    &settings,
                    &session,
                    input,
                    stdin_json.as_deref(),
                    json,
                    now,
                ),
                false,
            )
        }
        HandoffAction::List { all, json } => (
            handoff::cli::list(&dir, &settings, &cwd_now, all, json, now),
            false,
        ),
        HandoffAction::Load { id, json } => (
            handoff::cli::load_or_latest(&dir, &settings, &cwd_now, id.as_deref(), json, now),
            false,
        ),
        HandoffAction::Clean {
            consumed,
            dry_run,
            json,
        } => (
            handoff::cli::clean(&dir, &settings, consumed, dry_run, json, now),
            false,
        ),
    };
    if save && outcome.code == 0 {
        if let Err(e) = settings.save() {
            eprintln!("error: could not save settings: {e}");
            std::process::exit(1);
        }
    }
    print!("{}", outcome.out);
    eprint!("{}", outcome.err);
    std::process::exit(outcome.code);
}

fn cmd_router(action: RouterAction) {
    let settings_path = default_settings_path();
    let Some(agents_dir) = router::agents::default_agents_dir() else {
        eprintln!("error: cannot locate the home directory");
        std::process::exit(1);
    };
    let result = match action {
        RouterAction::On { timeout_ms } => router::cli::on(&settings_path, &agents_dir, timeout_ms),
        RouterAction::Off => router::cli::off(&settings_path, &agents_dir),
        RouterAction::Status { json } => router::cli::status(&settings_path, &agents_dir, json),
        RouterAction::Try {
            messages,
            json,
            timeout_ms,
        } => std::process::exit(router::cli::try_messages(&messages, json, timeout_ms)),
        RouterAction::Price {
            input,
            output,
            tier,
            clear,
        } => match tier {
            Some(tier) => router::cli::tier_price(&tier, input, output, clear),
            None => router::cli::price(input, output),
        },
        RouterAction::Rules { json } => router::cli::rules(json),
        RouterAction::Reset { yes, backup, json } => router::cli::reset(yes, backup, json),
        RouterAction::Dossier { json } => router::cli::dossier(json),
        RouterAction::Outcome {
            id,
            pending,
            success,
            correction,
            regressions,
            json,
        } => router::cli::outcome(id, pending, success, correction, regressions, json),
        RouterAction::Private { action } => {
            use router::cli::ListKind::Private;
            match action {
                PrivateAction::Add { path, json } => {
                    router::cli::location_add(Private, path.as_deref(), json)
                }
                PrivateAction::Remove { path, json } => {
                    router::cli::location_remove(Private, path.as_deref(), json)
                }
                PrivateAction::List { json } => router::cli::location_list(Private, json),
                PrivateAction::Check { path, json } => {
                    router::cli::private_check(path.as_deref(), json)
                }
            }
        }
        RouterAction::Allow { action } => {
            use router::cli::ListKind::Allowed;
            match action {
                AllowAction::Add { path, json } => {
                    router::cli::location_add(Allowed, path.as_deref(), json)
                }
                AllowAction::Remove { path, json } => {
                    router::cli::location_remove(Allowed, path.as_deref(), json)
                }
                AllowAction::List { json } => router::cli::location_list(Allowed, json),
            }
        }
        RouterAction::Strict { action } => match action {
            StrictAction::On { json } => router::cli::strict_set(true, json),
            StrictAction::Off { json } => router::cli::strict_set(false, json),
            StrictAction::Status { json } => router::cli::strict_status(json),
        },
    };
    if let Err(e) = result {
        eprintln!("router error: {e}");
        std::process::exit(1);
    }
}

#[allow(clippy::too_many_arguments)]
fn cmd_config(
    json: bool,
    debug: Option<bool>,
    debuglog: Option<bool>,
    jev: Option<bool>,
    jev_line_select: Option<bool>,
    embed_provider: Option<String>,
    embed_model: Option<String>,
    embed_url: Option<String>,
    rewrite_model: Option<String>,
) {
    use config::settings::EmbedProvider;

    let mut settings = config::Settings::load();
    let settings_path = default_settings_path();

    let mut dirty = false;

    if let Some(d) = debug {
        settings.debug = d;
        dirty = true;
    }

    if let Some(d) = debuglog {
        settings.debuglog = d;
        dirty = true;
    }

    if let Some(v) = jev {
        settings.jev_enabled = v;
        dirty = true;
        let has_key =
            matches!(std::env::var(crate::jev::API_KEY_ENV), Ok(k) if !k.trim().is_empty());
        if v && !has_key {
            eprintln!(
                "warning: {} not set; Jev calls will fall back to heuristics",
                crate::jev::API_KEY_ENV
            );
        }
    }

    if let Some(v) = jev_line_select {
        settings.jev_line_select_enabled = v;
        dirty = true;
    }

    if let Some(m) = rewrite_model {
        let m = m.trim();
        settings.rewrite_model = (!m.is_empty()).then(|| m.to_string());
        dirty = true;
    }

    if jev_line_select == Some(true) && !settings.jev_enabled {
        eprintln!("warning: jev_line_select_enabled has no effect while jev_enabled is false");
    }

    // Mutation via --embed-provider
    if let Some(ref provider_name) = embed_provider {
        settings.embed_provider = match provider_name.as_str() {
            "candle" => EmbedProvider::Candle {
                model: embed_model
                    .clone()
                    .unwrap_or_else(|| config::settings::DEFAULT_CANDLE_EMBED_MODEL.to_string()),
            },
            "none" => EmbedProvider::None,
            "ollama" => match embed_model.as_deref().filter(|m| !m.trim().is_empty()) {
                Some(model) => EmbedProvider::Ollama {
                    // Empty = not configured; resolved at use time, not saved.
                    url: embed_url.clone().unwrap_or_default(),
                    model: model.to_string(),
                },
                None => {
                    eprintln!(
                        "warning: no --embed-model given for ollama; falling back to candle ({})",
                        config::settings::DEFAULT_CANDLE_EMBED_MODEL
                    );
                    EmbedProvider::default()
                }
            },
            other => {
                eprintln!(
                    "unknown provider: '{}'. Valid values: candle, ollama, none",
                    other
                );
                std::process::exit(1);
            }
        };
        dirty = true;
    } else if let Some(ref m) = embed_model {
        // Changer uniquement le modèle sans toucher au provider
        match &mut settings.embed_provider {
            EmbedProvider::Candle { model } => *model = m.clone(),
            EmbedProvider::Ollama { model, .. } => *model = m.clone(),
            EmbedProvider::None | EmbedProvider::Legacy => {
                eprintln!(
                    "no embed provider configured; set one first with --embed-provider candle or ollama"
                );
                std::process::exit(1);
            }
        }
        dirty = true;
    }

    if dirty {
        match settings.save() {
            Ok(()) => eprintln!("settings updated"),
            Err(e) => {
                eprintln!("save error: {e}");
                std::process::exit(1);
            }
        }
    }

    let shown_url = |configured: Option<&str>| {
        let (url, source) = config::settings::resolve_ollama_url(configured);
        (config::settings::redact_url_credentials(&url), source)
    };
    let provider_str = match &settings.embed_provider {
        EmbedProvider::None => "none".to_string(),
        EmbedProvider::Legacy => "legacy (will migrate to candle on next save)".to_string(),
        EmbedProvider::Candle { model } => format!("candle model={model}"),
        EmbedProvider::Ollama { url, model } => {
            let (url, source) = shown_url(Some(url));
            format!("ollama url={url} ({source}) model={model}")
        }
    };

    let hook_installed = install::is_hook_installed(&settings_path);

    if json {
        let mut v = serde_json::to_value(&settings).unwrap();
        v["hook_installed"] = serde_json::Value::Bool(hook_installed);
        println!("{}", serde_json::to_string_pretty(&v).unwrap());
    } else {
        println!("hook_installed        : {}", hook_installed);
        println!("debug                 : {}", settings.debug);
        println!("debuglog              : {}", settings.debuglog);
        println!(
            "price_input_usd_per_mtok  : {}",
            config::fmt_price(settings.price_input_usd_per_mtok)
        );
        println!(
            "price_output_usd_per_mtok : {}",
            config::fmt_price(settings.price_output_usd_per_mtok)
        );
        println!("exclusions            : {:?}", settings.exclusions);
        println!("embed_provider        : {}", provider_str);
        println!("ai_summary_enabled    : {}", settings.ai_summary_enabled);
        println!(
            "ai_summary_model      : {}",
            settings
                .ai_summary_model
                .as_deref()
                .unwrap_or("llama3.2:latest (default)")
        );
        let (ai_url, ai_url_source) = shown_url(settings.ai_summary_url.as_deref());
        println!("ai_summary_url        : {ai_url} ({ai_url_source})");
        let (rewrite_url, rewrite_url_source) = shown_url(settings.rewrite_url.as_deref());
        println!("rewrite_url           : {rewrite_url} ({rewrite_url_source})");
        println!(
            "rewrite_model         : {}",
            settings
                .rewrite_model
                .as_deref()
                .unwrap_or("ai_summary_model, then llama3.2:latest (default)")
        );
        println!("abbreviations_enabled : {}", settings.abbreviations_enabled);
        println!("jev_enabled           : {}", settings.jev_enabled);
        println!(
            "jev_line_select       : {}",
            settings.jev_line_select_enabled
        );

        let watch_store = config::SessionStore::load();
        let active_sessions: u32 = watch_store.0.values().map(|e| e.sessions).sum();
        let active_watchers: usize = watch_store
            .0
            .values()
            .filter(|e| {
                e.watcher_pid
                    .map(config::session_store::is_pid_running)
                    .unwrap_or(false)
            })
            .count();
        let auto_watch_status = if settings.auto_watch {
            if active_watchers > 0 {
                format!(
                    "enabled ({} watcher(s) running, {} session(s))",
                    active_watchers, active_sessions
                )
            } else {
                "enabled (no watcher running)".to_string()
            }
        } else {
            "disabled".to_string()
        };
        println!("auto_watch            : {}", auto_watch_status);
    }
}

fn cmd_index(path: Option<PathBuf>, index_dir: Option<PathBuf>, reset: bool) {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let target = path.unwrap_or(cwd);
    let idx_dir = index_dir.unwrap_or_else(default_index_dir);

    // T055 — trigger model download if needed before starting progress bar
    let settings = config::Settings::load();
    if let config::settings::EmbedProvider::Candle { ref model } = settings.embed_provider {
        let _ = embed::candle::acquire_model_files(model);
    }

    let is_stderr_tty = std::io::IsTerminal::is_terminal(&std::io::stderr());
    let is_stdin_tty = std::io::IsTerminal::is_terminal(&std::io::stdin());
    let is_dumb = std::env::var("TERM").map(|v| v == "dumb").unwrap_or(false);
    let is_automated = std::env::var("CI").is_ok() || std::env::var("ECOTOKENS_BATCH").is_ok();

    if is_stderr_tty && is_stdin_tty && !is_dumb && !is_automated {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        // First pass: count indexable files (same filter as the indexer uses).
        let total = search::index::count_indexable_files(&target);

        let counter = Arc::new(AtomicUsize::new(0));
        eprintln!("ecotokens: indexing {}…", target.display());

        let opts = search::index::IndexOptions {
            reset,
            path: target,
            index_dir: idx_dir,
            progress: Some(counter.clone()),
            embed_provider: config::Settings::load().embed_provider,
            log_tx: None,
        };

        use indicatif::{ProgressBar, ProgressStyle};

        let pb = ProgressBar::new(total);
        pb.set_style(
            ProgressStyle::with_template(
                "{spinner:.blue} [{bar:40.green/white}] {pos}/{len} ({percent}%) · {per_sec} · eta {eta}",
            )
            .unwrap()
            .tick_strings(&["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏", "✓"])
            .progress_chars("██░"),
        );
        pb.enable_steady_tick(std::time::Duration::from_millis(80));

        let handle = std::thread::spawn(move || search::index::index_directory(opts));

        loop {
            let done = counter.load(Ordering::Relaxed) as u64;
            pb.set_position(done);
            if handle.is_finished() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        pb.set_position(total);
        pb.finish_and_clear();

        let result = handle.join().expect("indexing thread panicked");

        match result {
            Ok(stats) => {
                // T064 — log token efficiency ratio after UI is clear
                if stats.chunk_count > 0 {
                    let avg_chunk_tokens = 150u32;
                    let filtered = stats.chunk_count.saturating_sub(5);
                    let tokens_saved_est = filtered * avg_chunk_tokens;
                    println!(
                        "ecotokens: efficiency — {} chunks indexed, ~{} tokens saved per query (top-5 filter)",
                        stats.chunk_count, tokens_saved_est
                    );
                }

                let sem = if let Some(ref m) = stats.embed_model {
                    format!(
                        "\n  Semantic: {} embeddings (model: {})",
                        stats.vector_count, m
                    )
                } else {
                    "\n  Semantic: unavailable (BM25 only)".to_string()
                };
                if stats.file_count == 0 {
                    println!(
                        "Index up to date — {} files already indexed{sem}",
                        stats.total_file_count
                    )
                } else {
                    println!(
                        "Indexed {} files — {} chunks ({} symbolic){sem}",
                        stats.file_count, stats.chunk_count, stats.symbolic_chunk_count
                    )
                }
            }
            Err(e) => {
                eprintln!("index error: {e}");
                std::process::exit(1);
            }
        }
    } else {
        eprintln!("Indexing {}…", target.display());
        let opts = search::index::IndexOptions {
            reset,
            path: target,
            index_dir: idx_dir,
            progress: None,
            embed_provider: config::Settings::load().embed_provider,
            log_tx: None,
        };
        match search::index::index_directory(opts) {
            Ok(stats) => {
                let sem = if let Some(ref m) = stats.embed_model {
                    format!(
                        "\n  Semantic: {} embeddings (model: {})",
                        stats.vector_count, m
                    )
                } else {
                    "\n  Semantic: unavailable (BM25 only)".to_string()
                };
                if stats.file_count == 0 {
                    println!(
                        "Index up to date — {} files already indexed{sem}",
                        stats.total_file_count
                    )
                } else {
                    println!(
                        "Indexed {} files — {} chunks ({} symbolic){sem}",
                        stats.file_count, stats.chunk_count, stats.symbolic_chunk_count
                    )
                }
            }
            Err(e) => {
                eprintln!("index error: {e}");
                std::process::exit(1);
            }
        }
    }
}

fn cmd_outline(path: PathBuf, kinds: Option<Vec<String>>, depth: Option<u32>, json: bool) {
    let logger = debuglog::DebugLogger::new(config::Settings::load().debuglog);
    let uid = debuglog::gen_uid();
    logger.log(
        &uid,
        "outline",
        "input",
        &serde_json::json!({"path": path.display().to_string(), "kinds": kinds, "depth": depth}),
    );

    let opts = search::outline::OutlineOptions {
        path,
        depth,
        kinds,
        base: None,
    };
    match search::outline::outline_path(opts) {
        Ok(symbols) => {
            let slim: Vec<_> = symbols
                .iter()
                .map(|s| {
                    serde_json::json!({
                        "id": s.id,
                        "name": s.name,
                        "kind": s.kind,
                        "file_path": s.file_path,
                        "line_start": s.line_start,
                    })
                })
                .collect();
            logger.log(
                &uid,
                "outline",
                "output",
                &serde_json::Value::Array(slim.clone()),
            );

            if json {
                println!("{}", serde_json::to_string_pretty(&slim).unwrap());
            } else if std::io::IsTerminal::is_terminal(&std::io::stdout()) {
                if let Err(e) = enable_raw_mode() {
                    eprintln!("failed to enable raw mode: {e}");
                }
                if let Err(e) = std::io::stdout().execute(EnterAlternateScreen) {
                    eprintln!("failed to enter alternate screen: {e}");
                }
                let _guard = TerminalGuard::stdout();
                let backend = CrosstermBackend::new(std::io::stdout());
                if let Ok(mut terminal) = Terminal::new(backend) {
                    let _ = terminal.clear();
                    let mut selected = 0usize;
                    let max = symbols.len().saturating_sub(1);
                    loop {
                        let _ = terminal.draw(|f| {
                            tui::outline::render_outline(f, f.area(), &symbols, selected);
                        });
                        if let Ok(Event::Key(key)) = read() {
                            match key.code {
                                KeyCode::Down | KeyCode::Char('j') => {
                                    selected = (selected + 1).min(max);
                                }
                                KeyCode::Up | KeyCode::Char('k') => {
                                    selected = selected.saturating_sub(1);
                                }
                                _ if is_quit_key(&key) => break,
                                _ => {}
                            }
                        }
                    }
                    let _ = terminal.show_cursor();
                }
            } else {
                for s in &symbols {
                    println!("{}:{} {} {}", s.file_path, s.line_start, s.kind, s.name);
                }
            }
        }
        Err(e) => {
            eprintln!("outline error: {e}");
            std::process::exit(1);
        }
    }
}

fn cmd_symbol(id: String, index_dir: Option<PathBuf>) {
    let logger = debuglog::DebugLogger::new(config::Settings::load().debuglog);
    let uid = debuglog::gen_uid();
    logger.log(&uid, "symbol", "input", &serde_json::json!({"id": id}));

    let idx_dir = index_dir.unwrap_or_else(default_index_dir);
    match search::symbols::lookup_symbol(&id, &idx_dir) {
        Ok(Some(snippet)) => {
            logger.log(
                &uid,
                "symbol",
                "output",
                &serde_json::json!({"source": snippet}),
            );
            println!("{snippet}");
        }
        Ok(None) => {
            logger.log(
                &uid,
                "symbol",
                "output",
                &serde_json::json!({"error": "not found"}),
            );
            eprintln!("Symbol not found: {id}");
            std::process::exit(1);
        }
        Err(e) => {
            eprintln!("lookup error: {e}");
            std::process::exit(1);
        }
    }
}

fn glob_matches(pattern: &str, path: &str) -> bool {
    globset::Glob::new(pattern)
        .ok()
        .map(|g| g.compile_matcher().is_match(path))
        .unwrap_or(false)
}

struct SearchFlags {
    context: usize,
    include: Vec<String>,
    exclude: Vec<String>,
    no_trace: bool,
    json: bool,
}

fn cmd_search(query: String, top_k: usize, index_dir: Option<PathBuf>, flags: SearchFlags) {
    let settings = config::Settings::load();
    let logger = debuglog::DebugLogger::new(settings.debuglog);
    let uid = debuglog::gen_uid();
    logger.log(
        &uid,
        "search",
        "input",
        &serde_json::json!({
            "query": query,
            "top_k": top_k,
            "flags": {
                "context": flags.context,
                "include": flags.include,
                "exclude": flags.exclude,
                "no_trace": flags.no_trace,
                "json": flags.json,
            }
        }),
    );

    let using_global_index = index_dir.is_none();
    let idx_dir = index_dir.unwrap_or_else(default_index_dir);
    let embed_provider = settings.embed_provider;
    let opts = search::query::SearchOptions {
        query: query.clone(),
        top_k,
        index_dir: idx_dir.clone(),
        embed_provider,
    };
    match search::query::search_index(opts) {
        Ok(mut results) => {
            // Restrict to current git project when using the global index
            if using_global_index {
                if let Some(root) = crate::config::git_root() {
                    results.retain(|r| root.join(&r.file_path).exists());
                }
            }

            // #63 — glob filtering
            if !flags.include.is_empty() || !flags.exclude.is_empty() {
                results.retain(|r| {
                    (flags.include.is_empty()
                        || flags.include.iter().any(|p| glob_matches(p, &r.file_path)))
                        && !flags.exclude.iter().any(|p| glob_matches(p, &r.file_path))
                });
            }

            // #62 — deduplication: skip same file+chunk with score within 0.5 of a kept result
            let mut kept: Vec<&search::query::SearchResult> = Vec::new();
            for r in &results {
                let chunk = r.line_start / 50;
                let duplicate = kept.iter().any(|k| {
                    k.file_path == r.file_path
                        && k.line_start / 50 == chunk
                        && (k.score - r.score).abs() < 0.5
                });
                if !duplicate {
                    kept.push(r);
                }
            }

            logger.log(
                &uid,
                "search",
                "output",
                &serde_json::to_value(&kept).unwrap_or(serde_json::Value::Null),
            );

            if flags.json {
                // #64 — augment JSON output with callers if applicable
                #[derive(serde::Serialize)]
                struct SearchOutput<'a> {
                    results: Vec<&'a search::query::SearchResult>,
                    callers: Vec<trace::CallEdge>,
                }
                let callers = if flags.no_trace {
                    vec![]
                } else {
                    trace::callers::find_callers(&query, &idx_dir).unwrap_or_default()
                };
                let out = SearchOutput {
                    results: kept,
                    callers,
                };
                println!("{}", serde_json::to_string_pretty(&out).unwrap());
            } else {
                // #62 — line numbers + context around the matching line
                let terms: Vec<String> =
                    query.split_whitespace().map(|t| t.to_lowercase()).collect();
                for r in &kept {
                    let lines: Vec<&str> = r.snippet.lines().collect();
                    // Find the first line that contains a query term (case-insensitive)
                    let match_offset = lines
                        .iter()
                        .position(|l| {
                            let lower = l.to_lowercase();
                            terms.iter().any(|t| lower.contains(t.as_str()))
                        })
                        .unwrap_or(0);
                    let start = match_offset.saturating_sub(flags.context);
                    let end = (match_offset + flags.context + 1).min(lines.len());
                    let abs_line = r.line_start + 1;
                    let line_range = if let Some(end) = r.line_end {
                        format!("{}-{}", abs_line, end + 1)
                    } else {
                        format!("{}", abs_line + match_offset as u64)
                    };
                    println!(
                        "{}:{} (score: {:.3}, via: {:?})",
                        r.file_path, line_range, r.score, r.retrieval_source
                    );
                    for (i, line) in lines[start..end].iter().enumerate() {
                        println!("  {}:  {}", abs_line + (start + i) as u64, line);
                    }
                    println!();
                }

                // #64 — trace augmentation
                if !flags.no_trace {
                    let callers =
                        trace::callers::find_callers(&query, &idx_dir).unwrap_or_default();
                    if !callers.is_empty() {
                        println!("# Symbol match — call sites via trace");
                        for c in &callers {
                            println!("  {}:{} [caller]  {}", c.file_path, c.line + 1, c.name);
                        }
                    }
                }
            }
        }
        Err(e) => {
            eprintln!("search error: {e}");
            std::process::exit(1);
        }
    }
}

fn display_trace_result(
    edges: Result<Vec<trace::CallEdge>, trace::TraceError>,
    symbol: &str,
    direction: &str,
    json: bool,
) {
    match edges {
        Ok(edges) => {
            if json {
                println!("{}", serde_json::to_string_pretty(&edges).unwrap());
            } else if std::io::IsTerminal::is_terminal(&std::io::stdout()) {
                if let Err(e) = enable_raw_mode() {
                    eprintln!("failed to enable raw mode: {e}");
                }
                if let Err(e) = std::io::stdout().execute(EnterAlternateScreen) {
                    eprintln!("failed to enter alternate screen: {e}");
                }
                let _guard = TerminalGuard::stdout();
                let backend = CrosstermBackend::new(std::io::stdout());
                if let Ok(mut terminal) = Terminal::new(backend) {
                    loop {
                        let _ = terminal.draw(|f| {
                            tui::trace::render_trace(f, f.area(), &edges, symbol, direction);
                        });
                        if let Ok(Event::Key(key)) = read() {
                            if is_quit_key(&key) {
                                break;
                            }
                        }
                    }
                }
            } else {
                for e in &edges {
                    println!("{} {}:{}", e.name, e.file_path, e.line);
                }
            }
        }
        Err(e) => {
            eprintln!("trace error: {e}");
            std::process::exit(1);
        }
    }
}

fn cmd_trace_callers(symbol: String, index_dir: Option<PathBuf>, json: bool) {
    let idx_dir = index_dir.unwrap_or_else(default_index_dir);
    let result = trace::callers::find_callers(&symbol, &idx_dir);
    display_trace_result(result, &symbol, "callers", json);
}

fn cmd_trace_callees(symbol: String, depth: u32, index_dir: Option<PathBuf>, json: bool) {
    let idx_dir = index_dir.unwrap_or_else(default_index_dir);
    let result = trace::callees::find_callees(&symbol, &idx_dir, depth);
    display_trace_result(result, &symbol, "callees", json);
}

fn cmd_watch(
    path: Option<PathBuf>,
    index_dir: Option<PathBuf>,
    background: bool,
    background_worker: bool,
    status: bool,
    stop: bool,
    json: bool,
) {
    // Purge stale entries when not in --background mode.
    // --background is spawned by session_start right after incrementing the session count
    // (watcher_pid still null at that point); running cleanup here would drop that valid entry.
    if !background && !background_worker {
        let mut store = config::SessionStore::load();
        store.cleanup_dead();
        let orphans = store.prune_dead_owners();
        let _ = store.save();
        stop_orphan_watchers(&orphans);
    }

    // If --stop is requested, stop background watcher(s) and exit.
    if stop {
        let mut store = config::SessionStore::load();
        let pids = if let Some(ref p) = path {
            store
                .stop_watcher(&p.display().to_string())
                .map(|pid| vec![pid])
                .unwrap_or_default()
        } else {
            store.stop_all()
        };
        let _ = store.save();
        if pids.is_empty() {
            eprintln!("ecotokens watch: no background process running");
            std::process::exit(1);
        }
        for pid in &pids {
            #[cfg(unix)]
            let _ = std::process::Command::new("kill")
                .args(["-TERM", &pid.to_string()])
                .status();
            println!("ecotokens watch: background process (PID {pid}) stopped");
        }
        return;
    }

    // If --status is requested, show status and exit.
    if status {
        let mut store = config::SessionStore::load();
        store.cleanup_dead();
        let _ = store.save();
        let entries: Vec<_> = if let Some(ref p) = path {
            let key = p.display().to_string();
            store
                .0
                .get(&key)
                .map(|e| vec![(key, e.clone())])
                .unwrap_or_default()
        } else {
            store
                .0
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect()
        };
        if entries.is_empty() {
            eprintln!("ecotokens watch: no background process running");
            std::process::exit(1);
        }
        if json {
            println!("{}", serde_json::to_string_pretty(&store.0).unwrap());
        } else {
            for (watch_path_key, entry) in &entries {
                let running = entry
                    .watcher_pid
                    .map(config::session_store::is_pid_running)
                    .unwrap_or(false);
                println!("ecotokens watch (background) — {watch_path_key}:");
                println!(
                    "  PID      : {}",
                    entry
                        .watcher_pid
                        .map(|p| p.to_string())
                        .unwrap_or_else(|| "none".into())
                );
                println!("  Sessions : {}", entry.sessions);
                if let Some(ref ts) = entry.started_at {
                    println!("  Started  : {ts}");
                }
                if let Some(ref log) = entry.log_file {
                    println!("  Log file : {log}");
                }
                println!("  Running  : {}", if running { "yes" } else { "no" });
            }
        }
        return;
    }

    // If --background is requested, daemonize the process.
    #[cfg(unix)]
    if background {
        let cwd_temp = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let watch_path_temp = path.as_ref().unwrap_or(&cwd_temp);
        let log_path = watch_log_path(watch_path_temp);
        let log_path_str = log_path.to_string_lossy().to_string();

        // Print before daemonizing so the user sees it in the terminal.
        println!("ecotokens watch: starting in background");
        println!("  Watch path: {}", watch_path_temp.display());
        println!("  Log file  : {}", log_path_str);
        println!("Use 'ecotokens watch --status' to check status");
        println!("Use 'ecotokens watch --stop' to stop");

        match daemonize::Daemonize::new().start() {
            Ok(_) => {
                // We are now in the daemon child process.
                let mut store = config::SessionStore::load();
                store.register_watcher(
                    &watch_path_temp.to_string_lossy(),
                    std::process::id(),
                    Some(log_path_str),
                );
                let _ = store.save();
            }
            Err(e) => {
                eprintln!("Failed to daemonize: {}", e);
                std::process::exit(1);
            }
        }
    }

    #[cfg(not(unix))]
    if background {
        eprintln!("Background mode is only supported on Unix systems");
        std::process::exit(1);
    }

    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let watch_path = path.unwrap_or(cwd);
    let idx_dir = index_dir.unwrap_or_else(default_index_dir);
    let watch_path_str = watch_path.display().to_string();
    if background_worker {
        let log_path = watch_log_path(&watch_path);
        let log_path_str = log_path.to_string_lossy().to_string();
        let mut store = config::SessionStore::load();
        store.register_watcher(
            &watch_path.to_string_lossy(),
            std::process::id(),
            Some(log_path_str),
        );
        let _ = store.save();
    }

    let is_background_mode = background || background_worker;
    let is_interactive =
        !is_background_mode && std::io::IsTerminal::is_terminal(&std::io::stdout());

    // Count only truly indexable files for accurate progress.
    let total_files = search::index::count_indexable_files(&watch_path);

    let counter = Arc::new(AtomicUsize::new(0));
    let (log_tx, log_rx) = std::sync::mpsc::channel::<String>();
    let settings = config::Settings::load();
    let opts = search::index::IndexOptions {
        reset: false,
        path: watch_path.clone(),
        index_dir: idx_dir.clone(),
        progress: Some(counter.clone()),
        embed_provider: settings.embed_provider.clone(),
        log_tx: if is_interactive { Some(log_tx) } else { None },
    };

    // Pre-download embedding model before entering the TUI so that indicatif progress bars
    // don't write to the terminal while ratatui owns the alternate screen.
    if is_interactive {
        if let config::settings::EmbedProvider::Candle { ref model } = opts.embed_provider {
            if let Err(e) = embed::candle::acquire_model_files(model) {
                eprintln!("ecotokens: warning: could not pre-download model: {e}");
            }
        }
    }

    // SIGTERM (`watch --stop`, session end, systemd) and SIGINT stop the
    // watcher through the loops below, so an indexing run in progress commits
    // and saves its side files instead of being killed midway.
    if let Err(e) = daemon::shutdown::install() {
        eprintln!("ecotokens watch: could not install the signal handlers: {e}");
    }

    // Phase A — Initial indexing
    let report = if is_interactive {
        if let Err(e) = enable_raw_mode() {
            eprintln!("failed to enable raw mode: {e}");
        }
        if let Err(e) = std::io::stdout().execute(EnterAlternateScreen) {
            eprintln!("failed to enter alternate screen: {e}");
        }
        // Guard covers both Phase A and Phase B — terminal restored even on panic.
        let _guard = TerminalGuard::stdout();
        let backend = CrosstermBackend::new(std::io::stdout());

        let start = std::time::Instant::now();
        let index_handle = std::thread::spawn(move || search::index::index_directory(opts));

        let index_result = {
            let mut terminal_opt = Terminal::new(backend).ok();
            let mut log_messages: Vec<String> = Vec::new();
            loop {
                while let Ok(msg) = log_rx.try_recv() {
                    log_messages.push(msg);
                }
                let done = counter.load(Ordering::Relaxed) as u64;
                if let Some(ref mut t) = terminal_opt {
                    let logs = log_messages.clone();
                    let _ = t.draw(|f| {
                        tui::watch::render_indexing(f, f.area(), done, total_files.max(1), &logs);
                    });
                }
                if index_handle.is_finished() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            // Drain remaining messages, then draw 100%
            while let Ok(msg) = log_rx.try_recv() {
                log_messages.push(msg);
            }
            if let Some(ref mut t) = terminal_opt {
                let logs = log_messages.clone();
                let _ = t.draw(|f| {
                    tui::watch::render_indexing(
                        f,
                        f.area(),
                        total_files,
                        total_files.max(1),
                        &logs,
                    );
                });
            }
            index_handle.join().expect("indexing thread panicked")
        };

        let elapsed = start.elapsed().as_secs_f64();

        // Phase B — Launch file watcher (alternate screen still active)
        let (event_tx, event_rx) = std::sync::mpsc::channel::<daemon::watcher::WatchEvent>();
        let (stop_tx, stop_rx) = std::sync::mpsc::channel::<()>();
        let watch_path_clone = watch_path.clone();
        let idx_dir_clone = idx_dir.clone();
        let embed_provider = settings.embed_provider.clone();
        let watcher_handle = std::thread::spawn(move || {
            daemon::watcher::watch_directory(
                &watch_path_clone,
                &idx_dir_clone,
                embed_provider,
                event_tx,
                stop_rx,
            )
        });

        let index_report = index_result.ok().map(|stats| tui::watch::IndexReport {
            file_count: stats.file_count,
            chunk_count: stats.chunk_count,
            elapsed_secs: elapsed,
        });

        let backend2 = CrosstermBackend::new(std::io::stdout());
        if let Ok(mut terminal) = Terminal::new(backend2) {
            let mut events: Vec<daemon::watcher::WatchEvent> = Vec::new();
            let mut watch_stats = tui::watch::WatchStats {
                reindexed: 0,
                ignored: 0,
                errors: 0,
            };

            loop {
                if daemon::shutdown::requested() {
                    break;
                }
                while let Ok(e) = event_rx.try_recv() {
                    if e.status.starts_with("re-indexed") {
                        watch_stats.reindexed += 1;
                        events.push(e);
                    } else if e.status.starts_with("error") {
                        watch_stats.errors += 1;
                        events.push(e);
                    } else {
                        watch_stats.ignored += 1;
                        // Ne pas ajouter les "ignored" à la liste d'affichage
                    }
                }

                let _ = terminal.draw(|f| {
                    tui::watch::render_watch(
                        f,
                        f.area(),
                        &events,
                        &watch_path_str,
                        index_report.as_ref(),
                        &watch_stats,
                    );
                });

                if poll(std::time::Duration::from_millis(100)).unwrap_or(false) {
                    if let Ok(Event::Key(key)) = read() {
                        if is_quit_key(&key) {
                            break;
                        }
                    }
                }
            }
        }

        let _ = stop_tx.send(());
        let _ = watcher_handle.join();

        // _guard drops here, restoring terminal
        index_report
    } else {
        // Non-interactive mode: blocking initial index.
        eprintln!(
            "ecotokens watch: initial indexing of {} files…",
            total_files
        );
        let start = std::time::Instant::now();
        let result = search::index::index_directory(opts);
        let elapsed = start.elapsed().as_secs_f64();

        let index_report = result.ok().map(|stats| tui::watch::IndexReport {
            file_count: stats.file_count,
            chunk_count: stats.chunk_count,
            elapsed_secs: elapsed,
        });

        // Phase B — Launch file watcher
        let (event_tx, event_rx) = std::sync::mpsc::channel::<daemon::watcher::WatchEvent>();
        let (stop_tx, stop_rx) = std::sync::mpsc::channel::<()>();
        let watch_path_clone = watch_path.clone();
        let idx_dir_clone = idx_dir.clone();
        let embed_provider = settings.embed_provider.clone();
        let watcher_handle = std::thread::spawn(move || {
            daemon::watcher::watch_directory(
                &watch_path_clone,
                &idx_dir_clone,
                embed_provider,
                event_tx,
                stop_rx,
            )
        });

        // Background mode: events go to watch.log when debug is enabled; errors and
        // embedding failures are always logged, otherwise a provider that is down
        // leaves chunks without a vector with no trace anywhere.
        let debug = config::Settings::load().debug;
        let log_file = config::SessionStore::load()
            .log_file_for(&watch_path_str)
            .map(std::path::PathBuf::from);

        let log_line = |line: &str| {
            if let Some(ref path) = log_file {
                daemon::watcher::append_watch_log(path, line);
            }
        };
        let mut last_check = std::time::Instant::now();
        let mut replacement: Option<PathBuf> = None;
        loop {
            if daemon::shutdown::requested() {
                eprintln!("ecotokens watch: stop signal received, stopping");
                break;
            }
            // Short wait, so a stop signal is seen within a second.
            match event_rx.recv_timeout(WATCH_SIGNAL_POLL_INTERVAL) {
                Ok(e) => {
                    let is_problem =
                        e.status.starts_with("error") || e.status.contains("without vector");
                    if debug || is_problem {
                        if let Some(line) = daemon::watcher::watch_log_line(&e) {
                            log_line(&line);
                        }
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            }
            if !is_background_mode || last_check.elapsed() < WATCH_HOUSEKEEPING_INTERVAL {
                continue;
            }
            last_check = std::time::Instant::now();
            // Stop once every agent that used this watcher has exited, even
            // when none of them ran its session-end hook.
            let mut store = config::SessionStore::load();
            let orphans = store.prune_dead_owners();
            let _ = store.save();
            // Pruning may also empty other projects' entries: their watchers
            // can no longer find themselves in the store, so stop them here.
            stop_orphan_watchers(&orphans);
            if orphans.iter().any(|(_, pid)| *pid == std::process::id()) {
                // Pruning removed the entry and its log file: report on
                // stderr (the systemd journal) rather than recreate the log.
                eprintln!("ecotokens watch: no live session uses this watcher any more, stopping");
                break;
            }
            if let Some(binary) = daemon::self_exe::replaced_binary() {
                log_line(&daemon::watcher::watch_log_message(&format!(
                    "ecotokens watch: binary replaced on disk, restarting on {}",
                    binary.display()
                )));
                replacement = Some(binary);
                break;
            }
        }

        let _ = stop_tx.send(());
        let _ = watcher_handle.join();

        // Restart in place on the new binary: same PID, so the systemd unit
        // and the session store entry stay valid. Only on failure do we fall
        // through to the normal exit.
        #[cfg(unix)]
        if let Some(binary) = replacement {
            let err = daemon::self_exe::reexec(&binary);
            // The log is removed with the watcher entry just below: stderr
            // (the systemd journal) is where this message survives.
            eprintln!("ecotokens watch: restart failed: {err}");
            log_line(&daemon::watcher::watch_log_message(&format!(
                "ecotokens watch: restart failed: {err}"
            )));
        }
        #[cfg(not(unix))]
        let _ = replacement;

        // Clean up state on exit.
        let mut store = config::SessionStore::load();
        store.clear_watcher(&watch_path_str);
        let _ = store.save();

        index_report
    };

    let _ = report; // suppress unused warning in non-interactive path
}

#[derive(serde::Serialize)]
struct DuplicatesJsonOutput {
    scanned_symbols: usize,
    threshold: f32,
    min_lines: usize,
    index_stale: bool,
    groups: Vec<duplicates::DuplicateGroup>,
}

fn cmd_duplicates(threshold: f32, min_lines: usize, index_dir: Option<PathBuf>, json: bool) {
    if !(0.0..=100.0).contains(&threshold) {
        eprintln!("Error: threshold must be between 0 and 100.");
        std::process::exit(2);
    }
    let idx_dir = index_dir.unwrap_or_else(default_index_dir);

    // Staleness check
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let stale = duplicates::staleness::check_staleness(&idx_dir, &cwd);
    let index_stale = stale.is_some();
    if stale.is_some() {
        eprintln!("Warning: index may be stale. Run `ecotokens index` to update.");
    }

    let opts = duplicates::DetectionOptions {
        index_dir: idx_dir,
        threshold,
        min_lines,
        project_root: Some(cwd),
    };
    match duplicates::detect::detect_duplicates(&opts) {
        Ok(groups) => {
            if json {
                let scanned = groups.iter().map(|g| g.segments.len()).sum();
                let output = DuplicatesJsonOutput {
                    scanned_symbols: scanned,
                    threshold,
                    min_lines,
                    index_stale,
                    groups,
                };
                println!("{}", serde_json::to_string_pretty(&output).unwrap());
            } else {
                print!(
                    "{}",
                    duplicates::proposals::format_duplicates_plain(&groups, threshold, min_lines)
                );
            }
        }
        Err(e) => {
            eprintln!("Error: {e}");
            std::process::exit(1);
        }
    }
}

fn parse_older_than(s: &str) -> Option<chrono::Duration> {
    let (num_str, unit) = if let Some(n) = s.strip_suffix('d') {
        (n, 'd')
    } else if let Some(n) = s.strip_suffix('w') {
        (n, 'w')
    } else {
        let n = s.strip_suffix('m')?;
        (n, 'm')
    };
    let n: i64 = num_str.parse().ok()?;
    match unit {
        'd' => Some(chrono::Duration::days(n)),
        'w' => Some(chrono::Duration::weeks(n)),
        'm' => Some(chrono::Duration::days(n * 30)),
        _ => None,
    }
}

fn cmd_show(id: &str) {
    let Some(dir) = rawstore::raw_dir() else {
        eprintln!("ecotokens show: cannot locate the config directory");
        std::process::exit(1);
    };
    match rawstore::load_from(&dir, id) {
        Ok(text) => print!("{text}"),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            eprintln!("ecotokens show: no saved output for '{id}' (expired or never saved)");
            std::process::exit(1);
        }
        Err(e) => {
            eprintln!("ecotokens show: {e}");
            std::process::exit(1);
        }
    }
}

fn clear_saved_raw_outputs() {
    if let Some(dir) = rawstore::raw_dir() {
        let n = rawstore::clear_in(&dir);
        println!("Deleted {n} saved raw output(s).");
    }
}

fn cmd_clear(
    all: bool,
    before: Option<String>,
    older_than: Option<String>,
    family: Option<String>,
    project: Option<String>,
    yes: bool,
) {
    use chrono::{DateTime, NaiveDate, Utc};
    use metrics::store::{delete_ids, read_from, CommandFamily};

    let has_filter =
        before.is_some() || older_than.is_some() || family.is_some() || project.is_some();

    if !all && !has_filter {
        eprintln!(
            "Error: specify at least one of --all, --before, --older-than, --family, --project \
             (or --scrub-secrets to mask secrets instead of deleting)"
        );
        std::process::exit(1);
    }

    let path = match metrics::store::metrics_path() {
        Some(p) => p,
        None => {
            eprintln!("Cannot locate metrics file");
            std::process::exit(1);
        }
    };

    let items = read_from(&path).unwrap_or_default();

    if items.is_empty() {
        println!("No interceptions recorded.");
        // Saved raw outputs outlive the interceptions they came from (a filtered
        // `clear` removes only the latter), so `--all` must still sweep them.
        if all {
            clear_saved_raw_outputs();
        }
        return;
    }

    // Parse --before
    let before_dt: Option<DateTime<Utc>> = before.as_deref().and_then(|s| {
        NaiveDate::parse_from_str(s, "%Y-%m-%d")
            .ok()
            .and_then(|d| d.and_hms_opt(0, 0, 0))
            .map(|dt| dt.and_utc())
    });
    if before.is_some() && before_dt.is_none() {
        eprintln!("Error: invalid date for --before (expected YYYY-MM-DD)");
        std::process::exit(1);
    }

    // Parse --older-than
    let cutoff_from_older: Option<DateTime<Utc>> = older_than
        .as_deref()
        .and_then(|s| parse_older_than(s).map(|dur| Utc::now() - dur));
    if older_than.is_some() && cutoff_from_older.is_none() {
        eprintln!("Error: invalid format for --older-than (expected e.g. 30d, 2w, 1m)");
        std::process::exit(1);
    }

    // Parse --family
    let target_family: Option<CommandFamily> = family
        .as_deref()
        .and_then(|s| serde_json::from_str(&format!("\"{s}\"")).ok());
    if let Some(ref f) = family {
        if target_family.is_none() {
            eprintln!(
                "Error: unknown family '{f}'. Valid values: git, cargo, cpp, fs, markdown, \
                 python, config_file, go, js, gh, container, grep, aws, network, db, generic"
            );
            std::process::exit(1);
        }
    }

    // Select the items matching every filter. Only their ids are needed: rows are
    // deleted by primary key rather than by rewriting a kept-snapshot, so
    // interceptions appended by a concurrent session (including while the
    // confirmation prompt below is blocking) are never destroyed.
    let to_delete: Vec<_> = items
        .into_iter()
        .filter(|item| {
            if let Some(dt) = before_dt {
                match DateTime::parse_from_rfc3339(&item.timestamp) {
                    Ok(ts) => {
                        if ts.with_timezone(&Utc) >= dt {
                            return false;
                        }
                    }
                    Err(_) => return false,
                }
            }

            if let Some(cutoff) = cutoff_from_older {
                match DateTime::parse_from_rfc3339(&item.timestamp) {
                    Ok(ts) => {
                        if ts.with_timezone(&Utc) >= cutoff {
                            return false;
                        }
                    }
                    Err(_) => return false,
                }
            }

            if let Some(ref fam) = target_family {
                if &item.command_family != fam {
                    return false;
                }
            }

            if let Some(ref proj) = project {
                let item_root = item.git_root.as_deref().unwrap_or("").trim();
                let matches = if proj.trim() == "[undefined]" {
                    item_root.is_empty()
                } else {
                    item_root == proj.trim()
                };
                if !matches {
                    return false;
                }
            }

            true
        })
        .collect();

    let delete_count = to_delete.len();

    if delete_count == 0 {
        println!("No interceptions match the specified filters.");
        return;
    }

    // Confirmation prompt (unless --yes)
    if !yes {
        use std::io::Write as _;
        print!("About to delete {delete_count} interception(s). Confirm? [y/N] ");
        std::io::stdout().flush().ok();
        let mut input = String::new();
        std::io::stdin().read_line(&mut input).ok();
        if !input.trim().eq_ignore_ascii_case("y") {
            println!("Aborted.");
            return;
        }
    }

    let ids: Vec<String> = to_delete.into_iter().map(|i| i.id).collect();
    match delete_ids(&path, &ids) {
        Ok(deleted) => {
            println!("Deleted {deleted} interception(s).");
            // `--all` also drops the saved full outputs (`ecotokens show`).
            if all {
                clear_saved_raw_outputs();
            }
        }
        Err(e) => {
            eprintln!("Error writing metrics file: {e}");
            std::process::exit(1);
        }
    }
}

/// `(column, rows)` pairs as `command (2), content_after (1)`.
fn format_scrub_columns(report: &metrics::scrub::ScrubReport) -> String {
    report
        .columns_touched()
        .iter()
        .map(|(c, n)| format!("{c} ({n})"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Legacy JSONL files next to `db`: written before the SQLite store, never
/// masked, and out of the scrub's scope. Listed so the user can delete them.
fn print_legacy_metrics_files_note(db: &Path) {
    for ext in ["jsonl", "jsonl.migrating", "jsonl.migrated"] {
        let p = db.with_extension(ext);
        if p.exists() {
            println!(
                "Note: {} is a legacy metrics file from before the SQLite store and may hold \
                 commands in clear. It is not scrubbed: delete it if you no longer need it.",
                p.display()
            );
        }
    }
}

/// `ecotokens clear --scrub-secrets [--dry-run] [--yes]`: mask the secrets
/// older versions stored in clear in `metrics.db`, then purge the old bytes.
/// See `metrics::scrub` for how the bytes are removed.
fn cmd_clear_scrub_secrets(dry_run: bool, yes: bool) {
    use metrics::scrub::{scrub_secrets, ScrubError};
    use std::io::{BufRead, IsTerminal, Write};

    let Some(path) = metrics::store::metrics_path() else {
        eprintln!("Cannot locate metrics file");
        std::process::exit(1);
    };
    let fail = |e: ScrubError| -> ! {
        eprintln!("Error: {e}");
        std::process::exit(1);
    };

    // Always preview read-only first: it is the dry run's answer, and it sizes
    // the confirmation question.
    let preview = match scrub_secrets(&path, true) {
        Ok(r) => r,
        Err(ScrubError::Missing) => {
            println!(
                "No metrics database at {}: nothing to scrub.",
                path.display()
            );
            print_legacy_metrics_files_note(&path);
            return;
        }
        Err(e) => fail(e),
    };
    println!(
        "Scanned {} interception(s) in {}.",
        preview.rows_scanned,
        path.display()
    );

    if dry_run {
        if preview.rows_changed == 0 {
            println!("No secret left in clear: nothing would change.");
        } else {
            println!(
                "Would mask secrets in {} row(s): {}.",
                preview.rows_changed,
                format_scrub_columns(&preview)
            );
        }
        println!("Dry run: nothing was written.");
        print_legacy_metrics_files_note(&path);
        return;
    }

    if preview.rows_changed > 0 && !yes {
        let n = preview.rows_changed;
        if !std::io::stdin().is_terminal() {
            eprintln!(
                "Error: refusing to rewrite {n} row(s) without confirmation: standard input \
                 is not a terminal. Re-run with --yes (or use --dry-run to only report)."
            );
            std::process::exit(1);
        }
        let mut err = std::io::stderr();
        let _ = write!(
            err,
            "About to mask secrets in {n} row(s) of {} ({}), then compact the database. \
             This cannot be undone and no backup is made (a backup would keep the secrets). \
             Confirm? [y/N] ",
            path.display(),
            format_scrub_columns(&preview)
        );
        let _ = err.flush();
        let mut answer = String::new();
        if std::io::stdin().lock().read_line(&mut answer).is_err() {
            answer.clear();
        }
        let answer = answer.trim();
        if !answer.eq_ignore_ascii_case("y") && !answer.eq_ignore_ascii_case("yes") {
            println!("Aborted. Nothing was changed.");
            return;
        }
    }

    // A database that vanished between the preview and now is not recreated.
    let report = match scrub_secrets(&path, false) {
        Ok(r) => r,
        Err(e) => fail(e),
    };
    if report.rows_changed == 0 {
        println!("No secret left in clear: 0 row(s) changed.");
    } else {
        println!(
            "Masked secrets in {} row(s): {}.",
            report.rows_changed,
            format_scrub_columns(&report)
        );
    }
    println!(
        "Compacted the database (VACUUM) and emptied its WAL: the previous bytes are gone \
         from {} and its -wal file.",
        path.display()
    );
    println!(
        "Reminder: copies made outside ecotokens are not affected (file backups, filesystem \
         snapshots, synced folders). No backup was made."
    );
    print_legacy_metrics_files_note(&path);
}

fn stable_hash(s: &str) -> u64 {
    let mut h: u64 = 14695981039346656037;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(1099511628211);
    }
    h
}

/// Derive a per-path log filename from the watched directory.
/// `/home/user/my-project` → `~/.config/ecotokens/watch_home_user_my-project.log`
fn watch_log_path(watch_path: &std::path::Path) -> PathBuf {
    let sanitized: String = watch_path
        .to_string_lossy()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();

    let fingerprint = format!("{:016x}", stable_hash(&watch_path.to_string_lossy()));

    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("ecotokens")
        .join(format!("watch{sanitized}_{fingerprint}.log"))
}

#[cfg(unix)]
fn systemd_unit_name_for_watch_path(watch_path: &str) -> String {
    format!("ecotokens-watch-{:016x}", stable_hash(watch_path))
}

#[cfg(unix)]
fn start_auto_watch_process(bin: &std::path::Path, watch_path: &str) -> std::io::Result<()> {
    let unit = systemd_unit_name_for_watch_path(watch_path);
    let systemd_status = std::process::Command::new("systemd-run")
        .args([
            "--user",
            "--collect",
            "--no-block",
            "--unit",
            &unit,
            "--working-directory",
            watch_path,
        ])
        .arg(bin)
        .args(["watch", "--background-worker", "--path", watch_path])
        .status();

    match systemd_status {
        Ok(status) if status.success() => Ok(()),
        _ => std::process::Command::new(bin)
            .args(["watch", "--background", "--path", watch_path])
            .status()
            .and_then(|status| {
                if status.success() {
                    Ok(())
                } else {
                    Err(std::io::Error::other(format!(
                        "watch start exited with status {status}"
                    )))
                }
            }),
    }
}

/// How often a background watcher checks that its sessions are alive and that
/// its binary has not been replaced.
const WATCH_HOUSEKEEPING_INTERVAL: std::time::Duration = std::time::Duration::from_secs(60);

/// How long a background watcher waits for an event before checking for a
/// stop signal again.
const WATCH_SIGNAL_POLL_INTERVAL: std::time::Duration = std::time::Duration::from_secs(1);

fn cmd_session_start() {
    let settings = config::Settings::load();

    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let refusal = if settings.auto_watch {
        config::session_store::auto_watch_refusal(&cwd, dirs::home_dir().as_deref())
    } else {
        None
    };
    if let Some(reason) = refusal {
        if settings.debug {
            eprintln!(
                "ecotokens auto-watch: not watching {} ({reason}).",
                cwd.display()
            );
        }
    }

    if settings.auto_watch && refusal.is_none() {
        let cwd_str = cwd.to_string_lossy().to_string();

        let input = read_session_hook_input();
        let identity = config::session_store::SessionIdentity::new(
            config::session_store::SessionOwner::detect(),
            input.session_id.as_deref(),
        );

        let mut store = config::SessionStore::load();
        store.cleanup_dead();
        let orphans = store.prune_dead_owners();
        let decision = store.open_session(&cwd_str, identity.as_ref());
        let _ = store.save();
        stop_orphan_watchers(&orphans);

        if decision.reused_existing_watcher {
            if settings.debug {
                eprintln!(
                    "ecotokens auto-watch: CWD is covered by existing watch on {}, skipping.",
                    decision.watch_path
                );
            }
        } else if decision.needs_watcher {
            #[cfg(unix)]
            {
                let bin = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("ecotokens"));
                let result = start_auto_watch_process(&bin, &decision.watch_path);
                if settings.debug {
                    match result {
                        Ok(()) => eprintln!(
                            "ecotokens auto-watch: started watch on {}.",
                            decision.watch_path
                        ),
                        Err(e) => eprintln!("ecotokens auto-watch: failed to start watch: {e}"),
                    }
                }
            }
        }
    }

    if settings.abbreviations_enabled {
        let instructions = crate::abbreviations::build_model_instructions(&settings);
        let response = serde_json::json!({
            "hookSpecificOutput": {
                "hookEventName": "SessionStart",
                "additionalContext": instructions,
            }
        });
        println!("{}", response);
    }
}

/// What a session hook learns from the JSON its harness writes on stdin.
#[derive(Default)]
struct SessionHookInput {
    session_id: Option<String>,
    /// SessionEnd `reason` (Claude Code / Qwen Code): `clear`, `logout`, ...
    reason: Option<String>,
}

/// Read the hook JSON from stdin without ever blocking the agent: a terminal
/// is skipped, and a pipe that stays open (Hermes leaves stdin inherited) is
/// abandoned after a short wait.
fn read_session_hook_input() -> SessionHookInput {
    if std::io::IsTerminal::is_terminal(&std::io::stdin()) {
        return SessionHookInput::default();
    }
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut raw = String::new();
        let _ = std::io::stdin().take(1 << 20).read_to_string(&mut raw);
        let _ = tx.send(raw);
    });
    let Ok(raw) = rx.recv_timeout(std::time::Duration::from_millis(300)) else {
        return SessionHookInput::default();
    };
    let json: serde_json::Value = serde_json::from_str(&raw).unwrap_or_default();
    let field = |name: &str| {
        json.get(name)
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    SessionHookInput {
        session_id: field("session_id"),
        reason: field("reason"),
    }
}

/// Stop watchers whose last session was dropped because its agent exited.
fn stop_orphan_watchers(orphans: &[(String, u32)]) {
    #[cfg(unix)]
    for (_, pid) in orphans {
        if *pid != std::process::id() && pid_is_ecotokens_watch(*pid) {
            let _ = std::process::Command::new("kill")
                .args(["-TERM", &pid.to_string()])
                .status();
        }
    }
    #[cfg(not(unix))]
    let _ = orphans;
}

/// Best-effort check that `pid` still belongs to an ecotokens watch process
/// before we signal it — otherwise a recycled PID could point at an unrelated
/// process that we would wrongly kill.
#[cfg(unix)]
fn pid_is_ecotokens_watch(pid: u32) -> bool {
    // Linux: /proc/<pid>/cmdline holds the NUL-separated argv.
    if let Ok(bytes) = std::fs::read(format!("/proc/{pid}/cmdline")) {
        let cmdline = String::from_utf8_lossy(&bytes);
        return cmdline.contains("ecotokens") && cmdline.contains("watch");
    }
    // Other unix (e.g. macOS): fall back to `ps`.
    match std::process::Command::new("ps")
        .args(["-p", &pid.to_string(), "-o", "command="])
        .output()
    {
        Ok(out) => {
            let cmd = String::from_utf8_lossy(&out.stdout);
            cmd.contains("ecotokens") && cmd.contains("watch")
        }
        Err(_) => false,
    }
}

fn cmd_session_end() {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let cwd_str = cwd.to_string_lossy().to_string();

    let mut store = config::SessionStore::load();
    // A session that auto-watch refused at start was never counted: do not
    // decrement a watcher on a parent directory on its behalf. An entry for
    // this exact directory, left by an older version, is still released.
    if !store.0.contains_key(&cwd_str)
        && config::session_store::auto_watch_refusal(&cwd, dirs::home_dir().as_deref()).is_some()
    {
        return;
    }
    let input = read_session_hook_input();
    let identity = config::session_store::SessionIdentity::new(
        config::session_store::SessionOwner::detect(),
        input.session_id.as_deref(),
    );
    let orphans = store.prune_dead_owners();
    stop_orphan_watchers(&orphans);
    // `/clear` ends a session and starts the next one in the same agent
    // process: a process-bound session keeps its count across it, rather
    // than stopping the watcher and reindexing from scratch a moment later.
    if input.reason.as_deref() == Some("clear")
        && identity
            .as_ref()
            .is_some_and(config::session_store::SessionIdentity::is_process_bound)
    {
        let _ = store.save();
        return;
    }
    if let Some(_pid) = store.close_session(&cwd_str, identity.as_ref()) {
        let _ = store.save();
        #[cfg(unix)]
        if pid_is_ecotokens_watch(_pid) {
            let _ = std::process::Command::new("kill")
                .args(["-TERM", &_pid.to_string()])
                .status();
        }
    } else {
        let _ = store.save();
    }
}

fn cmd_auto_watch_enable() {
    let mut settings = config::settings::Settings::load();
    settings.auto_watch = true;
    if let Err(e) = settings.save() {
        eprintln!("Error saving config: {e}");
        std::process::exit(1);
    }

    let claude_path = default_settings_path();
    if !install::are_session_hooks_installed(&claude_path) {
        if let Err(e) = install::install_session_hooks(&claude_path) {
            eprintln!("Error installing session hooks (claude): {e}");
            std::process::exit(1);
        }
    }

    if let Some(ref qwen_path) = install::default_qwen_settings_path() {
        if install::is_qwen_hook_installed(qwen_path)
            && !install::are_session_hooks_installed(qwen_path)
        {
            if let Err(e) = install::install_session_hooks(qwen_path) {
                eprintln!("Error installing session hooks (qwen): {e}");
                std::process::exit(1);
            }
        }
    }

    // Codex: auto-watch is not supported. Codex exposes SessionStart but has no SessionEnd
    // equivalent, so the watch start/stop cycle cannot be completed cleanly.

    println!("✓ auto-watch enabled — ecotokens watch will start automatically with Claude Code, Qwen Code, Pi and Hermes");
}

fn cmd_auto_watch_disable() {
    let mut settings = config::settings::Settings::load();
    settings.auto_watch = false;
    if let Err(e) = settings.save() {
        eprintln!("Error saving config: {e}");
        std::process::exit(1);
    }
    println!("✓ auto-watch disabled");
}

fn cmd_abbreviations_enable() {
    let mut settings = config::settings::Settings::load();
    settings.abbreviations_enabled = true;
    if let Err(e) = settings.save() {
        eprintln!("Error saving config: {e}");
        std::process::exit(1);
    }
    println!(
        "✓ abbreviations enabled — narrative text in filtered outputs will be abbreviated, \
and new sessions will receive abbreviation instructions for the model"
    );
}

fn cmd_abbreviations_disable() {
    let mut settings = config::settings::Settings::load();
    settings.abbreviations_enabled = false;
    if let Err(e) = settings.save() {
        eprintln!("Error saving config: {e}");
        std::process::exit(1);
    }
    println!("✓ abbreviations disabled");
}

fn cmd_abbreviations_list() {
    let settings = config::settings::Settings::load();
    let pairs = abbreviations::dictionary::merged_pairs(&settings.abbreviations_custom);
    let mut pairs = pairs;
    pairs.sort_by(|a, b| a.0.cmp(&b.0));
    println!("abbreviations_enabled : {}", settings.abbreviations_enabled);
    println!("entries               : {}", pairs.len());
    for (word, abbrev) in pairs {
        println!("  {word} → {abbrev}");
    }
}

/// String value parser that advertises its values (for shell
/// completion and `--help`) without rejecting anything else at parse time.
#[derive(Clone)]
struct LenientPossibleValues(&'static [&'static str]);

impl clap::builder::TypedValueParser for LenientPossibleValues {
    type Value = String;

    fn parse_ref(
        &self,
        _cmd: &clap::Command,
        _arg: Option<&clap::Arg>,
        value: &std::ffi::OsStr,
    ) -> Result<String, clap::Error> {
        Ok(value.to_string_lossy().into_owned())
    }

    fn possible_values(
        &self,
    ) -> Option<Box<dyn Iterator<Item = clap::builder::PossibleValue> + '_>> {
        Some(Box::new(
            self.0
                .iter()
                .copied()
                .map(clap::builder::PossibleValue::new),
        ))
    }
}

fn cmd_completions(shell: Shell) {
    let mut cmd = Cli::command();
    let name = cmd.get_name().to_string();
    generate(shell, &mut cmd, name, &mut std::io::stdout());
}

fn completion_script(shell: install::CompletionShell) -> String {
    let clap_shell = match shell {
        install::CompletionShell::Bash => Shell::Bash,
        install::CompletionShell::Zsh => Shell::Zsh,
        install::CompletionShell::Fish => Shell::Fish,
    };
    let mut cmd = Cli::command();
    let name = cmd.get_name().to_string();
    let mut buf = Vec::new();
    generate(clap_shell, &mut cmd, name, &mut buf);
    String::from_utf8_lossy(&buf).into_owned()
}

/// Post-install step: install or update the shell completion script.
/// Never aborts the install; failures are reported as warnings.
fn post_install_completions(first_section: &mut bool) {
    print_install_section(first_section, "Shell completion");
    let shell_env = std::env::var("SHELL").ok();
    let Some(shell) = install::CompletionShell::detect(shell_env.as_deref()) else {
        print_install_note("unsupported or unknown shell; run `ecotokens completions <shell>`");
        return;
    };
    let Some(path) = install::default_completion_path(shell) else {
        eprintln!(
            "warning: cannot determine completion path for {}",
            shell.name()
        );
        return;
    };
    match install::install_completion_script(&path, &completion_script(shell)) {
        Ok(install::CompletionStatus::Created) => print_install_item("ok", "completion", &path),
        Ok(install::CompletionStatus::Updated) => {
            print_install_item("updated", "completion", &path)
        }
        Ok(install::CompletionStatus::Unchanged) => print_install_item("ok", "completion", &path),
        Err(e) => eprintln!("warning: could not install completion script: {e}"),
    }
    if shell == install::CompletionShell::Zsh {
        print_install_note("zsh: ensure the site-functions directory is in your fpath");
    }
}

/// Post-uninstall step: remove ecotokens completion scripts for every shell.
/// Never aborts the uninstall; failures are reported as warnings.
fn post_uninstall_completions(first_section: &mut bool) {
    print_install_section(first_section, "Shell completion");
    let mut removed_any = false;
    for shell in install::CompletionShell::ALL {
        let Some(path) = install::default_completion_path(shell) else {
            continue;
        };
        match install::uninstall_completion_script(&path) {
            Ok(true) => {
                removed_any = true;
                print_install_item("removed", "completion", &path);
            }
            Ok(false) => {}
            Err(e) => eprintln!("warning: could not remove {}: {e}", path.display()),
        }
    }
    if !removed_any {
        print_install_note("no completion script found");
    }
}

#[cfg(feature = "rewrite")]
#[allow(clippy::too_many_arguments)]
fn cmd_rewrite(
    mode: String,
    to: Option<String>,
    file: Option<PathBuf>,
    model: Option<String>,
    timeout_ms: u64,
    save_diff: bool,
    no_save_diff: bool,
    json: bool,
) {
    let stdin_is_tty = std::io::IsTerminal::is_terminal(&std::io::stdin());

    // Stdin tty-ness alone cannot distinguish "explicitly piped content" from
    // "non-interactive but empty" (e.g. `< /dev/null`, or any headless/CI
    // invocation with `--file` and no redirection) — a pure tty check would
    // wrongly reject the common non-interactive `--file` usage. So when a
    // file is given and stdin is not a terminal, drain stdin (safe: a
    // non-terminal stream always reaches EOF, it cannot block forever) and
    // only treat it as "both supplied" if it actually carried bytes.
    let stdin_bytes = if stdin_is_tty {
        Vec::new()
    } else {
        let mut buf = Vec::new();
        let _ = std::io::stdin().read_to_end(&mut buf);
        buf
    };

    let text = match &file {
        Some(_) if !stdin_bytes.is_empty() => {
            eprintln!("ecotokens: error: supply input via stdin OR --file, not both");
            std::process::exit(2);
        }
        Some(path) => match std::fs::read_to_string(path) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("ecotokens: error: could not read {}: {e}", path.display());
                std::process::exit(2);
            }
        },
        None if stdin_is_tty => {
            eprintln!("ecotokens: error: no input — pipe text via stdin or pass --file <PATH>");
            std::process::exit(2);
        }
        None => match String::from_utf8(stdin_bytes) {
            Ok(s) => s,
            Err(_) => {
                eprintln!("ecotokens: error: input is not valid UTF-8");
                std::process::exit(2);
            }
        },
    };

    let parsed_mode = match rewrite::modes::Mode::parse(&mode, to.as_deref()) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("ecotokens: error: {e}");
            std::process::exit(1);
        }
    };

    let settings = config::Settings::load();
    let model_name = model
        .or_else(|| settings.rewrite_model.clone())
        .or_else(|| settings.ai_summary_model.clone())
        .unwrap_or_else(|| config::settings::DEFAULT_LOCAL_MODEL.to_string());

    let provider = match rewrite::provider::OllamaProvider::new(
        settings.rewrite_url.as_deref(),
        model_name.clone(),
    ) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("ecotokens: error: {e}");
            std::process::exit(1);
        }
    };

    // Precedence per contracts/config-settings.md:
    // --no-save-diff > --save-diff > rewrite_save_diff > default (false).
    let effective_save_diff = if no_save_diff {
        false
    } else if save_diff {
        true
    } else {
        settings.rewrite_save_diff
    };
    let diff_dir = settings
        .rewrite_diff_dir
        .clone()
        .unwrap_or_else(std::env::temp_dir);

    let request = rewrite::RewriteRequest {
        text,
        mode: parsed_mode,
        model: model_name,
        timeout: std::time::Duration::from_millis(timeout_ms),
        origin: rewrite::Origin::Cli,
        truncation_ratio: settings.rewrite_truncation_ratio,
        context_tokens: settings.rewrite_context_tokens,
        save_diff: effective_save_diff,
        diff_dir,
        diff_retention: settings.rewrite_diff_retention,
    };

    let judge = jev::judge_from_settings(&settings);
    let jev_ctx = judge.as_deref().map(|j| jev::JevContext::new(j, &settings));
    let result = match rewrite::rewrite_with_judge(request, &provider, jev_ctx) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("ecotokens: error: {e}");
            std::process::exit(1);
        }
    };

    if let Some(reason) = &result.reason {
        eprintln!("ecotokens: {reason}");
    }

    if json {
        // `RewriteResult` already carries every field contracts/cli-rewrite.md
        // requires, including `diff_path` — serialize it directly.
        println!(
            "{}",
            serde_json::to_string_pretty(&result).unwrap_or_default()
        );
    } else {
        print!("{}", result.text);
        if !result.text.ends_with('\n') {
            println!();
        }
    }
}

fn parse_version(v: &str) -> Option<(u32, u32, u32)> {
    let mut parts = v.splitn(3, '.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next()?.parse().ok()?;
    Some((major, minor, patch))
}

fn cmd_update(check: bool) {
    let current = env!("CARGO_PKG_VERSION");
    let client = match crate::http::client_builder()
        .user_agent(format!("ecotokens/{}", current))
        .build()
    {
        Ok(c) => c,
        Err(e) => {
            eprintln!("Failed to build HTTP client: {}", e);
            return;
        }
    };

    let resp = match client
        .get("https://api.github.com/repos/hansipie/ecotokens/releases/latest")
        .send()
        .and_then(|r| r.json::<serde_json::Value>())
    {
        Ok(v) => v,
        Err(e) => {
            eprintln!("Failed to fetch latest release: {}", e);
            return;
        }
    };

    let latest = resp["tag_name"]
        .as_str()
        .unwrap_or("")
        .trim_start_matches('v');

    if latest.is_empty() {
        eprintln!("Could not determine latest version.");
        return;
    }

    let Some(v_latest) = parse_version(latest) else {
        eprintln!("Could not parse latest version: {latest}");
        return;
    };
    let Some(v_current) = parse_version(current) else {
        eprintln!("Could not parse current version: {current}");
        return;
    };

    if v_latest <= v_current {
        println!("Already up to date (v{}).", current);
        return;
    }

    println!(
        "New version available: v{} (current: v{}).",
        latest, current
    );

    if check {
        println!("Run 'ecotokens update' to install.");
        return;
    }

    // Reconstruct the version from the parsed integers so only `\d+\.\d+\.\d+`
    // can ever reach `cargo install`, regardless of what the API returned.
    let version_arg = format!("{}.{}.{}", v_latest.0, v_latest.1, v_latest.2);
    println!("Running: cargo install ecotokens ...");
    match std::process::Command::new("cargo")
        .args(["install", "ecotokens", "--version", &version_arg])
        .status()
    {
        Ok(s) if s.success() => println!("Updated to v{}.", latest),
        Ok(_) => eprintln!("cargo install failed."),
        Err(_) => {
            eprintln!("cargo not found.");
            println!(
                "Download manually: https://github.com/hansipie/ecotokens/releases/tag/v{}",
                latest
            );
        }
    }
}

fn main() {
    config::env_file::load();
    let cli = Cli::parse();
    match cli.command {
        Commands::Hook => hook::handle(),
        Commands::HookGemini => hook::handle_gemini(),
        Commands::HookAntigravity => hook::handle_antigravity(),
        Commands::HookQwen => hook::handle_qwen(),
        Commands::HookPost { agent } => {
            hook::handle_post(metrics::store::agent_to_hook_type_post(&agent))
        }
        Commands::HookPostGemini => hook::handle_post_gemini(),
        Commands::HookPostQwen => hook::handle_post_qwen(),
        Commands::HookCodex => hook::handle_codex(),
        Commands::HookPostCodex => hook::handle_post_codex(),
        Commands::HookPrompt => router::hook::handle_prompt(),
        Commands::HookRouterSession { event } => router::session::handle(&event),
        Commands::Router { action } => cmd_router(action),
        Commands::HookHandoff => handoff::hook::handle(),
        Commands::Handoff { action } => cmd_handoff(action),
        Commands::Filter {
            args,
            debug,
            cwd,
            agent,
            agent_type,
            agent_id,
        } => {
            let subagent =
                metrics::store::AgentContext::new(None, agent_id.as_deref(), agent_type.as_deref());
            cmd_filter(args, debug, cwd, agent, subagent)
        }
        Commands::FilterOutput {
            command,
            exit_code,
            debug,
            cwd,
            hook_type,
        } => cmd_filter_output(command, exit_code, debug, cwd, hook_type),
        Commands::Gain {
            action: Some(GainAction::Price { input, output }),
            ..
        } => cmd_gain_price(input, output),
        Commands::Gain {
            period,
            json,
            history,
            project,
            action: None,
        } => cmd_gain(period, json, history, project),
        Commands::Jev {
            period,
            json,
            project,
        } => cmd_jev(period, json, project),
        Commands::Game { period } => cmd_game(period),
        Commands::Install {
            target,
            ai_summary,
            ai_summary_model,
            enable_plugin,
        } => {
            // No option at all on a terminal: guided setup. Any option, or a
            // script/CI context, keeps the direct behaviour (default: claude).
            let no_option =
                target.is_none() && !ai_summary && ai_summary_model.is_none() && !enable_plugin;
            if no_option && is_interactive() {
                cmd_install_wizard(install_wizard::Mode::Install);
            } else {
                cmd_install(
                    target.unwrap_or_else(|| "claude".to_string()),
                    ai_summary,
                    ai_summary_model,
                    enable_plugin,
                );
            }
        }
        Commands::Setup => cmd_setup(),
        Commands::Uninstall { target } => cmd_uninstall(target),
        Commands::Config {
            json,
            debug,
            debuglog,
            jev,
            jev_line_select,
            embed_provider,
            embed_model,
            embed_url,
            rewrite_model,
        } => cmd_config(
            json,
            debug,
            debuglog,
            jev,
            jev_line_select,
            embed_provider,
            embed_model,
            embed_url,
            rewrite_model,
        ),
        Commands::Doctor { json } => cmd_doctor(json),
        Commands::Index {
            path,
            index_dir,
            reset,
        } => cmd_index(path, index_dir, reset),
        Commands::Outline {
            path,
            kinds,
            depth,
            json,
        } => cmd_outline(path, kinds, depth, json),
        Commands::Symbol { id, index_dir } => cmd_symbol(id, index_dir),
        Commands::Search {
            query,
            top_k,
            index_dir,
            context,
            include,
            exclude,
            no_trace,
            json,
        } => cmd_search(
            query,
            top_k,
            index_dir,
            SearchFlags {
                context,
                include,
                exclude,
                no_trace,
                json,
            },
        ),
        Commands::Trace { action } => match action {
            TraceAction::Callers {
                symbol,
                index_dir,
                json,
            } => cmd_trace_callers(symbol, index_dir, json),
            TraceAction::Callees {
                symbol,
                depth,
                index_dir,
                json,
            } => cmd_trace_callees(symbol, depth, index_dir, json),
        },
        Commands::Watch {
            path,
            index_dir,
            background,
            background_worker,
            status,
            stop,
            json,
        } => cmd_watch(
            path,
            index_dir,
            background,
            background_worker,
            status,
            stop,
            json,
        ),
        Commands::Duplicates {
            threshold,
            min_lines,
            index_dir,
            json,
        } => cmd_duplicates(threshold, min_lines, index_dir, json),
        Commands::Clear {
            scrub_secrets: true,
            dry_run,
            yes,
            ..
        } => cmd_clear_scrub_secrets(dry_run, yes),
        Commands::Clear {
            all,
            before,
            older_than,
            family,
            project,
            yes,
            ..
        } => cmd_clear(all, before, older_than, family, project, yes),
        Commands::Show { id } => cmd_show(&id),
        Commands::SessionStart => cmd_session_start(),
        Commands::SessionEnd => cmd_session_end(),
        Commands::Update { check } => cmd_update(check),
        Commands::AutoWatch { action } => match action {
            AutoWatchAction::Enable => cmd_auto_watch_enable(),
            AutoWatchAction::Disable => cmd_auto_watch_disable(),
        },
        Commands::Abbreviations { action } => match action {
            AbbreviationsAction::Enable => cmd_abbreviations_enable(),
            AbbreviationsAction::Disable => cmd_abbreviations_disable(),
            AbbreviationsAction::List => cmd_abbreviations_list(),
        },
        Commands::Completions { shell } => cmd_completions(shell),
        #[cfg(feature = "rewrite")]
        Commands::Rewrite {
            mode,
            to,
            file,
            model,
            timeout_ms,
            save_diff,
            no_save_diff,
            json,
        } => cmd_rewrite(
            mode,
            to,
            file,
            model,
            timeout_ms,
            save_diff,
            no_save_diff,
            json,
        ),
        Commands::McpServer { index_dir } => {
            let idx_dir = index_dir.unwrap_or_else(default_index_dir);
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("tokio runtime");
            rt.block_on(mcp::server::run_server(idx_dir))
                .expect("mcp server error");
        }
    }
}
