# spec/store-contract.md — store 自有数据持久化行为契约

> 源码映射：`src-tauri/src/store/`（见 pipeline.config.yaml `spec_mapping`）
> 本模块行为变更时，须同步更新本文件（/facai-contract）。

## 行为契约清单

| 标识符 | 描述 |
|-------|------|
| （待实现后登记） | ORM + SQLite，仅持久化项目自有数据（用户配置、习惯）；禁止写入用户分析数据 |
