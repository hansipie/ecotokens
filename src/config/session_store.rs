use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

/// State for one watched directory: number of active agent sessions + watcher PID.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct WatcherEntry {
    /// Total number of sessions using this watcher: the identified ones in
    /// `owners` plus anonymous ones (no identity, or counted by an older version).
    pub sessions: u32,
    pub watcher_pid: Option<u32>,
    pub log_file: Option<String>,
    pub started_at: Option<String>,
    /// Identified sessions, by [`SessionIdentity::key`]. A session opened twice
    /// (resume, `/clear`, compaction) is counted once, and one whose owner
    /// process has exited is dropped by [`SessionStore::prune_dead_owners`].
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub owners: BTreeMap<String, Option<SessionOwner>>,
}

impl WatcherEntry {
    /// Sessions counted without an identity, which nothing can verify.
    pub fn anonymous_sessions(&self) -> u32 {
        self.sessions.saturating_sub(self.owners.len() as u32)
    }
}

/// The agent process (Claude Code, Pi, Hermes...) that hosts a session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionOwner {
    pub pid: u32,
    /// Start time of the process in clock ticks since boot (Linux), so that a
    /// recycled PID is not mistaken for the original owner.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_ticks: Option<u64>,
}

impl SessionOwner {
    /// The agent process that ran the current hook: the nearest ancestor that
    /// is not a shell or a launcher wrapper. `None` when it cannot be told
    /// (no `/proc`), so the session stays anonymous rather than tied to a
    /// short-lived shell that would make it look dead at once.
    pub fn detect() -> Option<Self> {
        #[cfg(target_os = "linux")]
        {
            let pid = find_owner_pid(std::os::unix::process::parent_id(), |pid| {
                let comm = std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()?;
                Some((comm.trim().to_string(), proc_stat_field(pid, 4)? as u32))
            })?;
            Some(Self {
                pid,
                start_ticks: process_start_ticks(pid),
            })
        }
        #[cfg(not(target_os = "linux"))]
        {
            None
        }
    }

    pub fn is_alive(&self) -> bool {
        if !is_pid_running(self.pid) {
            return false;
        }
        match self.start_ticks {
            Some(expected) => process_start_ticks(self.pid).map_or(true, |t| t == expected),
            None => true,
        }
    }
}

/// Processes that sit between an agent and the hook command it runs.
const WRAPPER_COMMS: &[&str] = &[
    "sh", "bash", "dash", "zsh", "fish", "ksh", "mksh", "env", "timeout", "nice", "nohup",
    "setsid", "stdbuf",
];

/// Walk up from `start` past shells and wrappers to the first real process.
/// `lookup` gives a PID's command name and parent PID. Returns `None` on
/// reaching init or the user's systemd manager, which own no session.
pub fn find_owner_pid(start: u32, lookup: impl Fn(u32) -> Option<(String, u32)>) -> Option<u32> {
    let mut pid = start;
    for _ in 0..16 {
        if pid <= 1 {
            return None;
        }
        let (comm, parent) = lookup(pid)?;
        if comm == "systemd" {
            return None;
        }
        if !WRAPPER_COMMS.contains(&comm.as_str()) {
            return Some(pid);
        }
        pid = parent;
    }
    None
}

/// How a hook invocation identifies its session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionIdentity {
    pub key: String,
    pub owner: Option<SessionOwner>,
}

impl SessionIdentity {
    /// Prefer the owner process: an agent process hosts one session at a time,
    /// and its liveness can be checked. Fall back to the harness session id.
    pub fn new(owner: Option<SessionOwner>, session_id: Option<&str>) -> Option<Self> {
        if let Some(owner) = owner {
            let key = match owner.start_ticks {
                Some(t) => format!("pid:{}:{t}", owner.pid),
                None => format!("pid:{}", owner.pid),
            };
            return Some(Self {
                key,
                owner: Some(owner),
            });
        }
        let id = session_id.map(str::trim).filter(|s| !s.is_empty())?;
        Some(Self {
            key: format!("sid:{id}"),
            owner: None,
        })
    }

    /// True when the key is the owner process, which outlives a `/clear`.
    pub fn is_process_bound(&self) -> bool {
        self.owner.is_some()
    }
}

/// Registry of per-path watchers and session counts.
/// Persisted to `~/.config/ecotokens/sessions.json`.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SessionStore(pub HashMap<String, WatcherEntry>);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionWatchDecision {
    pub watch_path: String,
    pub needs_watcher: bool,
    pub reused_existing_watcher: bool,
}

impl SessionStore {
    fn path() -> Option<PathBuf> {
        dirs::config_dir().map(|d| d.join("ecotokens").join("sessions.json"))
    }

    pub fn load() -> Self {
        let Some(path) = Self::path() else {
            return Self::default();
        };
        let Ok(data) = std::fs::read_to_string(&path) else {
            return Self::default();
        };
        serde_json::from_str(&data).unwrap_or_default()
    }

