# PointerForge（指针工坊）产品开发文档

| 项目 | 内容 |
| --- | --- |
| 文档版本 | v0.1（Draft，待评审） |
| 日期 | 2026-12-26 |
| 产品代号 | PointerForge / 指针工坊 |
| 目标平台 | Windows 10/11、macOS 14+（重点 26/27）、主流 Linux（X11 与 Wayland） |
| 技术基线 | Rust（edition 2024）+ egui / eframe 0.38.x |
| 文档范围 | 产品定义、范围与优先级、交互、主题格式、技术架构、平台后端、测试验收、排期与风险 |

---

## 0. 一页结论

**PointerForge 是一个用纯 Rust + egui 编写的跨平台鼠标指针主题工作台。** 它把 Windows 的 `.cur/.ani`、Linux 的 Xcursor 主题、PNG/GIF/SVG 素材统一导入为 `.pforge` 主题，在应用内完成角色映射、热点与动画编辑、实时预览，再通过各平台后端应用到系统，并支持一键恢复。

### 0.1 关键产品决策

1. **统一模型，分级支持。** 用一套 17 个规范角色（canonical roles）的主题模型覆盖三端；不同平台按“原生系统级 / 主题级 / 仅制作导出”分级展示能力，不把“安装主题”包装成“接管系统指针”。
2. **Windows 走原生系统方案。** 写入 `HKCU\Control Panel\Cursors` 的 17 个角色与方案，调用 `SystemParametersInfoW(SPI_SETCURSORS)` 生效；无需管理员权限，支持 `.cur` 与 `.ani`，重启后保持。
3. **macOS 走双后端。** 首选与 Mousecape 同类的 CoreGraphics Services（CGS）光标注册 + 用户级登录项 helper；按 macOS 大版本维护光标 key 映射，应用后必须读回校验。探测失败时降级为实验性 Overlay 或仅导出，**不宣称成功**。仅直接分发，不上 Mac App Store。
4. **Linux 区分 X11 与 Wayland。** X11 下安装 Xcursor 主题并调用桌面环境设置，达到原生系统级；Wayland 下合成器拥有指针控制权，只做“主题安装 + 合成器设置适配”，不承诺全局接管或 Overlay。
5. **可逆性优先。** 每次应用前生成系统快照；应用过程使用事务日志；支持一键恢复、卸载恢复、崩溃后恢复提示。任何平台都不修改系统文件、不要求关闭 SIP、不安装内核驱动。
6. **纯 Rust 边界清晰。** 应用层 100% Rust，不引入 Electron/Tauri/WebView、C/C++ 业务代码或脚本运行时；操作系统 API 通过 Rust FFI 绑定（`windows`、`objc2`、`x11rb` 等），`unsafe` 隔离在平台 crate 与 helper 中。

### 0.2 发布门槛

- Windows 10/11 与 Linux X11 达到 L1（原生系统级）并通过验收。
- macOS 在声明支持的版本上通过 L1 验收；未通过探测的版本自动降级并明确告知用户。
- Linux Wayland 在 GNOME/KDE 上达到 L2（主题级），并在 UI 中明确“部分应用需重启或重新登录”。
- 恢复成功率 100%；不允许出现“应用成功但实际未生效”的静默失败。

---

## 1. 产品背景与定位

### 1.1 要解决的问题

鼠标指针是桌面中使用频率最高的视觉元素之一，但“换一套自己喜欢的指针”在三个平台上都很别扭：

- **Windows**：系统支持 17 个光标角色，但用户需要逐个准备 `.cur/.ani` 文件、在“鼠标属性”里逐项替换，或手工改注册表；网上主题包质量参差不齐，缺少预览、校验与回滚。
- **macOS**：没有公开的“系统光标主题”API，也没有 Windows 那样的方案选择界面；现有工具多依赖非公开的 CoreGraphics 接口，系统升级后容易失效，且普通用户不知道哪些版本可用。
- **Linux**：Xcursor 主题格式与桌面环境设置分散在 GNOME、KDE、Xfce、Sway、Hyprland 等处；X11 与 Wayland 行为不同，Flatpak/Snap 应用还可能看不到用户主题。
- **跨平台工具缺失**：现有方案基本是单平台的，缺少统一主题格式、跨平台预览、角色映射、安全回滚和“当前环境到底支持什么”的清晰说明。

### 1.2 产品定位

**一句话定位：** 本地优先、可逆、跨平台的鼠标指针主题工作台——导入、创作、预览、应用、恢复，一站式完成。

**差异化价值：**

- 一套 `.pforge` 主题，三端复用；自动把规范角色映射到 Windows 注册表值、Xcursor 别名与 macOS 光标 key。
- 应用内实时预览动画、热点、不同背景与尺寸，不需要反复“应用后到桌面上试”。
- 每次应用都有快照、校验与一键恢复；平台不支持时明确降级，不制造“假成功”。
- 纯 Rust + egui，安装包小、启动快、无常驻浏览器内核、默认不联网。

### 1.3 设计原则

1. **可逆性优先**：任何修改系统状态的操作都必须先快照、可回滚；恢复入口始终可见。
2. **能力透明**：UI 明确标注当前是“系统级替换”“主题级安装”还是“仅导出”，以及哪些应用/界面不受影响。
3. **本地优先**：主题、备份、日志都在本机；默认不联网、不上传主题内容；遥测与更新检查默认关闭。
4. **原生而非侵入**：优先使用系统/桌面环境的标准机制；不修改系统文件、不注入进程、不安装驱动、不要求关闭 SIP。
5. **纯 Rust 轻量**：应用运行时全部为 Rust；平台调用通过 Rust FFI；避免把 WebView 和大型运行时塞进桌面工具。

### 1.4 非目标（v1 明确不做）

- 不接管 UAC 安全桌面、Windows 登录/锁屏界面、macOS 登录窗口/安全输入、Linux 显示管理器登录界面。
- 不修改游戏、远程桌面、浏览器/Office 等自行绘制指针的应用。
- 不做鼠标点击自动化、宏、输入注入或任何外挂能力。
- 不承诺 Wayland 下的全局指针替换、Overlay 或跨应用强制注入。
- 不发布 Mac App Store 版本（沙盒无法实现系统级光标替换）。
- 不内置、不提取、不分发任何 Apple/Microsoft/第三方版权光标素材；示例主题必须为原创或明确可再分发许可。
- v1 不做在线主题商店、云同步、账号体系与付费订阅。

---

## 2. 用户与场景

### 2.1 目标用户

| 用户类型 | 核心诉求 | 典型场景 |
| --- | --- | --- |
| 个性化桌面用户 | 快速换上一套好看的指针，并能随时恢复 | 从网上下载 `.cur/.ani` 包或 Xcursor 主题，导入后一键应用 |
| 设计师 / 创作者 | 把 PNG/GIF/SVG 做成完整指针主题，精确控制热点与帧率 | 为作品集、直播、桌面搭配制作原创指针 |
| 开发者 / 极客 | 跨平台统一体验，能看清底层改了什么、出问题能回滚 | 在 Windows 工作机、macOS 笔记本、Linux 开发机之间同步主题 |
| 主题作者 | 一次制作，导出多平台格式；控制角色映射与多尺寸 | 用 `.pforge` 发布主题，导出 `.cur/.ani` 与 Xcursor 包 |

### 2.2 核心用户故事

- 作为 Windows 用户，我想导入一个包含 17 个 `.cur/.ani` 文件的压缩包，自动识别角色并一键应用，而不是手动改 17 次鼠标属性。
- 作为设计师，我想把一组 PNG/GIF/SVG 分配给“正常选择 / 文本选择 / 忙 / 链接选择”等角色，拖动热点、调整帧间隔，并在浅色、深色、棋盘格背景上预览。
- 作为 macOS 用户，我想在系统范围内使用自定义指针，同时清楚知道当前 macOS 版本是否支持、需要安装什么 helper、如何彻底恢复。
- 作为 Linux 用户，我想安装 Xcursor 主题后自动适配 GNOME 或 KDE；如果我在 Wayland 会话里，请直接告诉我哪些应用需要重启，而不是让我以为已经全局生效。
- 作为谨慎的用户，我想在应用前看到“会修改哪些项”，应用后能一键恢复；即使应用过程中崩溃，下次启动也能提示我回滚。

### 2.3 现有方案与差异化

| 现有方案 | 优点 | 主要痛点 |
| --- | --- | --- |
| Windows 鼠标属性 + 手工替换 | 系统原生、稳定 | 17 个角色逐个设置；无预览、无校验、无备份；主题包质量不一 |
| macOS Mousecape 等工具 | 能实现系统级替换，社区验证充分 | 单平台；依赖私有 API，系统升级易失效；普通用户难以判断兼容性 |
| Linux Xcursor 主题 + 桌面设置 | 标准格式、生态成熟 | 安装路径与设置方式分散；X11/Wayland 行为不同；应用需重启 |
| 浏览器“自定义指针”扩展 | 使用简单 | 只在网页内生效，不是系统级 |
| **PointerForge** | 统一 `.pforge`、跨平台预览/转换、安全回滚、能力透明、纯 Rust 轻量 | macOS 仍受私有 API 与系统版本影响；Wayland 只能做到主题级 |

---

## 3. 平台能力与支持级别

### 3.1 支持级别定义

| 级别 | 名称 | 含义 | 用户预期 |
| --- | --- | --- | --- |
| **L1** | 原生系统级 | 修改系统光标方案/注册，系统与大多数应用使用新指针；重启后保持 | “换好了，重启还在” |
| **L2** | 主题级 | 安装标准主题并调用桌面/合成器设置；由桌面环境与工具包决定生效范围 | “主题装好了，部分应用可能要重启/重新登录” |
| **L3** | 仅制作/导出 | 只编辑、预览、导出主题，不修改系统 | “可以制作和分享，但当前环境不会变” |
| **实验性** | 兼容兜底 | 依赖额外权限或非标准机制，默认关闭，需用户主动开启 | “可能有效，但有限制和风险” |

