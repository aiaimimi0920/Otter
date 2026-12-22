integration-acknowledge = 知道了
pin-ai-title = AI 图像编辑 · 本机 Loom
pin-tab-settings = 常用
pin-tab-layers = 图层
pin-tab-node = 节点
pin-node-port-in = 入
pin-node-port-out = 出
pin-node-bool-on = 开
pin-node-bool-off = 关
pin-node-eye-shown = 在端点界面显示（点击隐藏）
pin-node-eye-hidden = 已在端点界面隐藏（点击显示）
pin-scene-root = 钉图
pin-layer-detach = 拆出
pin-layer-merge = 合并
pin-layer-delete = 删除
pin-layer-menu-detach = 拆出为钉图
pin-layer-menu-copy = 复制到钉图
pin-layer-menu-merge = 合并图层
pin-layer-menu-merge-all = 合并所有图层
pin-layer-menu-delete = 删除图层
pin-layer-menu-unlink = 解除源链接
pin-layer-merged = 合并图层
pin-layer-base = 原图
pin-layer-source-link = 源链接
pin-layer-imported = 导入的图像
pin-layer-background = 生成的背景
pin-layer-conflict = 钉图或目标已改变，未应用操作。如需撤销移层，请先撤销两张钉图后续的修改。
pin-layer-boundary = 每张钉图至少保留一层。拖出最后一层时，请按住 Ctrl 复制。
pin-layer-clipped = 部分图层内容超出画布。请先移回画布内，或按住 Ctrl 拖动以复制画布内的部分。
pin-layer-empty = 此处没有可见像素，请选择可见图层或其他区域。
pin-layer-overlay = 这张分层钉图还有裁剪或标注。请先撤销覆盖操作再移动图层，或将可见画面复制为新钉图。
pin-layer-recycle-menu = 无法回收图层 · 保存会话后按 Esc 关闭
pin-layer-recycle-blocked = 回收站无法保留可编辑图层。这张钉图仍然打开，请先保存可编辑会话再关闭。
pin-ai-mode = 选择操作
pin-ai-edit = 自由修改 · 全图
pin-ai-mask = 精确修改 · 仅选区
pin-ai-reference = 多图融合 · 自由修改
pin-ai-extract = 提取对象为新钉图
pin-ai-layers = 拆分图层
pin-ai-fill = 移出并补背景
pin-ai-prompt = 指令 · 可指定参考 1、参考 2…
pin-ai-main = 主图
pin-ai-ref = 参考
pin-ai-add = 添加参考
pin-ai-pick = 点选钉图
pin-ai-picking = 单击另一张可见钉图添加为参考，右键取消点选。不会读取桌面。
pin-ai-up = 上移
pin-ai-remove = 移除
pin-ai-back = 返回
pin-ai-new = 采用为新钉图
pin-ai-review = 逐图复核
pin-ai-send = 确认发送…
pin-ai-next = 已复核，下一张
pin-ai-compare = A/B 对比
pin-ai-blink = 闪烁对比
pin-ai-stop-blink = 停止闪烁
pin-ai-layer-only = 单层仅在左侧预览，钉图显示原图。切换至“修改后”查看整体。
pin-ai-before = 修改前
pin-ai-after = 修改后
pin-ai-layer = 图层
pin-ai-adopt = 采用结果
pin-ai-settings = 配置指引
pin-ai-risk = 试验功能 · 可能联网并产生费用
pin-ai-configure = 打开 Loom → 设置 → AI 模型 → Otter 图像。配置 API 网关与模型，单独授权本机 Otter 图像访问并勾选所需操作。配置完成后重新打开本窗口。本地图层不依赖 Loom。
pin-ai-choose = 请选择操作并输入指令。仅“精确修改”使用选区。
pin-ai-text-limit = 请填写指令，不超过 4096 个 UTF-8 字节。
pin-ai-ref-invalid = 请选择未添加的有效钉图，且不能超过引用上限。
pin-ai-ref-required = 参考图仅用于“多图融合”或“精确修改”；多图融合至少需要一张参考图。
pin-ai-offline = 本机 Loom 图像服务不可用，请查看配置指引。
pin-ai-denied = 图像权限或模型不可用，请查看配置指引。
pin-ai-sensitive = 检测到敏感信息。请先遮盖原图或修改指令，重新发起。
pin-ai-invalid = 任务或结果校验不通过，未采用。
pin-ai-limit = 图像、引用数或内存超过上限，请尝试较小的图片。
pin-ai-unknown = 任务状态未知，未重复提交。请在 Loom 中核实。
pin-ai-stopped = 已停止等待，无法确认上游是否已取消。
pin-ai-timeout = 等待超时，无法确认上游是否已取消。
pin-ai-failed = 图像任务失败，未采用。请检查 Loom。
pin-ai-review-mask = 请复核整张主图与蒙版。青色为可修改区域，完整可见图像都将发送。
pin-ai-review-one = 请人工确认当前图片不含敏感信息。如有疑问，请返回或取消。
pin-ai-review-visible = 请核对图片与引用顺序。将发送所选图片的完整可见内容。
pin-ai-running = 正在等待 Loom。取消可停止等待，但上游仍可能计费。
pin-ai-generated = 背景由 AI 补全，并非真实还原。请逐层检查，取消则全部放弃。
pin-ai-ready = 正在原钉图上预览。可切换或闪烁对比，取消不改变钉图。
pin-ai-private = 已启用强制脱敏。我已逐图复核图片、选区和指令，确认不含敏感信息。
pin-ai-standard = 未启用强制脱敏。即使有蒙版，也会发送每张所选图片的完整可见内容。
pin-ai-confirm =
    确认通过本机 Loom 发送以下钉图的可见内容与指令？
    网关：{ $gateway }
    模型：{ $model }
    操作：{ $operation }
    { $images }
    指令：{ $prompt }
    { $privacy }
    模型实际支持情况尚未验证。网关可能转发至互联网并产生费用，取消不保证停止计费。
