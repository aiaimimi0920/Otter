# Otter 空间式 AI 图像工作流与标注双角色语义规范

本文档记录 Otter 钉图空间式 AI 图像工作流（`Alt+E` 面板、悬浮胶囊、多源空间引用、流程润色与校对）以及**标注双角色工程语义（图形本体 vs 控制符号）**的现行架构、契约边界与日常回归调优指南。基础分层钉图背景与跨仓里程碑见[分层钉图开发计划](AI_LAYERED_PINS_PLAN.zh-CN.md)，模块总表见[代码归属](CODE_ORGANIZATION.md)。

---

## 1. 跨仓职责与通用网关边界

调用链固定为：**Otter → Loom 本地受控桥接 → 任意 OpenAI / NewAPI 兼容网关 → 上游多模态/图像模型**。

| 层级 | 职责边界 | 严禁事项 |
| --- | --- | --- |
| **Otter** | 本地 Godot 节点树图层、双平面采集（`clean_base` / `composited_guide`）、结构化场景清单（`SceneManifest`）、七类标注工程语义提示词、1K 整数网格对齐、输出契约校验与二阶段校对、原位 A/B 审批、消费型标注清理与单步 `Ctrl+Z` 撤销 | 不存储供应商 API Key，不直连公网模型，不把未确认的候选像素写入正式文档 |
| **Loom** | 保管网关地址与密钥，规范化 Base URL（兼容根域名、反代子路径及末尾 `/v1`），将规划/核验请求转发至标准 `POST <prefix>/v1/chat/completions`，将图像编辑请求编码为标准 RFC 7578 `multipart/form-data` 转发至 `POST <prefix>/v1/images/edits` | 不绑定私有 `/v1/ai/*` 上游路径，不阻断第三方兼容网关（如 NewAPI）接入 |
| **Gateway** | 提供标准 OpenAI 兼容端点（`/v1/models`、`/v1/chat/completions`、`/v1/images/generations`、`/v1/images/edits`），仅负责供应商协议转换、鉴权与计费 | **零业务提示词耦合**：不在网关内硬编码 Otter 专属拆层/修图提示词或私有 JSON 协议 |

---

## 2. 空间式 AI 交互模型

### 2.1 入口与顶部纯图标开关（`Alt+E`）
按下 `Alt+E` 在钉图底部展开纯图标 AI 面板（采用方案 B 方形角标指示灯区分“开关型切换按钮”与“点击型触发按钮”）：

1. **自动 AI 提示**：开启后，创建、点选或多选画布控件（或点击钉图本体）时，目标右下角浮现圆形 `✦` AI 提示球（辅助层级、数秒未交互自动渐隐、切换目标瞬时消失、**绝不进入导出图像**）。
2. **AI 编辑框在钉图上显示**：
   - 开启：点击 `✦` 在目标控件处就地炸开实底深色（`#181e29`）精简胶囊对话框，可超出钉图窗口边界，回车直接提交（`Shift+Enter` 换行）。
   - 关闭：点击 `✦` 直接在底部 AI 面板任务列表中新建内联编辑条目集中输入。
3. **流程润色**：
   - 开启（默认）：先调用文本多模态模型（如 `gpt-6.3-astra`）结合双平面图与 `SceneManifest` 同时完成两件事——**① 润色生成图像大模型易懂的具象视觉提示词**、**② 产出结构化后处理与清理契约 JSON**；图像返回后再做多模态视觉合规核验，不达标时最多自动修正重试 1 次。
   - 关闭：提示词直发图像模型（仍走本地确定性预设契约与 `direct_fallback` 控制符号兜底）。
4. **批次发送**：
   - 关闭（直接发送）：回车立即后台执行当前任务，主动作槽位隐藏。
   - 开启（队列模式）：回车将任务加入底部列表排队，主动作槽位显现 **「一键发送」**；点击后对可安全合并的闭合选区任务智能编组发送，对非闭合无蒙版任务独立执行以保证后续逐条审批可独立撤回。
