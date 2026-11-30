//! Linux desktop tools (upstream `tools-desktop-linux`).
//!
//! Desktop access on Linux is a fallback chain of small standard
//! tools; none is guaranteed installed, so every function here is
//! honest about absence: parsers are pure (unit-tested against real
//! tool output shapes), availability is probed on PATH, and the
//! tool handlers return a clear error naming what to install
//! instead of pretending.

use std::path::{Path, PathBuf};

/// Parse the current screen size from `xrandr` output:
/// the line containing "current 1920 x 1080".
pub fn parse_xrandr_size(output: &str) -> Option<(u32, u32)> {
    for line in output.lines() {
        if let Some(pos) = line.find("current ") {
            let rest = &line[pos + 8..];
            let mut parts = rest.split('x');
            let w: u32 = parts.next()?.trim().parse().ok()?;
            let h: u32 = parts
                .next()?
                .trim()
                .split(|c: char| !c.is_ascii_digit())
                .next()?
                .parse()
                .ok()?;
            return Some((w, h));
        }
    }
    None
}

/// Parse `xdotool getactivewindow getwindowname` output.
pub fn parse_active_window(output: &str) -> Option<String> {
    let name = output.trim();
    if name.is_empty() {
        None
    } else {
        Some(name.to_string())
    }
}

/// Screenshot tools in preference order, each with the argument
/// template for writing a PNG to the target path ("{path}" is
/// substituted). grim (Wayland), scrot / maim (X11), ImageMagick
/// import (X11) — upstream's Linux chain.
pub const SCREENSHOT_TOOLS: [(&str, &[&str]); 4] = [
    ("grim", &["{path}"]),
    ("scrot", &["{path}"]),
    ("maim", &["{path}"]),
    ("import", &["-window", "root", "{path}"]),
];

/// Clipboard readers in preference order (X11): xclip, then xsel.
pub const CLIPBOARD_READERS: [(&str, &[&str]); 2] = [
    ("xclip", &["-selection", "clipboard", "-o"]),
    ("xsel", &["--clipboard", "--output"]),
];

/// Clipboard writers in preference order (X11): xclip, then xsel.
/// The text goes to the process's stdin.
pub const CLIPBOARD_WRITERS: [(&str, &[&str]); 2] = [
    ("xclip", &["-selection", "clipboard", "-i"]),
    ("xsel", &["--clipboard", "--input"]),
];

/// The first available tool from a preference chain.
pub fn available_from(
    chain: &[(&'static str, &'static [&'static str])],
    path_env: &str,
) -> Option<(&'static str, &'static [&'static str])> {
    chain
        .iter()
        .find(|(name, _)| find_on_path(name, path_env).is_some())
        .map(|(name, args)| (*name, *args))
}

/// Find an executable on a PATH string (pure; the caller passes
/// std::env::var("PATH")).
pub fn find_on_path(name: &str, path_env: &str) -> Option<PathBuf> {
    for dir in path_env.split(':') {
        if dir.is_empty() {
            continue;
        }
        let candidate = Path::new(dir).join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// The first available screenshot tool, if any.
pub fn available_screenshot_tool(
    path_env: &str,
) -> Option<(&'static str, &'static [&'static str])> {
    SCREENSHOT_TOOLS
        .iter()
        .find(|(name, _)| find_on_path(name, path_env).is_some())
        .map(|(name, args)| (*name, *args))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xrandr_size_parses_real_shape() {
        let out = "Screen 0: minimum 320 x 200, current 1920 x 1080, maximum 16384 x 16384\nDP-1 connected primary 1920x1080+0+0";
        assert_eq!(parse_xrandr_size(out), Some((1920, 1080)));
        assert_eq!(parse_xrandr_size("nothing here"), None);
    }

    #[test]
    fn active_window_trims_and_rejects_empty() {
        assert_eq!(
            parse_active_window("  Terminal — cos \n"),
            Some("Terminal — cos".to_string())
        );
        assert_eq!(parse_active_window("  \n"), None);
    }

    #[test]
    fn path_search_and_tool_chain() {
        // /bin/true exists on any Linux; a nonsense name does not.
        let path_env = "/usr/bin:/bin";
        assert!(find_on_path("true", path_env).is_some());
        assert!(find_on_path("cos-no-such-tool-xyz", path_env).is_none());
        // Chain order is stable regardless of availability.
        assert_eq!(SCREENSHOT_TOOLS[0].0, "grim");
        assert_eq!(SCREENSHOT_TOOLS[3].0, "import");
    }
}