ai-bundle-copy = 复制 AI 任务包…
ai-bundle-private = 复制隐私版 AI 任务包…
ai-bundle-details = 要复制包含本地合成 PNG 路径、尺寸、批注文字和坐标、可用的有效 OCR 原文及截图信息的 JSON 吗？如已记录，应用名和窗口标题也会包含在内。批注文字可能含被遮挡的内容。此操作不上传，请只在愿意分享这些信息时粘贴。
ai-bundle-private-details = 复制包含已审核合成 PNG 路径和尺寸的本地 JSON？不包含 OCR 原文和批注详情。下方选项仅用于本次复制，不会上传图片。
integration-copy-failed = 复制失败
integration-copy-retry = 请再次点击文本重试。
integration-extension-incomplete = 扩展操作未完成
integration-extension-retry = 请检查 Loom 连接及扩展状态后重试。
integration-translation-incomplete = 翻译未完成
integration-translation-retry = 请检查识别原文、本机 Loom 的翻译能力和 AI 模型后重试。
integration-ocr-incomplete = 文字识别未完成
integration-ocr-retry = 请检查图片，并在本机 Loom 的“能力”中确认 OCR 已授权并启用。
integration-extension-capability = 扩展能力
integration-extension-view-unavailable = 扩展视图不可用
integration-extension-data-unavailable = 扩展数据不可用 · { $type }
integration-action-completed = 操作已完成
integration-tile-wait-display = Otter Tile · 等待显示器
integration-tile-draining = Otter Tile · 正在回收输出
integration-art-text-not-committed = Art文字编辑未提交
integration-art-editor-unavailable = Art文字编辑器不可用
integration-art-options-unavailable = Art选项菜单不可用
integration-art-form-not-committed = Art表单未提交
integration-art-field-unchanged = Art本地字段未修改
integration-art-slider-stale = Art滑块画面已失效；未提交
integration-art-slider-unchanged = Art本地滑块未修改
integration-art-scrollbar-incomplete = Art滚动条未完成
integration-art-scroll-incomplete = Art滚动未完成
integration-art-keyboard-field-uncommitted = Art键盘字段未提交
integration-art-keyboard-budget = Art键盘可见区域搜索预算不足
integration-art-keyboard-unavailable = Art键盘导航不可用
integration-art-keyboard-reveal-incomplete = Art键盘显露未完成
integration-art-keyboard-control-unavailable = Art键盘控件不可用
integration-art-click-uncommitted = Art点击未提交
integration-art-action = Art操作
integration-risk-low = 低
integration-risk-medium = 中
integration-risk-high = 高
integration-stop-output = 停止输出
integration-tile-started = Otter Tile · 输出已启动
integration-tile-start-failed = Otter Tile · 输出启动失败
integration-tile-approve = Otter Tile · 请在 Loom 批准设备
integration-tile-authorized = Otter Tile · 设备已授权
integration-tile-authorization-failed = Otter Tile · 设备授权失败
integration-tile-wait-authorization = Otter Tile · 等待设备授权
integration-tile-authorization-not-started = Otter Tile · 授权任务未启动
integration-request-pairing = 请求设备配对
integration-wait-approval = 等待批准
integration-renew-authorization = 续签授权
integration-start-output = 启动输出
integration-close-identification = 关闭识别 · Escape
integration-surface-activating = Surface 正在激活
integration-surface-inactive = Surface 窗口已停用
integration-surface-closed-pending = Surface 窗口已关闭，附件状态待处理
integration-attachment-retained = 附件已有持有记录，保留重复挂载结果
integration-mount-unconfirmed = 挂载结果未确认，保留恢复证据
integration-javascript-expired = JS 资源或凭据已过期
integration-run-capability = 运行所选能力
integration-refresh-live-projections = 刷新 Live 投射
integration-collaboration-not-established = 未建立协作
integration-refresh-targets = 刷新投送目标
integration-cancel-group-stop = 取消未受理的组停止
integration-cancel-send = 取消当前发送
integration-share-invitation = 分享邀请
integration-stopping-suffix = { " · 停止中" }
integration-retry-invitation = 重试原投送邀请
integration-same-loom = 同一 Loom
integration-offline-unavailable = 离线不可用
integration-automatic = 自动
integration-receive = 接收
integration-delivery-targets = 投送目标
integration-offline-directory-partial = { " · 离线目录不完整" }
integration-offline-directory-busy = { " · 离线目录忙" }
integration-offline-directory-unavailable = { " · 离线目录不可用" }
integration-saved = 已保存
integration-unresolved = 未结
integration-retry-presentation-receipt = 重试呈现回执
integration-retry-presentation = 重试呈现
integration-detach-delivery = 解除投送绑定
integration-saving-receive-policy = 正在保存接收策略…
integration-pause = 暂停
integration-reject = 拒绝
integration-refresh-inbox = 刷新投送收件箱
integration-offline-prefix = { "离线 · " }
integration-restore-accepted = 恢复已接受投送
integration-reject-delivery = 拒绝投送
integration-enable-source-edits = 启用 / 恢复源端协作标注
integration-submit-edits = 提交 / 重试协作修改
integration-one-way = 单向数据
integration-two-way = 双向数据
integration-keep-local-edits = 保留本地协作修改
integration-use-remote-edits = 采用远端协作标注
integration-cancel-edit-submit = 取消当前协作提交
integration-restore-readonly = 只读恢复已接受的投送
integration-accept-this-delivery = 接受此投送
integration-accept-delivery = 接受投送
integration-join-viewer = 加入远程观看…
integration-stopping = 停止中
integration-viewing = 观看中
integration-joining = 加入中
integration-refresh-remote-sessions = 刷新远程会话目录
integration-open-art-preview = 打开 Art（原生预览）…
integration-confirm-surface-actions = 处理待确认的 Surface 操作…
integration-resume-surface-batch = 继续 Surface 批次的剩余操作
integration-no-loom = Loom：未选择服务
integration-choose-loom = 选择 Loom 服务…
integration-submit-pairing = 提交设备配对
integration-wait-admin = 等待管理员批准
integration-get-renew-session = 获取 / 续签授权会话
integration-cancel-clear-session = 取消请求并清除本地会话
integration-read-recovery = 读取 Surface 恢复记录…
integration-remount-candidate = 重新挂载恢复候选…
integration-query-recovery = 查询恢复
integration-query-closed-surface = 查询已关闭的 Surface
integration-unknown-art = 未知 Art
integration-recover-surface = 恢复 Surface
integration-read-recovery-title = 读取 Surface 恢复记录
integration-configure-trigger = 配置触发条件
integration-trigger-pending = 配置触发条件（提交中）
integration-trigger-confirmed = 配置触发条件（已确认）
integration-trigger-rejected = 配置触发条件（已拒绝，可重试）
integration-trigger-unknown = 配置触发条件（结果未知，请重新加入）
integration-add-trigger = 新增触发条件
integration-view-observations = 查看观察与触发记录
integration-view-observations-failed = 查看观察与触发记录（打开失败，可重试）
integration-configure-art-trigger = 启用或修改 Art 自动触发…
integration-stop-art-trigger = 停止 Art 自动触发
integration-acquire-remote-control = 获取远程控制权
integration-release-remote-control = 释放远程控制权
integration-remote-reconnecting = Otter 远程观看 · 重连中
integration-remote-controlling = Otter 远程观看 · 控制中
integration-remote-acquiring = Otter 远程观看 · 获取控制权中
integration-remote-control-failed = Otter 远程观看 · 控制失败
integration-remote-viewer = Otter 远程观看
integration-observations-title = Otter · 观察与触发记录
integration-truncated = …[已截断]
integration-unknown = 未知
integration-detected = 已检测
integration-observing = 观察中
integration-stable = 稳定
integration-triggered = 已触发
integration-stale = 过期
integration-error = 错误
integration-application-adapter = 应用适配器
integration-vision = 视觉
integration-exact = 精确
integration-unsupported = 不支持
integration-observations-heading = [观察]
integration-trigger-registry-heading = [触发注册 · 最近确认快照]
integration-enabled = 启用
integration-disabled = 禁用
integration-dispatching = 派发中
integration-skipped = 已跳过
integration-failed = 失败
integration-live-control-unavailable = Otter Live · 控制不可用
integration-live-hook-missing = 缺少 Live 控制组件。请将 Otter 完整解压到新目录，再从新目录启动。
integration-live-hook-unreadable = 无法加载 Live 控制组件。请将 Otter 完整解压到新目录，再从新目录启动。
integration-live-hook-mismatch = Live 控制组件与当前版本不匹配。请将同一份 Otter 包完整解压到新目录，再从新目录启动。
integration-live-controlling = Otter Live · 控制中
integration-live-enabling = Otter Live · 启用中
integration-stop-source-control = 停止控制源窗口
integration-source-control-pending = 控制源窗口（启用中）
integration-source-control-failed = 控制源窗口（上次失败，可重试）
integration-control-source = 控制源窗口
integration-live-source-closed = Live 源已关闭
integration-window-region-no-observation = 窗口选区不共享整窗观察
integration-source-not-window = 此来源不是窗口
integration-live-no-frame = Live 尚无可发布帧
integration-source-control-busy = 来源不支持远程控制，或已有控制正在执行/回收
integration-project-live = 投射 Live 到设备…
integration-publish-live = 发布 Live 到 Loom
integration-publish-live-control = 发布 Live 并允许远程控制
integration-stop-live-publication = 停止 Live 发布
integration-publish-live-observation = 发布 Live 并共享窗口观察
integration-live-publishing = Live 正在发布…
integration-live-published = Live 已发布
integration-live-reconnecting = Live 重连中…
integration-live-publication-stopping = Live 正在停止发布…
integration-publication-failed = 发布失败（可重试）
integration-publication-unconfirmed = 发布已停，服务器关闭未确认
integration-disconnect-live = 断开 Live 连线…
integration-create-live-link = 从 Live 创建连线…
integration-refresh-live-links = 刷新连线快照并通知下游
integration-stop-live-keep-frame = 停止 Live 并保留当前画面
integration-close-live-recycle = 关闭 Live 并移入回收站
integration-discard-live = 放弃 Live（不保留画面）
integration-groups = 分组
integration-create-group = 创建分组…
integration-remove-from-group = 移出当前分组
integration-rename-group = 重命名当前分组…
integration-add-art = 添加 Art…	Shift+1
integration-no-capabilities = 没有可用节点能力
integration-choose-capability = 选择节点能力
integration-parameter-init-failed = 能力参数初始化失败
integration-invalid-parameters = 参数无效、包含非公共字段或超过容量限制
integration-advanced-parameters = 高级参数（JSON）…
integration-enable-parameter = 启用参数
integration-disable-parameter = 禁用参数
integration-clear-image = 清空图片
integration-restore-default = 恢复默认值
integration-edit-parameters = 编辑参数
integration-loading-capabilities = 正在加载节点能力…
integration-capabilities-load-failed = 节点能力加载失败
integration-capabilities-not-loaded = 节点能力尚未加载
integration-load-capabilities = 加载节点能力
integration-art-queued = Art 服务已排队
integration-art-running = Art 服务执行中
integration-art-complete = Art 服务完成
integration-art-failed = Art 服务失败
integration-art-cancelled = Art 服务已取消
integration-art-ready = Art 就绪
integration-art-output-notification-failed = 无法准备 Art 输出通知
integration-art-output-uncommitted = Art 正式输出未提交：目标节点或结果身份已变化
integration-art-target-closed = Art 目标已关闭
integration-art-host-type-changed = Art 宿主类型已变化
integration-art-host-identity-changed = Art 宿主身份已变化
integration-art-port-proof-missing = Art 服务缺少已保存端口的签名证明
integration-art-visibility-proof-missing = Art 服务缺少已保存显隐的签名证明
integration-art-port-proof-invalid = Art 端口证明无效
integration-art-input-conflict = Art 旧默认输入与自定义输入冲突，原连接已保留
integration-art-input-link-invalid = Art 自定义输入连接无效
integration-art-host-closed-locked = Art 宿主已关闭或锁定
integration-art-busy = Art 正在执行或回收，请稍后再试
integration-art-state-retain-failed = 无法保留 Art 状态
integration-art-workspace-id-failed = 无法创建 Art 工作区身份
integration-art-instance-id-failed = 无法创建 Art 实例身份
integration-art-start-rejected = Art 未启动：请检查设备授权、签发者信任和配置
integration-art-view-stopped = Art 视图已停止
integration-art-stopped = Art 已停止
integration-art-prepare-failed = Art 描述或准备失败
integration-art-host-preparation-stale = Art 宿主已变化，旧准备已丢弃
integration-art-image-preparation-stale = Art 图片来源已变化，旧准备已丢弃
integration-art-view-create-failed = 无法建立 Art 本地视图
integration-art-host-create-failed = 无法创建 Art 宿主或启动执行线程
integration-art-image-not-ready = Art 图片输入尚未就绪
integration-art-image-budget = Art 图片准备超过预算或正在回收
integration-art-image-prepare-failed = Art 图片输入准备失败
integration-art-image-cancelled = Art 图片准备已取消
integration-art-image-proof-failed = 无法保留 Art 图片凭证
integration-art-image-not-local-png = Art 图片输入不是已准备的本地 PNG
integration-art-image-channel-budget = Art 图片资源超过本地通道预算
integration-art-input-graph-invalid = Art 输入图无效
integration-art-input-id-failed = 无法保留 Art 输入身份
integration-art-input-link-failed = 无法保留 Art 输入连接
integration-art-confirm-title = Otter · Art 服务确认
integration-allow-once = 允许本次
integration-watch-live-projection = 观看 Live 投射…
integration-surface-not-open = Surface 未打开：{ $reason }
integration-surface-action-incomplete = Surface 操作未完成：{ $error }
integration-surface-image-incomplete = Surface 图片未完成：{ $error }
integration-surface-open-count = 已打开 { $count } 个 Surface 窗口
integration-lifecycle-incomplete = 生命周期操作未完成：{ $error }
integration-surface-scene-rejected = Surface 场景未接纳：{ $error }
integration-image-install-failed = 图片安装失败：{ $error }
integration-image-request-invalid = 图片请求无效：{ $error }
integration-javascript-settlement-failed = JavaScript 结算失败：{ $error }
integration-javascript-ended = JavaScript 执行已结束：{ $error }
integration-javascript-frame-rejected = JavaScript 帧未接纳：{ $error }
integration-attachment-stop-not-started = 附件停止未开始：{ $error }
integration-attachment-stop-incomplete = 附件停止未完成：{ $error }
integration-host-capability-invalid = 宿主能力无效：{ $error }
integration-window-observation-unavailable = 窗口观察不可用：{ $error }
integration-publication-source-invalid = 发布来源无效：{ $error }
integration-live-subscription-failed = Live 订阅失败：{ $error }
integration-review-action = 审阅：{ $action }
integration-cancel-action = 取消：{ $action }
integration-art-progress = Art 服务执行中 { $percent }%
integration-capability-count = { $count } 个能力
integration-linked-parameter = { $label }：{ $preview }（连线）
integration-choose-parameter-file = { $label }：选择文件…
integration-clear-parameter-color = { $label }：清空颜色
integration-edit-trigger = 编辑触发：{ $id }
integration-disable-trigger = 禁用触发：{ $id }
integration-stop-delivery =
    { $stopping ->
        [yes] 停止投送：{ $name } · 停止中
       *[no] 停止投送：{ $name }
    }