5. **额外展开**：
   - 开启：结果生成后自动在旁侧创建**新钉图**并挂载 **A/B 对比节点**，原钉图保持不变。
   - 关闭（原位审批模式）：结果返回后直接在原钉图上方覆盖**原位 A/B 滑动对比层**，列表中每条任务进入 `✓ 批准 / ✕ 不批` 可切换审批态，主动作槽位变为 **「✓ 一键应用」**；点击「一键应用」后仅将已批准结果与对应标注清理原子落盘，并清空已完成任务列表（全部设「不批」后点「一键应用」则不改原图直接清空收起）。

### 2.2 多源空间引用与单一互斥预设流程
- **`+` 空间拾取菜单**：支持 **添加钉图**（鼠标特殊拾取模式，支持按住 `Ctrl` 跨钉图多选，松开 `Ctrl` 完成）、**添加图层**（点选目标钉图及图层，`Ctrl` 同钉图多图层归为单张合成引用，分次添加独立计序）、**添加图片**（本地文件选择器），以及预选多钉图/多图层后点 `✦` 自动带入。
- **双索引体系与黄色高亮**：每个引用同时拥有**唯一编号 `@rXXXX`（主索引，删改其它项不漂移）**与**添加次序隐式编号**（自动将用户提示词中的“第一张图 / 第三张参考图 / 图2”绑定解析为对应 `@rXXXX`）；鼠标悬停引用胶囊时，对应源钉图或图层区域呈现 `#ffd438` 黄色高亮。
- **单一互斥预设流程**：每个对话框仅允许绑定一个专属标准化流程（`自由流程 / 拆分图层 2..6 / 移出并补背景 / 提取主体 / 选区重绘`），确保输入输出规格确定、不因复合流程冲突失控。

---

## 3. 标注双角色工程语义（`图形本体 vs 控制符号`）与四层联动引擎

为解决“红框/箭头烤死进底图”、“落盘后原矢量控件仍盖在画面上重影”与“箭头包围盒蒙版截断框外目标”三大工程问题，标注语义由四层代码协同实现：

### 第一层：双平面按需分离合成（`pin_palette_source.rs` + `editor_pin_layers.rs`）
- **隐私打码硬底线（`is_privacy_redaction`）**：`Tool::Mosaic`、`Tool::Blur` 与 `solid_mask` 实心遮挡**永远不可逆烘焙进所有外发平面**，绝不因“干净底图分离”暴露遮挡下的原始像素。
- **双平面输出（`Source::compose_dual`）**：
  - 无非打码标注且无激活翻译浮层时：仅做 **1 次** WIC 合成，零额外开销。
  - 存在标注或翻译浮层时：拆出 **`clean_base`（剥离普通矢量标注与临时翻译浮层的干净底图）** 与 **`composited_guide`（完整可见标注定位图）**。

### 第二层：结构化场景工程清单（`SceneManifest` JSON，`ai_flow_scene.rs` + `pin_ai_dual_capture.rs`）
UI 线程在冻结裁剪框与旋转变换后，将所有**可见、非隐私打码**控件提取为精确像素坐标清单：
- 通用字段：`annotation_id`、`tool`、`category`、`targeted`（是否被当前任务显式选中）、`color_hex`、`filled`、`has_arrow`、`bounds: [x, y, w, h]`。
- 专项几何与文本：
  - `Arrow / Line`：`endpoints: [[tail_x, tail_y], [tip_x, tip_y]]`；
  - `Bezier / Polyline / Brush / Paintbrush / Highlighter`：均匀采样的轨迹点 `waypoints`（最多 8 点）；
  - `Serial`：序号 `serial_number` 与引线指向点 `pointer_tip`；
  - `Text`：批注文本（若与隐私打码框相交则自动剥离文本防泄漏）；
  - `Magnifier`：放大镜聚焦框与倍率 `magnifier_zoom_pct`；
  - `translation`（`文A` 悬浮翻译层激活且非 `F8` 原文窥视态）：模式及每个文本块的 `rect: [x, y, w, h]`、OCR `source_text` 与实时 `translated_text`（**优先读取用户在浮层上手动内联编辑后的覆盖译文**，同样过滤打码重叠块）。

