# 课堂网络验收

## 网段

新建课程从 `10.200.0.0/16` 分配独立 `/24`，由 EasyTier Web 的 `virtual_cidr` 持久化；检查专用账号的所有已配置网段，避免重叠。教师使用该网段的 `.1`，学生使用 EasyTier DHCP。旧课没有 `virtual_cidr` 时保留原有 DHCP，不在线迁移。升级服务端和客户端后再创建新课。

单个课堂服务进程的创建操作由现有锁串行化；不要同时通过多个服务进程或外部管理工具创建/修改网段。该地址池仍可能与终端本地网络重叠，部署前检查。DHCP 是分布式的，教师尚未上线时学生可能短暂获得 `.1`，教师加入后应收敛至唯一地址；这必须经真实网关测试验证。固定教师地址只支持每门课一个教师节点。新课程启用 P2P 优先：教师主动直连，学生按需直连，失败时保留网关中继。客户端每 10 秒检查课程状态；关课或 30 秒未验证状态时断开本机 Core。旧服务或旧课程没有 P2P 能力标记时保留集中中继。服务端与 Caddy 的 `/status` 路由必须一起部署。课程状态仅返回是否有效，不返回凭据。此检查约束受管理客户端，不保证恶意修改的 Core 遵守关课；关闭课程可阻止旧凭据经原网关重新加入，但不能保证已经交换凭据的第三方 Core 无法自行直连。

## 自动验收

```sh
python3 -m unittest discover -s tests -p 'classroom_*.py' -v
cargo test --workspace --features gui
```

真实网关联调必须安装 EasyTier 2.7.1 的 `easytier-core`、`easytier-cli`，使用升级后的独立测试课堂服务及教师令牌。脚本会创建并关闭测试课程，请勿使用生产课堂进行压力测试。

```sh
python3 tests/classroom_live.py https://test.example.com:8443 /path/to/test-token
python3 tests/classroom_live.py https://test.example.com:8443 /path/to/test-token --protected --students 40
```

默认测试两门课程，其中 B 总是有密码，`--protected` 使两门均有密码。`--students 40` 在 A 启动 40 个学生节点。检查学生先上线、教师上线后的 DHCP 收敛、不同课程 IP 与路由隔离、退出重连、关课、旧课程号和旧凭据失效、其他课程不受影响。CLI 失败不会当作成功断网；TCP 隔离要求明确的连接失败，不能以命名空间或探测程序异常代替，并在隔离探测前后检查同课 TCP 正常。双密码测试还交叉验证两门课的密码不能互用。压力测试保持 40 个真实学生进程同时在线；限制观测 CLI 并发至 4 个及其 Tokio worker 数为 1，避免 CI 观测开销干扰组网。本机回环网关不绑定物理网卡，公网网关保持默认行为。40 节点 DHCP 收敛等检查最多等待 180 秒，仍要求全员一致、IP 唯一；超时打印每个节点的 RPC 状态、虚拟地址和缺失节点，不打印凭据。

真实 TCP 数据面测试只在一次性 Linux 测试机上以 root 执行，先把测试 EasyTier Web 网关的 `--gateway-peer-url` 设为 `tcp://172.31.250.1:22020`，其 Web API 和课堂 API 仍为本机回环地址。确认 `172.31.250.0/24` 没有被宿主机占用。脚本建立临时网桥及独立网络命名空间，退出后清理：

```sh
sudo env "PATH=$PATH" python3 tests/classroom_live.py http://127.0.0.1:17452 /path/to/test-token --tun
```

`Classroom acceptance` 工作流在 GitHub Actions 上使用固定版本 EasyTier 与独立临时数据库执行 API、真实网关、40 节点和 Linux TUN/TCP 检查。P2P 作业额外要求 40 名学生与教师的双向直连路由、真实 TCP，以及阻断直连后的中继与 TCP 连通。集中网关压力作业随后通过生产 Rust 客户端的 API、配置、租约与 Connection 启动实际教师和学生 Core，确认双方在线后由服务端关课，验证租约驱动 Core 停止及 RPC 端口关闭（无需 TUN）；不以测试脚本主动终止进程替代这一检查。原有 CI 继续验证 macOS、Windows Rust 测试与安装包。只有所有检查均通过后才进入手动验收；Linux TUN 测试不能代替 macOS/Windows 实机网卡与 RustDesk 操作测试。
