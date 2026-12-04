//! The app's own model providers, beside the account's picker: the three local
//! servers on this machine (keyless, plain HTTP on loopback only) and the keyed
//! free tiers. A key lives here, in process memory only -- never a config file,
//! the keyring, an environment variable, a log or an error -- and nothing here
//! serializes one. A provider is a third, addable model source: the account's
//! own `auto/auto` picker and its `model.set` path are untouched.

use muse_account::HistoryMessage;
use muse_agent_runtime::{AgentSession, ToolPolicy};
use muse_meta_api::{ModelClient, ProviderConfig};
use serde::Serialize;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};

/// One provider this app can name: the id a press and a command use, the label
/// both surfaces print, and whether it needs a key (the local servers do not).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Provider {
    pub id: &'static str,
    pub label: &'static str,
    pub keyed: bool,
}

/// The providers in the order both surfaces list them: the local servers first,
/// so a reader with no account for a key can still use one.
pub(crate) const PROVIDERS: [Provider; 8] = [
    Provider {
        id: "ollama",
        label: "Ollama",
        keyed: false,
    },
    Provider {
        id: "llama_cpp",
        label: "llama.cpp",
        keyed: false,
    },
    Provider {
        id: "lm_studio",
        label: "LM Studio",
        keyed: false,
    },
    Provider {
        id: "groq",
        label: "Groq",
        keyed: true,
    },
    Provider {
        id: "openrouter",
        label: "OpenRouter",
        keyed: true,
    },
    Provider {
        id: "cloudflare_workers_ai",
        label: "Cloudflare Workers AI",
        keyed: true,
    },
    Provider {
        id: "gemini",
        label: "Gemini",
        keyed: true,
    },
    Provider {
        id: "cohere",
        label: "Cohere",
        keyed: true,
    },
];

/// The id that means "no provider": the sheet's own word, so a reader can go
/// back to the account's model without clearing a key they typed.
pub(crate) const NONE: &str = "none";

fn provider(id: &str) -> Option<&'static Provider> {
    PROVIDERS.iter().find(|provider| provider.id == id)
}

fn label(id: &str) -> String {
    provider(id)
        .map(|provider| provider.label.to_owned())
        .unwrap_or_else(|| id.to_owned())
}

/// The keys the sheet typed, in process memory only. `Debug` prints which
/// providers hold one, never a key, and there is no `Serialize`: a snapshot
/// that leaves this process carries the configured flag, not the secret.
#[derive(Default)]
pub(crate) struct Keys {
    keys: BTreeMap<&'static str, String>,
    /// Cloudflare Workers AI's own account id: it is part of that provider's
    /// endpoint, and the one free tier that needs anything beside a key.
    account: Option<String>,
}

impl fmt::Debug for Keys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Keys")
            .field("providers", &self.keys.keys().collect::<Vec<_>>())
            .field("account", &self.account.as_ref().map(|_| "[redacted]"))
            .finish()
    }
}

impl Keys {
    /// Hold one provider's key, replacing an earlier one. The refusals are the
    /// sheet's own words and never echo the key they were about.
    pub fn set(&mut self, id: &str, key: &str, account: &str) -> Result<(), String> {
        let provider =
            provider(id).ok_or_else(|| "That provider is not one this app knows.".to_owned())?;
        if !provider.keyed {
            return Err(format!(
                "{} needs no key: it runs on this machine.",
                provider.label
            ));
        }
        let key = key.trim();
        if key.is_empty() {
            return Err("Type a key first.".to_owned());
        }
        if key.len() > 512 {
            return Err("That key is longer than any provider issues.".to_owned());
        }
        if key.chars().any(char::is_control) {
            return Err("That key carries a control character.".to_owned());
        }
        self.keys.insert(provider.id, key.to_owned());
        if provider.id == "cloudflare_workers_ai" {
            let account = account.trim();
            self.account = (!account.is_empty()).then(|| account.to_owned());
        }
        Ok(())
    }

    /// Drop one provider's key. The answer says whether one was held, so the
    /// sheet's line is the app's own state rather than a guess.
    pub fn clear(&mut self, id: &str) -> bool {
        self.keys.remove(id).is_some()
    }

