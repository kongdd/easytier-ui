mod invitations;
mod peers;
mod settings;
mod theme;
mod unlock;

#[cfg(test)]
#[path = "../../tests/desktop.rs"]
mod tests;

use easytier_ui::{
    connection::{Connection, Status},
    login::Login,
    profile::{Draft, ProfileInfo, default_profile, system_hostname},
    remote,
};
use eframe::egui::{self, RichText};
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    time::Duration,
};

struct App {
    connection: Connection,
    draft: Draft,
    bundled_profile: Option<PathBuf>,
    selected: Option<(PathBuf, ProfileInfo)>,
    system_hostname: String,
    error: Option<String>,
    invitations: invitations::Panel,
}

impl App {
    fn load_profile(&mut self, path: Option<PathBuf>) -> io::Result<()> {
        if let Some(path) = path.or_else(|| self.bundled_profile.clone()) {
            return self.select(path);
        }
        if let Some(home) = env::home_dir()
            && let Some(path) = default_profile(&home.join(".config").join("easytier"))?
        {
            self.select(path)?;
        }
        Ok(())
    }

    fn select(&mut self, path: PathBuf) -> io::Result<()> {
        let profile = ProfileInfo::read(&path)?;
        self.draft.hostname =
            profile.hostname.clone().unwrap_or_else(|| self.system_hostname.clone());
        self.selected = Some((path, profile));
        Ok(())
    }

    fn connect_from_form(&mut self) -> io::Result<()> {
        if self.selected.is_none() {
            let Some(path) = profile_dialog().set_file_name("network.toml").save_file() else {
                return Ok(());
            };
            self.draft.save(&path)?;
            self.draft.password.clear();
            self.select(path)?;
        }
        self.connect()
    }

    fn connect(&mut self) -> io::Result<()> {
        let (path, _) =
            self.selected.as_ref().ok_or_else(|| io::Error::other("没有可用的组网配置"))?;
        self.invitations = invitations::Panel::default();
        self.connection.connect(path, &self.draft.hostname)
    }

