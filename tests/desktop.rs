use super::*;
use egui::{FullOutput, Rect, Shape};
use serde_json::{Value, json};
use std::{fs, net::TcpListener};

pub(super) fn render_ui(
    context: &egui::Context,
    input: egui::RawInput,
    draw: impl FnMut(&mut egui::Ui),
) -> FullOutput {
    let mut output = context.run_ui(input, draw);
    // Headless tests inspect shapes without uploading textures.
    output.textures_delta.clear();
    output
}

#[test]
fn viewport_uses_the_bundled_app_icon() {
    let icon = viewport().unwrap().icon.expect("desktop icon");
    assert_eq!((icon.width, icon.height), (1024, 1024));
    assert_eq!(icon.rgba[3], 0);
    let center = ((icon.height / 2 * icon.width + icon.width / 2) * 4) as usize;
    assert_eq!(&icon.rgba[center..center + 4], &[0x16, 0x26, 0x46, 0xff]);
}

#[test]
fn dashboard_fits_content_without_overriding_fullscreen_or_manual_resizes() {
    use egui::{ViewportCommand, ViewportId};

    let context = egui::Context::default();
    let mut previous = None;
    let mut fit = |height, content, fullscreen| {
        let screen_rect = Some(Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(920.0, height)));
        let mut input = egui::RawInput { screen_rect, ..Default::default() };
        let viewport = input.viewports.get_mut(&ViewportId::ROOT).unwrap();
        viewport.monitor_size = Some(egui::vec2(1400.0, 900.0));
        viewport.fullscreen = Some(fullscreen);
        let mut output = render_ui(&context, input, |ui| {
            fit_window(ui.ctx(), &mut previous, content, SETUP_HEIGHT)
        });
        std::mem::take(&mut output.viewport_output.get_mut(&ViewportId::ROOT).unwrap().commands)
    };
    let sizes = |commands: Vec<ViewportCommand>| {
        commands
            .into_iter()
            .filter_map(|command| match command {
                ViewportCommand::InnerSize(size) => Some(size),
                _ => None,
            })
            .collect::<Vec<_>>()
    };

    assert_eq!(sizes(fit(430.0, Some(310.0), false)), [egui::vec2(920.0, 310.0)]);
    assert!(fit(500.0, Some(310.0), false).is_empty());
    assert!(fit(900.0, Some(1300.0), true).is_empty());
    assert_eq!(sizes(fit(500.0, Some(1300.0), false)), [egui::vec2(920.0, 720.0)]);
    assert_eq!(sizes(fit(720.0, Some(180.0), false)), [egui::vec2(920.0, MIN_DASHBOARD_HEIGHT)]);
    assert_eq!(sizes(fit(MIN_DASHBOARD_HEIGHT, None, false)), [egui::vec2(920.0, SETUP_HEIGHT)]);
}

#[test]
fn connection_page_distinguishes_input_from_profile_details_and_keeps_connect_in_view() {
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path().join("network.toml");
    fs::write(&profile, "hostname = 'Mac'").unwrap();
    let mut app = App {
        connection: Connection::new(dir.path().join("easytier-core")),
        draft: Draft { hostname: "Mac".into(), ..Draft::default() },
        bundled_profile: None,
        selected: None,
        system_hostname: "Mac".into(),
        error: Some("配置加载失败。\n".repeat(30)),
        invitations: invitations::Panel::default(),
        fitted_height: None,
        window: startup::Window::default(),
    };

    for selected in [false, true] {
        if selected {
            app.select(profile.clone()).unwrap();
        }
        for size in [[560.0, 430.0], [1030.0, 560.0]] {
            let output = render_connection_page(&mut app, size);
            let (hostname, _) = text_bounds(&output, "Mac").unwrap();
            let field = output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    Shape::Rect(rect)
                        if rect.rect.height() <= 42.0 && rect.rect.contains_rect(hostname) =>
                    {
                        Some(rect)
                    }
                    _ => None,
                })
                .expect("unfocused input frame");
            assert_ne!(field.fill, egui::Color32::WHITE);
            assert_ne!(field.stroke.color, theme::BORDER);
            assert!(field.stroke.width >= 1.0);

            assert_eq!(text_bounds(&output, "network.toml").is_some(), selected);
            assert_eq!(text_bounds(&output, "网络密码").is_some(), !selected);
            let label = if selected { "连接" } else { "保存并连接…" };
            let (action, clip) = text_bounds(&output, label).unwrap();
            assert!(clip.contains_rect(action));
            assert!(action.top() > field.rect.bottom());
            assert!(action.bottom() < size[1] - 20.0);
        }
    }
}

