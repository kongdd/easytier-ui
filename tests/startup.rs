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
fn automatic_fitting_does_not_overwrite_manual_window_sizes() {
    let mut window = Window::default();
    window.resized(1024.0, 540.0, None, None);
    window.resized(1024.0, 315.0, Some(540.0), Some(315.0));
    assert_eq!(window.dashboard_height, None);
    window.resized(1152.0, 450.0, Some(315.0), Some(315.0));
    assert_eq!(window.dashboard_height, Some(450.0));
    assert_eq!((window.width, window.height), (1152.0, 540.0));
}

#[test]
fn window_preferences_restore_only_layout_and_survive_invalid_files() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings/window.json");
    assert_eq!(Window::load(&path), Window::default());
    let layout =
        Window { width: 1200.0, height: 580.0, dashboard_height: Some(380.0), detailed: false };
    layout.save(&path).unwrap();
    assert_eq!(Window::load(&path), layout);
    for invalid in ["not json", r#"{"height":-50}"#, r#"{"width":1e30}"#] {
        fs::write(&path, invalid).unwrap();
        assert_eq!(Window::load(&path), Window::default());
    }
}

#[test]
fn unknown_preferences_fall_back_to_classroom() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("startup");
    fs::write(&path, "unknown\n").unwrap();
    assert_eq!(Startup::open(path).unwrap().page(), Page::Classroom);
}
