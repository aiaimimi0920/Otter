<p align="center"><img src="./native/assets/branding/otter-icon.svg" width="80" height="80" alt="Otter 截图图标"></p>
<h1 align="center">Otter</h1>
<p align="center"><strong>截下画面，留在桌面，改成你想要的样子。</strong><br>连接节点，生成效果。让桌面成为你的创作工作台。</p>
<p align="center">
  <a href="https://github.com/aiaimimi0920/Otter/releases">下载</a> ·
  <a href="./docs/README.md">文档中心</a> ·
  <a href="./docs/FEATURES.md">快捷键</a> ·
  <a href="https://github.com/aiaimimi0920/Otter/issues">反馈</a>
</p>
<p align="center">
  <a href="./LICENSE"><img src="https://img.shields.io/badge/license-MIT-36564f?style=flat-square" alt="MIT 许可证"></a>
  <img src="https://img.shields.io/badge/platform-Windows_10_%2F_11_x64-36564f?style=flat-square" alt="Windows 10 / 11 x64">
  <img src="https://img.shields.io/badge/engine-Win32_%2B_Direct2D-36564f?style=flat-square" alt="Win32 + Direct2D 原生引擎">
  <a href="https://github.com/aiaimimi0920/Otter/actions/workflows/build-otter-exe.yml"><img src="https://github.com/aiaimimi0920/Otter/actions/workflows/build-otter-exe.yml/badge.svg" alt="Build Otter EXE"></a>
</p>
<p align="center"><a href="./README.md">English</a> · 简体中文</p>

Otter 是一款免费开源的 Windows 原生桌面截图与视觉创作工作台，基于 Win32、Direct2D 与 DirectComposition 构建，零 WebView 开销。独立运行即可完成快速截图、桌面钉图、精细标注、像素测量与屏幕录制；接入 Loom 后，还能在桌面上直接串联 OCR、翻译、可视化 Art 节点流程与跨设备双向投射。

开发版：[冻结截图与原位对比、敏感信息预检、AI 批注包、实时提醒和定向投送](./docs/features/CAPTURE_REVIEW_HANDOFF.md)。普通截图仍用 `Ctrl+1`，先冻结再选区用 `Ctrl+Shift+1`。快捷键设置界面仍在 Loom。

<details open>
<summary><strong>桌面工作流预览</strong> · 展开 / 收起动画</summary>

<p align="center">
  <img src="./docs/assets/otter-workflow-demo.gif" width="860" alt="Otter 原生工作流演示：UI 控件吸附截图与放大镜取色、像素标尺、不可逆实心遮挡、60fps 实时钉图、OCR 翻译、Loom Art 节点连线与实时调色、A/B 像素级分屏对比、跨设备双向投射与 2.5 倍放大镜/引线气泡/审阅图章批注、3 倍放大镜像素级画笔修图、60fps 录屏胶囊与 AI 本地 PNG 路径协同，以及 Shift+拖放美化导出。">
</p>
<p align="center">
  <sub><a href="./docs/assets/otter-intro.mp4">▶ 观看有声高清介绍视频（MP4 · 1440×1000 · 104 秒）</a></sub>
</p>

</details>

