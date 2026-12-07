use super::theme;
use easytier_ui::{Peer, Snapshot, connection::PunchFailure, remote::Targets};
use eframe::egui::{self, Color32, RichText};
use std::collections::BTreeMap;

const REMOTE_COLUMN: usize = 2;
const LOG_COLUMN: usize = 5;
const MIN_SPACING: f32 = 4.0;
const ROW_HEIGHT: f32 = 28.0;
// Label, minimum width, and maximum extra width for longer values.
const COLUMNS: [(&str, f32, f32); 12] = [
    ("虚拟 IPv4", 124.0, 0.0),
    ("主机名", 112.0, 32.0),
    ("远程", 44.0, 0.0),
    ("路由", 48.0, 0.0),
    ("协议", 34.0, 0.0),
    ("Log", 40.0, 0.0),
    ("延迟", 56.0, 0.0),
    ("累计发送", 68.0, 0.0),
    ("累计接收", 68.0, 0.0),
    ("丢包", 38.0, 0.0),
    ("NAT 类型", 88.0, 16.0),
    ("版本", 102.0, 64.0),
];

fn column_layout(available: f32) -> ([f32; COLUMNS.len()], f32) {
    let gaps = (COLUMNS.len() - 1) as f32;
    let minimum = COLUMNS.iter().map(|&(_, width, _)| width).sum::<f32>() + MIN_SPACING * gaps;
    let extra = (available - minimum).max(0.0);
    let capacity = COLUMNS.iter().map(|&(_, _, growth)| growth).sum::<f32>();
    // Give longer values some room, but distribute most extra space between all columns.
    let growth = (extra / 3.0).min(capacity);
    let widths = COLUMNS.map(|(_, width, limit)| width + limit * (growth / capacity));
    (widths, MIN_SPACING + (extra - growth) / gaps)
}

pub fn summary(ui: &mut egui::Ui, network: &str, local: Option<&Peer>, hostname: &str) {
    let fields = [
        ("组网名称", network, theme::INK),
        ("本机名称", shown(local.map_or(hostname, |p| &p.hostname)), theme::INK),
        ("虚拟 IPv4", shown(local.map_or("", |p| &p.cidr)), theme::BLUE),
    ];
    theme::card().inner_margin(egui::Margin::symmetric(14, 9)).show(ui, |ui| {
        let gap = 24.0;
        ui.spacing_mut().item_spacing = egui::vec2(gap, 3.0);
        ui.columns_const::<3, _>(|columns| {
            for (i, (col, (label, value, color))) in columns.iter_mut().zip(fields).enumerate() {
                theme::hint(col, label);
                let value = RichText::new(value).color(color);
                col.add(egui::Label::new(value).truncate());
                if i > 0 {
                    let rect = col.min_rect();
                    col.painter().vline(
                        rect.left() - gap / 2.0,
                        rect.y_range(),
                        egui::Stroke::new(1.0_f32, theme::BORDER),
                    );
                }
            }
        });
    });
}

pub fn punch_alerts<'a>(
    ui: &mut egui::Ui,
    failures: impl Iterator<Item = (u32, &'a str, &'a PunchFailure)>,
) -> Option<u32> {
    let mut failures = failures.peekable();
    failures.peek()?;
    let mut retry = None;
    theme::card().show(ui, |ui| {
        egui::ScrollArea::vertical().id_salt("punch-errors").max_height(96.0).show(ui, |ui| {
            for (id, name, err) in failures {
                if punch_alert(ui, name, err) {
                    retry = Some(id);
                }
            }
        });
    });
    ui.add_space(8.0);
    retry
}

fn punch_alert(ui: &mut egui::Ui, name: &str, err: &PunchFailure) -> bool {
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(format!("{name}：UDP 打洞信令报错 {} 次", err.count())).strong())
            .on_hover_text("本次连接的错误计数，详情见 Log 列。");
        let unrecognized = err.unrecognized();
        if unrecognized > 0 {
            ui.label(format!("{unrecognized} 次未识别 RPC 服务或方法（<Nil>）"));
        }
        ui.button("重连并重试")
            .on_hover_text("将短暂断开本窗口的整个组网，再由 EasyTier 尝试直连。")
            .clicked()
    })
    .inner
}

