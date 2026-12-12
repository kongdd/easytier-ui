mod menu;
mod sort;

use sort::{
    Column::{self, *},
    Row, Sort,
};

use super::theme;
use easytier_ui::{Peer, Snapshot, connection::PunchFailure, inspect::PeerRates, remote::Targets};
use eframe::egui::{self, Color32, RichText};
use std::{collections::BTreeMap, time::SystemTime};
use time::{OffsetDateTime, UtcOffset};

const MIN_SPACING: f32 = 4.0;
const ROW_HEIGHT: f32 = 30.0;
const NARROW: &[Column] = &[Name, Ip, Remote, Route, Latency, Upload];
const COMPACT: &[Column] = &[Name, Ip, Remote, Route, Protocol, Latency, Loss, Upload, Download];
const FULL: &[Column] =
    &[Ip, Name, Remote, Route, Protocol, Log, Latency, Sent, Received, Loss, Nat, Version];

impl Column {
    // Label, minimum width and extra room for long values.
    fn spec(self) -> (&'static str, f32, f32) {
        match self {
            Ip => ("虚拟 IPv4", 124.0, 0.0),
            Name => ("主机名", 112.0, 32.0),
            Remote => ("远程", 44.0, 0.0),
            Route => ("路由", 48.0, 0.0),
            Protocol => ("协议", 34.0, 0.0),
            Log => ("Log", 40.0, 0.0),
            Latency => ("延迟", 56.0, 0.0),
            Sent => ("累计发送", 68.0, 0.0),
            Received => ("累计接收", 68.0, 0.0),
            Loss => ("丢包", 38.0, 0.0),
            Nat => ("NAT 类型", 88.0, 16.0),
            Version => ("版本", 102.0, 64.0),
            Upload => ("上传速率", 80.0, 0.0),
            Download => ("下载速率", 80.0, 0.0),
        }
    }

    fn align(self) -> egui::Align {
        match self {
            Ip | Name | Nat | Version => egui::Align::Min,
            Latency | Sent | Received | Loss | Upload | Download => egui::Align::Max,
            _ => egui::Align::Center,
        }
    }
}

struct Columns {
    order: &'static [Column],
    growth: f32,
    spacing: f32,
}

impl Columns {
    fn width(&self, column: Column) -> f32 {
        let (_, width, limit) = column.spec();
        width + limit * self.growth
    }

    fn second_line(&self, column: Column) -> Option<Column> {
        match column {
            Sent => Some(Upload),
            Received => Some(Download),
            Route if self.order == NARROW => Some(Protocol),
            Latency if self.order == NARROW => Some(Loss),
            Upload if self.order == NARROW => Some(Download),
            _ => None,
        }
    }

    // Headers and values must share the same hit boxes, including stacked columns.
    fn row(&self, ui: &mut egui::Ui, mut draw: impl FnMut(&mut egui::Ui, Column, f32, f32)) {
        for &column in self.order {
            let width = self.width(column);
            if let Some(second) = self.second_line(column) {
                stacked(ui, width, |ui| {
                    draw(ui, column, width, 16.0);
                    draw(ui, second, width, 16.0);
                });
            } else {
                draw(ui, column, width, ROW_HEIGHT);
            }
        }
        ui.end_row();
    }
}

fn minimum_width(order: &[Column]) -> f32 {
    order.iter().map(|c| c.spec().1).sum::<f32>() + MIN_SPACING * (order.len() - 1) as f32
}

fn column_layout(available: f32, detailed: bool) -> Columns {
    // Leave room for pixel rounding so the last rate stays inside the clip rect.
    let available = if detailed { available } else { available - MIN_SPACING };
    let order = if detailed {
        FULL
    } else if available < minimum_width(COMPACT) {
        NARROW
    } else {
        COMPACT
    };
    let gaps = (order.len() - 1) as f32;
    let extra = (available - minimum_width(order)).max(0.0);
    let capacity = order.iter().map(|c| c.spec().2).sum::<f32>();
    // Give longer values some room, but distribute most extra space between all columns.
    let growth = (extra / 3.0).min(capacity);
    Columns { order, growth: growth / capacity, spacing: MIN_SPACING + (extra - growth) / gaps }
}

