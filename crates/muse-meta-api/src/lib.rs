//! One Model API client for every provider the port can reach: the official
//! Meta endpoint, the local OpenAI-compatible servers on this machine, and the
//! keyed free tiers. The runtime's tool loop speaks Responses-shaped items, so
//! a Chat Completions provider is translated in [`chat`].

mod chat;

use reqwest::Url;
use reqwest::blocking::Client;
use serde_json::{Value, json};
use std::error::Error;
use std::fmt;
use std::time::Duration;

/// The one model the official Meta endpoint serves today.
pub const META_MODEL: &str = "muse-spark-1.3";
/// The official Responses endpoint. Providers do not share a path: Gemini's
/// compatibility layer lives at `/v1beta/openai`, not OpenAI's `/v1`, so each
/// constructor spells its own whole endpoint instead of a shared base.
pub const META_ENDPOINT: &str = "https://api.meta.ai/v1/responses";
/// The read timeout every provider is called with.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(90);
/// The loopback ports the three local servers default to. They live here once,
/// so a provider's own endpoint, the harness's probe and the app's sheet read
/// one set and a port change cannot drift between them. llama.cpp lets its
/// port be chosen when its server starts (`llama_cpp(port)`); this is the
/// default the others are built from.
pub const OLLAMA_PORT: u16 = 11434;
pub const LLAMA_CPP_PORT: u16 = 9931;
pub const LM_STUDIO_PORT: u16 = 1234;

#[derive(Debug, Clone, PartialEq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AssistantTurn {
    /// Raw response output items are retained for stateless encrypted reasoning replay.
    pub output: Vec<Value>,
    pub text: Option<String>,
    pub tool_calls: Vec<ToolCall>,
}

/// Which wire protocol a provider speaks. The runtime builds Responses-shaped
/// items either way; a `Chat` provider translates them at the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderKind {
    /// OpenAI's Responses API: flat tool schemas, `instructions`, stored items.
    Responses,
    /// OpenAI's Chat Completions API: nested tool schemas and role messages.
    Chat,
}

impl ProviderKind {
    /// The path this dialect answers on, so a config names a whole endpoint.
    fn path(self) -> &'static str {
        match self {
            Self::Responses => "/v1/responses",
            Self::Chat => "/v1/chat/completions",
        }
    }
}

/// One provider, whole: what to call it, where to reach it, and which model
/// and dialect to ask for, plus the key (if the provider needs one). Every
/// field is set through `new`, which is what each constructor does, so there
/// is no knob here that no caller can turn. The key is private and never
/// serialized: the manual `Debug` below prints it as `[redacted]`, so a config
/// can be logged or put in an error without carrying it.
#[derive(Clone, PartialEq, Eq)]
pub struct ProviderConfig {
    display_name: String,
    endpoint: String,
    model: String,
    kind: ProviderKind,
    key: Option<String>,
}

impl ProviderConfig {
    pub fn new(
        display_name: impl Into<String>,
        endpoint: impl Into<String>,
        model: impl Into<String>,
        kind: ProviderKind,
        key: Option<String>,
    ) -> Self {
        Self {
            display_name: display_name.into(),
            endpoint: endpoint.into(),
            model: model.into(),
            kind,
            key,
        }
    }

    /// The official Meta endpoint: Responses dialect, developer key.
    pub fn meta(api_key: impl Into<String>) -> Self {
        Self::new(
            "Meta",
            META_ENDPOINT,
            META_MODEL,
            ProviderKind::Responses,
            Some(api_key.into()),
        )
    }

    /// A local OpenAI-compatible server, pinned to loopback and keyless: only
    /// these share one path layout, so only these append the dialect's path.
    pub fn local(
        display_name: impl Into<String>,
        port: u16,
        model: impl Into<String>,
        kind: ProviderKind,
    ) -> Self {
        Self::new(
            display_name,
            format!("http://127.0.0.1:{port}{}", kind.path()),
            model,
            kind,
            None,
        )
    }

    /// Ollama's OpenAI-compatible endpoint, which also serves non-OpenAI tags.
    pub fn ollama() -> Self {
        Self::local("Ollama", OLLAMA_PORT, "llama3.2", ProviderKind::Chat)
    }

