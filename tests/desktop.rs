use super::*;
use egui::{FullOutput, Rect, Shape};
use std::fs;

#[test]
fn login_distinguishes_input_from_profile_details_and_keeps_connect_in_view() {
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
            let output = render_login(&mut app, size);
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

fn render_login(app: &mut App, size: [f32; 2]) -> FullOutput {
    let screen_rect = Some(Rect::from_min_size(egui::Pos2::ZERO, size.into()));
    let context = egui::Context::default();
    theme::install(&context);
    context.run(
        egui::RawInput { screen_rect, system_theme: Some(egui::Theme::Dark), ..Default::default() },
        |context| {
            egui::CentralPanel::default().frame(theme::page()).show(context, |ui| app.login(ui));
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