### 第三层：七类控件工程语义矩阵与强约束规划契约（`ai_flow_semantics_prompt.rs` + `ai_flow_polish.rs`）

规划模型读取 `[clean_base, composited_guide, ...@rXXXX]` 与 `SceneManifest`，按以下七类工程语义输出严格 JSON 契约（含 `base_plane`、`include_guide_reference`、`use_mask`、`post_flow`、`consume_annotation_ids`、`consume_translation_overlay`）：

| 类别 | 涵盖控件 | 默认角色：控制符号（Control Symbol） | 显式角色：图形本体（Graphic Content） | 蒙版与自动清理策略 |
| --- | --- | --- | --- | --- |
| **1. 翻译悬浮层** | `文A` (`translation`) | 指令如“将翻译作为独立图层 / 将翻译美化 / 嵌字替换”：走 `clean_base` + 定位图，规划 **`mount_scene_layers` 双图层**（第 1 层不透明背景擦除 `source_text` 并无痕补全底纹；第 2 层 100% 透明 RGBA 仅在各 `rect` 排版 `translated_text`） | 显式要求“直接把翻译合进单张原图不拆层”时走 `replace_canvas`（仍用 `clean_base` + 精确文本替换） | `use_mask = false`；落地后 `consume_translation_overlay = true` 自动收起临时翻译浮层防重影 |
| **2. 闭合选区与高亮** | 矩形、圆角矩形、椭圆、三角形、多边形、聚光灯、荧光笔 | 标定空间修改范围（如“把红框内物体变动漫风”、“提亮聚光灯区”、“删掉荧光笔涂过的字”）：走 `clean_base` + 定位图，禁止将色框/荧光色画入成图 | 显式要求保留/美化图形本身（如“把矩形做成发光科幻边框”）：走 `composited` | 单纯框内 `replace_canvas` 开 `use_mask = true` 锁死框外像素；拆层/抠图/外溢特效设 `false`；消费并删除该标注 ID |
| **3. 指向线与轨迹线** | 直线、箭头、贝塞尔曲线、折线 | 箭头/直线 `tail -> tip` 指向目标或光照/对齐方向；曲线/折线 `waypoints` 指明物体位移路径或水流/光轨生成路径：走 `clean_base` + 定位图 | 显式要求绘制美化流程图连线/箭头图形本身：走 `composited` | **强制 `use_mask = false`**（作用区在箭头尖端或整条轨迹外，绝不被线段自身包围盒裁切）；消费并删除该线段 ID |
| **4. 自由手绘笔刷** | 画笔（`Brush`）、笔刷（`Paintbrush`） | ① **涂抹擦除/遮罩**（“把涂掉的杂物擦除补背景”）或 ② **手绘圈选/打叉指示**：走 `clean_base` + 定位图，不保留笔刷颜色 | ③ **草稿生图**（“把草稿细化成写实猫咪”）：走 `composited` 让生图模型直接就地细化草稿 | 无论草稿细化还是涂抹擦除，成图后均消费删除原始矢量笔迹，防止草稿线叠在成品上 |
| **5. 文字与序号引线** | 文字（`Text`）、序号（`Serial #1/#2`） | 序号作多目标空间锚点（“1号和2号互换”）；图上文字作就地修改批注（“按图上文字说明修改”）：读取文本为局部指令，走 `clean_base` + 定位图 | 显式要求将文字做成海报标题/火焰字/独立艺术字图层：走 `composited` 或 `mount_scene_layers` | `use_mask = false`；落地后消费删除批注文字/序号气泡（未参与指令的装饰文字予以保留） |
| **6. 局部放大镜** | 放大镜（`Magnifier`） | 指示局部超分、细节精修或微瑕修复焦点区域：走 `clean_base` + 定位图 | — | 落地后消费删除放大镜节点 |
| **7. 隐私遮挡（硬边界）** | 马赛克、模糊、实心遮挡 | 永久烘焙于 `clean_base`；绝不尝试猜测或还原遮挡下隐私信息，仅在用户明确要求修补打码块外观时自然融合底纹 | 永久保留遮挡效果 | **白名单硬拦截**：模型返回任何打码 ID 或未知 ID 均被 `sanitize_consumed_ids` 剥离，绝不可被消费移除 |

