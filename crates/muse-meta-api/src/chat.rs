//! Chat Completions translation. The runtime's tool loop builds and replays
//! Responses-shaped items, so a Chat provider gets its history flattened into
//! role messages here, and its reply is reshaped into the output items the
//! runtime appends to the transcript. Nothing outside this module knows which
//! dialect a provider speaks.

use super::{AssistantTurn, ModelApiError, ProviderConfig, message_text, tool_call};
use serde_json::{Value, json};

/// The Chat Completions request body for one runtime call.
pub(crate) fn request_body(
    config: &ProviderConfig,
    input: &[Value],
    tools: &[Value],
    instructions: &str,
) -> Value {
    let mut body = json!({
        "model": config.model(),
        "messages": messages(input, instructions),
    });
    if !tools.is_empty() {
        body["tools"] = Value::Array(tools.iter().map(tool_schema).collect());
    }
    body
}

/// A flat Responses tool schema becomes Chat's nested `function` object. Chat has
/// no `strict` field of its own, so it is only carried when the runtime set it.
fn tool_schema(tool: &Value) -> Value {
    let mut function = json!({
        "name": tool["name"],
        "description": tool["description"],
        "parameters": tool["parameters"],
    });
    if let Some(strict) = tool.get("strict") {
        function["strict"] = strict.clone();
    }
    json!({"type": "function", "function": function})
}

/// The runtime's history as Chat role messages: the instructions become one
/// `system` message (Chat has no top-level `instructions`), a `function_call`
/// joins the assistant turn that made it as `tool_calls`, a
/// `function_call_output` becomes a `tool` message, encrypted reasoning is
/// dropped, and consecutive assistant messages merge, because a strict provider
/// (Gemini) refuses two in a row.
fn messages(input: &[Value], instructions: &str) -> Vec<Value> {
    let mut messages: Vec<Value> = vec![json!({"role": "system", "content": instructions})];
    for item in input {
        match item["type"].as_str() {
            Some("function_call") => {
                push_tool_call(
                    &mut messages,
                    json!({
                        "id": item["call_id"],
                        "type": "function",
                        "function": {
                            "name": item["name"],
                            "arguments": item["arguments"],
                        },
                    }),
                );
            }
            Some("function_call_output") => {
                let output = match item["output"].as_str() {
                    Some(text) => text.to_owned(),
                    None => item["output"].to_string(),
                };
                messages.push(json!({
                    "role": "tool",
                    "tool_call_id": item["call_id"],
                    "content": output,
                }));
            }
            // Encrypted reasoning is a Responses-only concept: Chat has nowhere
            // to put it and replaying it would be noise.
            Some("reasoning") => {}
            _ => {
                if let Some(role) = item["role"].as_str() {
                    push_message(&mut messages, role, message_text(item));
                }
            }
        }
    }
    messages
}

fn push_message(messages: &mut Vec<Value>, role: &str, content: String) {
    if role == "assistant"
        && let Some(last) = messages.last_mut()
        && last["role"] == "assistant"
        && last.get("tool_calls").is_none()
    {
        let merged = match last["content"].as_str() {
            Some(existing) if !existing.is_empty() && !content.is_empty() => {
                format!("{existing}\n\n{content}")
            }
            Some(existing) if !existing.is_empty() => existing.to_owned(),
            _ => content,
        };
        last["content"] = Value::String(merged);
        return;
    }
    messages.push(json!({"role": role, "content": content}));
}

fn push_tool_call(messages: &mut Vec<Value>, call: Value) {
    if let Some(last) = messages.last_mut()
        && last["role"] == "assistant"
    {
        if last.get("tool_calls").is_none() {
            last["tool_calls"] = Value::Array(Vec::new());
        }
        if let Some(calls) = last["tool_calls"].as_array_mut() {
            calls.push(call);
        }
        return;
    }
    messages.push(json!({"role": "assistant", "content": "", "tool_calls": [call]}));
}

/// The reply as Responses-shaped output items, so the runtime's history keeps
/// one shape whatever the provider answered.
pub(crate) fn parse_response(payload: &Value) -> Result<AssistantTurn, ModelApiError> {
    let message = &payload["choices"][0]["message"];
    if message.is_null() {
        return Err(ModelApiError::InvalidResponse);
    }
    let text = message["content"]
        .as_str()
        .filter(|text| !text.is_empty())
        .map(str::to_owned);
    let mut tool_calls = Vec::new();
    if let Some(calls) = message["tool_calls"].as_array() {
        for call in calls {
            let id = call["id"].as_str().ok_or(ModelApiError::InvalidResponse)?;
            let name = call["function"]["name"]
                .as_str()
                .ok_or(ModelApiError::InvalidResponse)?;
            let arguments = call["function"]["arguments"]
                .as_str()
                .ok_or(ModelApiError::InvalidResponse)?;
            tool_calls.push(tool_call(id, name, arguments)?);
        }
    }

    let mut output = Vec::new();
    if let Some(text) = &text {
        output.push(json!({
            "type": "message",
            "role": "assistant",
            "content": [{"type": "output_text", "text": text}],
        }));
    }
    for call in &tool_calls {
        output.push(json!({
            "type": "function_call",
            "id": format!("fc_{}", call.id),
            "call_id": call.id,
            "name": call.name,
            "arguments": call.arguments.to_string(),
        }));
    }

    Ok(AssistantTurn {
        output,
        text,
        tool_calls,
    })
}

#[cfg(test)]
mod tests {
    use super::{messages, parse_response, request_body};
    use crate::mock::mock_server;
    use crate::{ModelClient, ProviderConfig};
    use serde_json::{Value, json};

