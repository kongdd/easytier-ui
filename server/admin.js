"use strict";
const $ = id => document.getElementById(id);
const roles = { admin: "管理员", teacher: "教师", student: "学生" };
let token = "", current = null, selectedCourse = null;

async function api(path, body) {
    const headers = token ? { Authorization: "Bearer " + token } : {};
    const options = { headers, cache: "no-store" };
    if (body !== undefined) {
        options.method = "POST";
        headers["Content-Type"] = "application/json";
        options.body = JSON.stringify(body);
    }
    const response = await fetch(path, options);
    if (!response.ok) {
        if (response.status === 401 && token) reset();
        throw new Error(({400:"输入无效",401:"登录失败或已过期",403:"无权操作",409:"不能禁用最后一个管理员",429:"尝试过于频繁"})[response.status] || "服务请求失败：" + response.status);
    }
    return response.json();
}

function action(fn) {
    return async event => {
        event.preventDefault();
        $("message").textContent = "";
        try { await fn(event); }
        catch (error) { $("message").textContent = error.message; }
    };
}

function reset() {
    token = ""; current = null;
    $("identity").textContent = "";
    $("dashboard").hidden = $("logout").hidden = true;
    $("login").hidden = false;
    for (const id of ["users", "networks", "courses", "history", "members"]) $(id).replaceChildren();
    selectedCourse = null;
    $("membersSection").hidden = true;
    $("userForm").reset(); $("courseForm").reset();
}

function row(parent, values, label, handler) {
    const tr = document.createElement("tr");
    for (const value of values) {
        const td = document.createElement("td");
        td.textContent = value;
        tr.append(td);
    }
    const td = document.createElement("td"), button = document.createElement("button");
    button.textContent = label;
    button.onclick = action(handler);
    td.append(button); tr.append(td); parent.append(tr);
}

async function loadUsers() {
    const {users} = await api("/account/users");
    $("users").replaceChildren();
    for (const user of users) row($("users"), [user.username, roles[user.role], user.enabled ? "启用" : "禁用"], "编辑", () => {
        const fields = $("userForm").elements;
        fields.username.value = user.username;
        fields.role.value = user.role;
        fields.enabled.checked = Boolean(user.enabled);
        fields.password.value = "";
    });
}

async function loadNetworks() {
    const {networks, assignments} = await api("/account/networks");
    $("networks").replaceChildren();
    for (const [role, name] of Object.entries(roles)) {
        const form = document.createElement("form"), label = document.createElement("label");
        const select = document.createElement("select"), button = document.createElement("button");
        label.textContent = name;
        select.setAttribute("aria-label", name + "默认网络");
        select.add(new Option("无默认网络", ""));
        for (const network of networks) select.add(new Option(network.name, network.id));
        if (assignments[role] && !networks.some(n => n.id === assignments[role]))
            select.add(new Option("原网络不可用", assignments[role]));
        select.value = assignments[role] || "";
        button.textContent = "保存";
        form.append(label, select, button);
        form.onsubmit = action(async () => {
            await api("/account/networks", {role, network_id: select.value || null});
            await loadNetworks();
        });
        $("networks").append(form);
    }
}

function timeText(value) {
    return value ? new Date(value * 1000).toLocaleString() : "—";
}

function courseRow(parent, course, historical) {
    const tr = document.createElement("tr");
    const name = document.createElement("td"), code = document.createElement("div");
    name.textContent = course.title + (course.protected ? " · 有密码" : "");
    code.textContent = course.code; code.className = "muted";
    name.append(code); tr.append(name);
    const values = [course.owner || "旧版 / 未分配", course.cidr || "—", timeText(course.created_at)];
    if (historical) values.push(timeText(course.closed_at));
    for (const value of values) {
        const td = document.createElement("td"); td.textContent = value; tr.append(td);
    }
    if (!historical) {
        const td = document.createElement("td"), actions = document.createElement("div");
        actions.className = "actions";
        for (const [label, handler] of [
            ["复制课号", async () => { await navigator.clipboard.writeText(course.code); $("message").textContent = "课程号已复制"; }],
            ["查看成员", () => showMembers(course)],
            ["结束课程", async () => {
                if (!confirm("结束课程？受管理的课堂客户端将断开。")) return;
                await api("/close", {code: course.code}); await loadCourses();
            }],
        ]) {
            const button = document.createElement("button"); button.textContent = label;
            button.onclick = action(handler); actions.append(button);
        }
        td.append(actions); tr.append(td);
    }
    parent.append(tr);
}

async function showMembers(course) {
    const {members, observed_at} = await api("/account/course/members", {code: course.code});
    selectedCourse = course;
    $("membersTitle").textContent = course.title + " · 网关可见学生节点 " + members.length + " · " + timeText(observed_at);
    $("members").replaceChildren();
    for (const peer of members) {
        const tr = document.createElement("tr");
        for (const value of [peer.hostname || ("节点 " + peer.peer_id), peer.ipv4 || "—"]) {
            const td = document.createElement("td"); td.textContent = value; tr.append(td);
        }
        $("members").append(tr);
    }
    $("membersSection").hidden = false;
}

async function loadCourses() {
    const {courses, history} = await api("/account/courses");
    $("courses").replaceChildren(); $("history").replaceChildren();
    $("activeCount").textContent = courses.length;
    $("historyCount").textContent = history.length;
    for (const course of courses) courseRow($("courses"), course, false);
    for (const course of history) courseRow($("history"), course, true);
    if (selectedCourse && !courses.some(c => c.code === selectedCourse.code)) {
        selectedCourse = null; $("membersSection").hidden = true;
    }
}

function showPage(id) {
    for (const button of document.querySelectorAll("[data-page]")) {
        const permitted = current.role === "admin" || button.dataset.page === "coursesSection";
        button.hidden = !permitted;
        const active = permitted && button.dataset.page === id;
        button.setAttribute("aria-selected", String(active));
        $(button.dataset.page).hidden = !active;
    }
}

for (const button of document.querySelectorAll("[data-page]"))
    button.onclick = () => showPage(button.dataset.page);
$("refreshMembers").onclick = action(() => selectedCourse && showMembers(selectedCourse));
$("hideMembers").onclick = () => { selectedCourse = null; $("membersSection").hidden = true; };

async function refresh() {
    await loadCourses();
    if (current.role === "admin") {
        await loadUsers();
        await loadNetworks();
    }
}

$("login").onsubmit = action(async () => {
    const form = $("login"), body = Object.fromEntries(new FormData(form));
    const result = await api("/account/login", body);
    form.reset();
    token = result.token;
    if (!["teacher", "admin"].includes(result.role)) {
        await api("/account/logout", {});
        reset();
        throw new Error("学生账户不能进入管理后台");
    }
    current = result;
    $("identity").textContent = result.username + " · " + roles[result.role];
    $("login").hidden = true;
    $("dashboard").hidden = $("logout").hidden = false;
    showPage("coursesSection");
    await refresh();
});
$("logout").onclick = action(async () => { try { await api("/account/logout", {}); } finally { reset(); } });
$("userForm").onsubmit = action(async () => {
    const form = $("userForm"), body = Object.fromEntries(new FormData(form));
    body.enabled = form.elements.enabled.checked;
    await api("/account/users", body);
    form.reset();
    await loadUsers();
});
$("courseForm").onsubmit = action(async () => {
    const form = $("courseForm");
    await api("/account/courses", Object.fromEntries(new FormData(form)));
    form.reset();
    await loadCourses();
});
$("refresh").onclick = action(refresh);
