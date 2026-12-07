use super::*;

#[test]
fn startup_defaults_to_classroom_and_persists_both_pages() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings/startup");
    let mut startup = Startup::open(path.clone()).unwrap();
    assert_eq!(startup.page(), Page::Classroom);
    for page in [Page::Admin, Page::Classroom] {
        startup.set(page).unwrap();
        assert_eq!(Startup::open(path.clone()).unwrap().page(), page);
    }
}

#[test]
fn unknown_preferences_fall_back_to_classroom() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("startup");
    fs::write(&path, "unknown\n").unwrap();
    assert_eq!(Startup::open(path).unwrap().page(), Page::Classroom);
}