    /// llama.cpp's `llama-server`, whose port is chosen when it starts.
    pub fn llama_cpp(port: u16) -> Self {
        Self::local("llama.cpp", port, "local-model", ProviderKind::Chat)
    }

    /// LM Studio's native Responses endpoint, which needs no translation.
    pub fn lm_studio() -> Self {
        Self::local(
            "LM Studio",
            LM_STUDIO_PORT,
            "local-model",
            ProviderKind::Responses,
        )
    }

    /// Groq's free tier: Chat Completions, keyed.
    pub fn groq(api_key: impl Into<String>) -> Self {
        Self::new(
            "Groq",
            "https://api.groq.com/openai/v1/chat/completions",
            "gpt-oss-120b",
            ProviderKind::Chat,
            Some(api_key.into()),
        )
    }

    /// OpenRouter's free models, routed by its own `auto` picker.
    pub fn openrouter(api_key: impl Into<String>) -> Self {
        Self::new(
            "OpenRouter",
            "https://openrouter.ai/api/v1/chat/completions",
            "openrouter/auto",
            ProviderKind::Chat,
            Some(api_key.into()),
        )
    }

    /// Cloudflare Workers AI: the account id is part of the endpoint.
    pub fn cloudflare_workers_ai(account_id: impl AsRef<str>, api_key: impl Into<String>) -> Self {
        Self::new(
            "Cloudflare Workers AI",
            format!(
                "https://api.cloudflare.com/client/v4/accounts/{}/ai/v1/chat/completions",
                account_id.as_ref()
            ),
            "@cf/meta/llama-3.1-8b-instruct",
            ProviderKind::Chat,
            Some(api_key.into()),
        )
    }

    /// Gemini through its OpenAI-compatible endpoint, keyed.
    pub fn gemini(api_key: impl Into<String>) -> Self {
        Self::new(
            "Gemini",
            "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions",
            "gemini-2.0-flash",
            ProviderKind::Chat,
            Some(api_key.into()),
        )
    }

    /// Cohere's trial key, through its compatibility endpoint.
    pub fn cohere(api_key: impl Into<String>) -> Self {
        Self::new(
            "Cohere",
            "https://api.cohere.ai/compatibility/v1/chat/completions",
            "command-a-03-2025",
            ProviderKind::Chat,
            Some(api_key.into()),
        )
    }

    pub fn display_name(&self) -> &str {
        &self.display_name
    }

    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    pub fn model(&self) -> &str {
        &self.model
    }

    pub fn kind(&self) -> ProviderKind {
        self.kind
    }
}

impl fmt::Debug for ProviderConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProviderConfig")
            .field("display_name", &self.display_name)
            .field("endpoint", &self.endpoint)
            .field("model", &self.model)
            .field("kind", &self.kind)
            .field("key", &self.key.as_ref().map(|_| "[redacted]"))
            .finish()
    }
}

#[derive(Debug)]
pub enum ModelApiError {
    EmptyApiKey,
    InvalidEndpoint,
    InsecureEndpoint,
    Request,
    HttpStatus(u16),
    InvalidResponse,
    InvalidToolArguments,
}

impl fmt::Display for ModelApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyApiKey => write!(f, "a model API key is required"),
            Self::InvalidEndpoint => write!(f, "the model API endpoint is not a URL"),
            Self::InsecureEndpoint => {
                write!(f, "plain HTTP is allowed only to a loopback model server")
            }
            Self::Request => write!(f, "the model API request failed"),
            Self::HttpStatus(status) => write!(f, "the model API returned HTTP {status}"),
            Self::InvalidResponse => write!(f, "the model API returned an invalid response"),
            Self::InvalidToolArguments => {
                write!(f, "the model API returned invalid tool arguments")
            }
        }
    }
}

impl Error for ModelApiError {}

/// One provider's client. The endpoint policy is checked once, here: `https`
/// anywhere, plain `http` only to loopback, so a keyed provider can never be
/// configured to send its key in the clear to another machine.
pub struct ModelClient {
    config: ProviderConfig,
    client: Client,
}

impl ModelClient {
    pub fn new(config: ProviderConfig) -> Result<Self, ModelApiError> {
        if config.key.as_ref().is_some_and(|key| key.trim().is_empty()) {
            return Err(ModelApiError::EmptyApiKey);
        }
        endpoint_is_allowed(&config.endpoint)?;
        let client = Client::builder()
            .timeout(REQUEST_TIMEOUT)
            .build()
            .map_err(|_| ModelApiError::Request)?;
        Ok(Self { config, client })
    }

