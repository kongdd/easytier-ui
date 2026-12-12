use super::{connection_poll_delay, theme};
use easytier_ui::{
    classroom::{
        self, Access, LocalAddress, Member,
        api::{Client, Lease},
    },
    connection::{Connection, Status},
    remote::Targets,
};
use eframe::egui::{self, RichText};
use std::{io, path::PathBuf, sync::mpsc, thread, time::Instant};
use tempfile::NamedTempFile;
use zeroize::{Zeroize, Zeroizing};

pub(super) struct Panel {
    config: PathBuf,
    form: Form,
    session: Option<Session>,
    pending: Option<mpsc::Receiver<io::Result<Reply>>>,
    error: Option<String>,
}

#[derive(Default)]
struct Form {
    teacher: bool,
    course: String,
    token: Zeroizing<String>,
    password: Zeroizing<String>,
    courses: Option<Vec<String>>,
}

struct Session {
    course: String,
    teacher: bool,
    cidr: Option<String>,
    lease: Option<Lease>,
    _profile: NamedTempFile,
}

enum Action {
    List,
    Create(Zeroizing<String>),
    Teach(String),
    Join(String, Zeroizing<String>),
    Close(String),
}

enum Reply {
    List(Vec<String>),
    Created(String),
    Access(Access, bool),
    Closed(String),
}

impl Action {
    fn run(self, client: Client, token: &str) -> io::Result<Reply> {
        Ok(match self {
            Self::List => Reply::List(client.list(token)?),
            Self::Create(password) => Reply::Created(client.create(token, &password)?),
            Self::Teach(code) => Reply::Access(client.teach(&code, token)?, true),
            Self::Join(code, password) => Reply::Access(client.join(&code, &password)?, false),
            Self::Close(code) => {
                client.close(&code, token)?;
                Reply::Closed(code)
            }
        })
    }
}

impl Panel {
    pub(super) fn new(config: PathBuf) -> Self {
        Self { config, form: Form::default(), session: None, pending: None, error: None }
    }

    pub(super) fn active(&self) -> bool {
        self.session.is_some() || self.pending.is_some()
    }

    pub(super) fn clear_token(&mut self) {
        self.form.token.zeroize();
        self.form.password.zeroize();
        self.form.courses = None;
    }

    pub(super) fn show(&mut self, ui: &mut egui::Ui, connection: &mut Connection) {
        if let Err(err) = connection.poll() {
            self.session = None;
            self.error = Some(err.to_string());
        }
        self.poll_request(connection);
        self.poll_lease(ui.ctx(), connection);
        if let Some(delay) = connection_poll_delay(connection.status()) {
            ui.ctx().request_repaint_after(delay);
        }
        egui::CentralPanel::default().frame(theme::page()).show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.add_space(8.0);
                theme::centered(ui, 840.0, |ui| self.content(ui, connection));
            });
        });
    }

    fn content(&mut self, ui: &mut egui::Ui, connection: &mut Connection) {
        let pending = self.pending.is_some();
        if let Some(session) = &self.session {
            let (leave, target) = theme::card()
                .inner_margin(24)
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.add_enabled_ui(!pending, |ui| session.show(ui, connection)).inner
                })
                .inner;
            if leave {
                if session.teacher {
                    self.request(ui, Action::Close(session.course.clone()));
                } else {
                    self.disconnect(connection);
                }
            } else if let Some(target) = target {
                self.error = None;
                super::handoff::open(ui.ctx(), target, Targets::request_approval);
            }
        } else if let Some(action) =
            ui.add_enabled_ui(!pending, |ui| entry(ui, &mut self.form)).inner
        {
            match action {
                Action::Join(..) | Action::Teach(_) if connection.status() != Status::Stopped => {
                    self.error = Some("请先在「管理员」页断开当前组网，再加入课程。".into());
                }
                action => self.request(ui, action),
            }
        }
        if pending {
            ui.spinner();
        }
        if let Some(error) = &self.error {
            theme::notice(ui, error);
        }
    }

    fn request(&mut self, ui: &egui::Ui, action: Action) {
        let (send, receive) = mpsc::channel();
        let path = self.config.clone();
        let token = self.form.token.clone();
        let context = ui.ctx().clone();
        thread::spawn(move || {
            let result = Client::open(&path).and_then(|client| action.run(client, &token));
            let _ = send.send(result);
            context.request_repaint();
        });
        self.error = None;
        self.pending = Some(receive);
    }

    fn poll_request(&mut self, connection: &mut Connection) {
        let Some(pending) = &self.pending else { return };
        let result = match pending.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Err(io::Error::other("课堂请求未完成")),
        };
        self.pending = None;
        self.error =
            result.and_then(|reply| self.apply(reply, connection)).err().map(|err| err.to_string());
    }

    fn apply(&mut self, reply: Reply, connection: &mut Connection) -> io::Result<()> {
        match reply {
            Reply::List(courses) => self.form.courses = Some(courses),
            Reply::Created(code) => self.form.courses.get_or_insert_with(Vec::new).insert(0, code),
            Reply::Access(access, teacher) => {
                let profile = access.profile(teacher)?;
                connection.connect(profile.path(), "")?;
                self.session = Some(Session {
                    course: access.code,
                    teacher,
                    cidr: access.cidr,
                    lease: access.p2p.then(|| Lease::new(Instant::now())),
                    _profile: profile,
                });
            }
            Reply::Closed(code) => {
                if let Some(courses) = &mut self.form.courses {
                    courses.retain(|course| course != &code);
                }
                if self.session.as_ref().is_some_and(|session| session.course == code) {
                    self.disconnect(connection);
                }
            }
        }
        Ok(())
    }

    fn poll_lease(&mut self, context: &egui::Context, connection: &mut Connection) {
        let Some(session) = &mut self.session else { return };
        let Some(lease) = &mut session.lease else { return };
        let context = context.clone();
        if let Err(err) =
            lease.poll(&self.config, &session.course, connection, move || context.request_repaint())
        {
            self.session = None;
            self.error = Some(err.to_string());
        }
    }

    fn disconnect(&mut self, connection: &mut Connection) {
        connection.disconnect();
        self.session = None;
        self.error = None;
    }
}

