use chrono::Utc;
use rusqlite::{params, Connection, Row};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use uuid::Uuid;

// Serialize connection initialization to avoid races while enabling WAL.
// Two threads opening the same DB concurrently can still hit SQLITE_BUSY.
static DB_INIT_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

const CONTENT_MAX_CHARS: usize = 4096;

fn truncate_content(s: String) -> String {
    if s.chars().count() <= CONTENT_MAX_CHARS {
        s
    } else {
        let t: String = s.chars().take(CONTENT_MAX_CHARS).collect();
        t + "\n…[truncated]"
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "snake_case")]
pub enum HookType {
    #[default]
    PreToolUse,
    PostToolUse,
    GeminiPreToolUse,
    GeminiPostToolUse,
    AntigravityPreToolUse,
    QwenPreToolUse,
    QwenPostToolUse,
    CodexPreToolUse,
    CodexPostToolUse,
    Pi,
    OpenCode,
    Cli,
    Mcp,
    HermesTransformTerminalOutput,
    HermesTransformToolResult,
}

impl HookType {
    pub fn agent_label(&self) -> &'static str {
        match self {
            HookType::PreToolUse | HookType::PostToolUse => "claude",
            HookType::GeminiPreToolUse | HookType::GeminiPostToolUse => "gemini",
            HookType::AntigravityPreToolUse => "antigravity",
            HookType::QwenPreToolUse | HookType::QwenPostToolUse => "qwen",
            HookType::CodexPreToolUse | HookType::CodexPostToolUse => "codex",
            HookType::Pi => "pi",
            HookType::OpenCode => "opencode",
            HookType::Cli => "cli",
            HookType::Mcp => "mcp",
            HookType::HermesTransformTerminalOutput | HookType::HermesTransformToolResult => {
                "hermes"
            }
        }
    }
}

pub fn agent_to_hook_type_pre(s: &str) -> HookType {
    match s {
        "claude" => HookType::PreToolUse,
        "gemini" => HookType::GeminiPreToolUse,
        "antigravity" => HookType::AntigravityPreToolUse,
        "qwen" => HookType::QwenPreToolUse,
        "codex" => HookType::CodexPreToolUse,
        "pi" => HookType::Pi,
        "opencode" => HookType::OpenCode,
        _ => HookType::Cli,
    }
}

