# 步骤 08：ADR 修订 + 契约同步 + 全量验收

> 文件：`decisions/007-unified-tool-system.md`、`spec/agent-contract.md`
> 依赖：[步骤 07](./07-scene-registration.md)

---

## 目标

把白名单自动安装的用户决策回写 ADR（红线修订），同步行为契约，跑全量验收确认整个计划闭环。

---

## 模块结构

```
decisions/007-unified-tool-system.md   ← 修订记录新增一条 + 决策段落红线表述更新
spec/agent-contract.md                 ← 两条契约条目修订
```

---

## ADR-007 修订内容

修订记录追加：

| 日期 | 变更 |
|------|------|
| 2026-11-19 | 沙箱安全模型定稿（用户决策，两步修订合并登记）：① 网络全开放，不在网络层面做任何限制（JS 注入 fetch 宿主函数、Python stdlib 全量可导入）；② 仅保留两项行为限制——禁执行 bash/一切进程指令（CPython 审计钩子拦截进程类事件含 ctypes 动态装载）、禁访问非项目路径下的一切文件（审计钩子路径收口，读写均限，软链逃逸同拒）。原「禁包管理器安装」修订为「包安装仅限白名单且由应用侧执行（uv）」；原「无子进程、无网络出口」「白名单内运行」表述废弃，运行时限制机制为行为级审计钩子 |

决策正文对应段落（ack 基础 AI 工具包）同步改写：红线表述替换为「禁进程执行 + 文件限定项目路径 + 安装白名单治理」，网络不再列为限制项；负面后果中白名单审计范围同步收敛为「安装白名单治理 + 审计钩子策略」。

## spec/agent-contract.md 修订

| 契约 ID | 旧 | 新 |
|---------|----|----|
| `tool.registry.scene-assembly` | ack 组不注册（沙箱未启用） | ack 组 4 工具进入三场景装配 |
| `tool.ack.skeleton` | ack 组 4 工具 desc 完整但执行统一返回未启用错误，且不进入任何场景装配 | `tool.ack.sandbox`：read_file/write_file 限定 workspace 收口（全域只读 / 仅 outputs 可写）；run_js/run_python 走进程内沙箱（rquickjs/pyo3）——网络全开放（JS fetch 宿主 / Python stdlib 全量），禁进程执行与项目路径外文件访问（CPython 审计钩子），第三方包仅限白名单自动安装 |

---

## 全量验收

```bash
cargo check --manifest-path src-tauri/Cargo.toml
cargo test --manifest-path src-tauri/Cargo.toml --lib
cargo test --manifest-path src-tauri/Cargo.toml          # 含 tests/agent_sandbox.rs 集成测试
python .agents/skills/facai-selfcheck/scripts/selfcheck.py
```

验收检查清单：

- [ ] Python 脚本 subprocess/os.system/ctypes 调用被审计钩子拦截，错误文本可读
- [ ] Python 脚本 open 越出 workspace（绝对路径、`../`、软链逃逸）被拒；workspace 内读写放行
- [ ] Python 网络操作（socket/urllib）不受拦截，stdlib 全量可导入
- [ ] JS fetch 可发起 HTTP 请求并拿到响应体；超时受 JS_TIMEOUT_MS 约束
- [ ] JS 死循环脚本被 interrupt 中断（超时错误）
- [ ] Python 超时软中断生效（trace 可达场景）
- [ ] 白名单外第三方包 import 快速拒绝且错误文本含指引；白名单内缺失包自动安装后可导入
- [ ] read_file 穿越（../、绝对路径）被 data::resolve 拒绝
- [ ] write_file 路径分隔符 / `..` 被拒；合法写入落 outputs 并回 artifact
- [ ] 三场景 descriptions() 均含 4 个 ack 工具且带 comment 注入
- [ ] selfcheck 全绿（依赖方向 / 契约同步 / 编译）