### 3.2 能力矩阵

| 平台 / 会话 | 支持级别 | 应用方式 | 生效范围 | 持久化 | 主要限制 |
| --- | --- | --- | --- | --- | --- |
| Windows 10 22H2 / 11 | **L1** | 注册表 17 角色 + `SPI_SETCURSORS` | 系统光标方案；大多数应用与系统 UI | 是，写入用户配置 | UAC 安全桌面、登录/锁屏、部分游戏/远程桌面、自绘指针应用不受控 |
| macOS 14–27（CGS 后端） | **L1**（按版本探测） | 私有 CGS 光标注册 + 用户级 helper | 系统光标；大多数应用 | 是，helper 登录后重应用 | 私有 API 随系统版本变化；安全输入、登录窗口不支持；仅直接分发 |
| macOS Overlay 兜底 | 实验性 | 辅助功能权限 + 透明覆盖层 + 隐藏系统指针 | 普通应用窗口上方 | 仅进程存活期间 | 延迟、权限、安全界面失效、多显示器/全屏边界；默认关闭 |
| Linux X11（GNOME/KDE/Xfce 等） | **L1** | 安装 Xcursor 主题 + 桌面设置 | 新启动应用；部分工具包可即时刷新 | 是 | 已运行应用可能需重启；Flatpak/Snap 可能看不到用户主题 |
| Linux Wayland（GNOME/KDE） | **L2** | 安装 Xcursor 主题 + `gsettings` / `plasma-apply-cursortheme` | 合成器与支持 Xcursor 的工具包 | 是 | 无全局接管；部分应用需重启/重新登录；GNOME 用户主题路径受 `XCURSOR_PATH` 影响 |
| Linux Wayland（Sway/Hyprland 等） | **L2** | 安装 Xcursor 主题 + 合成器命令/配置 | 合成器与支持 Xcursor 的应用 | 是 | 无统一标准；各合成器命令不同；部分应用不读取设置 |
| 沙盒/受限环境（如 Flatpak 版应用自身） | **L3** | 仅编辑与导出 | 不修改宿主系统 | — | 沙盒无法写宿主主题目录或调用宿主设置 |

### 3.3 边界说明（必须写进 UI 与帮助文档）

- **“系统级”不等于“所有界面”**：Windows 的 UAC 安全桌面、登录/锁屏界面，macOS 的登录窗口、安全输入模式，Linux 的显示管理器登录界面，均不在支持范围。
- **自绘指针不受控**：游戏、远程桌面、部分浏览器/Electron/Office/设计软件会自行绘制指针，系统方案不会覆盖它们。
- **Wayland 没有“全局替换”协议**：合成器决定指针主题与大小；本产品只能安装主题并请求桌面环境切换，不能覆盖合成器或注入其他应用。
- **macOS 私有 API 不是稳定契约**：macOS 26 已出现光标 key 变化，macOS 27 上旧 key 注册可能“返回成功但被忽略”。因此必须做版本化映射、读回校验与降级，不能只相信 API 返回值。
- **不修改系统文件**：macOS 不替换系统框架资源、不要求关闭 SIP；Linux 只写用户目录；Windows 只写 `HKCU` 与用户数据目录。

---

## 4. 产品范围与版本规划

### 4.1 功能清单与优先级

| ID | 模块 | 功能 | 优先级 | 说明 / 验收要点 |
| --- | --- | --- | --- | --- |
| F-01 | 主题库 | 本地主题列表、搜索、启用状态、删除 | P0 | 展示预览、来源、支持级别；删除前检查是否为当前应用主题 |
| F-02 | 导入 | 导入 `.pforge` 主题包 | P0 | 校验 schema、checksum、路径安全；非法包不写入主题库 |
| F-03 | 导入 | 导入 Windows `.cur/.ani` 文件或文件夹/压缩包 | P0 | 解析静态/动画光标；按文件名与内容自动映射 17 角色，可手动改 |
| F-04 | 导入 | 导入 Xcursor 主题目录/压缩包 | P0 | 解析 `cursors/`、`index.theme`；识别常见别名；保留多尺寸与动画 |
| F-05 | 导入 | 导入 PNG / GIF / SVG 单图 | P0 | 生成多尺寸帧；GIF 拆帧；SVG 光栅化；限制尺寸与帧数 |
| F-06 | 编辑 | 角色映射与基础编辑 | P0 | 17 规范角色；替换素材、调整热点、尺寸、帧间隔、删除角色 |
| F-07 | 预览 | 静态/动画预览、背景切换、缩放、热点显示 | P0 | 浅色/深色/棋盘格；1x/2x/4x；播放/暂停；热点十字线 |
| F-08 | 应用 | 平台能力探测与一键应用 | P0 | 应用前展示后端、影响角色、重启提示；应用后读回校验 |
| F-09 | 安全 | 快照、事务日志、一键恢复、崩溃恢复 | P0 | 恢复成功率 100%；部分失败自动回滚；启动时检测未完成事务 |
| F-10 | 导出 | 导出 `.pforge` 主题包 | P0 | 可复现、带 manifest 与校验和；不含临时文件 |
| F-11 | 桌面集成 | 托盘、关闭到托盘、开机自启、单实例 | P0 | 托盘可切换/恢复/退出；Linux 无托盘时降级为普通窗口 |
| F-12 | 国际化 | 简体中文 / English | P0 | 所有用户可见文案可翻译；平台限制文案经产品审核 |
| F-13 | 导出 | 导出 `.cur/.ani`、Xcursor 主题 | P1 | 供分享或在其他机器手动安装；带 README 与安装说明 |
| F-14 | macOS | Overlay 兜底后端 | P1 | 实验性；仅 CGS 探测失败时由用户主动开启；明确权限与限制 |
| F-15 | Linux | Sway / Hyprland 等合成器适配 | P1 | 调用合成器命令或给出可复制配置；不承诺所有应用即时生效 |
| F-16 | 工具 | 左手镜像、多尺寸自动生成、诊断包、CLI | P1 | CLI 支持 `probe/apply/restore/export`，便于自动化测试与排障 |
| F-17 | 在线 | 主题链接导入、更新检查 | P2 | 默认关闭；签名校验；不自动执行任何内容 |
| F-18 | 扩展 | 光标拖尾/特效、主题市场、云同步 | P2 | 仅 Overlay 模式可做特效；市场涉及审核、版权与支付，另行立项 |

### 4.2 MVP（v1.0）范围

v1.0 只交付 **P0**，目标是“导入 → 映射 → 预览 → 应用 → 恢复”闭环可靠可用：

- 主题库、`.pforge` / `.cur/.ani` / Xcursor / PNG/GIF/SVG 导入。
- 17 规范角色映射与基础编辑（素材、热点、尺寸、帧间隔）。
- 实时预览与热点编辑。
- Windows L1、macOS CGS L1（按版本探测）、Linux X11 L1、Linux Wayland GNOME/KDE L2。
- 快照、事务日志、一键恢复、崩溃恢复提示。
- 导出 `.pforge`、托盘、自启动、中英文。
- 内置 1–2 套原创示例主题（CC0），让用户首次启动即可完成一次“预览 → 应用 → 恢复”的完整体验；不附带任何系统或第三方版权光标。

### 4.3 版本路线图

| 阶段 | 周期 | 目标 | 退出标准 |
| --- | --- | --- | --- |
| **M0 技术预研** | 2 周 | 验证三端最小闭环；冻结 `.pforge` v1 schema；确定 macOS 后端策略 | 每端能用生成的 3 角色测试主题完成“应用 → 读回 → 恢复”；macOS 在目标版本上完成 CGS 探测与读回验证 |
| **M1 内核 + Windows** | 3 周 | 工作区、领域模型、CUR/ANI/Xcursor/`.pforge` 编解码、渲染管线、Windows 后端、快照/事务、CLI 诊断 | Windows 17 角色应用/恢复/重启保持通过；编解码 round-trip 测试通过 |
| **M2 Linux + macOS** | 3 周 | X11 与 Wayland 适配器；macOS CGS 后端、helper、版本化 key 表、读回校验 | Ubuntu GNOME（X11/Wayland）与 KDE Wayland 通过；macOS 声明版本通过；不支持版本正确降级 |
| **M3 产品化** | 3 周 | egui UI、导入向导、编辑器、托盘/自启动、i18n、打包/签名/公证 | 安装包可安装/卸载；首次应用 ≤ 3 分钟；无 P0 级缺陷 |
| **M4 硬化与发布** | 2 周 | 兼容性矩阵回归、性能/安全审计、Beta、文档、v1.0 | 验收清单全绿；恢复成功率 100%；发布说明与已知限制齐全 |
| **v1.1** | +4–6 周 | P1：原生格式导出、macOS Overlay 兜底、Sway/Hyprland 适配、左手镜像、诊断包/CLI 完善 | 按 P1 验收；Overlay 明确标注实验性 |

> 排期假设：2 名 Rust 工程师 + 0.5 名设计/QA；macOS 私有 API 兼容性工作按系统版本单独评估，不把“未来 macOS 版本一定可用”计入承诺。

---

## 5. 核心用户流程

### 5.1 首次启动：先告诉用户“你能做什么”

1. 检测平台、系统版本、会话类型（Windows / macOS / X11 / Wayland）、桌面环境、后端能力。
2. 展示“环境能力卡”：
   - 例（Windows）：“系统级替换可用 · 将修改当前用户的 17 个光标角色 · 无需管理员权限。”
   - 例（macOS）：“系统级替换可用（macOS 26.5，CGS 探测通过）· 需要安装登录项 helper 以在重启后保持。”
   - 例（macOS 不支持）：“当前系统未通过光标注册探测 · 可制作/导出主题，但不会修改系统指针。”
   - 例（Wayland）：“主题级支持 · 将安装 Xcursor 主题并请求 GNOME 切换 · 部分应用需重启或重新登录。”
