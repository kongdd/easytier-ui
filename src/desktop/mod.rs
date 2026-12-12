mod classroom;
mod handoff;
mod invitations;
mod peers;
mod settings;
mod theme;
mod unlock;

#[cfg(test)]
#[path = "../../tests/desktop.rs"]
mod tests;

use easytier_ui::{
    connection::{Connection, Refresh, Status},
    login::Login,
    profile::{Draft, ProfileInfo, default_profile, system_hostname},
    remote,
    startup::{self, Startup},
};
use eframe::egui::{self, RichText};
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    time::Duration,
};

const MIN_WINDOW_WIDTH: f32 = 560.0;
const SETUP_HEIGHT: f32 = 430.0;
const MIN_DASHBOARD_HEIGHT: f32 = 220.0;

struct App {
    connection: Connection,
    draft: Draft,
    bundled_profile: Option<PathBuf>,
    selected: Option<(PathBuf, ProfileInfo)>,
    system_hostname: String,
    error: Option<String>,
    invitations: invitations::Panel,
    fitted_height: Option<f32>,
    window: startup::Window,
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
            ui.spacing_mut().interact_size.y = 26.0;
            ui.spacing_mut().button_padding = egui::vec2(10.0, 4.0);
            theme::status(ui, label, accent);
            if let Some((_, elapsed)) = self.connection.connection_time() {
                let secs = elapsed.as_secs();
                let clock =
                    format!("连接时长  {:02}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60);
                ui.label(RichText::new(clock).color(theme::MUTED));
                peers::transfer_rates(ui, self.connection.transfer_rates());
                ui.ctx().request_repaint_after(Duration::from_secs(secs + 1) - elapsed);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                settings.button(ui);
                self.connection_controls(ui, status);
            });
        });
    }

    fn connection_controls(&mut self, ui: &mut egui::Ui, status: Status) {
        if status == Status::Stopped {
            let ready = self.selected.is_some() && self.connection.missing_component().is_none();
            if ui.add_enabled(ready, theme::primary("连接")).clicked() {
                self.error = self.connect().err().map(|err| err.to_string());
            }
            return;
        }

        let running = status == Status::Running;
        if ui.button(if running { "断开" } else { "取消" }).clicked() {
            self.connection.disconnect();
        } else if running {
            let state = self.connection.manual_refresh();
            let label = match state {
                Refresh::Pending => "刷新中…",
                Refresh::Finished { at, success } if at.elapsed() < Duration::from_secs(2) => {
                    ui.ctx()
                        .request_repaint_after(Duration::from_secs(2).saturating_sub(at.elapsed()));
                    if success { "已刷新" } else { "刷新失败" }
                }
                _ => "刷新节点",
            };
            if ui.add_enabled(state != Refresh::Pending, egui::Button::new(label)).clicked() {
                self.connection.refresh_now();
                ui.ctx().request_repaint();
            }
        }
    }

    fn connection_page(&mut self, ui: &mut egui::Ui, settings: &mut settings::Panel) {
        egui::ScrollArea::vertical().show(ui, |ui| {
            theme::centered(ui, 920.0, |ui| {
                ui.horizontal(|ui| {
                    theme::title(ui, "组网管理");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        settings.button(ui);
                        theme::offline_badge(ui);
                    });
                });
                let hint = if self.selected.is_some() {
                    "已载入配置。请核对组网名称和本机名称后连接。"
                } else {
                    "填写下方信息新建组网，或导入已有的 TOML 配置。"
                };
                theme::hint(ui, hint);
                ui.add_space(10.0);
                self.form(ui);
            });
        });
    }

    fn form(&mut self, ui: &mut egui::Ui) {
        theme::card().inner_margin(18).show(ui, |ui| {
            self.form_heading(ui);
            ui.separator();
            self.profile_fields(ui);
            ui.add_space(6.0);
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
        let started = self.connection.connection_time().map(|(start, _)| start);
        peers::summary(ui, network, local, &self.draft.hostname, started);
        ui.add_space(5.0);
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
        self.invitations.feedback(ui);
        let remote_enabled =
            remote::ready(&self.connection, self.selected.as_ref().map(|(_, profile)| profile));
        let logs = self.connection.punch_failures().map(|(id, _, err)| (id, err)).collect();
        if let Some(action) = peers::table(
            ui,
            view,
            hint,
            remote_enabled,
            &logs,
            self.connection.peer_rates(),
            &mut self.window.detailed,
        ) {
            self.remote_action(ui.ctx(), action);
        }
        if let Some(peer) = retry {
            self.error = self.connection.retry_punch(peer).err().map(|err| err.to_string());
        }
        if let Some(error) = &self.error {
            theme::notice(ui, error);
        }
    }

    fn remote_action(&mut self, context: &egui::Context, action: peers::RemoteAction) {
        self.error = None;
        match action {
            peers::RemoteAction::Connect(targets) => {
                handoff::open(context, targets, remote::Targets::connect);
            }
            peers::RemoteAction::Invite(targets) => self.invitations.send(context, targets),
            peers::RemoteAction::CopyInvite(targets) => self.invitations.copy(context, targets),
        }
    }

    fn show_invites(&mut self, context: &egui::Context) {
        let profile = self.selected.as_ref().map(|(_, profile)| profile);
        let view = self.connection.snapshot().filter(|_| remote::ready(&self.connection, profile));
        self.invitations.show(context, view);
    }

    fn show(&mut self, ui: &mut egui::Ui, settings: &mut settings::Panel) {
        if let Err(error) = self.connection.poll() {
            self.error = Some(error.to_string());
        }
        let show_setup =
            self.bundled_profile.is_none() && self.connection.status() == Status::Stopped;
        let frame = if show_setup { theme::page() } else { theme::dashboard_page() };
        let content_height = egui::CentralPanel::default()
            .frame(frame)
            .show(ui, |ui| {
                if show_setup {
                    self.connection_page(ui, settings);
                    return None;
                }
                self.header(ui, settings);
                ui.add_space(3.0);
                let top = ui.next_widget_position().y - ui.ctx().content_rect().top();
                let panel = egui::ScrollArea::vertical().show(ui, |ui| self.dashboard(ui));
                Some(top + panel.content_size.y + f32::from(frame.inner_margin.bottom))
            })
            .inner;
        let height = content_height.map(|height| self.window.dashboard_height.unwrap_or(height));
        fit_window(ui.ctx(), &mut self.fitted_height, height, self.window.height);
        if let Some(delay) = connection_poll_delay(self.connection.status()) {
            ui.ctx().request_repaint_after(delay);
        }
    }
}

fn fixed_window(context: &egui::Context) -> bool {
    context.input(|input| {
        let v = input.viewport();
        [v.fullscreen, v.maximized, v.minimized].contains(&Some(true))
    })
}

fn fit_window(
    context: &egui::Context,
    previous: &mut Option<f32>,
    content_height: Option<f32>,
    normal_height: f32,
) {
    if fixed_window(context) {
        return;
    }
    let monitor = context.input(|input| input.viewport().monitor_size);
    let limit = monitor.map_or(SETUP_HEIGHT, |size| size.y * 0.8).max(MIN_DASHBOARD_HEIGHT);
    let fitted = content_height.map(|height| height.ceil().clamp(MIN_DASHBOARD_HEIGHT, limit));
    // A manual resize persists until the fitted content height changes.
    if *previous == fitted {
        return;
    }
    if previous.is_some() != fitted.is_some() {
        let minimum = if fitted.is_some() { MIN_DASHBOARD_HEIGHT } else { SETUP_HEIGHT };
        context.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(egui::vec2(
            MIN_WINDOW_WIDTH,
            minimum,
        )));
    }
    *previous = fitted;

    let size = context.content_rect().size();
    let height = fitted.unwrap_or_else(|| normal_height.max(SETUP_HEIGHT));
    if (height - size.y).abs() >= 1.0 {
        context.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(size.x, height)));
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

