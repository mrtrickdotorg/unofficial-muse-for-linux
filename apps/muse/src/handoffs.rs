//! Small handoffs: pages the app opens in the reader's browser.
//!
//! - **The Chrome extension.** 15.1 advertises it in Settings with an
//!   external-link affordance and opens `/chrome-extension` on the web; there
//!   is no in-app surface to build, and the extension itself lives in the
//!   reader's browser.
//! - **Invite redemption.** 15.1 redeems an invite by visiting
//!   `muse.ai/invite/<code>`; the codes are minted and spent on the server, so
//!   the app carries nothing but a code the reader pasted and a URL it builds
//!   from it.
//!
//! - **Feed links.** The app opens web links from cards outside the shell.
//!
//! None is a wire write: nothing here signs, spends, or stores a code. The
//! press opens a page in the reader's own browser -- never the in-app browser,
//! which is a second profile with its own sign-in -- and answers with the
//! address it opened, so the page paints the app's sentence rather than its
//! own.

/// Where the extension page lives: the path 15.1 opens, on Muse's own host.
pub(crate) const EXTENSION_URL: &str = "https://muse.ai/chrome-extension";

/// The invite page's prefix; the code is the only variable part.
pub(crate) const INVITE_URL_BASE: &str = "https://muse.ai/invite/";

/// The words both surfaces print, kept here so they cannot drift.
pub(crate) const EXTENSION_TITLE: &str = "Get the Muse Chrome extension";
pub(crate) const EXTENSION_NOTE: &str = "The extension lives in your browser, and Muse installs it from its own page. This opens that page; nothing is installed or signed in from here.";
pub(crate) const INVITE_NOTE: &str = "An invite is redeemed on Muse's own site. Paste the code and this opens the invite page in your browser: the app sends nothing and keeps no copy.";

/// The longest code the address bar will carry. A code is a URL path segment
/// minted by the server, so anything past this is a paste error, not a code.
const CODE_LIMIT: usize = 64;

/// Open the Chrome extension's page and answer with what happened.
pub(crate) fn extension() -> serde_json::Value {
    press(EXTENSION_URL, "the Chrome extension page")
}

/// Redeem a pasted code by opening its invite page. The code is validated
/// before it becomes a path segment: only the characters a server-minted code
/// can carry are let through, so a pasted sentence cannot smuggle a different
/// URL into the press.
pub(crate) fn invite(raw: &str) -> serde_json::Value {
    match code(raw) {
        Ok(code) => press(
            &format!("{INVITE_URL_BASE}{code}"),
            &format!("the invite page for {code}"),
        ),
        Err(refusal) => serde_json::json!({
            "ok": false,
            "url": serde_json::Value::Null,
            "sentence": refusal.clone(),
            "error": refusal,
        }),
    }
}

/// Open an absolute web link from the Feed, never another desktop URI scheme.
pub(crate) fn feed_link(raw: &str) -> serde_json::Value {
    match url::Url::parse(raw) {
        Ok(url) if matches!(url.scheme(), "http" | "https") => press(url.as_str(), "the Feed link"),
        _ => serde_json::json!({
            "ok": false,
            "error": "Only HTTP and HTTPS Feed links can open in your browser.",
        }),
    }
}

/// A pasted code, or the refusal that names what is wrong with it. Surrounding
/// whitespace is a paste artefact and is dropped; a code that arrived with its
/// own invite URL is taken by its code, because that is the same code.
pub(crate) fn code(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    let bare = trimmed
        .strip_prefix(INVITE_URL_BASE)
        .or_else(|| trimmed.strip_prefix("muse.ai/invite/"))
        .unwrap_or(trimmed)
        .trim_end_matches('/');
    if bare.is_empty() {
        return Err("Paste the invite code first.".to_owned());
    }
    if bare.len() > CODE_LIMIT {
        return Err(format!(
            "That is longer than an invite code: {CODE_LIMIT} characters is the limit."
        ));
    }
    if !bare
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(
            "An invite code carries only letters, digits, dashes and underscores.".to_owned(),
        );
    }
    Ok(bare.to_owned())
}

/// One press: build nothing but the address, hand it to the reader's browser,
/// and answer. Under `cfg(test)` the press records its address and opens
/// nothing -- a test round must never open a browser on the seat running it.
fn press(url: &str, what: &str) -> serde_json::Value {
    let opened = if cfg!(test) {
        true
    } else {
        gio::AppInfo::launch_default_for_uri(url, None::<&gio::AppLaunchContext>).is_ok()
    };
    let sentence = if opened {
        format!("Opened {what} in your browser.")
    } else {
        format!("No browser would open; {url} is the address.")
    };
    serde_json::json!({
        "ok": opened,
        "url": url,
        "sentence": sentence.clone(),
        "error": sentence,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_extension_press_answers_with_the_recorded_path() {
        let reply = extension();
        assert_eq!(reply["ok"], serde_json::json!(true));
        assert_eq!(reply["url"], serde_json::json!(EXTENSION_URL));
        assert_eq!(EXTENSION_URL, "https://muse.ai/chrome-extension");
        assert!(
            reply["sentence"]
                .as_str()
                .is_some_and(|line| line.contains("Chrome extension page"))
        );
    }

    #[test]
    fn a_code_becomes_one_path_segment() {
        let reply = invite("  abcDEF123-_  ");
        assert_eq!(reply["ok"], serde_json::json!(true));
        assert_eq!(
            reply["url"],
            serde_json::json!("https://muse.ai/invite/abcDEF123-_")
        );
        assert!(
            reply["sentence"]
                .as_str()
                .is_some_and(|line| line.contains("abcDEF123-_"))
        );
    }

    #[test]
    fn a_pasted_invite_url_is_the_same_code() {
        assert_eq!(code("https://muse.ai/invite/abc123").unwrap(), "abc123");
        assert_eq!(code("muse.ai/invite/abc123/").unwrap(), "abc123");
        assert_eq!(code("abc123").unwrap(), "abc123");
    }

    #[test]
    fn a_paste_that_is_not_a_code_is_refused_with_its_reason() {
        assert!(code("").unwrap_err().contains("Paste the invite code"));
        assert!(code("   ").unwrap_err().contains("Paste the invite code"));
        // The refusal names the rule, so a reader can fix the paste.
        assert!(code("two words").unwrap_err().contains("letters, digits"));
        assert!(code("a/b").unwrap_err().contains("letters, digits"));
        assert!(code("a?x=1").unwrap_err().contains("letters, digits"));
        assert!(code("é").unwrap_err().contains("letters, digits"));
        assert!(
            code(&"a".repeat(CODE_LIMIT + 1))
                .unwrap_err()
                .contains("longer than an invite code")
        );
        // The refused press still answers rather than raising, and carries no
        // URL for the page to paint.
        let reply = invite("two words");
        assert_eq!(reply["ok"], serde_json::json!(false));
        assert!(reply["url"].is_null());
        assert!(
            reply["error"]
                .as_str()
                .is_some_and(|line| line.contains("letters, digits"))
        );
    }

    #[test]
    fn the_words_name_the_product_and_the_address() {
        assert!(EXTENSION_TITLE.contains("Chrome extension"));
        assert!(EXTENSION_NOTE.contains("opens that page"));
        assert!(INVITE_NOTE.contains("your browser"));
        // A refused scheme or host never reaches the base: the prefix is a
        // constant and the code cannot carry `/` or `.`.
        assert_eq!(INVITE_URL_BASE, "https://muse.ai/invite/");
        assert!(code("..").is_err());
    }
}
