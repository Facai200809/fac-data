// store/service：三层会话模型的业务读写门面。
// 职责：项目 CRUD、会话 CRUD、消息追加（seq 单调递增）与分页读取；
//       出入参均为 shared::dto 类型，实体类型不出 store 边界——本目录是
//       app 层（以及未来 agent，ADR-008）可调用的唯一 store 业务面。

pub mod config;
pub mod conf_kv;
pub mod conversation;
pub mod message;
pub mod model;
pub mod project;
pub mod provider;

/// message.role 取值（ADR-006：完整持久化每轮模型输出、tool_calls 与观察结果）
pub const ROLE_SYSTEM: &str = "system";
pub const ROLE_USER: &str = "user";
pub const ROLE_ASSISTANT: &str = "assistant";
pub const ROLE_TOOL: &str = "tool";
pub const ROLE_SUMMARY: &str = "summary";

/// conversation.status 取值
pub const CONVERSATION_ACTIVE: &str = "active";
pub const CONVERSATION_ARCHIVED: &str = "archived";

/// message.status 取值
pub const MESSAGE_COMPLETE: &str = "complete";
pub const MESSAGE_TRUNCATED: &str = "truncated";

/// 会话默认模型（genai resolver 形式，一期固定默认值，UI 不可改）
pub const DEFAULT_MODEL: &str = "deepseek:deepseek-chat";

/// 分页默认条数与上限
pub const MESSAGE_PAGE_DEFAULT: u32 = 100;
pub const MESSAGE_PAGE_MAX: u32 = 500;

/// 会话默认标题
pub const DEFAULT_CONVERSATION_TITLE: &str = "新对话";

/// 上下文窗口默认值（未配置时的兜底；ADR-009 压缩阈值判定的输入）
pub const DEFAULT_CONTEXT_WINDOW: u32 = 128_000;

/// 工具观察结果落库截断阈值（设计文档 §3.1：16KB）
pub const TOOL_OBSERVE_TRUNCATE_BYTES: usize = 16 * 1024;

#[cfg(test)]
pub(crate) mod test_util {
    use sea_orm::DatabaseConnection;
    use sea_orm_migration::MigratorTrait;

    /// 建立共享缓存的内存 SQLite 并执行全部迁移，供 service 单测共用。
    /// `cache=shared` 保证迁移与业务查询落在同一内存库（连接池多连接可见）。
    pub(crate) async fn test_db() -> DatabaseConnection {
        let db = sea_orm::Database::connect("sqlite::memory:?cache=shared")
            .await
            .expect("连接内存 SQLite 失败");
        crate::store::migration::Migrator::up(&db, None)
            .await
            .expect("执行迁移失败");
        db
    }
}
