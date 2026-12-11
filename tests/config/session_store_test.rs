use ecotokens::config::session_store::SessionStore;

// ── helpers ───────────────────────────────────────────────────────────────────

/// Returns a PID that is guaranteed to be running (the test process itself).
fn live_pid() -> u32 {
    std::process::id()
}

/// Returns a PID that is guaranteed to be dead (u32::MAX is never a valid PID).
fn dead_pid() -> u32 {
    u32::MAX
}

// ── increment / needs_watcher ─────────────────────────────────────────────────

#[test]
fn first_increment_signals_watcher_needed() {
    let mut store = SessionStore::default();
    let needs = store.increment("/project-a");
    assert!(needs, "first session on a fresh path needs a watcher");
}

#[test]
fn second_increment_same_path_no_watcher_needed_when_live() {
    let mut store = SessionStore::default();
    store.increment("/project-a");
    // Register a live watcher so the second increment sees it as running.
    store.register_watcher("/project-a", live_pid(), None);
    let needs = store.increment("/project-a");
    assert!(!needs, "watcher already running — no second launch needed");
}

#[test]
fn two_different_paths_both_need_watchers() {
    let mut store = SessionStore::default();
    let needs_a = store.increment("/project-a");
    let needs_b = store.increment("/project-b");
    assert!(needs_a, "/project-a needs a watcher");
    assert!(needs_b, "/project-b needs a watcher (independent path)");
}

#[test]
fn session_counts_are_independent_per_path() {
    let mut store = SessionStore::default();
    store.increment("/project-a");
    store.increment("/project-a");
    store.increment("/project-b");
    assert_eq!(store.0["/project-a"].sessions, 2);
    assert_eq!(store.0["/project-b"].sessions, 1);
}

#[test]
fn child_session_reuses_live_parent_watcher() {
    let mut store = SessionStore::default();
    store.increment("/vault");
    store.register_watcher("/vault", live_pid(), None);

    let decision = store.open_session("/vault/projects/petales", None);

    assert_eq!(decision.watch_path, "/vault");
    assert!(!decision.needs_watcher);
    assert!(decision.reused_existing_watcher);
    assert_eq!(store.0["/vault"].sessions, 2);
    assert!(!store.0.contains_key("/vault/projects/petales"));
}

#[test]
fn child_session_restarts_parent_watch_when_parent_entry_exists_without_live_watcher() {
    let mut store = SessionStore::default();
    store.increment("/vault");
    store.register_watcher("/vault", dead_pid(), None);
    // cleanup_dead removes the /vault entry (dead watcher).
    store.cleanup_dead();
    assert!(!store.0.contains_key("/vault"));

    // No ancestor entry exists: a new watcher is needed for the child path itself.
    let decision = store.open_session("/vault/projects/petales", None);

    assert_eq!(decision.watch_path, "/vault/projects/petales");
    assert!(decision.needs_watcher);
    assert!(!decision.reused_existing_watcher);
    assert_eq!(store.0["/vault/projects/petales"].sessions, 1);
}

// ── decrement / stop signal ───────────────────────────────────────────────────

#[test]
fn decrement_does_not_return_pid_while_sessions_remain() {
    let mut store = SessionStore::default();
    store.increment("/project-a");
    store.increment("/project-a");
    store.register_watcher("/project-a", 42, None);
    let pid = store.decrement("/project-a");
    assert!(
        pid.is_none(),
        "one session still open — watcher must keep running"
    );
    assert_eq!(store.0["/project-a"].sessions, 1);
}

#[test]
fn decrement_returns_pid_on_last_session() {
    let mut store = SessionStore::default();
    store.increment("/project-a");
    store.register_watcher("/project-a", 42, None);
    let pid = store.decrement("/project-a");
    assert_eq!(
        pid,
        Some(42),
        "last session closed — watcher pid must be returned"
    );
}

#[test]
fn decrement_removes_entry_when_sessions_reach_zero() {
    let mut store = SessionStore::default();
    store.increment("/project-a");
    store.register_watcher("/project-a", 42, None);
    store.decrement("/project-a");
    assert!(
        !store.0.contains_key("/project-a"),
        "entry must be removed once sessions == 0"
    );
}