    pub fn config(&self) -> &ProviderConfig {
        &self.config
    }

    #[cfg(test)]
    fn with_endpoint(mut config: ProviderConfig, base_url: String) -> Self {
        config.endpoint = format!("{}{}", base_url.trim_end_matches('/'), config.kind.path());
        Self::new(config).unwrap()
    }

    pub fn complete(
        &self,
        input: &[Value],
        tools: &[Value],
        instructions: &str,
    ) -> Result<AssistantTurn, ModelApiError> {
        match self.config.kind {
            ProviderKind::Responses => self.complete_responses(input, tools, instructions),
            ProviderKind::Chat => {
                let request_body = chat::request_body(&self.config, input, tools, instructions);
                let payload = self.send(&request_body)?;
                chat::parse_response(&payload)
            }
        }
    }

    fn complete_responses(
        &self,
        input: &[Value],
        tools: &[Value],
        instructions: &str,
    ) -> Result<AssistantTurn, ModelApiError> {
        let mut request_body = json!({
            "model": self.config.model,
            "input": input,
            "instructions": instructions,
            "store": false,
            "include": ["reasoning.encrypted_content"],
        });
        if !tools.is_empty() {
            request_body["tools"] = Value::Array(tools.to_vec());
        }
        let payload = self.send(&request_body)?;
        parse_responses(&payload)
    }

    fn send(&self, body: &Value) -> Result<Value, ModelApiError> {
        let mut request = self.client.post(&self.config.endpoint);
        if let Some(key) = &self.config.key {
            request = request.bearer_auth(key);
        }
        let response = request
            .json(body)
            .send()
            .map_err(|_| ModelApiError::Request)?;
        let status = response.status();
        if !status.is_success() {
            return Err(ModelApiError::HttpStatus(status.as_u16()));
        }
        response
            .json::<Value>()
            .map_err(|_| ModelApiError::InvalidResponse)
    }
}

fn endpoint_is_allowed(endpoint: &str) -> Result<(), ModelApiError> {
    let url = Url::parse(endpoint).map_err(|_| ModelApiError::InvalidEndpoint)?;
    match url.scheme() {
        "https" => Ok(()),
        "http" if url.host_str().is_some_and(is_loopback_host) => Ok(()),
        _ => Err(ModelApiError::InsecureEndpoint),
    }
}

/// `localhost` or a loopback IP literal; the same rule `muse-mail` keeps for
/// its test-only plaintext mode.
fn is_loopback_host(host: &str) -> bool {
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    host.parse::<std::net::IpAddr>()
        .is_ok_and(|address| address.is_loopback())
}

/// The text of an item's content parts, joined the way both dialects read it,
/// so no parser spells the join itself.
fn message_text(item: &Value) -> String {
    item["content"]
        .as_array()
        .map(|parts| {
            parts
                .iter()
                .filter_map(|part| part["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

/// One tool call, whose arguments both dialects carry as a JSON string, so the
/// parse lives once instead of in each parser.
fn tool_call(id: &str, name: &str, arguments: &str) -> Result<ToolCall, ModelApiError> {
    let arguments =
        serde_json::from_str(arguments).map_err(|_| ModelApiError::InvalidToolArguments)?;
    Ok(ToolCall {
        id: id.to_owned(),
        name: name.to_owned(),
        arguments,
    })
}

fn parse_responses(payload: &Value) -> Result<AssistantTurn, ModelApiError> {
    let output = payload["output"]
        .as_array()
        .cloned()
        .ok_or(ModelApiError::InvalidResponse)?;
    let mut text_parts = Vec::new();
    let mut tool_calls = Vec::new();
    for item in &output {
        match item["type"].as_str() {
            Some("message") => {
                let text = message_text(item);
                if !text.is_empty() {
                    text_parts.push(text);
                }
            }
            Some("function_call") => {
                let id = item["call_id"]
                    .as_str()
                    .ok_or(ModelApiError::InvalidResponse)?;
                let name = item["name"]
                    .as_str()
                    .ok_or(ModelApiError::InvalidResponse)?;
                let arguments = item["arguments"]
                    .as_str()
                    .ok_or(ModelApiError::InvalidResponse)?;
                tool_calls.push(tool_call(id, name, arguments)?);
            }
            _ => {}
        }
    }

    Ok(AssistantTurn {
        output,
        text: (!text_parts.is_empty()).then(|| text_parts.join("\n")),
        tool_calls,
    })
}

#[cfg(test)]
pub(crate) mod mock {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc;
    use std::thread;

    /// One HTTP answer over a loopback listener, with the request sent back
    /// through the channel so a test can read the headers and body the client
    /// wrote.
    pub(crate) fn mock_server(
        response_body: impl Into<String>,
    ) -> (String, mpsc::Receiver<String>, thread::JoinHandle<()>) {
        let response_body = response_body.into();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (request_sender, request_receiver) = mpsc::channel();
        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut headers = String::new();
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" || line.is_empty() {
                    break;
                }
                headers.push_str(&line);
            }
            let content_length = headers
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("content-length")
                        .then(|| value.trim().parse::<usize>().unwrap())
                })
                .unwrap_or(0);
            let mut body = vec![0; content_length];
            reader.read_exact(&mut body).unwrap();
            request_sender
                .send(format!("{headers}\n{}", String::from_utf8(body).unwrap()))
                .unwrap();

            let mut stream = reader.into_inner();
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                response_body.len(),
                response_body
            )
            .unwrap();
        });
        (format!("http://{address}/"), request_receiver, server)
    }
}