3. 不强制应用任何主题；提供“导入主题”“用示例主题体验”“先看看设置”三个入口。
4. macOS 需要 helper 时，解释用途（登录后重应用、显示设置变化后恢复），由用户主动点击安装；Overlay 需要辅助功能权限时，单独说明“只读取鼠标位置与按键状态，不读取键盘、不上传数据”。

### 5.2 导入并应用主题

```mermaid
flowchart LR
  A[选择文件/拖拽] --> B[解析与安全校验]
  B -->|失败| E[可操作的错误说明]
  B --> C[角色映射预览]
  C --> D[保存到主题库]
  D --> F[应用确认页]
  F --> G[生成系统快照]
  G --> H[暂存/安装平台资源]
  H --> I[平台后端应用]
  I --> J[读回校验]
  J -->|通过| K[结果页: 已生效/需重启项]
  J -->|失败| L[自动回滚 + 诊断信息]
  K --> M[一键恢复入口]
```

**应用确认页必须展示：**

- 当前后端与支持级别（L1/L2/实验性）。
- 将修改的角色数量与名称；未提供的角色保持系统默认。
- 是否需要重启应用/重新登录；macOS 是否需要 helper；Wayland 的已知限制。
- “应用前会自动备份当前光标设置，可随时恢复。”

**结果页必须区分：**

- 已生效（读回校验通过）。
- 已写入但需重启/重新登录后生效（Linux 常见）。
- 部分生效（如 macOS 某些 key 注册失败）→ 默认回滚，或让用户明确选择“保留已生效部分”；不允许默认静默保留半套状态。
- 失败并已回滚。

### 5.3 创建 / 编辑主题

1. 新建主题：选择“空白主题”或“从示例主题复制”；填写名称、作者、许可。
2. 在 17 个规范角色中选择要自定义的角色；未设置的角色显示“继承系统默认”。
3. 为角色导入素材：PNG / GIF / SVG，或从已导入的 `.cur/.ani` 中提取。
4. 调整热点（画布拖动或数值输入）、尺寸变体、动画帧顺序与帧间隔。
5. 在预览区切换背景、缩放、播放/暂停，检查热点是否落在视觉“尖点”上。
6. 保存到主题库；可直接应用，或导出 `.pforge`。

### 5.4 恢复与卸载

- **一键恢复默认**：读取首次应用前保存的基线快照（缺失时回退到最早备份），调用当前平台后端的 `restore`，读回校验，更新主题库状态。
- **恢复最近备份**：读取最近一次应用前快照，用于回滚最近一次应用；崩溃恢复与 CLI `restore` 使用该路径。
- **恢复默认兜底**：没有快照时，Windows 恢复系统默认方案；Linux 恢复桌面环境原主题；macOS 调用 CGS 重置路径并清除 helper 的 active theme。若无法可靠恢复，明确提示用户手动步骤，不假装成功。
- **卸载**：若当前主题处于应用状态，先恢复；移除已安装的平台资源与 helper（macOS）；询问是否保留主题库与备份。
- **崩溃恢复**：启动时检查事务日志；若发现未完成事务，提示“上次应用未完成，是否恢复到应用前状态？”并默认建议恢复。

### 5.5 失败与降级路径

| 场景 | 产品行为 |
| --- | --- |
| 主题包损坏 / 校验失败 | 拒绝导入，指出具体文件与原因；不写入主题库 |
| 角色缺失 | 允许保存；应用时缺失角色保持系统默认，并在确认页列出 |
| 无权限（macOS 辅助功能 / 登录项） | 展示系统授权引导；不反复弹窗；用户拒绝后保持 L3 并说明 |
| macOS 探测失败 | 自动降级为“仅导出”，或由用户主动开启实验性 Overlay；不显示“已应用” |
| macOS 部分 key 注册失败 | 读回校验发现后回滚；展示失败的 key 家族与诊断信息 |
| Linux 桌面环境不支持自动设置 | 安装主题成功，但标记“需手动选择”；提供可复制命令与设置路径 |
| Linux 应用未刷新 | 结果页提示“部分应用需重启或重新登录”；提供“重新检测” |
| 应用过程中崩溃 | 下次启动读取事务日志，提示恢复；恢复操作幂等 |

---

## 6. 信息架构与界面设计

### 6.1 窗口与导航

- 默认窗口 1180×760，最小 960×640；使用系统原生窗口装饰，避免自绘标题栏带来的跨平台差异。
- 顶部栏：产品标识、当前生效主题胶囊（含支持级别）、全局“恢复”按钮、设置。
- 左侧导航（约 200px）：主题库、我的主题、导入、设置。
- 中央内容区：主题卡片 / 编辑器画布 / 导入向导 / 结果页。
- 右侧检查器（约 280px，编辑页显示）：角色属性、热点、尺寸、帧列表。
- 底部操作栏：保存、导出、应用；应用按钮始终显示当前后端与目标平台。

### 6.2 关键页面

| 页面 | 核心内容 | 关键交互 |
| --- | --- | --- |
| 首次启动 / 环境检查 | 平台与会话、后端能力、权限状态、已知限制 | 安装 helper、授权、跳过、查看诊断 |
| 主题库 | 主题卡片网格/列表、预览动画、生效徽标、支持级别 | 应用、恢复、复制、导出、删除、搜索 |
| 主题详情 / 编辑器 | 17 角色列表、预览画布、属性检查器 | 拖拽热点、替换素材、调整帧间隔、播放/暂停、背景切换 |
| 导入向导 | 文件列表、解析结果、角色映射、冲突处理、许可信息 | 自动映射、手动改角色、跳过/覆盖、保存 |
| 应用确认 / 结果 | 影响范围、后端、重启提示、逐角色校验结果 | 确认应用、取消、恢复、查看诊断 |
| 设置 | 语言、主题（浅/深/跟随系统）、托盘、自启动、备份管理、更新检查 | 清理旧备份、导出诊断包、重置所有设置 |

### 6.3 egui 实现要点

- **自定义预览控件**：用 `egui::Painter` 绘制棋盘格/背景、当前帧纹理、热点十字线与边界框；热点拖动用指针坐标换算到素材像素坐标，并限制在图像范围内。
- **纹理缓存**：按 `(theme_id, role, size, frame_index)` 缓存 `TextureHandle`；导入/解码/缩放放在后台线程，UI 线程只上传已解码帧。
- **动画播放**：根据帧 `delay_ms` 用 `ctx.request_repaint_after(...)` 调度重绘；暂停或窗口不可见时停止动画，避免空转。
- **大列表**：角色列表与主题库使用 `ScrollArea::show_rows` 或分页/虚拟化，避免主题多时卡顿。
- **文件对话框**：使用 `rfd` 调用操作系统原生文件选择器（Windows 资源管理器、macOS Finder、Linux XDG Portal），符合用户对系统文件选择器的操作习惯；同时支持拖拽文件/文件夹到窗口。
- **托盘**：Windows/macOS 使用 `tray-icon`；Linux 使用纯 Rust 的 `ksni`（StatusNotifierItem），无托盘环境自动降级为普通窗口。
- **字体**：egui 默认字体不含中文；内置 Noto Sans SC 子集（OFL）并保留系统字体回退，确保中英文与符号显示一致。
- **渲染后端**：默认 `wgpu`；启动失败时自动尝试 `glow`（OpenGL）并提示用户；提供 `--renderer=glow` 诊断参数。
- **状态管理**：UI 持有 `AppState`；后台任务通过 channel 发送 `AppEvent`；应用/恢复操作串行化，禁止并发修改系统状态。
- **可访问性**：启用 AccessKit；所有图标按钮有文本标签/快捷键；支持键盘完成导入、应用、恢复；高对比度主题下检查热点与选中态。

### 6.4 文案与错误处理原则

- 主界面说“人话”，技术细节放“诊断信息”：例如不直接说“CGSRegisterCursorWithImages 返回 -1”，而说“当前 macOS 版本未接受自定义光标注册”，详情里再给错误码与 key 名称。
- 不承诺做不到的事：Wayland 页面不出现“全局替换”“所有应用立即生效”等措辞。
- 错误信息必须包含：发生了什么、影响了什么、现在处于什么状态、用户下一步能做什么。
- 示例：
  - “已写入 17 个角色，其中 2 个文件未通过校验。已自动回滚到应用前状态，系统指针未改变。”
  - “主题已安装，GNOME 设置已切换。部分已打开的应用需要重启或重新登录后才会使用新指针。”
  - “当前 macOS 版本未通过光标注册探测。你仍可制作和导出主题，但不会修改系统指针。”

---

## 7. 主题模型与文件格式

### 7.1 领域模型

```rust
pub struct Theme {
    pub id: String,                 // 反向域名或 UUID，稳定不变
    pub name: String,
    pub version: String,            // semver
    pub author: Option<String>,
    pub license: Option<String>,
    pub roles: BTreeMap<RoleId, Role>,
    pub platform_overrides: PlatformOverrides,
}

pub struct Role {
    pub variants: Vec<Variant>,     // 至少一个尺寸变体
}

pub struct Variant {
    pub size_px: u16,               // 名义像素尺寸，如 32 / 48 / 64
    pub scale: f32,                 // 显示缩放，如 1.0 / 2.0
    pub hotspot: (u16, u16),        // 像素坐标，必须在图像范围内
    pub frames: Vec<Frame>,
}

pub struct Frame {
    pub image: RgbaImage,           // 解码后的 RGBA8，直通 alpha
    pub delay_ms: u16,              // 0 表示静态帧
}
```

**约定：**

- 内部统一使用 RGBA8 直通 alpha；导出到 Xcursor 时按规范预乘 alpha 并写为 ARGB32 小端像素。
- 热点按“每个尺寸变体”存储像素坐标，避免缩放后取整误差；UI 同时显示归一化坐标便于跨尺寸复制。
- 动画帧数上限 120，动画单帧延迟 10–1000ms（静态帧为 0），总时长上限 10 秒；超过上限的导入需用户确认裁剪或拒绝。
- 单帧最大 512×512；主题包解压后总大小上限 200MB；防止图片炸弹与 zip 炸弹。