#[cfg(target_os = "macos")]
#[test]
fn desktop_auto_connects_to_bundled_network_and_stays_on_dashboard() {
    use std::{thread, time::Instant};

    let dir = tempfile::tempdir().unwrap();
    let contents = dir.path().join("EasyTier UI.app/Contents");
    let executable = contents.join("MacOS/easytier-ui");
    let resources = contents.join("Resources");
    assert!(bundled_profile(&executable).unwrap().is_none());
    fs::create_dir_all(&resources).unwrap();
    let profile = resources.join("network.toml");
    fs::write(&profile, "[network_identity]\nnetwork_name = 'bundled-network'\n").unwrap();
    fake_core(&resources);

    fs::write(
        resources.join("peers.json"),
        r#"[
        {"hostname":"node-a","cidr":"10.0.0.1/24","cost":"Local"},
        {"hostname":"node-b","cost":"p2p"},
        {"hostname":"node-c","cost":"p2p"}
    ]"#,
    )
    .unwrap();
    let mut desktop = desktop_with_record(&dir.path().join("login"), &profile);
    desktop.startup_profile = None;
    desktop.app.bundled_profile = bundled_profile(&executable).unwrap();
    let context = egui::Context::default();
    theme::install(&context);
    let locked = render_desktop(&mut desktop, &context, vec![]);
    assert!(text_bounds(&locked, "组网节点").is_none());
    assert_eq!(desktop.app.connection.status(), Status::Stopped);

    desktop.unlock_admin();
    assert_eq!(desktop.app.selected.as_ref().unwrap().0, profile);
    assert_eq!(desktop.app.connection.status(), Status::Checking);
    let deadline = Instant::now() + Duration::from_secs(3);
    let running = loop {
        let output = render_desktop(&mut desktop, &context, vec![]);
        assert!(text_bounds(&output, "连接设置").is_none());
        assert!(text_bounds(&output, "组网节点").is_some());
        if desktop.app.connection.snapshot().is_some() {
            break output;
        }
        assert!(Instant::now() < deadline, "{:?}", desktop.app.error);
        thread::sleep(Duration::from_millis(10));
    };
    for label in ["bundled-network", "连接时间", "P2P 直连 2", "中继 0", "Log"] {
        assert!(text_bounds(&running, label).is_some(), "missing {label}");
    }
    assert!(desktop.app.connection.connection_time().is_some());
    assert!(running.shapes.iter().any(|shape| {
        matches!(&shape.shape, Shape::Text(text) if text.galley.job.text.starts_with("连接时长"))
    }));
    let fitted = desktop.app.fitted_height.unwrap();
    let last_node_bottom = text_bounds(&running, "node-c").unwrap().0.bottom();
    assert!((12.0..55.0).contains(&(fitted - last_node_bottom)), "fitted height: {fitted}");
    let summary_top = text_bounds(&running, "组网名称").unwrap().0.top();
    assert!(summary_top < 106.0, "summary starts at {summary_top}");
    assert!(text_bounds(&running, "EasyTier").is_some());
    assert!(text_bounds(&running, "虚拟组网").is_none());
    let [refresh, disconnect, settings] =
        ["刷新节点", "断开", "设置"].map(|label| text_bounds(&running, label).unwrap().0);
    for button in [refresh, disconnect] {
        assert!((button.center().y - settings.center().y).abs() < 2.0);
    }
    let started = desktop.app.connection.connection_time().unwrap().0;
    click(&mut desktop, &context, &running, "上课");
    let classroom = render_desktop(&mut desktop, &context, vec![]);
    assert_eq!(desktop.app.connection.status(), Status::Running);
    click(&mut desktop, &context, &classroom, "加入课程");
    assert!(!desktop.classroom.active());
    let notice = render_desktop(&mut desktop, &context, vec![]);
    assert!(text_bounds(&notice, "请先在「管理员」页断开当前组网，再加入课程。").is_some());

    let running = open_admin(&mut desktop, &context);
    assert_eq!(desktop.app.connection.connection_time().unwrap().0, started);
    assert!(desktop.app.error.is_none());
    click(&mut desktop, &context, &running, "断开");
    let offline = render_desktop(&mut desktop, &context, vec![]);
    assert_eq!(desktop.app.connection.status(), Status::Stopped);
    assert!(desktop.app.connection.connection_time().is_none());
    assert!(text_bounds(&offline, "组网节点").is_some());
    assert!(text_bounds(&offline, "连接设置").is_none());
    let status = text_bounds(&offline, "● 未连接").unwrap().0;
    let connect = text_bounds(&offline, "连接").unwrap().0;
    assert!(status.right() < connect.left());
    assert!((status.center().y - connect.center().y).abs() < 2.0);
    click(&mut desktop, &context, &offline, "上课");
    let offline = open_admin(&mut desktop, &context);
    assert_eq!(desktop.app.connection.status(), Status::Stopped);
    click(&mut desktop, &context, &offline, "连接");
    assert_eq!(desktop.app.connection.status(), Status::Checking);
}

#[test]
fn classroom_layout_keeps_navigation_and_join_action_visible_at_supported_sizes() {
    let dir = tempfile::tempdir().unwrap();
    for [width, height] in [[MIN_WINDOW_WIDTH, SETUP_HEIGHT], [960.0, 490.0]] {
        let mut desktop =
            desktop_with_record(&dir.path().join("login"), &dir.path().join("network.toml"));
        let context = egui::Context::default();
        theme::install(&context);
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, height));
        let output = render_ui(
            &context,
            egui::RawInput { screen_rect: Some(screen), ..Default::default() },
            |ui| desktop.show(ui),
        );
        let visible = |label: &str| {
            let (rect, clip) =
                text_bounds(&output, label).unwrap_or_else(|| panic!("missing {label}"));
            assert!(
                screen.contains_rect(rect) && clip.contains_rect(rect),
                "clipped {label} at {width}×{height}: {rect:?}"
            );
            rect
        };
        assert!(visible("上课").right() < visible("管理员").left());
        assert!(visible("课堂空间").right() < visible("加入课堂").left());
        assert!(visible("加入课堂").right() < visible("学生").left());
        assert!(visible("课程号").bottom() < visible("课程密码").top());
        assert!(visible("课程密码").bottom() < visible("加入课程").top());
        for label in ["姓名", "学号", "教师令牌"] {
            assert!(text_bounds(&output, label).is_none());
        }
    }
}

#[test]
fn desktop_unlocks_admin_once_per_launch() {
    let dir = tempfile::tempdir().unwrap();
    let record = dir.path().join("login");
    let profile = dir.path().join("network.toml");
    fs::write(&profile, "hostname = 'Mac'").unwrap();
    let password = "1234";

    let mut desktop = desktop_with_record(&record, &profile);
    let context = egui::Context::default();
    theme::install(&context);
    let classroom = render_desktop(&mut desktop, &context, vec![]);
    for label in ["上课", "学生", "教师", "课程号", "加入课程"] {
        assert!(text_bounds(&classroom, label).is_some(), "missing {label}");
    }
    assert!(text_bounds(&classroom, "确认密码").is_none());
    let output = open_admin(&mut desktop, &context);
    assert!(text_bounds(&output, "确认密码").is_some());
    assert!(text_bounds(&output, "连接设置").is_none());
    assert!(text_bounds(&output, "设置").is_none());
    assert!(desktop.app.selected.is_none());
    type_password(&mut desktop, &context, &output, "输入密码", password);
    type_password(&mut desktop, &context, &output, "再输入一次", password);
    click(&mut desktop, &context, &output, "设置并登录");
    assert!(matches!(desktop.page, Page::Admin));
    assert_eq!(desktop.app.selected.as_ref().unwrap().0, profile);

    let unlocked = render_desktop(&mut desktop, &context, vec![]);
    click(&mut desktop, &context, &unlocked, "上课");
    let reopened = open_admin(&mut desktop, &context);
    assert!(text_bounds(&reopened, "登录").is_none());
    assert!(text_bounds(&reopened, "连接设置").is_some());

    let mut restarted = desktop_with_record(&record, &profile);
    let output = open_admin(&mut restarted, &context);
    assert!(text_bounds(&output, "确认密码").is_none());
    assert!(text_bounds(&output, "连接设置").is_none());
    assert!(restarted.app.selected.is_none());
    type_password(&mut restarted, &context, &output, "输入密码", "wrong password");
    click(&mut restarted, &context, &output, "登录");
    let denied = render_desktop(&mut restarted, &context, vec![]);
    assert!(text_bounds(&denied, "登录密码错误").is_some());
    assert!(text_bounds(&denied, "连接设置").is_none());
    type_password(&mut restarted, &context, &denied, "输入密码", password);
    click(&mut restarted, &context, &denied, "登录");
    let unlocked = render_desktop(&mut restarted, &context, vec![]);
    assert!(text_bounds(&unlocked, "登录").is_none());
    assert!(text_bounds(&unlocked, "连接设置").is_some());
}

