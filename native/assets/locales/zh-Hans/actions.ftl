## Native action feedback. Diagnostic details and user content are passed through unchanged.
action-new-window-failed = 无法新建工作窗口。
    { $error }
action-new-pin-failed = 无法创建新贴图，原文档保留。
    { $error }
action-hotkey-failed = 无法切换 Ctrl+1 全局截图快捷键。可能已被其他程序占用。
    { $error }
action-hotkey-degraded = 全局截图快捷键（{ $shortcuts } 不可用）
action-hotkey-menu = 全局截图 / Live / 长截图录制
action-hotkey-suspended = 截图快捷键已在全屏期间暂挂
capture-loupe-keys = Tab 换格式 · Z 显隐 · W 对比
capture-loupe-boolean-keys = Tab 精调 · ⇧Tab 换格式
capture-loupe-wcag-keys = ⇧W 替换 · ⇧C 复制报告
capture-wcag-normal = 正文
capture-wcag-large = 大字/UI
capture-wcag-fail = 未达标 ✕
pin-palette-open = 提取调色板
pin-palette-close = 收起主色调色板
pin-palette-copy-css = 复制 CSS
pin-palette-pin-card = 钉为色卡
pin-palette-card-title = Otter · 主色色卡
pin-palette-card-black = 建议黑字
pin-palette-card-white = 建议白字
review-mask-prev = 上一条
review-mask-next = 下一条
review-mask-include = 遮盖此行
review-mask-key = 疑似凭证
review-mask-phone = 疑似电话号码
review-mask-email = 疑似电子邮箱
review-mask-apply = 遮盖所选行
review-mask-help = 逐行检查候选区域。选中区域将一次性实心涂黑，可整体撤销。识别可能遗漏，请在分享前检查整张图片。
review-mask-required = 已启用强制脱敏，将遮盖全部候选区域。也可取消后手动处理。请在分享前检查整张图片。
review-mask-unavailable = 无法预览或应用遮盖，请检查贴图后重试。
review-mask-status = 候选区域 { $index } / { $total } · 已选 { $selected } 处 · 本地历史仍可能保留原图。
review-mask-done = 已遮盖，尚未分享。请检查贴图，确认后再发起分享。
review-no-match = 已缓存的 OCR 文本行中未检出疑似敏感信息，仍可能有遗漏。请检查图片，必要时使用实心遮盖。
review-no-ocr = 未扫描：没有可用的 OCR 文本
capture-size-more = Z：更多
capture-size-quick = Z：更多  Q：快捷暂存
capture-size-quick-on = Z：更多  Q：快捷暂存 ✓
action-shortcut-settings = 在 Loom 中配置快捷键…
action-shortcut-settings-guide = 请将本机 Otter 连接到 Loom，在 Loom 的「设置 → Otter → 快捷键」中选择本设备并应用配置。断开连接后仍可使用上次保存的键位。
action-shortcut-import-conflict = 导入文件的快捷键与本配置不同。请通过 Loom 修改快捷键，不要通过命名文件导入。
action-privacy-import-conflict = 导入文件的强制脱敏设置与当前配置不同。请通过 Loom 修改此设置，不要通过命名文件导入。
action-open-failed = 无法打开图片，原文档未被替换。
    { $error }
action-replace-one-image = 替换图片必须恰好包含一张图片，原文档保留。
action-replace-editable = 可编辑内容不能替换当前图片。
action-replace-stale = 加载期间文档已修改，已取消替换。请重新打开图片。
action-import-failed = 无法导入图片，原文档保留。
    { $error }
action-drop-count = 一次最多拖入 32 张图片，空批次不可导入。
action-drop-path = 拖入文件的路径为空或过长。
action-drop-incomplete = 无法读取完整的拖入文件路径。
action-image-loading = 图片仍在加载，请等待完成或按 Esc 取消。
action-open-paths-invalid = 文件选择结果不完整、路径非法或超出批次限制。
action-flip-failed = 翻转未提交，原图与标注保留。
    { $error }
action-rotate-failed = 旋转未生效，原图像与标注保持不变。
    { $error }
