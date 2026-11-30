# spec/agent-contract.md — agent 智能体核心行为契约

> 源码映射：`src-tauri/src/agent/`（见 pipeline.config.yaml `spec_mapping`）
> 本模块行为变更时，须同步更新本文件（/facai-contract）。

## 行为契约清单

| 标识符 | 描述 |
|-------|------|
| `loop.react-single-loop` | 智能体仅一条 ReAct 主循环（run_loop）：思考 → 工具调用 → 观察 → 循环，直到产出最终答案；三场景差异只体现在工具集装配与系统提示词，循环代码零场景分支 |
| `loop.model-resolve` | LoopRequest 携带可选 model_id（prompt bar 逐次发送指定）：循环装配时经 store::config::get 查表解析 conf_model + conf_provider → LlmConfigDto（model/base_url/api_key/context_window/temperature），None 用 is_default 默认模型；每次发送实时查表（端侧 SQLite 免缓存） |
| `loop.event-protocol` | 循环过程以 AgentEvent 事件流输出（loopStarted / loopStep / tokenDelta / reasoningDelta / toolCallStarted / toolCallFinished / loopFinished / conversationRenamed），经 app 以 Tauri event 主题 `agent://event/{conversation_id}` 推送；终态唯一（loopFinished，reason: answer/stuck/cancelled/error） |
| `loop.stream-boundary` | 流式 assistant 文本（tokenDelta）与思维链（reasoningDelta）；tool_calls 不流式（toolCallStarted/Finished 呈现状态）；流式内容不逐 token 落库，轮次边界聚合落库（正文 + reasoning 进 message.reasoning 列，见 store `message.reasoning-column`） |
| `loop.cancel` | 取消经 CancellationToken 在轮次入口与模型流中断两处生效；取消时已聚合的流式文本与 reasoning 落库（保留上下文），终态 reason=cancelled；agent_cancel 信号式返回，不等终态 |
| `loop.guard` | 无硬性迭代上限；每 20 轮死循环检测，三信号共判（调用指纹连续重复 ≥3、观察哈希连续重复 ≥3、上下文有效增量 <256 字符，重复相同内容不计有效增量）；判定后注入修正提示词（仅内存不落库）并重置基线；连续 3 次修正无效 → 终止（reason=stuck，message 携带最近观察摘要） |
| `loop.persist-bypass` | assistant / tool 消息旁路落库：单工具失败以错误文本作观察回传模型不炸循环；落库失败仅 warn 日志不中断循环 |
| `loop.auto-title` | 会话自动命名：app 层在 run_loop 终态后调用 agent::title::auto_title（旁路小任务，失败仅 warn 不产生事件）；仅当会话标题仍为默认"新对话"时执行——天然只在首轮完整轮结束生效，命名失败时后续轮次自动重试；取首条用户消息（截 500 字符）经当前循环模型单轮非流式补全（provider::complete_once）生成标题，清洗后（首行、剥引号、20 字符截断）经 conversation::rename 落库并广播 conversationRenamed 事件 |
| `loop.scene-prompt` | 场景系统提示词每轮经 ChatRequest.system 注入，不落库；修正提示词同为控制面，不落库 |
| `loop.manifest-prompt` | 系统提示词注入项目数据目录摘要（ADR-011）：run_loop 起循环前读 manifest（.fac 未初始化容错为 None）经 prompts::manifest_summary 裁剪生成——表 ≤50 列出列 schema，>50 仅列名+行数；附只读语义与 sql_query 上限说明；无登记表不注入空段落；与 list_datasources 同一 manifest 事实源（省首轮 list 往返） |
| `tool.registry.scene-assembly` | 工具注册表按场景装配 builtin 子集：三场景均含数据接入组+分析组+ack 组（ack 三场景全注册，2026-11-19 用户决策）；Dashboard/Report 追加产物组 |
| `tool.data.registration-model` | 数据接入组 4 工具（ADR-011 注册制工具面，均为 data 公开 API 薄包装）：list_datasources 读 manifest（表+连接脱敏+脚本）；inspect_schema 按表名+namespace（缺省 origin）查登记列结构（未登记 InvalidArgs 提示先导入）；sql_query 经 data::Warehouse::read_query 只读网关（语句白名单 + LIMIT 10 000 注入 + totalMatched/truncated）；import_data 仅限 workspace 内文件（resolve 防穿越）→ import_and_register（表名由文件 stem 归一化派生，mode 缺省 replace）。入参反序列化失败统一 InvalidArgs 附原始错误供模型自纠 |
| `tool.data.warehouse-injection` | warehouse 句柄经 agent::data_gw 模块级注册表注入（等价注入机制）：shared::ToolContext 不引用 data 类型（叶子模块红线），app 层 fac_open 时 register_warehouse(workspace, Arc<Warehouse>)，数据工具按 ctx.workspace 查找，未注册 → Internal 错误提示先打开数据页；项目关闭/切换由 app 层 remove_warehouse（先 shutdown） |
| `tool.analysis.table-model` | 分析组 2 工具入参从扫描制 sourceId 改为注册制表名（ADR-011）：describe_stats / gen_chart_config 校验表已登记（manifest）后经 read_query 拉取行集合（SELECT *，受 READ_QUERY_MAX_ROWS 封顶——超大表描述统计/聚合取前 10 000 行样本，口径在工具描述说明）；describe_stats 指定列子集时校验列名存在（未知列 InvalidArgs）；data×analysis 类型镜像（ColumnDesc）与数据读写仍在工具层一次调用内完成，模型无感 |
| `tool.registry.name-clash` | 工具名全局唯一；重名时后注册者（外部来源）覆盖 builtin 并记 warn 日志 |
| `tool.registry.unknown-name` | 执行未知工具名返回 `AppError::InvalidArgs`（供循环层回传模型自纠） |
| `tool.schema-comment` | 协议出口（registry.descriptions）统一为所有工具入参 schema 注入 comment 字段（一句话说明调用动机，maxLength=20）：required 标记必填引导模型填写；执行层不校验（实际非必填，缺省不影响执行，多余字段被参数读取忽略） |
| `tool.ack.sandbox` | ack 组 4 工具（read_file/write_file/run_js/run_python）真实执行（2026-11-19 沙箱启用）：read_file 复用 data::resolve 收口（workspace 全域只读，本体上限 1MB；支持 offset/limit 范围行读取，输出首行为 `[meta] lines=N bytes=B start=S end=E truncated=BOOL`——回显文件总行数、字节数、实际切片起止行与截断标记，供模型规划分页；输出上限 2 万字符——超限按行边界截断并提示范围读取，2026-11-20）；write_file 仅限 .fac/outputs（复用 save_artifact filename 校验，回 kind=data artifact；支持 startLine/endLine 范围行替换——区间整体替换为 content，须同时提供且文件已存在，2026-11-20）；run_js/run_python 走进程内嵌入式沙箱（agent/sandbox：rquickjs/pyo3）——网络全开放（JS 注入 fetch 宿主 / Python stdlib 全量可导入），禁进程执行（CPython 审计钩子拦截 os.system/subprocess.Popen/ctypes 动态装载等，os.chdir 一并禁），文件访问限定项目路径（审计钩子 realpath 收口，读写均限、软链逃逸同拒、相对路径按 workspace 解析）；sys.path 收敛为 stdlib+venv（外部已装 site-packages 不可见）；第三方包仅限内置白名单（PyPackage 版本锁定），白名单内缺失包经 uv 自动安装（应用侧行为，非脚本能力）；JS 侧限制为结构性缺失（无模块/文件/进程 API）；结果约定顶层 `result` 变量（JSON 序列化）；超时 JS 10s（interrupt 硬中断）/Python 30s（trace 软中断，C 扩展窗口内无法打断为已知代价）；脚本执行全局互斥（CWD 进程级切换） |