fn speed(rate: Option<f64>) -> String {
    match rate {
        Some(n) if n >= 1e9 => format!("{:.1} GB/s", n / 1e9),
        Some(n) if n >= 1e6 => format!("{:.1} MB/s", n / 1e6),
        Some(n) if n >= 1e3 => format!("{:.1} kB/s", n / 1e3),
        Some(n) => format!("{n:.0} B/s"),
        None => "—".into(),
    }
}

pub fn transfer_rates(ui: &mut egui::Ui, (up, down): (Option<f64>, Option<f64>)) {
    let gap = if ui.available_width() < 430.0 { "\n" } else { "     " };
    let label = format!("↑ {}{gap}↓ {}", speed(up), speed(down));
    ui.label(RichText::new(label).size(12.0).color(theme::BLUE)).on_hover_text(
        "组网上传 / 下载速率，按直连隧道累计流量估算，不重复计算中继。\n— 表示采样数据不足。",
    );
}

fn local_time(start: SystemTime) -> String {
    let utc = OffsetDateTime::from(start);
    let Ok(offset) = UtcOffset::local_offset_at(utc) else {
        return format!("{:02}:{:02}:{:02} UTC", utc.hour(), utc.minute(), utc.second());
    };
    let local = utc.to_offset(offset);
    let (hour, minute, second) = local.to_hms();
    format!("{:02}-{:02}  {hour:02}:{minute:02}:{second:02}", local.month() as u8, local.day())
}

