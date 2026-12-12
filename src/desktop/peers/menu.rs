use super::{Peer, RemoteAction, Targets, node_details, shown, theme};
use eframe::egui::{self, Atom, RichText, Stroke, StrokeKind, vec2};

pub(super) fn show(
    ui: &mut egui::Ui,
    peer: &Peer,
    targets: Option<Targets>,
    scope: egui::Id,
) -> Option<RemoteAction> {
    ui.set_width(174.0);
    ui.spacing_mut().item_spacing = vec2(8.0, 1.0);
    ui.spacing_mut().button_padding = vec2(8.0, 3.0);
    ui.spacing_mut().interact_size.y = 25.0;
    let visuals = ui.visuals_mut();
    visuals.override_text_color = None;
    let widgets = &mut visuals.widgets;
    widgets.noninteractive.bg_stroke.color = theme::BORDER;
    widgets.inactive.fg_stroke.color = theme::INK;
    for state in [&mut widgets.hovered, &mut widgets.active, &mut widgets.open] {
        state.weak_bg_fill = theme::BLUE;
        state.fg_stroke.color = egui::Color32::WHITE;
        state.corner_radius = 5.into();
    }

    let name = shown(&peer.hostname);
    if name != "—" {
        egui::Frame::new().inner_margin(egui::Margin::symmetric(8, 4)).show(ui, |ui| {
            ui.add(egui::Label::new(RichText::new(name).color(theme::MUTED).size(12.0)).truncate());
        });
    }
    if let Some(targets) = targets {
        for (icon, label, action) in [
            (Icon::Screen, "控制对方", RemoteAction::Connect(targets)),
            (Icon::Send, "邀请对方控制本机", RemoteAction::Invite(targets)),
            (Icon::Copy, "复制邀请文字", RemoteAction::CopyInvite(targets)),
        ] {
            if ui.button((icon.atom(), label)).clicked() {
                ui.close();
                return Some(action);
            }
        }
        ui.separator();
    }
    if let Some(ip) = peer.ipv4()
        && ui.button((Icon::Copy.atom(), "复制 IP")).clicked()
    {
        theme::copy(ui, scope.with((peer.id, ip)), &ip.to_string());
        ui.close();
    }
    ui.menu_button((Icon::Info.atom(), "查看详情"), |ui| node_details(ui, peer));
    None
}

pub(super) fn remote_button(ui: &mut egui::Ui) -> egui::Response {
    ui.spacing_mut().interact_size.y = 24.0;
    ui.spacing_mut().button_padding = vec2(8.0, 4.0);
    let visuals = ui.visuals_mut();
    visuals.override_text_color = None;
    let widgets = &mut visuals.widgets;
    widgets.inactive.weak_bg_fill = theme::ROW_HOVER;
    widgets.inactive.fg_stroke.color = theme::BLUE;
    for state in [&mut widgets.hovered, &mut widgets.active] {
        state.weak_bg_fill = theme::BLUE;
        state.fg_stroke.color = egui::Color32::WHITE;
    }
    let button = egui::Button::new(Icon::Screen.paint(16.0)).stroke(Stroke::NONE);
    let response = ui.add(button);
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), "远程控制"));
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("单击控制对方，右键查看更多操作")
}

enum Icon {
    Screen,
    Send,
    Copy,
    Info,
}

impl Icon {
    fn atom(self) -> Atom<'static> {
        self.paint(21.0)
    }

    fn paint(self, width: f32) -> Atom<'static> {
        Atom::paint([width, 16.0], move |ui, args| {
            let painter = ui.painter();
            let point = |x, y| args.rect.min + vec2(x, y);
            let stroke = Stroke::new(1.3_f32, args.fallback_text_color);
            let line = |a, b| painter.line_segment([a, b], stroke);
            let rect = |min, max| {
                painter.rect_stroke(
                    egui::Rect::from_min_max(min, max),
                    2,
                    stroke,
                    StrokeKind::Middle,
                );
            };
            match self {
                Self::Screen => {
                    rect(point(1.0, 2.0), point(15.0, 11.0));
                    line(point(8.0, 11.0), point(8.0, 14.0));
                    line(point(5.0, 14.0), point(11.0, 14.0));
                }
                Self::Send => {
                    let tip = point(14.5, 1.5);
                    let bend = point(6.5, 9.5);
                    let path = vec![tip, point(10.0, 15.0), bend, point(1.0, 6.0)];
                    painter.add(egui::Shape::closed_line(path, stroke));
                    line(bend, tip);
                }
                Self::Copy => {
                    rect(point(5.0, 5.0), point(14.5, 14.5));
                    let path = vec![point(2.0, 11.0), point(2.0, 2.0), point(11.0, 2.0)];
                    painter.add(egui::Shape::line(path, stroke));
                }
                Self::Info => {
                    painter.circle_stroke(point(8.0, 8.0), 6.5, stroke);
                    painter.circle_filled(point(8.0, 5.0), 0.9, stroke.color);
                    line(point(8.0, 7.5), point(8.0, 11.0));
                }
            }
        })
    }
}