> **关闭“流程润色”时的确定性兜底（`SceneManifest::direct_fallback`）**：未开启文本模型润色时，点选闭合选区自动走 `clean_base + use_mask: true + 消费选中 ID`；点选箭头/曲线/序号/放大镜自动走 `clean_base + use_mask: false + 消费选中 ID`；激活翻译层配合拆层/移出预设自动走 `clean_base + 消费翻译浮层`。

### 第四层：客户端节点清理、审批保护与原子撤销（`pin_ai_spatial_cleanup.rs` + `editor_pin_layers.rs`）
- **防裁剪与防串扰**：仅当 `region_clipped`（实际启用硬蒙版）为真时才按选区局部羽化合成；箭头/曲线等无蒙版修改全幅合成，不裁丢框外目标。
- **拒批目标强制保护（`approved_cleanup`）**：原位 A/B 审批中，若用户将任务 B 设为 `✕ 不批`，任务 B 所指向的 `targeted_annotation_ids` 会进入保护集——即便获批任务 A 的规划结果试图顺带消费该 ID，也会被强制拦截保留；若全部任务均设为 `✕ 不批`，点击「✓ 一键应用」不写任何文档历史、原标注与翻译浮层 100% 原样保留。
- **保留未消费矢量节点与单步 `Ctrl+Z`（`Prepared::preserving_annotations_excluding`）**：原位提交新栅格图层时，仅剔除 `consume_annotation_ids`（及已烘焙进底图的隐私打码重复矢量句柄），其余未参与 AI 的矢量标注自动重映射裁剪坐标并保留在 Godot 节点树顶层继续可编辑；按一次 `Ctrl+Z` 即可原子回退栅格图层并找回被自动清理的控制标注。

---

## 4. 核心代码归属速查表

日常迭代调整时，按问题归属直接修改对应单职责模块（所有文件均受 `<= 500` 有效代码行严格门禁保护）：

| 层次 / 职责 | 所属文件 |
| --- | --- |
| 预设流程契约、`@rXXXX` 双索引解析与队列分组 | `native/src/ai_flow_contract.rs` |
| 1K 整数倍网格填充对齐、左右半幅合并与蒙版外像素还原 | `native/src/ai_flow_grid.rs` |
| 场景工程清单模型、白名单净化与无润色确定性兜底 | `native/src/ai_flow_scene.rs` |
| **七类标注双角色系统提示词与清单序列化（调优高频入口）** | `native/src/ai_flow_semantics_prompt.rs` |
| 规划/核验请求组装与严格 JSON 契约校验 | `native/src/ai_flow_polish.rs` |
| 双平面选择、定位参考图挂载、生成校验与单次修正重试管线 | `native/src/ai_flow_verify.rs` |
| UI 线程裁剪/旋转几何提取、隐私重叠过滤与实时翻译覆盖采集 | `native/src/desktop/pin_ai_dual_capture.rs` |
| WIC 干净底图与带标注定位图双平面合成 | `native/src/desktop/pin_palette_source.rs` |
| 编辑器干净底图快照与保留未消费矢量的原子图层提交 | `native/otter-runtime/src/editor_pin_layers.rs` |
| 后台任务分发、分批隔离判定与发送时的原位遮挡提示校验 | `native/src/desktop/pin_ai_spatial_exec.rs` |
| 落地路由、原位 A/B 审批合成、拒批保护、`一键应用` 与翻译浮层收起 | `native/src/desktop/pin_ai_spatial_cleanup.rs`、`native/src/desktop/pin_ai_spatial_settle.rs` |
| `Alt+E` 纯图标底部面板、`✦` 提示球、胶囊输入框、`+` 空间拾取与黄色高亮 | `native/src/desktop/pin_ai_spatial*.rs`、`pin_ai_panel_*.rs`、`pin_ai_composer_window.rs`、`pin_ai_orb_window.rs`、`pin_ai_yellow_highlight.rs`、`pin_ai_ab_overlay.rs` |
| 离线全链路契约与桌面夹具回归测试 | `native/src/ai_flow_tests.rs`、`native/src/ai_flow_semantics_tests.rs`、`native/src/desktop/pin_ai_spatial_tests.rs` |

