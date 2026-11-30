//! Desktop control command builders (Linux, xdotool).
//!
//! Wave 16 added the read-only probes (screenshot, size, active
//! window). Control — clicking, typing, key presses — is the other
//! half of upstream's desktop tools. The builders here produce the
//! exact xdotool argument vectors; executing them stays behind the
//! same execute-grant gate as every other desktop tool, in cos-mcp.

/// A desktop action, as data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DesktopAction {
    /// Move the pointer and click (button 1 = left).
    Click { x: i32, y: i32, button: u8 },
    /// Type text as keystrokes.
    Type { text: String },
    /// A key chord, xdotool syntax: "ctrl+l", "Return", "alt+Tab".
    Key { chord: String },
    /// Move the pointer without clicking.
    Move { x: i32, y: i32 },
    /// Scroll: positive = up, negative = down (clicks of buttons 4/5).
    Scroll { clicks: i32 },
}

/// Build the xdotool argument vector for an action.
pub fn xdotool_args(action: &DesktopAction) -> Vec<String> {
    match action {
        DesktopAction::Click { x, y, button } => vec![
            "mousemove".into(),
            x.to_string(),
            y.to_string(),
            "click".into(),
            button.to_string(),
        ],
        DesktopAction::Type { text } => {
            vec!["type".into(), "--delay".into(), "12".into(), text.clone()]
        }
        DesktopAction::Key { chord } => vec!["key".into(), chord.clone()],
        DesktopAction::Move { x, y } => {
            vec!["mousemove".into(), x.to_string(), y.to_string()]
        }
        DesktopAction::Scroll { clicks } => {
            if *clicks >= 0 {
                vec!["click".into(), "4".into()]
            } else {
                vec!["click".into(), "5".into()]
            }
        }
    }
}

/// Parse an action from the tool-call JSON shape:
/// { "kind": "click", "x": 10, "y": 20 } / { "kind": "type",
/// "text": "..." } / { "kind": "key", "chord": "Return" } /
/// { "kind": "move", "x": 1, "y": 2 } / { "kind": "scroll",
/// "clicks": -3 }.
pub fn parse_action(args: &serde_json::Value) -> Result<DesktopAction, String> {
    let kind = args
        .get("kind")
        .and_then(serde_json::Value::as_str)
        .ok_or("missing 'kind'")?;
    let num = |key: &str| -> Result<i64, String> {
        args.get(key)
            .and_then(serde_json::Value::as_i64)
            .ok_or_else(|| format!("missing '{key}'"))
    };
    match kind {
        "click" => Ok(DesktopAction::Click {
            x: num("x")? as i32,
            y: num("y")? as i32,
            button: args.get("button").and_then(serde_json::Value::as_u64).unwrap_or(1) as u8,
        }),
        "type" => Ok(DesktopAction::Type {
            text: args
                .get("text")
                .and_then(serde_json::Value::as_str)
                .ok_or("missing 'text'")?
                .to_string(),
        }),
        "key" => Ok(DesktopAction::Key {
            chord: args
                .get("chord")
                .and_then(serde_json::Value::as_str)
                .ok_or("missing 'chord'")?
                .to_string(),
        }),
        "move" => Ok(DesktopAction::Move {
            x: num("x")? as i32,
            y: num("y")? as i32,
        }),
        "scroll" => Ok(DesktopAction::Scroll {
            clicks: num("clicks")? as i32,
        }),
        other => Err(format!("unknown desktop action kind '{other}'")),
    }
}
