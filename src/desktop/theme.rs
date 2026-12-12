use eframe::egui::{self, Color32, Frame, RichText, Stroke};
use std::{
    path::Path,
    time::{Duration, Instant},
};

pub const SUCCESS: Color32 = Color32::from_rgb(21, 115, 63);
pub const WARNING: Color32 = Color32::from_rgb(146, 87, 0);
pub const MUTED: Color32 = Color32::from_rgb(77, 96, 122);
pub const SURFACE: Color32 = Color32::from_rgb(247, 249, 252);
pub const BORDER: Color32 = Color32::from_rgb(224, 230, 239);
pub const TABLE_HEADER: Color32 = Color32::from_rgb(237, 242, 249);
pub const ROW_HOVER: Color32 = Color32::from_rgb(228, 239, 255);
pub const INK: Color32 = Color32::from_rgb(23, 34, 54);
pub const BLUE: Color32 = Color32::from_rgb(35, 83, 183);
const INPUT_FILL: Color32 = Color32::from_rgb(248, 250, 253);
const INPUT_BORDER: Color32 = Color32::from_rgb(209, 219, 232);
pub const NAVY: Color32 = Color32::from_rgb(22, 38, 70);
pub const MINT: Color32 = Color32::from_rgb(180, 247, 232);

pub fn install(context: &egui::Context) {
    let mut style = egui::Style { visuals: egui::Visuals::light(), ..Default::default() };
    style.visuals.override_text_color = Some(INK);
    style.visuals.selection.stroke = Stroke::new(2.0_f32, BLUE);
    style.visuals.selection.bg_fill = Color32::from_rgb(216, 230, 255);
    style.spacing.item_spacing = egui::vec2(10.0, 7.0);
    style.spacing.button_padding = egui::vec2(13.0, 6.0);
    style.spacing.interact_size.y = 32.0;
    let widgets = &mut style.visuals.widgets;
    for (widget, fill, border) in [
        (&mut widgets.inactive, Color32::WHITE, BORDER),
        (&mut widgets.hovered, INPUT_FILL, Color32::from_rgb(171, 192, 225)),
        (&mut widgets.active, Color32::from_rgb(216, 230, 255), BLUE),
    ] {
        widget.corner_radius = 6.into();
        widget.weak_bg_fill = fill;
        widget.bg_stroke = Stroke::new(1.0_f32, border);
        widget.expansion = 0.0;
    }
    context.set_theme(egui::Theme::Light);
    context.set_style_of(egui::Theme::Light, style);
    load_font(context);
}

pub fn page() -> Frame {
    Frame::new().fill(SURFACE).inner_margin(20)
}

pub fn dashboard_page() -> Frame {
    page().inner_margin(egui::Margin { top: 8, ..egui::Margin::same(12) })
}

pub fn card() -> Frame {
    Frame::new()
        .fill(Color32::WHITE)
        .corner_radius(12)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .inner_margin(18)
}

pub fn centered<R>(ui: &mut egui::Ui, width: f32, contents: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.vertical_centered(|ui| {
        let width = width.min(ui.available_width());
        ui.allocate_ui_with_layout(
            egui::vec2(width, 0.0),
            egui::Layout::top_down(egui::Align::Min),
            contents,
        )
        .inner
    })
    .inner
}

pub fn title(ui: &mut egui::Ui, title: &str) {
    ui.label(RichText::new(title).size(26.0).strong().color(INK));
}

pub fn tab(label: &str, selected: bool) -> egui::Button<'_> {
    let text = RichText::new(label).size(14.0).color(if selected { BLUE } else { MUTED });
    let text = if selected { text.strong() } else { text };
    egui::Button::new(text).frame(selected).selected(selected).min_size(egui::vec2(66.0, 30.0))
}

pub fn wordmark(ui: &mut egui::Ui) {
    let (_, rect) = ui.allocate_space(egui::vec2(28.0, 28.0));
    ui.painter().rect_filled(rect, 7, NAVY);
    network_mark(ui.painter(), rect.center(), 9.0, MINT);
    ui.label(RichText::new("EasyTier").size(16.0).strong().color(INK));
}