pub enum RemoteAction {
    Connect(Targets),
    Invite(Targets),
    CopyInvite(Targets),
}

pub fn table(
    ui: &mut egui::Ui,
    view: Option<&Snapshot>,
    hint: Option<&str>,
    remote_enabled: bool,
    logs: &BTreeMap<u32, &PunchFailure>,
) -> Option<RemoteAction> {
    theme::card()
        .inner_margin(egui::Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("组网节点").size(16.0).strong());
                if let Some(view) = view {
                    let count = view.visible_peers().count();
                    ui.label(
                        RichText::new(format!("{count} 个可见节点")).size(11.0).color(theme::MUTED),
                    );
                }
                if let Some(hint) = hint {
                    ui.add(egui::Label::new(RichText::new(hint).small()).truncate());
                }
            });
            egui::ScrollArea::horizontal()
                .auto_shrink([false, true])
                .show(ui, |ui| grid(ui, view, remote_enabled, logs))
                .inner
        })
        .inner
}

fn grid(
    ui: &mut egui::Ui,
    view: Option<&Snapshot>,
    remote_enabled: bool,
    logs: &BTreeMap<u32, &PunchFailure>,
) -> Option<RemoteAction> {
    let (widths, spacing) = column_layout(ui.available_width());
    egui::Grid::new("nodes")
        .spacing([spacing, 4.0])
        // Every cell is sized explicitly, so the default minimum would only widen short columns.
        .min_col_width(0.0)
        .with_row_color(|row, _| match row {
            0 => Some(theme::TABLE_HEADER),
            _ if row % 2 == 1 => Some(theme::SURFACE),
            _ => None,
        })
        .show(ui, |ui| {
            row(ui, &widths, COLUMNS.map(|(label, _, _)| label), true, None, None);
            let Some(view) = view.filter(|view| !view.peers.is_empty()) else {
                return row(ui, &widths, ["—"; COLUMNS.len()], false, None, None);
            };
            let mut action = None;
            for peer in view.visible_peers() {
                let targets = remote_enabled.then(|| Targets::for_peer(view, peer)).flatten();
                let failure = peer.id.and_then(|id| logs.get(&id).copied());
                action = peer_row(ui, &widths, peer, targets, failure).or(action);
            }
            action
        })
        .inner
}

fn peer_row(
    ui: &mut egui::Ui,
    widths: &[f32; COLUMNS.len()],
    peer: &Peer,
    targets: Option<Targets>,
    failure: Option<&PunchFailure>,
) -> Option<RemoteAction> {
    let latency = peer.rounded_latency_ms().map(|ms| format!("{ms} ms"));
    row(
        ui,
        widths,
        [
            &peer.cidr,
            &peer.hostname,
            "—",
            if peer.is_local() { "本机" } else { &peer.cost },
            &peer.protocol,
            "",
            latency.as_deref().unwrap_or("—"),
            &peer.upload,
            &peer.download,
            &peer.loss,
            &peer.nat,
            &peer.version,
        ],
        false,
        targets,
        Some((peer, failure)),
    )
}

fn row(
    ui: &mut egui::Ui,
    widths: &[f32; COLUMNS.len()],
    values: [&str; COLUMNS.len()],
    header: bool,
    targets: Option<Targets>,
    log: Option<(&Peer, Option<&PunchFailure>)>,
) -> Option<RemoteAction> {
    let mut action = None;
    for (index, value) in values.into_iter().enumerate() {
        let width = widths[index];
        if index == REMOTE_COLUMN {
            action = remote_cell(ui, value, width, header, targets);
        } else if index == LOG_COLUMN
            && let Some((peer, failure)) = log
        {
            log_cell(ui, width, peer, failure);
        } else {
            let left_aligned = index < REMOTE_COLUMN || index >= COLUMNS.len() - 2;
            cell(ui, value, width, header, left_aligned);
        }
    }
    ui.end_row();
    action
}