pub fn summary(
    ui: &mut egui::Ui,
    network: &str,
    local: Option<&Peer>,
    hostname: &str,
    started: Option<SystemTime>,
) {
    let started = started.map(local_time);
    let fields = [
        ("组网名称", network, theme::INK),
        ("本机名称", shown(local.map_or(hostname, |p| &p.hostname)), theme::INK),
        ("虚拟 IPv4", shown(local.map_or("", |p| &p.cidr)), theme::BLUE),
        ("连接时间", started.as_deref().unwrap_or("—"), theme::INK),
    ];
    theme::card().inner_margin(egui::Margin::symmetric(14, 9)).show(ui, |ui| {
        let gap = if ui.available_width() < 640.0 { 12.0 } else { 24.0 };
        ui.spacing_mut().item_spacing = egui::vec2(gap, 4.0);
        ui.columns_const::<4, _>(|columns| {
            for (i, (col, (label, value, color))) in columns.iter_mut().zip(fields).enumerate() {
                col.label(RichText::new(label).size(12.0).color(theme::MUTED));
                let text = RichText::new(value).color(color);
                col.add(egui::Label::new(text).truncate()).on_hover_text(value);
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
            .on_hover_text("本次连接的错误计数。切换到「表格」查看 Log 列。");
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
    rates: Option<&PeerRates>,
    detailed: &mut bool,
) -> Option<RemoteAction> {
    theme::card()
        .inner_margin(egui::Margin::symmetric(14, 12))
        .show(ui, |ui| {
            table_header(ui, view, detailed);
            if let Some(hint) = hint {
                theme::hint(ui, hint);
            }
            egui::ScrollArea::horizontal()
                .auto_shrink([false, true])
                .show(ui, |ui| grid(ui, view, remote_enabled, logs, rates, *detailed))
                .inner
        })
        .inner
}

fn table_header(ui: &mut egui::Ui, view: Option<&Snapshot>, detailed: &mut bool) {
    ui.horizontal(|ui| {
        ui.spacing_mut().interact_size.y = 26.0;
        ui.label(RichText::new("组网节点").size(16.0).strong().color(theme::INK));
        if let Some(view) = view {
            let (count, direct, relay) = view.route_counts();
            ui.label(RichText::new(format!("{count} 个可见节点")).size(12.0).color(theme::MUTED));
            ui.separator();
            for (label, n, color) in
                [("P2P 直连", direct, theme::SUCCESS), ("中继", relay, theme::WARNING)]
            {
                let color = if n == 0 { theme::MUTED } else { color };
                ui.label(RichText::new(format!("{label} {n}")).size(12.0).color(color));
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            egui::Frame::new().fill(theme::TABLE_HEADER).corner_radius(7).inner_margin(2).show(
                ui,
                |ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    ui.spacing_mut().button_padding = egui::vec2(10.0, 4.0);
                    ui.visuals_mut().selection.bg_fill = Color32::WHITE;
                    ui.selectable_value(detailed, true, "表格");
                    ui.selectable_value(detailed, false, "列表");
                },
            );
        });
    });
}

fn grid(
    ui: &mut egui::Ui,
    view: Option<&Snapshot>,
    remote_enabled: bool,
    logs: &BTreeMap<u32, &PunchFailure>,
    rates: Option<&PeerRates>,
    detailed: bool,
) -> Option<RemoteAction> {
    let columns = column_layout(ui.available_width(), detailed);
    egui::Grid::new(("nodes", columns.order.len()))
        .spacing([columns.spacing, 4.0])
        // Every cell is sized explicitly, so the default minimum would only widen short columns.
        .min_col_width(0.0)
        .with_row_color(|row, _| match row {
            0 => Some(theme::TABLE_HEADER),
            _ if row % 2 == 1 => Some(theme::SURFACE),
            _ => None,
        })
        .show(ui, |ui| {
            let sort = headers(ui, &columns);
            let mut rows = Vec::new();
            if let Some(view) = view {
                for peer in view.visible_peers() {
                    rows.push(Row {
                        peer,
                        targets: remote_enabled.then(|| Targets::for_peer(view, peer)).flatten(),
                        failure: peer.id.and_then(|id| logs.get(&id).copied()),
                        rates: peer.id.and_then(|id| rates?.get(&id).copied()).unwrap_or_default(),
                    });
                }
            }
            if rows.is_empty() {
                for &column in columns.order {
                    cell(ui, "—", columns.width(column), ROW_HEIGHT, column.align());
                }
                ui.end_row();
            }
            sort.apply(&mut rows);
            let mut action = None;
            for row in rows {
                action = peer_row(ui, &columns, row).or(action);
            }
            action
        })
        .inner
}

fn headers(ui: &mut egui::Ui, columns: &Columns) -> Sort {
    let id = ui.make_persistent_id("peer-sort");
    let mut sort = ui.data(|data| data.get_temp::<Sort>(id)).unwrap_or_default();
    columns.row(ui, |ui, column, width, height| {
        header(ui, width, column, height, &mut sort);
    });
    ui.data_mut(|data| data.insert_temp(id, sort));
    sort
}

fn header(ui: &mut egui::Ui, width: f32, column: Column, height: f32, sort: &mut Sort) {
    let active = sort.active == Some(column);
    let color = if active { theme::BLUE } else { theme::MUTED };
    let text = RichText::new(column.spec().0).size(12.0).color(color);
    let rect = aligned(ui, width, height, column.align(), text).rect;
    let response = ui
        .interact(rect, ui.scope_id().with(column as u8), egui::Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if active || (sort.active.is_none() && response.hovered()) {
        let arrow = if active && sort.descending { "↓" } else { "↑" };
        let label = ui.painter().layout_no_wrap(
            column.spec().0.into(),
            egui::FontId::proportional(12.0),
            color,
        );
        let x = match column.align() {
            egui::Align::Min => rect.left() + label.size().x + 7.0,
            egui::Align::Max => rect.right() - label.size().x - 7.0,
            egui::Align::Center => rect.left() + 3.0,
        };
        ui.painter().text(
            egui::pos2(x, rect.center().y),
            egui::Align2::CENTER_CENTER,
            arrow,
            egui::FontId::proportional(11.0),
            theme::BLUE,
        );
    }
    if response.clicked() {
        sort.toggle(column);
        ui.ctx().request_repaint();
    }
}

fn peer_row(ui: &mut egui::Ui, columns: &Columns, row: Row<'_>) -> Option<RemoteAction> {
    let top = ui.cursor().top();
    let background = ui.painter().add(egui::Shape::Noop);
    let Row { peer, targets, failure, rates } = row;
    let mut action = None;
    columns.row(ui, |ui, column, width, height| {
        let value = |ui: &mut egui::Ui, text: &str| cell(ui, text, width, height, column.align());
        match column {
            Name if shown(&peer.hostname) != "—" => name_cell(ui, width, peer),
            Name => value(ui, "—"),
            Ip => ip_cell(ui, width, peer),
            Remote => action = remote_cell(ui, width, targets),
            Route => route_cell(ui, width, height, peer, columns.order == FULL),
            Protocol => value(ui, &peer.protocol),
            Log => log_cell(ui, width, peer, failure),
            Latency => {
                let ms = peer.rounded_latency_ms().map(|ms| format!("{ms} ms"));
                value(ui, ms.as_deref().unwrap_or("—"));
            }
            Sent => value(ui, &peer.upload),
            Received => value(ui, &peer.download),
            Upload | Download => {
                let rate = if column == Upload { rates.0 } else { rates.1 };
                if height == ROW_HEIGHT {
                    value(ui, &speed(rate));
                } else {
                    let color = if rate.is_some() { theme::BLUE } else { Color32::GRAY };
                    let text = RichText::new(speed(rate)).size(11.0).color(color);
                    aligned(ui, width, height, column.align(), text);
                }
            }
            Loss => value(ui, &peer.loss),
            Nat => value(ui, &peer.nat),
            Version => value(ui, &peer.version),
        }
    });
    let rect = egui::Rect::from_x_y_ranges(ui.min_rect().x_range(), top..=ui.cursor().top());
    let hovered = ui.rect_contains_pointer(rect);
    if hovered {
        ui.painter().set(background, egui::Shape::rect_filled(rect, 3, theme::ROW_HOVER));
    }
    let id = ui.make_persistent_id(("peer-menu", peer.id, &peer.ip, &peer.hostname, targets));
    let response = ui.interact(rect, id, egui::Sense::hover());
    // Read the secondary click across the row, including links and the remote button.
    let open = hovered && ui.input(|i| i.pointer.button_clicked(egui::PointerButton::Secondary));
    egui::Popup::context_menu(&response)
        .frame(
            egui::Frame::popup(ui.style())
                .fill(Color32::WHITE)
                .stroke((1.0, theme::BORDER))
                .corner_radius(10)
                .inner_margin(5),
        )
        .open_memory(open.then_some(egui::SetOpenCommand::Bool(true)))
        .show(|ui_menu| menu::show(ui_menu, peer, targets, ui.scope_id()))
        .and_then(|menu| menu.inner)
        .or(action)
}

fn stacked(ui: &mut egui::Ui, width: f32, contents: impl FnOnce(&mut egui::Ui)) {
    ui.allocate_ui_with_layout(
        egui::vec2(width, 34.0),
        egui::Layout::top_down(egui::Align::Max),
        |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            contents(ui);
        },
    );
}

fn cell_link(ui: &mut egui::Ui, width: f32, text: RichText) -> egui::Response {
    let size = egui::vec2(width, ROW_HEIGHT);
    ui.allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.set_min_size(size);
        ui.add(
            egui::Label::new(text)
                .truncate()
                .show_tooltip_when_elided(false)
                .selectable(false)
                .sense(egui::Sense::click()),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand)
    })
    .inner
}

fn name_cell(ui: &mut egui::Ui, width: f32, peer: &Peer) {
    let link = cell_link(ui, width, RichText::new(&peer.hostname).strong())
        .on_hover_text(format!("{}\n查看节点详情", peer.hostname));
    egui::Popup::from_toggle_button_response(&link)
        .id(ui.make_persistent_id(("node-details", peer.id, &peer.ip, &peer.hostname)))
        .show(|ui| node_details(ui, peer));
}

fn node_details(ui: &mut egui::Ui, peer: &Peer) {
    ui.set_width(284.0);
    ui.label(RichText::new(shown(&peer.hostname)).strong());
    ui.separator();
    ui.columns_const(|[left, right]| {
        theme::caption(left, "协议", shown(&peer.protocol));
        theme::caption(right, "NAT 类型", shown(&peer.nat));
        theme::caption(left, "累计发送", shown(&peer.upload));
        theme::caption(right, "累计接收", shown(&peer.download));
    });
    theme::caption(ui, "版本", shown(&peer.version));
}

fn ip_cell(ui: &mut egui::Ui, width: f32, peer: &Peer) {
    let Some(ip) = peer.ipv4() else {
        return cell(ui, &peer.cidr, width, ROW_HEIGHT, egui::Align::Min);
    };
    let id = ui.scope_id().with((peer.id, ip));
    let text = if theme::recently_copied(ui, id) {
        RichText::new("已复制").color(theme::SUCCESS)
    } else {
        RichText::new(&peer.cidr).color(theme::BLUE)
    };
    if cell_link(ui, width, text).on_hover_text(format!("复制 {ip}")).clicked() {
        theme::copy(ui, id, &ip.to_string());
    }
}

fn route_cell(ui: &mut egui::Ui, width: f32, height: f32, peer: &Peer, detailed: bool) {
    let (label, color) = if peer.is_local() {
        ("本机", theme::BLUE)
    } else if peer.is_direct() {
        ("P2P", theme::SUCCESS)
    } else if peer.is_relay() {
        (if detailed { peer.cost.trim() } else { "中继" }, theme::WARNING)
    } else {
        (if detailed { shown(&peer.cost) } else { "未知" }, theme::MUTED)
    };
    let text = RichText::new(label).color(color);
    ui.add_sized([width, height], egui::Label::new(text).truncate())
        .on_hover_text(shown(&peer.cost));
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

fn remote_cell(ui: &mut egui::Ui, width: f32, targets: Option<Targets>) -> Option<RemoteAction> {
    let Some(targets) = targets else {
        cell(ui, "—", width, ROW_HEIGHT, egui::Align::Center);
        return None;
    };

    let size = egui::vec2(width, ROW_HEIGHT);
    ui.allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.set_min_size(size);
        ui.add_space((width - 32.0) / 2.0);
        let button = ui.push_id(targets, menu::remote_button).inner;
        button.clicked().then_some(RemoteAction::Connect(targets))
    })
    .inner
}

fn cell(ui: &mut egui::Ui, value: &str, width: f32, height: f32, align: egui::Align) {
    let value = shown(value);
    let color = if value == "—" { Color32::GRAY } else { theme::INK };
    aligned(ui, width, height, align, RichText::new(value).color(color));
}

fn aligned(
    ui: &mut egui::Ui,
    width: f32,
    height: f32,
    align: egui::Align,
    text: RichText,
) -> egui::Response {
    let size = egui::vec2(width, height);
    let label = egui::Label::new(text).truncate().selectable(false);
    let layout = match align {
        egui::Align::Min => egui::Layout::left_to_right(egui::Align::Center),
        egui::Align::Max => egui::Layout::right_to_left(egui::Align::Center),
        egui::Align::Center => return ui.add_sized(size, label),
    };
    ui.allocate_ui_with_layout(size, layout, |ui| {
        ui.set_min_size(size);
        ui.add(label);
    })
    .response
}

fn shown(value: &str) -> &str {
    if value.is_empty() || value == "-" { "—" } else { value }
}
