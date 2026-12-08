//! The window-state file's format, as the shell window writes it.
//!
//! The shell window is its own process (`apps/muse-window`) and owns both
//! writing and reading `$XDG_CONFIG_HOME/unofficial-muse-for-linux/window-state.json`.
//! This process no longer opens a window of its own, so the only thing left to
//! keep honest here is the shape of the file: the decode/encode pair below
//! pins the fields and the minimum a launch will restore. It is compiled for
//! tests only -- nothing in the binary reads or writes window geometry.
//!
//! A saved position is optional: the window cannot place itself, so it keeps
//! whatever the Tauri window last wrote and never invents one.

/// What the file remembers. `x`/`y` are optional: this window cannot place
/// itself, so it keeps whatever position the Tauri window last wrote.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Geometry {
    pub width: i32,
    pub height: i32,
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub maximized: bool,
}

/// The smallest window the shell still reads in: every page stays listed and
/// History scrolls below them.
#[cfg(test)]
pub(crate) const MIN_WIDTH: i32 = 900;
#[cfg(test)]
pub(crate) const MIN_HEIGHT: i32 = 600;

/// The file's own text as geometry: a size below the minimum is not geometry,
/// and a position needs both coordinates.
#[cfg(test)]
pub(crate) fn decode(text: &str) -> Option<Geometry> {
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    let width = i32::try_from(value.get("width")?.as_u64()?).ok()?;
    let height = i32::try_from(value.get("height")?.as_u64()?).ok()?;
    if width < MIN_WIDTH || height < MIN_HEIGHT {
        return None;
    }
    let x = value
        .get("x")
        .and_then(serde_json::Value::as_i64)
        .and_then(|x| i32::try_from(x).ok());
    let y = value
        .get("y")
        .and_then(serde_json::Value::as_i64)
        .and_then(|y| i32::try_from(y).ok());
    let (x, y) = match (x, y) {
        (Some(x), Some(y)) => (Some(x), Some(y)),
        _ => (None, None),
    };
    Some(Geometry {
        width,
        height,
        x,
        y,
        maximized: value
            .get("maximized")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false),
    })
}

#[cfg(test)]
pub(crate) fn encode(geometry: &Geometry) -> String {
    let mut value = serde_json::json!({
        "width": geometry.width,
        "height": geometry.height,
        "maximized": geometry.maximized,
    });
    if let (Some(x), Some(y)) = (geometry.x, geometry.y) {
        value["x"] = serde_json::json!(x);
        value["y"] = serde_json::json!(y);
    }
    value.to_string()
}

#[cfg(test)]
mod tests {
    use super::{Geometry, MIN_HEIGHT, MIN_WIDTH, decode, encode};

    #[test]
    fn a_geometry_round_trips_through_its_own_text() {
        let geometry = Geometry {
            width: 1600,
            height: 1000,
            x: Some(220),
            y: Some(140),
            maximized: false,
        };
        assert_eq!(decode(&encode(&geometry)), Some(geometry));
    }

    /// The window cannot place itself, so the file carries the size and the
    /// maximized flag, keeps the position the other window wrote, and never
    /// invents one.
    #[test]
    fn a_geometry_without_a_position_still_round_trips() {
        let geometry = Geometry {
            width: 1200,
            height: 800,
            x: None,
            y: None,
            maximized: true,
        };
        let text = encode(&geometry);
        assert!(!text.contains("\"x\""), "no position in {text}");
        assert_eq!(decode(&text), Some(geometry));
    }

    #[test]
    fn a_geometry_below_the_minimum_is_not_restored() {
        assert_eq!(decode(""), None);
        assert_eq!(decode(r#"{"width":1200}"#), None);
        let tiny = format!(
            r#"{{"width":{},"height":{},"maximized":false}}"#,
            MIN_WIDTH - 1,
            MIN_HEIGHT - 1
        );
        assert_eq!(decode(&tiny), None);
        let smallest = format!(
            r#"{{"width":{},"height":{},"maximized":false}}"#,
            MIN_WIDTH, MIN_HEIGHT
        );
        assert!(decode(&smallest).is_some());
    }
}
