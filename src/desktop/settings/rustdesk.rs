use super::{Page, description, footer, heading, theme};
use easytier_ui::remote::{read_direct_ip, saved_direct_ip, set_direct_ip};
use eframe::egui;
use std::{io, thread, time::Duration};

#[derive(Default)]
pub(super) struct RustDesk {
    pending: Option<Pending>,
    result: Option<io::Result<bool>>,
}

struct Pending {
    worker: thread::JoinHandle<io::Result<bool>>,
    message: &'static str,
}

const CHECKING: &str = "正在检查 RustDesk 设置…";
const AUTHORIZING: &str = "等待系统授权或 RustDesk 确认…";

impl RustDesk {
    pub(super) fn detect(&mut self) {
        self.start(CHECKING, saved_direct_ip);
    }

    pub(super) fn status(&self) -> &'static str {
        match self.result.as_ref() {
            Some(Ok(true)) => "当前状态：已开启",
            Some(Ok(false)) => "当前状态：已关闭",
            Some(Err(_)) => "当前状态：未知",
            None => self.pending.as_ref().map_or(CHECKING, |pending| pending.message),
        }
    }

    pub(super) fn show(&mut self, ui: &mut egui::Ui) -> Option<Page> {
        heading(
            ui,
            "RustDesk 直接 IP 访问",
            "允许通过局域网或 EasyTier IP 连接本机。仅在可信网络开启。",
        );
        description(ui, "更改需要管理员授权。不更改访问验证、端口或防火墙。");
        ui.add_space(6.0);
        self.show_status(ui);
        footer(ui, |ui| {
            self.show_action(ui);
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.add(egui::Button::new("返回设置").frame(false))
                    .clicked()
                    .then_some(Page::Overview)
            })
            .inner
        })
    }

    fn show_status(&self, ui: &mut egui::Ui) {
        if let Some(Err(error)) = &self.result {
            theme::notice(ui, &error.to_string());
        } else {
            description(ui, self.status());
        }
    }

    fn show_action(&mut self, ui: &mut egui::Ui) {
        match self.result.as_ref() {
            Some(Ok(enabled)) => {
                let next = !enabled;
                let label = if next { "启用直连" } else { "关闭直连" };
                if ui.button(label).clicked() {
                    self.start(AUTHORIZING, move || set_direct_ip(next));
                }
            }
            Some(Err(_)) if ui.button("授权读取").clicked() => {
                self.start(AUTHORIZING, read_direct_ip)
            }
            _ => {}
        }
    }

    fn start(
        &mut self,
        message: &'static str,
        operation: impl FnOnce() -> io::Result<bool> + Send + 'static,
    ) {
        if self.pending.is_some() {
            return;
        }
        self.result = None;
        match thread::Builder::new().spawn(operation) {
            Ok(worker) => self.pending = Some(Pending { worker, message }),
            Err(error) => self.result = Some(Err(error)),
        }
    }

    pub(super) fn poll(&mut self, context: &egui::Context) {
        if self.pending.as_ref().is_some_and(|pending| pending.worker.is_finished())
            && let Some(Pending { worker, .. }) = self.pending.take()
        {
            self.result = Some(
                worker
                    .join()
                    .unwrap_or_else(|_| Err(io::Error::other("RustDesk 设置任务异常退出。"))),
            );
        }
        if self.pending.is_some() {
            context.request_repaint_after(Duration::from_millis(100));
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/rustdesk_settings.rs"]
mod tests;
