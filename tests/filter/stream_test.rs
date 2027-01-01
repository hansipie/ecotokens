//! Streaming runner for long-running commands (issue #89).

use std::io::Write;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use ecotokens::filter::stream::{
    heartbeat_message, is_error_line, run_streaming, Progress, Sink, StderrMasker,
    REDACTED_KEY_BLOCK,
};
use ecotokens::masking;

/// A sink whose bytes the test can read back while the command still runs.
#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl Write for Captured {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Captured {
    fn sink(&self) -> Sink {
        Arc::new(Mutex::new(Box::new(self.clone())))
    }
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
    }
}

fn sh(script: &str) -> Command {
    let mut c = Command::new("sh");
    c.args(["-c", script]);
    c
}

fn mask_all(masker: &mut StderrMasker, lines: &[&str]) -> String {
    let mut out = String::new();
    for line in lines {
        if let Some(t) = masker.push_line(line) {
            out.push_str(&t);
        }
    }
    if let Some(t) = masker.finish() {
        out.push_str(&t);
    }
    out
}

const KEY_BODY: &str = "MIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcwggSjAgEAAoIBAQC7";

// ── StderrMasker ────────────────────────────────────────────────────────────

#[test]
fn plain_stderr_lines_are_released_immediately() {
    let mut m = StderrMasker::default();
    assert_eq!(
        m.push_line("warning: unused variable\n").as_deref(),
        Some("warning: unused variable\n")
    );
    assert_eq!(m.finish(), None);
}

#[test]
fn private_key_block_is_masked_as_a_whole() {
    let lines = [
        "before\n",
        "-----BEGIN RSA PRIVATE KEY-----\n",
        &format!("{KEY_BODY}\n"),
        "-----END RSA PRIVATE KEY-----\n",
        "after\n",
    ];
    let mut m = StderrMasker::default();
    let streamed = mask_all(&mut m, &lines);
    assert!(!streamed.contains(KEY_BODY), "key body leaked: {streamed}");
    // Same result as masking the whole stream at the end, as before.
    let (whole, _) = masking::mask(&lines.concat());
    assert_eq!(streamed, whole);
}

#[test]
fn private_key_block_is_held_until_its_end() {
    let mut m = StderrMasker::default();
    assert_eq!(m.push_line("-----BEGIN EC PRIVATE KEY-----\n"), None);
    assert_eq!(m.push_line(&format!("{KEY_BODY}\n")), None);
    let out = m.push_line("-----END EC PRIVATE KEY-----\n").unwrap();
    assert_eq!(out, "[PRIVATE_KEY]\n");
}

#[test]
fn pgp_private_key_block_is_masked_as_a_whole() {
    let lines = [
        "-----BEGIN PGP PRIVATE KEY BLOCK-----\n",
        &format!("{KEY_BODY}\n"),
        "-----END PGP PRIVATE KEY BLOCK-----\n",
        "after\n",
    ];
    let mut m = StderrMasker::default();
    let streamed = mask_all(&mut m, &lines);
    assert_eq!(streamed, "[PRIVATE_KEY]\nafter\n");
}

#[test]
fn unterminated_private_key_block_is_redacted() {
    let mut m = StderrMasker::default();
    let out = mask_all(
        &mut m,
        &["-----BEGIN PRIVATE KEY-----\n", &format!("{KEY_BODY}\n")],
    );
    assert_eq!(out, REDACTED_KEY_BLOCK);
}

#[test]
fn very_long_key_block_is_redacted_not_held_forever() {
    let mut m = StderrMasker::default();
    let mut released = String::new();
    assert_eq!(m.push_line("-----BEGIN PRIVATE KEY-----\n"), None);
    for _ in 0..300 {
        if let Some(t) = m.push_line(&format!("{KEY_BODY}\n")) {
            released.push_str(&t);
        }
    }
    assert_eq!(released, REDACTED_KEY_BLOCK);
    // What follows the key is visible again, with its END line or without.
    for end in ["-----END PRIVATE KEY-----\n", ""] {
        let key = format!(
            "-----BEGIN PRIVATE KEY-----\n{}",
            format!("{KEY_BODY}\n").repeat(300)
        );
        let text = format!("{key}{end}error: disk full\n{KEY_BODY}\n");
        let lines: Vec<&str> = text.split_inclusive('\n').collect();
        let streamed = mask_all(&mut StderrMasker::default(), &lines);
        assert_eq!(
            streamed,
            format!("{REDACTED_KEY_BLOCK}error: disk full\n{KEY_BODY}\n")
        );
    }
}

