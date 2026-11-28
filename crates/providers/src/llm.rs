//! Literary analysis through an OpenAI-compatible chat server (Ollama, llama.cpp, Basalt and
//! others). Book text is private: it is only sent where the user's settings point, redirects
//! are never followed, and a loopback address is never reached through a proxy.

use std::net::IpAddr;
use std::time::Duration;

use async_trait::async_trait;
use reqwest::{StatusCode, Url};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

/// The first request to a local server may load a large model.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(900);
const LIST_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_REPLY_BYTES: usize = 1 << 20;

#[derive(Debug, thiserror::Error)]
pub enum LlmError {
    #[error("{0}")]
    Config(String),
    #[error("cancelled")]
    Cancelled,
    #[error("could not reach the language model server: {0}")]
    Unreachable(String),
    #[error("the language model server answered {status}: {body}")]
    Refused { status: u16, body: String },
    /// The server answered, but not with the JSON that was asked for.
    #[error("unusable reply from the language model: {0}")]
    BadReply(String),
}

impl LlmError {
    /// Whether trying the same request again might work.
    pub fn is_retryable(&self) -> bool {
        match self {
            Self::Unreachable(_) | Self::BadReply(_) => true,
            Self::Refused { status, .. } => *status >= 500 || *status == 429,
            Self::Config(_) | Self::Cancelled => false,
        }
    }
}

/// Book text goes in `book_text` only, never in the instructions.
#[async_trait]
pub trait LiteraryAnalyzer: Send + Sync {
    async fn analyze(
        &self,
        instructions: &str,
        book_text: &str,
        schema: &Value,
        cancel: &CancellationToken,
    ) -> Result<Value, LlmError>;
}

fn parse_url(base: &str) -> Result<Url, LlmError> {
    let url = Url::parse(base.trim().trim_end_matches('/'))
        .map_err(|_| LlmError::Config("the language model address is not a URL".into()))?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err(LlmError::Config(
            "the language model address must start with http:// or https://".into(),
        ));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(LlmError::Config(
            "put a key in NARRATORFORGE_LLM_API_KEY, not in the address".into(),
        ));
    }
    Ok(url)
}

/// Whether the address is this computer, so that nothing sent to it leaves the machine.
pub fn is_this_machine(base: &str) -> bool {
    parse_url(base).is_ok_and(|url| {
        let host = url.host_str().unwrap_or_default();
        host.eq_ignore_ascii_case("localhost")
            || host
                .trim_matches(['[', ']'])
                .parse::<IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
    })
}

pub struct OpenAiCompatible {
    client: reqwest::Client,
    base: String,
    model: String,
    api_key: Option<String>,
}