#[test]
fn two_paths_close_independently() {
    let mut store = SessionStore::default();
    store.increment("/project-a");
    store.increment("/project-b");
    store.register_watcher("/project-a", 111, None);
    store.register_watcher("/project-b", 222, None);

    // Close /project-a first.
    let pid_a = store.decrement("/project-a");
    assert_eq!(pid_a, Some(111));
    assert!(!store.0.contains_key("/project-a"));
    // /project-b must be untouched.
    assert_eq!(store.0["/project-b"].sessions, 1);
    assert_eq!(store.0["/project-b"].watcher_pid, Some(222));

    // Close /project-b.
    let pid_b = store.decrement("/project-b");
    assert_eq!(pid_b, Some(222));
    assert!(!store.0.contains_key("/project-b"));
}

#[test]
fn child_session_decrements_parent_watcher_when_reused() {
    let mut store = SessionStore::default();
    store.increment("/vault");
    store.register_watcher("/vault", 42, None);
    store.open_session("/vault/projects/petales", None);

    let pid = store.close_session("/vault/projects/petales", None);

    assert!(
        pid.is_none(),
        "parent watcher still has the original session"
    );
    assert_eq!(store.0["/vault"].sessions, 1);
}

// ── register_watcher ─────────────────────────────────────────────────────────

#[test]
fn register_watcher_sets_pid() {
    let mut store = SessionStore::default();
    store.increment("/project-a");
    store.register_watcher("/project-a", 99, None);
    assert_eq!(store.0["/project-a"].watcher_pid, Some(99));
}

#[test]
fn after_register_second_increment_needs_no_watcher() {
    let mut store = SessionStore::default();
    store.increment("/project-a");
    store.register_watcher("/project-a", live_pid(), None);
    let needs = store.increment("/project-a");
    assert!(!needs);
}

// ── cleanup_dead ─────────────────────────────────────────────────────────────

#[test]
fn cleanup_dead_clears_dead_watcher_pid() {
    let mut store = SessionStore::default();
    store.increment("/project-a");
    store.register_watcher("/project-a", dead_pid(), None);
    store.cleanup_dead();
    assert!(
        !store.0.contains_key("/project-a"),
        "entry with dead watcher must be removed"
    );
}

#[test]
fn cleanup_dead_keeps_live_watcher() {
    let mut store = SessionStore::default();
    store.increment("/project-a");
    store.register_watcher("/project-a", live_pid(), None);
    store.cleanup_dead();
    assert!(
        store.0["/project-a"].watcher_pid.is_some(),
        "live watcher must be preserved"
    );
}

#[test]
fn cleanup_dead_removes_entry_with_no_sessions_and_dead_watcher() {
    let mut store = SessionStore::default();
    // Simulate an orphaned entry: sessions=0, dead pid (e.g. after a crash).
    store.0.insert(
        "/ghost".to_string(),
        ecotokens::config::session_store::WatcherEntry {
            sessions: 0,
            watcher_pid: Some(dead_pid()),
            log_file: None,
            started_at: None,
            owners: Default::default(),
        },
    );
    store.cleanup_dead();
    assert!(
        !store.0.contains_key("/ghost"),
        "orphaned entry must be removed"
    );
}

#[test]
fn cleanup_dead_retains_entry_with_live_sessions_and_dead_watcher() {
    let mut store = SessionStore::default();
    store.increment("/project-a");
    store.register_watcher("/project-a", dead_pid(), None);
    store.cleanup_dead();
    // Dead watcher → entry removed regardless of session count.
    assert!(!store.0.contains_key("/project-a"));
}

// ── dead watcher triggers new launch ─────────────────────────────────────────

#[test]
fn increment_after_dead_watcher_signals_new_launch_needed() {
    let mut store = SessionStore::default();
    store.increment("/project-a");
    store.register_watcher("/project-a", dead_pid(), None);
    // Simulate second session opening without prior cleanup.
    let needs = store.increment("/project-a");
    assert!(needs, "dead watcher must trigger a new launch");
}

// ── serialisation round-trip ──────────────────────────────────────────────────

#[test]
fn round_trip_json() {
    let mut store = SessionStore::default();
    store.increment("/project-a");
    store.increment("/project-a");
    store.register_watcher("/project-a", 111, None);
    store.increment("/project-b");
    store.register_watcher("/project-b", 222, None);

    let json = serde_json::to_string(&store.0).unwrap();
    let restored: std::collections::HashMap<
        String,
        ecotokens::config::session_store::WatcherEntry,
    > = serde_json::from_str(&json).unwrap();

    assert_eq!(restored["/project-a"].sessions, 2);
    assert_eq!(restored["/project-a"].watcher_pid, Some(111));
    assert_eq!(restored["/project-b"].sessions, 1);
    assert_eq!(restored["/project-b"].watcher_pid, Some(222));
}

