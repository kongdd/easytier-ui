use super::{Page, description, footer, heading, theme};
use easytier_ui::remote::set_direct_ip;
use eframe::egui;
use std::{io, thread, time::Duration};

#[derive(Default)]
pub(super) struct RustDesk {
    pending: Option<thread::JoinHandle<io::Result<bool>>>,
    result: Option<io::Result<bool>>,
}

impl RustDesk {
    pub(super) fn show(&mut self, ui: &mut egui::Ui) -> Option<Page> {
        self.poll();
        heading(
            ui,
            "RustDesk 直接 IP 访问",
            "允许通过局域网或 EasyTier IP 连接本机。仅在可信网络开启。",
        );
        description(ui, "需管理员授权。不更改访问验证、端口或防火墙。");
        if self.pending.is_some() {
            theme::hint(ui, "等待系统授权或 RustDesk 确认…");
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        match self.result.as_ref() {
            Some(Ok(true)) => theme::hint(ui, "已启用直接 IP 访问。"),
            Some(Ok(false)) => theme::hint(ui, "已关闭直接 IP 访问。"),
            Some(Err(error)) => theme::notice(ui, &error.to_string()),
            None => {}
        }
        footer(ui, |ui| {
            for (enabled, label) in [(true, "启用直连"), (false, "关闭直连")] {
                if ui.add_enabled(self.pending.is_none(), egui::Button::new(label)).clicked() {
                    self.start(enabled);
                }
            }
            ui.add(egui::Button::new("返回设置").frame(false)).clicked().then_some(Page::Overview)
        })
    }

    fn start(&mut self, enabled: bool) {
        self.result = None;
        match thread::Builder::new().spawn(move || set_direct_ip(enabled).map(|()| enabled)) {
            Ok(worker) => self.pending = Some(worker),
            Err(error) => self.result = Some(Err(error)),
        }
    }

    fn poll(&mut self) {
        if self.pending.as_ref().is_some_and(thread::JoinHandle::is_finished)
            && let Some(worker) = self.pending.take()
        {
            self.result = Some(
                worker
                    .join()
                    .unwrap_or_else(|_| Err(io::Error::other("RustDesk 设置任务异常退出。"))),
            );
        }
    }
}