impl OpenAiCompatible {
    pub fn new(base: &str, model: &str, api_key: Option<String>) -> Result<Self, LlmError> {
        let url = parse_url(base)?;
        let mut builder = reqwest::Client::builder()
            .user_agent(concat!("narratorforge/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::none());
        if is_this_machine(base) {
            builder = builder.no_proxy();
        }
        Ok(Self {
            client: builder
                .build()
                .map_err(|e| LlmError::Config(e.to_string()))?,
            base: url.as_str().trim_end_matches('/').to_string(),
            model: model.to_string(),
            api_key: api_key.filter(|k| !k.is_empty()),
        })
    }

    fn authorized(&self, request: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        match &self.api_key {
            Some(key) => request.bearer_auth(key),
            None => request,
        }
    }

    async fn read(response: reqwest::Response) -> Result<(StatusCode, Value), LlmError> {
        let status = response.status();
        let mut response = response;
        let mut bytes = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|e| LlmError::Unreachable(e.to_string()))?
        {
            if bytes.len() + chunk.len() > MAX_REPLY_BYTES {
                return Err(LlmError::BadReply("the reply is too large".into()));
            }
            bytes.extend_from_slice(&chunk);
        }
        if !status.is_success() {
            return Err(LlmError::Refused {
                status: status.as_u16(),
                body: String::from_utf8_lossy(&bytes).chars().take(300).collect(),
            });
        }
        let value = serde_json::from_slice(&bytes)
            .map_err(|_| LlmError::BadReply("the server did not send JSON".into()))?;
        Ok((status, value))
    }

    /// Names of the models the server offers.
    pub async fn models(&self) -> Result<Vec<String>, LlmError> {
        let request = self
            .client
            .get(format!("{}/models", self.base))
            .timeout(LIST_TIMEOUT);
        let response = self
            .authorized(request)
            .send()
            .await
            .map_err(|e| LlmError::Unreachable(e.to_string()))?;
        let (_, value) = Self::read(response).await?;
        Ok(value["data"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|m| m["id"].as_str().map(String::from))
            .collect())
    }

    async fn chat(&self, body: &Value) -> Result<Value, LlmError> {
        let request = self
            .client
            .post(format!("{}/chat/completions", self.base))
            .timeout(REQUEST_TIMEOUT)
            .json(body);
        let response = self
            .authorized(request)
            .send()
            .await
            .map_err(|e| LlmError::Unreachable(e.to_string()))?;
        Ok(Self::read(response).await?.1)
    }
}

/// The JSON object in a reply, ignoring reasoning and code fences around it.
fn json_object(content: &str) -> Option<Value> {
    let answer = content.rsplit("</think>").next().unwrap_or(content);
    let from = answer.find('{')?;
    let to = answer.rfind('}')?;
    serde_json::from_str(answer.get(from..=to)?).ok()
}

#[async_trait]
impl LiteraryAnalyzer for OpenAiCompatible {
    async fn analyze(
        &self,
        instructions: &str,
        book_text: &str,
        schema: &Value,
        cancel: &CancellationToken,
    ) -> Result<Value, LlmError> {
        let mut body = json!({
            "model": self.model,
            "temperature": 0,
            "stream": false,
            "messages": [
                { "role": "system", "content": instructions },
                { "role": "user", "content": book_text },
            ],
            "response_format": {
                "type": "json_schema",
                "json_schema": { "name": "analysis", "strict": true, "schema": schema },
            },
            // Labelling needs no long deliberation, which costs minutes per request.
            "reasoning_effort": "none",
        });
        let work = async {
            match self.chat(&body).await {
                // Not every server knows the reasoning setting.
                Err(LlmError::Refused { status: 400, .. }) => {
                    if let Some(object) = body.as_object_mut() {
                        object.remove("reasoning_effort");
                    }
                    self.chat(&body).await
                }
                other => other,
            }
        };
        let reply = tokio::select! {
            () = cancel.cancelled() => return Err(LlmError::Cancelled),
            reply = work => reply?,
        };
        let content = reply["choices"][0]["message"]["content"]
            .as_str()
            .ok_or_else(|| LlmError::BadReply("the reply has no message".into()))?;
        json_object(content).ok_or_else(|| LlmError::BadReply("the message is not JSON".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_loopback_addresses_count_as_this_machine() {
        for local in [
            "http://127.0.0.1:11434/v1",
            "http://localhost/v1",
            "http://[::1]:8000/v1",
        ] {
            assert!(is_this_machine(local), "{local}");
        }
        for remote in [
            "http://192.168.1.20:11434/v1",
            "https://api.example.com/v1",
            "http://localhost.example.com/v1",
            "http://127.0.0.1.example.com/v1",
            "file:///etc/passwd",
            "nonsense",
        ] {
            assert!(!is_this_machine(remote), "{remote}");
        }
        assert!(OpenAiCompatible::new("http://user:pw@127.0.0.1/v1", "m", None).is_err());
    }

    #[test]
    fn json_is_found_past_reasoning_and_fences() {
        let content = "<think>{\"no\":1}</think>\n```json\n{\"yes\": 2}\n```";
        assert_eq!(json_object(content), Some(json!({ "yes": 2 })));
        assert_eq!(json_object("no object here"), None);
        assert_eq!(json_object("} backwards {"), None);
    }
}