fn entry(ui: &mut egui::Ui, form: &mut Form) -> Option<Action> {
    theme::card()
        .corner_radius(14)
        .inner_margin(0)
        .show(ui, |ui| {
            let rail_width = (ui.available_width() * 0.29).clamp(148.0, 236.0);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                let background = ui.painter().add(egui::Shape::Noop);
                let rail = intro(ui, rail_width);
                let body = egui::Frame::new().inner_margin(22).show(ui, |ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.x = 14.0;
                        ui.set_min_height(242.0);
                        form.show(ui)
                    })
                    .inner
                });
                let rect = egui::Rect::from_min_max(
                    rail.min,
                    egui::pos2(rail.max.x, body.response.rect.bottom()),
                );
                let corners = egui::CornerRadius { nw: 13, sw: 13, ne: 0, se: 0 };
                ui.painter().set(background, egui::Shape::rect_filled(rect, corners, theme::NAVY));
                let center = egui::pos2(rect.right() - 46.0, rect.bottom() - 47.0);
                theme::network_mark(ui.painter(), center, 28.0, theme::MINT.gamma_multiply(0.55));
                body.inner
            })
            .inner
        })
        .inner
}

fn intro(ui: &mut egui::Ui, width: f32) -> egui::Rect {
    egui::Frame::new()
        .inner_margin(20)
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.set_width(width - 40.0);
                ui.add_space(7.0);
                ui.label(
                    RichText::new("EASYTIER CLASSROOM").size(10.0).strong().color(theme::MINT),
                );
                ui.label(RichText::new("课堂空间").size(24.0).strong().color(egui::Color32::WHITE));
                ui.add_space(3.0);
                ui.label(
                    RichText::new("加入同一课堂，\n需要时发起远程协助。")
                        .size(13.0)
                        .color(egui::Color32::from_rgb(201, 214, 238)),
                );
            });
        })
        .response
        .rect
}

impl Form {
    fn show(&mut self, ui: &mut egui::Ui) -> Option<Action> {
        self.heading(ui);
        ui.add_space(5.0);
        if self.teacher {
            return self.manage(ui);
        }
        theme::field(ui, "课程号", "输入课程号", &mut self.course, false);
        theme::field(ui, "课程密码", "教师设置了密码才填写", &mut self.password, true);
        ui.add_space(7.0);
        ui.add_sized([ui.available_width(), 40.0], theme::primary("加入课程"))
            .clicked()
            .then(|| Action::Join(self.course.trim().into(), std::mem::take(&mut self.password)))
    }

    fn manage(&mut self, ui: &mut egui::Ui) -> Option<Action> {
        if theme::field(ui, "教师令牌", "输入教师令牌", &mut self.token, true).changed() {
            self.courses = None;
        }
        theme::field(ui, "课程密码", "可选，至少 8 个字符", &mut self.password, true);
        let action = ui
            .horizontal(|ui| {
                if ui.add(theme::primary("创建课程")).clicked() {
                    Some(Action::Create(std::mem::take(&mut self.password)))
                } else if ui.button("查询课程").clicked() {
                    Some(Action::List)
                } else {
                    None
                }
            })
            .inner;
        if let Some(courses) = &self.courses {
            if courses.is_empty() {
                theme::hint(ui, "暂无课程");
            }
            for code in courses {
                if let Some(action) = course_row(ui, code) {
                    return Some(action);
                }
            }
        }
        action
    }