    fn header(&mut self, ui: &mut egui::Ui, settings: &mut settings::Panel) {
        let status = self.connection.status();
        let (label, accent) = match (status, self.connection.snapshot()) {
            (Status::Stopped, _) => ("未连接", theme::MUTED),
            (Status::Checking, _) => ("正在检查配置", theme::WARNING),
            (Status::Retrying, _) => ("正在重连", theme::WARNING),
            (Status::Authorizing, _) => ("正在启动特权助手", theme::WARNING),
            (Status::Running, _) if self.connection.refresh_failed() => {
                ("节点刷新重试中", theme::WARNING)
            }
            (_, Some(view)) if view.joined() => ("已加入组网", theme::SUCCESS),
            (_, Some(_)) => ("等待其他节点", theme::WARNING),
            _ => ("正在读取节点", theme::WARNING),
        };
        ui.horizontal(|ui| {
            ui.spacing_mut().interact_size.y = 28.0;
            ui.label(RichText::new(format!("● {label}")).color(accent));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                settings.button(ui);
                self.connection_controls(ui, status);
            });
        });
    }

    fn connection_controls(&mut self, ui: &mut egui::Ui, status: Status) {
        if status == Status::Stopped {
            let ready = self.selected.is_some() && self.connection.missing_component().is_none();
            if ui.add_enabled(ready, egui::Button::new("连接")).clicked() {
                self.error = self.connect().err().map(|err| err.to_string());
            }
            return;
        }

        let running = status == Status::Running;
        if ui.button(if running { "断开" } else { "取消" }).clicked() {
            self.connection.disconnect();
        } else if running && ui.button("刷新节点").clicked() {
            self.connection.refresh_now();
        }
    }

    fn connection_page(&mut self, ui: &mut egui::Ui, settings: &mut settings::Panel) {
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.vertical_centered(|ui| {
                let width = ui.available_width().min(920.0);
                ui.allocate_ui_with_layout(
                    egui::vec2(width, 0.0),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("连接网络").size(28.0).strong());
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    settings.button(ui);
                                    theme::offline_badge(ui);
                                },
                            );
                        });
                        theme::hint(ui, "使用 TOML 配置加入 EasyTier 虚拟网络。");
                        ui.add_space(18.0);
                        self.form(ui);
                    },
                );
            });
        });
    }

    fn form(&mut self, ui: &mut egui::Ui) {
        theme::card().inner_margin(24).show(ui, |ui| {
            self.form_heading(ui);
            ui.add_space(14.0);
            self.profile_fields(ui);
            ui.add_space(14.0);
            self.connect_action(ui);
        });
    }

    fn connect_action(&mut self, ui: &mut egui::Ui) {
        let missing = self.connection.missing_component();
        let ready = missing.is_none() && (self.selected.is_some() || self.draft.complete());
        let label = if self.selected.is_some() { "连接" } else { "保存并连接…" };
        let button = theme::primary(label).min_size(egui::vec2(132.0, 40.0));
        if ui.add_enabled(ready, button).clicked() {
            self.error = self.connect_from_form().err().map(|err| err.to_string());
        }
        if let Some(name) = missing {
            theme::notice(ui, &format!("缺少 {name}。请将配套组件放在应用旁边。"));
        }
        if let Some(error) = &self.error {
            theme::notice(ui, error);
        }
    }

    fn form_heading(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("连接设置").size(17.0).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("导入 TOML…").clicked()
                    && let Some(path) = profile_dialog().pick_file()
                {
                    self.error = self.select(path).err().map(|err| err.to_string());
                }
                if self.selected.is_some() && ui.button("新建配置").clicked() {
                    self.selected = None;
                    self.draft.hostname.clone_from(&self.system_hostname);
                    self.error = None;
                }
            });
        });
    }

    fn profile_fields(&mut self, ui: &mut egui::Ui) {
        if let Some((path, profile)) = &self.selected {
            ui.columns_const(|[left, right]| {
                theme::field(
                    left,
                    "本机名称",
                    "留空使用配置默认值",
                    &mut self.draft.hostname,
                    false,
                );
                theme::hint(left, "仅用于本次连接，不会改写配置文件。");
                theme::profile_summary(right, profile.network(), path);
            });
            return;
        }
        ui.columns_const(|[left, right]| {
            theme::field(left, "本机名称", "默认使用系统主机名", &mut self.draft.hostname, false);
            theme::field(right, "网络名称", "输入组网名称", &mut self.draft.network, false);
        });
        ui.add_space(8.0);
        ui.columns_const(|[left, right]| {
            theme::field(left, "网络密码", "输入网络密码", &mut self.draft.password, true);
            theme::field(right, "连接节点", "tcp://host:11010", &mut self.draft.peer, false);
        });
        theme::hint(ui, "配置文件包含网络密码，请勿分享。虚拟 IPv4 自动分配。");
    }

    fn dashboard(&mut self, ui: &mut egui::Ui) {
        let view = self.connection.snapshot();
        let local = view.and_then(|view| view.local());
        let network = self.selected.as_ref().map_or("—", |(_, profile)| profile.network());
        peers::summary(ui, network, local, &self.draft.hostname);
        ui.add_space(14.0);
        if let Some(ip) = self.connection.persistent_local_ipv4_conflict() {
            theme::notice(ui, &format!("本机地址 {ip} 持续冲突，请检查组网地址配置。"));
            ui.add_space(8.0);
        }
        let failures = self
            .connection
            .punch_failures()
            .map(|(id, peer, err)| (id, peer.hostname.as_str(), err));
        let retry = peers::punch_alerts(ui, failures);
        let hint = match self.connection.status() {
            Status::Stopped => Some("当前未连接。"),
            Status::Checking => Some("正在验证 EasyTier 配置。"),
            Status::Retrying => Some("正在关闭旧连接，准备重新组网。"),
            Status::Authorizing => Some("首次建立虚拟网卡连接时，请授权安装特权助手。"),
            _ if self.connection.refresh_failed() => Some(if view.is_some() {
                "正在自动重试，当前显示上次读取的数据。"
            } else {
                "暂未读到节点数据，正在自动重试。"
            }),
            _ if view.is_none() => Some("正在读取节点…"),
            _ => None,
        };
        let remote_enabled =
            remote::ready(&self.connection, self.selected.as_ref().map(|(_, profile)| profile));
        let logs = self.connection.punch_failures().map(|(id, _, err)| (id, err)).collect();
        if let Some(action) = peers::table(ui, view, hint, remote_enabled, &logs) {
            self.remote_action(ui.ctx(), action);
        }
        if let Some(peer) = retry {
            self.error = self.connection.retry_punch(peer).err().map(|err| err.to_string());
        }
        self.invitations.feedback(ui);
        if let Some(error) = &self.error {
            theme::notice(ui, error);
        }
    }

    fn remote_action(&mut self, context: &egui::Context, action: peers::RemoteAction) {
        self.error = None;
        match action {
            peers::RemoteAction::Connect(targets) => {
                self.error = targets.connect().err().map(|err| err.to_string());
            }
            peers::RemoteAction::Invite(targets) => self.invitations.send(context, targets),
            peers::RemoteAction::CopyInvite(targets) => self.invitations.copy(context, targets),
        }
    }

    fn show_invites(&mut self, context: &egui::Context) {
        let profile = self.selected.as_ref().map(|(_, profile)| profile);
        let view = self.connection.snapshot().filter(|_| remote::ready(&self.connection, profile));
        if let Err(err) = self.invitations.show(context, view) {
            self.error = Some(err.to_string());
            context.request_repaint();
        }
    }

    fn show(&mut self, context: &egui::Context, settings: &mut settings::Panel) {
        if let Err(error) = self.connection.poll() {
            self.error = Some(error.to_string());
        }
        let show_setup =
            self.bundled_profile.is_none() && self.connection.status() == Status::Stopped;
        let mut frame = theme::page();
        if !show_setup {
            frame.inner_margin.top = 8;
        }
        egui::CentralPanel::default().frame(frame).show(context, |ui| {
            if show_setup {
                self.connection_page(ui, settings);
            } else {
                self.header(ui, settings);
                ui.add_space(6.0);
                self.dashboard(ui);
            }
        });
        if let Some(delay) = connection_poll_delay(self.connection.status()) {
            context.request_repaint_after(delay);
        }
    }
}