#[cfg(test)]
mod tests {
    use super::{ModelApiError, ModelClient, ProviderConfig, ProviderKind};
    use crate::mock::mock_server;
    use serde_json::{Value, json};

    #[test]
    fn complete_uses_bearer_auth_and_parses_model_text() {
        let response = r#"{"id":"resp_1","status":"completed","output":[{"type":"reasoning","id":"rs_1","summary":[],"encrypted_content":"opaque reasoning state"},{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Hello from Muse Spark"}]}]}"#;
        let (endpoint, request_receiver, server) = mock_server(response);
        let client =
            ModelClient::with_endpoint(ProviderConfig::meta("test-key-never-in-body"), endpoint);
        let input = vec![json!({
            "role": "user",
            "content": [{"type": "input_text", "text": "Say hello"}]
        })];

        let turn = client
            .complete(&input, &[], "You are a Linux desktop assistant.")
            .unwrap();
        let request = request_receiver.recv().unwrap();
        server.join().unwrap();

        assert_eq!(turn.text.as_deref(), Some("Hello from Muse Spark"));
        assert!(turn.tool_calls.is_empty());
        assert_eq!(
            turn.output[0]["encrypted_content"],
            "opaque reasoning state"
        );
        assert!(request.starts_with("POST /v1/responses HTTP/1.1"));
        assert!(
            request
                .to_lowercase()
                .contains("authorization: bearer test-key-never-in-body")
        );
        let body_text = request.split("\n\n").nth(1).unwrap();
        assert!(!body_text.contains("test-key-never-in-body"));
        let body: Value = serde_json::from_str(body_text).unwrap();
        assert_eq!(body["model"], "muse-spark-1.3");
        assert_eq!(body["input"][0]["content"][0]["text"], "Say hello");
        assert_eq!(body["instructions"], "You are a Linux desktop assistant.");
        assert_eq!(body["store"], false);
        assert_eq!(body["include"][0], "reasoning.encrypted_content");
    }

    #[test]
    fn complete_parses_responses_function_calls_and_flat_tool_schemas() {
        let response = json!({
            "id": "resp_tool",
            "status": "completed",
            "output": [
                {"type": "reasoning", "id": "rs_tool", "summary": [], "encrypted_content": "opaque"},
                {
                    "type": "function_call",
                    "id": "fc_1",
                    "call_id": "call_search",
                    "name": "search_files",
                    "arguments": json!({"query": "meeting"}).to_string()
                }
            ]
        })
        .to_string();
        let (endpoint, request_receiver, server) = mock_server(response);
        let client = ModelClient::with_endpoint(ProviderConfig::meta("unit-test-key"), endpoint);
        let input =
            vec![json!({"role":"user","content":[{"type":"input_text","text":"Find notes"}]})];
        let tools = vec![json!({
            "type": "function",
            "name": "search_files",
            "parameters": {"type": "object", "properties": {"query": {"type": "string"}}}
        })];

        let turn = client
            .complete(&input, &tools, "Use read-only tools.")
            .unwrap();
        let request = request_receiver.recv().unwrap();
        server.join().unwrap();

        assert_eq!(turn.tool_calls.len(), 1);
        assert_eq!(turn.tool_calls[0].id, "call_search");
        assert_eq!(turn.tool_calls[0].name, "search_files");
        assert_eq!(turn.tool_calls[0].arguments["query"], "meeting");
        assert_eq!(turn.output[0]["encrypted_content"], "opaque");
        let body: Value = serde_json::from_str(request.split("\n\n").nth(1).unwrap()).unwrap();
        assert_eq!(body["tools"][0]["name"], "search_files");
        assert_eq!(body["store"], false);
    }

