# JLiverTool (Rust + GPUI)

使用 Rust 和 GPUI 框架重写的 JLiverTool。

## 项目结构

```
crates/
├── jlivertool/              # 主应用程序 (bin)
│   └── src/main.rs          # 入口点，后台服务和 UI 启动
├── jlivertool-core/         # 核心逻辑库 (lib)
│   └── src/
│       ├── bilibili/        # Bilibili API 和 WebSocket
│       │   ├── api.rs       # REST API 客户端 (房间信息、弹幕、礼物等)
│       │   ├── wbi.rs       # WBI 签名算法
│       │   └── ws.rs        # WebSocket 弹幕连接 (二进制协议解析)
│       ├── config.rs        # 配置存储 (JSON 持久化)
│       ├── events.rs        # 事件系统 (广播/订阅)
│       ├── messages.rs      # 消息类型 (弹幕、礼物、SC、舰长等)
│       └── types.rs         # 基础类型 (Cookies、RoomId、MedalInfo等)
└── jlivertool-ui/           # GPUI UI 库 (lib)
    └── src/
        ├── app.rs           # 主应用窗口
        ├── theme.rs         # 主题和样式
        └── views/           # 视图组件
            ├── main_view.rs  # 主视图
            └── danmu_item.rs # 弹幕条目
```

## 功能

- **弹幕显示**: 实时显示直播间弹幕，包含用户信息和粉丝勋章
- **礼物通知**: 显示礼物、舰长购买等信息
- **SC 显示**: SuperChat 消息展示
- **多房间合并**: 支持同时监听多个直播间 (规划中)
- **配置持久化**: 保存用户设置和窗口位置
- **WBI 签名**: 支持 Bilibili 新版 API 签名

## 依赖

- [GPUI](https://gpui.rs/) - Zed 的 GPU 加速 UI 框架，使用 GPUI Kit 发布的 `gpui-pre` 快照
- [gpui-component](https://github.com/longbridge/gpui-kit) - GPUI 组件库
- [Tokio](https://tokio.rs/) - 异步运行时
- [Reqwest](https://docs.rs/reqwest) - HTTP 客户端
- [tokio-tungstenite](https://docs.rs/tokio-tungstenite) - WebSocket 客户端

## 构建

### 前置要求

- Rust 1.99.0（`rust-toolchain.toml` 自动选择，推荐使用 rustup 安装）
- 系统依赖 (macOS):
  - Xcode Command Line Tools

### 依赖配置

GPUI Kit 统一选择 GPUI、平台后端和组件库的匹配版本。
Metal 着色器在运行时编译，无需安装完整 Xcode 的 Metal 工具。
工作区配置如下，macOS 仍固定 `core-text` 版本以解决依赖冲突：

```toml
[workspace.dependencies]
gpui = { package = "gpui-kit", version = "=0.11.0", default-features = false, features = ["component", "x11"] }
core-text = "=21.0.0"
```

`Cargo.lock` 纳入版本管理，用 `--locked` 构建以复现依赖。
升级改动与新功能评估见 [GPUI 升级评估](gpui-upgrade.md)。

### 编译

```bash
# 开发构建
cargo build --locked

# 发布构建
cargo build --release --locked

# 运行
cargo run --release --locked
```

### 生成文件大小

- Release 模式: ~8.4MB (macOS arm64)

## 配置

配置文件位于:

- macOS: `~/Library/Application Support/com.jlivertool.JLiverTool/config_v2.json`
- Linux: `~/.config/jlivertool/config_v2.json`
- Windows: `%APPDATA%\jlivertool\JLiverTool\config_v2.json`

## 与原版 Electron 的对比

| 特性     | Electron 版本 | Rust 版本 |
| -------- | ------------- | --------- |
| 内存占用 | ~200MB        | ~30MB     |
| 启动时间 | ~2s           | <0.3s     |
| CPU 占用 | 较高          | 极低      |
| 打包大小 | ~150MB        | ~8MB      |
| 跨平台   | ✓             | ✓         |

## 开发

### 运行测试

```bash
cargo test
```

### 性能基准

以下 Criterion 基准只使用临时数据库和 GPUI 无头窗口，不连接直播间、不读取应用数据，也不需要构建手机面板。`perf` 使用优化编译。比较两个版本时，在同一台机器上依次运行，避免同时编译或运行其他基准：

```bash
cargo bench --locked --profile perf --bench live_history --bench gift_panel -- --save-baseline before
# 切换到待对比的版本，保留同一个 target 目录
cargo bench --locked --profile perf --bench live_history --bench gift_panel -- --baseline before
```

- `live_history`：在含 12 万条弹幕、2,000 名发言人的房间中，测量进房恢复所需的读取、单用户最近 50 条记录（命中与未命中），以及真实文件上逐条提交的写入开销。近 30 分钟有 2 万条弹幕。建库和填充不计时。
- `gift_panel`：在 400 × 300 的礼物窗口中保留 500 条记录，分别测量数据不变时重绘、追加一条并淘汰最早一条后重绘。包含 GPUI 的布局和绘制准备，不代表 GPU 帧率。

原始样本与估计值在 `target/criterion/`。两次运行应使用相同的采样参数；可在 `--` 后加 `--warm-up-time 1 --measurement-time 3 --sample-size 30` 进行较短的本机对比。

### 原生窗口的 CPU / GPU 占用

macOS 上可以用 Xcode Instruments 测真正的 Metal 窗口，而不是把无头基准的耗时当作 GPU 占用率。在已解锁的桌面运行，测试窗口会自动打开和关闭；请保持其可见，前后使用相同的显示器、刷新率和窗口焦点状态。

```bash
cargo build --locked --profile perf -p jlivertool-ui --example native_load
python3 scripts/profile-native.py idle chat emoji dashboard-chat dashboard-emoji > /tmp/native-load.jsonl
```

输入为本地固定数据：主窗口含 200 条弹幕；`chat` 约每秒新增 20 条，`emoji` 只有一个可见的 5 帧/秒动图；大屏另有 120 条历史 SC。只运行桌面视图，不读取用户配置，不启动网络后端、托盘或插件。每个场景预热 3 秒，再采集 3 段各 3 秒的样本；不要同时运行多个测试窗口。

- `cpu_pct_one_core`：用进程 CPU 时间除以墙钟时间，100% 为占满一个逻辑核。
- `gpu_active_ms_per_s`：目标 PID 每秒在 GPU 上实际执行的毫秒数，取 Metal `Active` 区间的并集，避免重复计算并行的顶点和片元阶段。不含 WindowServer 或其他进程，不等于整机 GPU 利用率。
- `submissions_per_s`：目标进程每秒提交的 Metal 命令缓冲数，用来判断是否在重复绘制，不代表显示器刷新率。系统 trace 是临时文件，脚本只输出测试进程的结果。

### 检查代码

```bash
cargo clippy
cargo fmt --check
```

### 日志级别

默认使用「设置 → 高级设置」中的日志等级，修改后立即生效。开发时可用非空且有效的 `RUST_LOG` 覆盖本次运行的过滤规则；此时在界面修改等级仍会保存，下次不带 `RUST_LOG` 启动时生效：

```bash
RUST_LOG=debug cargo run
```

## TODO

- [ ] 设置窗口
- [ ] 礼物窗口
- [ ] SC 窗口
- [ ] 排行榜窗口
- [ ] 用户详情窗口
- [ ] 插件系统
- [ ] TTS 支持
- [ ] 扫码登录

## License

MIT License