    pub fn save(&self) -> std::io::Result<()> {
        let path = Self::path().ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::NotFound, "cannot resolve config dir")
        })?;
        super::atomic_write(&path, serde_json::to_string_pretty(&self.0).unwrap())
    }

    /// Remove stale entries: any entry whose watcher PID is dead or absent is dropped,
    /// because a session count without a live watcher is unrecoverable.
    pub fn cleanup_dead(&mut self) {
        self.0.retain(|_, e| match e.watcher_pid {
            Some(pid) => is_pid_running(pid),
            // No watcher PID yet: if sessions are still counted we are in the
            // increment() → register_watcher() window, so keep the entry rather
            // than racing away a live session and losing its count permanently.
            None => e.sessions > 0,
        });
    }

    /// Increment session count for `path`.
    /// Returns `true` if a watcher needs to be started (none running for this path).
    pub fn increment(&mut self, path: &str) -> bool {
        let entry = self.0.entry(path.to_string()).or_default();
        entry.sessions += 1;
        entry
            .watcher_pid
            .map(|pid| !is_pid_running(pid))
            .unwrap_or(true)
    }

    fn resolve_watch_path<'a>(&'a self, path: &'a str) -> &'a str {
        let candidate = Path::new(path);
        self.0
            .iter()
            .filter(|(stored_path, entry)| {
                (entry.sessions > 0 || entry.watcher_pid.is_some())
                    && candidate.starts_with(Path::new(stored_path))
            })
            .map(|(stored_path, entry)| {
                let is_live = entry.watcher_pid.map(is_pid_running).unwrap_or(false);
                let depth = Path::new(stored_path).components().count();
                (stored_path.as_str(), is_live, depth)
            })
            .max_by_key(|(_, is_live, depth)| (*is_live, *depth))
            .map(|(stored_path, _, _)| stored_path)
            .unwrap_or(path)
    }

    /// Count a session opening in `path`. A session already counted under the
    /// same identity (resume, `/clear`, compaction) is not counted again.
    pub fn open_session(
        &mut self,
        path: &str,
        identity: Option<&SessionIdentity>,
    ) -> SessionWatchDecision {
        let watch_path = self.resolve_watch_path(path).to_string();
        let reused_existing_watcher = watch_path != path
            && self
                .0
                .get(&watch_path)
                .and_then(|entry| entry.watcher_pid)
                .map(is_pid_running)
                .unwrap_or(false);
        let already_counted = identity.is_some_and(|id| {
            self.0
                .get(&watch_path)
                .is_some_and(|e| e.owners.contains_key(&id.key))
        });
        let needs_watcher = if already_counted {
            self.0[&watch_path]
                .watcher_pid
                .map(|pid| !is_pid_running(pid))
                .unwrap_or(true)
        } else {
            let needs = self.increment(&watch_path);
            if let Some(id) = identity {
                if let Some(entry) = self.0.get_mut(&watch_path) {
                    entry.owners.insert(id.key.clone(), id.owner.clone());
                }
            }
            needs
        };

        SessionWatchDecision {
            watch_path,
            needs_watcher,
            reused_existing_watcher,
        }
    }

    /// Decrement session count for `path`.
    /// Returns `Some(pid)` if the watcher should be stopped (last session closed).
    pub fn decrement(&mut self, path: &str) -> Option<u32> {
        let entry = self.0.get_mut(path)?;
        if entry.sessions > 0 {
            entry.sessions -= 1;
        }
        if entry.sessions == 0 {
            let pid = entry.watcher_pid.take();
            self.0.remove(path);
            return pid;
        }
        None
    }

    /// Count a session closing in `path`. An identified session releases only
    /// its own count; an unknown or missing identity releases an anonymous one,
    /// never another identified session's. Returns the watcher PID to stop when
    /// the last session closed.
    pub fn close_session(&mut self, path: &str, identity: Option<&SessionIdentity>) -> Option<u32> {
        let watch_path = self.resolve_watch_path(path).to_string();
        let entry = self.0.get_mut(&watch_path)?;
        let own = identity.is_some_and(|id| entry.owners.remove(&id.key).is_some());
        if !own && entry.anonymous_sessions() == 0 {
            return None;
        }
        self.decrement(&watch_path)
    }

    /// Drop identified sessions whose owner process has exited (an agent that
    /// crashed or was closed without its end hook). Returns `(path, pid)` for
    /// each watcher whose last session was dropped: the caller stops it. A
    /// watcher that had no session to begin with (started by hand) is kept.
    pub fn prune_dead_owners(&mut self) -> Vec<(String, u32)> {
        let mut emptied = Vec::new();
        for (path, entry) in self.0.iter_mut() {
            let before = entry.owners.len();
            entry
                .owners
                .retain(|_, owner| owner.as_ref().map_or(true, SessionOwner::is_alive));
            let dropped = (before - entry.owners.len()) as u32;
            if dropped == 0 {
                continue;
            }
            entry.sessions = entry.sessions.saturating_sub(dropped);
            if entry.sessions == 0 {
                emptied.push(path.clone());
            }
        }
        let mut stopped = Vec::new();
        for path in emptied {
            if let Some(entry) = self.0.remove(&path) {
                if let Some(ref log) = entry.log_file {
                    let _ = std::fs::remove_file(log);
                }
                if let Some(pid) = entry.watcher_pid {
                    stopped.push((path, pid));
                }
            }
        }
        stopped
    }

    /// Register the watcher process after it starts.
    pub fn register_watcher(&mut self, path: &str, pid: u32, log_file: Option<String>) {
        let entry = self.0.entry(path.to_string()).or_default();
        entry.watcher_pid = Some(pid);
        entry.log_file = log_file;
        entry.started_at = Some(chrono::Utc::now().to_rfc3339());
    }

    /// Return the log file path for a watched directory, if any.
    pub fn log_file_for(&self, path: &str) -> Option<String> {
        self.0.get(path)?.log_file.clone()
    }

    /// Clear the watcher PID for a path (called when the watcher exits).
    /// Deletes the log file and removes the entry if no sessions reference it.
    pub fn clear_watcher(&mut self, path: &str) {
        if let Some(entry) = self.0.get_mut(path) {
            if let Some(ref log) = entry.log_file {
                let _ = std::fs::remove_file(log);
            }
            entry.watcher_pid = None;
            entry.log_file = None;
            if entry.sessions == 0 {
                self.0.remove(path);
            }
        }
    }

    /// Stop watcher for a specific path. Returns its PID if one was running.
    pub fn stop_watcher(&mut self, path: &str) -> Option<u32> {
        let entry = self.0.get_mut(path)?;
        if let Some(ref log) = entry.log_file {
            let _ = std::fs::remove_file(log);
        }
        let pid = entry.watcher_pid.take()?;
        entry.sessions = 0;
        self.0.remove(path);
        Some(pid)
    }

    /// Stop all watchers. Returns the list of PIDs to kill.
    pub fn stop_all(&mut self) -> Vec<u32> {
        for entry in self.0.values() {
            if let Some(ref log) = entry.log_file {
                let _ = std::fs::remove_file(log);
            }
        }
        let pids: Vec<u32> = self
            .0
            .values_mut()
            .filter_map(|e| e.watcher_pid.take())
            .collect();
        self.0.clear();
        pids
    }
}

