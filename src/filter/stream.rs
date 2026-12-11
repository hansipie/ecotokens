//! Run a wrapped command while keeping its progress visible (issue #89).
//!
//! `ecotokens filter` used to wait for the whole command before printing
//! anything. A long build, test run, `docker logs` or `git push` then looks
//! like a hang. This runner keeps the command visible without letting raw
//! output into the assistant's context:
//!
//! - **stderr** is forwarded live, line by line, and masked. It was already
//!   forwarded unfiltered at the end, so the volume is unchanged; only the
//!   timing moves.
//! - **stdout** is captured in full and never streamed. The filter pipeline
//!   and the metrics see exactly the bytes they saw before, so the gain model
//!   is unaffected.
//! - **heartbeat**: while the command runs, a one-line status is written to
//!   stderr every interval: elapsed time, stdout lines so far, lines that look
//!   like errors, and the last stdout line (masked, truncated).
//!
//! Masking line by line must not be weaker than masking the whole stream at
//! the end. Three masking patterns can span a line break: private key blocks,
//! `Bearer <token>` and `SECRET=<value>`. Lines that open one of them are held
//! back and masked together with what follows.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use regex::Regex;

use crate::masking;

/// Maximum characters of the last stdout line shown in a heartbeat.
const LAST_LINE_MAX_CHARS: usize = 80;

/// Maximum lines held back while waiting for the end of a secret. A private
/// key block longer than this is redacted rather than forwarded.
const MAX_HELD_LINES: usize = 200;

/// Written in place of a private key block that never ends.
pub const REDACTED_KEY_BLOCK: &str = "[ecotokens: unterminated private key block redacted]\n";

/// Where stderr lines and heartbeats are written. Shared between threads so
/// each write lands as a whole line.
pub type Sink = Arc<Mutex<Box<dyn Write + Send>>>;

/// A sink writing to the process's own stderr.
pub fn stderr_sink() -> Sink {
    Arc::new(Mutex::new(Box::new(io::stderr())))
}

/// What the command produced, once it has exited and its pipes are closed.
#[derive(Debug)]
pub struct StreamOutcome {
    /// Every byte the command wrote to stdout, unchanged.
    pub stdout: Vec<u8>,
    pub status: ExitStatus,
}

/// Run `command` with stdin closed, stdout captured and stderr forwarded live
/// to `sink`. With `heartbeat` set to a non-zero interval, a status line is
/// written to `sink` at each interval until the command exits.
pub fn run_streaming(
    mut command: Command,
    heartbeat: Option<Duration>,
    sink: Sink,
) -> io::Result<StreamOutcome> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn()?;
    let stdout = child.stdout.take().expect("stdout is piped");
    let stderr = child.stderr.take().expect("stderr is piped");

    let progress = Arc::new(Mutex::new(Progress::default()));
    let out_progress = Arc::clone(&progress);
    let out_thread = thread::spawn(move || read_stdout(stdout, &out_progress));
    let err_sink = Arc::clone(&sink);
    let err_thread = thread::spawn(move || forward_stderr(stderr, &err_sink));

    let (done_tx, done_rx) = mpsc::channel();
    let wait_thread = thread::spawn(move || {
        let status = child.wait();
        let _ = done_tx.send(());
        status
    });

    if let Some(every) = heartbeat.filter(|d| !d.is_zero()) {
        let start = Instant::now();
        let mut next = every;
        // Ends when the command exits (`Ok`) or the wait thread is gone.
        while let Err(RecvTimeoutError::Timeout) =
            done_rx.recv_timeout(next.saturating_sub(start.elapsed()))
        {
            let snapshot = progress.lock().map(|p| p.clone()).unwrap_or_default();
            write_to(&sink, &heartbeat_message(start.elapsed(), &snapshot));
            next += every;
        }
    }

    let status = wait_thread
        .join()
        .map_err(|_| io::Error::other("the wait thread panicked"))??;
    let stdout = out_thread
        .join()
        .map_err(|_| io::Error::other("the stdout reader panicked"))??;
    // A stderr read error only loses diagnostics already partly forwarded.
    let _ = err_thread.join();

    Ok(StreamOutcome { stdout, status })
}

fn read_stdout(stdout: impl Read, progress: &Mutex<Progress>) -> io::Result<Vec<u8>> {
    let mut reader = BufReader::new(stdout);
    let mut all = Vec::new();
    let mut line = Vec::new();
    loop {
        line.clear();
        if reader.read_until(b'\n', &mut line)? == 0 {
            break;
        }
        if let Ok(mut p) = progress.lock() {
            p.record(&String::from_utf8_lossy(&line));
        }
        all.extend_from_slice(&line);
    }
    Ok(all)
}

fn forward_stderr(stderr: impl Read, sink: &Sink) -> io::Result<()> {
    let mut reader = BufReader::new(stderr);
    let mut masker = StderrMasker::default();
    let mut line = Vec::new();
    loop {
        line.clear();
        if reader.read_until(b'\n', &mut line)? == 0 {
            break;
        }
        if let Some(text) = masker.push_line(&String::from_utf8_lossy(&line)) {
            write_to(sink, &text);
        }
    }
    if let Some(text) = masker.finish() {
        write_to(sink, &text);
    }
    Ok(())
}

