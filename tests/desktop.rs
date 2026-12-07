use super::*;
use egui::{FullOutput, Rect, Shape};
use std::fs;

#[test]
fn viewport_uses_the_bundled_app_icon() {
    let icon = viewport().unwrap().icon.expect("desktop icon");
    assert_eq!((icon.width, icon.height), (1024, 1024));
    assert_eq!(icon.rgba[3], 0);
    let center = ((icon.height / 2 * icon.width + icon.width / 2) * 4) as usize;
    assert_eq!(&icon.rgba[center..center + 4], &[0x16, 0x26, 0x46, 0xff]);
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
    use std::{os::unix::fs::PermissionsExt, thread, time::Instant};

    let dir = tempfile::tempdir().unwrap();
    let contents = dir.path().join("EasyTier UI.app/Contents");
    let executable = contents.join("MacOS/easytier-ui");
    let resources = contents.join("Resources");
    assert!(bundled_profile(&executable).unwrap().is_none());
    fs::create_dir_all(&resources).unwrap();
    let profile = resources.join("network.toml");
    fs::write(&profile, "[network_identity]\nnetwork_name = 'bundled-network'\n").unwrap();
    for (name, script) in [
        (
            "easytier-core",
            "#!/bin/sh\nfor arg; do [ \"$arg\" != --check-config ] || exit 0; done\nexec sleep 30\n",
        ),
        ("easytier-cli", "#!/bin/sh\nprintf '[]'\n"),
    ] {
        let path = profile.with_file_name(name);
        fs::write(&path, script).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }

    let mut desktop = desktop_with_record(&dir.path().join("login"), &profile);
    desktop.profile = None;
    desktop.app.bundled_profile = bundled_profile(&executable).unwrap();
    let context = egui::Context::default();
    theme::install(&context);
    let locked = render_desktop(&mut desktop, &context, vec![]);
    assert!(text_bounds(&locked, "组网节点").is_none());
    assert_eq!(desktop.app.connection.status(), Status::Stopped);

    desktop.enter();
    assert_eq!(desktop.app.selected.as_ref().unwrap().0, profile);
    assert_eq!(desktop.app.connection.status(), Status::Checking);
    let deadline = Instant::now() + Duration::from_secs(3);
    let running = loop {
        let output = render_desktop(&mut desktop, &context, vec![]);
        assert!(text_bounds(&output, "连接设置").is_none());
        assert!(text_bounds(&output, "组网节点").is_some());
        if desktop.app.connection.status() == Status::Running {
            break output;
        }
        assert!(Instant::now() < deadline, "{:?}", desktop.app.error);
        thread::sleep(Duration::from_millis(10));
    };
    assert!(text_bounds(&running, "bundled-network").is_some());
    let summary_top = text_bounds(&running, "组网名称").unwrap().0.top();
    assert!(summary_top < 76.0, "summary starts at {summary_top}");
    assert!(text_bounds(&running, "EasyTier").is_none());
    assert!(text_bounds(&running, "虚拟组网").is_none());
    let [refresh, disconnect, settings] =
        ["刷新节点", "断开", "设置"].map(|label| text_bounds(&running, label).unwrap().0);
    for button in [refresh, disconnect] {
        assert!((button.center().y - settings.center().y).abs() < 2.0);
    }
    click(&mut desktop, &context, &running, "断开");
    let offline = render_desktop(&mut desktop, &context, vec![]);
    assert_eq!(desktop.app.connection.status(), Status::Stopped);
    assert!(text_bounds(&offline, "组网节点").is_some());
    assert!(text_bounds(&offline, "连接设置").is_none());
    let status = text_bounds(&offline, "● 未连接").unwrap().0;
    let connect = text_bounds(&offline, "连接").unwrap().0;
    assert!(status.right() < connect.left());
    assert!((status.center().y - connect.center().y).abs() < 2.0);
    click(&mut desktop, &context, &offline, "连接");
    assert_eq!(desktop.app.connection.status(), Status::Checking);
}