#[test]
fn lines_after_a_cut_key_block_stay_visible() {
    let begin = "-----BEGIN PRIVATE KEY-----\n";
    let body = format!("{KEY_BODY}\n");
    let other = "-----END RSA PRIVATE KEY-----\n";
    let error = "error: disk full\n";
    for (lines, expected) in [
        // The stream ends
        (
            vec![begin, &body, error, "next line\n"],
            format!("{REDACTED_KEY_BLOCK}{error}next line\n"),
        ),
        // The END line of another block
        (
            vec![begin, &body, error, other],
            format!("{REDACTED_KEY_BLOCK}{error}{other}"),
        ),
        // Another block, which is complete
        (
            vec![
                begin,
                &body,
                error,
                begin,
                &body,
                "-----END PRIVATE KEY-----\n",
            ],
            format!("{REDACTED_KEY_BLOCK}{error}[PRIVATE_KEY]\n"),
        ),
    ] {
        let streamed = mask_all(&mut StderrMasker::default(), &lines);
        assert_eq!(streamed, expected, "{lines:?}");
    }
}

#[test]
fn end_and_begin_on_one_line_open_the_next_block() {
    let lines = [
        "-----BEGIN PRIVATE KEY-----\n",
        &format!("{KEY_BODY}\n"),
        "-----END PRIVATE KEY----------BEGIN EC PRIVATE KEY-----\n",
        &format!("{KEY_BODY}\n"),
        "-----END EC PRIVATE KEY-----\n",
    ];
    let streamed = mask_all(&mut StderrMasker::default(), &lines);
    assert!(!streamed.contains(KEY_BODY), "key body leaked: {streamed}");
}

#[test]
fn bearer_split_over_two_lines_is_masked() {
    let token = "abcDEF123456789ghiJKL";
    let lines = ["Authorization: Bearer\n", &format!("{token}\n")];
    let mut m = StderrMasker::default();
    assert_eq!(m.push_line(lines[0]), None, "opening line must be held");
    let out = mask_all(&mut m, &lines[1..]);
    assert!(!out.contains(token), "token leaked: {out}");
}

#[test]
fn assignment_split_over_two_lines_is_masked_like_the_whole_stream() {
    let lines = ["PASSWORD=\n", "hunter2-very-secret\n"];
    let mut m = StderrMasker::default();
    let streamed = mask_all(&mut m, &lines);
    let (whole, _) = masking::mask(&lines.concat());
    assert_eq!(streamed, whole);
}

#[test]
fn single_line_secret_is_masked() {
    let mut m = StderrMasker::default();
    let out = m.push_line("API_KEY=sk-live-0123456789abcdef\n").unwrap();
    assert!(!out.contains("sk-live-0123456789abcdef"), "{out}");
}

// ── Progress and heartbeat ──────────────────────────────────────────────────

#[test]
fn progress_counts_lines_and_errors() {
    let mut p = Progress::default();
    for line in [
        "   Compiling foo v0.1.0\n",
        "error[E0308]: mismatched types\n",
        "test bar ... FAILED\n",
        "\n",
    ] {
        p.record(line);
    }
    assert_eq!(p.lines, 4);
    assert_eq!(p.error_lines, 2);
    assert_eq!(p.last_line, "test bar ... FAILED");
}

#[test]
fn progress_never_keeps_a_private_key_line() {
    let mut p = Progress::default();
    p.record("visible\n");
    p.record("-----BEGIN PRIVATE KEY-----\n");
    p.record(&format!("{KEY_BODY}\n"));
    assert_eq!(p.last_line, "visible");
    p.record("-----END PRIVATE KEY-----\n");
    p.record("done\n");
    assert_eq!(p.last_line, "done");
}

#[test]
fn progress_skips_the_value_after_an_open_secret() {
    let mut p = Progress::default();
    p.record("TOKEN=\n");
    p.record("bare-secret-value\n");
    assert_ne!(p.last_line, "bare-secret-value");
}

#[test]
fn error_line_detection() {
    for yes in [
        "error: could not compile",
        "Error: ENOENT",
        "fatal: not a git repository",
        "npm ERR! code 1",
        "Traceback (most recent call last):",
        "thread 'main' panicked at src/main.rs:1:1",
        "test foo ... FAILED",
    ] {
        assert!(is_error_line(yes), "{yes}");
    }
    for no in ["   Compiling foo", "test foo ... ok", "Finished release"] {
        assert!(!is_error_line(no), "{no}");
    }
}

#[test]
fn heartbeat_reports_elapsed_lines_errors_and_last_line() {
    let mut p = Progress::default();
    p.record("error: boom\n");
    p.record("   Compiling serde v1.0\n");
    let msg = heartbeat_message(Duration::from_secs(42), &p);
    assert_eq!(
        msg,
        "[ecotokens] still running (42s, 2 lines of output, 1 error line) — last: Compiling serde v1.0\n"
    );
}