fn log_cell(ui: &mut egui::Ui, width: f32, peer: &Peer, failure: Option<&PunchFailure>) {
    let size = [width, ROW_HEIGHT];
    let failure = failure.filter(|failure| failure.count() > 0);
    let (label, color) = match (failure, peer.is_relay()) {
        (Some(_), _) => ("error", Color32::from_rgb(185, 28, 28)),
        (None, true) => ("warn", theme::WARNING),
        (None, false) => {
            let text = RichText::new("ok").color(theme::SUCCESS);
            ui.add_sized(size, egui::Label::new(text));
            return;
        }
    };

    let text = RichText::new(label).color(color).underline();
    let link = ui
        .add_sized(size, egui::Label::new(text).selectable(false).sense(egui::Sense::click()))
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let mut popup = egui::Popup::from_toggle_button_response(&link);
    if let Some(id) = peer.id {
        popup = popup.id(ui.make_persistent_id(("punch-log", id)));
    }
    popup.close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        if let Some(failure) = failure {
            punch_details(ui, failure);
        } else {
            ui.label("尚未建立 P2P 直连，当前通过中继通信。");
            ui.label(format!("当前路由：{}", peer.cost.trim()));
            ui.small("暂无 UDP 打洞 RPC 错误记录，无法确定未直连原因。");
        }
    });
}

fn punch_details(ui: &mut egui::Ui, failure: &PunchFailure) {
    ui.set_max_width(480.0);
    ui.label(RichText::new(format!("UDP 报错 {} 次", failure.count())).strong());
    egui::ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
        for (error, count) in &failure.errors {
            let method = match error.method.as_str() {
                "" => "未提供 RPC 方法",
                "<Nil>" => "未识别 RPC 服务或方法（<Nil>）",
                method => method,
            };
            ui.label(format!("{method} ×{count}"));
            if !error.reason.is_empty() {
                ui.label(&error.reason);
            }
        }
        ui.small("本次连接的 RPC 统计，不是完整的核心日志。");
    });
}

fn remote_cell(
    ui: &mut egui::Ui,
    value: &str,
    width: f32,
    header: bool,
    targets: Option<Targets>,
) -> Option<RemoteAction> {
    let Some(targets) = targets else {
        cell(ui, value, width, header, false);
        return None;
    };

    let size = egui::vec2(width, ROW_HEIGHT);
    let layout = egui::Layout::top_down(egui::Align::Center).with_main_justify(true);
    ui.allocate_ui_with_layout(size, layout, |ui| {
        ui.set_min_size(size);
        ui.spacing_mut().interact_size.y = 22.0;
        ui.spacing_mut().button_padding = egui::vec2(6.0, 3.0);
        ui.push_id(targets, |ui| {
            ui.menu_button("远程", |ui| remote_menu(ui, targets)).inner.flatten()
        })
        .inner
    })
    .inner
}

fn remote_menu(ui: &mut egui::Ui, targets: Targets) -> Option<RemoteAction> {
    for (label, action) in [
        ("控制对方", RemoteAction::Connect(targets)),
        ("发邀请：请对方控制本机", RemoteAction::Invite(targets)),
        ("复制邀请文字", RemoteAction::CopyInvite(targets)),
    ] {
        if ui.button(label).clicked() {
            ui.close();
            return Some(action);
        }
    }
    None
}

fn cell(ui: &mut egui::Ui, value: &str, width: f32, header: bool, left_aligned: bool) {
    let value = shown(value);
    let text = RichText::new(value);
    let text = if header {
        text.size(12.0).color(theme::MUTED)
    } else if value == "—" {
        text.color(Color32::GRAY)
    } else {
        text
    };
    let label = egui::Label::new(text).truncate().halign(egui::Align::Min);
    let size = egui::vec2(width, ROW_HEIGHT);
    if left_aligned {
        let layout = egui::Layout::left_to_right(egui::Align::Center);
        ui.allocate_ui_with_layout(size, layout, |ui| {
            ui.set_min_size(size);
            ui.add(label);
        });
    } else {
        ui.add_sized(size, label);
    }
}

fn shown(value: &str) -> &str {
    if value.is_empty() || value == "-" { "—" } else { value }
}
