//! Usage quota windows: how much of a rolling window is spent.
//!
//! ChatGPT plans meter usage in rolling windows; the app shows
//! "how much is left and when it resets" from the local ledger.
//! This module is that arithmetic over (unix_ts, tokens) events —
//! pure, so the numbers on screen are exactly the numbers tested.

/// A rolling quota window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuotaWindow {
    /// Token budget per window.
    pub limit: u64,
    /// Window length in seconds (e.g. 3h = 10_800, 7d = 604_800).
    pub window_secs: u64,
}

/// The state of a window at a moment in time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuotaState {
    pub used: u64,
    pub remaining: u64,
    /// Seconds until the oldest in-window event ages out
    /// (0 when the window is empty).
    pub resets_in_secs: u64,
    /// True when nothing remains.
    pub exhausted: bool,
}

/// Compute the window state from `(unix_ts, tokens)` events.
pub fn quota_state(window: &QuotaWindow, events: &[(u64, u64)], now: u64) -> QuotaState {
    let cutoff = now.saturating_sub(window.window_secs);
    let mut used = 0u64;
    let mut oldest: Option<u64> = None;
    for (ts, tokens) in events {
        if *ts > cutoff && *ts <= now {
            used += tokens;
            oldest = Some(oldest.map_or(*ts, |o: u64| o.min(*ts)));
        }
    }
    let remaining = window.limit.saturating_sub(used);
    let resets_in_secs = match oldest {
        Some(ts) => (ts + window.window_secs).saturating_sub(now),
        None => 0,
    };
    QuotaState {
        used,
        remaining,
        resets_in_secs,
        exhausted: remaining == 0,
    }
}

/// Percentage of the window spent, 0-100 (rounded down).
pub fn percent_used(state: &QuotaState, window: &QuotaWindow) -> u64 {
    if window.limit == 0 {
        return 100;
    }
    (state.used.saturating_mul(100) / window.limit).min(100)
}