enum Page {
    Classroom,
    Locked(unlock::Form),
    Admin,
}

struct Desktop {
    app: App,
    classroom: classroom::Panel,
    login: io::Result<Login>,
    admin_unlocked: bool,
    startup: io::Result<Startup>,
    page: Page,
    settings: settings::Panel,
    startup_profile: Option<Option<PathBuf>>,
    last_height: Option<f32>,
}

impl Desktop {
    fn new(
        app: App,
        login: io::Result<Login>,
        profile: Option<PathBuf>,
        classroom_config: PathBuf,
        startup: io::Result<Startup>,
    ) -> Self {
        let page = if startup.as_ref().is_ok_and(|pref| pref.page() == startup::Page::Admin) {
            Page::Locked(unlock::Form::default())
        } else {
            Page::Classroom
        };
        Self {
            app,
            classroom: classroom::Panel::new(classroom_config),
            login,
            admin_unlocked: false,
            startup,
            page,
            settings: settings::Panel::default(),
            startup_profile: Some(profile),
            last_height: None,
        }
    }

    fn enter(&mut self) {
        self.page = Page::Admin;
        let result = (|| {
            if let Some(profile) = self.startup_profile.take() {
                self.app.load_profile(profile)?;
            }
            if self.app.bundled_profile.is_some() {
                self.app.connect()?;
            }
            Ok::<_, io::Error>(())
        })();
        self.app.error = result.err().map(|err| err.to_string());
    }