#[test]
fn settings_choose_the_next_start_page_without_bypassing_admin_login() {
    let dir = tempfile::tempdir().unwrap();
    let record = dir.path().join("login");
    let profile = dir.path().join("network.toml");
    let mut desktop = desktop_with_record(&record, &profile);
    let context = egui::Context::default();
    theme::install(&context);
    let login = open_admin(&mut desktop, &context);
    type_password(&mut desktop, &context, &login, "输入密码", "1234");
    type_password(&mut desktop, &context, &login, "再输入一次", "1234");
    click(&mut desktop, &context, &login, "设置并登录");
    let overview = open_settings(&mut desktop, &context);
    assert_settings_layout(&context, &overview, &["启动页面", "上课页", "管理员页"]);
    click(&mut desktop, &context, &overview, "管理员页");
    assert!(matches!(desktop.page, Page::Admin));

    let mut restarted = desktop_with_record(&record, &profile);
    assert!(matches!(restarted.page, Page::Locked(_)));
    assert!(restarted.app.selected.is_none());
    let restarted_context = egui::Context::default();
    theme::install(&restarted_context);
    let locked = render_desktop(&mut restarted, &restarted_context, vec![]);
    assert!(text_bounds(&locked, "管理员登录").is_some());

    let overview = render_desktop(&mut desktop, &context, vec![]);
    click(&mut desktop, &context, &overview, "上课页");
    assert!(matches!(desktop_with_record(&record, &profile).page, Page::Classroom));
}

#[test]
fn teacher_creates_a_password_protected_course_from_the_form() {
    use serde_json::json;
    use std::{thread, time::Instant};

    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path().join("network.toml");
    let (address, broker) = classroom_broker(
        "/courses/protected",
        Some(concat!("Bearer ", "0123456789abcdef0123456789abcdef")),
        json!({"password": COURSE_PASSWORD}),
        json!({"code": COURSE_CODE}),
    );
    fs::write(dir.path().join(easytier_ui::classroom::api::CONFIG_FILE), address).unwrap();
    let mut desktop = desktop_with_record(&dir.path().join("login"), &profile);
    let context = egui::Context::default();
    theme::install(&context);
    let initial = render_desktop(&mut desktop, &context, vec![]);
    click(&mut desktop, &context, &initial, "教师");
    let form = render_desktop(&mut desktop, &context, vec![]);
    type_password(
        &mut desktop,
        &context,
        &form,
        "输入教师令牌",
        "0123456789abcdef0123456789abcdef",
    );
    type_password(&mut desktop, &context, &form, "可选，至少 8 个字符", COURSE_PASSWORD);
    click(&mut desktop, &context, &form, "创建课程");
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let output = render_desktop(&mut desktop, &context, vec![]);
        if text_bounds(&output, COURSE_CODE).is_some() {
            break;
        }
        assert!(Instant::now() < deadline, "course was not created from the form");
        thread::sleep(Duration::from_millis(10));
    }
    broker.join().unwrap();
}

#[cfg(target_os = "macos")]
#[test]
fn student_joins_sees_teacher_and_leaves_without_an_admin_login() {
    use std::{thread, time::Instant};

    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path().join("network.toml");
    let record = dir.path().join("login");
    let (address, broker) = classroom_broker(
        "/join",
        None,
        serde_json::json!({"code": COURSE_CODE, "password": COURSE_PASSWORD}),
        serde_json::json!({
            "code": COURSE_CODE,
            "network": format!("etui-locked-class-{COURSE_CODE}"),
            "relay": "tcp://127.0.0.1:11010",
            "key": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
        }),
    );
    fs::write(dir.path().join(easytier_ui::classroom::api::CONFIG_FILE), address).unwrap();
    fake_core(dir.path());
    // Exercise the roster against a live monitor, without creating a TUN or opening RustDesk.
    fs::write(
        dir.path().join("peers.json"),
        r#"[
        {"hostname":"etui-class-student:abcd1234","cidr":"10.20.0.1/24","cost":"Local"},
        {"hostname":"etui-class-teacher","cidr":"10.20.0.2/24","cost":"p2p"},
        {"hostname":"etui-class-student:abcd5678","cidr":"10.20.0.3/24","cost":"relay(2)"}
    ]"#,
    )
    .unwrap();
    let mut desktop = desktop_with_record(&record, &profile);
    let context = egui::Context::default();
    theme::install(&context);
    let initial = render_desktop(&mut desktop, &context, vec![]);
    click(&mut desktop, &context, &initial, "教师");
    let teacher = render_desktop(&mut desktop, &context, vec![]);
    assert!(text_bounds(&teacher, "创建课程").is_some());
    assert!(text_bounds(&teacher, "查询课程").is_some());
    assert!(text_bounds(&teacher, "教师令牌").is_some());
    click(&mut desktop, &context, &teacher, "学生");
    let form = render_desktop(&mut desktop, &context, vec![]);
    type_password(&mut desktop, &context, &form, "输入课程号", COURSE_CODE);
    type_password(&mut desktop, &context, &form, "教师设置了密码才填写", COURSE_PASSWORD);
    click(&mut desktop, &context, &form, "加入课程");
    let deadline = Instant::now() + Duration::from_secs(3);
    while desktop.app.connection.status() == Status::Stopped {
        render_desktop(&mut desktop, &context, vec![]);
        assert!(Instant::now() < deadline, "broker enrollment did not start a connection");
        thread::sleep(Duration::from_millis(10));
    }
    broker.join().unwrap();
    // Keep authorization out of this GUI test: the real config is verified separately.
    desktop.app.connection.disconnect();
    fs::write(&profile, "hostname = 'test'\n").unwrap();
    desktop.app.connection.connect(&profile, "").unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    let roster = loop {
        let output = render_desktop(&mut desktop, &context, vec![]);
        if text_bounds(&output, "学生 · abcd5678").is_some() {
            break output;
        }
        assert!(Instant::now() < deadline, "roster did not load");
        thread::sleep(Duration::from_millis(10));
    };
    assert!(text_bounds(&roster, "远程协助").is_some());
    click(&mut desktop, &context, &roster, "管理员");
    assert!(matches!(desktop.page, Page::Classroom));
    click(&mut desktop, &context, &roster, "退出课程");
    assert!(!desktop.classroom.active());
    assert_eq!(desktop.app.connection.status(), Status::Stopped);
    assert!(!record.exists());
}

#[test]
fn desktop_changes_the_login_password_in_settings_without_relocking() {
    let dir = tempfile::tempdir().unwrap();
    let record = dir.path().join("login");
    let profile = dir.path().join("network.toml");
    fs::write(&profile, "hostname = 'Mac'").unwrap();
    let mut login = Login::open(record.clone()).unwrap();
    login.authenticate("1234", "1234").unwrap();

    let mut desktop = desktop_with_record(&record, &profile);
    let context = egui::Context::default();
    theme::install(&context);
    let render = |desktop: &mut Desktop| render_desktop(desktop, &context, vec![]);
    let output = open_admin(&mut desktop, &context);
    type_password(&mut desktop, &context, &output, "输入密码", "1234");
    click(&mut desktop, &context, &output, "登录");

    let overview = open_settings(&mut desktop, &context);
    click(&mut desktop, &context, &overview, "修改密码");
    render(&mut desktop);
    let settings = render(&mut desktop);
    assert_password_dialog_layout(&settings);
    type_password(&mut desktop, &context, &settings, "输入当前密码", "1234");
    type_password(&mut desktop, &context, &settings, "输入新密码", "abcd");
    type_password(&mut desktop, &context, &settings, "再输入新密码", "abcd");
    click(&mut desktop, &context, &settings, "保存密码");

    let saved = render(&mut desktop);
    assert_settings_layout(&context, &saved, &["本机登录密码已修改", "完成"]);
    click(&mut desktop, &context, &saved, "完成");
    assert!(matches!(desktop.page, Page::Admin));
    assert_eq!(desktop.app.selected.as_ref().unwrap().0, profile);
    Login::open(record).unwrap().authenticate("abcd", "").unwrap();
}

