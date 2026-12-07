use super::theme;
use easytier_ui::{Peer, Snapshot, connection::PunchFailure};
use eframe::egui::{self, Color32, RichText};

const COLUMNS: [(&str, f32); 10] = [
    ("虚拟 IPv4", 113.0),
    ("主机名", 124.0),
    ("路由", 58.0),
    ("协议", 52.0),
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
            theme::caption(
                node_col,
                "本机名称",
                shown(local.map_or(hostname, |p| &p.hostname)),
            );
            theme::caption(ip_col, "虚拟 IPv4", shown(local.map_or("", |p| &p.cidr)));
        });
    });
}

pub fn punch_alerts<'a>(
    ui: &mut egui::Ui,
    failures: impl Iterator<Item = (u32, &'a str, PunchFailure)>,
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

fn punch_alert(ui: &mut egui::Ui, name: &str, err: PunchFailure) -> bool {
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(format!("{name}：UDP 打洞信令报错 {} 次", err.count)).strong())
            .on_hover_text("本次连接的错误计数，core 未提供完整报错信息。");
        if err.unrecognized > 0 {
            ui.label(format!("{} 次未识别 RPC 服务或方法（<Nil>）", err.unrecognized));
        }
        ui.button("重连并重试")
            .on_hover_text("将短暂断开本窗口的整个组网，再由 EasyTier 尝试直连。")
            .clicked()
    })
    .inner
}

pub fn table(ui: &mut egui::Ui, view: Option<&Snapshot>, hint: Option<&str>) {
    theme::card().show(ui, |ui| {
        let peers = view.map_or(&[][..], |view| view.peers.as_slice());
        ui.horizontal(|ui| {
            ui.heading("组网节点");
            if view.is_some() {
                ui.label(RichText::new(format!("{} 个可见节点", peers.len())).color(theme::MUTED));
            }
            if let Some(hint) = hint {
                ui.add(egui::Label::new(RichText::new(hint).small()).truncate());
            }
        });
        ui.add_space(6.0);
        egui::ScrollArea::both()
            .auto_shrink([false, true])
            .show(ui, |ui| {
                egui::Grid::new("nodes")
                    .spacing([8.0, 6.0])
                    .with_row_color(|row, _| match row {
                        0 => Some(theme::BORDER),
                        _ if row % 2 == 1 => Some(theme::SURFACE),
                        _ => None,
                    })
                    .show(ui, |ui| {
                        row(ui, COLUMNS.map(|(label, _)| label), true);
                        if peers.is_empty() {
                            row(ui, ["—"; COLUMNS.len()], false);
                        }
                        for peer in peers
                            .iter()
                            .filter(|p| p.is_local())
                            .chain(peers.iter().filter(|p| !p.is_local()))
                        {
                            peer_row(ui, peer);
                        }
                    });
            });
    });
}

fn peer_row(ui: &mut egui::Ui, peer: &Peer) {
    let latency = peer.rounded_latency_ms().map(|ms| format!("{ms} ms"));
    row(
        ui,
        [
            &peer.cidr,
            &peer.hostname,
            if peer.is_local() {
                "本机"
            } else {
                &peer.cost
            },
            &peer.protocol,
            latency.as_deref().unwrap_or("—"),
            &peer.upload,
            &peer.download,
            &peer.loss,
            &peer.nat,
            &peer.version,
        ],
        false,
    );
}

fn row(ui: &mut egui::Ui, values: [&str; COLUMNS.len()], header: bool) {
    for (value, (_, width)) in values.into_iter().zip(COLUMNS) {
        let value = shown(value);
        let mut text = RichText::new(value);
        if header {
            text = text.strong().color(theme::MUTED);
        } else if value == "—" {
            text = text.color(Color32::GRAY);
        }
        ui.add_sized(
            [width, 30.0],
            egui::Label::new(text).truncate().halign(egui::Align::Min),
        )
        .on_hover_text(value);
    }
    ui.end_row();
}

fn shown(value: &str) -> &str {
    if value.is_empty() || value == "-" {
        "—"
    } else {
        value
    }
}
