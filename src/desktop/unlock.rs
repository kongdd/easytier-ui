use super::theme;
use easytier_ui::login::Login;
use eframe::egui::{self, RichText};
use std::io;
use zeroize::{Zeroize, Zeroizing};

pub(super) struct Form {
    login: io::Result<Login>,
    password: Zeroizing<String>,
    confirmation: Zeroizing<String>,
    error: Option<String>,
}

impl Form {
    pub(super) fn new(login: io::Result<Login>) -> Self {
        Self { login, password: Default::default(), confirmation: Default::default(), error: None }
    }

    pub(super) fn show(&mut self, context: &egui::Context) -> bool {
        egui::CentralPanel::default()
            .frame(theme::page())
            .show(context, |ui| {
                ui.add_space(24.0);
                ui.vertical_centered(|ui| {
                    let width = ui.available_width().min(420.0);
                    ui.allocate_ui_with_layout(
                        egui::vec2(width, 0.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| theme::card().show(ui, |ui| self.fields(ui)).inner,
                    )
                    .inner
                })
                .inner
            })
            .inner
    }

    fn fields(&mut self, ui: &mut egui::Ui) -> bool {
        let login = match &mut self.login {
            Ok(login) => login,
            Err(err) => {
                theme::notice(ui, &format!("无法读取本机登录记录：{err}"));
                return false;
            }
        };
        let setup = login.needs_setup();
        let heading = if setup { "设置本机登录密码" } else { "登录 EasyTier UI" };
        ui.label(RichText::new(heading).size(24.0).strong());
        theme::hint(ui, "仅用于此设备上的桌面端，与组网密码无关。");
        let mut input = theme::field(ui, "登录密码", "输入密码", &mut self.password, true);
        if setup {
            input = theme::field(ui, "确认密码", "再输入一次", &mut self.confirmation, true);
        }
        let action = if setup { "设置并登录" } else { "登录" };
        let enter = input.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
        if ui.add(theme::primary(action)).clicked() || enter {
            match login.authenticate(&self.password, &self.confirmation) {
                Ok(()) => return true,
                Err(err) => {
                    self.error = Some(err.to_string());
                    if !setup {
                        self.password.zeroize();
                        input.request_focus();
                    }
                }
            }
        }
        if let Some(error) = &self.error {
            theme::notice(ui, error);
        }
        false
    }
}
