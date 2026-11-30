# spec/store-contract.md — store 自有数据持久化行为契约

> 源码映射：`src-tauri/src/store/`（见 pipeline.config.yaml `spec_mapping`）
> 本模块行为变更时，须同步更新本文件（/facai-contract）。

## 行为契约清单

| 标识符 | 描述 |
|-------|------|
| `store.persistence` | ORM + SQLite，仅持久化项目自有数据（用户配置、习惯、会话记录）；禁止写入用户分析数据 |
| `store.migration` | 建表/表结构变更唯一入口为 `store/migration/`（红线 §6），随应用启动自动执行（`store::init`），任何 command 不触发 DDL |
| `store.db` | SQLite 库文件位于 Tauri app data 目录（`facadata.sqlite3`）；连接经 `Db(Arc<DatabaseConnection>)` 以 Tauri Managed State 注入，路径含空格等字符时做百分号编码 |
| `store.service.project` | 项目 CRUD：path 全局唯一（重复返回 DuplicatePath）；name 为空时取 path 末级目录名兜底；仅开放 name 修改（path 不可改）；删除经数据库级联清理会话与消息；列表按 created_at 升序；实体不出 store 边界，对外仅 shared DTO |
| `store.service.conversation` | 会话 CRUD：创建校验项目存在（不存在返回 NotFound），model 默认 `deepseek:deepseek-chat`、status 默认 `active`、title 兜底"新对话"；列表按 updated_at 倒序；rename 更新标题（trim 非空校验，InvalidArgs），仅改 title 不动 updated_at（列表排序依据不漂移），会话不存在返回 NotFound |
| `store.service.message` | 消息追加：seq 会话内单调递增（事务内倒序取最大 seq + 1，(conversation_id, seq) 联合唯一索引兜底），追加同时更新会话 updated_at；user / assistant / tool 三类角色统一私有归一入口（append_with_role，均携带 reasoning 参数）；分页按 before_seq 游标、升序返回（默认 100 条，上限 500）；conversation 不存在返回 NotFound |
| `message.append-assistant` | append_assistant_message：content 允许空串（纯 tool_calls 消息），tool_calls 以 ToolCallDto 形状 JSON 落库，reasoning 为本轮思维链正文（None = 无）；seq 沿用事务内 max+1 规则并更新会话 updated_at |
| `message.reasoning-column` | message 表 reasoning TEXT NULL 列仅经 migration m0004（DDL 红线 §6）；assistant 轮思维链正文落库（ADR-008 循环旁路写入），历史重建随 list_all / list_page 一并返回，前端可回放渲染 |
| `message.append-tool-truncated` | append_tool_message：tool_call_id 非空校验（违规 InvalidArgs）；content 超 16KB 按 UTF-8 字符边界截断并置 status=truncated |
| `message.list-all` | list_all 全量返回会话消息（seq 升序），供循环历史重建；ADR-009 上线后内部改走 checkpointer 规则，签名不变；first_user_text 返回 seq 升序第一条 user 消息文本（无则 None，会话自动命名用） |
| `conf.provider-model-tables` | 服务商/模型配置两表一对多（migration m0003，拆分自 llm_config 单行表）：conf_provider（id/name/namespace/base_url/api_key）与 conf_model（provider_id FK 级联删除 / model_name / context_window / temperature / is_default）；应用级主库表主键一律 UUID（coding-rule §4）；(provider_id, model_name) 唯一索引防重复添加；is_active → is_default 列重命名仅经 migration m0005（模型选择权移交对话输入区，行内标记语义变为"默认模型"） |
| `conf.provider-crud` | provider::save（id = None 新建 / Some 更新，name 非空校验、空串 namespace 归一为 None = 裸模型名）；delete 级联删除其下模型；api_key 禁入日志 |
| `conf.model-crud` | model::save（id = None 新建 / Some 更新，model_name 非空 / context_window>0 / temperature∈[0,2] 校验、provider 存在性校验）；set_default 单选（事务内先清全部 is_default 再置目标 true）；get_default 返回全局唯一默认行 |
| `conf.active-assembly` | config::get(db, model_id) 组装循环有效配置：优先级 = 指定 model_id（不存在 NotFound）> is_default 默认模型 > 出厂默认（DEFAULT_MODEL / DEFAULT_CONTEXT_WINDOW，不落库）；conf_model + 所属 provider → LlmConfigDto（model = "{namespace}::{model_name}" 或裸模型名，base_url / api_key 取自 provider），每次发送查表解析（端侧 SQLite，无需内存缓存） |
| `conf.config-migration` | conf_provider / conf_model 建表仅经 migration m0003、is_active→is_default 重命名仅经 migration m0005（DDL 红线 §6）；旧 llm_config 表在 m0003 中移除 |
| `app.chat_commands` | IPC command 集合：project_list/create/update/delete、conversation_list/create/delete、message_list、message_append、agent_send、agent_cancel、llm_config_get（默认配置组装面）、conf_provider_list/save/delete、conf_model_list/save/delete/set_default、llm_models_list；project_create 负责校验 workspace 路径存在（绝对路径 + 目录）并初始化 `.fac` 数据骨架（data::ensure_skeleton，含 outputs 产物目录）；agent_send 校验会话存在并定位项目 workspace 后后台 spawn run_loop（register 占用在落库之前，重复发送 AgentBusy 且不产生第二条用户消息），入参携带可选 model_id（prompt bar 选中的 conf_model.id，None 用默认模型）；错误统一序列化为 `{code, message}`（AppError） |
| `app.datasource_commands` | 数据源 IPC command 集合（ADR-011）：fac_open（幂等：ensure_skeleton + warehouse 打开并注册进 agent::data_gw + manifest 对账落盘，返回表数/连接数）、fac_list_tables / fac_import_file（绝对路径直通、相对路径经 data::resolve）/ fac_drop_table / fac_preview_table（表名经注册校验 + 引用转义防注入）、fac_add_connection / fac_list_connections / fac_remove_connection（盐经 conf_kv::get_or_create_salt 读出派生密钥，data 禁依赖 store 故由 app 层传参）；FacManager 托管 workspace → 连接注册表缓存，warehouse 复用 agent::data_gw 注册表（fac_open 幂等不重建写 actor） |
