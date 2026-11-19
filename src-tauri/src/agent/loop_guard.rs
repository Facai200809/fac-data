// agent/loop_guard.rs：死循环检测守护器（ADR-008 步骤 06）。
// 职责：不设硬性迭代上限，每 DETECT_EVERY_STEPS 轮检测一次；累计三类信号
//       （调用指纹、观察哈希、上下文有效增量）共判；判定 → 产出修正提示词（循环注入并
//       reset 基线）；连续 MAX_CORRECTIONS 次修正无效 → 兜底终止（reason=stuck）。
// 纯逻辑无 IO：信号源是 messages 切片，可独立单测。

use std::collections::hash_map::DefaultHasher;
use std::collections::HashSet;
use std::hash::{Hash, Hasher};

use crate::agent::message::{AgentMessage, ToolCall};

/// 检测周期（轮）：每 20 轮触发一次死循环检测（ADR-008 决策）
pub const DETECT_EVERY_STEPS: u32 = 20;
/// 连续修正注入次数上限：超过即兜底终止
pub const MAX_CORRECTIONS: u32 = 3;
/// 信号判定阈值：同指纹连续重复 / 同观察哈希连续重复的最少次数
pub const REPEAT_THRESHOLD: u32 = 3;
/// 上下文有效增量阈值（字符数）：低于该值视为"无实质进展"
pub const PROGRESS_MIN_CHARS: usize = 256;

/// 修正提示词（判定死循环后由循环注入上下文，仅内存不落库）：
/// 要求总结已有观察、改变策略或直接给出最终答案。
pub const CORRECTION_PROMPT: &str = "系统提示：检测到你可能在重复相似的工具调用且未取得新进展。请从以下策略中选择其一：\
1) 先总结已获得的观察结果并给出阶段性结论；\
2) 若信息不足，改变工具调用策略（换工具、换参数维度或换分析角度）；\
3) 若已无新信息可得，直接给出最终答案，不要继续重复调用。";

/// 基线信号快照（reset 后重建）
#[derive(Debug)]
struct Baseline {
    /// 最近一次工具调用指纹（name + 归一化 args 哈希）
    last_call_fp: Option<u64>,
    /// 同指纹连续出现次数
    repeat_calls: u32,
    /// 最近一次观察结果哈希
    last_observe_hash: Option<u64>,
    /// 同观察哈希连续出现次数
    repeat_observes: u32,
    /// 基线以来出现过的消息内容哈希（重复内容不计有效增量）
    counted_hashes: HashSet<u64>,
    /// 已计入哈希的消息条数（observe 增量处理用）
    counted_msgs: usize,
    /// 基线以来上下文有效增量（字符数，重复相同内容不计入）
    effective_chars: usize,
}

/// 死循环检测守护器：循环每轮工具执行后 observe，每 DETECT_EVERY_STEPS 轮 detect。
/// 多信号共判（ADR-008 误判缓解）：连续相同调用但观察在变不算死循环；观察不变但模型
/// 在换工具探索也不算——三信号同时成立才判定，误判代价仅一次修正注入。
#[derive(Debug)]
pub struct LoopGuard {
    baseline: Baseline,
    corrections: u32,
}

impl Default for LoopGuard {
    fn default() -> Self {
        Self::new()
    }
}

impl LoopGuard {
    /// 新守护器：空基线，修正计数归零
    pub fn new() -> Self {
        LoopGuard {
            baseline: Baseline {
                last_call_fp: None,
                repeat_calls: 0,
                last_observe_hash: None,
                repeat_observes: 0,
                counted_hashes: HashSet::new(),
                counted_msgs: 0,
                effective_chars: 0,
            },
            corrections: 0,
        }
    }

    /// 每轮工具执行完后由循环调用：
    /// 1) 回扫 messages 尾部，提取最近一轮 assistant.tool_calls 的指纹（args 归一化：
    ///    JSON 键排序后序列化再哈希，避免"同参不同序"漏判）与最近一条 tool 观察哈希；
    /// 2) 增量统计上下文"有效增量"——新出现且内容哈希未见过的消息才计入字符量
    ///    （重复相同的调用与观察不是实质进展，否则死循环窗口内字符照样增长、检测失效；
    ///    消息内容哈希排除 call_id 等无语义的每轮唯一值）。
    pub fn observe(&mut self, messages: &[AgentMessage]) {
        // 回扫：最近一条带 tool_calls 的 assistant（本刚执行轮）+ 最近一条 tool 观察结果
        let mut latest_calls: Option<&[ToolCall]> = None;
        let mut latest_observe: Option<&str> = None;
        for msg in messages.iter().rev() {
            match msg {
                AgentMessage::Assistant { tool_calls, .. } if !tool_calls.is_empty() && latest_calls.is_none() => {
                    latest_calls = Some(tool_calls);
                }
                AgentMessage::ToolResult { text, .. } if latest_observe.is_none() => {
                    latest_observe = Some(text);
                }
                _ => {}
            }
            if latest_calls.is_some() && latest_observe.is_some() {
                break;
            }
        }
        if let Some(calls) = latest_calls {
            for call in calls {
                let fp = call_fingerprint(call);
                if self.baseline.last_call_fp == Some(fp) {
                    self.baseline.repeat_calls += 1;
                } else {
                    self.baseline.last_call_fp = Some(fp);
                    self.baseline.repeat_calls = 1;
                }
            }
        }
        if let Some(text) = latest_observe {
            let hash = text_hash(text);
            if self.baseline.last_observe_hash == Some(hash) {
                self.baseline.repeat_observes += 1;
            } else {
                self.baseline.last_observe_hash = Some(hash);
                self.baseline.repeat_observes = 1;
            }
        }

        // 有效增量：只统计基线以来"首次出现"的消息内容
        for msg in messages.iter().skip(self.baseline.counted_msgs) {
            let hash = message_content_hash(msg);
            if self.baseline.counted_hashes.insert(hash) {
                self.baseline.effective_chars += msg.char_len();
            }
        }
        self.baseline.counted_msgs = messages.len();
    }

