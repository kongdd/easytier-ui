# 课堂使用指南

## 教师

1. 打开 EasyTier UI，选择「上课 → 教师」，输入部署者提供的**教师令牌**。它不是本机管理员密码，也不是 EasyTier Web 密码。
2. 可设置课程密码（至少 8 个字符，最多 128 个 UTF-8 字节），再点「创建课程」；留空即可只凭课程号加入。已建好的课程可点「查询课程」找回。
3. 点「进入课程」上线，再点「复制课程号」，把课号和所设密码私发给学生。只创建、不进入，学生会看到「等待教师上线…」。
4. 下课时点「结束课程」。这会删除 EasyTier Web 中的网络组，旧课程号无法再用。关闭窗口不是结束课程。

## 学生

1. 打开 EasyTier UI，选择「上课 → 学生」，粘贴老师发来的 **32 位课程号**；老师设了密码才填写课程密码，再点「加入课程」。学生不需要账号或教师令牌。
2. 教师上线且网络可达后，会出现「在线成员」。学生仅显示临时编号，不用于身份认证或考勤。
3. 点「退出课程」仅断开自己的连接。提示「等待教师上线…」时，先确认老师已经点了「进入课程」，再检查网络。

首次使用虚拟网卡时请完成系统授权。需要远程协助时，在在线成员旁点击「远程协助」；双方须安装 RustDesk，被控方须开启局域网直连并在本机确认。详见 [README](../README.md)。

## 端口与安全组

| TCP 端口 | 用途 | 公网入站 |
| --- | --- | --- |
| `8443` | 课堂 HTTPS 入口：教师建课、查询、关课，学生凭课号领取入网配置。 | 用此入口时放行 |
| `22020` | EasyTier 组网网关：师生拿到入网配置后，通过它连入课堂。 | 放行 |
| `11211` | EasyTier Web 管理页和管理 API，通过 SSH 转发访问。 | 不放行，仅本机监听 |
| `17452` | 课堂服务的本机端口，由 HTTPS 反代转发到这里。 | 不放行，仅本机监听 |
| `17453` | 课堂用户管理后台，由 `8443/admin/` 反代。 | 不放行，仅本机监听 |

`tengxun` 的 `443` 已由 Rathole 占用，旧 core 的 `11010` 也保持不变。使用 `8443` 时，腾讯云安全组只需新增入站 TCP `8443` 和 `22020`。若改用现有 `443` 反代，则只需新增 `22020`。

## 部署与配置

