use eframe::egui::{self, Color32, Frame, RichText, Stroke};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub const PALE: Color32 = Color32::from_rgb(196, 212, 236);
pub const MINT: Color32 = Color32::from_rgb(131, 236, 189);
pub const AMBER: Color32 = Color32::from_rgb(255, 218, 145);
pub const MUTED: Color32 = Color32::from_rgb(77, 96, 122);
pub const SURFACE: Color32 = Color32::from_rgb(246, 248, 252);
pub const BORDER: Color32 = Color32::from_rgb(218, 226, 239);
const INK: Color32 = Color32::from_rgb(22, 38, 65);
const NAVY: Color32 = Color32::from_rgb(20, 38, 66);
const BLUE: Color32 = Color32::from_rgb(35, 83, 183);
const INPUT_FILL: Color32 = Color32::from_rgb(237, 244, 254);
const INPUT_BORDER: Color32 = Color32::from_rgb(118, 137, 163);

pub fn install(context: &egui::Context) {
    let mut style = egui::Style { visuals: egui::Visuals::light(), ..Default::default() };
    style.visuals.override_text_color = Some(INK);
    style.visuals.selection.stroke = Stroke::new(2.0_f32, BLUE);
    style.visuals.selection.bg_fill = Color32::from_rgb(216, 230, 255);
    style.spacing.item_spacing = egui::vec2(10.0, 7.0);
    style.spacing.button_padding = egui::vec2(13.0, 6.0);
    style.spacing.interact_size.y = 32.0;
    for widget in [&mut style.visuals.widgets.inactive, &mut style.visuals.widgets.hovered] {
        widget.corner_radius = 7.into();
        widget.bg_stroke = Stroke::new(1.0_f32, BORDER);
    }
    context.set_theme(egui::Theme::Light);
    context.set_style_of(egui::Theme::Light, style);
    load_font(context);
}

pub fn page() -> Frame {
    Frame::new().fill(SURFACE).inner_margin(20)
}

pub fn banner() -> Frame {
    Frame::new().fill(NAVY).corner_radius(14).inner_margin(20)
}

pub fn card() -> Frame {
    Frame::new()
        .fill(Color32::WHITE)
        .corner_radius(12)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .inner_margin(18)
}

pub fn badge(ui: &mut egui::Ui, label: &str, color: Color32) {
    Frame::new()
        .fill(Color32::from_rgb(44, 63, 91))
        .corner_radius(20)
        .inner_margin(egui::Margin::symmetric(10, 5))
        .show(ui, |ui| {
            ui.label(RichText::new(format!("●  {label}")).color(color).strong());
        });
}

pub fn offline_badge(ui: &mut egui::Ui) {
    Frame::new()
        .fill(Color32::from_rgb(230, 236, 245))
        .corner_radius(12)
        .inner_margin(egui::Margin::symmetric(10, 5))
        .show(ui, |ui| {
            ui.label(RichText::new("●  未连接").small().color(MUTED));
        });
}

pub fn primary(label: &str) -> egui::Button<'_> {
    egui::Button::new(RichText::new(label).strong().color(Color32::WHITE))
        .fill(BLUE)
        .corner_radius(8)
}

pub fn field(ui: &mut egui::Ui, label: &str, hint: &str, value: &mut String, password: bool) {
    let label = ui.label(RichText::new(label).strong());
    ui.scope(|ui| {
        let widgets = &mut ui.visuals_mut().widgets;
        widgets.inactive.bg_stroke = Stroke::new(1.0_f32, INPUT_BORDER);
        widgets.hovered.bg_stroke = Stroke::new(1.0_f32, BLUE);
        widgets.active.corner_radius = 7.into();
        ui.add_sized(
            [ui.available_width(), 40.0],
            egui::TextEdit::singleline(value)
                .background_color(INPUT_FILL)
                .hint_text(RichText::new(hint).color(MUTED))
                .password(password)
                .margin(10),
        )
        .labelled_by(label.id);
    });
}

pub fn hint(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).small().color(MUTED));
}

pub fn profile_summary(ui: &mut egui::Ui, network: &str, path: &Path) {
    Frame::new().fill(SURFACE).corner_radius(8).inner_margin(14).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        caption(ui, "组网名称", network);
        ui.add_space(5.0);
        hint(ui, "配置文件 · TOML");
        let file = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy();
        ui.add(egui::Label::new(file.as_ref()).truncate())
            .on_hover_text(path.display().to_string());
    });
}

pub fn caption(ui: &mut egui::Ui, label: &str, value: &str) {
    ui.label(RichText::new(label).small().color(MUTED));
    ui.add(egui::Label::new(RichText::new(value).strong()).truncate()).on_hover_text(value);
}

pub fn notice(ui: &mut egui::Ui, message: &str) {
    Frame::new().fill(Color32::from_rgb(255, 243, 231)).corner_radius(8).inner_margin(10).show(
        ui,
        |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(RichText::new(message).color(Color32::from_rgb(139, 60, 21)));
        },
    );
}

fn load_font(context: &egui::Context) {
    #[cfg(target_os = "macos")]
    let paths = [
        PathBuf::from("/System/Library/Fonts/STHeiti Medium.ttc"),
        PathBuf::from("/System/Library/Fonts/Hiragino Sans GB.ttc"),
    ];
    #[cfg(windows)]
    let paths = {
        let fonts =
            PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into()))
                .join("Fonts");
        [fonts.join("msyh.ttc"), fonts.join("simsun.ttc")]
    };
    if let Some(data) = paths.iter().find_map(|path| fs::read(path).ok()) {
        let mut fonts = egui::FontDefinitions::default();
        let name = "system-cjk".to_owned();
        fonts.font_data.insert(name.clone(), egui::FontData::from_owned(data).into());
        fonts.families.entry(egui::FontFamily::Proportional).or_default().push(name);
        context.set_fonts(fonts);
    }
}