[核心功能](#核心功能) · [快速上手](#快速上手) · [开发与历史版本](#开发与历史版本) · [参与贡献](#参与贡献)

## 核心功能

- **智能截图与屏幕录制。** 支持区域（`Ctrl+1`）、实时（`Ctrl+2`）与长截图（`Ctrl+3`）。起笔前悬停自动吸附 UI 控件边界（滚轮切换父/子层级），按 `Z` 开启像素放大镜取色，方向键逐物理像素微调选区；支持屏幕画板演示，以及最高 60 fps 的区域/窗口录屏（直存含可选系统声音的 `MP4`，或录后裁剪导出 `GIF` / 无损动态 `WebP` / `MP4`）。
- **桌面钉图工作台与像素级测量。** 将参考图常驻桌面，按 `L` 锁定位置与尺寸，按 `Ctrl+Alt+4` 恢复鼠标穿透输入，`Alt+滚轮` 调节不透明度（可选 5% 保底锁）；支持 `Alt+R` 像素与角度标尺、2–16 张钉图自适应拼接、A/B 像素级对比（擦除/闪烁/热力图），以及历史记录与收藏夹即时检索。
- **实时钉图（Live Pin）。** 用 `Ctrl+2` 将窗口或局部屏幕化为实时钉图，即使源窗口最小化或收入托盘仍可持续跟踪画面；支持 `Alt+B` 开启 60 fps 实时画板标注，并可向兼容源窗口转发交互操作。
- **丰富标注与不可逆实心脱敏。** 按 `Ctrl+E` 裁剪、擦除、修图及绘制矢量图形与贝塞尔曲线；支持自动折行文本框、三段式**引线气泡**、**审阅图章**（`✓`、`✗`、`!`、`?` 与序号 `N`）、聚光灯与局部放大镜。除模糊与马赛克外，提供物理像素级覆盖的**实心遮挡**（按住 `Alt` 起笔可直接吸附已有 OCR 文字行）。
- **离线 OCR 与自动化。** 静态钉图空闲时在本机识别[文字、二维码和条形码](./docs/features/QR_BARCODE_RECOGNITION.md)。单击文字改字，拖选后可复制或遮挡；右键点码可复制内容。按住 `Alt` 拖动钉图。Otter 运行时，可通过[命令行](./docs/architecture/overview.md#local-command-line-interface)调用常驻实例，例如 `otter.exe ocr "C:\Images\shot.png" --json`。
- **Vault 与本地 AI 协同。** 在命名设置中指定本地 Vault 目录和 Markdown 模板，右键钉图或快速访问卡片即可保存图片并复制链接。右键钉图选择**「复制扁平 PNG 路径供 AI 使用」**，默认裁掉多余纯色边缘，长边不超过 1568 像素，不上传图片，也不改变普通导出。
- **Loom 节点连线。** 连接并授权 Loom 后，还可预览导出结构化表格与 LaTeX 公式、叠加译文（`Ctrl+5` / `Alt+5`）和组装 Art 节点（`Shift+1` 添加节点，`Tab` 实时调节参数）。
- **跨设备双向投射与美化导出。** 将钉图或实时画面投射至已连接配对的 Otter 设备（亦支持二维码/链接邀请），可开启双向标注实时同步；按 `Ctrl+S` 打开美化导出工作台（背景画框、自定义渐变、显式/隐形盲水印、超长图静音扫描线智能分页切分），或按住 `Shift` 直接把钉图拖入资源管理器生成 PNG。

[**完整功能与快捷键 →**](./docs/FEATURES.md) · [截图、脱敏标注、穿透与导出细则 →](./docs/features/DESKTOP_CAPTURE_EDIT_EXPORT.md)

## 快速上手

### 1. 下载与启动

| 使用方式 | 操作步骤 |
| --- | --- |
| **独立使用**（[GitHub Releases](https://github.com/aiaimimi0920/Otter/releases)） | 下载 Windows 10/11 x64 便携版 ZIP 及配套 `.sha256` 校验文件。**完整解压整个压缩包**，保持 `otter.exe` 与 `otter_live_hover_hook.dll` 位于同一目录，双击 `otter.exe` 即可使用截图、钉图、标注、标尺、拼接、录屏与导出。*（便携版为未做 Windows 代码签名的免安装程序。）* |
| **配合 Loom 拓展**（可选） | 启动 Loom，按需安装并启用 OCR、翻译或 Art 能力包，随后[连接并授权 Otter](./docs/features/LOOM_CONNECTION.md)。 |

### 2. 常用快捷键速览

| 快捷键 | 功能说明 |
| --- | --- |
| **`Ctrl+1`** / **`Ctrl+2`** / **`Ctrl+3`** | 区域截图（悬停吸附控件，`Z` 像素放大镜取色）/ 实时钉图 / 滚动长截图 |
| **`Ctrl+E`** / **`Tab`** | 显示或隐藏编辑工具栏（`Ctrl+Z` / `Ctrl+Y` 撤销重做）/ 展开节点与钉图参数面板 |
| **`Alt+R`** / **`L`** / **`Ctrl+Alt+4`** | 像素与角度标尺测量 / 锁定钉图位置与尺寸 / 从鼠标穿透恢复钉图输入 |
| **`Ctrl+4`** / **`Ctrl+5`** · **`Alt+5`** | 复制全部文字 / 翻译或切换译文（需授权 Loom 能力） |
| **`Ctrl+Shift+T`** | 普通框选时直接贴图并请求翻译，Loom 不可用时仍保留钉图 |
| **`Shift+1`** | 打开 Loom Art 菜单，为当前钉图添加并连接处理节点 |
| **`Ctrl+S`** / **`Shift` + 拖动** | 打开美化导出与长图分页对话框（PNG / JPEG / WebP）/ 直接将 PNG 副本拖入文件夹 |

- **切换界面语言：** 右键系统托盘中的 Otter 图标，选择 **Language / 语言 → English / 简体中文**，无需重启即可生效。
- **截取管理员权限窗口：** 日常直接双击 `otter.exe` 运行。若需截取管理员窗口，先从托盘退出 Otter，再右键同一个 `otter.exe` 选择**以管理员身份运行**（仅影响当次运行，不改变开机自启；使用 Loom 与设备投射时请退出并双击恢复普通模式，详见[权限说明](./docs/features/DESKTOP_CAPTURE_EDIT_EXPORT.md#administrator-capture)）。

[**完整使用教程 →**](./docs/guide/getting-started.zh-CN.md)

## 开发与历史版本

`main` 分支为当前 Windows 原生版 Otter，构建、验证与内部打包流程见[开发指南](./docs/development/WINDOWS_NATIVE_BUILD.md)。历史 WebView 主干保存在 Git 标签 `archive/webview-main`，既有公开发行包不受影响。

## 参与贡献

欢迎反馈问题、参与翻译、改进文档或贡献代码。
你可以从[参与贡献与翻译](./docs/guide/contributing.zh-CN.md)开始，并通过[项目目录说明](./docs/architecture/overview.md#2-repository-layout)了解架构边界。
新增或移动文件前请阅读[代码组织与开发规范](./docs/development/CODE_ORGANIZATION.md)，代码提交遵循[工程贡献规范](./CONTRIBUTING.md)，提交反馈前请先搜索[已有 Issues](https://github.com/aiaimimi0920/Otter/issues)。

## 许可证

Otter 自有代码采用 [MIT 许可证](./LICENSE)，第三方依赖保留各自的[许可证与声明](./THIRD_PARTY_NOTICES.md)。
