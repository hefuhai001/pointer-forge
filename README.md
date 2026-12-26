<div align="center">

# PointerForge · 指针工坊

**纯 Rust + egui 的跨平台鼠标指针定制桌面应用**

[![Rust](https://img.shields.io/badge/Rust-1.95%2B-orange?logo=rust)](https://www.rust-lang.org/)
[![License](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue)](#许可)
[![Platform](https://img.shields.io/badge/platform-Windows%20%7C%20Linux%20%7C%20macOS-lightgrey)](#平台支持矩阵)

从参考图到一套完整的鼠标指针主题：导入、AI 生成、可视化编辑、预览、应用、恢复，一站式完成。

</div>

![PointerForge 主题库](docs/screenshots/library-light.png)

## 界面预览

| 主题库 · 深色 | 主题库 · 浅色 |
| --- | --- |
| ![主题库深色](docs/screenshots/library-dark.png) | ![主题库浅色](docs/screenshots/library-light.png) |

| 可视化编辑器 | AI 创作 |
| --- | --- |
| ![可视化编辑器](docs/screenshots/editor-light.png) | ![AI 创作](docs/screenshots/ai-studio-final.png) |

| AI 模型配置 | AI 生成效果 |
| --- | --- |
| ![AI 模型配置](docs/screenshots/settings-ai.png) | ![AI 生成效果](docs/screenshots/ai-generated.jpg) |

## 功能概览

- **主题库**：浏览、创建、编辑、导出、删除本地主题；首次启动自动生成 6 套原创内置主题：`Aurora Glass`、`Neon Arcade`、`Sakura Breeze`、`Mecha Core`、`Pixel Paws`、`Boo!`。
- **AI 创作**：接入任意 OpenAI 兼容的 Chat Completions 模型，上传 1–3 张参考图并描述风格，AI 会生成包含 6 个角色的 SVG 鼠标主题并自动保存到主题库。
- **可视化编辑器**：覆盖 Windows 的 17 个系统光标角色，支持预览画布、热点坐标、帧延迟、变体尺寸、元数据编辑、图片替换与角色移除。
- **多格式导入**：支持 Windows `.cur` / `.ani`、Xcursor 主题目录或压缩包、PNG / JPEG / WebP / GIF / SVG 图片，以及 `.pforge` 主题包。
- **多格式导出**：可导出 `.pforge`、Windows `.cur` / `.ani`、Xcursor 文件。
- **安全应用**：应用前自动快照当前系统光标设置，写入事务日志，应用后读回校验；失败自动回滚。顶部恢复按钮可一键恢复首次应用前的系统默认光标，设置中可恢复最近一次备份。
- **平台能力透明**：界面与 CLI 都会显示当前平台的支持级别、后端名称与限制说明。
- **双语界面**：简体中文 / English 即时切换，支持浅色 / 深色主题。

## AI 创作

1. 打开「设置 → AI 模型」，填写 OpenAI 兼容的 API 地址（如 `https://api.openai.com/v1`）、API Key 和模型名称（需支持视觉输入，如 `gpt-4o-mini`、`qwen-vl-plus`、`gemini-2.0-flash`）。
2. 点击「测试连接」确认接口可用。
3. 打开「AI 创作」，上传 1–3 张参考图（可选），填写风格描述或点击风格标签。
4. 点击「生成主题」，AI 会返回 6 个角色的 SVG 光标，应用自动校验、保存并打开编辑器。

默认开启「大胆创意（角色 + 大箭头）」模式：AI 会使用干净的标准箭头轮廓，把参考图中的角色以二次元 / Q 版风格画在箭头正上方（大眼睛、腮红、粗描边），并让文本、链接、忙碌、精确选择、不可用等角色都有对应的角色化造型；关闭后可获得更简洁的风格。风格标签中还提供「二次元」「角色」「趴箭头」等快捷提示。

对 DeepSeek 等推理模型，应用会自动关闭思考模式，并在接口不支持 `response_format` / `enable_thinking` 时自动回退重试，避免思考过程耗尽输出 token。

API Key 仅保存在本机 `config/ai.json`，不会上传到除你配置的模型接口之外的任何地方。

## 快速开始

### 环境要求

- Rust 1.95 或更新版本（edition 2024）
- Windows 10/11、现代 Linux 桌面或 macOS
- 构建 UI 需要可用的图形驱动；默认使用 wgpu，失败时自动回退到 glow，也可用 `--renderer=glow` 强制指定

### 构建与运行

```bash
# 运行桌面应用
cargo run -p pf-ui

# 发布构建
cargo build --release -p pf-ui -p pf-cli

# 运行全部测试
cargo test --workspace
```

桌面应用可选参数：

```bash
pointerforge --data-dir <DIR>      # 使用自定义数据目录（便于测试，不污染正式数据）
pointerforge --renderer=glow       # 强制使用 glow 渲染器
```

## 命令行工具 `pf`

```bash
# 探测当前平台后端与支持级别
cargo run -p pf-cli -- probe

# 创建内置示例主题
cargo run -p pf-cli -- sample

# 创建全部内置主题
cargo run -p pf-cli -- builtins

# 查看主题库
cargo run -p pf-cli -- list

# 导入主题包、光标包或图片
cargo run -p pf-cli -- import <PATH>

# 应用主题（可选 --size 指定光标基准尺寸）
cargo run -p pf-cli -- apply com.pointerforge.aurora --size 48

# 查看未完成的应用事务
cargo run -p pf-cli -- pending

# 恢复最近一次应用前的系统光标设置
cargo run -p pf-cli -- restore

# 导出主题
cargo run -p pf-cli -- export com.pointerforge.aurora ./out --format all

# 删除主题
cargo run -p pf-cli -- delete com.pointerforge.aurora

# 查看数据目录
cargo run -p pf-cli -- path
```

全局选项：`--data-dir <DIR>` 覆盖数据目录，`--json` 输出机器可读 JSON。

## 打包与分发

仓库提供三平台打包脚本与 GitHub Actions 工作流：

- **Windows**
  - 安装版：`dist/PointerForge-0.1.0-windows-x64-setup.exe`（NSIS，按当前用户安装到 `%LOCALAPPDATA%\Programs\PointerForge`，创建开始菜单 / 桌面快捷方式与卸载项）
  - 免安装版：`dist/PointerForge-0.1.0-windows-x64-portable.zip`（解压后直接运行 `pointerforge.exe`）
  - 重新打包：`powershell -ExecutionPolicy Bypass -File packaging/windows/package.ps1`（需要 NSIS `makensis`）
- **Linux**
  - `dist/PointerForge-0.1.0-linux-x64.tar.gz` 与 `dist/PointerForge-0.1.0-linux-x64.deb`
  - 重新打包：`VERSION=0.1.0 ./packaging/linux/package.sh`（需要 `dpkg-deb`）
- **macOS**
  - 在 macOS 上运行 `VERSION=0.1.0 ./packaging/macos/bundle.sh` 生成 `PointerForge.app`、`.zip` 与 `.dmg`（需要 `sips`、`iconutil`、`codesign`、`ditto`、`hdiutil`）
  - 当前 Windows 开发机无法交叉编译 macOS 应用，因此 macOS 产物需在 Mac 或 GitHub Actions 的 macOS runner 上生成。
- **CI**：`.github/workflows/release.yml` 在推送 `v*` 标签或手动触发时构建三平台产物并上传；标签构建还会创建 GitHub Release。

> 说明：Windows 发布版使用 GUI 子系统，不会弹出黑色命令行窗口；调试版保留控制台以便查看日志。

## 工作区结构

| Crate | 说明 |
| --- | --- |
| `pf-core` | 领域模型：17 个光标角色、主题 / 变体 / 帧校验、`.pforge` 清单 DTO、应用数据路径 |
| `pf-format` | CUR / ANI / Xcursor / `.pforge` 编解码、导入导出、主题库存储 |
| `pf-render` | 图片解码（PNG / JPEG / WebP / GIF / SVG）、缩放、重采样与内置主题生成 |
| `pf-ai` | OpenAI 兼容 AI 客户端、参考图预处理、SVG 主题解析与校验 |
| `pf-platform` | 平台后端 trait、能力 / 快照 / 校验模型、备份、事务日志、应用与恢复服务 |
| `pf-platform-windows` | Windows 原生后端：`HKCU\Control Panel\Cursors`、`SPI_SETCURSORS`、读回校验与恢复 |
| `pf-platform-linux` | Linux 后端：Xcursor 安装与 GNOME / KDE / Xfce / Sway / Hyprland / 通用适配器 |
| `pf-platform-macos` | macOS 后端：当前为 L3 编辑 / 导出模式，系统级应用返回不可用 |
| `pf-backends` | 按目标平台选择后端 |
| `pf-cli` | 命令行工具 `pf` |
| `pf-ui` | egui 桌面应用 `pointerforge` |

## 平台支持矩阵

| 平台 | 支持级别 | 状态 | 说明 |
| --- | --- | --- | --- |
| Windows 10/11 | L1 · 系统级 | 已实现并完成真实应用 / 恢复验证 | 写入当前用户 `HKCU\Control Panel\Cursors` 的 17 个角色与方案注册表，调用 `SystemParametersInfoW(SPI_SETCURSORS)` 并广播设置变更；应用后读回校验。UAC 安全桌面、锁屏、部分全屏游戏、远程桌面及自绘光标不受影响。 |
| Linux | L1 · 系统级 | 已实现，通过 `x86_64-unknown-linux-gnu` 目标类型检查与纯函数测试；**尚未在真实 Linux 桌面运行验证** | 将 Xcursor 安装到 `~/.local/share/icons/pforge-*`，按桌面环境（GNOME / KDE / Xfce / Sway / Hyprland / 通用）写入配置并支持快照恢复。 |
| macOS | L3 · 编辑 / 导出 | 仅编辑与导出；**未实现系统级光标替换** | 可导入、编辑、导出 `.pforge` / `.cur` / `.ani` / Xcursor，但 `apply` 返回不可用，不会修改系统光标。 |

## 数据目录

| 平台 | 数据目录 |
| --- | --- |
| Windows | `%LOCALAPPDATA%\PointerForge`（配置位于 `%APPDATA%\PointerForge`） |
| Linux | `$XDG_DATA_HOME/pointerforge` 或 `~/.local/share/pointerforge`（配置位于 `$XDG_CONFIG_HOME/pointerforge`） |
| macOS | `~/Library/Application Support/PointerForge` |

目录内包含 `themes/`、`library/`、`installed/`、`backups/`、`journal/`、`logs/` 与 `config/`。

## 安全与恢复

- 应用主题前自动生成系统光标快照，保存到 `backups/`。
- 应用过程写入事务日志 `journal/pending_apply.json`；异常中断后可通过 `pf pending` 查看，并用 `pf restore` 恢复。
- 应用后读回注册表 / 配置文件并校验，校验失败会自动回滚到快照。
- 所有系统修改仅针对当前用户，不需要管理员权限。

## 测试

```bash
cargo test --workspace
cargo check -p pf-platform-linux --target x86_64-unknown-linux-gnu
```

## 参与贡献

欢迎提交 Issue 和 Pull Request。无论是新的内置主题、平台适配、AI 提示词改进还是界面细节，都欢迎一起把 PointerForge 做得更好。

## 许可

代码采用 MIT OR Apache-2.0 双许可。内置主题（`Aurora Glass`、`Neon Arcade`、`Sakura Breeze`、`Mecha Core`、`Pixel Paws`、`Boo!`）均为 PointerForge 原创内容，以 CC0 发布。