    pub fn has(&self, id: &str) -> bool {
        self.keys.contains_key(id)
    }

    fn key(&self, id: &str) -> Result<String, String> {
        self.keys
            .get(id)
            .cloned()
            .ok_or_else(|| format!("{} has no key in this process yet.", label(id)))
    }

    /// One provider's config, or why it cannot run. A local server needs no
    /// key; a keyed tier without one is reported as unconfigured instead of
    /// being attempted, and no sentence here carries a key.
    pub fn config(&self, id: &str) -> Result<ProviderConfig, String> {
        match id {
            "ollama" => Ok(ProviderConfig::ollama()),
            // The port is `muse-meta-api`'s own default: the sheet reads it
            // there instead of keeping a second copy that could drift.
            "llama_cpp" => Ok(ProviderConfig::llama_cpp(muse_meta_api::LLAMA_CPP_PORT)),
            "lm_studio" => Ok(ProviderConfig::lm_studio()),
            "groq" => Ok(ProviderConfig::groq(self.key("groq")?)),
            "openrouter" => Ok(ProviderConfig::openrouter(self.key("openrouter")?)),
            "gemini" => Ok(ProviderConfig::gemini(self.key("gemini")?)),
            "cohere" => Ok(ProviderConfig::cohere(self.key("cohere")?)),
            "cloudflare_workers_ai" => {
                let key = self.key("cloudflare_workers_ai")?;
                let account = self
                    .account
                    .as_deref()
                    .ok_or_else(|| "Cloudflare Workers AI needs its account id.".to_owned())?;
                Ok(ProviderConfig::cloudflare_workers_ai(account, key))
            }
            _ => Err("That provider is not one this app knows.".to_owned()),
        }
    }
}

/// One provider as both surfaces list it: the id, the label, whether it needs
/// a key and whether one is held -- the flag, never the key itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct ProviderRow {
    pub id: &'static str,
    pub label: &'static str,
    pub keyed: bool,
    pub configured: bool,
}

/// The providers' sheet state: the rows above and the provider a turn would
/// use (`None` for the account's own model).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct ProvidersView {
    pub providers: Vec<ProviderRow>,
    pub selected: Option<&'static str>,
}

/// Project the held keys and selection into the sheet's rows. Pure, so the
/// configured flags can be checked without a window -- and the result has no
/// field a key could travel in.
pub(crate) fn view_from(keys: &Keys, selected: Option<&'static str>) -> ProvidersView {
    ProvidersView {
        providers: PROVIDERS
            .iter()
            .map(|provider| ProviderRow {
                id: provider.id,
                label: provider.label,
                keyed: provider.keyed,
                configured: !provider.keyed || keys.has(provider.id),
            })
            .collect(),
        selected,
    }
}

thread_local! {
    static KEYS: RefCell<Keys> = RefCell::new(Keys::default());
    static SELECTED: RefCell<Option<&'static str>> = const { RefCell::new(None) };
}

/// The providers' state as the Models pane's sheet reads it.
pub(crate) fn view() -> ProvidersView {
    let selected = SELECTED.with(|selected| *selected.borrow());
    KEYS.with(|keys| view_from(&keys.borrow(), selected))
}

/// Hold one key typed on the sheet, in this process only.
pub(crate) fn enter_key(id: &str, key: &str, account: &str) -> Result<(), String> {
    KEYS.with(|keys| keys.borrow_mut().set(id, key, account))
}

/// Clear one provider's key, so the sheet shows it unconfigured again.
pub(crate) fn clear_key(id: &str) -> Result<bool, String> {
    if provider(id).is_none() {
        return Err("That provider is not one this app knows.".to_owned());
    }
    if SELECTED.with(|selected| *selected.borrow()) == Some(id) {
        SELECTED.with(|selected| *selected.borrow_mut() = None);
    }
    Ok(KEYS.with(|keys| keys.borrow_mut().clear(id)))
}