#[test]
fn desktop_requires_password_setup_then_login_before_loading_the_profile() {
    let dir = tempfile::tempdir().unwrap();
    let record = dir.path().join("login");
    let profile = dir.path().join("network.toml");
    fs::write(&profile, "hostname = 'Mac'").unwrap();
    let password = "1234";

    let mut desktop = desktop_with_record(&record, &profile);
    let context = egui::Context::default();
    theme::install(&context);
    let output = render_desktop(&mut desktop, &context, vec![]);
    assert!(text_bounds(&output, "确认密码").is_some());
    assert!(text_bounds(&output, "连接设置").is_none());
    assert!(text_bounds(&output, "设置").is_none());
    assert!(desktop.app.selected.is_none());
    type_password(&mut desktop, &context, &output, "输入密码", password);
    type_password(&mut desktop, &context, &output, "再输入一次", password);
    click(&mut desktop, &context, &output, "设置并登录");
    assert!(desktop.unlock.is_none());
    assert_eq!(desktop.app.selected.as_ref().unwrap().0, profile);

    let mut desktop = desktop_with_record(&record, &profile);
    let context = egui::Context::default();
    theme::install(&context);
    let output = render_desktop(&mut desktop, &context, vec![]);
    assert!(text_bounds(&output, "确认密码").is_none());
    type_password(&mut desktop, &context, &output, "输入密码", "wrong password");
    click(&mut desktop, &context, &output, "登录");
    let denied = render_desktop(&mut desktop, &context, vec![]);
    assert!(text_bounds(&denied, "登录密码错误").is_some());
    assert!(text_bounds(&denied, "连接设置").is_none());
    type_password(&mut desktop, &context, &denied, "输入密码", password);
    click(&mut desktop, &context, &denied, "登录");
    let unlocked = render_desktop(&mut desktop, &context, vec![]);
    assert!(text_bounds(&unlocked, "登录").is_none());
    assert!(text_bounds(&unlocked, "连接设置").is_some());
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
    let output = render(&mut desktop);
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
    assert!(desktop.unlock.is_none());
    assert_eq!(desktop.app.selected.as_ref().unwrap().0, profile);
    Login::open(record).unwrap().authenticate("abcd", "").unwrap();
}

#[test]
fn desktop_skips_login_on_a_trusted_device_and_can_restore_it() {
    let dir = tempfile::tempdir().unwrap();
    let record = dir.path().join("login");
    let profile = dir.path().join("network.toml");
    fs::write(&profile, "hostname = 'Mac'").unwrap();
    let mut login = Login::open(record.clone()).unwrap();
    login.authenticate("1234", "1234").unwrap();

    let mut desktop = desktop_with_record(&record, &profile);
    let context = egui::Context::default();
    theme::install(&context);
    let output = render_desktop(&mut desktop, &context, vec![]);
    type_password(&mut desktop, &context, &output, "输入密码", "1234");
    click(&mut desktop, &context, &output, "登录");
    toggle_password_login(&mut desktop, &context, "关闭密码登录", "确认关闭");

    let mut desktop = desktop_with_record(&record, &profile);
    let context = egui::Context::default();
    theme::install(&context);
    let output = render_desktop(&mut desktop, &context, vec![]);
    assert!(text_bounds(&output, "登录").is_none());
    assert!(text_bounds(&output, "连接设置").is_some());
    assert_eq!(desktop.app.selected.as_ref().unwrap().0, profile);
    toggle_password_login(&mut desktop, &context, "开启密码登录", "确认开启");
    assert!(desktop.unlock.is_none());
    assert!(desktop_with_record(&record, &profile).unlock.is_some());
}

#[test]
fn desktop_shows_rustdesk_status_before_opening_direct_ip_controls() {
    let dir = tempfile::tempdir().unwrap();
    let record = dir.path().join("login");
    let mut login = Login::open(record.clone()).unwrap();
    login.authenticate("1234", "1234").unwrap();
    login.set_password_required(false, "1234").unwrap();

    let mut desktop = desktop_with_record(&record, &dir.path().join("network.toml"));
    let context = egui::Context::default();
    theme::install(&context);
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
        &[
            "密码登录",
            "修改密码",
            "开启密码登录",
            "RustDesk 局域网直连",
            status,
            "配置直连",
            "关闭",
        ],
    );
    let password = assert_setting_row(&overview, "密码登录", "启动时无需密码", "开启密码登录");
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
    let dialog = context.memory(|memory| memory.area_rect(egui::Id::new("settings"))).unwrap();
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

fn toggle_password_login(
    desktop: &mut Desktop,
    context: &egui::Context,
    toggle: &str,
    action: &str,
) {
    let overview = open_settings(desktop, context);
    click(desktop, context, &overview, toggle);
    render_desktop(desktop, context, vec![]);
    let prompt = render_desktop(desktop, context, vec![]);
    type_password(desktop, context, &prompt, "输入当前密码", "1234");
    click(desktop, context, &prompt, action);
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
    let output = render_desktop(&mut desktop, &context, vec![]);
    for label in ["连接设置", "设置并登录", "登录"] {
        assert!(text_bounds(&output, label).is_none());
    }
    assert!(desktop.unlock.is_some());
    assert_eq!(desktop.profile.as_deref(), Some(profile.as_path()));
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
        },
        Login::open(record.into()),
        Some(profile.into()),
    )
}

fn render_desktop(
    desktop: &mut Desktop,
    context: &egui::Context,
    events: Vec<egui::Event>,
) -> FullOutput {
    let screen_rect = Some(Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(560.0, 430.0)));
    context.run(egui::RawInput { screen_rect, events, ..Default::default() }, |context| {
        desktop.show(context)
    })
}

fn click(desktop: &mut Desktop, context: &egui::Context, output: &FullOutput, label: &str) {
    let pos = text_bounds(output, label).unwrap_or_else(|| panic!("missing {label}")).0.center();
    render_desktop(desktop, context, click_events(pos));
}

