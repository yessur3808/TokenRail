//! Only normalized usage crosses the persistence boundary.
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Default, Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Usage {
    pub input: u64,
    pub output: u64,
    pub cached: u64,
    pub write: u64,
    pub cost: f64,
    // Count all tokens, including those already covered by a supplied charge.
    pub prepaid: u64,
    /// Number of completed requests recorded.
    #[serde(default)]
    pub calls: u64,
    /// Subset of `output` spent on reasoning/thinking tokens (o3/o4, Gemini, DeepSeek R1, Claude).
    #[serde(default)]
    pub reasoning: u64,
    /// Generated tokens that included timing data (for local tok/s).
    #[serde(default)]
    pub timed_tokens: u64,
    /// Cumulative generation duration in milliseconds (for local tok/s).
    #[serde(default)]
    pub eval_ms: u64,
}

impl Usage {
    pub fn tokens(self) -> u64 {
        self.input + self.output + self.cached + self.write + self.prepaid
    }
    pub fn add(&mut self, other: Usage) {
        self.input += other.input;
        self.output += other.output;
        self.cached += other.cached;
        self.write += other.write;
        self.prepaid += other.prepaid;
        self.cost += other.cost;
        self.calls += other.calls;
        self.reasoning += other.reasoning;
        self.timed_tokens += other.timed_tokens;
        self.eval_ms += other.eval_ms;
    }
}

pub fn valid_name(name: &str) -> Result<(), String> {
    if name.is_empty() || name.len() > 160 || name.chars().any(char::is_control) {
        return Err("Use a model name of 1–160 bytes".into());
    }
    Ok(())
}

pub fn parse(value: &Value, alias: Option<&str>) -> Result<(String, Usage), String> {
    let v = value
        .get("response")
        .filter(|r| r.is_object())
        .unwrap_or(value);
    let name = alias
        .or_else(|| v["model"].as_str())
        .or_else(|| v["modelVersion"].as_str())
        .ok_or("Pass the model name after record")?
        .trim();
    valid_name(name)?;
    let u = v
        .get("usageMetadata")
        .or_else(|| v.get("usage"))
        .unwrap_or(v);
    let number = |paths: &[&str]| -> Result<Option<u64>, String> {
        for path in paths {
            if let Some(n) = u.pointer(path).filter(|n| !n.is_null()) {
                return n
                    .as_u64()
                    .filter(|n| *n <= 1_000_000_000_000)
                    .map(Some)
                    .ok_or_else(|| format!("Invalid count for {path}"));
            }
        }
        Ok(None)
    };
    let input = number(&[
        "/input_tokens",
        "/prompt_tokens",
        "/promptTokenCount",
        "/prompt_eval_count",
    ])?;
    let output = number(&[
        "/output_tokens",
        "/completion_tokens",
        "/candidatesTokenCount",
        "/eval_count",
    ])?;
    let cached = number(&[
        "/cache_read_input_tokens",
        "/cached_input_tokens",
        "/prompt_tokens_details/cached_tokens",
        "/input_tokens_details/cached_tokens",
        "/prompt_cache_hit_tokens",
        "/cachedContentTokenCount",
        "/cached_tokens",
    ])?;
    let write = number(&["/cache_creation_input_tokens", "/cache_write_input_tokens"])?;
    let thoughts = number(&["/thoughtsTokenCount"])?.unwrap_or(0);
    let reasoning_in_output = number(&[
        "/completion_tokens_details/reasoning_tokens",
        "/output_tokens_details/reasoning_tokens",
        "/output_tokens_details/thinking_tokens",
        "/reasoning_output_tokens",
        "/reasoning_tokens",
    ])?
    .unwrap_or(0);
    let cost = v
        .get("cost")
        .or_else(|| u.get("cost"))
        .filter(|n| !n.is_null());
    if [input, output, cached, write].iter().all(Option::is_none) && cost.is_none() {
        return Err("Expected a completed response with usage or a cost delta".into());
    }

    // Local inference speed (Ollama eval_duration in ns, llama.cpp timings.predicted_ms, or eval_ms).
    let out_total = output.unwrap_or(0) + thoughts;
    let (timed_tokens, eval_ms) = extract_timing(v, u, out_total);

    let mut usage = Usage {
        input: input.unwrap_or(0) + number(&["/toolUsePromptTokenCount"])?.unwrap_or(0),
        output: out_total,
        cached: cached.unwrap_or(0),
        write: write.unwrap_or(0),
        calls: 1,
        reasoning: (thoughts + reasoning_in_output).min(out_total),
        timed_tokens,
        eval_ms,
        ..Usage::default()
    };
    // Anthropic reports cache reads separately. Other formats include them in input.
    if u.get("cache_read_input_tokens").is_none() {
        usage.input = usage
            .input
            .checked_sub(usage.cached)
            .ok_or("Cache count exceeds input")?;
    }
    if let Some(n) = cost {
        let cost = n
            .as_f64()
            .filter(|n| (0.0..=1e12).contains(n))
            .ok_or("Invalid cost")?;
        usage = Usage {
            cost,
            prepaid: usage.tokens(),
            calls: 1,
            reasoning: usage.reasoning,
            timed_tokens: usage.timed_tokens,
            eval_ms: usage.eval_ms,
            ..Usage::default()
        };
    }
    Ok((name.into(), usage))
}

fn extract_timing(root: &Value, usage: &Value, fallback_tokens: u64) -> (u64, u64) {
    // Ollama: eval_count + eval_duration (nanoseconds)
    if let (Some(eval_count), Some(eval_ns)) = (
        root.get("eval_count").and_then(Value::as_u64),
        root.get("eval_duration").and_then(Value::as_u64),
    ) && eval_count > 0
        && eval_ns >= 1_000_000
    {
        return (eval_count, eval_ns / 1_000_000);
    }
    // llama.cpp / llama-server: timings.predicted_n + timings.predicted_ms
    if let Some(t) = root.get("timings") {
        let n = t
            .get("predicted_n")
            .and_then(Value::as_u64)
            .unwrap_or(fallback_tokens);
        if let Some(ms) = t.get("predicted_ms").and_then(Value::as_f64)
            && n > 0
            && (1.0..=86_400_000.0).contains(&ms)
        {
            return (n, ms.round() as u64);
        }
    }
    // Generic eval_ms / generation_ms
    for path in ["/eval_ms", "/generation_ms"] {
        if let Some(ms) = root
            .pointer(path)
            .or_else(|| usage.pointer(path))
            .and_then(Value::as_f64)
            && fallback_tokens > 0
            && (1.0..=86_400_000.0).contains(&ms)
        {
            return (fallback_tokens, ms.round() as u64);
        }
    }
    (0, 0)
}