    fn heading(&mut self, ui: &mut egui::Ui) {
        let was_teacher = self.teacher;
        ui.horizontal(|ui| {
            theme::title(ui, if self.teacher { "开始授课" } else { "加入课堂" });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                egui::Frame::new().fill(theme::SURFACE).corner_radius(9).inner_margin(3).show(
                    ui,
                    |ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        if ui.add(theme::tab("教师", self.teacher)).clicked() {
                            self.teacher = true;
                        }
                        if ui.add(theme::tab("学生", !self.teacher)).clicked() {
                            self.teacher = false;
                            self.token.zeroize();
                            self.courses = None;
                        }
                    },
                );
            });
        });
        if self.teacher != was_teacher {
            self.password.zeroize();
        }
        let description = if self.teacher {
            "创建课程后，将课程号和所设密码发给学生。"
        } else {
            "输入教师分享的课程号，按需填写密码。"
        };
        ui.label(RichText::new(description).size(13.0).color(theme::MUTED));
    }
}

fn course_row(ui: &mut egui::Ui, code: &str) -> Option<Action> {
    ui.vertical(|ui| {
        ui.label(egui::RichText::new(code).monospace());
        ui.horizontal(|ui| {
            if ui.button("复制课程号").clicked() {
                ui.ctx().copy_text(code.into());
            }
            if ui.button("进入课程").clicked() {
                Some(Action::Teach(code.into()))
            } else if ui.button("结束课程").clicked() {
                Some(Action::Close(code.into()))
            } else {
                None
            }
        })
        .inner
    })
    .inner
}

impl Session {
    fn show(&self, ui: &mut egui::Ui, connection: &Connection) -> (bool, Option<Targets>) {
        let leave = ui
            .horizontal(|ui| {
                theme::title(ui, "课堂");
                theme::status(ui, if self.teacher { "教师" } else { "学生" }, theme::BLUE);
                if self.lease.is_some() {
                    theme::status(ui, "P2P 优先", theme::BLUE);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.button(if self.teacher { "结束课程" } else { "退出课程" }).clicked()
                })
                .inner
            })
            .inner;
        if self.teacher && ui.button("复制课程号").clicked() {
            ui.ctx().copy_text(self.course.clone());
        }
        let view = connection.snapshot().filter(|_| !connection.refresh_failed());
        self.show_addresses(ui, classroom::local_address(view));
        let rows = view.and_then(|view| classroom::roster(view, self.teacher));
        let Some(rows) = rows else {
            let hint = match connection.status() {
                Status::Authorizing => "请授权启动 EasyTier 特权助手。",
                _ if connection.refresh_failed() => "正在重试读取课堂成员…",
                _ if self.teacher => "正在建立课堂网络…",
                _ => "等待教师上线…",
            };
            empty_roster(ui, hint);
            return (leave, None);
        };
        (leave, show_roster(ui, &rows))
    }

    fn show_addresses(&self, ui: &mut egui::Ui, local: LocalAddress) {
        let (address, color) = match local {
            LocalAddress::Unknown => ("尚未读取".into(), theme::MUTED),
            LocalAddress::Unassigned => ("尚未分配".into(), theme::MUTED),
            LocalAddress::Assigned(ip) => (ip.to_string(), theme::BLUE),
            LocalAddress::Conflict(ip) => (format!("{ip}（地址冲突）"), theme::WARNING),
        };
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            theme::hint(ui, "课程网段");
            ui.label(
                RichText::new(self.cidr.as_deref().unwrap_or("自动分配（旧课程）")).monospace(),
            );
            ui.separator();
            theme::hint(ui, "本机虚拟 IP");
            ui.label(RichText::new(address).monospace().color(color));
        });
    }
}

fn empty_roster(ui: &mut egui::Ui, message: &str) {
    ui.add_space(8.0);
    egui::Frame::new().fill(theme::SURFACE).corner_radius(9).inner_margin(18).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        theme::hint(ui, message);
    });
}

fn show_roster(
    ui: &mut egui::Ui,
    rows: &[(Member<'_>, Targets, &easytier_ui::Peer)],
) -> Option<Targets> {
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new("在线成员").size(16.0).strong());
        theme::status(ui, &rows.len().to_string(), theme::SUCCESS);
    });
    if rows.is_empty() {
        empty_roster(ui, "等待学生加入…");
        return None;
    }
    theme::hint(ui, "远程协助需要对方在 RustDesk 中确认。");
    ui.add_space(4.0);
    let mut target = None;
    for &(member, route, peer) in rows {
        ui.separator();
        if roster_row(ui, member, route, peer.is_relay()) {
            target = Some(route);
        }
    }
    target
}

fn roster_row(ui: &mut egui::Ui, member: Member<'_>, route: Targets, relay: bool) -> bool {
    let label = match member {
        Member::Teacher => "教师".into(),
        Member::Student(id) => format!("学生 · {id}"),
    };
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), 38.0),
        egui::Layout::right_to_left(egui::Align::Center),
        |ui| {
            let assist = ui.button("远程协助").clicked();
            let (path, color) =
                if relay { ("中继", theme::WARNING) } else { ("直连", theme::SUCCESS) };
            theme::status(ui, path, color);
            ui.label(RichText::new(route.peer_ip().to_string()).monospace().color(theme::BLUE));
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.add(egui::Label::new(RichText::new(&label).size(14.0)).truncate())
                    .on_hover_text(label);
            });
            assist
        },
    )
    .inner
}