action-erase-failed = 擦除未提交，原文档保留。
    { $error }
action-crop-failed = 裁剪未提交，原画框及效果保留。
    { $error }
action-resize-failed = 缩放未提交，原标注保留。
    { $error }
action-rasterize-failed = 栅格化未提交，原标注保留。
    { $error }
action-blur-failed = 模糊准备失败，原图和标注未修改。
    { $error }
action-text-failed = 无法开始文字输入。
action-text-draft-rejected = 文字未保存。草稿超出文本限制或可用内存预算。
action-text-draft-unavailable = 无法显示当前草稿。文字仍保留在编辑框中。
    { $error }
action-font-failed = 无法应用字体。
    { $error }
action-cache-failed = 缓存设置未修改。
    { $error }
action-copy-unavailable = 无法调度复制任务，剪贴板未修改。
action-copy-failed = 复制未完成。
    { $error }
action-paste-failed = 无法粘贴图片，原文档保留。
    { $error }
action-paste-no-image = 剪贴板中没有可用的图片。
action-paste-one-file = 替换图片只能粘贴一个文件。
action-clipboard-files-invalid = 剪贴板文件列表无效或超出 32 个文件的批次限制。
action-crop-selection = 裁剪选区
action-reset-crop = 重置裁剪
action-rasterize-selection = 栅格化选中标注
action-rasterize-all = 栅格化全部标注
action-rasterizing = 栅格化处理中…
action-receive-upstream = 接收上游图片
action-inline-text = 输入标注文本
action-zoom-preview = Otter · 缩放预览
action-serial-radius = 序号半径必须为 8–999 图像像素，原设置未修改。
action-session-unsaved = 工作区尚未安全保存，请完成操作或先退出 Otter。
action-configuration-changed = 节点配置已变化，旧准备已取消
action-hdr-unrestored = HDR（原图文件未恢复）
action-capture-unrecorded = 未记录
action-untitled-window = 无标题窗口
action-window-limit = 仅显示前 64 个窗口
action-settings-recovery-title = Otter 配置恢复
action-settings-recovery = 配置原文件缺失，已读取唯一恢复副本。
    原路径：{ $target }
    恢复副本：{ $recovery }
    文件未修改；请使用命名设置另存为，不能直接覆盖保存。
action-naming-import-failed = 命名设置未导入。
    { $error }
action-naming-save-failed = 文件与缓存设置未保存。
    { $error }
action-naming-save-warning = 文件与缓存设置已保存，但旧配置恢复文件未清理：{ $path }
    { $error }
action-naming-autosave-failed = 自动保存已停止；当前设置仍保留，请解决错误后重新开启。
    { $error }
action-naming-load-first = 请先加载配置或将设置另存为，再开启自动保存。
action-naming-recovery-save = 恢复来源必须先另存为，不能开启自动覆盖保存。
action-naming-no-source = 尚未加载配置文件，请先导入或通过 --settings 启动。
action-naming-recovery-update = 当前配置来自恢复副本，请先另存为；恢复文件不会被覆盖。
action-naming-new-file = 请选择新文件；文件与缓存设置另存为不覆盖现有文件。
action-naming-import-title = 导入命名设置（仅本次运行，不修改源文件）
action-naming-save-title = 文件与缓存设置另存为（仅创建新文件）
action-live-control-failed = Live 源窗口控制不可用。采集画面仍保留。
    { $error }
action-live-stopped = Live 已停止。
    { $error }
action-live-retain-failed = Live 画面未保留。
    { $error }
action-live-start-failed = 无法开始 Live。
    { $error }
capture-loupe-hex = HEX · 8 位 sRGB
capture-loupe-rgb = RGB · 8 位 sRGB
capture-loupe-hsl = HSL · sRGB
tray-delay = 延迟截图
tray-delay-three = 3 秒后截图
tray-delay-five = 5 秒后截图
tray-delay-cancel = 取消延迟截图
capture-countdown-badge = { $seconds }s 后截取 · { $size }
capture-countdown-freeze = { $seconds }s 后冻结
capture-last-unavailable = 上次区域不可用，请重新框选。
capture-window-unavailable = 当前没有可截取的活动窗口。
capture-countdown-cancel = 取消延迟截图

