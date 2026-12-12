"use strict";

const $ = id => document.getElementById(id);
let credential = "";
let users = [];
let pending;

function clearToken() {
  $("token").value = "";
  $("recipient").textContent = "";
  $("feedback").textContent = "";
}

function logout() {
  pending?.abort();
  if (credential) {
    fetch("./api/logout", {
      method: "POST", keepalive: true, redirect: "error", body: "{}",
      headers: { Authorization: `Bearer ${credential}`, "Content-Type": "application/json" },
    }).catch(() => {});
  }
  credential = "";
  $("password-dialog").close();
  $("password-form").reset();
  $("teacher-dialog").close();
  $("teacher-form").reset();
  users = [];
  $("workspace").hidden = true;
  $("notice").textContent = "";
  $("editor").close();
  $("issued").close();
  clearToken();
  $("create").reset();
  $("search").value = "";
  render();
  $("login").hidden = false;
  $("secret").value = "";
  $("secret").focus();
  document.querySelectorAll('[role="alert"]').forEach(node => node.textContent = "");
}

function activePanel() {
  if ($("password-dialog").open) return $("password-form");
  if ($("teacher-dialog").open) return $("teacher-form");
  if (!$("login").hidden) return $("login");
  return $("editor").open ? $("create") : $("roster");
}

function showError(message) {
  activePanel().querySelector('[role="alert"]').textContent = message;
}

async function request(path, body, onSuccess) {
  if (pending) return;
  pending = new AbortController();
  const { signal } = pending;
  const panel = activePanel();
  const headers = credential ? { Authorization: `Bearer ${credential}` } : {};
  if (body) headers["Content-Type"] = "application/json";
  $("notice").textContent = "";
  panel.inert = true;
  showError("");
  let response, data;
  try {
    response = await fetch(`./api/${path}`, {
      method: body ? "POST" : "GET",
      headers, signal, body: JSON.stringify(body),
      cache: "no-store", redirect: "error",
    });
    data = await response.json();
  } catch {
    if (!signal.aborted) showError("请求未完成，请检查管理服务后刷新核实。");
    return;
  } finally {
    panel.inert = false;
    pending = null;
  }
  if (signal.aborted) return;
  if (response.ok) return onSuccess(data);
  if (response.status === 401) logout();
  showError(data.error || "请求失败");
}

function showToken(user, token) {
  $("recipient").textContent = `${user.name}（${user.number}）`;
  $("token").value = token;
  $("issued").showModal();
}

function copyToken(user) {
  request("token", { id: user.id }, async ({ token }) => {
    try {
      await navigator.clipboard.writeText(token);
      $("notice").textContent = `已复制 ${user.name} 的教师令牌`;
    } catch {
      if (credential) showToken(user, token);
    }
  });
}

function rotate(user) {
  if (!confirm(`重置 ${user.name}（${user.number}）的教师令牌？原令牌将立即失效。`)) return;
  request("rotate", { id: user.id }, ({ token }) => showToken(user, token));
}

function toggle(user) {
  const enabled = !user.enabled;
  request("enabled", { id: user.id, enabled }, () => {
    user.enabled = enabled;
    render();
  });
}

function action(label, handle) {
  const button = document.createElement("button");
  button.textContent = label;
  button.onclick = handle;
  return button;
}

function userActions(user) {
  const enabled = action(user.enabled ? "禁用" : "启用", () => toggle(user));
  if (user.role !== "teacher") return [enabled];

  const more = document.createElement("details");
  const summary = document.createElement("summary");
  summary.textContent = "更多操作";
  more.append(
    summary, enabled,
    action("复制令牌", () => copyToken(user)),
    action("重置令牌", () => rotate(user))
  );
  return [action("设置密码", () => openTeacherPassword(user)), more];
}

function userRow(user) {
  const row = document.createElement("tr");
  const number = document.createElement("small");
  number.textContent = user.number;
  row.insertCell().append(user.name, number);
  const teacher = user.role === "teacher";
  row.insertCell().textContent = teacher ? "教师" : "学生";
  const status = document.createElement("span");
  status.className = user.enabled ? "enabled" : "disabled";
  status.textContent = user.enabled ? "已启用" : "已禁用";
  row.insertCell().append(status);
  row.insertCell().append(...userActions(user));
  return row;
}

function render() {
  const query = $("search").value.trim().toLowerCase();
  const matches = users.filter(({ name, number }) =>
    name.toLowerCase().includes(query) || number.toLowerCase().includes(query)
  );
  $("rows").replaceChildren(...matches.map(userRow));
  $("count").textContent = query ? `${matches.length} / ${users.length} 人` : `共 ${users.length} 人`;
  $("empty").textContent = matches.length ? "" : query ? "未找到匹配的用户" : "点击「添加用户」创建教师账号，或从 Excel 批量导入学生。";
}

function openPasswordDialog(initial) {
  $("password-form").reset();
  $("current-field").disabled = initial;
  $("password-title").textContent = initial ? "首次登录，请修改管理员初始密码" : "修改管理员密码";
  $("password-dialog").showModal();
  showError("");
  $(initial ? "new-password" : "current").focus();
}

function enter(session, message = "") {
  credential = session.token;
  if (session.must_change) return openPasswordDialog(true);
  request("users", undefined, data => {
    users = data.users;
    render();
    $("login").hidden = true;
    $("workspace").hidden = false;
    $("notice").textContent = message;
    $("search").focus();
  });
}

