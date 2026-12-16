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

### 弹幕历史

SQLite 保存应用解析后的弹幕，不保存原始 WebSocket 包。普通弹幕和跨房弹幕走同一条写入路径；自动生成的消息仍不入库。

- `danmus.timestamp` 用于历史查询和统计，单位为 Unix 秒。优先使用消息发送时间，来源缺失或无效时使用入库时间。`created_at` 始终是本地入库时间。秒内按入库顺序恢复。
- `details_json` 保存发送时间（`metadata.sent_at_ms`，毫秒）、弹幕样式、回复、表情、跨房和合并房间信息。头像沿用 `sender_face` 列。表情和头像只记录 URL，不缓存图片文件。
- 弹幕、礼物和 SC 都使用 `medal_json` 保存完整的粉丝牌。旧库在首次打开时增加可空列，不重写已有记录。缺失或无法读取扩展时，按原有列恢复；旧弹幕有牌名和正等级时按点亮展示，无法还原当时的真实点亮状态。

### 礼物和上舰消息的重放

重连后，只有来源标识和事件明细都一致，才把新收到的消息当作重放。来源标识的含义来自[社区整理的协议](https://github.com/sjh8130/bili_danmaku/blob/6babc0b68f14868a2191702018943eb20e152d4e/tool_for_bili-live-dm/SEND_GIFT_V2.proto)和[开源去重实践](https://github.com/sjh8130/bili_danmaku/blob/6babc0b68f14868a2191702018943eb20e152d4e/tool_for_bili-live-dm/dedup.py)，不是平台对唯一性的承诺。

- `SEND_GIFT` 读取十进制字符串 `data.tid`；`SEND_GIFT_V2` 读取每个 `gift_list` 项的 `tid`（字段 10 内的字段 9）。两种格式共同核对房间、用户、礼物 ID、价格、币种、数量和发送时间，以及折扣价、总额、动作等可选字段。同一包里多项共用一个 `tid` 时，这些项全部保留。
- `USER_TOAST_MSG` 读取字符串 `payflow_id`，同时核对房间、用户、舰队等级、金额、数量、单位、`op_type` 和来源时间（`start_time` 或 `timestamp`，另比较 `end_time`）。一次付款可能伴随[赠送天数等其他通知](https://chat.laplace.live/event-types/interfaces/Toast.html#stableKey)，不能只按付款编号合并。历史记录仍按收到通知的时间展示。
  本地仅接受以 ASCII 字母或数字开头、仅含这些字符及 `-`、`_` 且至少有一个非零数字的付款编号；这是一项保守限制，并非协议规定。

来源标识缺失、全零、格式不可信或关键明细不全时，每条消息仍分配随机 UUID，不根据连击编号、内容相似度或到达时间猜测。这样可能保留重复记录；反之，如果平台复用标识且所有明细也完全相同，客户端无法区分两次事件。

可识别的消息只把上述字段的 SHA-256 摘要用作本地 ID，不向界面、插件或日志传递原始流水号。SQLite 主键冲突时保留原记录和归档状态，不重复通知或播报。旧 UUID 记录不回填、不合并；删除记录后不再拦截对应重放。数据库写入失败时与 SC 一样，仍发送实时通知。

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

### 离线直播消息全链路压测

在仓库根目录运行。需事先缓存锁文件中的依赖并安装桌面构建工具；测试使用临时配置、全新 SQLite 文件和模拟房间，不读取应用数据、不登录、不联网。普通 `cargo test` 跳过此测试，没有耗时门槛。

```bash
export CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0
# 冒烟；去掉这三个 JLIVE_* 参数即使用默认值（5000 条，每批 100 条，间隔 100 ms）
JLIVE_COUNT=1200 JLIVE_BURST=120 JLIVE_INTERVAL_MS=50 \
  cargo test --locked --offline -p jlivertool --bin jlivertool live_stress::offline_pipeline -- --exact --ignored --nocapture
```

每 100 条包含 90 条弹幕、9 笔不同交易的礼物、1 条不同 ID 的 SC，循环使用 251 个模拟观众。总数和每批条数必须为正；间隔是相邻批次开始之间的最短毫秒数，设为 `0` 可连续施压。单个生产线程先准备一批模拟服务器包，再依次执行真实的 `BiliWsMessage::parse`、`handle_message`、逐条写库、`RoomSession` 和 `EventSender` 发送。生产跟不上时不补发积压批次。另一个线程按墙钟推进 GPUI 测试时钟，运行 `MainView` 的 200 ms 轮询和真实事件处理。测试核对分类入库数、入队数、出队数和可见列表追加数。

- `throughput`：总条数除以首批开始解析到最后一条追加进 `DanmuFeed.visible` 的时间，含批间等待、后续模拟包准备和轮询。`burst_to_visible` 从**每批开始解析**计时，包含同批排队；每次追加都打点，即使该条随后被淘汰。不是屏幕呈现延迟。
- `ui_queue_peak` / `ui_queue_final`：按发送前和 `try_recv` 成功后的时间戳还原 UI 通道的峰值和最终深度（边界包含正在交接的事件）。`ui_queue_wait` 为这两点间的时间。`sqlite_total` / `sqlite_write` 为同步插入调用的累计 / 单次耗时，含锁与提交。延迟报告均值和最近秩 p95、p99。
- 不含真实网络、压缩解码、重连、插件广播、语音播放、原生窗口布局绘制或 GPU；不是发布版性能。比较版本时固定机器、文件系统、构建参数和负载，多次运行并保留输出。

测峰值内存时，直接运行上面 Cargo 输出的 `Running unittests ... (路径)` 中的**测试可执行文件**，避免把编译器或 Cargo 计入。用实际路径替换下列示例；macOS 的 `maximum resident set size` 单位为字节，Linux 用 `/usr/bin/time -v`（KiB）。包含测试进程初始化、每批模拟包、随总条数线性增长的时间戳与统计开销，不是单独的队列内存。

```bash
JLIVE_COUNT=1200 JLIVE_BURST=120 JLIVE_INTERVAL_MS=50 \
  /usr/bin/time -l target/debug/deps/jlivertool-实际哈希 --exact live_stress::offline_pipeline --ignored --nocapture
```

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