#[test]
fn desktop_requires_admin_password_even_for_a_legacy_trusted_device() {
    let dir = tempfile::tempdir().unwrap();
    let record = dir.path().join("login");
    let profile = dir.path().join("network.toml");
    let mut login = Login::open(record.clone()).unwrap();
    login.authenticate("1234", "1234").unwrap();
    let mut bytes = fs::read(&record).unwrap();
    bytes[..4].copy_from_slice(b"ETL0");
    fs::write(&record, bytes).unwrap();

    let mut desktop = desktop_with_record(&record, &profile);
    let context = egui::Context::default();
    theme::install(&context);
    assert!(matches!(desktop.page, Page::Classroom));
    let output = open_admin(&mut desktop, &context);
    assert!(text_bounds(&output, "管理员登录").is_some());
    assert!(text_bounds(&output, "连接设置").is_none());
    assert!(desktop.app.selected.is_none());
}

#[test]
fn desktop_shows_rustdesk_status_before_opening_direct_ip_controls() {
    let dir = tempfile::tempdir().unwrap();
    let record = dir.path().join("login");
    let mut login = Login::open(record.clone()).unwrap();
    login.authenticate("1234", "1234").unwrap();
    let mut desktop = desktop_with_record(&record, &dir.path().join("network.toml"));
    let context = egui::Context::default();
    theme::install(&context);
    let output = open_admin(&mut desktop, &context);
    type_password(&mut desktop, &context, &output, "输入密码", "1234");
    click(&mut desktop, &context, &output, "登录");
    let mut overview = open_settings(&mut desktop, &context);
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    let status = loop {
        if let Some(status) = ["当前状态：已开启", "当前状态：已关闭", "当前状态：未知"]
            .into_iter()
            .find(|status| text_bounds(&overview, status).is_some())
        {
            break status;
        }
        assert!(std::time::Instant::now() < deadline, "settings did not detect RustDesk status");
        std::thread::sleep(Duration::from_millis(10));
        overview = render_desktop(&mut desktop, &context, vec![]);
    };
    assert_settings_layout(
        &context,
        &overview,
        &["管理员密码", "修改密码", "RustDesk 局域网直连", status, "配置直连", "关闭"],
    );
    let password = assert_setting_row(&overview, "管理员密码", "每次启动仅验证一次", "修改密码");
    let rustdesk = assert_setting_row(&overview, "RustDesk 局域网直连", status, "配置直连");
    assert!(password.bottom() < rustdesk.top());
    assert!((password.right() - rustdesk.right()).abs() <= 2.0);

    click(&mut desktop, &context, &overview, "配置直连");
    render_desktop(&mut desktop, &context, vec![]);
    let controls = render_desktop(&mut desktop, &context, vec![]);
    assert_settings_layout(&context, &controls, &["RustDesk 直接 IP 访问", "返回设置"]);
    click(&mut desktop, &context, &controls, "返回设置");
    let overview = render_desktop(&mut desktop, &context, vec![]);
    assert!(text_bounds(&overview, status).is_some());
    click(&mut desktop, &context, &overview, "关闭");
    assert!(text_bounds(&render_desktop(&mut desktop, &context, vec![]), "配置直连").is_none());
}

fn assert_setting_row(output: &FullOutput, title: &str, description: &str, action: &str) -> Rect {
    let title = text_bounds(output, title).unwrap().0;
    let description = text_bounds(output, description).unwrap().0;
    let action = text_bounds(output, action).unwrap().0;
    assert!(title.right().max(description.right()) < action.left());
    assert!((title.top()..=description.bottom()).contains(&action.center().y));
    action
}

fn assert_settings_layout(context: &egui::Context, output: &FullOutput, labels: &[&str]) {
    let dialog = context.memory(|memory| memory.area_rect(egui::Id::unique("settings"))).unwrap();
    assert!(context.content_rect().contains_rect(dialog), "dialog is clipped: {dialog:?}");
    assert!(dialog.height() < 320.0, "dialog didn't fit its contents: {dialog:?}");
    for label in labels {
        let (rect, clip) = text_bounds(output, label).unwrap_or_else(|| panic!("missing {label}"));
        assert!(
            clip.contains_rect(rect) && dialog.contains_rect(rect),
            "{label} is clipped: {rect:?}"
        );
    }
}

fn open_admin(desktop: &mut Desktop, context: &egui::Context) -> FullOutput {
    let output = render_desktop(desktop, context, vec![]);
    click(desktop, context, &output, "管理员");
    render_desktop(desktop, context, vec![])
}

fn open_settings(desktop: &mut Desktop, context: &egui::Context) -> FullOutput {
    let output = render_desktop(desktop, context, vec![]);
    click(desktop, context, &output, "设置");
    render_desktop(desktop, context, vec![]);
    render_desktop(desktop, context, vec![])
}

fn assert_password_dialog_layout(output: &FullOutput) {
    let title = text_bounds(output, "修改登录密码").unwrap().0;
    let current = text_bounds(output, "当前密码").unwrap().0;
    let new = text_bounds(output, "新密码").unwrap().0;
    let confirmation = text_bounds(output, "确认新密码").unwrap().0;
    let (save, clip) = text_bounds(output, "保存密码").unwrap();
    assert!(title.bottom() < current.top() && current.bottom() < new.top());
    assert!(new.right() < confirmation.left());
    assert!((new.top() - confirmation.top()).abs() < 2.0);
    assert!(save.top() > confirmation.bottom() && clip.contains_rect(save));
}

#[test]
fn desktop_keeps_the_profile_locked_if_the_login_record_cannot_be_read() {
    let dir = tempfile::tempdir().unwrap();
    let record = dir.path().join("login");
    fs::write(&record, "damaged").unwrap();
    let profile = dir.path().join("network.toml");
    let mut desktop = desktop_with_record(&record, &profile);
    let context = egui::Context::default();
    theme::install(&context);
    let output = open_admin(&mut desktop, &context);
    for label in ["连接设置", "设置并登录", "登录"] {
        assert!(text_bounds(&output, label).is_none());
    }
    assert!(matches!(desktop.page, Page::Locked(_)));
    assert!(desktop.app.selected.is_none());
}