#[test]
fn heartbeat_without_output_has_no_last_line() {
    let msg = heartbeat_message(Duration::from_secs(5), &Progress::default());
    assert_eq!(msg, "[ecotokens] still running (5s, 0 lines of output)\n");
}

#[test]
fn heartbeat_masks_then_truncates_the_last_line() {
    let mut p = Progress::default();
    let secret = "sk-live-0123456789abcdef";
    p.record(&format!("API_KEY={secret} {}\n", "x".repeat(200)));
    let msg = heartbeat_message(Duration::from_secs(1), &p);
    assert!(!msg.contains(secret), "{msg}");
    assert!(msg.trim_end().ends_with('…'), "{msg}");
    assert!(msg.chars().count() < 200, "{msg}");
}

// ── run_streaming ───────────────────────────────────────────────────────────

#[test]
fn stdout_is_captured_unchanged_and_exit_code_kept() {
    let out = Captured::default();
    let res = run_streaming(
        sh("printf 'a\\nb\\n'; printf 'no newline'; exit 3"),
        None,
        out.sink(),
    )
    .unwrap();
    assert_eq!(res.stdout, b"a\nb\nno newline");
    assert_eq!(res.status.code(), Some(3));
    assert_eq!(out.text(), "", "stdout must never reach the sink");
}

#[test]
fn stderr_is_forwarded_masked() {
    let out = Captured::default();
    run_streaming(
        sh("echo 'API_KEY=sk-live-0123456789abcdef' >&2"),
        None,
        out.sink(),
    )
    .unwrap();
    let text = out.text();
    assert!(text.contains("[REDACTED]"), "{text}");
    assert!(!text.contains("sk-live-0123456789abcdef"), "{text}");
}

#[test]
fn stderr_arrives_while_the_command_is_still_running() {
    let out = Captured::default();
    let sink = out.sink();
    let handle =
        thread::spawn(move || run_streaming(sh("echo early >&2; sleep 2"), None, sink).unwrap());
    thread::sleep(Duration::from_millis(800));
    assert!(!handle.is_finished(), "command should still run");
    assert!(out.text().contains("early"), "stderr was buffered");
    handle.join().unwrap();
}

#[test]
fn heartbeat_is_written_while_the_command_runs() {
    let out = Captured::default();
    let res = run_streaming(
        sh("echo step-one; sleep 1.3"),
        Some(Duration::from_millis(400)),
        out.sink(),
    )
    .unwrap();
    let text = out.text();
    assert!(text.contains("[ecotokens] still running"), "{text}");
    assert!(text.contains("last: step-one"), "{text}");
    // The heartbeat goes to the sink only, never into the captured stdout.
    assert_eq!(res.stdout, b"step-one\n");
}

#[test]
fn zero_or_missing_heartbeat_writes_nothing() {
    for hb in [None, Some(Duration::ZERO)] {
        let out = Captured::default();
        run_streaming(sh("sleep 0.3"), hb, out.sink()).unwrap();
        assert_eq!(out.text(), "");
    }
}

#[test]
fn quick_command_gets_no_heartbeat() {
    let out = Captured::default();
    run_streaming(sh("echo hi"), Some(Duration::from_secs(5)), out.sink()).unwrap();
    assert_eq!(out.text(), "");
}

#[test]
fn missing_program_is_an_error() {
    let out = Captured::default();
    let res = run_streaming(
        Command::new("this_command_does_not_exist_xyz"),
        None,
        out.sink(),
    );
    assert!(res.is_err());
}

// ── `ecotokens filter` end to end ───────────────────────────────────────────

#[test]
fn filter_prints_heartbeat_on_stderr_and_keeps_stdout() {
    let home = tempfile::tempdir().unwrap();
    let cfg = home.path().join("ecotokens");
    std::fs::create_dir_all(&cfg).unwrap();
    std::fs::write(cfg.join("config.json"), r#"{"stream_heartbeat_secs": 1}"#).unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_ecotokens"))
        .args([
            "filter",
            "--",
            "sh",
            "-c",
            "echo step-one; sleep 2.5; exit 4",
        ])
        .env("XDG_CONFIG_HOME", home.path())
        .output()
        .unwrap();

    let stderr = String::from_utf8_lossy(&out.stderr);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(4));
    assert!(stderr.contains("[ecotokens] still running"), "{stderr}");
    assert!(stdout.contains("step-one"), "{stdout}");
    assert!(!stdout.contains("still running"), "{stdout}");
}
