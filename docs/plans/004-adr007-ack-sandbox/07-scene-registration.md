# 步骤 07：ack 组场景注册

> 文件：`src-tauri/src/agent/tools/mod.rs`、`src-tauri/src/agent/registry.rs`、`src-tauri/tests/agent_registry.rs`
> 依赖：[步骤 06](./06-ack-tools-execute.md)

---

## 目标

移除 ack 组「不注册进场景」的骨架期限制，ack 组 4 工具进入全部三个场景装配（用户决策：三场景全注册）。

---

## 模块结构

```
src-tauri/src/agent/
├── tools/mod.rs        ← builtin_tools(scene) 追加 ack 组
└── registry.rs         ← 注释同步（移除「ack 组不进任何场景」表述）
```

---

## 核心定义

### tools/mod.rs 装配变更

```rust
pub fn builtin_tools(scene: Scene) -> Vec<Arc<dyn Tool>> {
    let mut tools: Vec<Arc<dyn Tool>> = vec![
        // ...既有数据接入组 4 + 分析组 2 不动...
        // ack 组（沙箱已启用，三场景全注册——用户决策 2026-11-19）
        Arc::new(ack_tools::ReadFileTool),
        Arc::new(ack_tools::WriteFileTool),
        Arc::new(ack_tools::RunJsTool),
        Arc::new(ack_tools::RunPythonTool),
    ];
    if matches!(scene, Scene::Dashboard | Scene::Report) {
        tools.push(Arc::new(output_tools::SaveArtifactTool));
    }
    tools
}
```

### 测试同步

- `tests/agent_registry.rs`：场景装配断言更新——三场景工具数均 +4；补一条「ask 场景含 run_python」断言。
- `registry.rs` 内联测试如有「ack 不注册」相关断言一并更新。

---

## 调用关系

```
ToolRegistry::build(scene, extra)
    └─▶ builtin_tools(scene)     // 三个场景现在都含 ack 组
            └─▶ registry.descriptions() → 模型协议（comment 字段注入不变，ack 工具同样携带）
```

---

## 设计要点

1. **全注册的理由**：长尾任务（数据清洗、格式转换、临时计算）在问数过程中同样出现，限产物场景会让 Ask 场景模型「知道做不了」而绕路；ack 工具 desc 明确边界，误调成本低（失败文本自纠）。
2. **注册即协议**：desc（含 comment 注入）经 registry.descriptions() 自动进入模型协议，本步骤无需改循环与协议层——验证 ADR-007「新增工具不改循环」的正交性承诺。
3. **注册表重名覆盖语义不变**：ack 工具名与未来 MCP 工具撞名时仍是后注册者（外部）优先，本步骤不触碰。
