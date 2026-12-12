use super::*;
use crate::desktop::tests::render_ui;
use egui::{FullOutput, Shape};

#[test]
fn offers_only_the_action_that_matches_the_detected_state() {
    for (enabled, status, action, hidden) in [
        (true, "当前状态：已开启", "关闭直连", "启用直连"),
        (false, "当前状态：已关闭", "启用直连", "关闭直连"),
    ] {
        let output = render(Some(Ok(enabled)));
        assert!(has_label(&output, status));
        assert!(has_label(&output, action));
        assert!(!has_label(&output, hidden));
        assert!(!has_label(&output, "授权读取"));
    }
}

#[test]
fn summarizes_status_for_the_settings_overview() {
    let dir = tempfile::tempdir().unwrap();
    let mut startup = super::super::Startup::open(dir.path().join("startup"));
    for (result, status) in [
        (None, CHECKING),
        (Some(Ok(true)), "当前状态：已开启"),
        (Some(Ok(false)), "当前状态：已关闭"),
        (Some(Err(io::Error::other("无法读取配置"))), "当前状态：未知"),
    ] {
        let rustdesk = RustDesk { result, ..Default::default() };
        let output = render_ui(&egui::Context::default(), egui::RawInput::default(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                super::super::overview(ui, &rustdesk, &mut startup, &mut None);
            });
        });
        assert!(has_label(&output, status));
    }
}

#[test]
fn does_not_offer_a_change_before_the_state_is_known() {
    let checking = render(None);
    let failed = render(Some(Err(io::Error::other("无法读取配置"))));
    assert!(!has_label(&checking, "授权读取"));
    assert!(has_label(&failed, "授权读取"));
    for output in [&checking, &failed] {
        assert!(!has_label(output, "启用直连"));
        assert!(!has_label(output, "关闭直连"));
    }
    let back = label_x(&checking, "返回设置").unwrap();
    assert_eq!(label_x(&render(Some(Ok(true))), "返回设置"), Some(back));
}

fn render(result: Option<io::Result<bool>>) -> FullOutput {
    let mut page = RustDesk { result, ..Default::default() };
    render_ui(&egui::Context::default(), egui::RawInput::default(), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            page.show(ui);
        });
    })
}

fn has_label(output: &FullOutput, label: &str) -> bool {
    label_x(output, label).is_some()
}

fn label_x(output: &FullOutput, label: &str) -> Option<f32> {
    output.shapes.iter().find_map(|shape| match &shape.shape {
        Shape::Text(text) if text.galley.job.text == label => {
            Some(text.visual_bounding_rect().left())
        }
        _ => None,
    })
}