    /// 是否到达检测轮次（step % DETECT_EVERY_STEPS == 0；step 从 1 计）
    pub fn should_detect(&self, step: u32) -> bool {
        step > 0 && step.is_multiple_of(DETECT_EVERY_STEPS)
    }

    /// 死循环判定（多信号共判）：
    /// repeat_calls >= REPEAT_THRESHOLD AND repeat_observes >= REPEAT_THRESHOLD
    /// AND 基线以来上下文有效增量 < PROGRESS_MIN_CHARS → Some(CORRECTION_PROMPT)；
    /// 否则 None（不中断任务）。detect 只读不写。
    pub fn detect(&self, _messages: &[AgentMessage]) -> Option<&'static str> {
        let stuck = self.baseline.repeat_calls >= REPEAT_THRESHOLD
            && self.baseline.repeat_observes >= REPEAT_THRESHOLD
            && self.baseline.effective_chars < PROGRESS_MIN_CHARS;
        stuck.then_some(CORRECTION_PROMPT)
    }

    /// 注入修正后重置检测基线（给模型自纠错机会）；corrections 累计不清零。
    /// 基线以当前 messages 为新起点：重复内容集、有效增量、指纹与观察哈希连续计数归位。
    /// （签名比计划多一个 messages 入参：基线重建需要标记当前上下文为已见内容，语义不变）
    pub fn reset(&mut self, messages: &[AgentMessage]) {
        self.corrections += 1;
        self.baseline.last_call_fp = None;
        self.baseline.repeat_calls = 0;
        self.baseline.last_observe_hash = None;
        self.baseline.repeat_observes = 0;
        self.baseline.counted_hashes = messages.iter().map(message_content_hash).collect();
        self.baseline.counted_msgs = messages.len();
        self.baseline.effective_chars = 0;
    }

    /// 兜底判定：corrections >= MAX_CORRECTIONS → 强制终止（LoopFinished{reason: stuck}）。
    /// 计数以注入次数为准：每次注入说明上一轮修正失败；正常任务轮次再多也不触发。
    pub fn should_terminate(&self) -> bool {
        self.corrections >= MAX_CORRECTIONS
    }
}

/// 工具调用指纹：name + 归一化 args（JSON 键排序后序列化）哈希
fn call_fingerprint(call: &ToolCall) -> u64 {
    let normalized = normalize_args(&call.args);
    let mut hasher = DefaultHasher::new();
    call.name.hash(&mut hasher);
    normalized.hash(&mut hasher);
    hasher.finish()
}

/// args 归一化：递归排序对象键后重新序列化（LLM 输出 JSON 键序不保证稳定）
fn normalize_args(value: &serde_json::Value) -> String {
    fn sort_value(v: &serde_json::Value) -> serde_json::Value {
        match v {
            serde_json::Value::Object(map) => {
                let mut keys: Vec<_> = map.iter().collect();
                keys.sort_by(|a, b| a.0.cmp(b.0));
                serde_json::Value::Object(
                    keys.into_iter().map(|(k, v)| (k.clone(), sort_value(v))).collect(),
                )
            }
            serde_json::Value::Array(items) => serde_json::Value::Array(items.iter().map(sort_value).collect()),
            other => other.clone(),
        }
    }
    serde_json::to_string(&sort_value(value)).unwrap_or_default()
}

/// 消息内容哈希：排除 call_id 等每轮唯一但无语义的值——
/// Assistant 只哈希 content + 每个调用的 name 与归一化 args；ToolResult 只哈希正文。
fn message_content_hash(msg: &AgentMessage) -> u64 {
    let mut hasher = DefaultHasher::new();
    match msg {
        AgentMessage::User(text) => {
            "U".hash(&mut hasher);
            text.hash(&mut hasher);
        }
        AgentMessage::Assistant { content, tool_calls } => {
            "A".hash(&mut hasher);
            content.hash(&mut hasher);
            for call in tool_calls {
                call.name.hash(&mut hasher);
                normalize_args(&call.args).hash(&mut hasher);
            }
        }
        AgentMessage::ToolResult { text, .. } => {
            "T".hash(&mut hasher);
            text.hash(&mut hasher);
        }
    }
    hasher.finish()
}

/// 观察文本哈希
fn text_hash(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}
