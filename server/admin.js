"use strict";
const $ = id => document.getElementById(id);
const roles = { admin: "管理员", teacher: "教师", student: "学生" };
let token = "", current = null;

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
    for (const id of ["users", "networks", "courses"]) $(id).replaceChildren();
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

async function loadCourses() {
    const {courses} = await api("/account/courses");
    $("courses").replaceChildren();
    for (const course of courses) row($("courses"), [course.code, course.owner || "旧版 / 未分配"], "结束课程", async () => {
        if (!confirm("结束课程？学生将断开课堂网络。")) return;
        await api("/close", {code: course.code});
        await loadCourses();
    });
}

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
    $("usersSection").hidden = $("networksSection").hidden = result.role !== "admin";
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
    const form = $("courseForm"), password = form.elements.password.value;
    await api(password ? "/courses/protected" : "/courses", {password});
    form.reset();
    await loadCourses();
});
$("refresh").onclick = action(refresh);
