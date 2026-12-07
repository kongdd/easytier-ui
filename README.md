# EasyTier UI

[![CI](https://github.com/kongdd/easytier-ui/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/kongdd/easytier-ui/actions/workflows/ci.yml)
[![Codecov](https://codecov.io/gh/kongdd/easytier-ui/branch/main/graph/badge.svg)](https://codecov.io/gh/kongdd/easytier-ui)

独立的 Windows / macOS 桌面客户端，不依赖课程助手或官方 GUI。桌面入口为 [`src/gui.rs`](src/gui.rs)，CLI 位于 [`src/cli/`](src/cli/)，共享库位于 [`src/lib/`](src/lib/)。

```sh
cargo build --locked -p easytier-ui --features gui --bin easytier-ui --target-dir target
```

将可信的 EasyTier 2.7.1 `easytier-core`、`easytier-cli` 放在 `easytier-ui` 旁边。Windows 使用官方 `.exe` 及其运行组件，需要 TUN 时以管理员身份运行。macOS 首次使用 TUN 时授权安装特权助手，之后连接或重启无需再次授权；无 TUN 的中继不安装助手。只连接可信的 TOML。

- **本机登录**：首次启动需设置至少 4 个字符的密码，默认每次启动验证。可在「设置」中用当前密码修改密码，或为当前设备和系统账户关闭或开启密码登录，从下次启动起生效。只在当前系统账户下保存随机加盐的 PBKDF2 哈希，不随安装包分发；新设备独立设置。此功能仅锁定桌面界面，不加密组网 TOML，也不限制 CLI。
- **新建**：本机名称默认取系统主机名，可修改并保存到 TOML。填写网络名称、密码和一个连接节点，虚拟 IPv4 自动分配。密码写入本地 TOML，请勿分享。
- **导入**：启动时预选 `~/.config/easytier/` 下唯一的 TOML，不自动连接。可调整本机名称后连接，不复制或重写原文件。路由、ACL 等高级配置由 core 解释；管理 RPC 绑定本机回环，按独立实例名查询，不展开环境变量。不直接导入官方 GUI 的内部存储。
- **组网**：自动刷新本机与远端节点的虚拟 IPv4、路由、协议、延迟、流量、丢包、NAT 和版本。发现可用远端路由后显示「已加入组网」，不代表已验证对端业务可达。
- **远程协助**：有可用虚拟 IPv4 的对端，点路由左侧「远程」可请求控制对方，或点击「发邀请：请对方控制本机」。对方的 EasyTier UI 会弹出邀请，接受后打开 RustDesk，本机仍需在 RustDesk 确认。双方需打开新版 EasyTier UI、连接同一组网并允许虚拟网卡上的 TCP 40891；旧版可用「复制邀请文字」。双方安装 RustDesk 1.5.3 或更新版本。应用通过 `--connect <IP>` 调用 RustDesk CLI，非默认安装可用 `RUSTDESK_BIN` 指定可执行文件的绝对路径。被控端可在 EasyTier UI 的「设置 → 配置直连」启用或关闭「直接 IP 访问」（需官方安装版和系统管理员授权，不修改防火墙）。在 RustDesk 中选择「允许密码或点击访问」：控制方可在 RustDesk 输入密码，也可等被控方点击接受。保留默认 TCP 21118 端口并仅对可信组网放行。直连依赖 EasyTier 的加密与访问控制，请勿暴露端口到公网；邀请不包含密码，不会自动接受远控。
- **打洞诊断**：中继节点有本次连接的 UDP 打洞 RPC 错误时，表格的 `Log` 列显示次数，点击查看 RPC 方法及核心提供的错误原因。仅有中继路由不表示打洞失败。「重连并重试」会短暂断开本窗口的组网，由 core 重新尝试直连。
- **断开**：仅停止本窗口启动的 core；正常退出窗口也会停止它。

### macOS 打包与卸载

macOS TUN 使用只读管理 RPC。先对 EasyTier `v2.7.1` 源码应用 [`easytier-v2.7.1-macos.patch`](easytier-v2.7.1-macos.patch)，再运行 `cargo build --locked --release -p easytier --bin easytier-core`。使用 [package-easytier-ui-macos.sh](scripts/package-easytier-ui-macos.sh) 打包三个二进制。脚本从 [`assets/icon.svg`](assets/icon.svg) 生成 `.app` 图标，以 `SIGN_IDENTITY` 指定长期签名证书。未提供公证安装包。

助手由 `launchd` 按需启动，仅安装账户能请求连接。助手只运行安装时复制到系统目录的核心，不接收文件路径；断开或退出时会停止核心。更新或移除助手前先退出 GUI，再执行：

```sh
sudo launchctl bootout system/org.course-assistant.easytier-ui
sudo rm -f /Library/LaunchDaemons/org.course-assistant.easytier-ui.plist
sudo rm -r /Library/PrivilegedHelperTools/org.course-assistant.easytier-ui
```

## CLI（macOS / Linux）

`cargo build --locked -p easytier-ui --bin easytier`。将 EasyTier 2.7.1 的 core/cli 放在 `easytier` 旁，或同置于一个 PATH 目录。

```sh
easytier login p2p ./network.toml
easytier login status
easytier auth list
easytier auth list --rpc 127.0.0.1:18121 --instance-id UUID
easytier login out
```

- `login` 后台运行，终端关闭后继续；不随系统启动。省略路径时只选用 `~/.config/easytier/` 下唯一的 TOML。macOS TUN 复用桌面版系统助手，需要支持 `--read-only-rpc` 的 core。
- `p2p` 用临时配置启用主动打洞，不修改原文件；直连不成仍走中继，核心按自身策略重试。`status` 显示路由、NAT 和可获取的 UDP 打洞 RPC 错误。
- `auth list` 查询存有凭证的签发节点。本次登录若不是签发节点，或使用只读 RPC，请显式指定签发节点的本机 RPC。仅列出已签发凭证及可核实的直连设备；速率按流量计数估算，缺数据时显示 `-`。

CLI、库和 `easytier-ip` 不需要 `gui`。测试：`cargo test --locked -p easytier-ui`。