pub fn agent_to_hook_type_post(s: &str) -> HookType {
    match s {
        "claude" => HookType::PostToolUse,
        "gemini" => HookType::GeminiPostToolUse,
        "qwen" => HookType::QwenPostToolUse,
        "codex" => HookType::CodexPostToolUse,
        "pi" => HookType::Pi,
        "opencode" => HookType::OpenCode,
        _ => HookType::PostToolUse,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum CommandFamily {
    Git,
    Cargo,
    Cpp,
    Fs,
    Markdown,
    Python,
    ConfigFile,
    Go,
    Js,
    Gh,
    Container,
    Grep,
    Aws,
    Network,
    Db,
    Generic,
    NativeRead,
}

impl CommandFamily {
    /// Stable snake_case identifier, matching the serde representation. Use this
    /// for aggregation keys so they never drift from the serialized form (a
    /// `format!("{:?}")` fallback would produce e.g. `configfile` instead of
    /// `config_file`).
    pub fn as_str(&self) -> &'static str {
        match self {
            CommandFamily::Git => "git",
            CommandFamily::Cargo => "cargo",
            CommandFamily::Cpp => "cpp",
            CommandFamily::Fs => "fs",
            CommandFamily::Markdown => "markdown",
            CommandFamily::Python => "python",
            CommandFamily::ConfigFile => "config_file",
            CommandFamily::Go => "go",
            CommandFamily::Js => "js",
            CommandFamily::Gh => "gh",
            CommandFamily::Container => "container",
            CommandFamily::Grep => "grep",
            CommandFamily::Aws => "aws",
            CommandFamily::Network => "network",
            CommandFamily::Db => "db",
            CommandFamily::Generic => "generic",
            CommandFamily::NativeRead => "native_read",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum FilterMode {
    Filtered,
    Passthrough,
    Summarized,
    /// A `ecotokens rewrite` transformation (CLI/MCP/AutoPipeline). `mode` is
    /// already `TEXT`, so this is a new string value — no schema migration.
    /// Excluded from savings aggregation for `Cli`/`Mcp` origin; `AutoPipeline`
    /// origin is accumulated separately as overhead (data-model.md, FR-041/041a).
    Rewritten,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Interception {
    pub id: String,
    pub timestamp: String,
    pub command: String,
    pub command_family: CommandFamily,
    pub git_root: Option<String>,
    pub tokens_before: u32,
    pub tokens_after: u32,
    pub savings_pct: f32,
    pub mode: FilterMode,
    pub redacted: bool,
    pub duration_ms: u32,
    #[serde(default)]
    pub content_before: Option<String>,
    #[serde(default)]
    pub content_after: Option<String>,
    #[serde(default)]
    pub hook_type: HookType,
    /// Host session that triggered the interception (Claude Code `session_id`).
    /// `None` for rows written before it was recorded and for hosts that do not
    /// send it.
    #[serde(default)]
    pub session_id: Option<String>,
    /// Subagent instance (Claude Code `agent_id`). `None` in the main session.
    #[serde(default)]
    pub agent_id: Option<String>,
    /// Subagent type (Claude Code `agent_type`, e.g. `router-large`). `None` in
    /// the main session, for other hosts and for rows written before it was
    /// recorded.
    #[serde(default)]
    pub agent_type: Option<String>,
}

/// Maximum length of a stored session or agent identifier.
const IDENTIFIER_MAX_CHARS: usize = 128;

/// Keep `raw` only when it is a plain identifier: 1 to 128 ASCII letters,
/// digits, `_`, `-`, `.` or `:`, starting with a letter or digit, and left
/// untouched by [`crate::masking::mask`]. Anything else (free text, a value
/// that looks like a secret, an empty string) is dropped, so a hook payload can
/// never smuggle arbitrary text into the metrics store or the `ecotokens
/// filter` command line, where the value is passed as a bare word.
pub fn sanitize_identifier(raw: Option<&str>) -> Option<String> {
    let s = raw?.trim();
    if s.is_empty() || s.len() > IDENTIFIER_MAX_CHARS {
        return None;
    }
    if !s.starts_with(|c: char| c.is_ascii_alphanumeric()) {
        return None;
    }
    if !s
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | ':'))
    {
        return None;
    }
    let (masked, redacted) = crate::masking::mask(s);
    if redacted || masked != s {
        return None;
    }
    Some(s.to_string())
}

/// Who triggered an interception: the host session and, inside a Claude Code
/// subagent, the subagent instance and type. Every field is a sanitized plain
/// identifier (see [`sanitize_identifier`]) or `None`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AgentContext {
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub agent_id: Option<String>,
    #[serde(default)]
    pub agent_type: Option<String>,
}

impl AgentContext {
    /// Build a context from raw hook values, dropping any value that is not a
    /// plain identifier.
    pub fn new(session_id: Option<&str>, agent_id: Option<&str>, agent_type: Option<&str>) -> Self {
        AgentContext {
            session_id: sanitize_identifier(session_id),
            agent_id: sanitize_identifier(agent_id),
            agent_type: sanitize_identifier(agent_type),
        }
    }
}

impl Interception {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        command: String,
        command_family: CommandFamily,
        git_root: Option<String>,
        tokens_before: u32,
        tokens_after: u32,
        mode: FilterMode,
        redacted: bool,
        duration_ms: u32,
        content_before: Option<String>,
        content_after: Option<String>,
    ) -> Self {
        let savings_pct = if mode == FilterMode::Passthrough || tokens_before == 0 {
            0.0
        } else {
            ((1.0 - tokens_after as f64 / tokens_before as f64) * 100.0).max(0.0) as f32
        };
        Interception {
            id: Uuid::new_v4().to_string(),
            timestamp: Utc::now().to_rfc3339(),
            command,
            command_family,
            git_root,
            tokens_before,
            tokens_after,
            savings_pct,
            mode,
            redacted,
            duration_ms,
            content_before: content_before.map(truncate_content),
            content_after: content_after.map(truncate_content),
            hook_type: HookType::PreToolUse,
            session_id: None,
            agent_id: None,
            agent_type: None,
        }
    }

    pub fn with_hook_type(mut self, hook_type: HookType) -> Self {
        self.hook_type = hook_type;
        self
    }

    /// Attach the session and subagent that triggered this interception.
    pub fn with_agent_context(mut self, ctx: &AgentContext) -> Self {
        self.session_id = ctx.session_id.clone();
        self.agent_id = ctx.agent_id.clone();
        self.agent_type = ctx.agent_type.clone();
        self
    }
}

// ── Enum ↔ TEXT helpers ───────────────────────────────────────────────────────

fn serialize_enum_to_str<T: Serialize>(val: &T) -> String {
    serde_json::to_string(val)
        .unwrap_or_default()
        .trim_matches('"')
        .to_string()
}

fn command_family_to_str(val: &CommandFamily) -> String {
    serialize_enum_to_str(val)
}

fn filter_mode_to_str(val: &FilterMode) -> String {
    serialize_enum_to_str(val)
}

fn hook_type_to_str(val: &HookType) -> String {
    serialize_enum_to_str(val)
}

fn str_to_enum<T: DeserializeOwned>(s: &str) -> io::Result<T> {
    serde_json::from_str(&format!("\"{s}\""))
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

// ── Schema ────────────────────────────────────────────────────────────────────

fn create_schema(conn: &Connection) -> io::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS interceptions (
            id              TEXT    NOT NULL PRIMARY KEY,
            timestamp       TEXT    NOT NULL,
            command         TEXT    NOT NULL,
            command_family  TEXT    NOT NULL,
            git_root        TEXT,
            tokens_before   INTEGER NOT NULL,
            tokens_after    INTEGER NOT NULL,
            savings_pct     REAL    NOT NULL,
            mode            TEXT    NOT NULL,
            redacted        INTEGER NOT NULL,
            duration_ms     INTEGER NOT NULL,
            content_before  TEXT,
            content_after   TEXT,
            hook_type       TEXT    NOT NULL DEFAULT 'pre_tool_use',
            session_id      TEXT,
            agent_id        TEXT,
            agent_type      TEXT
        );
        CREATE INDEX IF NOT EXISTS idx_timestamp      ON interceptions(timestamp);
        CREATE INDEX IF NOT EXISTS idx_command_family ON interceptions(command_family);
        CREATE INDEX IF NOT EXISTS idx_git_root       ON interceptions(git_root);",
    )
    .map_err(io::Error::other)?;
    migrate_agent_columns(conn)
}