    fn menu(&mut self, ui: &mut egui::Ui) {
        let classroom = matches!(self.page, Page::Classroom);
        let frame = egui::Frame::new()
            .fill(egui::Color32::WHITE)
            .inner_margin(egui::Margin::symmetric(20, 6));
        let (class_clicked, admin_clicked) = egui::Panel::top("sections")
            .frame(frame)
            .show_separator_line(false)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    theme::wordmark(ui);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let admin = ui
                            .add_enabled(!self.classroom.active(), theme::tab("管理员", !classroom))
                            .on_disabled_hover_text("请先退出课堂");
                        let class = ui.add(theme::tab("上课", classroom));
                        (class.clicked(), admin.clicked())
                    })
                    .inner
                })
                .inner
            })
            .inner;
        if class_clicked && !classroom {
            self.app.connection.disconnect();
            self.app.invitations = invitations::Panel::default();
            self.settings = settings::Panel::default();
            self.page = Page::Classroom;
        } else if admin_clicked && classroom {
            self.classroom.clear_token();
            if self.admin_unlocked {
                self.enter();
            } else {
                self.page = Page::Locked(unlock::Form::default());
            }
        }
    }

    fn show(&mut self, ui: &mut egui::Ui) {
        self.menu(ui);
        match &mut self.page {
            Page::Classroom => {
                fit_window(ui.ctx(), &mut self.app.fitted_height, None, self.app.window.height);
                self.classroom.show(ui, &mut self.app.connection);
            }
            Page::Locked(unlock) => {
                if unlock.show(ui, &mut self.login) {
                    self.admin_unlocked = true;
                    self.enter();
                    ui.ctx().request_repaint();
                }
            }
            Page::Admin => {
                self.app.show(ui, &mut self.settings);
                if let Ok(login) = &self.login {
                    self.settings.show(ui.ctx(), login, &mut self.startup);
                }
                self.app.show_invites(ui.ctx());
            }
        }
        handoff::show(ui.ctx());
    }
}

impl eframe::App for Desktop {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let size = ui.ctx().content_rect().size();
        if !fixed_window(ui.ctx()) && (self.app.fitted_height.is_some() || size.y >= SETUP_HEIGHT) {
            let previous = self.last_height.replace(size.y);
            self.app.window.resized(size.x, size.y, previous, self.app.fitted_height);
        }
        self.show(ui);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if let Err(err) =
            local_data_file("window.json").and_then(|path| self.app.window.save(&path))
        {
            eprintln!("无法保存窗口设置：{err}");
        }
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

fn bundle_resources(executable: &Path) -> Option<PathBuf> {
    let contents =
        executable.parent().filter(|dir| dir.ends_with("Contents/MacOS")).and_then(Path::parent)?;
    Some(contents.join("Resources"))
}

fn bundled_profile(executable: &Path) -> io::Result<Option<PathBuf>> {
    let Some(resources) = bundle_resources(executable) else { return Ok(None) };
    let profile = resources.join("network.toml");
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
        .with_min_inner_size([MIN_WINDOW_WIDTH, SETUP_HEIGHT])
        .with_icon(icon))
}

fn local_data_file(name: &str) -> io::Result<PathBuf> {
    #[cfg(windows)]
    let dir = env::var_os("LOCALAPPDATA").map(PathBuf::from);
    #[cfg(target_os = "macos")]
    let dir = env::home_dir().map(|home| home.join("Library/Application Support"));
    dir.filter(|path| path.is_absolute())
        .map(|dir| dir.join("org.course-assistant.easytier-ui").join(name))
        .ok_or_else(|| io::Error::other("无法定位本机设置目录"))
}

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    let profile = profile_argument()?;
    let mut core = env::current_exe()?;
    let bundled_profile = if profile.is_none() { bundled_profile(&core)? } else { None };
    let config = easytier_ui::classroom::api::CONFIG_FILE;
    let classroom_config =
        bundle_resources(&core).map_or_else(|| core.with_file_name(config), |dir| dir.join(config));
    core.set_file_name(format!("easytier-core{}", env::consts::EXE_SUFFIX));
    let system_hostname = system_hostname();
    let window =
        local_data_file("window.json").map(|path| startup::Window::load(&path)).unwrap_or_default();
    let viewport = viewport()?
        .with_inner_size([window.width.max(MIN_WINDOW_WIDTH), window.height.max(SETUP_HEIGHT)]);
    let options = eframe::NativeOptions { viewport, ..Default::default() };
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
                fitted_height: None,
                window,
            };
            let login = local_data_file("login").and_then(Login::open);
            let startup = local_data_file("startup").and_then(Startup::open);
            Ok(Box::new(Desktop::new(app, login, profile, classroom_config, startup)))
        }),
    )
    .map_err(|err| io::Error::other(err.to_string()))?;
    Ok(())
}