fn desktop_with_record(record: &std::path::Path, profile: &std::path::Path) -> Desktop {
    Desktop::new(
        App {
            connection: Connection::new(profile.with_file_name("easytier-core")),
            draft: Draft::default(),
            bundled_profile: None,
            selected: None,
            system_hostname: "Mac".into(),
            error: None,
            invitations: invitations::Panel::default(),
            fitted_height: None,
            window: startup::Window::default(),
        },
        Login::open(record.into()),
        Some(profile.into()),
        profile.with_file_name(easytier_ui::classroom::api::CONFIG_FILE),
        Startup::open(record.with_file_name("startup")),
    )
}

const COURSE_CODE: &str = "0123456789ab4def8123456789abcdef";
const COURSE_PASSWORD: &str = "class-pass";

fn classroom_broker(
    path: &'static str,
    authorization: Option<&'static str>,
    body: serde_json::Value,
    reply: serde_json::Value,
) -> (String, std::thread::JoinHandle<()>) {
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::TcpListener,
    };

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let worker = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let mut request = BufReader::new(&mut stream);
        let mut line = String::new();
        request.read_line(&mut line).unwrap();
        assert_eq!(line, format!("POST {path} HTTP/1.1\r\n"));
        let mut auth = None;
        let mut length = 0;
        loop {
            line.clear();
            request.read_line(&mut line).unwrap();
            if line == "\r\n" {
                break;
            }
            let (name, value) = line.split_once(':').unwrap();
            if name.eq_ignore_ascii_case("authorization") {
                auth = Some(value.trim().to_owned());
            }
            if name.eq_ignore_ascii_case("content-length") {
                length = value.trim().parse().unwrap();
            }
        }
        assert_eq!(auth.as_deref(), authorization);
        let mut bytes = vec![0; length];
        request.read_exact(&mut bytes).unwrap();
        assert_eq!(serde_json::from_slice::<serde_json::Value>(&bytes).unwrap(), body);
        let reply = reply.to_string();
        write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{reply}", reply.len())
            .unwrap();
    });
    (address, worker)
}

#[cfg(target_os = "macos")]
fn fake_core(dir: &Path) {
    use std::os::unix::fs::PermissionsExt;
    for (name, script) in [
        (
            "easytier-core",
            "#!/bin/sh\nfor arg; do [ \"$arg\" != --check-config ] || exit 0; done\nexec sleep 30\n",
        ),
        ("easytier-cli", "#!/bin/sh\nexec /bin/cat \"$(dirname \"$0\")/peers.json\"\n"),
    ] {
        let path = dir.join(name);
        fs::write(&path, script).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }
}

fn render_desktop(
    desktop: &mut Desktop,
    context: &egui::Context,
    events: Vec<egui::Event>,
) -> FullOutput {
    let screen_rect = Some(Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(560.0, 430.0)));
    render_ui(context, egui::RawInput { screen_rect, events, ..Default::default() }, |ui| {
        desktop.show(ui)
    })
}

fn click(desktop: &mut Desktop, context: &egui::Context, output: &FullOutput, label: &str) {
    let pos = text_bounds(output, label).unwrap_or_else(|| panic!("missing {label}")).0.center();
    render_desktop(desktop, context, click_events(pos));
}

fn click_events(pos: egui::Pos2) -> Vec<egui::Event> {
    pointer_click(pos, egui::PointerButton::Primary)
}

fn pointer_click(pos: egui::Pos2, button: egui::PointerButton) -> Vec<egui::Event> {
    let event = |pressed| egui::Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    vec![egui::Event::PointerMoved(pos), event(true), event(false)]
}

fn type_password(
    desktop: &mut Desktop,
    context: &egui::Context,
    output: &FullOutput,
    label: &str,
    value: &str,
) {
    click(desktop, context, output, label);
    render_desktop(desktop, context, vec![egui::Event::Text(value.into())]);
}

fn peer(ip: &str, cost: &str) -> easytier_ui::Peer {
    easytier_ui::Peer {
        id: None,
        hostname: String::new(),
        ip: ip.into(),
        cidr: ip.into(),
        cost: cost.into(),
        protocol: String::new(),
        latency: String::new(),
        upload: String::new(),
        download: String::new(),
        loss: String::new(),
        nat: String::new(),
        version: String::new(),
    }
}

#[test]
fn compact_nodes_fit_the_minimum_window_and_copy_only_the_address() {
    let view = easytier_ui::Snapshot {
        peers: vec![
            easytier_ui::Peer {
                id: Some(2),
                hostname: "Teacher-Mac".into(),
                protocol: "udp".into(),
                latency: "21".into(),
                loss: "1.5%".into(),
                ..peer("10.1.2.3/24", "p2p")
            },
            peer("10.1.2.1/24", "local"),
            peer("10.1.2.4/24", "relay(2)"),
            peer("-", "-"),
        ],
    };
    let context = egui::Context::default();
    theme::install(&context);
    let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(MIN_WINDOW_WIDTH, SETUP_HEIGHT));
    let mut detailed = false;
    let rates = easytier_ui::inspect::PeerRates::from([(2, (Some(12300.0), Some(932400.0)))]);
    let mut render = |events| {
        let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
        render_ui(&context, input, |ui| {
            egui::CentralPanel::default().frame(theme::dashboard_page()).show(ui, |ui| {
                peers::table(
                    ui,
                    Some(&view),
                    None,
                    true,
                    &Default::default(),
                    Some(&rates),
                    &mut detailed,
                );
            });
        })
    };
    render(vec![]);
    let compact = render(vec![]);
    let bounds = |label| {
        let (rect, clip) =
            text_bounds(&compact, label).unwrap_or_else(|| panic!("missing {label}"));
        assert!(
            screen.contains_rect(rect) && clip.contains_rect(rect),
            "clipped {label}: {rect:?} inside {clip:?}"
        );
        rect
    };
    for label in [
        "主机名",
        "虚拟 IPv4",
        "远程",
        "路由",
        "协议",
        "udp",
        "延迟",
        "21 ms",
        "丢包",
        "1.5%",
        "上传速率",
        "下载速率",
        "12.3 kB/s",
        "932.4 kB/s",
        "中继",
        "未知",
        "P2P 直连 1",
        "中继 1",
        "列表",
        "表格",
    ] {
        bounds(label);
    }
    assert!(bounds("本机").bottom() < bounds("P2P").top());
    assert!(bounds("上传速率").bottom() <= bounds("下载速率").top());
    assert!(bounds("12.3 kB/s").bottom() <= bounds("932.4 kB/s").top());
    assert!(text_bounds(&compact, "Log").is_none());
    for label in ["路由", "协议", "延迟", "丢包", "上传速率", "下载速率"] {
        render(click_events(bounds(label).center()));
        let sorted = render(vec![]);
        let arrow = text_bounds(&sorted, "↑").unwrap().0;
        assert!((arrow.center().y - bounds(label).center().y).abs() < 4.0, "{label}");
    }
    let name = bounds("Teacher-Mac").center();
    render(click_events(name));
    let details = render(vec![]);
    assert!(text_bounds(&details, "udp").is_some());
    assert!(text_bounds(&details, "NAT 类型").is_some());
    render(click_events(name));
    assert!(text_bounds(&render(vec![]), "NAT 类型").is_none());
    let copy = render(click_events(bounds("10.1.2.3/24").center()));
    assert!(copy.platform_output.commands.iter().any(|command| {
        matches!(command, egui::OutputCommand::CopyText(ip) if ip == "10.1.2.3")
    }));
    assert!(text_bounds(&render(vec![]), "已复制").is_some());
    render(click_events(bounds("表格").center()));
    let full = render(vec![]);
    for label in ["P2P", "udp", "Log", "relay(2)"] {
        assert!(text_bounds(&full, label).is_some(), "missing {label}");
    }
    render(click_events(bounds("列表").center()));
    assert!(text_bounds(&render(vec![]), "Log").is_none());
}

