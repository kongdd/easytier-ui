//! RustDesk reports process creation, not whether the remote desktop connected.
use super::theme;
use easytier_ui::remote::Targets;
use eframe::egui;
use std::{
    io, thread,
    time::{Duration, Instant},
};

#[derive(Clone)]
enum State {
    Opening,
    Started,
    Failed(String),
}

#[derive(Clone)]
struct Notice {
    target: Targets,
    state: State,
    since: Instant,
}

impl Notice {
    fn blocks(&self, target: Targets) -> bool {
        match self.state {
            State::Opening => true,
            State::Started => {
                self.target == target && self.since.elapsed() < Duration::from_secs(2)
            }
            State::Failed(_) => false,
        }
    }
}

pub(super) fn open(ctx: &egui::Context, target: Targets, launch: fn(Targets) -> io::Result<()>) {
    let id = egui::Id::unique("rustdesk-launch");
    if ctx.data(|data| data.get_temp::<Notice>(id)).is_some_and(|n| n.blocks(target)) {
        return;
    }
    let update = move |ctx: &egui::Context, state| {
        ctx.data_mut(|data| data.insert_temp(id, Notice { target, state, since: Instant::now() }));
        ctx.request_repaint();
    };
    update(ctx, State::Opening);
    let context = ctx.clone();
    let result = thread::Builder::new().name("rustdesk-launch".into()).spawn(move || {
        let state = match launch(target) {
            Ok(()) => State::Started,
            Err(err) => State::Failed(err.to_string()),
        };
        update(&context, state);
    });
    if let Err(err) = result {
        update(ctx, State::Failed(err.to_string()));
    }
}

pub(super) fn show(ctx: &egui::Context) {
    let id = egui::Id::unique("rustdesk-launch");
    let Some(notice) = ctx.data(|data| data.get_temp::<Notice>(id)) else { return };
    let ip = notice.target.peer_ip();
    let (message, color, seconds) = match notice.state {
        State::Opening => (format!("正在打开 RustDesk · {ip}"), theme::BLUE, 0),
        State::Started => {
            (format!("RustDesk 已启动 · {ip}，请在 RustDesk 中查看连接状态"), theme::SUCCESS, 2)
        }
        State::Failed(err) => (format!("无法打开 RustDesk：{err}"), theme::WARNING, 6),
    };
    if seconds > 0 {
        let Some(delay) = Duration::from_secs(seconds).checked_sub(notice.since.elapsed()) else {
            ctx.data_mut(|data| data.remove::<Notice>(id));
            return;
        };
        ctx.request_repaint_after(delay);
    }
    theme::feedback(ctx, egui::Align2::CENTER_TOP, &message, color);
}
