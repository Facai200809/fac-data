// app 模块：Tauri 入口 + IPC command 层（前后端唯一桥接点）
// 职责：注册所有 tauri command，把前端 IPC 请求转发给 agent / data / analysis / store / ext
// 约束：本模块可依赖所有其他模块；业务逻辑不写在这里，只做转发与 DTO 转换