fn connection_poll_delay(status: Status) -> Option<Duration> {
    match status {
        Status::Stopped => None,
        // Peer changes already wake the UI. Keep a fallback to detect a Core exit.
        Status::Running => Some(Duration::from_secs(2)),
        Status::Checking | Status::Authorizing | Status::Retrying => {
            Some(Duration::from_millis(150))
        }
    }
}

struct Desktop {
    app: App,
    login: io::Result<Login>,
    unlock: Option<unlock::Form>,
    settings: settings::Panel,
    profile: Option<PathBuf>,
}

impl Desktop {
    fn new(app: App, login: io::Result<Login>, profile: Option<PathBuf>) -> Self {
        let mut desktop = Self {
            app,
            login,
            unlock: Some(unlock::Form::default()),
            settings: settings::Panel::default(),
            profile,
        };
        if desktop.login.as_ref().is_ok_and(|login| !login.password_required()) {
            desktop.enter();
        }
        desktop
    }

    fn enter(&mut self) {
        self.unlock = None;
        let result = self.app.load_profile(self.profile.take()).and_then(|()| {
            if self.app.bundled_profile.is_some() { self.app.connect() } else { Ok(()) }
        });
        self.app.error = result.err().map(|err| err.to_string());
    }

    fn show(&mut self, context: &egui::Context) {
        if let Some(unlock) = &mut self.unlock {
            if unlock.show(context, &mut self.login) {
                self.enter();
                context.request_repaint();
            }
        } else if let Ok(login) = &mut self.login {
            self.app.show(context, &mut self.settings);
            self.settings.show(context, login);
            self.app.show_invites(context);
        }
    }
}

impl eframe::App for Desktop {
    fn update(&mut self, context: &egui::Context, _frame: &mut eframe::Frame) {
        self.show(context);
    }
}

fn profile_dialog() -> rfd::FileDialog {
    rfd::FileDialog::new().add_filter("EasyTier TOML", &["toml"])
}

fn profile_argument() -> io::Result<Option<PathBuf>> {
    let mut args = env::args_os().skip(1);
    match (args.next(), args.next(), args.next()) {
        (None, None, None) => Ok(None),
        (Some(flag), Some(path), None) if flag == "--profile" => Ok(Some(path.into())),
        _ => {
            Err(io::Error::new(io::ErrorKind::InvalidInput, "用法：easytier-ui [--profile <TOML>]"))
        }
    }
}

fn bundled_profile(executable: &Path) -> io::Result<Option<PathBuf>> {
    let Some(contents) =
        executable.parent().filter(|dir| dir.ends_with("Contents/MacOS")).and_then(Path::parent)
    else {
        return Ok(None);
    };
    let profile = contents.join("Resources/network.toml");
    match fs::metadata(&profile) {
        Ok(_) => Ok(Some(profile)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

fn viewport() -> io::Result<egui::ViewportBuilder> {
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../../assets/icon.png"))
        .map_err(io::Error::other)?;
    Ok(egui::ViewportBuilder::default()
        .with_inner_size([1030.0, 560.0])
        .with_min_inner_size([560.0, 430.0])
        .with_icon(icon))
}

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    let profile = profile_argument()?;
    let mut core = env::current_exe()?;
    let bundled_profile = if profile.is_none() { bundled_profile(&core)? } else { None };
    core.set_file_name(format!("easytier-core{}", env::consts::EXE_SUFFIX));
    let system_hostname = system_hostname();
    let options = eframe::NativeOptions { viewport: viewport()?, ..Default::default() };
    eframe::run_native(
        "EasyTier UI",
        options,
        Box::new(move |cc| {
            theme::install(&cc.egui_ctx);
            let context = cc.egui_ctx.clone();
            let app = App {
                connection: Connection::new(core).with_wake(move || context.request_repaint()),
                draft: Draft { hostname: system_hostname.clone(), ..Draft::default() },
                bundled_profile,
                selected: None,
                system_hostname,
                error: None,
                invitations: invitations::Panel::default(),
            };
            Ok(Box::new(Desktop::new(app, Login::local(), profile)))
        }),
    )
    .map_err(|err| io::Error::other(err.to_string()))?;
    Ok(())
}
