mod rustdesk;

use self::rustdesk::RustDesk;
use super::theme;
use easytier_ui::login::Login;
use eframe::egui::{self, Color32, RichText};
use zeroize::Zeroizing;

#[derive(Default)]
pub(super) struct Panel {
    page: Page,
    rustdesk: RustDesk,
}

#[derive(Default)]
enum Page {
    #[default]
    Closed,
    Overview,
    RustDesk,
    Change(PasswordForm),
    Toggle(LoginSwitch),
    Saved,
}

impl Panel {
    pub(super) fn button(&mut self, ui: &mut egui::Ui) {
        if ui.button("设置").clicked() {
            self.rustdesk.detect();
            self.page = Page::Overview;
        }
    }

    pub(super) fn show(&mut self, context: &egui::Context, login: &mut Login) {
        if matches!(self.page, Page::Closed) {
            return;
        }
        self.rustdesk.poll(context);
        let modal = egui::Modal::new(egui::Id::new("settings"))
            .backdrop_color(Color32::from_rgba_unmultiplied(20, 38, 66, 112))
            .frame(theme::card().corner_radius(16).inner_margin(24).shadow(egui::Shadow {
                offset: [0, 10],
                blur: 32,
                spread: 0,
                color: Color32::from_black_alpha(36),
            }))
            .show(context, |ui| {
                ui.set_width(420.0);
                ui.visuals_mut().widgets.noninteractive.bg_stroke.color = theme::BORDER;
                match &mut self.page {
                    Page::Overview => overview(ui, login.password_required(), &self.rustdesk),
                    Page::RustDesk => self.rustdesk.show(ui),
                    Page::Change(form) => form.show(ui, login),
                    Page::Toggle(form) => form.show(ui, login),
                    Page::Saved => saved(ui),
                    Page::Closed => None,
                }
            });
        if modal.should_close() {
            self.page = Page::Closed;
        } else if let Some(page) = modal.inner {
            self.page = page;
        }
    }
}

fn heading(ui: &mut egui::Ui, title: &str, detail: &str) {
    dialog_title(ui, title);
    description(ui, detail);
}

fn dialog_title(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(22.0).strong());
}

fn description(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).color(theme::MUTED));
}

fn overview(ui: &mut egui::Ui, required: bool, rustdesk: &RustDesk) -> Option<Page> {
    dialog_title(ui, "设置");
    ui.add_space(8.0);
    let login = login_row(ui, required);
    ui.separator();
    let rustdesk = setting_row(ui, "RustDesk 局域网直连", rustdesk.status(), |ui| {
        ui.button("配置直连").clicked().then_some(Page::RustDesk)
    });
    let close = footer(ui, |ui| ui.button("关闭").clicked().then_some(Page::Closed));
    login.or(rustdesk).or(close)
}

fn login_row(ui: &mut egui::Ui, required: bool) -> Option<Page> {
    let (status, toggle) = if required {
        ("启动时需要密码", "关闭密码登录")
    } else {
        ("启动时无需密码", "开启密码登录")
    };
    setting_row(ui, "密码登录", status, |ui| {
        let toggle = ui.button(toggle).clicked();
        let change = ui.button("修改密码").clicked();
        if toggle {
            Some(Page::Toggle(LoginSwitch { required: !required, ..Default::default() }))
        } else {
            change.then(|| Page::Change(PasswordForm::default()))
        }
    })
}

fn setting_row<R>(
    ui: &mut egui::Ui,
    title: &str,
    detail: &str,
    buttons: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), 50.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.label(RichText::new(title).size(15.0).strong());
                description(ui, detail);
            });
            action_row(ui, buttons)
        },
    )
    .inner
}

fn saved(ui: &mut egui::Ui) -> Option<Page> {
    heading(ui, "本机登录密码已修改", "当前组网连接不受影响。");
    footer(ui, |ui| {
        ui.add(theme::primary("完成").min_size(egui::vec2(96.0, ACTION_HEIGHT)))
            .clicked()
            .then_some(Page::Overview)
    })
}

#[derive(Default)]
struct LoginSwitch {
    required: bool,
    password: Zeroizing<String>,
    error: Option<String>,
}

impl LoginSwitch {
    fn show(&mut self, ui: &mut egui::Ui, login: &mut Login) -> Option<Page> {
        let (title, detail, action) = if self.required {
            ("开启密码登录", "下次打开应用时，需要验证当前密码。", "确认开启")
        } else {
            ("关闭密码登录", "仅在自己的可信设备上关闭。原密码会保留。", "确认关闭")
        };
        heading(ui, title, detail);
        ui.add_space(12.0);
        let input = theme::field(ui, "当前密码", "输入当前密码", &mut self.password, true);
        if let Some(error) = &self.error {
            theme::notice(ui, error);
        }
        let (submit, cancel) = actions(ui, action, "取消");
        if cancel {
            return Some(Page::Overview);
        }
        let enter = input.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
        if submit || enter {
            match login.set_password_required(self.required, &self.password) {
                Ok(()) => return Some(Page::Overview),
                Err(error) => {
                    self.error = Some(error.to_string());
                    ui.ctx().request_repaint();
                }
            }
        }
        None
    }
}

#[derive(Default)]
struct PasswordForm {
    current: Zeroizing<String>,
    new: Zeroizing<String>,
    confirmation: Zeroizing<String>,
    error: Option<String>,
}

impl PasswordForm {
    fn show(&mut self, ui: &mut egui::Ui, login: &Login) -> Option<Page> {
        heading(ui, "修改登录密码", "仅修改本机登录密码，不影响当前连接或组网密码。");
        ui.add_space(12.0);
        let confirm = self.fields(ui);
        if let Some(error) = &self.error {
            theme::notice(ui, error);
        }
        let (save, cancel) = actions(ui, "保存密码", "取消");
        if cancel {
            return Some(Page::Overview);
        }
        let enter = confirm.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
        if save || enter {
            match login.change_password(&self.current, &self.new, &self.confirmation) {
                Ok(()) => return Some(Page::Saved),
                Err(error) => {
                    self.error = Some(error.to_string());
                    ui.ctx().request_repaint();
                }
            }
        }
        None
    }

    fn fields(&mut self, ui: &mut egui::Ui) -> egui::Response {
        theme::field(ui, "当前密码", "输入当前密码", &mut self.current, true);
        ui.add_space(4.0);
        ui.columns_const(|[new, confirmation]| {
            theme::field(new, "新密码", "输入新密码", &mut self.new, true);
            theme::field(confirmation, "确认新密码", "再输入新密码", &mut self.confirmation, true)
        })
    }
}

fn actions(ui: &mut egui::Ui, primary: &str, secondary: &str) -> (bool, bool) {
    footer(ui, |ui| {
        let primary = ui.add(theme::primary(primary).min_size(egui::vec2(108.0, ACTION_HEIGHT)));
        let secondary = ui.add(egui::Button::new(secondary).frame(false));
        (primary.clicked(), secondary.clicked())
    })
}

fn footer<R>(ui: &mut egui::Ui, contents: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.add_space(6.0);
    ui.separator();
    ui.add_space(4.0);
    action_row(ui, contents)
}

const ACTION_HEIGHT: f32 = 38.0;

fn action_row<R>(ui: &mut egui::Ui, contents: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), ACTION_HEIGHT),
        egui::Layout::right_to_left(egui::Align::Center),
        contents,
    )
    .inner
}