fn click_events(pos: egui::Pos2) -> Vec<egui::Event> {
    let button = |pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    vec![egui::Event::PointerMoved(pos), button(true), button(false)]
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
fn peer_columns_fit_typical_values_in_a_compact_view() {
    let view = easytier_ui::Snapshot {
        peers: vec![easytier_ui::Peer {
            hostname: "kong-MacAir.local".into(),
            protocol: "udp".into(),
            latency: "123".into(),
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
        context.run(egui::RawInput { screen_rect, ..Default::default() }, |context| {
            egui::CentralPanel::default().show(context, |ui| {
                peers::table(ui, Some(&view), None, false, &Default::default());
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
        "123 ms",
        "137.32 kB",
        "44.05 MB",
        "0.0%",
        "Symmetric",
        "2.7.1-abcdef0",
    ];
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
        context.run(egui::RawInput { screen_rect, ..Default::default() }, |context| {
            egui::CentralPanel::default().show(context, |ui| {
                peers::table(ui, Some(&view), None, true, &Default::default());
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
        let band = containing(theme::BORDER).expect("header band");
        let card = containing(egui::Color32::WHITE).expect("table card");
        assert!((band.width() - (card.width() - 36.0)).abs() < 8.0);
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
fn remote_menu_is_left_of_route_and_offers_both_directions() {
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
            let output = context.run(egui::RawInput { events, ..Default::default() }, |context| {
                egui::CentralPanel::default().show(context, |ui| {
                    action = peers::table(ui, Some(&view), None, enabled, &Default::default());
                });
            });
            (output, action)
        };
        render(vec![]);
        let (output, _) = render(vec![]);
        let route = text_bounds(&output, "relay(2)").unwrap().0;
        let buttons: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                Shape::Text(text) if text.galley.job.text == "远程" => {
                    Some(text.visual_bounding_rect())
                }
                _ => None,
            })
            .collect();
        assert_eq!(buttons.len(), if enabled { 2 } else { 1 });
        if enabled {
            let button = buttons[1];
            assert!(button.right() < route.left());
            assert!((button.center().y - route.center().y).abs() < 5.0);
            render(click_events(button.center()));
            let (menu, _) = render(vec![]);
            assert!(text_bounds(&menu, "控制对方").is_some());
            assert!(text_bounds(&menu, "复制邀请文字").is_some());
            let invite = text_bounds(&menu, "发邀请：请对方控制本机").unwrap().0;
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
    let render = |view: &Snapshot| {
        context.run(egui::RawInput::default(), |context| {
            egui::CentralPanel::default().show(context, |ui| {
                peers::table(ui, Some(view), None, true, &Default::default());
            });
        })
    };
    for conflict in [true, false] {
        render(&view);
        let output = render(&view);
        assert!(text_bounds(&output, "3 个可见节点").is_some());
        assert!(text_bounds(&output, "relay(3)").is_none());
        assert_eq!(
            output
                .shapes
                .iter()
                .filter(|shape| {
                    matches!(&shape.shape, Shape::Text(text) if text.galley.job.text == "远程")
                })
                .count(),
            if conflict { 1 } else { 2 },
        );
        if conflict {
            view.peers.pop();
        }
    }
}

#[test]
fn remote_invitation_requires_a_local_choice() {
    for (button, approved) in [("拒绝", false), ("接受并打开 RustDesk", true)] {
        let context = egui::Context::default();
        theme::install(&context);
        let render = |events| {
            let mut result = None;
            let output = context.run(egui::RawInput { events, ..Default::default() }, |context| {
                egui::CentralPanel::default().show(context, |ui| {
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
        context.run(egui::RawInput { screen_rect, events, ..Default::default() }, |context| {
            egui::CentralPanel::default().show(context, |ui| {
                peers::table(ui, Some(&view), None, false, &logs);
            });
        })
    };

    render(vec![]);
    let output = render(vec![]);
    let header = text_bounds(&output, "Log").unwrap().0;
    let latency = text_bounds(&output, "延迟").unwrap().0;
    let log_column = header.left() - 4.0..latency.left() - 4.0;
    assert!(log_column.end - log_column.start < 60.0);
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
        render(click_events(header.center()));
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
        let output = context.run(egui::RawInput::default(), |context| {
            egui::CentralPanel::default().show(context, |ui| {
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
    let _ = context.run(egui::RawInput::default(), |context| {
        context.fonts_mut(|fonts| {
            let data = &fonts.definitions().font_data["system-cjk"];
            assert!(matches!(&data.font, std::borrow::Cow::Borrowed(_)));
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
    context.run(
        egui::RawInput { screen_rect, system_theme: Some(egui::Theme::Dark), ..Default::default() },
        |context| {
            egui::CentralPanel::default()
                .frame(theme::page())
                .show(context, |ui| app.connection_page(ui, &mut settings::Panel::default()));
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
