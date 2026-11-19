# 步骤 06：agent loop_guard（死循环检测守护器）

> 文件：`src-tauri/src/agent/loop_guard.rs`、`src-tauri/src/agent/mod.rs`
> 依赖：[步骤 04](./04-agent-context.md)（AgentMessage）

---

## 目标

实现 ADR-008 死循环检测：**不设硬性迭代上限**，每 20 轮检测一次，累计三类信号（调用指纹、观察哈希、上下文增量）共判；判定为死循环 → 产出修正提示词（由循环注入上下文并重置基线）；连续 3 次修正无效 → 兜底终止。

---

## 模块结构

```
src-tauri/src/agent/
├── mod.rs          ← 扩展：pub mod loop_guard;
└── loop_guard.rs   ← [新] LoopGuard + 信号判定 + CORRECTION_PROMPT
```

---

## 核心定义

```rust
/// 检测周期（轮）：每 20 轮触发一次死循环检测（ADR-008 决策）
pub const DETECT_EVERY_STEPS: u32 = 20;
/// 连续修正注入次数上限：超过即兜底终止
pub const MAX_CORRECTIONS: u32 = 3;
/// 信号判定阈值：同指纹连续重复 / 同观察哈希连续重复的最少次数
pub const REPEAT_THRESHOLD: u32 = 3;
/// 上下文有效增量阈值（字符数）：低于该值视为"无实质进展"
pub const PROGRESS_MIN_CHARS: usize = 256;

/// 修正提示词（判定死循环后由循环注入上下文）：要求总结已有观察、改变策略或直接给出最终答案
pub const CORRECTION_PROMPT: &str = /* 中文常量，要点：总结已有观察结果并给出阶段性结论；
    信息不足时改变工具调用策略；无新信息可得时直接给出最终答案 */;

/// 基线信号快照（reset 后重建）
#[derive(Debug)]
struct Baseline {
    /// 最近一次工具调用指纹（name + 归一化 args 哈希）
    last_call_fp: u64,
    /// 同指纹连续出现次数
    repeat_calls: u32,
    /// 最近一次观察结果哈希
    last_observe_hash: u64,
    /// 同观察哈希连续出现次数
    repeat_observes: u32,
    /// 基线时刻上下文总字符量
    context_chars: usize,
}

/// 死循环检测守护器（循环每轮 observe，每 DETECT_EVERY_STEPS 轮 detect）
#[derive(Debug)]
pub struct LoopGuard {
    baseline: Baseline,
    corrections: u32,
}

impl LoopGuard {
    pub fn new() -> Self;

    /// 每轮工具执行完后由循环调用：从 messages 尾部提取最新信号
    /// —— 最近 assistant.tool_calls 的指纹（args 归一化：JSON 键排序后序列化再哈希）
    /// —— 最近 tool 观察结果的哈希
    /// —— 上下文总字符量（增量统计用）
    pub fn observe(&mut self, messages: &[AgentMessage]);

    /// 是否到达检测轮次（step % DETECT_EVERY_STEPS == 0；step 从 1 计）
    pub fn should_detect(&self, step: u32) -> bool;

    /// 死循环判定（多信号共判，ADR-008 误判缓解）：
    /// repeat_calls >= REPEAT_THRESHOLD
    /// AND repeat_observes >= REPEAT_THRESHOLD
    /// AND 基线以来上下文字符增量 < PROGRESS_MIN_CHARS
    /// 三条同时成立 → Some(CORRECTION_PROMPT)；否则 None（不中断任务）
    pub fn detect(&self, messages: &[AgentMessage]) -> Option<&'static str>;

    /// 注入修正后重置检测基线（给模型自纠错机会）；corrections 累计不清零
    pub fn reset(&mut self);

    /// 兜底判定：corrections >= MAX_CORRECTIONS → 强制终止（LoopFinished{reason: stuck}）
    pub fn should_terminate(&self) -> bool;
}
```

纯逻辑，无 IO；信号源是 messages 切片，可独立单测。

---

## 调用关系

```
run_loop（步骤 07）
    ├─ 每轮工具执行后 ──▶ guard.observe(&messages)
    ├─ guard.should_detect(step) ──true──▶ guard.detect(&messages)
    │                                          │ Some(CORRECTION_PROMPT)
    │                                          ▼
    │                     messages.push(AgentMessage::User(prompt))   ← 仅内存，不落库
    │                     guard.reset()
    │                     guard.should_terminate() ──true──▶ LoopFinished{reason: stuck}
    └─ 注入的修正消息随下轮 provider 调用进入模型上下文
```

---

## 设计要点

1. **多信号共判而非单条规则**（ADR-008 负面后果缓解）：连续相同调用但观察结果在变（如每次查询不同参数段）不算死循环；观察不变但模型在换工具探索也不算。三信号同时成立才判定——误判代价仅一次修正注入，漏判由下个 20 轮窗口再捕，方向性兜底即可，不追求精确。
2. **detect 与 observe 分离**：observe 只记录不做判定，detect 只读不写——循环层的调用时序（先 observe 后 should_detect）不依赖 guard 内部计数器，step 语义由循环持有，guard 保持纯信号处理。
3. **修正注入用 User 角色且不落库**：genai 请求里 user 消息对模型指令遵从度高于 system 尾部追加；不落库理由见步骤 04 要点 2（控制面不入对话史），重建后 guard 重新检测再注入，语义无损。
4. **corrections 只增不减、跨窗口累计**："连续多次修正无效才终止"中的计数以注入次数为准——每次注入说明上一轮修正失败；正常任务轮次再多也不会触发（无轮次上限），兜底只对"反复纠正仍原地打转"生效。
5. **哈希用 std DefaultHasher**：指纹只在循环生命周期内比较，无需跨进程稳定哈希（如 xxhash），标准库即可，零新依赖。
6. **args 归一化先排序再哈希**：模型两次调用参数键序不稳定（LLM 输出 JSON 键序不保证），直接序列化哈希会把"同参不同序"误判为不同调用，漏判死循环。