/// Choose the provider a turn uses, or `none` for the account's own model. An
/// unknown id is refused before anything is selected.
pub(crate) fn select(id: &str) -> Result<(), String> {
    if id == NONE {
        SELECTED.with(|selected| *selected.borrow_mut() = None);
        return Ok(());
    }
    let chosen =
        provider(id).ok_or_else(|| "That provider is not one this app knows.".to_owned())?;
    SELECTED.with(|selected| *selected.borrow_mut() = Some(chosen.id));
    Ok(())
}

pub(crate) fn selected() -> Option<&'static str> {
    SELECTED.with(|selected| *selected.borrow())
}

/// The chosen provider's config, or why the turn cannot run. An unconfigured
/// provider is reported here, before a thread starts, so nothing is attempted.
pub(crate) fn config_for(id: &str) -> Result<ProviderConfig, String> {
    KEYS.with(|keys| keys.borrow().config(id))
}

/// One whole turn with the conversation's own session: the provider's client
/// and the harness's session, carried in and handed back so the next turn
/// remembers this one. The app calls this from a worker thread, so a slow
/// provider never holds a paint; a test calls it against a loopback mock.
pub(crate) fn one_turn(
    mut session: AgentSession,
    config: &ProviderConfig,
    prompt: &str,
) -> (AgentSession, Result<String, String>) {
    let client = match ModelClient::new(config.clone()) {
        Ok(client) => client,
        Err(error) => return (session, Err(error.to_string())),
    };
    let answer = session
        .run_turn(&client, prompt, None, ToolPolicy::default(), |_| {})
        .map_err(|error| error.to_string())
        .and_then(|answer| {
            (!answer.text.trim().is_empty())
                .then_some(answer.text)
                .ok_or_else(|| "The model returned no words.".to_owned())
        });
    (session, answer)
}

/// The provider turn's session, held with the thread it belongs to: it
/// travels to the worker and back so a follow-up remembers the turns
/// before it, and it is handed out only to the thread whose transcript
/// the window shows.
pub(crate) type TurnSession = RefCell<Option<(Option<String>, AgentSession)>>;

/// The session for a turn on `scope`: the one the last turn on that thread
/// handed back, or a fresh one. The held session is moved out, so only the
/// worker owns it until the answer comes back.
pub(crate) fn take_turn(held: &TurnSession, scope: &Option<String>) -> AgentSession {
    match held.borrow_mut().take() {
        Some((thread, session)) if thread == *scope => session,
        _ => AgentSession::new(),
    }
}

/// Hand the session back with the thread it belongs to.
pub(crate) fn keep_turn(held: &TurnSession, scope: &Option<String>, session: AgentSession) {
    *held.borrow_mut() = Some((scope.clone(), session));
}

/// Leave the held session behind: the window no longer shows that thread,
/// so the next turn, whichever thread it is on, starts with nothing.
pub(crate) fn forget_turn(held: &TurnSession) {
    *held.borrow_mut() = None;
}

/// Whether a turn that began on `scope` may still paint into the window:
/// only while the transcript it shows is the thread the turn began on.
pub(crate) fn still_shows(scope: &Option<String>, shown: Option<&String>) -> bool {
    shown == scope.as_ref()
}

static NEXT_ROW: AtomicU64 = AtomicU64::new(0);

fn message(id: String, role: &str, text: &str) -> HistoryMessage {
    HistoryMessage {
        message_id: id,
        seq: 0,
        role: role.to_owned(),
        text: text.to_owned(),
        timestamp: None,
        status: None,
        options: Vec::new(),
        selected_option: None,
        attachments: Vec::new(),
        reply_to_message_id: None,
        reply_to_text: None,
    }
}

/// One finished provider turn as the transcript's own rows: the reader's
/// words and the model's answer. The app appends these to the held history
/// and repaints from it, which is what the native list and the page both
/// render from. Ids are this process's own (a provider turn is not a service
/// message), so a later history read cannot collide with them.
pub(crate) fn turn_rows(prompt: &str, answer: &str) -> Vec<HistoryMessage> {
    let next = NEXT_ROW.fetch_add(2, Ordering::Relaxed);
    vec![
        message(format!("provider-{next}"), "user", prompt),
        message(format!("provider-{}", next + 1), "assistant", answer),
    ]
}