/// Nullable columns added after the first SQLite schema. A database created
/// before them gets them once, empty: old rows read back as `None`.
const AGENT_COLUMNS: [&str; 3] = ["session_id", "agent_id", "agent_type"];

fn migrate_agent_columns(conn: &Connection) -> io::Result<()> {
    for column in AGENT_COLUMNS {
        let exists = conn
            .prepare("SELECT 1 FROM pragma_table_info('interceptions') WHERE name = ?1")
            .and_then(|mut q| q.exists([column]))
            .map_err(io::Error::other)?;
        if exists {
            continue;
        }
        match conn.execute(
            &format!("ALTER TABLE interceptions ADD COLUMN {column} TEXT"),
            [],
        ) {
            Ok(_) => {}
            // Another process migrated between our check and our ALTER.
            Err(e) if e.to_string().contains("duplicate column name") => {}
            Err(e) => return Err(io::Error::other(e)),
        }
    }
    Ok(())
}

// ── Connection ────────────────────────────────────────────────────────────────

/// The in-process lock every connection to a metrics database is opened under.
pub(crate) fn db_init_lock() -> std::sync::MutexGuard<'static, ()> {
    DB_INIT_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

fn open_conn(path: &Path) -> io::Result<Connection> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let _guard = db_init_lock();
    let conn = Connection::open(path).map_err(io::Error::other)?;
    conn.execute_batch(
        // busy_timeout: retry for up to 5s under multi-process contention instead
        // of failing immediately with SQLITE_BUSY.
        "PRAGMA busy_timeout = 5000;
         PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;",
    )
    .map_err(io::Error::other)?;
    create_schema(&conn)?;
    migrate_from_jsonl_if_needed(path, &conn)?;
    Ok(conn)
}

// ── Migration JSONL → SQLite ──────────────────────────────────────────────────

