use super::*;
use egui::{FullOutput, Rect, Shape};
use std::fs;

#[test]
fn connection_page_distinguishes_input_from_profile_details_and_keeps_connect_in_view() {
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path().join("network.toml");
    fs::write(&profile, "hostname = 'Mac'").unwrap();
    let mut app = App {
        connection: Connection::new(dir.path().join("easytier-core")),
        draft: Draft { hostname: "Mac".into(), ..Draft::default() },
        selected: None,
        system_hostname: "Mac".into(),
        error: Some("配置加载失败。\n".repeat(30)),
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

#[test]
fn desktop_requires_password_setup_then_login_before_loading_the_profile() {
    let dir = tempfile::tempdir().unwrap();
    let record = dir.path().join("login");
    let profile = dir.path().join("network.toml");
    fs::write(&profile, "hostname = 'Mac'").unwrap();
    let password = "valid local password";

    let mut desktop = locked_desktop(&record, &profile);
    let context = egui::Context::default();
    theme::install(&context);
    let output = render_desktop(&mut desktop, &context, vec![]);
    assert!(text_bounds(&output, "确认密码").is_some());
    assert!(text_bounds(&output, "连接设置").is_none());
    assert!(desktop.app.selected.is_none());
    type_password(&mut desktop, &context, &output, "输入密码", password);
    type_password(&mut desktop, &context, &output, "再输入一次", password);
    click(&mut desktop, &context, &output, "设置并登录");
    assert!(desktop.login.is_none());
    assert_eq!(desktop.app.selected.as_ref().unwrap().0, profile);

    let mut desktop = locked_desktop(&record, &profile);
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
fn desktop_keeps_the_profile_locked_if_the_login_record_cannot_be_read() {
    let dir = tempfile::tempdir().unwrap();
    let record = dir.path().join("login");
    fs::write(&record, "damaged").unwrap();
    let profile = dir.path().join("network.toml");
    let mut desktop = locked_desktop(&record, &profile);
    let context = egui::Context::default();
    theme::install(&context);
    let output = render_desktop(&mut desktop, &context, vec![]);
    for label in ["连接设置", "设置并登录", "登录"] {
        assert!(text_bounds(&output, label).is_none());
    }
    assert!(desktop.login.is_some());
    assert_eq!(desktop.profile.as_deref(), Some(profile.as_path()));
}

fn locked_desktop(record: &std::path::Path, profile: &std::path::Path) -> Desktop {
    Desktop {
        app: App {
            connection: Connection::new(profile.with_file_name("easytier-core")),
            draft: Draft::default(),
            selected: None,
            system_hostname: "Mac".into(),
            error: None,
        },
        login: Some(unlock::Form::new(Login::open(record.into()))),
        profile: Some(profile.into()),
    }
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
    let button = |pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    render_desktop(
        desktop,
        context,
        vec![egui::Event::PointerMoved(pos), button(true), button(false)],
    );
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

#[test]
fn punch_alert_shows_details_and_retry_only_when_there_is_an_error() {
    use easytier_ui::connection::PunchFailure;

    for has_error in [false, true] {
        let context = egui::Context::default();
        let output = context.run(egui::RawInput::default(), |context| {
            egui::CentralPanel::default().show(context, |ui| {
                let failures = has_error.then_some((
                    20,
                    "kong-mac",
                    PunchFailure { count: 1, unrecognized: 1 },
                ));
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
                .show(context, |ui| app.connection_page(ui));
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
