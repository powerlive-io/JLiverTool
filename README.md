# JLiverTool

[![累计下载量](https://img.shields.io/github/downloads/powerlive-io/JLiverTool/total.svg)](https://github.com/powerlive-io/JLiverTool/releases)

JLiverTool 是一款适用于 Windows、macOS 和 Linux 的 B 站直播弹幕工具。你可以用小窗看弹幕，也可以在副屏上同时查看弹幕、礼物、醒目留言、数据统计和观众列表。

**[下载最新版](https://github.com/powerlive-io/JLiverTool/releases/latest)** · [安装指南](https://powerlive-io.github.io/JLiverTool/setup.html) · [功能文档与在线演示](https://powerlive-io.github.io/JLiverTool/user-document.html) · [插件列表](https://powerlive-io.github.io/JLiverTool/plugin-list.html)

## 实机截图

以下截图来自 macOS 桌面版，直播间、观众和消息均为模拟数据。

![JLiverTool 大屏模式：左侧是弹幕，中间是礼物记录和醒目留言，右侧是数据统计和观众列表](docs/public/showcase/dashboard.webp)

点击主窗口顶部的四格按钮即可切换[大屏模式](https://powerlive-io.github.io/JLiverTool/window-dashboard.html)。拖动分隔线调整面板大小，拖动标签改变排列顺序。切回小窗后，也可以单独打开礼物记录和醒目留言。

| [弹幕主窗口](https://powerlive-io.github.io/JLiverTool/window-main.html) | [礼物记录](https://powerlive-io.github.io/JLiverTool/window-gifts.html) | [醒目留言](https://powerlive-io.github.io/JLiverTool/window-superchat.html) |
| :---: | :---: | :---: |
| ![弹幕流中的粉丝牌、舰长、礼物和醒目留言](docs/public/showcase/main.webp) | ![礼物和舰长记录，显示数量、时间和整笔金额](docs/public/showcase/gifts.webp) | ![醒目留言搜索框和不同金额的留言卡片](docs/public/showcase/superchat.webp) |
| 点击用户名查看发言记录 | 按金额筛选，或只看舰长 | 按用户名或正文搜索，归档已读留言 |

点击上表中的窗口名称即可在浏览器中试用。网页演示仅使用本地示例数据，无需登录，也不会向直播间发送消息。

## 快速上手

1. 安装并打开 JLiverTool，点击右上角的三横线菜单，进入「[设置](https://powerlive-io.github.io/JLiverTool/window-settings.html) → 基础设置」。
2. 扫码登录 B 站，填写直播间号，点击「确认」连接。只有登录账号是房主时，才能修改标题或开关播。
3. 在主窗口底部输入弹幕，按回车或点击「发送」。如果看不到输入框，请在「窗口设置」中关闭「精简模式」。

顶部图钉可切换窗口置顶（Windows、macOS），礼物盒和对话框分别打开礼物记录和醒目留言。右上角菜单还可打开观众列表、数据统计，或选择「[手机上查看](https://powerlive-io.github.io/JLiverTool/window-mobile.html)」，在同一可信局域网内扫码只读查看消息。

### 弹幕命令

在主窗口输入 `/` 查看命令提示。忽略开头的空白后，以 `/` 开头的内容只按命令处理，拼错也不会发到直播间。

| 命令 | 用途 | 示例 |
| --- | --- | --- |
| `/debug <类型> [条数] [内容]` | 在本地预览 `danmu`、`gift`、`guard` 或 `sc`，无需登录或连接直播间 | `/debug gift 10 粉丝团灯牌` |
| `/title <新标题>` | 修改自己的直播间标题 | `/title 今晚一起听歌` |
| `/bye` | 结束当前直播，不是退出应用 | `/bye` |

`/debug` 默认生成 1 条，单次可生成 1–200 条。上例会在弹幕流中显示 10 张独立的礼物卡片，每张 1 件。

## 插件

插件是放在应用数据目录 `plugins/` 下的静态网页（`meta.json` + `index.html`），由应用内置的本地服务器提供，在系统默认浏览器中打开，通过自动注入的 `jliverAPI` 接收弹幕、礼物、舰长、醒目留言等事件。开发文档见 [插件文档](https://powerlive-io.github.io/JLiverTool/plugin-document.html)，完整示例见 [`plugins/`](https://github.com/powerlive-io/JLiverTool/tree/master/plugins)。

### 让 AI Agent 写插件

仓库内置了一份 [Agent Skill](https://github.com/powerlive-io/JLiverTool/tree/master/skills/jlivertool-plugin)，一条命令即可装到本机的编码 Agent（Claude Code、Codex、Cursor 等，需要 Node.js）：

```bash
npx skills add powerlive-io/JLiverTool --skill jlivertool-plugin -g -y
```

安装后直接向 Agent 描述需求即可，例如「写一个把弹幕画成像素画的插件」。Skill 用法与更多命令见[插件文档](https://powerlive-io.github.io/JLiverTool/plugin-document.html)。

## 安装与更新

从 [GitHub Releases](https://github.com/powerlive-io/JLiverTool/releases) 下载对应系统和处理器的安装包。JLiverTool 自 3.0.0 起使用 Rust 和 GPUI 重写，旧版 Electron 应用见 [2.4.4](https://github.com/powerlive-io/JLiverTool/releases/tag/2.4.4)。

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
