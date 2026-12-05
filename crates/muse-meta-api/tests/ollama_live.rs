//! Live smoke test: one real turn against the Ollama server on this machine,
//! so the Chat Completions path is exercised against a real server rather
//! than only the loopback mock. Ollama serves plain HTTP on loopback, the one
//! place the endpoint policy allows in the clear.
//!
//! The model is discovered, not named: the test reads Ollama's own model list
//! (`/api/tags`) and asks the first non-embedding chat model that is already
//! pulled. It skips instead of failing when nothing answers on the port or no
//! chat model is pulled, because CI and most machines run no local model
//! server. Test output is captured, so read the skip with:
//!
//! ```sh
//! cargo test -p muse-meta-api --test ollama_live --locked -- --nocapture
//! ```

use muse_meta_api::{ModelClient, ProviderConfig, ProviderKind};
use serde_json::{Value, json};
use std::time::Duration;

const DISCOVERY_TIMEOUT: Duration = Duration::from_secs(2);
/// A chat model is chosen by name instead of taken as the first listed:
/// an embedding model (`nomic-embed-text`, `mxbai-embed-large`, ...) answers
/// a chat request with a 400 and a cloud model (`*-cloud`) needs a signed-in
/// account -- a heuristic, the one part of this test that is not the wire.
const NON_CHAT_MARKERS: [&str; 4] = ["embed", "minilm", "bge", "-cloud"];

#[test]
fn a_real_ollama_server_answers_one_turn() {
    let server = format!("http://127.0.0.1:{}", muse_meta_api::OLLAMA_PORT);
    let models = match pulled_models(&server) {
        Ok(models) => models,
        Err(error) if error.is_connect() => {
            println!("skipped: nothing answers on {server}; start Ollama to run this smoke test");
            return;
        }
        Err(error) => panic!("{server}/api/tags did not answer a model list: {error}"),
    };
    let model = models
        .iter()
        .find(|name| !NON_CHAT_MARKERS.iter().any(|marker| name.contains(marker)));
    let Some(model) = model else {
        println!(
            "skipped: {server} answers but has no chat model pulled ({models:?}); \
             `ollama pull llama3.2` to run this smoke test"
        );
        return;
    };

    let client = ModelClient::new(ProviderConfig::local(
        "Ollama",
        muse_meta_api::OLLAMA_PORT,
        model.as_str(),
        ProviderKind::Chat,
    ))
    .unwrap();
    let name = client.config().display_name();
    let input = vec![json!({
        "role": "user",
        "content": [{"type": "input_text", "text": "Reply with the single word pong."}]
    })];

    let turn = client
        .complete(
            &input,
            &[],
            "You are a smoke test for a local model server.",
        )
        .unwrap_or_else(|error| panic!("the live {name} turn using {model} failed: {error}"));
    let text = turn.text.as_deref().unwrap_or_default().trim();
    println!("{name} answered the live turn using {model} with {text:?}");
    assert!(
        !text.is_empty(),
        "the live {name} answer from {model} carried no text: {:?}",
        turn.output
    );
}

/// Ollama's pulled model names, in the order it lists them.
fn pulled_models(server: &str) -> Result<Vec<String>, reqwest::Error> {
    let tags: Value = reqwest::blocking::Client::new()
        .get(format!("{server}/api/tags"))
        .timeout(DISCOVERY_TIMEOUT)
        .send()?
        .error_for_status()?
        .json()?;
    Ok(tags["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|model| model["name"].as_str().map(str::to_owned))
        .collect())
}