#[cfg(test)]
mod tests {
    use super::{AgentSession, Keys, one_turn, provider, select, selected, view_from};
    use muse_meta_api::{ProviderConfig, ProviderKind};
    use serde_json::{Value, json};
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc;

    /// A loopback Chat Completions server: one answer, with the request it saw
    /// sent back through the channel. `Connection: close`, so the client hangs
    /// up after it.
    fn chat_server(
        answers: Vec<String>,
    ) -> (u16, mpsc::Receiver<String>, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (request_sender, request_receiver) = mpsc::channel();
        let server = std::thread::spawn(move || {
            for answer in answers {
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
                let length = headers
                    .lines()
                    .find_map(|line| {
                        let (name, value) = line.split_once(':')?;
                        name.eq_ignore_ascii_case("content-length")
                            .then(|| value.trim().parse::<usize>().unwrap())
                    })
                    .unwrap_or(0);
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                request_sender
                    .send(format!("{headers}\n{}", String::from_utf8(body).unwrap()))
                    .unwrap();
                let mut stream = reader.into_inner();
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    answer.len(),
                    answer
                )
                .unwrap();
            }
        });
        (port, request_receiver, server)
    }

    #[test]
    fn a_typed_key_is_held_in_memory_and_never_serialized() {
        let mut keys = Keys::default();
        keys.set("groq", "  gsk_live_secret_do_not_log  ", "")
            .unwrap();
        assert!(keys.has("groq"));
        // Neither the store's Debug nor the sheet's snapshot carries the key.
        let printed = format!("{keys:?}");
        assert!(!printed.contains("gsk_live_secret"), "{printed}");
        let snapshot = serde_json::to_string(&view_from(&keys, Some("groq"))).unwrap();
        assert!(!snapshot.contains("gsk_live_secret"), "{snapshot}");
        assert!(snapshot.contains("\"configured\":true"), "{snapshot}");
        // The config holds it in memory only, and prints it redacted.
        let config = keys.config("groq").unwrap();
        assert_eq!(config.kind(), ProviderKind::Chat);
        let config_debug = format!("{config:?}");
        assert!(!config_debug.contains("gsk_live_secret"), "{config_debug}");
        // Clearing takes it back out, and no config follows.
        assert!(keys.clear("groq"));
        assert!(!keys.has("groq"));
        assert_eq!(
            keys.config("groq").unwrap_err(),
            "Groq has no key in this process yet."
        );
        // A blank or oversized key is refused without echoing it.
        assert_eq!(
            keys.set("groq", "   ", "").unwrap_err(),
            "Type a key first."
        );
        let long = "k".repeat(513);
        assert_eq!(
            keys.set("groq", &long, "").unwrap_err(),
            "That key is longer than any provider issues."
        );
        // A local server needs no key and never takes one.
        assert_eq!(
            keys.set("ollama", "anything", "").unwrap_err(),
            "Ollama needs no key: it runs on this machine."
        );
        // Cloudflare Workers AI is the one tier that also needs its account.
        keys.set("cloudflare_workers_ai", "cf-key", " ").unwrap();
        assert_eq!(
            keys.config("cloudflare_workers_ai").unwrap_err(),
            "Cloudflare Workers AI needs its account id."
        );
        keys.set("cloudflare_workers_ai", "cf-key", "acct-1")
            .unwrap();
        assert!(keys.config("cloudflare_workers_ai").is_ok());
    }

    /// The JSON body one request carried.
    fn request_body(request: &str) -> Value {
        serde_json::from_str(request.split("\n\n").nth(1).unwrap()).unwrap()
    }

    /// The user turns one request carried, in order.
    fn user_turns(body: &Value) -> Vec<String> {
        body["messages"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|message| message["role"] == "user")
            .map(|message| message["content"].as_str().unwrap().to_owned())
            .collect()
    }

    /// Whether a request carried any assistant turn at all.
    fn carries_an_answer(body: &Value) -> bool {
        body["messages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|message| message["role"] == "assistant")
    }

    #[test]
    fn a_chosen_provider_runs_one_turn_and_its_answer_reaches_the_rows() {
        let answer = json!({
            "choices": [{"message": {"role": "assistant", "content": "The notes are in the folder."}}]
        })
        .to_string();
        let (port, requests, server) = chat_server(vec![answer]);
        // The provider is a Chat-dialect one, pointed at the loopback mock the
        // same way `local` builds a real local server's endpoint.
        let config = ProviderConfig::local("Mock", port, "mock-model", ProviderKind::Chat);
        let (_, words) = one_turn(AgentSession::new(), &config, "Find my meeting notes.");
        let words = words.unwrap();
        let request = requests.recv().unwrap();
        server.join().unwrap();
        assert_eq!(words, "The notes are in the folder.");
        assert!(
            request.starts_with("POST /v1/chat/completions HTTP/1.1"),
            "{request}"
        );
        let body: Value = serde_json::from_str(request.split("\n\n").nth(1).unwrap()).unwrap();
        let messages = body["messages"].as_array().unwrap();
        assert_eq!(messages[0]["role"], "system");
        assert_eq!(messages.last().unwrap()["role"], "user");
        assert_eq!(
            messages.last().unwrap()["content"],
            "Find my meeting notes."
        );
        // The request is Chat-shaped, never the Responses body: no `input`,
        // no `store` and no encrypted reasoning.
        assert!(body.get("input").is_none(), "{body}");
        assert!(body.get("store").is_none(), "{body}");
        // The answer lands in the very rows the transcript renders from:
        // the app appends this to its history and rebuilds the rows the
        // native list and the page both paint.
        let history = super::turn_rows("Find my meeting notes.", &words);
        let rows = crate::pages::held_chat_from(&crate::chat::build_rows(&history));
        let last = rows.last().unwrap();
        assert_eq!(last.kind, "message");
        assert_eq!(last.role, "assistant");
        assert_eq!(last.text, words);
        assert_eq!(rows[rows.len() - 2].role, "user");
        assert_eq!(rows[rows.len() - 2].text, "Find my meeting notes.");
    }

    #[test]
    fn a_follow_up_turn_carries_the_conversation_into_its_request() {
        let first = json!({
            "choices": [{"message": {"role": "assistant", "content": "The notes are in the folder."}}]
        })
        .to_string();
        let second = json!({
            "choices": [{"message": {"role": "assistant", "content": "The folder is Documents."}}]
        })
        .to_string();
        let (port, requests, server) = chat_server(vec![first, second]);
        let config = ProviderConfig::local("Mock", port, "mock-model", ProviderKind::Chat);

        let (session, words) = one_turn(AgentSession::new(), &config, "Find my meeting notes.");
        assert_eq!(words.unwrap(), "The notes are in the folder.");
        let first_request = requests.recv().unwrap();
        let first_body = request_body(&first_request);
        let first_messages = first_body["messages"].as_array().unwrap();
        // The first turn starts with nothing before it: no answer of its own
        // is in the request it sends.
        assert_eq!(
            first_messages
                .iter()
                .filter(|message| message["role"] == "assistant")
                .count(),
            0,
            "{first_body}"
        );
        assert!(
            first_messages
                .iter()
                .any(|message| message["role"] == "user"
                    && message["content"] == "Find my meeting notes."),
            "{first_body}"
        );

        // The follow-up carries the first exchange: the harness remembers
        // the turns before this one, in the same request shape both windows
        // render from.
        let (_, words) = one_turn(session, &config, "Which folder?");
        assert_eq!(words.unwrap(), "The folder is Documents.");
        let second_request = requests.recv().unwrap();
        server.join().unwrap();
        let second_body = request_body(&second_request);
        let second_messages = second_body["messages"].as_array().unwrap();
        let assistant: Vec<&Value> = second_messages
            .iter()
            .filter(|message| message["role"] == "assistant")
            .collect();
        assert_eq!(assistant.len(), 1);
        assert_eq!(assistant[0]["content"], "The notes are in the folder.");
        assert!(
            second_messages
                .iter()
                .any(|message| message["role"] == "user"
                    && message["content"] == "Find my meeting notes."),
            "{second_body}"
        );
        assert!(
            second_messages
                .iter()
                .any(|message| message["role"] == "user" && message["content"] == "Which folder?"),
            "{second_body}"
        );
    }

    #[test]
    fn the_session_never_carries_across_threads() {
        let answer = json!({
            "choices": [{"message": {"role": "assistant", "content": "The notes are in the folder."}}]
        })
        .to_string();
        let (port, requests, server) = chat_server(vec![answer.clone(), answer.clone(), answer]);
        let config = ProviderConfig::local("Mock", port, "mock-model", ProviderKind::Chat);
        let held = super::TurnSession::default();

        let session = super::take_turn(&held, &Some("first".to_owned()));
        let (session, _) = one_turn(session, &config, "Find my meeting notes.");
        super::keep_turn(&held, &Some("first".to_owned()), session);
        let first_request = requests.recv().unwrap();

        // A turn on another thread is handed a fresh session: the one the
        // first thread's turn handed back is not carried over.
        let session = super::take_turn(&held, &Some("second".to_owned()));
        let (session, _) = one_turn(session, &config, "Which folder?");
        super::keep_turn(&held, &Some("second".to_owned()), session);
        let second_request = requests.recv().unwrap();

        // Leaving the thread forgets its session: coming back starts fresh.
        super::forget_turn(&held);
        let session = super::take_turn(&held, &Some("first".to_owned()));
        let (_, _) = one_turn(session, &config, "Any other folder?");
        let third_request = requests.recv().unwrap();
        server.join().unwrap();

        assert!(!carries_an_answer(&request_body(&first_request)));
        let second = request_body(&second_request);
        assert!(!carries_an_answer(&second), "{second}");
        assert_eq!(user_turns(&second), vec!["Which folder?".to_owned()]);
        let third = request_body(&third_request);
        assert!(!carries_an_answer(&third), "{third}");
        assert_eq!(user_turns(&third), vec!["Any other folder?".to_owned()]);
    }

    #[test]
    fn an_answer_lands_only_while_its_thread_is_the_one_shown() {
        let begun = Some("first".to_owned());
        let same = Some("first".to_owned());
        assert!(super::still_shows(&begun, same.as_ref()));
        let other = Some("second".to_owned());
        assert!(!super::still_shows(&begun, other.as_ref()));
        assert!(!super::still_shows(&begun, None));
    }

    #[test]
    fn the_local_ports_are_read_from_one_owner() {
        use muse_meta_api::{LLAMA_CPP_PORT, LM_STUDIO_PORT, OLLAMA_PORT};
        let keys = Keys::default();
        for (id, port, path) in [
            ("ollama", OLLAMA_PORT, "/v1/chat/completions"),
            ("llama_cpp", LLAMA_CPP_PORT, "/v1/chat/completions"),
            ("lm_studio", LM_STUDIO_PORT, "/v1/responses"),
        ] {
            assert_eq!(
                keys.config(id).unwrap().endpoint(),
                format!("http://127.0.0.1:{port}{path}"),
                "{id}"
            );
        }
        // The probe names the same three ports, so the sheet and the
        // Models line cannot show different defaults.
        let line = muse_agent_runtime::local_providers::servers_line();
        assert!(
            line.contains(&format!("Ollama {OLLAMA_PORT}"))
                || line.contains(&format!("Ollama ({OLLAMA_PORT})")),
            "{line}"
        );
        assert!(line.contains(&LM_STUDIO_PORT.to_string()), "{line}");
    }

    #[test]
    fn an_unconfigured_provider_is_reported_and_nothing_is_attempted() {
        let keys = Keys::default();
        assert_eq!(
            keys.config("gemini").unwrap_err(),
            "Gemini has no key in this process yet."
        );
        assert!(provider("gemini").is_some());
        assert!(provider("not-a-provider").is_none());
        assert_eq!(
            keys.config("not-a-provider").unwrap_err(),
            "That provider is not one this app knows."
        );
        // Selecting an unknown provider is refused before anything is chosen.
        assert_eq!(
            select("not-a-provider").unwrap_err(),
            "That provider is not one this app knows."
        );
        assert_eq!(selected(), None);
    }
}
