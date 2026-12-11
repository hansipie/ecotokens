//! Detect that the running binary was replaced on disk (`cargo install`,
//! `ecotokens update`) so a long-lived watcher can restart on the new one
//! instead of running old code until the next reboot.

use std::ffi::OsString;
use std::path::PathBuf;

/// Suffix Linux appends to `/proc/self/exe` once the file has been unlinked.
const DELETED_SUFFIX: &str = " (deleted)";

/// The path of the binary that replaced the running one, if the running file
/// was unlinked and a new file now sits at the same path. `None` when the
/// binary is current, was removed without replacement, or on non-Linux.
pub fn replaced_binary() -> Option<PathBuf> {
    #[cfg(target_os = "linux")]
    {
        let link = std::fs::read_link("/proc/self/exe").ok()?;
        let path = PathBuf::from(strip_deleted_suffix(link.to_str()?)?);
        path.is_file().then_some(path)
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

/// The original path when `exe_link` (a `/proc/self/exe` target) marks a
/// deleted file, `None` for a file that is still in place.
pub fn strip_deleted_suffix(exe_link: &str) -> Option<&str> {
    exe_link
        .strip_suffix(DELETED_SUFFIX)
        .filter(|path| !path.is_empty())
}

/// Arguments for re-running the current watcher in place. A `--background`
/// process has already detached, so it restarts as `--background-worker`:
/// daemonizing again would fork and change the PID the session store holds.
pub fn reexec_args(args: impl IntoIterator<Item = OsString>) -> Vec<OsString> {
    args.into_iter()
        .map(|arg| {
            if arg == "--background" {
                OsString::from("--background-worker")
            } else {
                arg
            }
        })
        .collect()
}

/// Replace the current process image with `binary`, keeping the PID (and so
/// the systemd unit and the session store entry). Returns only on failure.
#[cfg(unix)]
pub fn reexec(binary: &std::path::Path) -> std::io::Error {
    use std::os::unix::process::CommandExt;
    std::process::Command::new(binary)
        .args(reexec_args(std::env::args_os().skip(1)))
        .exec()
}
