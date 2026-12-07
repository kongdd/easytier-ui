use super::*;

const PASSWORD: &str = "本机登录 password 42 ";

#[test]
fn setup_requires_four_characters_and_matching_confirmation() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("login");
    let mut login = Login::open(path.clone()).unwrap();
    assert!(login.needs_setup());
    assert!(login.password_required());
    for (password, confirmation) in
        [("", ""), ("123", "123"), ("三字符", "三字符"), ("1234", "1235")]
    {
        assert_eq!(
            login.authenticate(password, confirmation).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        assert!(!path.exists());
    }
}

#[test]
fn setup_does_not_require_any_character_type() {
    let dir = tempfile::tempdir().unwrap();
    for (index, password) in ["1234", "aaaa", "本机密码", "    "].into_iter().enumerate() {
        let mut login = Login::open(dir.path().join(index.to_string())).unwrap();
        login.authenticate(password, password).unwrap();
        assert!(!login.needs_setup());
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
fn password_change_requires_current_password_and_valid_confirmation() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("login");
    let mut login = Login::open(path.clone()).unwrap();
    login.authenticate(PASSWORD, PASSWORD).unwrap();
    let saved = fs::read(&path).unwrap();

    for (current, new, confirmation, kind) in [
        ("wrong", "1234", "1234", io::ErrorKind::PermissionDenied),
        (PASSWORD, "123", "123", io::ErrorKind::InvalidInput),
        (PASSWORD, "1234", "1235", io::ErrorKind::InvalidInput),
    ] {
        assert_eq!(login.change_password(current, new, confirmation).unwrap_err().kind(), kind);
        assert_eq!(fs::read(&path).unwrap(), saved);
    }
}

#[test]
fn password_change_replaces_the_record_and_invalidates_already_open_logins() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("login");
    let mut login = Login::open(path.clone()).unwrap();
    login.authenticate(PASSWORD, PASSWORD).unwrap();
    let mut stale = Login::open(path.clone()).unwrap();
    let old = fs::read(&path).unwrap();

    login.change_password(PASSWORD, "1234", "1234").unwrap();
    let new = fs::read(&path).unwrap();
    assert_ne!(old[SALT], new[SALT]);
    assert_eq!(
        stale.authenticate(PASSWORD, "").unwrap_err().kind(),
        io::ErrorKind::PermissionDenied
    );
    assert_eq!(
        stale.change_password(PASSWORD, "5678", "5678").unwrap_err().kind(),
        io::ErrorKind::PermissionDenied
    );
    Login::open(path).unwrap().authenticate("1234", "").unwrap();
}

#[test]
fn password_login_can_be_disabled_and_reenabled_without_discarding_the_password() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("login");
    let mut login = Login::open(path.clone()).unwrap();
    login.authenticate(PASSWORD, PASSWORD).unwrap();
    let original = fs::read(&path).unwrap();

    assert_eq!(
        login.set_password_required(false, "wrong").unwrap_err().kind(),
        io::ErrorKind::PermissionDenied
    );
    assert!(login.password_required());
    assert_eq!(fs::read(&path).unwrap(), original);

    login.set_password_required(false, PASSWORD).unwrap();
    assert!(!login.password_required());
    let mut reopened = Login::open(path.clone()).unwrap();
    assert!(!reopened.password_required());
    assert!(Login::open(dir.path().join("other")).unwrap().password_required());

    reopened.set_password_required(true, PASSWORD).unwrap();
    assert!(Login::open(path.clone()).unwrap().password_required());
    assert_eq!(fs::read(&path).unwrap(), original);
}

#[test]
fn changing_the_password_does_not_reenable_password_login() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("login");
    let mut login = Login::open(path.clone()).unwrap();
    login.authenticate(PASSWORD, PASSWORD).unwrap();
    login.set_password_required(false, PASSWORD).unwrap();
    login.change_password(PASSWORD, "1234", "1234").unwrap();

    let mut reopened = Login::open(path).unwrap();
    assert!(!reopened.password_required());
    reopened.set_password_required(true, "1234").unwrap();
}

#[test]
fn an_invalid_login_record_fails_closed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("login");
    let mut record = [0; RECORD_LEN + 1];
    record[..OPTIONAL.len()].copy_from_slice(OPTIONAL);
    for bytes in [&[][..], &record[..RECORD_LEN - 1], &record[..], &[0; RECORD_LEN]] {
        fs::write(&path, bytes).unwrap();
        assert!(
            matches!(Login::open(path.clone()), Err(err) if err.kind() == io::ErrorKind::InvalidData)
        );
    }
}