#[test]
fn peer_headers_sort_numbers_pin_local_and_keep_unknowns_last() {
    let mut view = easytier_ui::Snapshot {
        peers: vec![
            peer("10.0.0.1", "local"),
            peer("10.0.0.10", "p2p"),
            peer("10.0.0.2", "p2p"),
            peer("-", "relay(2)"),
        ],
    };
    for (id, node) in view.peers.iter_mut().enumerate() {
        node.id = Some(id as u32);
        node.hostname = format!("node-{id}");
    }
    view.peers[1].upload = "2 MB".into();
    view.peers[2].upload = "90 kB".into();
    let rates = [(1, (Some(900.0), None)), (2, (Some(12_000.0), None))].into();
    let context = egui::Context::default();
    theme::install(&context);
    let render = |events| {
        let screen_rect = Some(Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(960.0, 430.0)));
        render_ui(&context, egui::RawInput { screen_rect, events, ..Default::default() }, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                peers::table(
                    ui,
                    Some(&view),
                    None,
                    false,
                    &Default::default(),
                    Some(&rates),
                    &mut true,
                );
            });
        })
    };
    render(vec![]);
    let output = render(vec![]);
    for label in ["900 B/s", "12.0 kB/s", "下载速率"] {
        assert!(text_bounds(&output, label).is_some(), "missing {label}");
    }
    for (column, order) in [
        ("虚拟 IPv4", [0, 2, 1, 3]),
        ("虚拟 IPv4", [0, 1, 2, 3]),
        ("虚拟 IPv4", [0, 1, 2, 3]),
        ("累计发送", [0, 2, 1, 3]),
        ("上传速率", [0, 1, 2, 3]),
        ("上传速率", [0, 2, 1, 3]),
        ("上传速率", [0, 1, 2, 3]),
    ] {
        render(click_events(text_bounds(&output, column).unwrap().0.center()));
        let sorted = render(vec![]);
        let ys = order.map(|id| text_bounds(&sorted, &format!("node-{id}")).unwrap().0.center().y);
        assert!(ys.windows(2).all(|pair| pair[0] < pair[1]), "{column}: {ys:?}");
    }
}

#[test]
fn peer_details_fit_typical_values_at_default_width() {
    let view = easytier_ui::Snapshot {
        peers: vec![easytier_ui::Peer {
            hostname: "kong-MacAir.local".into(),
            protocol: "udp".into(),
            latency: "1000".into(),
            upload: "137.32 kB".into(),
            download: "44.05 MB".into(),
            loss: "0.0%".into(),
            nat: "Symmetric".into(),
            version: "2.7.1-abcdef0".into(),
            ..peer("192.168.123.254/24", "relay(2)")
        }],
    };
    let context = egui::Context::default();
    theme::install(&context);
    let screen_rect = Some(Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(920.0, 430.0)));
    let render = || {
        render_ui(&context, egui::RawInput { screen_rect, ..Default::default() }, |ui| {
            egui::CentralPanel::default().frame(theme::dashboard_page()).show(ui, |ui| {
                peers::table(ui, Some(&view), None, false, &Default::default(), None, &mut true);
            });
        })
    };
    render();
    let output = render();
    let labels = [
        "192.168.123.254/24",
        "kong-MacAir.local",
        "relay(2)",
        "udp",
        "warn",
        "1000 ms",
        "137.32 kB",
        "44.05 MB",
        "0.0%",
        "Symmetric",
        "2.7.1-abcdef0",
    ];
    for (header, value) in
        [("延迟", labels[5]), ("累计发送", labels[6]), ("累计接收", labels[7]), ("丢包", labels[8])]
    {
        let right = |label| text_bounds(&output, label).unwrap().0.right();
        assert!((right(header) - right(value)).abs() < 2.0, "unaligned {header}");
    }
    for (header, value) in [("虚拟 IPv4", labels[0]), ("主机名", labels[1])] {
        let left = |label| text_bounds(&output, label).unwrap().0.left();
        assert!((left(header) - left(value)).abs() < 2.0, "unaligned {header}");
    }
    for label in labels {
        assert!(output.shapes.iter().any(|shape| {
            matches!(&shape.shape, Shape::Text(text) if text.galley.job.text == label
                && !text.galley.elided && shape.clip_rect.contains_rect(text.visual_bounding_rect()))
        }), "{label} should be fully visible");
    }
}

#[test]
fn peer_table_spreads_columns_evenly_when_resized() {
    let version = "2.7.1-0d9c52b1~-20261115";
    let view = easytier_ui::Snapshot {
        peers: vec![
            easytier_ui::Peer { version: version.into(), ..peer("10.144.77.1/24", "local") },
            peer("10.144.77.2/24", "p2p"),
        ],
    };
    let context = egui::Context::default();
    theme::install(&context);
    let render = |width| {
        let screen_rect = Some(Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 430.0)));
        render_ui(&context, egui::RawInput { screen_rect, ..Default::default() }, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                peers::table(ui, Some(&view), None, true, &Default::default(), None, &mut true);
            });
        })
    };
    let headers = [
        "虚拟 IPv4",
        "主机名",
        "远程",
        "路由",
        "协议",
        "Log",
        "延迟",
        "累计发送",
        "累计接收",
        "丢包",
        "NAT 类型",
        "版本",
    ];
    let layout_at = |width| {
        render(width);
        let output = render(width);
        let centers = headers.map(|header| text_bounds(&output, header).unwrap().0.center());
        let containing = |fill: egui::Color32| {
            output.shapes.iter().find_map(|shape| match &shape.shape {
                Shape::Rect(rect) if rect.fill == fill && rect.rect.contains(centers[0]) => {
                    Some(rect.rect)
                }
                _ => None,
            })
        };
        let band = containing(theme::TABLE_HEADER).expect("header band");
        let card = containing(egui::Color32::WHITE).expect("table card");
        assert!((band.width() - (card.width() - 28.0)).abs() < 8.0);
        (centers, output)
    };
    let (compact, _) = layout_at(920.0);
    for width in [1380.0, 2400.0] {
        let (wide, output) = layout_at(width);
        let share = (width - 920.0) / (headers.len() - 1) as f32;
        for (i, (wide, compact)) in wide.windows(2).zip(compact.windows(2)).enumerate() {
            let growth = (wide[1].x - wide[0].x) - (compact[1].x - compact[0].x);
            assert!(
                (0.6 * share..1.8 * share).contains(&growth),
                "gap after {}: {growth}",
                headers[i]
            );
        }
        assert!(output.shapes.iter().any(|shape| {
            matches!(&shape.shape, Shape::Text(text) if text.galley.job.text == version
                && !text.galley.elided && shape.clip_rect.contains_rect(text.visual_bounding_rect()))
        }), "long version should be fully visible at width {width}");
    }
    assert_eq!(layout_at(920.0).0, compact);
}

