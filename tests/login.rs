use super::*;

const PASSWORD: &str = "本机登录 password 42 ";

#[test]
fn setup_requires_confirmation_and_a_long_password() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("login");
    let mut login = Login::open(path.clone()).unwrap();
    assert!(login.needs_setup());
    for (password, confirmation) in
        [("short", "short"), ("            ", "            "), (PASSWORD, "different")]
    {
        assert_eq!(
            login.authenticate(password, confirmation).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        assert!(!path.exists());
    }
}

#[test]
fn a_new_session_verifies_the_salted_password_without_storing_plaintext() {
    let dir = tempfile::tempdir().unwrap();
    let setup = |name| {
        let path = dir.path().join(name).join("login");
        let mut login = Login::open(path.clone()).unwrap();
        login.authenticate(PASSWORD, PASSWORD).unwrap();
        assert!(!login.needs_setup());
        path
    };
    let path = setup("first");
    let saved = fs::read(&path).unwrap();
    let other = fs::read(setup("second")).unwrap();
    assert_ne!(saved[SALT], other[SALT]);
    assert_ne!(saved[DIGEST], other[DIGEST]);
    assert!(!saved.windows(PASSWORD.len()).any(|slice| slice == PASSWORD.as_bytes()));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    }

    let mut login = Login::open(path.clone()).unwrap();
    assert!(!login.needs_setup());
    assert_eq!(
        login.authenticate(PASSWORD.trim_end(), "").unwrap_err().kind(),
        io::ErrorKind::PermissionDenied
    );
    login.authenticate(PASSWORD, "").unwrap();
    assert_eq!(fs::read(path).unwrap(), saved);
}

#[test]
fn a_stale_setup_cannot_replace_an_existing_password() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("login");
    let mut first = Login::open(path.clone()).unwrap();
    let mut stale = Login::open(path.clone()).unwrap();
    first.authenticate(PASSWORD, PASSWORD).unwrap();
    let saved = fs::read(&path).unwrap();

    let other = "another password";
    assert_eq!(stale.authenticate(other, other).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(fs::read(path).unwrap(), saved);
}

#[test]
fn an_invalid_login_record_fails_closed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("login");
    let mut record = [0; RECORD_LEN + 1];
    record[..VERSION.len()].copy_from_slice(VERSION);
    for bytes in [&[][..], &record[..RECORD_LEN - 1], &record[..], &[0; RECORD_LEN]] {
        fs::write(&path, bytes).unwrap();
        assert!(
            matches!(Login::open(path.clone()), Err(err) if err.kind() == io::ErrorKind::InvalidData)
        );
    }
}