### 7.2 规范角色与平台映射

规范角色以 Windows 17 个角色为基础，macOS 与 Xcursor 通过映射表展开为多个别名/key。**macOS 列是逻辑家族示例，不是稳定 ABI；实际注册 key 由版本化映射表维护，禁止在业务代码中硬编码。**

| 规范角色 | 中文 | Windows 注册表值 | Xcursor 主名 / 常见别名 | macOS 光标家族（示例） |
| --- | --- | --- | --- | --- |
| `arrow` | 正常选择 | `Arrow` | `left_ptr` / `default` / `arrow` / `top_left_arrow` | Arrow / ArrowS / ArrowCtx |
| `help` | 帮助选择 | `Help` | `question_arrow` / `help` / `whats_this` | questionArrow / help |
| `working` | 后台运行 | `AppStarting` | `left_ptr_watch` / `progress` | arrowWait / working |
| `busy` | 忙 | `Wait` | `watch` / `wait` | wait |
| `precision` | 精确选择 | `Crosshair` | `crosshair` / `cross` / `tcross` | crosshair |
| `text` | 文本选择 | `IBeam` | `xterm` / `ibeam` / `text` | IBeam / IBeamS |
| `handwriting` | 手写 | `NWPen` | `pencil` / `pen` | pencil |
| `unavailable` | 不可用 | `No` | `not-allowed` / `forbidden` / `crossed_circle` | forbidden / notAllowed |
| `resize_ns` | 垂直调整 | `SizeNS` | `sb_v_double_arrow` / `n-resize` / `s-resize` / `ns-resize` / `row-resize` | resizeUpDown |
| `resize_we` | 水平调整 | `SizeWE` | `sb_h_double_arrow` / `e-resize` / `w-resize` / `ew-resize` / `col-resize` | resizeLeftRight |
| `resize_nwse` | 对角线调整 1 | `SizeNWSE` | `size_fdiag` / `nw-resize` / `se-resize` / `nwse-resize` | resizeNorthWestSouthEast |
| `resize_nesw` | 对角线调整 2 | `SizeNESW` | `size_bdiag` / `ne-resize` / `sw-resize` / `nesw-resize` | resizeNorthEastSouthWest |
| `move` | 移动 | `SizeAll` | `fleur` / `move` / `all-scroll` | move / closedHand |
| `alternate` | 候选 | `UpArrow` | `center_ptr` / `uparrow` | alternate / upArrow |
| `link` | 链接选择 | `Hand` | `pointing_hand` / `hand2` / `pointer` | pointingHand |
| `location` | 位置选择 | `Pin` | `pin`（若桌面支持） | pin |
| `person` | 个人选择 | `Person` | `person`（若桌面支持） | person |

**映射策略：**

- 导入时按“文件名精确匹配 → 别名表 → 图像内容/尺寸启发式”给出建议映射，最终由用户确认；不静默猜测。
- 导出时每个规范角色展开为平台所需的全部别名/key；缺失角色不写入，保持系统默认。
- macOS 的 `CursorKeyTable` 按系统大版本存放（如 `keys/macos_15.json`、`keys/macos_26.json`、`keys/macos_27.json`），启动时结合 `CGSCursorNameForSystemCursor` 探测结果动态合并；新系统版本未验证时默认不启用 L1。
- Xcursor 别名使用相对符号链接指向主文件，避免复制多份；Windows 方案字符串按 17 角色固定顺序写入。

### 7.3 `.pforge` 主题包

`.pforge` 是一个 ZIP 容器（扩展名 `.pforge`，MIME 建议 `application/x-pointerforge-theme`），结构如下：

```text
aurora.pforge
├── manifest.json          # 主题元数据、角色、变体、帧、热点
├── checksums.json         # 文件 SHA-256 清单
├── preview.png            # 可选，主题库封面
├── assets/
│   ├── arrow/32/0.png
│   ├── arrow/64/0.png
│   └── busy/32/0.png ...
└── source/                # 可选，SVG/原始素材，便于二次编辑
```

- `manifest.json` 必须包含 `schema_version`；v1 为 `1`。读取时拒绝未知主版本，次版本按兼容规则处理。
- 所有路径使用 `/` 分隔的相对路径；禁止绝对路径、`..`、符号链接、设备文件、可执行文件。
- `checksums.json` 覆盖 `manifest.json` 与所有 `assets/` 文件；缺失或校验失败时拒绝导入。
- 主题包不包含任何可执行脚本、安装器或自动运行配置；导入过程只解析数据与图片。
- 主题包可包含 `license` 与 `source_url` 字段，但产品不验证版权归属；导出/分享时提示用户确认素材授权。

### 7.4 导入 / 导出矩阵

| 来源 / 目标 | `.pforge` | `.cur` / `.ani` | Xcursor 主题 | PNG / GIF / SVG |
| --- | --- | --- | --- | --- |
| 导入到内部模型 | 直接解析 | 解析 ICONDIR/RIFF ACON，提取帧与热点 | 解析 Xcur 头、TOC、图像块与别名 | 解码/拆帧/光栅化，生成多尺寸 |
| 从内部模型导出 | 完整导出 | 生成 32 位 DIB + AND 掩码；动画写 RIFF ACON | 生成多尺寸/动画 Xcursor + 别名 + `index.theme` | 导出当前角色帧为 PNG/GIF |
| 说明 | 推荐分享格式 | Windows 兼容性优先，全部用 DIB，不依赖 PNG 压缩光标 | 尺寸 24/32/48/64/96，按需生成 | SVG 仅作为源素材，不直接写入系统 |

**格式要点：**

- **CUR**：`ICONDIR` + `ICONDIRENTRY` + 图像数据；CUR 的 `ICONDIRENTRY` 中 `wPlanes` / `wBitCount` 两个字段表示热点 `(x, y)`，不是平面数/颜色数。写出 32 位 BGRA DIB 与 AND 掩码，确保 Windows 10/11 兼容。
- **ANI**：RIFF `ACON`，包含 `anih`、`rate`（单位 1/60 秒）、可选 `seq` 与 `LIST fram`（内含 `icon` 块）。注意 `rate` 的取整与帧顺序；循环次数按主题设置写入。
- **Xcursor**：文件头 `Xcur`（小端 `0x72756358`）、头长 16、版本 `0x10000`、TOC 数量；每个 TOC 项 12 字节；图像块类型 `0xfffd0002`，块头 36 字节（含 width/height/xhot/yhot/delay），像素为预乘 alpha 的 ARGB32 小端。同一名义尺寸的多个图像块按顺序构成动画。
- **Xcursor 主题目录**：`<theme>/cursors/` 放主文件与相对符号链接；`index.theme` 写 `[Icon Theme]`、`Name`、`Comment`、`Inherits`；`cursor.theme` 写 `[Icon Theme]`、`Inherits`（兼容部分桌面环境）。

### 7.5 校验与安全

- **容器安全**：限制条目数（≤ 2000）、单文件大小（≤ 32MB）、解压总大小（≤ 200MB）、压缩比（≤ 100:1）；拒绝加密条目、嵌套压缩包与路径穿越。
- **图片安全**：限制像素总数（≤ 4096×4096 解码前检查）、帧数、动画时长；SVG 使用 `usvg`/`resvg` 解析，禁用外部资源加载与脚本，限制 viewBox 与元素数量。
- **写入安全**：所有写入限定在应用数据目录或用户主题目录内；使用 `create_new`/临时文件 + 原子重命名；不跟随目标路径上的符号链接；安装目录名使用 `pforge-<id>` 前缀，避免覆盖用户已有主题。
- **完整性**：导入校验 SHA-256；应用前校验已安装文件哈希；读回校验系统设置/注册值。
- **隐私**：解析与渲染全部本地完成；v1 不发起网络请求（除非用户主动点击更新检查）；诊断包不包含用户文件内容，只包含版本、后端、错误码与脱敏路径。

---

## 8. 技术架构

### 8.1 技术选型

| 层面 | 选型 | 说明 |
| --- | --- | --- |
| 语言 | Rust stable，edition 2024 | 应用层 100% Rust；`unsafe` 仅限平台 FFI |
| GUI | `egui` / `eframe` 0.38.x | 即时模式，纯 Rust；默认 `wgpu`，可选 `glow` 回退 |
| 窗口/事件 | `winit`（经 eframe） | X11 与 Wayland 双支持 |
| 图像 | `image`、`gif`、`resvg` / `usvg` | PNG/JPEG/WebP/GIF 解码；SVG 光栅化；纯 Rust |
| 主题容器 | `zip` + `serde` / `serde_json` + `sha2` | 仅启用纯 Rust 压缩特性（deflate），关闭 C 依赖特性 |
| Windows | `windows` crate | 注册表、`SystemParametersInfoW`、`SendMessageTimeoutW` |
| macOS | `objc2`、`objc2-app-kit`、`objc2-core-graphics`、`objc2-foundation` | CGS 私有函数用 `extern "C"` 声明并隔离 |
| Linux | `x11rb`、`zbus`、`std::process::Command` | 会话检测、D-Bus/桌面命令适配；核心格式不依赖外部命令 |
| 托盘 | `tray-icon`（Win/macOS）、`ksni`（Linux） | Linux 用纯 Rust StatusNotifierItem，避免 libappindicator C 依赖 |
| 文件对话框 | `rfd` | 调用系统原生文件选择器（Windows 资源管理器 / macOS Finder / Linux XDG Portal）；支持拖拽作为补充 |
| 存储 | JSON 索引 + 原子文件写入 | 主题库规模小；超过 500 套再评估 `redb`（纯 Rust） |
| 日志/诊断 | `tracing` + `tracing-appender` | 结构化日志；诊断包脱敏 |
| 国际化 | `rust-i18n`（或 `fluent`） | zh-CN / en-US；文案与代码分离 |
| 测试 | `cargo test`、`insta`、`proptest` | 编解码 round-trip、快照测试、属性测试 |