integration-offline-peer = 离线互信 · { $name }
integration-send-group = 发送组：{ $name } · { $count } 项 · { $unavailable } 不可用
integration-stop-group = 停止组：{ $name }
integration-target-count = 投送目标：{ $count } 项{ $suffix }
integration-detach-delivery-label =
    { $saved ->
        [yes] 解除已保存投送绑定：{ $id }
       *[no] 解除未结投送绑定：{ $id }
    }
integration-detach-delivery-confirm =
    解除此投送的远端绑定？此操作不能恢复，本地图片保留。
    服务：{ $origin }
    投送：{ $id }
integration-accept-delivery-label =
    { $offline ->
        [yes] 接受离线投送：{ $name }{ $suffix } · { $id }
       *[no] 接受投送：{ $name }{ $suffix } · { $id }
    }
integration-accept-delivery-confirm =
    { $accepted ->
        [yes] 只读恢复已接受的投送并保存到当前工作区？
       *[no] 接受此投送并保存到当前工作区？
    }
    来源：{ $source }
    服务：{ $origin }
    投送：{ $id }
integration-authorization-action-failed = 授权操作失败：{ $error }
integration-remount-confirm =
    重新挂载此候选？
    服务：{ $origin }
    Art：{ $art }
    节点：{ $node }
    附件：{ $attachment }

    此操作会联系服务端，不会重新创建 Art。
integration-tile-identification =
    Otter · 物理显示输出

    { $name }
    { $width } × { $height } 像素

    设备：{ $device }
    输出：{ $output }

    { $seconds } 秒后关闭
integration-stop-viewing = 停止观看：{ $name } · { $status }
integration-display-limit = …已达显示上限
integration-await-observation = 等待已授权观察快照
integration-observation-summary = 观察：{ $summary } · { $count } 项 · 触发注册 { $registrations } 项
integration-observation-timing = { "  " }采样 { $sample } ms · 稳定起点 { $stable }
integration-observation-value = { "  " }值：{ $value }
integration-observation-reason = { "  " }原因：{ $reason }
integration-observation-condition = { "  " }{ $operator } { $operand } · 稳定 { $stable } ms · 最低置信度 { $confidence }
integration-observation-target = { "  " }目标：{ $instance } / { $attachment } / { $node } / { $event } / { $action }
integration-observation-audits = [触发记录 · 最近 { $recent } / { $count } 项]
integration-observation-request = { "  " }请求：{ $request }