    fn input() -> Vec<Value> {
        vec![
            json!({"role": "user", "content": [{"type": "input_text", "text": "Find notes"}]}),
            json!({"role": "assistant", "content": [{"type": "output_text", "text": "first"}]}),
            json!({"role": "assistant", "content": [{"type": "output_text", "text": "second"}]}),
            json!({
                "type": "function_call",
                "id": "fc_1",
                "call_id": "call_search",
                "name": "search_files",
                "arguments": json!({"query": "meeting"}).to_string(),
            }),
            json!({
                "type": "function_call_output",
                "call_id": "call_search",
                "output": json!({"matches": []}).to_string(),
            }),
        ]
    }

    fn tools() -> Vec<Value> {
        vec![json!({
            "type": "function",
            "name": "search_files",
            "description": "Search filenames",
            "parameters": {"type": "object", "properties": {"query": {"type": "string"}}},
            "strict": true,
        })]
    }

    #[test]
    fn history_becomes_role_messages_with_one_system_turn() {
        let config = ProviderConfig::ollama();
        let body = request_body(&config, &input(), &tools(), "Use read-only tools.");
        let messages = body["messages"].as_array().unwrap();

        assert_eq!(messages[0]["role"], "system");
        assert_eq!(messages[0]["content"], "Use read-only tools.");
        assert!(body.get("instructions").is_none());
        assert_eq!(body["model"], "llama3.2");

        // Two assistant turns merge into one, and the tool call joins it.
        let assistant: Vec<&Value> = messages
            .iter()
            .filter(|message| message["role"] == "assistant")
            .collect();
        assert_eq!(assistant.len(), 1);
        assert_eq!(assistant[0]["content"], "first\n\nsecond");
        assert_eq!(
            assistant[0]["tool_calls"][0]["function"]["name"],
            "search_files"
        );
        assert_eq!(assistant[0]["tool_calls"][0]["id"], "call_search");

        let tool: Vec<&Value> = messages
            .iter()
            .filter(|message| message["role"] == "tool")
            .collect();
        assert_eq!(tool.len(), 1);
        assert_eq!(tool[0]["tool_call_id"], "call_search");

        // Chat's tools are nested, and the body carries no Responses-only
        // fields at all.
        assert_eq!(body["tools"][0]["type"], "function");
        assert_eq!(body["tools"][0]["function"]["name"], "search_files");
        assert_eq!(body["tools"][0]["function"]["strict"], true);
        let serialized = body.to_string();
        assert!(!serialized.contains("encrypted_content"));
        assert!(!serialized.contains("\"store\""));
    }

    #[test]
    fn chat_reply_becomes_responses_output_items() {
        let payload = json!({
            "id": "chatcmpl_1",
            "choices": [{
                "index": 0,
                "message": {
                    "role": "assistant",
                    "content": "On it.",
                    "tool_calls": [{
                        "id": "call_read",
                        "type": "function",
                        "function": {
                            "name": "read_text_file",
                            "arguments": json!({"path": "notes.txt"}).to_string()
                        }
                    }]
                },
                "finish_reason": "tool_calls"
            }]
        });

        let turn = parse_response(&payload).unwrap();
        assert_eq!(turn.text.as_deref(), Some("On it."));
        assert_eq!(turn.tool_calls.len(), 1);
        assert_eq!(turn.tool_calls[0].id, "call_read");
        assert_eq!(turn.tool_calls[0].name, "read_text_file");
        assert_eq!(turn.tool_calls[0].arguments["path"], "notes.txt");
        assert_eq!(turn.output[0]["type"], "message");
        assert_eq!(turn.output[0]["content"][0]["type"], "output_text");
        assert_eq!(turn.output[1]["type"], "function_call");
        assert_eq!(turn.output[1]["call_id"], "call_read");
        assert_eq!(
            serde_json::from_str::<Value>(turn.output[1]["arguments"].as_str().unwrap()).unwrap()["path"],
            "notes.txt"
        );

        assert!(parse_response(&json!({"choices": []})).is_err());
        let bad_arguments = json!({
            "choices": [{"message": {"content": null, "tool_calls": [{
                "id": "call_bad",
                "function": {"name": "read_text_file", "arguments": "not json"}
            }]}}]
        });
        assert!(parse_response(&bad_arguments).is_err());
    }

    #[test]
    fn a_chat_provider_posts_to_chat_completions_and_parses_the_reply() {
        let response = json!({
            "choices": [{"message": {"role": "assistant", "content": "All done."}}]
        })
        .to_string();
        let (endpoint, request_receiver, server) = mock_server(response);
        let client = ModelClient::with_endpoint(
            ProviderConfig::local(
                "Ollama",
                crate::OLLAMA_PORT,
                "llama3.2",
                crate::ProviderKind::Chat,
            ),
            endpoint,
        );

        let turn = client
            .complete(&input(), &tools(), "Use read-only tools.")
            .unwrap();
        let request = request_receiver.recv().unwrap();
        server.join().unwrap();

        assert_eq!(turn.text.as_deref(), Some("All done."));
        assert!(turn.tool_calls.is_empty());
        assert!(request.starts_with("POST /v1/chat/completions HTTP/1.1"));
        let body: Value = serde_json::from_str(request.split("\n\n").nth(1).unwrap()).unwrap();
        assert_eq!(body["messages"][0]["role"], "system");
        assert_eq!(body["messages"][0]["content"], "Use read-only tools.");
        assert_eq!(body["tools"][0]["function"]["name"], "search_files");
        assert!(body.get("instructions").is_none());
    }

    #[test]
    fn an_empty_history_keeps_only_the_system_turn() {
        let messages = messages(&[], "Be brief.");
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0]["role"], "system");
    }
}
