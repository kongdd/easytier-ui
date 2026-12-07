use super::{
    HELPER, INVALID_ARGUMENTS, apply_option, helper_parameters, helper_value, standard_install,
    win32,
};
use std::{ffi::OsString, fs, io};
use windows_sys::Win32::{
    Foundation::{ERROR_ACCESS_DISABLED_BY_POLICY, ERROR_CANCELLED},
    UI::Shell::FOLDERID_System,
};

#[test]
fn helper_accepts_only_the_fixed_operations() {
    for desired in [None, Some(true), Some(false)] {
        let parameters = helper_parameters(desired);
        let mut args = parameters.split(' ');
        assert_eq!(args.next(), Some(HELPER));
        assert_eq!(helper_value(args.map(OsString::from)), Ok(desired));
    }
    for args in [&[""][..], &["unknown"], &[r"C:\Windows\cmd.exe"], &["Y", "--other"]] {
        assert_eq!(helper_value(args.iter().copied().map(OsString::from)), Err(INVALID_ARGUMENTS));
    }
}

#[test]
fn no_write_for_a_read_or_an_unchanged_setting() {
    for desired in [None, Some(true)] {
        let result = apply_option(
            desired,
            |value| {
                assert_eq!(value, None);
                Ok(b"Y\r\n".to_vec())
            },
            || unreachable!(),
        );
        assert!(result.unwrap());
    }
}

#[test]
fn writes_one_setting_and_requires_explicit_readback() {
    for (target, before, after) in [(true, "N", "Y"), (false, "Y", "N")] {
        for (readback, succeeds) in [(after, true), (before, false), ("\r\n", false)] {
            let mut steps = [(None, before), (Some(target), ""), (None, readback)].into_iter();
            let result = apply_option(
                Some(target),
                |value| {
                    let (expected, output) = steps.next().unwrap();
                    assert_eq!(value, expected);
                    Ok(output.as_bytes().to_vec())
                },
                || unreachable!(),
            );
            assert_eq!(result.ok(), succeeds.then_some(target));
            assert!(steps.next().is_none());
        }
    }
}

#[test]
fn unknown_initial_state_never_writes() {
    for output in ["", "\r\n", "Y extra", "Settings are disabled!"] {
        let result = apply_option(
            Some(true),
            |value| {
                assert_eq!(value, None);
                Ok(output.as_bytes().to_vec())
            },
            || Err(io::ErrorKind::PermissionDenied.into()),
        );
        assert!(result.is_err());
    }
    let result = apply_option(None, |_| Ok(b"\r\n".to_vec()), || Ok(false));
    assert!(!result.unwrap());
    assert!(apply_option(None, |_| Ok(b"\r\n".to_vec()), || Ok(true)).is_err());
}

#[test]
fn requires_the_expected_installed_executable() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("RustDesk");
    let executable = dir.join("RustDesk.exe");
    fs::create_dir_all(&executable).unwrap();
    assert_eq!(standard_install(root.path().into()), None);
    fs::remove_dir(&executable).unwrap();
    fs::write(&executable, []).unwrap();
    assert_eq!(standard_install(root.path().into()), Some(executable));
}

#[test]
fn windows_lookup_and_prompt_errors_need_no_shell() {
    assert!(win32::known_folder(&FOLDERID_System).unwrap().is_dir());
    let error = |code| win32::elevation_error(io::Error::from_raw_os_error(code as i32));
    assert_eq!(error(ERROR_CANCELLED).kind(), io::ErrorKind::Interrupted);
    let blocked = error(ERROR_ACCESS_DISABLED_BY_POLICY);
    assert_eq!(blocked.kind(), io::ErrorKind::PermissionDenied);
    assert!(blocked.to_string().contains("手动设置"));
}