fn write_to(sink: &Sink, text: &str) {
    if let Ok(mut w) = sink.lock() {
        // A closed stderr must not stop the command or lose its stdout.
        let _ = w.write_all(text.as_bytes());
        let _ = w.flush();
    }
}

// ── Progress and heartbeat ──────────────────────────────────────────────────

/// What has been seen on stdout so far.
#[derive(Debug, Default, Clone)]
pub struct Progress {
    pub lines: u64,
    pub error_lines: u64,
    /// Last non-empty line, trimmed. Never a line inside a secret.
    pub last_line: String,
    in_private_key: bool,
    after_open_secret: bool,
}

impl Progress {
    pub fn record(&mut self, line: &str) {
        self.lines += 1;
        if is_error_line(line) {
            self.error_lines += 1;
        }
        if self.in_private_key {
            self.in_private_key = !is_key_end(line);
            return;
        }
        if is_key_begin(line) && !is_key_end(line) {
            self.in_private_key = true;
            return;
        }
        let after_open_secret = std::mem::replace(&mut self.after_open_secret, opens_secret(line));
        let trimmed = line.trim();
        if !after_open_secret && !trimmed.is_empty() {
            self.last_line = trimmed.to_string();
        }
    }
}

/// Whether a line looks like an error, a failure or a crash. Used only to
/// count them in the heartbeat; the final filtering decides what is kept.
pub fn is_error_line(line: &str) -> bool {
    let l = line.trim_start();
    let lower = l.to_ascii_lowercase();
    lower.starts_with("error")
        || lower.starts_with("fatal:")
        || lower.contains("error:")
        || l.starts_with("npm ERR!")
        || l.starts_with("Traceback (most recent call last)")
        || l.contains("panicked at")
        || l.contains("FAILED")
}

/// The status line written while the command runs, ending with a newline.
pub fn heartbeat_message(elapsed: Duration, progress: &Progress) -> String {
    let lines = progress.lines;
    let mut msg = format!(
        "[ecotokens] still running ({}s, {lines} line{} of output",
        elapsed.as_secs(),
        if lines == 1 { "" } else { "s" }
    );
    if progress.error_lines > 0 {
        let n = progress.error_lines;
        msg.push_str(&format!(
            ", {n} error line{}",
            if n == 1 { "" } else { "s" }
        ));
    }
    msg.push(')');
    if !progress.last_line.is_empty() {
        // Mask before truncating: a cut secret would no longer match.
        let (masked, _) = masking::mask(&progress.last_line);
        msg.push_str(" — last: ");
        msg.push_str(&truncate_chars(&masked, LAST_LINE_MAX_CHARS));
    }
    msg.push('\n');
    msg
}

fn truncate_chars(s: &str, max: usize) -> String {
    match s.char_indices().nth(max) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s.to_string(),
    }
}

// ── Line-by-line stderr masking ─────────────────────────────────────────────

/// Masks stderr one line at a time, holding back the lines that open a
/// secret spanning a line break until the secret is complete.
#[derive(Debug, Default)]
pub struct StderrMasker {
    held: Vec<String>,
    in_private_key: bool,
}

impl StderrMasker {
    /// Take one line (with its newline, if any). Returns the masked text to
    /// write now, or `None` while a secret is still open.
    pub fn push_line(&mut self, line: &str) -> Option<String> {
        self.held.push(line.to_string());
        if self.in_private_key {
            if is_key_end(line) {
                self.in_private_key = false;
                return Some(self.flush());
            }
            if self.held.len() >= MAX_HELD_LINES {
                self.held.clear();
                self.in_private_key = false;
                return Some(REDACTED_KEY_BLOCK.to_string());
            }
            return None;
        }
        if is_key_begin(line) && !is_key_end(line) {
            self.in_private_key = true;
            return None;
        }
        if opens_secret(line) && self.held.len() < MAX_HELD_LINES {
            return None;
        }
        Some(self.flush())
    }

    /// Release what is still held once the stream has ended. A private key
    /// block that never ended is redacted whole.
    pub fn finish(&mut self) -> Option<String> {
        if self.held.is_empty() {
            return None;
        }
        if self.in_private_key {
            self.held.clear();
            self.in_private_key = false;
            return Some(REDACTED_KEY_BLOCK.to_string());
        }
        Some(self.flush())
    }

    fn flush(&mut self) -> String {
        let text: String = self.held.drain(..).collect();
        masking::mask(&text).0
    }
}

/// PEM and PGP private key armor lines end in `PRIVATE KEY-----` or
/// `PRIVATE KEY BLOCK-----`.
fn is_private_key_label(line: &str) -> bool {
    line.contains("PRIVATE KEY-----") || line.contains("PRIVATE KEY BLOCK-----")
}

fn is_key_begin(line: &str) -> bool {
    line.contains("-----BEGIN ") && is_private_key_label(line)
}

fn is_key_end(line: &str) -> bool {
    line.contains("-----END ") && is_private_key_label(line)
}

/// Whether the line ends where a secret value would start on the next line,
/// for the masking patterns that allow a line break there.
fn opens_secret(line: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)(?:Bearer|(?:SECRET|PASSWORD|API_KEY|PASSWD|TOKEN|PRIVATE_KEY|AUTH)\s*=)\s*$",
        )
        .expect("valid regex")
    })
    .is_match(line)
}
