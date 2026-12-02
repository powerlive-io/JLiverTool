# JLiverTool

[![GitHub release (latest by date)](https://img.shields.io/github/downloads/powerlive-io/JLiverTool/total.svg)](https://github.com/powerlive-io/JLiverTool/releases)

> [!NOTE]
> 本项目自 3.0.0 版本开始，使用 Rust 重构，并使用 GPUI 框架；旧 Electron 版本请参考 [2.4.4](https://github.com/powerlive-io/JLiverTool/releases/tag/2.4.4) 版本。

## 使用说明

打开[功能文档](https://powerlive-io.github.io/JLiverTool/user-document.html)，可以直接在浏览器里试用各个窗口。演示只操作本地示例数据，无需登录，也不会向直播间发送消息。

### 1. 主界面（弹幕界面）

主界面分为三个大的部分：顶部菜单栏、弹幕列表、底部状态栏。
顶部菜单栏从左到右分别为：

- 置顶
- 大屏模式（仪表盘）
- 礼物窗口
- 醒目留言窗口
- 主菜单（观众列表、数据统计、手机上查看、设置和退出）

底部状态栏显示当前的直播间标题，且提供了弹幕命令输入。输入普通内容后点击发送按钮即可发送弹幕。如果输入特殊命令，则会执行特殊功能。
目前支持的指令有：

- `/title <new title>` - 修改直播间标题
- `/bye` - 关闭直播
- `/debug <类型> [条数] [内容]` - 本地连续生成 `sc`、`gift`、`guard` 或 `danmu`，无需连接直播间。条数为 1–200，默认为 1。例如 `/debug gift 10 粉丝团灯牌` 生成 10 张独立卡片，每张礼物数量仍为 1。

以 `/` 开头的输入（忽略前导空白）只作为命令处理，即使拼错也不会发送到直播间。

### 2. 礼物窗口

在[礼物窗口演示](https://powerlive-io.github.io/JLiverTool/window-gifts.html)中可按金额筛选礼物、只看舰长，或试用归档和恢复。

### 3. 醒目留言界面

在[醒目留言演示](https://powerlive-io.github.io/JLiverTool/window-superchat.html)中可按用户名或正文搜索，并打开卡片菜单处理留言。

### 4. 设置界面

在[设置窗口演示](https://powerlive-io.github.io/JLiverTool/window-settings.html)中可切换主题，观察勋章、礼物和字号的变化。实际应用中，只有登录账号与直播间匹配时，才可修改标题或开关播。

## 插件

插件是放在应用数据目录 `plugins/` 下的静态网页（`meta.json` + `index.html`），由应用内置的本地服务器提供，在系统默认浏览器中打开，通过自动注入的 `jliverAPI` 接收弹幕、礼物、舰长、醒目留言等事件。开发文档见 [插件文档](https://powerlive-io.github.io/JLiverTool/plugin-document.html)，完整示例见 [`plugins/`](https://github.com/powerlive-io/JLiverTool/tree/master/plugins)。

### 让 AI Agent 写插件

仓库内置了一份 [Agent Skill](https://github.com/powerlive-io/JLiverTool/tree/master/skills/jlivertool-plugin)，一条命令即可装到本机的编码 Agent（Claude Code、Codex、Cursor 等，需要 Node.js）：

```bash
npx skills add powerlive-io/JLiverTool --skill jlivertool-plugin -g -y
```

安装后直接向 Agent 描述需求即可，例如「写一个把弹幕画成像素画的插件」。Skill 用法与更多命令见[插件文档](https://powerlive-io.github.io/JLiverTool/plugin-document.html)。

## 安装说明

在「设置 → 关于 → 更新」点击「检查更新」可手动检查新版本。发现更新后，可以选择「稍后」「下载并更新」或「查看更新内容」；查看更新内容会打开 GitHub 发布页。

「下载并更新」会下载当前系统和处理器对应的安装包，校验完成后安装并自动重启。支持 macOS 应用、Windows 安装版和便携版，以及 Linux AppImage/DEB；需要安装权限时，系统会请求授权。macOS 应用和 AppImage/便携版所在目录需可写，开发构建和 Arch 软件包请手动更新。

### Arch Linux

下载 `PKGBUILD` 和 `jlivertool_*_x86_64.tar.gz` 到同一目录，然后执行：

```bash
makepkg -si
```

## 开发说明

### 文档站

文档站使用 [Fumadocs](https://fumadocs.dev/) + Next.js，要求 Node.js 22 或更新版本。

```bash
npm ci
npm run docs:dev
```

打开 `http://localhost:3000` 预览。文档正文位于 `docs/*.md` 和 `docs/*.mdx`，需要交互组件的页面使用 MDX；通过 frontmatter 设置 `title` 和 `description`；侧栏顺序在 `docs/meta.json` 中配置，首页位于 `docs/app/(home)/page.tsx`。图片继续存放在 `docs/public/`。

首页和窗口指南共用 `docs/components/live-demo.tsx` 的主窗口。其余交互演示、示例数据和窗口样式在 `docs/components/window-demos/`，通过 `docs/mdx-components.tsx` 在 MDX 中使用。演示按 GPUI 布局用 HTML/CSS 复刻，状态仅保存在当前页面，不访问应用或直播接口。

更新笔记在 `docs/changelog.mdx` 中人工维护，不从提交记录自动生成。发布新版本时，根据对应标签和 GitHub Release 整理中文功能说明，使用北京时间的发布日期，并将已发布条目从「尚未发布」移入对应版本。发布工作流仅创建带安装包的草稿，发布前需手动填写该版本的发布说明。

```bash
npm run docs:typecheck
npm run docs:build
npm run docs:preview
```

构建产物位于 `docs/out/`，包含静态页面和本地搜索索引，无需 Node.js 服务。原有 `setup.html`、`plugin-document.html` 等页面地址继续可用。GitHub Pages 工作流会根据站点配置自动传入 `NEXT_PUBLIC_BASE_PATH`，用于仓库子路径部署；本地默认不设置该变量。

### Run

使用 `rust-toolchain.toml` 指定的 Rust 1.99.0。GPUI 的升级说明和新功能评估见 [GPUI 升级评估](crates/gpui-upgrade.md)。

发行包已内置「手机上查看」的 WASM 弹幕面板。开发时，首次使用该功能、修改面板后或打包前，先从仓库根目录构建网页资源：

```bash
rustup toolchain install nightly-2026-10-31 --profile minimal --target wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version =0.2.129 --locked
bash scripts/build-mobile-panel.sh
```

网页使用单线程 GPUI，无需 HTTPS、云服务或安装手机应用。生成文件位于 `target/mobile-panel/`，下次编译桌面程序时嵌入，不提交到 Git。

桌面构建会预先生成 WASM 的 gzip 版本。JS 和 WASM 使用按内容区分的缓存地址，同一浏览器再次扫码时可以复用；分享入口和直播数据不缓存。礼物与 SC 首次加载完整列表，之后按游标同步变化，断线过久时自动重新获取完整列表。

```bash
cargo run --locked
```

### Build

```bash
# Install cargo-packager
cargo install cargo-packager --locked

# Build release binary first
cargo build --release

# Create installers (run from project root)
cargo packager --release
```