> 版本策略：M0 结束时用 `Cargo.lock` 锁定全部依赖；升级 egui/wgpu/objc2 等核心依赖必须跑完整平台回归，不跟随最新版自动升级。

### 8.2 工作区拆分

```text
pointer-forge/
├── crates/
│   ├── pf-core/              # 领域模型、角色、校验、映射、主题库索引
│   ├── pf-format/            # CUR/ANI/Xcursor/.pforge 编解码
│   ├── pf-render/            # 解码、SVG 光栅化、缩放、合成、预览帧
│   ├── pf-platform/          # CursorBackend trait、能力探测、快照/事务类型
│   ├── pf-platform-windows/  # 注册表 + SPI + 文件安装
│   ├── pf-platform-macos/    # CGS 注册、key 表、读回校验、Overlay（P1）
│   ├── pf-platform-linux/    # Xcursor 安装、DE/合成器适配
│   ├── pf-helper/            # macOS 登录项 helper（独立二进制）
│   ├── pf-ui/                # egui 应用、页面、控件、主题
│   └── pf-cli/               # probe/apply/restore/export，便于测试与排障
├── assets/                   # 图标、原创示例主题、字体子集
├── docs/                     # 产品文档、格式规范、测试矩阵
└── Cargo.toml
```

**依赖方向：** `pf-ui` → `pf-core` / `pf-render` / `pf-platform`；`pf-platform-*` → `pf-core` / `pf-format`；`pf-core` 不依赖任何平台 crate；`pf-helper` 只依赖 `pf-platform-macos` 的最小应用逻辑与 IPC 模块。

### 8.3 核心 trait 与事务模型

```rust
pub trait CursorBackend: Send + Sync {
    fn probe(&self) -> BackendCapability;
    fn snapshot(&self) -> Result<SystemSnapshot, BackendError>;
    fn apply(
        &self,
        plan: &ApplyPlan,
        snapshot: &SystemSnapshot,
    ) -> Result<ApplyReport, BackendError>;
    fn verify(&self, report: &ApplyReport) -> VerifyReport;
    fn restore(&self, snapshot: &SystemSnapshot) -> Result<(), BackendError>;
}
```

- `BackendCapability`：支持级别（L1/L2/L3/实验性）、后端名称、是否需要 helper/权限、已知限制、可应用角色列表。
- `SystemSnapshot`：平台相关、带 `schema_version` 的 JSON；Windows 保存 17 个注册值、默认值、`Scheme Source`、`CursorBaseSize`、`Accessibility\CursorSize`、方案条目；Linux 保存桌面环境、原主题/尺寸、是否由本产品安装；macOS 保存 active theme、helper 状态、key 表版本与探测结果。
- `ApplyPlan`：已解析的规范角色 → 平台资源路径/注册 key 的映射，以及尺寸、动画、目标目录。
- `ApplyReport`：实际写入项、安装路径、需要重启的应用/会话、警告、读回校验所需信息。

**事务状态机：**

```text
Idle → Snapshotting → Staging → Applying → Verifying → Applied
                         │          │           │
                         └──────────┴───────────┴→ RollingBack → Failed / RolledBack
```

- 进入 `Applying` 前把 `pending_apply.json`（含快照、计划、阶段）原子写入磁盘；`Applied` 并校验通过后清除。
- 启动时若发现 `pending_apply.json` 且状态不是 `Applied`，提示用户恢复；恢复操作必须幂等。
- 应用失败/校验失败默认自动回滚；只有用户明确选择“保留部分生效”时才保留，并记录警告。
- 同一时刻只允许一个应用/恢复任务；导入/导出可并行，但不得修改系统状态。

### 8.4 本地存储

```text
<AppData>/PointerForge/
├── library/index.json              # 主题库索引（id、名称、来源、标签、封面）
├── themes/<theme-id>/theme.pforge  # 原始主题包
├── themes/<theme-id>/source/       # 可选源素材
├── installed/<theme-id>/<rev>/     # 平台安装资源（按修订号隔离，避免覆盖正在使用的文件）
├── backups/<timestamp>.json        # 系统快照
├── journal/pending_apply.json      # 事务日志
└── logs/                           # 滚动日志
```

- 路径：Windows `%LOCALAPPDATA%\PointerForge`；macOS `~/Library/Application Support/PointerForge`；Linux `~/.local/share/pointerforge`（配置在 `~/.config/pointerforge`）。
- Windows 注册表指向 `installed/<id>/<rev>/win/` 下的稳定绝对路径；更新主题时写新修订目录，切换注册表后再清理旧目录，避免文件被系统占用导致覆盖失败。
- Linux 主题安装到 `~/.local/share/icons/pforge-<id>/`；若同名目录已存在且不是本产品创建，拒绝覆盖并提示用户。
- 备份保留最近 10 份或 30 天（可配置）；卸载时询问是否保留。

### 8.5 并发与线程模型

- **UI 线程**：只做 egui 布局、输入处理、纹理上传；不做文件解码、SVG 光栅化、注册表/命令调用。
- **工作线程**：导入/导出/渲染使用 1–2 个后台线程；通过 channel 向 UI 发送进度与结果；支持取消导入/导出。
- **系统操作串行队列**：`apply` / `restore` / `uninstall` 进入同一串行队列；执行期间 UI 显示进度并禁用重复触发。
- **动画/预览**：预览动画在 UI 线程按 `request_repaint_after` 调度；macOS Overlay 使用独立渲染线程/显示同步（P1）。
- **退出**：关闭到托盘不退出；真正退出时若存在进行中的系统操作，先等待完成或提示用户；Overlay 模式必须在退出/信号处理时恢复系统指针。

### 8.6 “纯 Rust”边界

- **应用运行时 100% Rust**：不嵌入 WebView、不调用 Node/Python、不包含 C/C++ 业务模块。
- **FFI 隔离**：`pf-core`、`pf-format`、`pf-render`、`pf-ui` 使用 `#![forbid(unsafe_code)]`；`unsafe` 仅出现在 `pf-platform-*` 与 `pf-helper`，每个块附安全说明。
- **平台工具**：Linux 适配器可能调用 `gsettings`、`plasma-apply-cursortheme`、`swaymsg`、`hyprctl` 等桌面环境自带命令；这些是可选适配器，失败时降级为手动指引，核心格式解析/安装/回滚不依赖它们。
- **打包工具**：安装包制作可使用平台工具链（如 WiX/NSIS、`productbuild`、AppImage/deb/rpm 工具），它们不进入应用进程，不影响“运行时纯 Rust”的边界。

---

## 9. 平台后端设计

### 9.1 Windows（L1）

**能力：** Windows 10 22H2 / Windows 11，x64 与 ARM64；无需管理员权限；修改当前用户（`HKCU`）光标方案。

**快照：**

- `HKCU\Control Panel\Cursors` 下 17 个角色值、默认值（`(Default)`）、`Scheme Source`、`CursorBaseSize`。
- `HKCU\Control Panel\Cursors\Schemes` 中本产品创建的方案条目（若存在）。
- `HKCU\Software\Microsoft\Accessibility\CursorSize`（1–15 档，若存在）。
- 记录每个值的类型（`REG_SZ` / `REG_EXPAND_SZ` / `REG_DWORD`）与原始数据，恢复时按原类型写回。

**安装与生成：**

