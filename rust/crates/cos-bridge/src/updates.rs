//! Update checks against GitHub Releases.
//!
//! The Rust rebuild publishes tags `rust-vX.Y.Z` in the fork; the
//! checker reads the newest `rust-v*` release of a repo and compares
//! it with the running version. Parsing and comparison are pure so
//! they are unit-tested; only the fetch touches the network.

/// Extract the newest `rust-v*` tag from a GitHub releases list
/// response body. Other tags (upstream's own releases) are ignored.
pub fn newest_rust_tag(releases_body: &str) -> Option<String> {
    let value = serde_json::from_str::<serde_json::Value>(releases_body).ok()?;
    let releases = value.as_array()?;
    let mut best: Option<(Vec<u64>, String)> = None;
    for release in releases {
        let Some(tag) = release.get("tag_name").and_then(|t| t.as_str()) else {
            continue;
        };
        let Some(version) = tag.strip_prefix("rust-v") else {
            continue;
        };
        let Some(parts) = parse_version(version) else {
            continue;
        };
        if best.as_ref().map(|(b, _)| &parts > b).unwrap_or(true) {
            best = Some((parts, tag.to_string()));
        }
    }
    best.map(|(_, tag)| tag)
}

/// Parse "1.2.3" into comparable parts. Anything else is not a
/// version we will compare.
pub fn parse_version(text: &str) -> Option<Vec<u64>> {
    let parts: Option<Vec<u64>> = text
        .trim()
        .trim_start_matches('v')
        .split('.')
        .map(|p| p.parse::<u64>().ok())
        .collect();
    let parts = parts?;
    if parts.is_empty() {
        None
    } else {
        Some(parts)
    }
}

/// Is `latest` (a `rust-vX.Y.Z` tag or plain version) newer than the
/// running `current` version?
pub fn is_newer(current: &str, latest: &str) -> bool {
    let latest_clean = latest.strip_prefix("rust-").unwrap_or(latest);
    match (parse_version(current), parse_version(latest_clean)) {
        (Some(c), Some(l)) => l > c,
        _ => false,
    }
}

/// Fetch the releases list for `owner/repo` from the GitHub API.
pub fn fetch_releases(owner: &str, repo: &str) -> Result<String, String> {
    let url = format!("https://api.github.com/repos/{owner}/{repo}/releases?per_page=30");
    let response = ureq::get(&url)
        .set("User-Agent", "chat-on-steroids-rust")
        .call()
        .map_err(|e| format!("update check failed: {e}"))?;
    response
        .into_string()
        .map_err(|e| format!("update check failed: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newest_rust_tag_ignores_upstream_tags() {
        let body = r#"[
          {"tag_name":"v2.1.57"},
          {"tag_name":"rust-v0.1.0"},
          {"tag_name":"rust-v0.2.0"},
          {"tag_name":"rust-v0.1.5"}
        ]"#;
        assert_eq!(newest_rust_tag(body).as_deref(), Some("rust-v0.2.0"));
        assert_eq!(newest_rust_tag("[]"), None);
        assert_eq!(newest_rust_tag("junk"), None);
    }

    #[test]
    fn version_comparison_is_numeric() {
        assert!(is_newer("0.1.0", "rust-v0.2.0"));
        assert!(is_newer("0.9.9", "rust-v0.10.0"));
        assert!(!is_newer("0.2.0", "rust-v0.2.0"));
        assert!(!is_newer("1.0.0", "rust-v0.9.9"));
        assert!(!is_newer("0.1.0", "garbage"));
    }
}