1. 在服务器运行 [EasyTier Web 2.7.1](https://github.com/EasyTier/EasyTier/releases/tag/v2.7.1)，启用集中组网网关。将 `relay.example.com` 换成师生设备能访问的网关域名或 IP。向师生开放 TCP `22020`，不要将管理 API `11211` 暴露到公网，也不要启用 `--webhook-url`。

   ```sh
   easytier-web --db et.db --api-server-addr 127.0.0.1 -a 11211 -c 22020 -p tcp \
     --gateway-peer-url tcp://relay.example.com:22020 --gateway-relay-data
   ```

2. 为课堂服务准备专用 EasyTier Web 账号，禁用不需要的开放注册，不使用默认密码。在仓库根目录用 Bash 启动服务（需要 Python 3.10+ 和 OpenSSL）：

   ```bash
   export EASYTIER_WEB_USER=classroom  # 改成已创建的 Web 用户名
   read -rsp 'EasyTier Web 密码: ' EASYTIER_WEB_PASSWORD; printf '\n'
   export EASYTIER_WEB_PASSWORD
   token_file="$HOME/.easytier-classroom-teacher-token"
   if [[ ! -f "$token_file" ]]; then
     (umask 077; set -C; openssl rand -hex 32 > "$token_file") || exit 1
   fi
   export CLASSROOM_TEACHER_TOKEN="$(< "$token_file")"
   # 先按下文初始化管理后台，再设置同一数据库路径：
   export CLASSROOM_USERS_DB="$HOME/.local/share/easytier-classroom/users.db"
   python3 server/classroom.py
   ```

   首次生成的令牌保存在上面的文件中；重启时读取原文件即可。课堂服务默认访问 `http://127.0.0.1:11211`；若 Web 在另一台机器，通过 `EASYTIER_WEB_URL` 指定可信的 HTTPS 地址。服务监听 `127.0.0.1:17452`（可用 `CLASSROOM_PORT` 修改）。

3. 用可信证书配置 HTTPS 反代，将请求转发到 `http://127.0.0.1:17452`。使用 `8443` 时，客户端地址须带端口（如 `https://class.example.com:8443`）；复用 `443` 时可省略。保留 `Authorization` 头，对 `POST /join` 限速，不记录请求体或认证头。师生都用同一个服务地址。新版客户端用工号和教师密码登录；反代应覆盖 `X-Classroom-IP` 为真实来源地址，用于登录失败限速。
4. 将课堂服务地址单独写入一行 `classroom-api.txt`：Windows 放在 `easytier-ui.exe` 旁（打包时放进 `payload`）；macOS 打包时设 `CLASSROOM_API_FILE=/path/to/classroom-api.txt`，不要直接修改已签名的应用。文件里只放地址，不放令牌或密码。

不要公开分享课程号、课程密码。课堂密码与 EasyTier 网络密钥独立；学生拿到的是最长 24 小时的入网凭据。密码只保存加盐哈希，数据库默认为服务工作目录下的 `classroom-passwords.db`（可用 `CLASSROOM_PASSWORD_DB` 指定）。请与 EasyTier Web 数据库一起备份；密码库丢失时受保护课程拒绝入课。`CLASSROOM_TEACHER_TOKEN` 是兼容旧版的全局令牌，可以管理全部课程，包括没有归属的旧课。切换到独立教师账号前，务必轮换曾经共用的全局令牌，之后只交由运维保管。

### 课堂用户管理

管理后台独立于 EasyTier Web，不修改 `et.db`。两个进程使用同一份 `CLASSROOM_USERS_DB`，其中保存教师账号、学生名册和课程归属。请将它纳入课堂备份。未设置该变量时，课堂 API 只支持旧令牌模式，不提供教师密码登录。

在服务器仓库根目录运行以下命令，先启动管理后台，再启动配置了相同数据库绝对路径的课堂 API。两个服务都需设置 `CLASSROOM_USERS_DB`，无需配置管理员令牌。

```bash
umask 077
state="$HOME/.local/share/easytier-classroom"
mkdir -p "$state"
export CLASSROOM_USERS_DB="$state/users.db"
python3 -B -m server.admin
```

`tengxun` 已由 systemd 用户服务 `easytier-classroom-admin` 启动后台，白名单内的管理员可直接打开[课堂管理后台](https://ecohydro.top:8443/admin/)。无需 SSH 隧道或用户名。

- 首次使用初始密码 `admin` 登录后，必须立即设置 8–128 个字符的新密码，才能访问名册。部署时应先限制白名单，完成初始化后再开放给其他管理员。
- 后续点击右上角「修改密码」，验证当前密码后保存。旧会话随即失效，当前浏览器会自动重新登录。密码以加盐 scrypt 摘要保存在用户库中，重启不会重置。旧管理员令牌不再有效，教师个人令牌不受影响。

如果返回 403，先核实管理员的公网出口 IP。也可临时通过 SSH 访问：

```sh
ssh -N -L 127.0.0.1:17453:127.0.0.1:17453 tengxun
```

隧道建立后打开[本机转发地址](http://127.0.0.1:17453/)。不要将该端口暴露到公网，也不要将任何令牌写入安装包。

- 「添加用户 → 教师」填写工号、姓名和 8–128 个字符的教师密码，单独告知教师本人。已有教师沿用原编号作为工号，首次使用密码前请在名册中点「设置密码」。忘记密码也在此重置，无需重建账号，原有课程归属不变。
- 教师登录会话有效期 8 小时，只保存在内存中。退出登录、重置密码或禁用账号会使对应会话失效。课堂服务重启后需要重新登录。
- 旧版客户端仍可用教师令牌。名册「更多操作」可复制或重置令牌，旧版仅存摘要的令牌需重置一次才能复制。设置教师密码不会更换旧令牌；如怀疑令牌泄露，请同时重置令牌或禁用账号。
- 首次签发新版教师令牌时，管理后台在用户库旁生成密钥文件（例如 `users.db.key`）。令牌由密钥和每次签发的随机值推导，不以明文入库。请单独加密备份该密钥，恢复时与用户库配套使用。
- 禁用教师阻止其后续管理请求，不会撤回已经发放的组网凭据。需要断开整门课时，应另行关课。
- 批量导入学生时，从 Excel 复制「学号、姓名」两列数据，不含表头，每次最多 500 人。学号列请设为文本以保留前导零。遇到重复编号或无效数据，整批不写入。
- 学生记录只用于维护名册。入课仍使用课程号和可选密码，不核验学号；在名册中禁用学生不会阻止入课，也不能用来证明出勤。

### tengxun 的 8443 入口

课堂客户端和管理页共用 `https://ecohydro.top:8443`，复用现有域名，无需新增 DNS 记录。[Caddy](../server/Caddyfile) 按路径分流：

- `/teacher/login`、`/teacher/logout`、`/courses`、`/courses/protected`、`/join`、`/teach`、`/close`、`/status` 转发到本机 `17452`，教师管理操作须携带登录会话或旧版令牌。
- `/admin/` 进入课堂用户管理后台（本机 `17453`）。沿用 `CLASSROOM_ADMIN_CIDRS`；如只允许某个额外地址访问课堂管理，可在同一份 `caddy.env` 中配置 `CLASSROOM_ROSTER_CIDRS`，不影响根地址的访问权限。
- 浏览器直接打开根地址进入 EasyTier Web（本机 `11211`）。管理页仅允许白名单 IP，仍需登录。白名单在服务器 `~/.local/share/easytier-classroom/ingress/caddy.env` 的 `CLASSROOM_ADMIN_CIDRS`，修改后重启 `easytier-classroom-https`。

`8443` 使用独立的 Let's Encrypt 证书，通过 DNS-01 签发，不改现有 `80`、`443`。`amd` 上的 `easytier-classroom-cert-renew.timer` 每天检查续签。续签后，[部署脚本](../scripts/deploy-classroom-cert.sh) 校验证书并重启 `tengxun` 上的 `easytier-classroom-https`。

### SSH 管理

如需浏览器管理页，使用发行包里的 `easytier-web-embed` 替换上述 `easytier-web`。网页和管理 API 仍只监听回环，通过 SSH 转发访问：

```sh
ssh -N -L 127.0.0.1:11212:127.0.0.1:11211 your-server
```

将 `your-server` 替换为 SSH 主机名或别名（如 `tengxun`）。保持终端运行，浏览器打开 `http://127.0.0.1:11212`，使用 EasyTier Web 账号登录。

## 本机测试

同机测试时，网关的 `--gateway-peer-url` 用 `tcp://127.0.0.1:22020`，`classroom-api.txt` 用 `http://127.0.0.1:17452`。回环地址只适用于同一台机器；网关监听端口仍应由防火墙限制在测试范围内。

本机 macOS 测试环境的令牌保存在 `~/Library/Application Support/org.course-assistant.easytier-ui/classroom-test/teacher-token`。安装的客户端默认连公网课堂；若要用它测试本机服务，请用本机地址重新打包。也可从仓库根目录执行联调（`easytier-core` 和 `easytier-cli` 须在 `PATH` 中）：

```sh
python3 tests/classroom_live.py http://127.0.0.1:17452 \
  "$HOME/Library/Application Support/org.course-assistant.easytier-ui/classroom-test/teacher-token"
```

脚本自动建课、启动师生节点、检查互见、关课并验证旧号失效。可在末尾加 `--protected` 测试受密码保护的课程（缺密码及错密码均应拒绝）。不启用 TUN，也不测试 RustDesk。跨设备实测请使用 HTTPS 课堂地址和两端均可达的网关地址。
