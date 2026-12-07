use super::theme;
use easytier_ui::{Peer, Snapshot, connection::PunchFailure, remote::Targets};
use eframe::egui::{self, Color32, RichText};
use std::collections::BTreeMap;

const ROUTE_COLUMN: usize = 2;
const LOG_COLUMN: usize = 4;
const COLUMNS: [(&str, f32); 11] = [
    ("虚拟 IPv4", 113.0),
    ("主机名", 124.0),
    ("路由", 58.0),
    ("协议", 52.0),
    ("Log", 114.0),
    ("延迟", 55.0),
    ("累计发送", 72.0),
    ("累计接收", 72.0),
    ("丢包", 48.0),
    ("NAT 类型", 104.0),
    ("版本", 162.0),
];

pub fn summary(ui: &mut egui::Ui, network: &str, local: Option<&Peer>, hostname: &str) {
    theme::card().show(ui, |ui| {
        ui.columns_const(|[network_col, node_col, ip_col]| {
            theme::caption(network_col, "组网名称", network);
            theme::caption(node_col, "本机名称", shown(local.map_or(hostname, |p| &p.hostname)));
            theme::caption(ip_col, "虚拟 IPv4", shown(local.map_or("", |p| &p.cidr)));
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
        .show(ui, |ui| {
            let peers = view.map_or(&[][..], |view| view.peers.as_slice());
            ui.horizontal(|ui| {
                ui.heading("组网节点");
                if view.is_some() {
                    ui.label(
                        RichText::new(format!("{} 个可见节点", peers.len())).color(theme::MUTED),
                    );
                }
                if let Some(hint) = hint {
                    ui.add(egui::Label::new(RichText::new(hint).small()).truncate());
                }
            });
            ui.add_space(6.0);
            egui::ScrollArea::both()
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
    egui::Grid::new("nodes")
        .spacing([8.0, 6.0])
        .with_row_color(|row, _| match row {
            0 => Some(theme::BORDER),
            _ if row % 2 == 1 => Some(theme::SURFACE),
            _ => None,
        })
        .show(ui, |ui| {
            row(ui, COLUMNS.map(|(label, _)| label), true, None, None);
            let Some(view) = view.filter(|view| !view.peers.is_empty()) else {
                return row(ui, ["—"; COLUMNS.len()], false, None, None);
            };
            let mut action = None;
            for peer in view
                .peers
                .iter()
                .filter(|p| p.is_local())
                .chain(view.peers.iter().filter(|p| !p.is_local()))
            {
                let targets = remote_enabled.then(|| Targets::for_peer(view, peer)).flatten();
                let log = peer.id.and_then(|id| logs.get(&id).map(|&err| (id, err)));
                action = peer_row(ui, peer, targets, log).or(action);
            }
            action
        })
        .inner
}

fn peer_row(
    ui: &mut egui::Ui,
    peer: &Peer,
    targets: Option<Targets>,
    log: Option<(u32, &PunchFailure)>,
) -> Option<RemoteAction> {
    let latency = peer.rounded_latency_ms().map(|ms| format!("{ms} ms"));
    row(
        ui,
        [
            &peer.cidr,
            &peer.hostname,
            if peer.is_local() { "本机" } else { &peer.cost },
            &peer.protocol,
            "—",
            latency.as_deref().unwrap_or("—"),
            &peer.upload,
            &peer.download,
            &peer.loss,
            &peer.nat,
            &peer.version,
        ],
        false,
        targets,
        log,
    )
}

fn row(
    ui: &mut egui::Ui,
    values: [&str; COLUMNS.len()],
    header: bool,
    targets: Option<Targets>,
    log: Option<(u32, &PunchFailure)>,
) -> Option<RemoteAction> {
    let mut action = None;
    for (index, (value, (_, width))) in values.into_iter().zip(COLUMNS).enumerate() {
        if index == ROUTE_COLUMN {
            action = remote_cell(ui, header, targets);
        }
        if index == LOG_COLUMN
            && let Some((id, err)) = log
        {
            punch_log(ui, id, err);
        } else {
            cell(ui, value, width, header);
        }
    }
    ui.end_row();
    action
}

fn punch_log(ui: &mut egui::Ui, id: u32, failure: &PunchFailure) {
    ui.push_id(("punch-log", id), |ui| {
        ui.menu_button(format!("UDP 报错 {} 次", failure.count()), |ui| {
            ui.set_max_width(480.0);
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
        });
    });
}

fn remote_cell(ui: &mut egui::Ui, header: bool, targets: Option<Targets>) -> Option<RemoteAction> {
    const WIDTH: f32 = 56.0;
    let Some(targets) = targets else {
        cell(ui, if header { "远程" } else { "—" }, WIDTH, header);
        return None;
    };

    let layout = egui::Layout::left_to_right(egui::Align::Center);
    ui.scope_builder(egui::UiBuilder::new().id_salt(targets).layout(layout), |ui| {
        ui.set_min_size(egui::vec2(WIDTH, 30.0));
        ui.menu_button("远程", |ui| remote_menu(ui, targets)).inner.flatten()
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

fn cell(ui: &mut egui::Ui, value: &str, width: f32, header: bool) {
    let value = shown(value);
    let mut text = RichText::new(value);
    if header {
        text = text.strong().color(theme::MUTED);
    } else if value == "—" {
        text = text.color(Color32::GRAY);
    }
    ui.add_sized([width, 30.0], egui::Label::new(text).truncate().halign(egui::Align::Min))
        .on_hover_text(value);
}

fn shown(value: &str) -> &str {
    if value.is_empty() || value == "-" { "—" } else { value }
}