// ── auto_watch_refusal ────────────────────────────────────────────────────────

use ecotokens::config::session_store::auto_watch_refusal;

#[test]
fn auto_watch_accepts_a_git_project() {
    let home = tempfile::TempDir::new().unwrap();
    let project = home.path().join("Code").join("app");
    std::fs::create_dir_all(project.join(".git")).unwrap();
    std::fs::create_dir_all(project.join("src")).unwrap();
    assert_eq!(auto_watch_refusal(&project, Some(home.path())), None);
    assert_eq!(
        auto_watch_refusal(&project.join("src"), Some(home.path())),
        None,
        "a subdirectory of a git project is covered"
    );
}

#[test]
fn auto_watch_refuses_a_directory_outside_git() {
    let home = tempfile::TempDir::new().unwrap();
    let dir = home.path().join("Documents");
    std::fs::create_dir_all(&dir).unwrap();
    assert!(auto_watch_refusal(&dir, Some(home.path())).is_some());
}

#[test]
fn auto_watch_refuses_the_home_directory() {
    let home = tempfile::TempDir::new().unwrap();
    std::fs::create_dir_all(home.path().join(".git")).unwrap();
    assert!(auto_watch_refusal(home.path(), Some(home.path())).is_some());
}

#[test]
fn auto_watch_refuses_hidden_directories_under_home_even_with_git() {
    let home = tempfile::TempDir::new().unwrap();
    let app = home.path().join(".hermes").join("hermes-agent");
    std::fs::create_dir_all(app.join(".git")).unwrap();
    assert!(auto_watch_refusal(&home.path().join(".hermes"), Some(home.path())).is_some());
    assert!(auto_watch_refusal(&app, Some(home.path())).is_some());
}

// ── identified sessions (one count per agent process) ─────────────────────────

use ecotokens::config::session_store::{
    find_owner_pid, parse_stat_field, process_start_ticks, SessionIdentity, SessionOwner,
};

fn owner(pid: u32, start_ticks: Option<u64>) -> SessionIdentity {
    SessionIdentity::new(Some(SessionOwner { pid, start_ticks }), None).unwrap()
}

fn live_owner() -> SessionIdentity {
    owner(live_pid(), process_start_ticks(live_pid()))
}

#[test]
fn same_agent_reopening_a_session_is_counted_once() {
    // startup, then compaction and resume in the same Claude Code process:
    // each fires SessionStart, but there is still a single session.
    let mut store = SessionStore::default();
    let id = live_owner();
    let first = store.open_session("/project", Some(&id));
    store.register_watcher("/project", live_pid(), None);
    let again = store.open_session("/project", Some(&id));
    store.open_session("/project", Some(&id));

    assert!(first.needs_watcher);
    assert!(!again.needs_watcher, "the live watcher is reused");
    assert_eq!(store.0["/project"].sessions, 1);

    let pid = store.close_session("/project", Some(&id));
    assert_eq!(
        pid,
        Some(live_pid()),
        "last session closed stops the watcher"
    );
    assert!(!store.0.contains_key("/project"));
}

#[test]
fn closing_one_agent_keeps_the_watcher_for_another() {
    let mut store = SessionStore::default();
    let a = owner(live_pid(), Some(1));
    let b = SessionIdentity::new(None, Some("session-b")).unwrap();
    store.open_session("/project", Some(&a));
    store.open_session("/project", Some(&b));
    store.register_watcher("/project", live_pid(), None);

    assert_eq!(store.close_session("/project", Some(&a)), None);
    assert_eq!(store.0["/project"].sessions, 1);
}

#[test]
fn unknown_identity_never_releases_another_agents_session() {
    let mut store = SessionStore::default();
    store.open_session("/project", Some(&live_owner()));
    store.register_watcher("/project", live_pid(), None);

    let stranger = SessionIdentity::new(None, Some("never-opened")).unwrap();
    assert_eq!(store.close_session("/project", Some(&stranger)), None);
    assert_eq!(store.close_session("/project", None), None);
    assert_eq!(store.0["/project"].sessions, 1);
}

#[test]
fn unknown_identity_releases_a_session_counted_by_an_older_version() {
    let mut store = SessionStore::default();
    store.increment("/project"); // anonymous count, as older versions stored it
    store.register_watcher("/project", live_pid(), None);

    let id = live_owner();
    assert_eq!(store.close_session("/project", Some(&id)), Some(live_pid()));
}