- 将主题资源生成到 `%LOCALAPPDATA%\PointerForge\installed\<id>\<rev>\win\`，文件名使用 ASCII 安全名（如 `arrow.cur`、`busy.ani`）。
- 静态角色生成 `.cur`（32 位 DIB + AND 掩码）；动画角色生成 `.ani`（RIFF ACON）。
- 按 `CursorBaseSize` 与常见缩放生成 32/48/64/96/128/256 多尺寸，减少 Windows 二次缩放造成的模糊。

**应用步骤：**

1. 写入 17 个角色值（缺失角色不写，保持原值）；路径使用稳定绝对路径。
2. 在 `HKCU\Control Panel\Cursors\Schemes` 注册方案名（如 `PointerForge - <主题名>`），数据为 17 个路径按固定顺序逗号分隔：`Arrow, Help, AppStarting, Wait, Crosshair, IBeam, NWPen, No, SizeNS, SizeWE, SizeNWSE, SizeNESW, SizeAll, UpArrow, Hand, Pin, Person`（`Pin`/`Person` 为 Windows 10/11 追加项，M0 用目标系统核对顺序）。
3. 将默认值写为方案名，`Scheme Source` 写为 `1`（用户方案）。
4. 如用户调整了尺寸，写入 `CursorBaseSize`（32–256）并同步 `Accessibility\CursorSize`（1–15 档，按 `(CursorBaseSize - 32) / 16 + 1` 映射，仅对 16 的倍数档位）；不修改用户未要求修改的尺寸。
5. 调用 `SystemParametersInfoW(SPI_SETCURSORS, 0, null, SPIF_UPDATEINIFILE | SPIF_SENDCHANGE)`；必要时额外广播 `WM_SETTINGCHANGE`（`"Control Panel\\Cursors"`）。
6. 读回 17 个值、方案条目与文件存在性/哈希；全部通过才算成功。

**恢复：**

- 按快照写回 17 个值、默认值、`Scheme Source`、`CursorBaseSize`、`Accessibility\CursorSize`，恢复或删除本产品方案条目，再调用 `SPI_SETCURSORS`。
- 若快照缺失，提供“恢复 Windows 默认方案”选项，并明确告知可能丢失用户此前的自定义方案。

**限制与注意：**

- UAC 安全桌面、登录/锁屏界面、部分全屏游戏、远程桌面、自绘指针应用不生效。
- Windows 11“辅助功能 → 鼠标指针和触控”中的颜色/大小设置可能覆盖或重置自定义方案；检测到变化时提示用户，不静默与系统设置“抢写”。
- 更新正在使用的主题时，先写新修订目录并切换注册表，再清理旧目录；不要直接覆盖被系统加载的 `.cur/.ani`。
- 杀毒软件可能对“改注册表 + 写光标文件”敏感：发布版本必须代码签名，行为透明，不注入进程、不修改系统目录。

### 9.2 macOS（L1 主后端 + 实验性 Overlay 兜底）

**现实约束：** macOS 没有公开的全局光标主题 API。系统级替换必须使用 CoreGraphics Services 的非公开光标注册接口（Mousecape 等工具采用的同类路径）；这些接口随 macOS 版本变化，且不适用于 Mac App Store。

#### 9.2.1 主后端：CGS 光标注册 + 用户级 helper

**探测（probe）：**

- 读取 macOS 主版本、构建号、CPU 架构、当前用户会话。
- 通过 `CGSCursorNameForSystemCursor` 等接口枚举系统光标名称，与内置 `CursorKeyTable` 合并。
- 注册一个极小的测试光标到代表性 key（如 Arrow / IBeam / resize 家族），读回校验；任何关键家族失败则判定当前版本不支持 L1。
- 检查 helper 安装状态与登录项授权状态。

**版本化 key 表：**

- 按 macOS 大版本维护 `CursorKeyTable`，例如：
  - 旧版本：`com.apple.coregraphics.Arrow`、`IBeam` 等。
  - macOS 26+：新增 `com.apple.coregraphics.ArrowS`、`IBeamS`、`com.apple.cursor.20`、`com.apple.cursor.26` 等别名；同一规范角色需注册到该家族的全部 key。
  - macOS 27+：旧 key 注册可能返回成功但被忽略，必须读回校验；未验证的新版本默认不启用 L1。
- 以上 key 名称来自公开社区对 macOS 26/27 的兼容性记录，不是稳定 ABI；M0 必须在目标系统上实测确认，再写入对应版本的 key 表。
- key 表以数据文件形式随应用发布；兼容性补丁通过应用更新交付，不在运行时从网络拉取。

**应用：**

1. 将 `.pforge` 角色展开为 macOS 光标家族；为每个家族生成 1x/2x（及目标尺寸）位图帧，热点按点坐标换算。
2. 调用 CGS 注册接口（如 `CGSRegisterCursorWithImages` / `CGSSetRegisteredCursor`，具体签名在 M0 验证）注册每个 key 的图像数组、热点、帧时长与循环次数。
3. 读回每个 key 的注册结果与图像信息；任何关键 key 失败则回滚并报告具体家族。
4. 将 active theme 写入 helper 状态；helper 在登录、显示设置变化、用户切换、系统重置光标注册后自动重应用。

**Helper：**

- 使用 `SMAppService.agent`（macOS 13+）注册用户级登录项；不需要 root；不安装系统扩展、不修改系统文件、不要求关闭 SIP。
- 与主应用通过 Unix 域套接字通信；校验 peer 凭据（同一用户），消息使用长度前缀 + JSON，限制大小；helper 只接受“应用指定主题 / 恢复 / 查询状态”三类命令，不接受任意路径写入。
- helper 与主应用使用同一 Developer ID 签名；卸载时注销登录项并清除状态。
- 若用户未安装 helper：本次会话可应用，但重启后可能恢复系统默认；UI 明确提示。

**恢复：**

- 调用 CGS 的系统光标重置/重新注册系统默认路径（与 Mousecape 的 reset 等价，具体接口在 M0 验证），清除 helper active theme，读回校验。
- 若当前系统版本无法可靠恢复，提供手动恢复步骤并保留诊断信息；不声称“已恢复”。

**限制：**

- 登录窗口、安全输入模式、部分系统级安全界面不生效。
- macOS 系统更新可能改变 key 名称或注册行为；需要快速兼容性补丁与清晰的版本支持表。
- 私有 API 不受 Apple 官方支持；仅通过 Developer ID 直接分发，不上 Mac App Store；发布前做法律与合规评审。

#### 9.2.2 兜底后端：Overlay（P1，实验性）

仅当 CGS 探测失败且用户主动开启时使用，UI 必须标注“实验性”。

- **权限**：辅助功能（Accessibility）；仅监听鼠标位置/按键状态，不读取键盘，不联网上传。
- **窗口**：为每个显示器创建无边框、透明、非激活、忽略鼠标事件的覆盖窗口；窗口层级高于普通窗口，设置“所有空间/全屏辅助/固定”行为；点击穿透到下层应用。
- **隐藏系统指针**：需要全局隐藏光标能力（`CGDisplayHideCursor` 配合后台隐藏属性，属于非公开能力）；若无法可靠隐藏，则不得启用 Overlay，避免出现“双指针”。
- **渲染**：按显示器刷新率绘制当前帧；处理 Retina 缩放、多显示器坐标系（CoreGraphics 全局坐标原点在左上，AppKit 屏幕坐标原点在左下）、热点对齐与动画。
- **退出/崩溃安全**：RAII + 信号处理 + helper 看门狗；进程退出或异常时恢复系统指针；启动时若发现上次未清理的 Overlay 状态，先恢复。
- **限制**：延迟、权限、安全输入/登录界面失效、全屏应用兼容性、多显示器边界；不作为默认方案。

### 9.3 Linux X11（L1）

**会话检测：** `XDG_SESSION_TYPE=x11`（或存在 `DISPLAY` 且无 `WAYLAND_DISPLAY`）；识别 `XDG_CURRENT_DESKTOP`（GNOME、KDE、XFCE 等）。

**安装 Xcursor 主题：**

- 目录：`~/.local/share/icons/pforge-<id>/`；若已存在且不是本产品创建，拒绝覆盖。
- 结构：
  - `cursors/`：每个规范角色一个主文件（多尺寸/动画），其余别名用相对符号链接指向主文件。
  - `index.theme`：`[Icon Theme]`、`Name`、`Comment`、`Inherits=Adwaita`（缺失角色回退；若系统无 Adwaita 则忽略）。
  - `cursor.theme`：`[Icon Theme]`、`Inherits=pforge-<id>`（部分桌面环境用于识别主题；Xcursor 本身只读取 `index.theme`）。
- 生成尺寸：24/32/48/64/96（按主题可用素材缩放）；动画帧写入同一名义尺寸的多个图像块。
- 别名表覆盖 `left_ptr/default/arrow`、`xterm/ibeam`、`watch/wait`、`left_ptr_watch/progress`、`crosshair`、`pointing_hand/hand2`、`fleur/move`、`sb_v_double_arrow`、`sb_h_double_arrow`、`size_fdiag`、`size_bdiag`、`not-allowed`、`question_arrow` 等常用名称。

**应用适配器：**

| 桌面环境 | 主题设置 | 尺寸设置 | 备注 |
| --- | --- | --- | --- |
| GNOME | `gsettings set org.gnome.desktop.interface cursor-theme 'pforge-<id>'` | `gsettings set org.gnome.desktop.interface cursor-size <px>` | 读回 `gsettings get` 校验；部分应用需重启 |
| KDE Plasma 6 | `plasma-apply-cursortheme pforge-<id> --size <px>` | 同上（`--size`） | 失败时回退写 `kcminputrc` 的 `[Mouse] cursorTheme/cursorSize` 并通知重载；部分应用需重启/重新登录 |
| Xfce | `xfconf-query -c xsettings -p /Gtk/CursorThemeName -s pforge-<id>` | `xfconf-query -c xsettings -p /Gtk/CursorThemeSize -s <px>` | 读回校验 |
| 其他 / 未知 | 不自动修改 | 不自动修改 | 标记 L2/L3，提供主题路径与手动设置说明 |

**恢复：** 按快照恢复原主题名与尺寸；若原主题为空，恢复桌面环境默认值；删除本产品安装的主题目录（仅当确认由本产品创建）。

**限制：**

- Xcursor 主题通常在应用启动时加载；已运行应用可能保持旧指针，部分工具包监听 XSETTINGS 可即时刷新。结果页提示“部分应用需重启或重新登录”。
- Flatpak/Snap 应用可能看不到 `~/.local/share/icons` 下的用户主题；不修改沙盒配置，文档中说明。
- 不写 `/usr/share/icons`，不需要 root。

### 9.4 Linux Wayland（L2）

**原则：** Wayland 合成器拥有指针主题与大小；没有跨合成器的“全局替换/注入”协议。本产品只做两件事：安装 Xcursor 主题 + 调用当前合成器的设置方式。UI 不得出现“系统级接管”“所有应用立即生效”。

**适配器：**

| 合成器 / 桌面 | 设置方式 | 生效说明 |
| --- | --- | --- |
| GNOME Wayland | `gsettings set org.gnome.desktop.interface cursor-theme 'pforge-<id>'`；`cursor-size <px>` | 部分应用需重启；用户目录主题可能受 `XCURSOR_PATH` 影响，必要时提示添加 `~/.local/share/icons` 并重新登录 |
| KDE Plasma 6 Wayland | `plasma-apply-cursortheme pforge-<id> --size <px>` | 部分应用需重启/重新登录；Flatpak GTK 应用需 `xdg-desktop-portal-gtk` 才能正确取主题 |
| Sway | `swaymsg seat seat0 xcursor_theme pforge-<id> <px>`，或写入 Sway 配置并重载 | 运行时切换可能需重载配置；已运行应用需重启 |
| Hyprland | `hyprctl setcursor pforge-<id> <px>` | 同时支持 Xcursor 与 hyprcursor；本产品 v1 生成 Xcursor，不生成 hyprcursor 专有格式 |
| 其他合成器 | 不自动修改 | 提供主题路径、可复制命令与“手动设置”指引 |

**GNOME 用户主题路径注意：** Xcursor 默认搜索路径包含 `~/.local/share/icons`，但部分 GNOME Wayland 版本/应用对用户目录主题发现不一致。实现时优先安装到 `~/.local/share/icons/pforge-<id>/`，并在探测到 GNOME Wayland 时检查 `XCURSOR_PATH`；若需要，提供“写入用户环境变量（`~/.config/environment.d/`）”的可选兼容模式，并纳入快照/恢复。

**Flatpak / Snap：** 沙盒应用可能无法读取宿主用户主题；本产品不修改沙盒权限。文档中列出已知限制与手动复制主题到沙盒可见路径的方法（若用户自行配置）。

### 9.5 平台适配器接口约定

- 所有平台后端实现 `CursorBackend`，并在 `probe()` 中返回能力、权限与限制；UI 只依赖能力对象，不直接判断 OS 字符串。
- 平台命令调用统一封装：设置超时（如 5 秒）、捕获 stdout/stderr、检查退出码、读回校验；命令不存在时返回“适配器不可用”，不 panic。
- 所有路径写入前做规范化与边界检查；所有系统修改前写事务日志；所有应用后读回校验。
- 平台后端不直接弹窗/阻塞；错误以结构化 `BackendError` 返回，由 UI 统一呈现。

---

## 10. 非功能需求

### 10.1 性能目标

| 指标 | 目标 |
| --- | --- |
| 冷启动到可交互 | ≤ 1.5 秒（SSD，Release，中端配置） |
| 主题应用（不含用户重启应用） | Windows ≤ 800ms；macOS ≤ 1.5s；Linux X11 ≤ 1.5s（外部命令超时另计） |
| 导入 100 个素材 / 主题包 | ≤ 2 秒（不含超大 SVG 光栅化） |
| 预览动画 | 稳定 60fps；暂停/不可见时停止重绘 |
| 空闲内存 | ≤ 150MB（不含 Overlay） |
| 安装包体积 | ≤ 30MB（不含用户主题；wgpu 后端） |
| Overlay（P1） | 移动时 CPU ≤ 3%（60Hz，单显示器 1080p 基准）；静止时接近 0% |

### 10.2 可靠性

- 应用/恢复操作幂等；重复恢复不产生副作用。
- 任何部分失败默认回滚；回滚失败时保留事务日志与诊断信息，并给出明确的手动恢复步骤。
- 崩溃后下次启动检测未完成事务；不自动在用户不知情时再次修改系统。
- 主题库索引与主题包分离：索引损坏可从主题包重建；主题包损坏不影响已应用主题的恢复快照。
- 日志滚动，单文件 ≤ 5MB，保留最近 5 个文件；诊断包脱敏。

### 10.3 安全与隐私

- **最小权限**：Windows/Linux 不需要管理员；macOS helper 为用户级登录项，不提权、不安装系统扩展；Overlay 仅在用户主动开启时请求辅助功能权限。
- **默认离线**：v1 不发起网络请求；未来的更新检查也必须由用户显式触发，只下载签名清单/安装包，不自动执行。
- **输入校验**：主题包、图片、SVG、路径、命令参数全部按不可信输入处理；命令调用使用参数数组，不拼接 shell 字符串。
- **供应链**：`cargo audit` / `cargo deny` 纳入 CI；锁定依赖；发布附 SBOM 与校验和；Windows 代码签名，macOS Developer ID + 公证。
- **隐私**：不采集键盘输入、不截屏、不上传主题内容；可选遥测仅包含平台版本、后端类型、操作结果码，默认关闭且可随时关闭。
- **合规**：不内置版权光标；主题分享时提示用户确认授权；macOS 私有 API 使用做法律评审并写入发布说明。

### 10.4 兼容性矩阵

| 平台 | 主要支持 | 尽力支持 | 说明 |
| --- | --- | --- | --- |
| Windows | Windows 11 24H2/25H2（x64、ARM64） | Windows 11 23H2、Windows 10 22H2（x64） | Windows 10 已结束官方支持，仅尽力兼容 |
| macOS | macOS 26 Tahoe、27（Apple Silicon 为主） | macOS 14 Sonoma、15 Sequoia；Intel 按系统支持范围 | 每个大版本单独跑 CGS 探测与验收；未验证版本默认不启用 L1 |
| Linux | Ubuntu 24.04/26.04 LTS、Fedora 当前稳定版、Debian 13、Arch；GNOME / KDE Plasma 6 / Xfce；X11 与 Wayland | 其他 freedesktop 桌面、Sway/Hyprland（P1） | 以实际 VM/真机矩阵为准；不承诺所有发行版与合成器 |
| 显示环境 | 100%–200% 缩放、单显示器 | 混合 DPI 多显示器 | 预览与热点换算必须覆盖 125%/150%/200% |

### 10.5 可访问性与国际化

- 键盘可完成：导入、角色映射、应用、恢复、退出；焦点顺序合理，焦点可见。
- 颜色不是唯一状态标识：生效/失败/需重启同时使用图标与文字。
- 支持系统“减少动态效果”：关闭预览自动播放与界面过渡动画。
- 字体缩放/高 DPI 下布局不截断；中文与英文文案长度差异纳入 UI 测试。
- 首版语言：简体中文、English；平台限制文案由产品与法务/合规评审后发布。

---

## 11. 测试与验收

### 11.1 测试分层

| 层级 | 内容 | 工具/方式 |
| --- | --- | --- |
| 单元测试 | 角色映射、manifest 校验、路径安全、快照序列化、事务状态机 | `cargo test`、`proptest` |
| 编解码 round-trip | CUR/ANI/Xcursor/`.pforge` 生成 → 解析 → 像素/热点/帧时长对比 | 自生成 fixture（原创素材，避免版权问题）+ `insta` 快照 |
| 渲染测试 | SVG 光栅化、缩放、热点、动画合成、预乘 alpha | 黄金图对比；容差阈值 |
| 集成测试 | 平台后端在真实/虚拟系统上应用 → 读回 → 恢复 | Windows/macOS/Linux VM；`pf-cli` 驱动 |
| 端到端 | 安装包安装、首次启动、导入、应用、重启保持、恢复、卸载 | 手工 + 自动化脚本 |
| 兼容性回归 | 新 OS/桌面版本、混合 DPI、多显示器、Flatpak 应用 | 发布前矩阵；macOS 新系统 Beta 期提前验证 |

### 11.2 平台验收清单

**Windows：**

- [ ] 导入含 17 个 `.cur/.ani` 的测试包，自动映射正确；手动改映射后保存生效。
- [ ] 应用后“鼠标属性”显示 `PointerForge - <主题名>`，17 个角色指向正确文件。
- [ ] 重启后仍保持；恢复后 17 个值、方案名、尺寸与快照一致。
- [ ] 应用过程中模拟失败（如某文件不可写）能自动回滚，系统指针不变。
- [ ] 125%/150%/200% 缩放下指针清晰、热点不偏移。
- [ ] UAC 安全桌面、锁屏界面行为符合文档说明（不承诺替换）。

**macOS：**

- [ ] 在声明支持的每个大版本上，`probe` 通过并显示正确能力。
- [ ] 应用后 Arrow、IBeam、Hand、resize 家族在 Finder/Safari/文本编辑等应用中生效。
- [ ] 读回校验通过；模拟某个 key 注册失败时自动回滚并报告。
- [ ] 安装 helper 后重启/登录，主题自动恢复；卸载 helper 后不再重应用。
- [ ] 恢复后系统光标回到应用前状态；helper 状态清除。
- [ ] 未验证/探测失败的版本显示 L3 或实验性 Overlay，不显示“已应用”。
- [ ] 不要求关闭 SIP、不修改系统文件；签名与公证通过。

**Linux X11：**

- [ ] 在 Ubuntu GNOME（X11）与 KDE Plasma 6（X11）上安装主题并切换成功。
- [ ] 新启动应用使用新主题；结果页正确提示已运行应用可能需要重启。
- [ ] 恢复后原主题/尺寸恢复；主题目录清理正确。
- [ ] 同名用户主题不被覆盖；路径穿越/符号链接攻击被拒绝。
- [ ] Flatpak 应用限制在文档中说明。

**Linux Wayland：**

- [ ] GNOME Wayland 与 KDE Plasma 6 Wayland 上主题安装与设置切换成功；读回校验通过。
- [ ] 结果页明确“部分应用需重启/重新登录”；不出现“全局接管”文案。
- [ ] Sway/Hyprland 适配器（P1）命令执行成功或给出可复制配置。
- [ ] 混合 DPI 多显示器下，合成器/应用选择的尺寸合理（不承诺所有工具包一致）。

### 11.3 CI/CD 与发布

- **CI 矩阵**：`fmt`、`clippy -D warnings`、`cargo test`、`cargo audit`、`cargo deny`；Windows/macOS/Linux 三端构建；Linux 额外构建 AppImage/deb/rpm。
- **平台冒烟**：Windows/macOS runner 跑 `pf-cli probe` 与编解码测试；真实应用/恢复在 VM 或自托管 runner 上跑（GitHub 托管 runner 不适合修改系统光标）。
- **Wayland 测试**：使用嵌套合成器/VM 做安装与设置读回；GNOME/KDE 的真实会话行为在 VM 中人工/脚本验收。
- **发布产物**：
  - Windows：MSI 或 EXE 安装包（x64、ARM64），可选便携 ZIP；代码签名 + SHA-256。
  - macOS：DMG（arm64 / x64 或 Universal），Developer ID 签名 + 公证 + Staple；helper 随应用签名。
  - Linux：AppImage、`.deb`、`.rpm`、`.tar.gz`；提供校验和与安装说明。
- **发布说明**：必须列出支持级别、已验证的 OS/桌面版本、已知限制、恢复方法、macOS 私有 API 说明与隐私说明。
- **回滚策略**：新版本若在某个 OS 版本上探测失败，自动降级而不是阻止启动；保留上一版本安装包下载入口。

---

## 12. 里程碑与排期

| 周次 | 里程碑 | 主要交付 | 退出标准 |
| --- | --- | --- | --- |
| W1–W2 | M0 技术预研 | 三端最小 apply/restore spike；`.pforge` v1 schema；macOS CGS 探测报告；风险清单 | 三端测试主题闭环；macOS 目标版本读回校验通过；Go/No-Go 评审 |
| W3–W5 | M1 内核 + Windows | 工作区、`pf-core`/`pf-format`/`pf-render`、Windows 后端、快照/事务、`pf-cli` | Windows 17 角色验收通过；编解码 round-trip 全绿 |
| W6–W8 | M2 Linux + macOS | X11/Wayland 适配器、macOS CGS 后端 + helper + key 表、读回校验 | Ubuntu GNOME/KDE 验收通过；macOS 声明版本通过；降级路径验证 |
| W9–W11 | M3 产品化 | egui UI、导入向导、编辑器、托盘/自启动、i18n、打包/签名/公证 | 安装包可用；首次应用 ≤ 3 分钟；无 P0 缺陷 |
| W12–W13 | M4 硬化与发布 | 兼容性矩阵、性能/安全审计、Beta、文档、v1.0 | 验收清单全绿；恢复成功率 100%；发布说明齐全 |
| W14+ | v1.1 | P1 功能：原生格式导出、Overlay 兜底、Sway/Hyprland、左手镜像、诊断包 | 按 P1 验收；Overlay 标注实验性 |

**排期风险缓冲：** macOS 新系统兼容性与签名/公证流程最易超期；若 M0 发现目标 macOS 版本无法稳定支持 CGS，v1.0 仍按“Windows + Linux 完整 + macOS 已验证版本/仅导出”发布，不阻塞整体，但必须在发布说明中明确。

---

## 13. 风险与对策

| 风险 | 概率 / 影响 | 对策 |
| --- | --- | --- |
| macOS 私有 API 随系统升级失效（如 26/27 的 key 变化、静默忽略） | 高 / 高 | 版本化 key 表；启动探测 + 应用后读回；未验证版本默认不启用 L1；Overlay 仅作实验性兜底；建立新系统 Beta 期兼容性流程 |
| macOS App Store 审核/合规风险 | 中 / 高 | 明确仅直接分发；不提交 Mac App Store；发布前法律评审；不修改系统文件、不要求关闭 SIP |
| Wayland 用户预期落差 | 高 / 中 | 产品内分级展示；不出现“全局替换”文案；优先 GNOME/KDE；提供可复制手动步骤 |
| Windows 系统设置覆盖自定义方案 / 杀毒误报 | 中 / 中 | 检测设置变化并提示；不静默抢写；代码签名；行为透明；提交杀毒厂商白名单 |
| 主题素材版权纠纷 | 中 / 中 | 不内置版权主题；示例主题原创 CC0；导入/导出提示授权；建立投诉下架流程 |
| macOS Overlay 延迟/权限/崩溃残留 | 中 / 中 | 默认关闭；仅 CGS 失败时可选；RAII + 信号处理 + helper 看门狗；无法可靠隐藏系统指针则不启用 |
| egui 中文显示、输入法、可访问性不足 | 中 / 中 | 内置 Noto Sans SC 子集；测试中文输入与快捷键；启用 AccessKit；高对比度回归 |
| wgpu 在旧 GPU/Linux 上初始化失败 | 中 / 中 | 自动回退 `glow`；提供 `--renderer=glow`；发布前覆盖 Intel/AMD/NVIDIA 与软件渲染环境 |
| helper 权限/IPC 安全漏洞 | 低 / 高 | 用户级、最小权限；peer 凭据校验；消息大小限制；只接受固定命令；签名与安全审计 |
| 排期延误（macOS 兼容/签名/公证） | 中 / 中 | M0 先验证高风险项；发布门槛允许 macOS 按已验证版本交付；预留 1–2 周缓冲 |
| Flatpak/Snap 应用看不到主题 | 中 / 低 | 文档说明；不修改沙盒；优先 AppImage/deb/rpm 分发；必要时提供手动复制指引 |

---

## 14. 成功指标

v1 默认不联网，以下指标通过**可选遥测**与用户反馈收集；未开启遥测时只统计本地匿名汇总（不上传）。

| 指标 | 目标 |
| --- | --- |
| 首次应用到成功耗时 | ≤ 3 分钟（中位数） |
| 应用成功率（按声明支持矩阵） | ≥ 99% |
| 恢复成功率 | 100% |
| 主题导入成功率（合法输入） | ≥ 98% |
| 崩溃自由会话 | ≥ 99.5% |
| macOS 探测失败后的“假成功”次数 | 0（读回校验必须拦截） |
| 新 OS 版本发布后兼容性响应 | 2 周内给出支持状态/补丁计划 |
| 用户反馈中“不知道是否生效”的比例 | < 5% |

---

## 15. 开放问题与决策记录

| 编号 | 问题 | 当前建议 | 需要谁决策 / 何时 |
| --- | --- | --- | --- |
| Q-01 | 产品正式名称与品牌 | 暂用 PointerForge / 指针工坊 | 产品负责人，M0 前 |
| Q-02 | 开源许可证 | 代码 MIT/Apache-2.0 双许可；示例主题 CC0 | 项目负责人，M0 前 |
| Q-03 | macOS 主后端是否确定为 CGS 私有 API | M0 在目标 macOS 版本上验证后确认；保留 Overlay 实验性兜底 | 技术负责人 + 法务，M0 评审 |
| Q-04 | 是否提供 Mac App Store 版本 | 不提供；仅 Developer ID 直接分发 | 产品负责人，M0 前 |
| Q-05 | v1 编辑器深度 | 基础编辑（素材/热点/尺寸/帧间隔）；不做矢量绘图/时间轴特效 | 产品负责人，M1 前 |
| Q-06 | 在线主题市场/云同步时间 | v1 不做；v1.1 后评估 | 产品负责人，v1 发布后 |
| Q-07 | 遥测与更新检查 | 默认关闭；显式开启；只收集平台/后端/结果码 | 产品 + 隐私评审，M3 前 |
| Q-08 | 最低系统版本 | Windows 10 22H2 尽力；macOS 14+ 尽力、26/27 重点；Linux 以 Ubuntu 24.04/26.04 为基线 | 技术负责人，M0 评审 |
| Q-09 | 是否支持 Flatpak 分发 | v1 不做 Flatpak 版应用自身；优先 AppImage/deb/rpm | 技术负责人，M3 前 |
| Q-10 | Windows 11 辅助功能指针颜色与自定义方案交互 | M0 实测；若冲突，UI 提示并让用户选择，不静默覆盖 | 技术负责人，M0 评审 |
| Q-11 | 主题包扩展名 | `.pforge`（ZIP 容器）；同时允许导入 `.zip` 并校验内容 | 技术负责人，M0 前 |
| Q-12 | 是否内置示例主题 | 内置 1–2 套原创 CC0 主题，用于首次体验 | 设计负责人，M2 前 |

---

## 附录 A：`.pforge` manifest 示例（v1）

```json
{
  "schema_version": 1,
  "id": "com.pointerforge.aurora",
  "name": "Aurora Glass",
  "version": "1.0.0",
  "author": "PointerForge Team",
  "license": "CC0-1.0",
  "description": "Original sample cursor theme for PointerForge.",
  "canvas": {
    "base_size": 32,
    "sizes": [24, 32, 48, 64, 96]
  },
  "roles": {
    "arrow": {
      "variants": [
        {
          "size_px": 32,
          "scale": 1.0,
          "hotspot": [4, 4],
          "frames": [
            { "file": "assets/arrow/32/0.png", "delay_ms": 0 }
          ]
        },
        {
          "size_px": 64,
          "scale": 2.0,
          "hotspot": [8, 8],
          "frames": [
            { "file": "assets/arrow/64/0.png", "delay_ms": 0 }
          ]
        }
      ]
    },
    "busy": {
      "variants": [
        {
          "size_px": 32,
          "scale": 1.0,
          "hotspot": [16, 16],
          "frames": [
            { "file": "assets/busy/32/0.png", "delay_ms": 80 },
            { "file": "assets/busy/32/1.png", "delay_ms": 80 },
            { "file": "assets/busy/32/2.png", "delay_ms": 80 }
          ]
        }
      ]
    }
  },
  "platform_overrides": {
    "macos": {
      "min_major": 26,
      "role_aliases": {
        "arrow": ["ArrowS", "ArrowCtx"],
        "text": ["IBeamS"]
      }
    }
  }
}
```

**说明：**

- `platform_overrides` 只做“补充别名/版本约束”，不覆盖核心角色语义；实际 key 仍由平台 key 表校验。
- 示例只展示两个角色；完整主题应覆盖需要自定义的角色，未覆盖角色保持系统默认。
- `checksums.json` 示例：`{ "manifest.json": "<sha256>", "assets/arrow/32/0.png": "<sha256>" }`。

---

## 附录 B：参考资料

- egui / eframe 仓库与文档：<https://github.com/emilk/egui>
- `rfd`（Rusty File Dialog）：<https://github.com/PolyMeilex/rfd>
- Windows `SystemParametersInfoW`：<https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-systemparametersinfow>
- Windows 光标方案注册表实践参考：<https://thebitguru.com/articles/programmatically-changing-windows-mouse-cursors/3>
- Mousecape（macOS 光标管理，私有 CoreGraphics API 与 helper 机制）：<https://github.com/alexzielenski/Mousecape>
- Mousecape macOS 26/27 光标 key 兼容性讨论：<https://github.com/alexzielenski/Mousecape/issues/287>
- Xcursor 主题与桌面环境设置（Arch Wiki）：<https://wiki.archlinux.org/title/Cursor_themes>
- Xcursor 格式与 SVG 光标背景：<https://blog.vladzahorodnii.com/2024/10/06/svg-cursors-everything-that-you-need-to-know-about-them/>
- KDE `plasma-apply-cursortheme` 源码：<https://lxr.kde.org/source/plasma/plasma-workspace/kcms/cursortheme/plasma-apply-cursortheme.cpp>
- KDE Wayland 光标尺寸说明：<https://blogs.kde.org/2024/10/09/cursor-size-problems-in-wayland-explained/>

---

> **评审建议：** 先评审第 0、3、9、13 节（范围、平台边界、macOS 后端、风险），确认后再冻结 `.pforge` v1 与 M0 技术预研范围。