---

## 5. 日常使用评估与回归调优手册

在日常实测中若发现某类标注或自然语言指令效果不理想，可按下表快速定界并回归制作：

### 5.1 症状定界指南
1. **模型把辅助红框/箭头画进了成图，或没理解某种新标注画法**：
   - 检查 `native/src/ai_flow_semantics_prompt.rs` 中对应类别的 `SEMANTICS` 规则与 `ai_flow_verify.rs` 中的 `Visual Locator Guide` 防照抄说明；
   - 若开启润色后二阶段核验漏放了残留框线，收紧 `ai_flow_polish.rs::verification` 的核验判据。
2. **某类控件的指向位置偏移、曲线采样点不够密、或新增了自定义标注属性未被 AI 感知**：
   - 在 `native/src/desktop/pin_ai_dual_capture.rs` 与 `native/src/ai_flow_scene.rs` 中补充对应几何字段（注意保持总规划消息 `<= 8192` 字节上限），并在 `ai_flow_semantics_tests.rs` 增加清单序列化断言。
3. **框外合理延伸效果（如投影、长箭头、跨区移动）被生硬截断**：
   - 检查规划 JSON 的 `image_request.use_mask` 是否误设为 `true`（或无润色模式下 `SceneManifest::targeted_are_pure_closed_roi` 的闭合选区分类是否过宽）。
4. **落盘后原控件多删了、少删了，或 A/B 拒批后状态不对**：
   - 检查 `ai_flow_polish.rs::parse_plan` 的消费推导规则与 `pin_ai_spatial_cleanup.rs` 中的 `approved_cleanup` / `preserving_annotations_excluding`。

### 5.2 标准回归门禁与手测包构建命令
每次调整空间 AI 或标注语义后，依次在仓库根目录执行以下定向门禁（单写者串行执行，无需跑全仓无关套件）：

```powershell
# 1. 增量格式化与严格有效代码行门禁（必须保持 >500 = 0）
cargo fmt --all --check --manifest-path native/Cargo.toml
node .\scripts\effective-code-lines.mjs --mode strict --json .\.tmp\effective-code-lines.json

# 2. 多核快速类型检查（独立 target-nightly-check，不污染主缓存）
npm run check:fast

# 3. 运行空间 AI、双角色语义、图层保留撤销与 WIC 双平面全部定向测试
cargo nextest run --locked --offline -p otter-runtime --manifest-path native/Cargo.toml --config-file native/.config/nextest.toml --no-tests=fail -E "test(/preserving_annotations|clean_base|scene_tree/)"
cargo nextest run --locked --offline --workspace --manifest-path native/Cargo.toml --config-file native/.config/nextest.toml --no-tests=fail -E "test(/ai_flow|roi_uses_clean|translation_mounts|pointer_trajectory|brush_sketch|cleanup_whitelists|direct_fallback|guide_slots|removing_only_the_guide|merged_batches|per_task_approval|loom_image|primary_slot_hides|composer_layout_shows|spatial_ai_hwnds/)"

# 4. 校验 CI slim 分层映射与空白字符检查
python -m unittest scripts/tests/test_ci_test_tier.py
git diff --check

# 5. 编译并封装内部手测包（替换 <round-tag> 为新批次目录名，保留旧包不覆盖）
$outRoot = "C:\Users\Public\Project\Release\Otter\internal-0.3.6.18-<round-tag>"
.\scripts\build-native-candidate.ps1 -OutputDirectory "$outRoot\candidate" -TargetDirectory "C:\Users\Public\Project\Release\Otter\target"
.\scripts\package-native-candidate.ps1 -CandidateDirectory "$outRoot\candidate" -OutputDirectory "$outRoot\package"
Copy-Item -Path "$outRoot\package\payload" -Destination "$outRoot\app" -Recurse
```