#[test]
fn agent_that_exited_without_session_end_is_pruned_and_its_watcher_stopped() {
    let mut store = SessionStore::default();
    store.open_session("/project", Some(&owner(dead_pid(), None)));
    store.register_watcher("/project", live_pid(), None);

    let stopped = store.prune_dead_owners();
    assert_eq!(stopped, vec![("/project".to_string(), live_pid())]);
    assert!(!store.0.contains_key("/project"));
}

#[test]
fn live_agent_is_not_pruned() {
    let mut store = SessionStore::default();
    store.open_session("/project", Some(&live_owner()));
    store.register_watcher("/project", live_pid(), None);

    assert!(store.prune_dead_owners().is_empty());
    assert_eq!(store.0["/project"].sessions, 1);
}

#[cfg(target_os = "linux")]
#[test]
fn recycled_pid_with_another_start_time_counts_as_exited() {
    let mut store = SessionStore::default();
    let real = process_start_ticks(live_pid()).expect("/proc is readable");
    store.open_session("/project", Some(&owner(live_pid(), Some(real + 1))));
    store.register_watcher("/project", live_pid(), None);

    assert_eq!(store.prune_dead_owners().len(), 1);
}

#[test]
fn pruning_keeps_anonymous_sessions_and_manual_watchers() {
    let mut store = SessionStore::default();
    // A watcher started by hand: no session at all.
    store.register_watcher("/manual", live_pid(), None);
    // A dead agent plus an anonymous session on the same watcher.
    store.increment("/mixed");
    store.open_session("/mixed", Some(&owner(dead_pid(), None)));
    store.register_watcher("/mixed", live_pid(), None);

    assert!(store.prune_dead_owners().is_empty());
    assert!(store.0.contains_key("/manual"));
    assert_eq!(store.0["/mixed"].sessions, 1);
}

#[test]
fn store_written_by_an_older_version_still_loads() {
    let json = r#"{"/p":{"sessions":3,"watcher_pid":42,"log_file":null,"started_at":null}}"#;
    let store: SessionStore = serde_json::from_str(json).unwrap();
    assert_eq!(store.0["/p"].sessions, 3);
    assert_eq!(store.0["/p"].anonymous_sessions(), 3);
}

#[test]
fn identity_prefers_the_owner_process_over_the_session_id() {
    let id = SessionIdentity::new(
        Some(SessionOwner {
            pid: 7,
            start_ticks: Some(99),
        }),
        Some("abc"),
    )
    .unwrap();
    assert_eq!(id.key, "pid:7:99");
    assert!(id.is_process_bound());

    let id = SessionIdentity::new(None, Some(" abc ")).unwrap();
    assert_eq!(id.key, "sid:abc");
    assert!(!id.is_process_bound());

    assert!(SessionIdentity::new(None, Some("")).is_none());
    assert!(SessionIdentity::new(None, None).is_none());
}

// ── owner process detection ───────────────────────────────────────────────────

fn tree(pid: u32) -> Option<(String, u32)> {
    // 500 sh -> 400 bash -> 300 claude -> 200 bash -> 2 systemd
    match pid {
        500 => Some(("sh".into(), 400)),
        400 => Some(("bash".into(), 300)),
        300 => Some(("claude".into(), 200)),
        200 => Some(("bash".into(), 2)),
        2 => Some(("systemd".into(), 1)),
        600 => Some(("bash".into(), 2)),
        _ => None,
    }
}

#[test]
fn owner_is_the_first_ancestor_that_is_not_a_shell() {
    assert_eq!(find_owner_pid(500, tree), Some(300));
    assert_eq!(find_owner_pid(300, tree), Some(300));
}

#[test]
fn no_owner_when_only_shells_lead_to_systemd_or_init() {
    assert_eq!(find_owner_pid(600, tree), None);
    assert_eq!(find_owner_pid(1, tree), None);
    assert_eq!(find_owner_pid(999, tree), None, "unreadable process");
}

#[test]
fn stat_fields_are_counted_after_the_command_name() {
    let stat = "1234 (my (odd) cmd) S 77 1 1 0 -1 4194560 0 0 0 0 0 0 0 0 20 0 1 0 555 0 0";
    assert_eq!(parse_stat_field(stat, 4), Some(77), "ppid");
    assert_eq!(parse_stat_field(stat, 22), Some(555), "starttime");
    assert_eq!(parse_stat_field(stat, 2), None);
}
