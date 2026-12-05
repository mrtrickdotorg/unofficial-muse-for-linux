//! Local model servers the harness can reach beside the account's own picker:
//! a loopback TCP probe and nothing more. It lives here because the harness
//! owns the providers: `muse-meta-api`'s local provider configs are its
//! constructors' own endpoints, and both this probe and the app's sheet read
//! that crate's one set of port constants rather than each keeping a copy, so a
//! port change happens there once. No HTTP request, key or model id crosses the
//! wire, and a probe proves a listening port, not a loaded model.

use muse_meta_api::{LLAMA_CPP_PORT, LM_STUDIO_PORT, OLLAMA_PORT};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

const PROBE_TIMEOUT: Duration = Duration::from_millis(150);

/// The local servers this port knows how to reach, in the order the line lists
/// them. The ports are `muse-meta-api`'s own constants, the same ones its
/// local provider configs build their endpoints from.
const LOCAL_SERVERS: [(&str, u16); 3] = [
    ("Ollama", OLLAMA_PORT),
    ("llama.cpp", LLAMA_CPP_PORT),
    ("LM Studio", LM_STUDIO_PORT),
];

/// The line a Models pane paints under the account's own model sentence: a
/// second, additive source, so an empty account listing still names where a
/// model can come from. "Listening" is all a probe proves, never a loaded
/// model.
pub fn servers_line() -> String {
    line(&probe())
}

fn probe() -> Vec<(&'static str, u16)> {
    LOCAL_SERVERS
        .into_iter()
        .filter(|(_, port)| listening(*port))
        .collect()
}

fn line(listening: &[(&str, u16)]) -> String {
    if listening.is_empty() {
        let known = LOCAL_SERVERS
            .iter()
            .map(|(name, port)| format!("{name} {port}"))
            .collect::<Vec<_>>()
            .join(", ");
        return format!("No local model server is listening ({known})");
    }
    let found = listening
        .iter()
        .map(|(name, port)| format!("{name} ({port})"))
        .collect::<Vec<_>>()
        .join(", ");
    format!("Local model server(s) listening: {found}")
}

/// One `127.0.0.1` connection attempt: a listener answers, and no HTTP
/// request, key or model is involved.
fn listening(port: u16) -> bool {
    let Ok(address) = format!("127.0.0.1:{port}").parse::<SocketAddr>() else {
        return false;
    };
    TcpStream::connect_timeout(&address, PROBE_TIMEOUT).is_ok()
}

#[cfg(test)]
mod tests {
    use super::{LLAMA_CPP_PORT, LM_STUDIO_PORT, OLLAMA_PORT, line, listening};

    #[test]
    fn a_listening_port_answers_and_a_closed_one_does_not() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        assert!(listening(port));
        drop(listener);
        assert!(!listening(port));
    }

    #[test]
    fn the_line_names_the_servers_found_beside_the_ones_it_did_not() {
        assert_eq!(
            line(&[]),
            format!(
                "No local model server is listening (Ollama {OLLAMA_PORT}, llama.cpp {LLAMA_CPP_PORT}, LM Studio {LM_STUDIO_PORT})"
            )
        );
        assert_eq!(
            line(&[("Ollama", OLLAMA_PORT), ("LM Studio", LM_STUDIO_PORT)]),
            format!(
                "Local model server(s) listening: Ollama ({OLLAMA_PORT}), LM Studio ({LM_STUDIO_PORT})"
            )
        );
    }
}