$("login").onsubmit = event => {
  event.preventDefault();
  const password = $("secret").value;
  $("secret").value = "";
  request("login", { password }, enter);
};

$("change-password").onclick = () => openPasswordDialog(false);
$("cancel-password").onclick = () => {
  if ($("current-field").disabled) logout();
  else $("password-dialog").close();
};
$("password-dialog").oncancel = event => {
  event.preventDefault();
  if (!pending) $("cancel-password").click();
};
$("password-dialog").onclose = () => $("password-form").reset();

$("password-form").onsubmit = event => {
  event.preventDefault();
  const current = $("current").value;
  const password = $("new-password").value;
  if (password !== $("confirm-password").value) return showError("两次输入的新密码不一致");
  request("password", { current, password }, session => {
    $("password-dialog").close();
    enter(session, "管理员密码已修改");
  });
};

$("logout").onclick = logout;
window.addEventListener("pagehide", logout);
$("search").oninput = render;

function teacherPasswordError(password) {
  const length = [...password].length;
  if (length < 8 || length > 128 || !/\S/.test(password)) {
    return "密码须为 8–128 个字符，不能全为空白";
  }
  return "";
}

function saveTeacherPassword(user) {
  const password = $("teacher-password").value;
  const error = teacherPasswordError(password);
  if (error) return showError(error);
  if (password !== $("teacher-confirm").value) return showError("两次输入的新密码不一致");
  $("teacher-form").reset();
  request("teacher-password", { id: user.id, password }, () => {
    $("teacher-dialog").close();
    $("notice").textContent = `${user.name} 的教师密码已设置，旧会话已失效。`;
  });
}

function openTeacherPassword(user) {
  $("teacher-name").textContent = `${user.name}（工号：${user.number}）`;
  $("teacher-form").onsubmit = event => {
    event.preventDefault();
    saveTeacherPassword(user);
  };
  $("teacher-dialog").showModal();
  showError("");
}

$("cancel-teacher").onclick = () => $("teacher-dialog").close();
$("teacher-dialog").oncancel = event => {
  if (pending) event.preventDefault();
};
$("teacher-dialog").onclose = () => {
  $("teacher-form").reset();
  $("teacher-form").onsubmit = null;
  $("teacher-name").textContent = "";
};

function updateRole() {
  const teacher = $("role").value === "teacher";
  $("number-label").textContent = teacher ? "工号" : "学号";
  $("teacher-field").disabled = !teacher;
  $("initial-password").value = "";
  showError("");
}

function openEditor(batch) {
  $("single").disabled = batch;
  $("batch").disabled = !batch;
  $("editor-title").textContent = batch ? "批量导入学生" : "添加用户";
  $("save").textContent = batch ? "确认导入" : "确认添加";
  $("editor").showModal();
  updateRole();
}

$("role").onchange = updateRole;
$("add").onclick = () => openEditor(false);
$("import").onclick = () => openEditor(true);
$("editor").onclose = () => $("create").reset();
$("cancel").onclick = () => $("editor").close();
$("editor").oncancel = event => {
  if (pending) event.preventDefault();
};

function parseStudents(text) {
  const lines = text.split(/\r\n?|\n/);
  if (lines.at(-1) === "") lines.pop();
  if (!lines.length || lines.length > 500) throw new Error("每次请导入 1–500 人");

  const seen = new Set(users.map(user => user.number));
  return lines.map((line, index) => {
    const fields = line.split("\t").map(value => value.trim());
    const [number, name] = fields;
    const row = `第 ${index + 1} 行`;
    if (fields.length !== 2 || !number || !name) {
      throw new Error(`${row}请填写学号和姓名，用制表符分隔`);
    }
    if (!index && number === "学号" && name === "姓名") throw new Error("请去掉表头");
    if (fields.some(value => [...value].length > 64)) {
      throw new Error(`${row}的学号或姓名超过 64 个字符`);
    }
    const key = number.replace(/\s/g, "");
    if (seen.has(key)) throw new Error(`${row}的学号 ${number} 与已有编号或本批次重复，整批未导入`);
    seen.add(key);
    return { number, name };
  });
}

function addUsers(added) {
  $("editor").close();
  users.unshift(...added);
  $("search").value = "";
  showError("");
  render();
}

function importStudents() {
  let students;
  try {
    students = parseStudents($("students").value);
  } catch (error) {
    showError(error.message);
    return;
  }
  request("students", { students }, data => {
    addUsers(data.users);
    $("notice").textContent = `已导入 ${data.users.length} 名学生`;
  });
}

$("create").onsubmit = event => {
  event.preventDefault();
  if (!$("batch").disabled) return importStudents();
  const role = $("role").value;
  const number = $("number").value.trim();
  const name = $("name").value.trim();
  const body = { role, number, name };
  if (role === "teacher") {
    body.password = $("initial-password").value;
    const error = teacherPasswordError(body.password);
    if (error) return showError(error);
    $("initial-password").value = "";
  }
  request("users", body, user => addUsers([user]));
};

$("done").onclick = () => $("issued").close();
$("issued").onclose = clearToken;
$("copy").onclick = async () => {
  try {
    await navigator.clipboard.writeText($("token").value);
    $("feedback").textContent = "已复制";
  } catch {
    $("token").select();
    $("feedback").textContent = "请手动复制已选中的令牌";
  }
};
