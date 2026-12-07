# EasyTier UI

独立的 Windows / macOS 桌面客户端，不依赖课程助手或官方 GUI。桌面入口为 [`src/gui.rs`](src/gui.rs)，配置与进程管理分别位于 [`profile`](src/profile.rs) 和 [`connection`](src/connection.rs) 模块。

```sh
cargo build --locked -p easytier-ui --features gui --bin easytier-ui --target-dir target
```

将可信的 EasyTier 2.7.1 `easytier-core`、`easytier-cli`（Windows 使用 `.exe` 及官方包要求的运行组件）放在生成的 `easytier-ui` 旁边，再启动 GUI。macOS 需要虚拟网卡时，点击「连接」后在系统弹窗授权；仅本次 EasyTier 核心以管理员权限运行，不安装系统服务。只连接可信的 TOML。Windows 需要 TUN 时请以管理员身份运行。未提供公证安装包。

- **新建**：本机名称默认取系统主机名，可修改并保存到 TOML。填写网络名称、密码和一个连接节点，虚拟 IPv4 自动分配。密码写入本地 TOML，请勿分享。
- **导入**：启动时预选 `~/.config/easytier/` 下唯一的 TOML，不自动连接。可调整本机名称后连接，不复制或重写原文件。路由、ACL 等高级配置由 core 解释；管理 RPC 绑定本机回环，按独立实例名查询，不展开环境变量。不直接导入官方 GUI 的内部存储。
- **组网**：自动刷新本机与远端节点的虚拟 IPv4、路由、协议、延迟、流量、丢包、NAT 和版本。发现可用远端路由后显示「已加入组网」，不代表已验证对端业务可达。
- **断开**：仅停止本窗口启动的 core；正常退出窗口也会停止它。

macOS 本地打包：使用 [package-easytier-ui-macos.sh](../../scripts/package-easytier-ui-macos.sh)，传入三个已构建的二进制和目标 `.app` 路径，并通过 `SIGN_IDENTITY` 指定已选证书的指纹。此脚本不注册系统助手。

库和 `easytier-ip` 不需要启用 `gui`。测试：`cargo test --locked -p easytier-ui`。