/// Why auto-watch must not start a watcher for a session in `cwd`, or `None`
/// when it may. Auto-watch only covers projects: it refuses the home
/// directory itself, any hidden directory under it (`~/.config`, `~/.hermes`,
/// ... hold application state and caches that change constantly), and any
/// directory that is not inside a git repository.
pub fn auto_watch_refusal(cwd: &Path, home: Option<&Path>) -> Option<&'static str> {
    if let Some(home) = home {
        if cwd == home {
            return Some("the home directory is not a project");
        }
        if let Ok(rel) = cwd.strip_prefix(home) {
            let hidden = rel
                .components()
                .next()
                .and_then(|c| c.as_os_str().to_str())
                .is_some_and(|name| name.starts_with('.'));
            if hidden {
                return Some("hidden directories under home are not projects");
            }
        }
    }
    if !cwd.ancestors().any(|dir| dir.join(".git").exists()) {
        return Some("not inside a git repository");
    }
    None
}

/// Field `n` (1-based, as in `proc(5)`) of `/proc/<pid>/stat`, for the numeric
/// fields after the command name.
#[cfg(target_os = "linux")]
fn proc_stat_field(pid: u32, n: usize) -> Option<u64> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    parse_stat_field(&stat, n)
}

/// Parse field `n` (1-based, `n >= 3`) of a `/proc/<pid>/stat` line. The
/// command name may hold spaces and parentheses, so count from the last ')'.
pub fn parse_stat_field(stat: &str, n: usize) -> Option<u64> {
    let (_, rest) = stat.rsplit_once(')')?;
    rest.split_whitespace().nth(n.checked_sub(3)?)?.parse().ok()
}

/// Start time of `pid` in clock ticks since boot (`/proc/<pid>/stat` field 22).
pub fn process_start_ticks(pid: u32) -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        proc_stat_field(pid, 22)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = pid;
        None
    }
}

pub fn is_pid_running(pid: u32) -> bool {
    #[cfg(target_os = "linux")]
    {
        // /proc/<pid> exists for zombie (reaped-but-not-waited) processes too, so
        // check the process state and treat a zombie ('Z') as not running.
        let stat = std::path::Path::new("/proc")
            .join(pid.to_string())
            .join("stat");
        match std::fs::read_to_string(&stat) {
            // Format: `pid (comm) state ...` — the state char follows the ')'.
            Ok(contents) => contents
                .rsplit_once(')')
                .and_then(|(_, rest)| rest.split_whitespace().next())
                .map(|state| state != "Z")
                .unwrap_or(true),
            Err(_) => false,
        }
    }
    #[cfg(all(unix, not(target_os = "linux")))]
    {
        std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .status()
            .map_or(true, |s| s.success())
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
        true
    }
}
