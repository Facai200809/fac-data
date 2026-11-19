# 步骤 03：store 消息服务扩展（assistant/tool 落库 + 历史载入）

> 文件：`src-tauri/src/store/service/message.rs`、`src-tauri/src/store/service/mod.rs`
> 依赖：无（可与步骤 02 并行；仅扩展既有文件）

---

## 目标

把消息写入从"仅 user"扩展为三类角色统一入口：assistant（含 tool_calls JSON）、tool（观察结果，16KB 截断）；补全量读取 `list_all` 供循环历史重建。设计文档 §4"持久化是旁路"的数据面就绪。

---

## 模块结构

```
src-tauri/src/store/service/
├── mod.rs       ← 扩展：TOOL_OBSERVE_TRUNCATE_BYTES 常量
└── message.rs   ← 扩展：append_with_role 私有归一 + 两个新公开 fn + list_all
```

---

## 核心定义

```rust
/// 工具观察结果落库截断阈值（设计文档 §3.1：16KB）
pub const TOOL_OBSERVE_TRUNCATE_BYTES: usize = 16 * 1024;

/// 追加 assistant 消息：content 允许空串（纯 tool_calls 消息）；
/// tool_calls 序列化为 JSON 数组（ToolCallDto 形状），无调用时为 None
pub async fn append_assistant_message(
    db: &DatabaseConnection,
    conversation_id: &str,
    content: &str,
    tool_calls: Option<Value>,        // serde_json::Value，来自 Vec<ToolCallDto> 序列化
) -> Result<MessageDto, AppError>;

/// 追加 tool 观察结果消息：tool_call_id 必须非空；
/// content 超 TOOL_OBSERVE_TRUNCATE_BYTES 时截断存储并置 status = truncated
/// （截断标记仅供前端与 ADR-009 压缩感知；完整内容落盘 workspace 伴随 ack 计划做）
pub async fn append_tool_message(
    db: &DatabaseConnection,
    conversation_id: &str,
    tool_call_id: &str,
    content: &str,
) -> Result<MessageDto, AppError>;

/// 全量读取会话消息（seq 升序），供循环历史重建（load_context，步骤 04）。
/// 端侧单会话消息量级可承受全量；ADR-009 压缩上线后由 checkpointer 规则收敛读取范围。
pub async fn list_all(db: &DatabaseConnection, conversation_id: &str) -> Result<Vec<MessageDto>, AppError>;
```

内部归一（重构，不改既有行为）：

```rust
// append_user_message / append_assistant_message / append_tool_message 共用私有实现：
// 1) 事务内校验会话存在 + 倒序 limit 1 查 max(seq)（复用现有 seq 分配逻辑）
// 2) role / content / tool_calls / tool_call_id / status 按入参组装
//    （tool 截断：content.as_bytes().len() > TOOL_OBSERVE_TRUNCATE_BYTES
//      → 取前阈值字节数按 UTF-8 字符边界截断，status = MESSAGE_TRUNCATED）
// 3) 插入 message + 更新 conversation.updated_at，同一事务提交
async fn append_with_role(
    db: &DatabaseConnection,
    conversation_id: &str,
    role: &str,
    content: &str,
    tool_calls: Option<Value>,
    tool_call_id: Option<String>,
) -> Result<MessageDto, AppError>;
```

---

## 调用关系

```
app::message_append ─────────▶ append_user_message ─┐
                                                    ├─▶ append_with_role（私有，事务内 seq = max+1）
agent::loop（步骤 07，旁路落库）─┬─▶ append_assistant_message ┘
                                └─▶ append_tool_message（截断判定）
agent::message::load_context（步骤 04）─▶ list_all ─▶ to_dto 逐条
```

---

## 设计要点

1. **append_with_role 归一**：三个 append 的 seq 分配 / 会话存在校验 / 事务边界完全相同（本项目"同一段代码不得复制粘贴"），差异只在字段组装；抽私有 fn 后 append_user_message 行为零变化，测试既得（步骤 03 补 assistant/tool 用例）。
2. **截断在 store 层做**：截断阈值与 message.status=truncated 是持久层契约（设计文档 §3.1），循环层不做长度判断——store 作为唯一落库收口，保证"任何写入方"（未来 ADR-009 压缩摘要等）行为一致。UTF-8 字符边界截断避免切半个多字节字符。
3. **list_all 不分页**：历史重建是循环启动的一次性读，端侧会话消息量级（数百条）全量可承受；分页游标是给前端 UI 翻页的（list_page 保持不动），两者语义不同不合并。ADR-009 上线后此函数内部改走 checkpointer 规则，签名不变。
4. **tool_call_id 非空即 Role 校验**：append_tool_message 内校验 tool_call_id 非空（AppError::InvalidArgs），防止关联断裂的观察消息入库。
