# EasyTier UI

[![CI](https://github.com/kongdd/easytier-ui/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/kongdd/easytier-ui/actions/workflows/ci.yml)
[![Codecov](https://codecov.io/gh/kongdd/easytier-ui/branch/main/graph/badge.svg)](https://codecov.io/gh/kongdd/easytier-ui)

独立的 Windows / macOS 桌面客户端，不依赖课程助手或官方 GUI。桌面入口为 [`src/gui.rs`](src/gui.rs)，CLI 位于 [`src/cli/`](src/cli/)，共享库位于 [`src/lib/`](src/lib/)。

```sh
cargo build --locked -p easytier-ui --features gui --bin easytier-ui --target-dir target
```

将可信的 EasyTier 2.7.1 `easytier-core`、`easytier-cli` 放在 `easytier-ui` 旁边。Windows 使用官方 `.exe` 及其运行组件，需要 TUN 时以管理员身份运行。macOS 首次使用 TUN 时授权安装特权助手，之后连接或重启无需再次授权；无 TUN 的中继不安装助手。只连接可信的 TOML。

- **上课**：默认进入课堂页。教师设置课程号和密码，学生填写姓名、学号、课程号和密码。教师在线且课堂链路可用后，学生可看到在线成员；姓名、学号是成员自报信息，同课可见，不用于考勤或身份认证。点击「远程协助」发起 RustDesk 请求，被协助方需开启局域网直连并在本机确认。退出课程会断开课堂组网。
- **管理员**：原有组网管理界面。首次使用时设置至少 4 个字符的本机密码，可在设置中修改。每次启动后首次进入「管理员」时验证，同次运行内切换菜单无需再输。可在设置中选择下次启动显示「上课」或「管理员」，默认「上课」。返回「上课」会断开管理组网。仅在当前系统账户保存加盐的 PBKDF2 哈希，不加密组网 TOML，也不限制 CLI。
- **新建**：本机名称默认取系统主机名，可修改并保存到 TOML。填写网络名称、密码和一个连接节点，虚拟 IPv4 自动分配。密码写入本地 TOML，请勿分享。
- **导入**：启动时预选 `~/.config/easytier/` 下唯一的 TOML，不自动连接。可调整本机名称后连接，不复制或重写原文件。路由、ACL 等高级配置由 core 解释；管理 RPC 绑定本机回环，按独立实例名查询，不展开环境变量。不直接导入官方 GUI 的内部存储。
- **组网**：自动刷新本机与远端节点的虚拟 IPv4、路由、协议、延迟、流量、丢包、NAT 和版本。发现可用远端路由后显示「已加入组网」，不代表已验证对端业务可达。
- **远程协助**：有可用虚拟 IPv4 的对端，点路由左侧「远程」可请求控制对方，或点击「发邀请：请对方控制本机」。对方的 EasyTier UI 会弹出邀请，接受后打开 RustDesk，本机仍需在 RustDesk 确认。双方需打开新版 EasyTier UI、连接同一组网并允许虚拟网卡上的 TCP 40891；旧版可用「复制邀请文字」。双方安装 RustDesk 1.5.3 或更新版本。应用通过 `--connect <IP>` 调用 RustDesk CLI，非默认安装可用 `RUSTDESK_BIN` 指定可执行文件的绝对路径。被控端可在 EasyTier UI 的「设置」直接查看「局域网直连」状态，点击「配置直连」切换（需官方安装版；无法自动读取时可授权读取，更改需要管理员授权，不修改防火墙）。在 RustDesk 中选择「允许密码或点击访问」：控制方可在 RustDesk 输入密码，也可等被控方点击接受。保留默认 TCP 21118 端口并仅对可信组网放行。直连依赖 EasyTier 的加密与访问控制，请勿暴露端口到公网；邀请不包含密码，不会自动接受远控。
  Windows 使用系统 UAC，不依赖 PowerShell；被系统策略阻止或使用非默认安装时，请在 RustDesk 的「设置 → 安全」中手动设置。
- **打洞诊断**：中继节点有本次连接的 UDP 打洞 RPC 错误时，表格的 `Log` 列显示次数，点击查看 RPC 方法及核心提供的错误原因。仅有中继路由不表示打洞失败。「重连并重试」会短暂断开本窗口的组网，由 core 重新尝试直连。
- **断开**：仅停止本窗口启动的 core；正常退出窗口也会停止它。

### 课堂部署

教师与学生的应用须配同一可信 EasyTier 2.7.1 中继，支持安全模式及转发 `etui-class-*` 网络。将连接 URI（如 `tcp://relay.example.com:11010`）单独写入 `classroom-relay.txt`：Windows 放在 `easytier-ui.exe` 旁（可加入安装包的 `payload`），macOS 打包时设置 `CLASSROOM_RELAY_FILE=/path/to/classroom-relay.txt`。不内置公共中继。

课程号支持 1–32 位字母、数字、下划线或短横线；密码至少 8 个字符，建议每堂课使用独立的强密码。课号和密码区分大小写。课堂使用共享密码，没有独立的教师身份认证。

### 安装包（Windows x64 / macOS Apple Silicon）

安装包内置 [RustDesk 官方 1.5.4](https://github.com/rustdesk/rustdesk/releases/tag/1.5.4)，无需联网。检测到已有安装就跳过，否则先安装 RustDesk；失败或取消时停止，不覆盖已有配置。权限仍由系统和 RustDesk 管理。默认输出到仓库的 `dist/`：Windows 为 `EasyTier-UI-Setup-x64.exe`，macOS 为 `EasyTier-UI-Setup-arm64.pkg`。

- **Windows x64**：把 `easytier-ui.exe` 和官方 EasyTier x64 的 core、cli 及运行组件放进同一个 `payload` 目录。用 Inno Setup 6.5 或更新版本从仓库根目录打包：

  ```cmd
  ISCC.exe "/DPayload=C:\build\payload" "/DRustDeskMsi=C:\Downloads\rustdesk-1.5.4-x86_64.msi" scripts\package-easytier-ui-windows.iss
  ```

- **macOS Apple Silicon**：先生成已签名的 `.app`，再用官方 arm64 DMG 生成 `.pkg`。`.pkg` 对应的 `INSTALLER_SIGN_IDENTITY` 须是 Installer 证书；未提供时只生成未签名的本地安装包。

  ```sh
  scripts/package-easytier-ui-macos-installer.sh 'EasyTier UI.app' rustdesk-1.5.4-aarch64.dmg
  ```

### macOS 打包与卸载

macOS TUN 使用只读管理 RPC。先对 EasyTier `v2.7.1` 源码应用 [`easytier-v2.7.1-macos.patch`](easytier-v2.7.1-macos.patch)，再运行 `cargo build --locked --release -p easytier --bin easytier-core`。使用 [package-easytier-ui-macos.sh](scripts/package-easytier-ui-macos.sh) 打包三个二进制。脚本从 [`assets/icon.svg`](assets/icon.svg) 生成 `.app` 图标，以 `SIGN_IDENTITY` 指定长期签名证书。未提供公证安装包。

仅供本机使用时，打包可设置 `LOCAL_PROFILE=/path/to/network.toml`。管理员解锁后直接进入组网页并自动连接；断开后留在组网页，可手动重连。`--profile` 仍可覆盖。内置文件可能包含密钥和固定 IP，请勿分发该副本。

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
