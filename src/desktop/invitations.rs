use super::theme;
use easytier_ui::{
    Peer, Snapshot,
    remote::{
        Targets,
        invite::{self, Inbox, Invitation},
        local_ip,
    },
};
use eframe::egui;
use std::{
    io,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

#[derive(Default)]
pub(super) struct Panel {
    inbox: Option<Inbox>,
    prompt: Option<Invitation>,
    delivery: Option<mpsc::Receiver<io::Result<()>>>,
    message: Option<(String, Instant)>,
    receive_error: Option<String>,
}

impl Panel {
    pub(super) fn send(&mut self, context: &egui::Context, target: Targets) {
        if self.delivery.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let context = context.clone();
        match thread::Builder::new().name("easytier-invite".into()).spawn(move || {
            let _ = tx.send(invite::send(target));
            context.request_repaint();
        }) {
            Ok(_) => {
                self.delivery = Some(rx);
                self.message = None;
            }
            Err(err) => self.notify(format!("无法发送邀请：{err}")),
        }
    }

    pub(super) fn copy(&mut self, context: &egui::Context, target: Targets) {
        context.copy_text(target.invitation());
        self.notify("邀请文字已复制，请手动发给对方。".into());
        context.request_repaint();
    }

    fn notify(&mut self, message: String) {
        self.message = Some((message, Instant::now() + Duration::from_secs(5)));
    }

    pub(super) fn feedback(&mut self, ui: &mut egui::Ui) {
        self.poll_delivery();
        let anchor = egui::Align2::CENTER_BOTTOM;
        if let Some((message, until)) = &self.message
            && let Some(delay) = until.checked_duration_since(Instant::now())
        {
            ui.ctx().request_repaint_after(delay);
            theme::feedback(ui.ctx(), anchor, message, theme::INK);
        } else if self.delivery.is_some() {
            theme::feedback(ui.ctx(), anchor, "正在发送远程邀请…", theme::BLUE);
        }
        if let Some(error) = &self.receive_error {
            theme::notice(ui, error);
        }
    }

    pub(super) fn show(&mut self, context: &egui::Context, view: Option<&Snapshot>) {
        let Some((view, ip)) = view.and_then(|view| Some((view, local_ip(view)?))) else {
            *self = Self::default();
            return;
        };
        self.ensure_inbox(ip);
        let Some((peer, targets)) = self.poll_invite(context, view) else { return };
        let modal = egui::Modal::new(egui::Id::unique("remote-invite"))
            .show(context, |ui| prompt(ui, &peer.hostname, &peer.ip));
        if modal.inner.is_some() || modal.should_close() {
            self.prompt = None;
        }
        if modal.inner == Some(true) {
            super::handoff::open(context, targets, Targets::request_approval);
        }
    }

    fn ensure_inbox(&mut self, ip: std::net::Ipv4Addr) {
        if self.inbox.as_ref().map(Inbox::local_ip) == Some(ip) {
            return;
        }
        self.prompt = None;
        self.inbox = match Inbox::bind(ip) {
            Ok(inbox) => {
                self.receive_error = None;
                Some(inbox)
            }
            Err(err) => {
                self.receive_error =
                    Some(format!("无法接收远程邀请（TCP {}）：{err}", invite::PORT));
                None
            }
        };
    }

    fn poll_delivery(&mut self) {
        let Some(delivery) = &self.delivery else { return };
        self.notify(match delivery.try_recv() {
            Ok(Ok(())) => "邀请已送达，等待对方接受。".into(),
            Ok(Err(err)) => {
                format!("邀请未能送达：{err}。请确认对方已打开新版 EasyTier UI 并连接同一组网。")
            }
            Err(mpsc::TryRecvError::Disconnected) => "邀请发送任务已结束。".into(),
            Err(mpsc::TryRecvError::Empty) => return,
        });
        self.delivery = None;
    }

    fn poll_invite<'a>(
        &mut self,
        context: &egui::Context,
        view: &'a Snapshot,
    ) -> Option<(&'a Peer, Targets)> {
        let current = self.prompt.and_then(|entry| entry.peer(view));
        let Some(invitation) =
            self.inbox.as_mut().and_then(|inbox| inbox.poll(view, current.is_some()))
        else {
            if current.is_none() {
                self.prompt = None;
            }
            return current;
        };
        self.prompt = Some(invitation);
        context.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(
            egui::UserAttentionType::Informational,
        ));
        invitation.peer(view)
    }
}

pub(super) fn prompt(ui: &mut egui::Ui, hostname: &str, ip: &str) -> Option<bool> {
    ui.heading("远程协助邀请");
    let hostname: String = hostname.chars().filter(|c| !c.is_control()).take(64).collect();
    ui.label(format!("{hostname}（{ip}）邀请你控制对方的电脑。"));
    theme::hint(ui, "接受后打开 RustDesk，仍需对方在本机确认。");
    ui.add_space(12.0);
    ui.horizontal(|ui| {
        if ui.button("拒绝").clicked() {
            Some(false)
        } else if ui.add(theme::primary("接受并打开 RustDesk")).clicked() {
            Some(true)
        } else {
            None
        }
    })
    .inner
}
