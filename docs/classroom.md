# 课堂使用指南

## 教师

1. 打开 EasyTier UI，选择「上课 → 教师」，输入部署者提供的**教师令牌**。它不是本机管理员密码，也不是 EasyTier Web 密码。
2. 点「创建课程」。如果课程已经建好，点「查询课程」找回课程号。
3. 点「进入课程」上线，再点「复制课程号」，把课程号私发给学生。只创建、不进入，学生会看到「等待教师上线…」。
4. 下课时点「结束课程」。这会删除 EasyTier Web 中的网络组，旧课程号无法再用。关闭窗口不是结束课程。

## 学生

1. 打开 EasyTier UI，选择「上课 → 学生」，粘贴老师发来的 **32 位课程号**，点「加入课程」。不需要密码、账号或教师令牌。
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
   python3 server/classroom.py
   ```

   首次生成的令牌保存在上面的文件中；重启时读取原文件即可。课堂服务默认访问 `http://127.0.0.1:11211`；若 Web 在另一台机器，通过 `EASYTIER_WEB_URL` 指定可信的 HTTPS 地址。服务监听 `127.0.0.1:17452`（可用 `CLASSROOM_PORT` 修改）。

3. 用可信证书配置 HTTPS 反代，将请求转发到 `http://127.0.0.1:17452`。使用 `8443` 时，客户端地址须带端口（如 `https://class.example.com:8443`）；复用 `443` 时可省略。保留 `Authorization` 头，对 `POST /join` 限速，不记录请求体或认证头。师生都用同一个服务地址，令牌只发给教师。
4. 将课堂服务地址单独写入一行 `classroom-api.txt`：Windows 放在 `easytier-ui.exe` 旁（打包时放进 `payload`）；macOS 打包时设 `CLASSROOM_API_FILE=/path/to/classroom-api.txt`，不要直接修改已签名的应用。文件里只放地址，不放令牌或密码。

知道课程号就能加入，不要公开分享。学生拿到的是有效期最长 24 小时的入网凭据，不是组网密码。持有教师令牌的人可管理该专用账号下的所有课堂。

### tengxun 的 8443 入口

已准备 [Caddy 配置](../server/Caddyfile)和 `easytier-classroom-https.service`。两个域名共用 `8443`，按域名区分用途：

- `https://classroom.ecohydro.top:8443`：师生客户端地址，转发到本机 `17452`。
- `https://classroom-admin.ecohydro.top:8443`：管理页，转发到本机 `11211`；只接受白名单内的 IP，仍需 EasyTier Web 登录。初始白名单含本机和部署时的 SSH 来源 IP；后续可修改 `ingress/caddy.env` 中的 `CLASSROOM_ADMIN_CIDRS`。

配置目录为 `~/.local/share/easytier-classroom/ingress/`。上线前，将两个域名的 DNS A 记录指向服务器公网 IP（Cloudflare 选「仅 DNS」，让 IP 白名单匹配真实来源）；使用 DNS-01 签发覆盖两个域名的可信证书，将证书链和私钥分别放到 `fullchain.pem`、`privkey.pem`，私钥权限设为 `600`。仅开放 `8443` 不会自动签发证书。证书就绪后运行：

```sh
systemctl --user restart easytier-classroom-https
```

### SSH 管理

如需浏览器管理页，使用发行包里的 `easytier-web-embed` 替换上述 `easytier-web`。网页和管理 API 仍只监听回环，通过 SSH 转发访问：

```sh
ssh -N -L 127.0.0.1:11212:127.0.0.1:11211 your-server
```

将 `your-server` 替换为 SSH 主机名或别名（如 `tengxun`）。保持终端运行，浏览器打开 `http://127.0.0.1:11212`，使用 EasyTier Web 账号登录。

## 本机测试

同机测试时，网关的 `--gateway-peer-url` 用 `tcp://127.0.0.1:22020`，`classroom-api.txt` 用 `http://127.0.0.1:17452`。回环地址只适用于同一台机器；网关监听端口仍应由防火墙限制在测试范围内。

已部署的 macOS 测试环境将令牌保存在 `~/Library/Application Support/org.course-assistant.easytier-ui/classroom-test/teacher-token`。新版客户端已经配置本机课堂地址。打开客户端即可按前面的步骤操作；也可从仓库根目录执行联调（`easytier-core` 和 `easytier-cli` 须在 `PATH` 中）：

```sh
python3 tests/classroom_live.py http://127.0.0.1:17452 \
  "$HOME/Library/Application Support/org.course-assistant.easytier-ui/classroom-test/teacher-token"
```

脚本自动建课、启动师生节点、检查互见、关课并验证旧号失效；不启用 TUN，也不测试 RustDesk。跨设备实测请使用 HTTPS 课堂地址和两端均可达的网关地址。