tool-auto-redact-sensitive = 自动遮盖敏感文本
review-auto-masked-count = 已自动遮盖 { $count } 处敏感文本（可点选微调或 Ctrl+Z 撤销）
review-ocr-offline = 无法识别文本，请检查 Loom 连接与 OCR 权限。
pointer-title = Otter 贴图指向引用
pointer-handle = 句柄
pointer-total = 共 { $count } 张
pointer-single = 请通过 Loom MCP 调用工具 `otter_get_visual_context`（参数 `{ $json }`）读取该贴图的完整图像、标注锚点与识别文本后回答：
pointer-many = 请通过 Loom MCP 调用工具 `otter_get_visual_context`（分别传入 `{ $json }`）获取上述贴图的完整图像、标注锚点与识别文本后回答：
pointer-failure = 未复制，请检查 Loom 连接和贴图。
pointer-not-copied = 未能将引用复制到剪贴板。
pointer-copied = 已复制，引用有效期 15 分钟。
pin-art-all = 全部 Art 目录…
pin-art-node-menu = Art 节点
pin-context-copy = 复制图像	Ctrl+C
pin-context-save = 导出与美化…	Ctrl+S
pin-save-plain = 快速保存
pin-export-done = 已保存 · { $size }
pin-export-pages = 分页已保存 · { $size }
pin-export-reveal = 打开上次保存的文件夹并选中文件
pin-export-missing = 无法定位已保存的文件
pin-flow-snapshot = 单次快照
tray-more = 更多截图
tray-history = 历史记录
tray-recent = 回收站
tray-favorites = 收藏夹
delay-freeze = 冻结后选
delay-region = 框选直截
delay-start = 开始
delay-select = 框选
tray-find = 搜索…
tray-selected = 已选 { $count } 项
tray-files = 复制文件
tray-delete = 批量删除
tray-paste = 贴回桌面
tray-restore = 批量恢复
archive-menu = 图像自动归档
archive-copy = 归档已复制的图像
archive-pin = 归档新贴图
archive-directory = 选择归档目录…
archive-select-directory = 请先选择一个已存在的本机归档目录。
archive-config-failed = 归档设置未更改：{ $error }
archive-consent = 本次运行期间，Otter 将在 { $directory } 中保存 PNG 图像，不覆盖已有文件。这些是永久文件，不是剪贴板缓存。是否开启？
archive-queue-full = 图像归档队列已满。
archive-failed = 图像归档失败：{ $error }。原操作不受影响。
paste-card-invalid = 剪贴板文本须有效，最多 65,536 个 UTF-16 单元、400 行。
paste-card-budget = 此文本卡超出了排版尺寸或图像内存上限。
edit-rect-mask = 矩形打码
edit-solid-mask = 实心遮挡
edit-solid-color = 遮挡颜色
edit-text-wrap = 文本框折行
edit-box-width = 文本框宽度
edit-box-padding = 文本框内边距
export-webp-lossless = WebP（无损）
tray-token-elevated = 当前会话：已使用管理员权限
tray-token-standard = 当前会话：未提权
tray-token-unknown = 当前会话：无法读取提权状态
loom-needs-standard-session = 如需使用 Loom 或设备投射，请退出 Otter，再双击以普通权限打开。
export-webp-lossy = WebP（有损）
export-quality-webp = WebP 画质：{ $quality } · 透明度无损保留。
export-quality-lossless = 无损编码 · 保留原有透明度。
export-quality-white = JPEG 画质：{ $quality } · 透明区域使用白色背景。
export-size-pending = 正在生成预览…
export-size-exact = 编码体积：{ $bytes } 字节
export-size-failed = 预览不可用：{ $error }
export-extension-mismatch = 文件扩展名与选择的图像格式不一致。
tool-spotlight = 聚光灯
tool-shape = 形状
tool-shape-rect = 矩形
tool-shape-round = 圆角矩形
tool-shape-ellipse = 椭圆
tool-spot-rect = 矩形聚光灯
tool-spot-round = 圆角聚光灯
tool-spot-ellipse = 椭圆聚光灯
tool-spot-density = 聚光灯遮罩浓度
tool-spot-blur = 背景虚化
tool-magnifier = 局部放大镜
tool-lens-zoom = 放大倍率
pin-image-copy-confirmed = 贴图已复制
pin-image-copy-published = 本次贴图已写入剪贴板。
pin-ai-auto-hint = 自动 AI 提示
pin-ai-on-pin-editor = AI 编辑框在贴图上显示
pin-ai-batch-mode = 批次发送
pin-ai-extra-expand = 额外展开
pin-ai-send-all = 全部发送
pin-ai-send-all-count = 全部发送 ({ $count })
pin-ai-apply-all = 一键应用
pin-ai-whole-pin = 整张贴图
pin-ai-multi-controls = 多选({ $count })
pin-ai-control-item = 控件 #{ $index }
pin-ai-layer-item = 图层 #{ $index }
pin-ai-composer-placeholder = 输入调整内容…
pin-ai-orb = 用 AI 调整
pin-ai-add-reference = 添加引用
pin-ai-reference-insert = 插入引用编号
pin-ai-reference-remove = 移除引用
pin-ai-layer-minus = 减少一层
pin-ai-layer-plus = 增加一层
pin-ai-empty-tasks = 暂无任务
pin-ai-status-queued = 待发送
pin-ai-status-running = 处理中…
pin-ai-status-expanded = 已完成
pin-ai-status-failed = 失败
pin-ai-approve-yes = 采纳
pin-ai-approve-no = 拒绝
pin-ai-task-retry = 重试
pin-ai-task-reedit = 重新编辑
pin-ai-task-remove = 移除
pin-ai-task-cancel = 取消
pin-ai-task-locate = 定位目标
pin-ai-send = 发送 (Enter)
pin-ai-queue = 加入待发队列 (Enter)
pin-ai-error-offline = Loom AI 节点未连接
pin-ai-error-denied = Loom AI 未授权或未配置
pin-ai-error-changed = Loom 配置已更改
pin-ai-error-invalid = 任务或结果无效
pin-ai-error-limit = 图像或内存超限
pin-ai-error-unknown = 状态未知，请先核对 Loom
pin-ai-error-stopped = 批次已停止等待
pin-ai-error-timeout = Loom AI 响应超时
pin-ai-error-failed = Loom AI 处理失败
pin-ai-error-source = 贴图已变更或不可用
pin-ai-error-apply = 无法应用结果
pin-ai-error-busy = 另一任务正在处理
pin-ai-error-mask = 尚未显示遮挡提示
pin-ai-error-worker = 本机图像处理失败
pin-ai-ab-before = A 原图
pin-ai-ab-after = B 预览 ({ $approved }/{ $total })
pin-ai-flow-polish = 流程润色
pin-ai-flow-default = 预设流程
pin-ai-flow-none = 自由编辑
pin-ai-flow-split = 分层拆解
pin-ai-flow-fill = 提取并补全
pin-ai-flow-extract = 抠取主体
pin-ai-flow-mask = 遮罩重绘
pin-ai-layer-count = { $count }层
pin-ai-add-pin = 添加贴图
pin-ai-add-layer = 添加图层
pin-ai-add-image = 添加图片
pin-ai-mask-send = 发送即确认遮挡
toast-open-folder = 打开目录
toast-loom-settings = Loom 设置
export-use-original = 切回原图
export-output-original = 原图
export-output-framed = 美化
action-live-layered-unavailable = 无法捕获此分层窗口
action-live-hide-denied = 无法隐藏源窗口
action-live-size-changed = 源窗口尺寸已变化
action-live-cross-monitor = 选区不能跨越多个显示器
action-live-source-closed = 来源已关闭或不可用
long-capture-covered = 选区被悬浮窗口遮挡。
long-capture-one-window = 请框选单个可滚动窗口内部。
capture-delay-busy = 截图仍被占用，已取消延迟截图。