#[test]
fn remote_button_connects_on_click_and_shows_actions_on_right_click() {
    use easytier_ui::Snapshot;

    let view = Snapshot {
        peers: vec![
            peer("10.144.77.1", "local"),
            peer("-", "p2p"),
            peer("10.144.77.2", "relay(2)"),
        ],
    };
    for enabled in [false, true] {
        let context = egui::Context::default();
        theme::install(&context);
        let render = |events| {
            let mut action = None;
            let output =
                render_ui(&context, egui::RawInput { events, ..Default::default() }, |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        action = peers::table(
                            ui,
                            Some(&view),
                            None,
                            enabled,
                            &Default::default(),
                            None,
                            &mut false,
                        );
                    });
                });
            (output, action)
        };
        render(vec![]);
        let (output, _) = render(vec![]);
        let route = text_bounds(&output, "中继").unwrap().0;
        let ip = text_bounds(&output, "10.144.77.2").unwrap().0.center();
        let hover = render(vec![egui::Event::PointerMoved(route.center())]).0;
        assert!(hover.shapes.iter().any(|shape| {
            matches!(&shape.shape, Shape::Rect(band) if band.fill == theme::ROW_HOVER
                && band.rect.contains(ip) && band.rect.contains(route.center()))
        }));
        let column = text_bounds(&output, "远程").unwrap().0;
        let button = egui::pos2(column.center().x, route.center().y);
        if !enabled {
            assert!(render(click_events(button)).1.is_none());
        }
        render(pointer_click(ip, egui::PointerButton::Secondary));
        let menu = render(vec![]).0;
        assert_eq!(text_bounds(&menu, "控制对方").is_some(), enabled);
        assert!(text_bounds(&menu, "查看详情").is_some());
        let copy = text_bounds(&menu, "复制 IP").unwrap().0;
        let (copied, action) = render(click_events(copy.center()));
        assert!(action.is_none());
        assert!(copied.platform_output.commands.iter().any(|command| {
            matches!(command, egui::OutputCommand::CopyText(ip) if ip == "10.144.77.2")
        }));
        assert!(text_bounds(&render(vec![]).0, "已复制").is_some());
        if enabled {
            let (_, action) = render(click_events(button));
            assert!(matches!(action, Some(peers::RemoteAction::Connect(targets))
                if targets.peer_ip().to_string() == "10.144.77.2"));
            assert!(text_bounds(&render(vec![]).0, "复制邀请文字").is_none());

            let (_, action) = render(pointer_click(button, egui::PointerButton::Secondary));
            assert!(action.is_none());
            let (menu, _) = render(vec![]);
            assert!(text_bounds(&menu, "控制对方").is_some());
            assert!(text_bounds(&menu, "复制邀请文字").is_some());
            let invite = text_bounds(&menu, "邀请对方控制本机").unwrap().0;
            let control = text_bounds(&menu, "控制对方").unwrap().0;
            assert!((invite.left() - control.left()).abs() < 1.0);
            assert!((24.0..=31.0).contains(&(invite.center().y - control.center().y)));
            let (_, action) = render(click_events(invite.center()));
            assert!(matches!(action, Some(peers::RemoteAction::Invite(targets))
                if targets.invitation().contains("--connect 10.144.77.1 --request-approval")));
        }
    }
}

#[test]
fn duplicate_local_address_is_not_shown_and_remote_waits_for_the_route_to_clear() {
    use easytier_ui::Snapshot;

    let mut view = Snapshot {
        peers: vec![
            peer("10.144.77.1/24", "local"),
            peer("-", "p2p"),
            peer("10.144.77.2/24", "relay(2)"),
            peer("10.144.77.1", "relay(3)"),
        ],
    };
    let context = egui::Context::default();
    theme::install(&context);
    let render = |view: &Snapshot, events| {
        let mut action = None;
        let output = render_ui(&context, egui::RawInput { events, ..Default::default() }, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                action =
                    peers::table(ui, Some(view), None, true, &Default::default(), None, &mut true);
            });
        });
        (output, action)
    };
    for conflict in [true, false] {
        render(&view, vec![]);
        let (output, _) = render(&view, vec![]);
        for label in ["3 个可见节点", "P2P 直连 1", "中继 1"] {
            assert!(text_bounds(&output, label).is_some(), "missing {label}");
        }
        assert!(text_bounds(&output, "relay(3)").is_none());
        let x = text_bounds(&output, "远程").unwrap().0.center().x;
        let y = text_bounds(&output, "relay(2)").unwrap().0.center().y;
        let (_, action) = render(&view, click_events(egui::pos2(x, y)));
        assert_eq!(matches!(action, Some(peers::RemoteAction::Connect(_))), !conflict);
        if conflict {
            view.peers.pop();
        }
    }
}

#[test]
fn remote_launch_suppresses_double_clicks_and_reports_only_process_start() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    let view =
        easytier_ui::Snapshot { peers: vec![peer("10.0.0.1", "local"), peer("10.0.0.2", "p2p")] };
    let target = remote::Targets::for_peer(&view, &view.peers[1]).unwrap();
    let ctx = egui::Context::default();
    theme::install(&ctx);
    let launch = || {
        handoff::open(&ctx, target, |_| {
            CALLS.fetch_add(1, Ordering::SeqCst);
            Ok(())
        })
    };
    launch();
    launch();
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    loop {
        let output = render_ui(&ctx, egui::RawInput::default(), |_| handoff::show(&ctx));
        if text_bounds(&output, "RustDesk 已启动 · 10.0.0.2，请在 RustDesk 中查看连接状态")
            .is_some()
        {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "missing launch feedback");
        std::thread::yield_now();
    }
    launch();
    assert_eq!(CALLS.load(Ordering::SeqCst), 1);
}

