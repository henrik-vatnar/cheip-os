//! The assistant: explains an error, fixes or writes code, with the user's
//! own key of an AI service (Anthropic, or any service that speaks the
//! OpenAI chat API). Nothing is sent until the user asks.

pub struct Ai {
    /// "anthropic" or an OpenAI-style address (https://.../v1)
    pub endpoint: String,
    pub key: String,
    pub model: String,
}

impl Ai {
    pub fn ready(&self) -> bool {
        !self.key.trim().is_empty()
    }

    /// One question with the code around it; the answer as text
    pub fn ask(&self, system: &str, question: &str) -> Result<String, String> {
        let agent = ureq::AgentBuilder::new().timeout(std::time::Duration::from_secs(120)).build();
        if self.endpoint.trim().is_empty() || self.endpoint == "anthropic" {
            let model = if self.model.trim().is_empty() { "claude-sonnet-5-5" } else { self.model.trim() };
            let body = serde_json::json!({
                "model": model,
                "max_tokens": 4096,
                "system": system,
                "messages": [{ "role": "user", "content": question }],
            });
            let r = agent
                .post("https://api.anthropic.com/v1/messages")
                .set("x-api-key", self.key.trim())
                .set("anthropic-version", "2023-06-01")
                .send_json(body)
                .map_err(err)?;
            let v: serde_json::Value = r.into_json().map_err(|e| e.to_string())?;
            let text = v["content"].as_array().map(|a| a.iter().filter_map(|b| b["text"].as_str()).collect::<Vec<_>>().join("")).unwrap_or_default();
            return if text.is_empty() { Err(v["error"]["message"].as_str().unwrap_or("empty answer").to_string()) } else { Ok(text) };
        }
        let base = self.endpoint.trim().trim_end_matches('/');
        let body = serde_json::json!({
            "model": if self.model.trim().is_empty() { "gpt-4o-mini" } else { self.model.trim() },
            "messages": [{ "role": "system", "content": system }, { "role": "user", "content": question }],
        });
        let r = agent.post(&format!("{base}/chat/completions")).set("Authorization", &format!("Bearer {}", self.key.trim())).send_json(body).map_err(err)?;
        let v: serde_json::Value = r.into_json().map_err(|e| e.to_string())?;
        v["choices"][0]["message"]["content"].as_str().map(str::to_string).ok_or_else(|| v["error"]["message"].as_str().unwrap_or("empty answer").to_string())
    }
}

fn err(e: ureq::Error) -> String {
    match e {
        ureq::Error::Status(code, r) => {
            let t = r.into_string().unwrap_or_default();
            let msg = serde_json::from_str::<serde_json::Value>(&t).ok().and_then(|v| v["error"]["message"].as_str().map(str::to_string)).unwrap_or(t);
            format!("{code}: {}", msg.chars().take(200).collect::<String>())
        }
        e => e.to_string(),
    }
}

/// The code blocks of an answer (```...```), the first one first
pub fn code_blocks(answer: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur: Option<String> = None;
    for l in answer.lines() {
        if l.trim_start().starts_with("```") {
            match cur.take() {
                Some(c) => out.push(c),
                None => cur = Some(String::new()),
            }
        } else if let Some(c) = cur.as_mut() {
            if !c.is_empty() {
                c.push('\n');
            }
            c.push_str(l);
        }
    }
    out
}