pub fn network_mark(painter: &egui::Painter, center: egui::Pos2, radius: f32, color: Color32) {
    let points = [0.0_f32, 1.0, 2.0, 3.0, 4.0, 5.0].map(|step| {
        let angle = (step - 1.5) * std::f32::consts::TAU / 6.0;
        center + radius * egui::vec2(angle.cos(), angle.sin())
    });
    let link = Stroke::new(1.0_f32, color.gamma_multiply(0.55));
    painter.add(egui::Shape::closed_line(points.to_vec(), link));
    for point in points {
        painter.line_segment([center, point], link);
        painter.circle_filled(point, radius * 0.14, color);
    }
    painter.circle_filled(center, radius * 0.18, color);
}

pub fn status(ui: &mut egui::Ui, label: &str, accent: Color32) {
    Frame::new()
        .fill(Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 16))
        .corner_radius(12)
        .inner_margin(egui::Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.label(RichText::new(format!("● {label}")).size(12.0).color(accent));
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

pub fn field(
    ui: &mut egui::Ui,
    label: &str,
    hint: &str,
    value: &mut String,
    password: bool,
) -> egui::Response {
    let label = ui.label(RichText::new(label).strong());
    ui.scope(|ui| {
        let widgets = &mut ui.visuals_mut().widgets;
        widgets.inactive.bg_stroke = Stroke::new(1.0_f32, INPUT_BORDER);
        widgets.hovered.bg_stroke = Stroke::new(1.0_f32, BLUE);
        widgets.active.corner_radius = 7.into();
        let response = ui
            .add_sized(
                [ui.available_width(), 40.0],
                egui::TextEdit::singleline(value)
                    .background_color(INPUT_FILL)
                    .hint_text(RichText::new(hint).color(MUTED))
                    .password(password)
                    .margin(10),
            )
            .labelled_by(label.id);
        // Password masking does not clear egui's plaintext undo history.
        if password && let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), response.id) {
            state.clear_undoer();
            state.store(ui.ctx(), response.id);
        }
        response
    })
    .inner
}

pub fn copy(ui: &egui::Ui, id: egui::Id, value: &str) {
    ui.ctx().copy_text(value.into());
    ui.data_mut(|data| data.insert_temp(id, Instant::now() + Duration::from_secs(2)));
    ui.ctx().request_repaint();
}

pub fn recently_copied(ui: &egui::Ui, id: egui::Id) -> bool {
    let until = ui.data(|data| data.get_temp::<Instant>(id));
    if let Some(delay) = until.and_then(|time| time.checked_duration_since(Instant::now())) {
        ui.ctx().request_repaint_after(delay);
        return true;
    }
    false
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

pub fn feedback(ctx: &egui::Context, anchor: egui::Align2, message: &str, color: Color32) {
    let offset = if anchor == egui::Align2::CENTER_TOP { 8.0 } else { -8.0 };
    egui::Area::new(egui::Id::unique(("feedback", anchor)))
        .anchor(anchor, [0.0, offset])
        .order(egui::Order::Foreground)
        .interactable(false)
        .show(ctx, |ui| {
            ui.set_max_width(440.0);
            card().inner_margin(9).show(ui, |ui| {
                ui.colored_label(color, message);
            });
        });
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
    if let Some(data) = system_font() {
        let mut fonts = egui::FontDefinitions::default();
        let name = "system-cjk".to_owned();
        fonts.font_data.insert(name.clone(), data.into());
        fonts.families.entry(egui::FontFamily::Proportional).or_default().push(name);
        context.set_fonts(fonts);
    }
}

#[cfg(target_os = "macos")]
pub(super) fn system_font() -> Option<egui::FontData> {
    use memmap2::Mmap;
    use std::{fs::File, sync::OnceLock};

    static FONT: OnceLock<Option<Mmap>> = OnceLock::new();
    let mapped = FONT.get_or_init(|| {
        ["/System/Library/Fonts/STHeiti Medium.ttc", "/System/Library/Fonts/Hiragino Sans GB.ttc"]
            .into_iter()
            .find_map(|path| {
                let file = File::open(path).ok()?;
                // SAFETY: These files are on the read-only macOS system volume.
                unsafe { Mmap::map(&file) }.ok()
            })
    });
    mapped.as_deref().map(egui::FontData::from_static)
}

#[cfg(windows)]
fn system_font() -> Option<egui::FontData> {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    let fonts = std::path::PathBuf::from(root).join("Fonts");
    ["msyh.ttc", "simsun.ttc"]
        .into_iter()
        .find_map(|name| std::fs::read(fonts.join(name)).ok())
        .map(egui::FontData::from_owned)
}
