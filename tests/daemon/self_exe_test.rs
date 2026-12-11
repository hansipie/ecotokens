use ecotokens::daemon::self_exe::{reexec_args, strip_deleted_suffix};
use std::ffi::OsString;

#[test]
fn deleted_binary_yields_its_original_path() {
    assert_eq!(
        strip_deleted_suffix("/home/u/.cargo/bin/ecotokens (deleted)"),
        Some("/home/u/.cargo/bin/ecotokens")
    );
}

#[test]
fn binary_still_in_place_is_not_reported() {
    assert_eq!(strip_deleted_suffix("/home/u/.cargo/bin/ecotokens"), None);
    assert_eq!(strip_deleted_suffix(" (deleted)"), None);
}

#[test]
fn restart_keeps_the_watch_arguments() {
    let args = ["watch", "--background-worker", "--path", "/p"].map(OsString::from);
    assert_eq!(reexec_args(args.clone()), args.to_vec());
}

#[test]
fn detached_watcher_restarts_as_a_worker_instead_of_forking_again() {
    let args = ["watch", "--background", "--path", "/p"].map(OsString::from);
    let expected = ["watch", "--background-worker", "--path", "/p"].map(OsString::from);
    assert_eq!(reexec_args(args), expected.to_vec());
}
