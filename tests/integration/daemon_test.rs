use ecotokens::config::settings::EmbedProvider;
use ecotokens::daemon::watcher::{watch_directory, WatchEvent};
use std::sync::mpsc;
use std::time::Duration;
use tempfile::TempDir;

/// Vérifie qu'un fichier créé pendant le watch génère un événement "re-indexed".
#[test]
fn test_watch_sends_reindexed_event_on_file_change() {
    let dir = TempDir::new().unwrap();
    let index_dir = TempDir::new().unwrap();

    let (event_tx, event_rx) = mpsc::channel::<WatchEvent>();
    let (stop_tx, stop_rx) = mpsc::channel::<()>();

    let watch_path = dir.path().to_path_buf();
    let idx_dir = index_dir.path().to_path_buf();

    let handle = std::thread::spawn(move || {
        watch_directory(
            &watch_path,
            &idx_dir,
            EmbedProvider::None,
            event_tx,
            stop_rx,
        )
    });

    std::thread::sleep(Duration::from_millis(200));

    std::fs::write(dir.path().join("lib.rs"), "pub fn new() {}").unwrap();

    let event = event_rx
        .recv_timeout(Duration::from_secs(4))
        .expect("événement attendu après création de lib.rs");

    // L'événement doit avoir un timestamp non-vide
    assert!(!event.timestamp.is_empty(), "timestamp vide");
    assert_eq!(event.status, "re-indexed", "échec de la réindexation");

    let _ = stop_tx.send(());
    handle
        .join()
        .expect("watcher panicked")
        .expect("watcher failed");
}

/// Vérifie que le watcher s'arrête proprement sur signal stop.
#[test]
fn test_watch_stops_cleanly_on_stop_signal() {
    let dir = TempDir::new().unwrap();
    let index_dir = TempDir::new().unwrap();

    let (event_tx, _event_rx) = mpsc::channel::<WatchEvent>();
    let (stop_tx, stop_rx) = mpsc::channel::<()>();

    let watch_path = dir.path().to_path_buf();
    let idx_dir = index_dir.path().to_path_buf();

    let handle = std::thread::spawn(move || {
        watch_directory(
            &watch_path,
            &idx_dir,
            EmbedProvider::None,
            event_tx,
            stop_rx,
        )
    });

    std::thread::sleep(Duration::from_millis(200));

    // Envoyer le signal d'arrêt
    stop_tx.send(()).unwrap();

    let result = handle.join().expect("le thread watcher a paniqué");
    assert!(
        result.is_ok(),
        "watch_directory a retourné une erreur : {:?}",
        result
    );
}

/// Vérifie que le watcher gère correctement plusieurs fichiers en rafale (debounce).
#[test]
fn test_watch_debounces_rapid_changes() {
    let dir = TempDir::new().unwrap();
    let index_dir = TempDir::new().unwrap();

    let (event_tx, event_rx) = mpsc::channel::<WatchEvent>();
    let (stop_tx, stop_rx) = mpsc::channel::<()>();

    let watch_path = dir.path().to_path_buf();
    let idx_dir = index_dir.path().to_path_buf();

    let handle = std::thread::spawn(move || {
        watch_directory(
            &watch_path,
            &idx_dir,
            EmbedProvider::None,
            event_tx,
            stop_rx,
        )
    });

    std::thread::sleep(Duration::from_millis(200));

    // Écrire rapidement plusieurs fois dans le même fichier
    let file = dir.path().join("rapid.rs");
    for i in 0..5 {
        std::fs::write(&file, format!("fn v{i}() {{}}")).unwrap();
        std::thread::sleep(Duration::from_millis(10));
    }

    // Les cinq écritures dans la fenêtre de debounce doivent donner un seul événement.
    let event = event_rx
        .recv_timeout(Duration::from_secs(4))
        .expect("au moins un événement attendu");

    assert_eq!(event.status, "re-indexed", "échec de la réindexation");
    assert_eq!(event.path, file);
    assert!(
        matches!(
            event_rx.recv_timeout(Duration::from_millis(900)),
            Err(mpsc::RecvTimeoutError::Timeout)
        ),
        "les écritures rapprochées doivent être regroupées en un événement"
    );

    let _ = stop_tx.send(());
    handle
        .join()
        .expect("watcher panicked")
        .expect("watcher failed");
}

/// SIGTERM (`watch --stop`, session end, systemd) stops the watcher through its
/// own loops instead of killing it, so it exits normally rather than by signal.
#[cfg(unix)]
#[test]
fn watch_exits_normally_on_sigterm() {
    use std::os::unix::process::ExitStatusExt;
    use std::process::{Command, Stdio};
    use std::time::Instant;

    let src = TempDir::new().unwrap();
    let idx = TempDir::new().unwrap();
    let config_home = TempDir::new().unwrap();
    std::fs::create_dir_all(config_home.path().join("ecotokens")).unwrap();
    std::fs::write(
        config_home.path().join("ecotokens/config.json"),
        r#"{"embed_provider":{"type":"none"}}"#,
    )
    .unwrap();
    std::fs::write(src.path().join("lib.rs"), "pub fn hello() {}\n").unwrap();

    // Piped stdout: the non-interactive mode a background watcher runs in.
    let mut child = Command::new(env!("CARGO_BIN_EXE_ecotokens"))
        .args(["watch", "--path"])
        .arg(src.path())
        .arg("--index-dir")
        .arg(idx.path())
        .env("XDG_CONFIG_HOME", config_home.path())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    // Wait for the initial indexing run to save its timestamps.
    let deadline = Instant::now() + Duration::from_secs(60);
    while !idx.path().join("file_timestamps.json").exists() {
        assert!(Instant::now() < deadline, "initial indexing never finished");
        std::thread::sleep(Duration::from_millis(50));
    }

    let killed = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .unwrap();
    assert!(killed.success());

    let deadline = Instant::now() + Duration::from_secs(10);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            panic!("watcher still running 10 s after SIGTERM");
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(status.signal(), None, "watcher killed by the signal");
    assert!(status.success(), "{status:?}");
}