fn migrate_from_jsonl_if_needed(db_path: &Path, conn: &Connection) -> io::Result<()> {
    let jsonl_path = db_path.with_extension("jsonl");
    let migrating_path = db_path.with_extension("jsonl.migrating");
    let migrated_path = db_path.with_extension("jsonl.migrated");

    // Claim atomique via rename : sur POSIX, rename() est atomique sur le même
    // filesystem. Un seul processus peut réussir ; les autres reçoivent NotFound
    // et retournent immédiatement.
    //
    // Crash recovery : si .migrating existe déjà (processus crashé entre les
    // deux renames), on reprend la migration depuis ce fichier. Les INSERT OR
    // IGNORE rendent l'opération idempotente.
    let source = if migrating_path.exists() {
        migrating_path.clone()
    } else {
        match std::fs::rename(&jsonl_path, &migrating_path) {
            Ok(()) => migrating_path.clone(),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
        }
    };

    let content = match std::fs::read_to_string(&source) {
        Ok(c) => c,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    let tx = conn.unchecked_transaction().map_err(io::Error::other)?;

    for line in content.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Ok(item) = serde_json::from_str::<Interception>(line) {
            insert_one(&tx, &item)?;
        }
    }

    tx.commit().map_err(io::Error::other)?;

    // Archivage final — ignorer NotFound : deux processus en crash-recovery
    // peuvent tous deux arriver ici ; le second rename échoue sans dommage.
    if let Err(e) = std::fs::rename(&source, &migrated_path) {
        if e.kind() != io::ErrorKind::NotFound {
            return Err(e);
        }
    }

    Ok(())
}

// ── Row mapping ───────────────────────────────────────────────────────────────

fn row_to_interception(row: &Row) -> rusqlite::Result<Interception> {
    let command_family: String = row.get("command_family")?;
    let mode: String = row.get("mode")?;
    let redacted: i32 = row.get("redacted")?;
    let hook_type: String = row.get("hook_type")?;

    Ok(Interception {
        id: row.get("id")?,
        timestamp: row.get("timestamp")?,
        command: row.get("command")?,
        command_family: str_to_enum(&command_family).map_err(|e| {
            rusqlite::Error::InvalidColumnType(3, e.to_string(), rusqlite::types::Type::Text)
        })?,
        git_root: row.get("git_root")?,
        tokens_before: u32::try_from(row.get::<_, i64>("tokens_before")?).unwrap_or(u32::MAX),
        tokens_after: u32::try_from(row.get::<_, i64>("tokens_after")?).unwrap_or(u32::MAX),
        savings_pct: row.get::<_, f64>("savings_pct")? as f32,
        mode: str_to_enum(&mode).map_err(|e| {
            rusqlite::Error::InvalidColumnType(8, e.to_string(), rusqlite::types::Type::Text)
        })?,
        redacted: redacted != 0,
        duration_ms: u32::try_from(row.get::<_, i64>("duration_ms")?).unwrap_or(u32::MAX),
        content_before: row.get("content_before")?,
        content_after: row.get("content_after")?,
        hook_type: str_to_enum(&hook_type).map_err(|e| {
            rusqlite::Error::InvalidColumnType(13, e.to_string(), rusqlite::types::Type::Text)
        })?,
        session_id: row.get("session_id")?,
        agent_id: row.get("agent_id")?,
        agent_type: row.get("agent_type")?,
    })
}

// ── Insert ────────────────────────────────────────────────────────────────────

/// Mask secrets in a free-text column before it is written. Also used by
/// `scrub::scrub_secrets` so rows written by older versions are rewritten with
/// exactly the masking new rows get.
pub(crate) fn masked(text: &str) -> String {
    crate::masking::mask(text).0
}

/// Every write path (`append_to`, `write_to`, the JSONL migration) goes through
/// here, so this is where the free-text columns are masked. The command line and
/// the working directory are tool input that may carry a secret (`curl -H
/// "Authorization: Bearer …"`, `export TOKEN=…`, a path) and never went through
/// the filter pipeline's output masking; the contents are already masked by
/// their callers, but a post-hook outline echoes the file path, so they are
/// masked again here (masking is idempotent). Cost: one pass of the masking
/// patterns over the command, the path and at most 2 × `CONTENT_MAX_CHARS` of
/// content per recorded call; the patterns are compiled once per process and
/// already in use by the output masking on the same path.
fn insert_one(conn: &Connection, i: &Interception) -> io::Result<()> {
    let command = masked(&i.command);
    let git_root = i.git_root.as_deref().map(masked);
    let content_before = i.content_before.as_deref().map(masked);
    let content_after = i.content_after.as_deref().map(masked);
    conn.execute(
        "INSERT OR IGNORE INTO interceptions
         (id, timestamp, command, command_family, git_root,
          tokens_before, tokens_after, savings_pct, mode, redacted,
          duration_ms, content_before, content_after, hook_type,
          session_id, agent_id, agent_type)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17)",
        params![
            i.id,
            i.timestamp,
            command,
            command_family_to_str(&i.command_family),
            git_root,
            i.tokens_before as i64,
            i.tokens_after as i64,
            i.savings_pct as f64,
            filter_mode_to_str(&i.mode),
            i.redacted as i32,
            i.duration_ms as i64,
            content_before,
            content_after,
            hook_type_to_str(&i.hook_type),
            i.session_id,
            i.agent_id,
            i.agent_type,
        ],
    )
    .map_err(io::Error::other)?;
    Ok(())
}