    #[test]
    fn plain_http_is_allowed_only_to_a_loopback_server() {
        let remote_http = ProviderConfig::new(
            "Remote",
            "http://example.com/v1/chat/completions",
            "model",
            ProviderKind::Chat,
            Some("key".into()),
        );
        assert!(matches!(
            ModelClient::new(remote_http),
            Err(ModelApiError::InsecureEndpoint)
        ));

        let remote_https = ProviderConfig::new(
            "Remote",
            "https://example.com/v1/chat/completions",
            "model",
            ProviderKind::Chat,
            Some("key".into()),
        );
        assert!(ModelClient::new(remote_https).is_ok());

        // A local server is the one place plain HTTP is right.
        assert!(ModelClient::new(ProviderConfig::ollama()).is_ok());

        let not_a_url = ProviderConfig::new(
            "Broken",
            "example.com",
            "model",
            ProviderKind::Chat,
            Some("key".into()),
        );
        assert!(matches!(
            ModelClient::new(not_a_url),
            Err(ModelApiError::InvalidEndpoint)
        ));

        assert!(matches!(
            ModelClient::new(ProviderConfig::meta("   ")),
            Err(ModelApiError::EmptyApiKey)
        ));
    }

    #[test]
    fn local_configs_pin_loopback_and_carry_no_key() {
        assert_eq!(
            ProviderConfig::ollama().endpoint(),
            "http://127.0.0.1:11434/v1/chat/completions"
        );
        assert_eq!(ProviderConfig::ollama().kind(), ProviderKind::Chat);
        assert_eq!(
            ProviderConfig::llama_cpp(9931).endpoint(),
            "http://127.0.0.1:9931/v1/chat/completions"
        );
        assert_eq!(
            ProviderConfig::lm_studio().endpoint(),
            "http://127.0.0.1:1234/v1/responses"
        );
        assert_eq!(ProviderConfig::lm_studio().kind(), ProviderKind::Responses);
        let debug = format!("{:?}", ProviderConfig::lm_studio());
        assert!(debug.contains("kind: Responses"), "{debug}");
        assert!(debug.contains("key: None"), "{debug}");
    }

    #[test]
    fn free_tier_configs_name_their_endpoint_and_redact_the_key() {
        let tiers = [
            (
                ProviderConfig::groq("groq-key-never-printed"),
                "Groq",
                "https://api.groq.com/openai/v1/chat/completions",
            ),
            (
                ProviderConfig::openrouter("openrouter-key-never-printed"),
                "OpenRouter",
                "https://openrouter.ai/api/v1/chat/completions",
            ),
            (
                ProviderConfig::cloudflare_workers_ai("account-id", "cf-key-never-printed"),
                "Cloudflare Workers AI",
                "https://api.cloudflare.com/client/v4/accounts/account-id/ai/v1/chat/completions",
            ),
            (
                ProviderConfig::gemini("gemini-key-never-printed"),
                "Gemini",
                "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions",
            ),
            (
                ProviderConfig::cohere("cohere-key-never-printed"),
                "Cohere",
                "https://api.cohere.ai/compatibility/v1/chat/completions",
            ),
        ];
        for (config, name, endpoint) in tiers {
            assert_eq!(config.display_name(), name);
            assert_eq!(config.endpoint(), endpoint);
            assert_eq!(config.kind(), ProviderKind::Chat);
            let debug = format!("{config:?}");
            assert!(!debug.contains("never-printed"), "{debug}");
            assert!(debug.contains("[redacted]"), "{debug}");
        }
    }
}