#[test]
fn remote_invitation_requires_a_local_choice() {
    for (button, approved) in [("拒绝", false), ("接受并打开 RustDesk", true)] {
        let context = egui::Context::default();
        theme::install(&context);
        let render = |events| {
            let mut result = None;
            let output =
                render_ui(&context, egui::RawInput { events, ..Default::default() }, |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        result = invitations::prompt(ui, "对方设备", "10.144.77.2");
                    });
                });
            (output, result)
        };
        render(vec![]);
        let (output, result) = render(vec![]);
        assert!(result.is_none());
        assert!(text_bounds(&output, "对方设备（10.144.77.2）邀请你控制对方的电脑。").is_some());
        let pos = text_bounds(&output, button).unwrap().0.center();
        assert_eq!(render(click_events(pos)).1, Some(approved));
    }
}

#[test]
fn punch_log_opens_details_for_the_matching_peer() {
    use easytier_ui::{
        Peer, Snapshot,
        connection::{PunchError, PunchFailure},
    };

    let view = Snapshot {
        peers: vec![
            peer("10.144.77.1", "local"),
            Peer { id: Some(20), ..peer("10.144.77.2", "relay(2)") },
            Peer { id: Some(30), ..peer("10.144.77.3", "relay(3)") },
            peer("10.144.77.4", "relay(4)"),
            peer("10.144.77.5", "p2p"),
        ],
    };
    let error = PunchError {
        method: "select_punch_listener".into(),
        reason: "Timeout(Elapsed(()))".into(),
    };
    let failure = PunchFailure { errors: [(error, 3)].into() };
    let empty = PunchFailure::default();
    let logs = [(20, &failure), (30, &empty)].into();
    let context = egui::Context::default();
    theme::install(&context);
    let screen_rect = Some(Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(560.0, 430.0)));
    let render = |events| {
        render_ui(&context, egui::RawInput { screen_rect, events, ..Default::default() }, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                peers::table(ui, Some(&view), None, false, &logs, None, &mut true);
            });
        })
    };

    render(vec![]);
    let output = render(vec![]);
    let header = text_bounds(&output, "Log").unwrap().0;
    // Latency is right-aligned; use the centered Log header as the column anchor.
    let log_column = header.center().x - 20.0..header.center().x + 20.0;
    let log_text: Vec<_> = output
        .shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            Shape::Text(text) => {
                let bounds = text.visual_bounding_rect();
                (log_column.contains(&bounds.center().x) && bounds.top() >= header.top() - 4.0)
                    .then_some(text)
            }
            _ => None,
        })
        .collect();
    let labels: Vec<_> = log_text.iter().map(|text| text.galley.job.text.as_str()).collect();
    assert_eq!(labels, ["Log", "ok", "error", "warn", "warn", "ok"]);
    let ok = &log_text[1].galley.job.sections[0].format;
    let error = &log_text[2].galley.job.sections[0].format;
    let warn = &log_text[3].galley.job.sections[0].format;
    assert!(ok.color.g() > ok.color.r() && ok.underline.is_empty());
    assert!(error.color.r() > error.color.g() && !error.underline.is_empty());
    assert!(warn.color.r() > warn.color.g() && warn.color.g() > error.color.g());
    assert!(!warn.underline.is_empty());

    let link = log_text[2].visual_bounding_rect();
    let route = text_bounds(&output, "relay(2)").unwrap().0;
    assert!((link.center().y - route.center().y).abs() < 5.0);
    let ok_click = render(click_events(log_text[1].visual_bounding_rect().center()));
    assert!(text_bounds(&ok_click, "Timeout(Elapsed(()))").is_none());
    render(click_events(link.center()));
    let details = render(vec![]);
    assert!(text_bounds(&details, "UDP 报错 3 次").is_some());
    assert!(text_bounds(&details, "select_punch_listener ×3").is_some());
    assert!(text_bounds(&details, "Timeout(Elapsed(()))").is_some());

    for (text, route) in log_text[3..5].iter().zip(["当前路由：relay(3)", "当前路由：relay(4)"])
    {
        render(click_events(egui::pos2(4.0, 4.0)));
        render(vec![]);
        render(click_events(text.visual_bounding_rect().center()));
        let details = render(vec![]);
        assert!(text_bounds(&details, route).is_some(), "missing {route}");
        assert!(text_bounds(&details, "尚未建立 P2P 直连，当前通过中继通信。").is_some());
        assert!(text_bounds(&details, "Timeout(Elapsed(()))").is_none());
    }
}

#[test]
fn punch_alert_shows_details_and_retry_only_when_there_is_an_error() {
    use easytier_ui::connection::{PunchError, PunchFailure};

    let error = PunchError { method: "<Nil>".into(), reason: String::new() };
    let failure = PunchFailure { errors: [(error, 1)].into() };
    for has_error in [false, true] {
        let context = egui::Context::default();
        let output = render_ui(&context, egui::RawInput::default(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let failures = has_error.then_some((20, "kong-mac", &failure));
                assert!(peers::punch_alerts(ui, failures.into_iter()).is_none());
            });
        });
        for label in
            ["kong-mac：UDP 打洞信令报错 1 次", "1 次未识别 RPC 服务或方法（<Nil>）", "重连并重试"]
        {
            assert_eq!(text_bounds(&output, label).is_some(), has_error);
        }
    }
}

#[cfg(target_os = "macos")]
#[test]
fn system_chinese_font_renders_without_owning_the_font_bytes() {
    let context = egui::Context::default();
    theme::install(&context);
    render_ui(&context, egui::RawInput::default(), |ui| {
        ui.ctx().fonts_mut(|fonts| {
            let data = &fonts.definitions().font_data["system-cjk"];
            assert!(std::ptr::eq(data.bytes(), theme::system_font().unwrap().bytes()));
            assert!(fonts.has_glyphs(&egui::FontId::proportional(14.0), "连接　香港　網路"));
        });
    });
}

#[test]
fn connection_polling_slows_after_startup_and_stops_on_disconnect() {
    for status in [Status::Checking, Status::Authorizing, Status::Retrying] {
        assert_eq!(connection_poll_delay(status), Some(Duration::from_millis(150)));
    }
    assert_eq!(connection_poll_delay(Status::Running), Some(Duration::from_secs(2)));
    assert_eq!(connection_poll_delay(Status::Stopped), None);
}

fn render_connection_page(app: &mut App, size: [f32; 2]) -> FullOutput {
    let screen_rect = Some(Rect::from_min_size(egui::Pos2::ZERO, size.into()));
    let context = egui::Context::default();
    theme::install(&context);
    render_ui(
        &context,
        egui::RawInput { screen_rect, system_theme: Some(egui::Theme::Dark), ..Default::default() },
        |ui| {
            egui::CentralPanel::default()
                .frame(theme::page())
                .show(ui, |ui| app.connection_page(ui, &mut settings::Panel::default()));
        },
    )
}

fn text_bounds(output: &FullOutput, label: &str) -> Option<(Rect, Rect)> {
    output.shapes.iter().find_map(|shape| match &shape.shape {
        Shape::Text(text) if text.galley.job.text == label => {
            Some((text.visual_bounding_rect(), shape.clip_rect))
        }
        _ => None,
    })
}