// ── Public API ────────────────────────────────────────────────────────────────

pub fn metrics_path() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("ecotokens").join("metrics.db"))
}

/// Append one Interception to the SQLite store at `path`.
pub fn append_to(path: &Path, interception: &Interception) -> io::Result<()> {
    let conn = open_conn(path)?;
    insert_one(&conn, interception)
}

/// Read all Interceptions from the SQLite store at `path`.
pub fn read_from(path: &Path) -> io::Result<Vec<Interception>> {
    let legacy_jsonl_path = path.with_extension("jsonl");
    let migrating_path = path.with_extension("jsonl.migrating");
    if !path.exists() && !legacy_jsonl_path.exists() && !migrating_path.exists() {
        return Ok(vec![]);
    }
    let conn = open_conn(path)?;
    let mut stmt = conn
        .prepare("SELECT id, timestamp, command, command_family, git_root, tokens_before, tokens_after, savings_pct, mode, redacted, duration_ms, content_before, content_after, hook_type, session_id, agent_id, agent_type FROM interceptions ORDER BY timestamp ASC")
        .map_err(io::Error::other)?;
    let items = stmt
        .query_map([], row_to_interception)
        .map_err(io::Error::other)?
        .filter_map(|r| match r {
            Ok(v) => Some(v),
            Err(e) => {
                eprintln!("ecotokens: metrics deserialization error: {e}");
                None
            }
        })
        .collect();
    Ok(items)
}

/// Append to default metrics path (~/.config/ecotokens/metrics.db).
#[allow(dead_code)]
pub fn append(interception: &Interception) -> io::Result<()> {
    let path = metrics_path()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "cannot resolve config dir"))?;
    append_to(&path, interception)
}

/// Read from default metrics path.
#[allow(dead_code)]
pub fn read_all() -> io::Result<Vec<Interception>> {
    match metrics_path() {
        Some(p) => read_from(&p),
        None => Ok(vec![]),
    }
}

/// Delete exactly the interceptions whose primary key appears in `ids`, in a
/// single transaction. Returns the number of rows actually removed.
///
/// Prefer this over [`write_to`] for pruning. `write_to` deletes every row and
/// re-inserts a caller-supplied snapshot, so any interception appended by a
/// concurrent hook process between the caller's `read_from` and its `write_to`
/// — a window that spans an interactive confirmation prompt in `ecotokens clear`
/// — is silently destroyed. Deleting by primary key only ever removes rows the
/// caller actually selected; rows written concurrently keep their own fresh ids
/// and survive untouched.
pub fn delete_ids(path: &Path, ids: &[String]) -> io::Result<usize> {
    if ids.is_empty() {
        return Ok(0);
    }
    let mut conn = open_conn(path)?;
    let tx = conn.transaction().map_err(io::Error::other)?;
    let mut deleted = 0usize;
    {
        let mut stmt = tx
            .prepare("DELETE FROM interceptions WHERE id = ?1")
            .map_err(io::Error::other)?;
        for id in ids {
            deleted += stmt.execute(params![id]).map_err(io::Error::other)?;
        }
    }
    tx.commit().map_err(io::Error::other)?;
    Ok(deleted)
}

/// Atomically replace all interceptions at `path` with `items`.
///
/// Implemented as a single transaction (DELETE all + INSERT batch) which is
/// equivalent to the previous atomic rename approach.
///
/// Note: this clobbers rows written between the caller's read and this call —
/// see [`delete_ids`] for the concurrency-safe way to prune a subset.
#[allow(dead_code)]
pub fn write_to(path: &Path, items: &[Interception]) -> io::Result<()> {
    let mut conn = open_conn(path)?;
    let tx = conn.transaction().map_err(io::Error::other)?;
    tx.execute("DELETE FROM interceptions", [])
        .map_err(io::Error::other)?;
    for item in items {
        insert_one(&tx, item)?;
    }
    tx.commit().map_err(io::Error::other)
}
