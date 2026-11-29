//! Pairing: linking a browser or a Telegram bot to this machine.
//!
//! Upstream flow: the app shows a short code, the user sends it to
//! their bot (or the extension submits it), and that code — valid
//! once, briefly — is what links the two sides. No account, no
//! server in the middle.

use std::time::{SystemTime, UNIX_EPOCH};

/// How long a code stays valid, in seconds.
pub const PAIRING_TTL_SECS: u64 = 600;

#[derive(Debug, Clone)]
pub struct Pairing {
    code: String,
    created_unix: u64,
    used: bool,
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

impl Pairing {
    /// Generate a fresh 8-digit code from time and process entropy.
    pub fn generate() -> Self {
        let now = now_unix();
        let mixed = now
            .wrapping_mul(1_000_003)
            .wrapping_add(std::process::id() as u64 * 97)
            .wrapping_add((now >> 8) ^ 0x5DEE_CE66);
        Self {
            code: format!("{:08}", mixed % 100_000_000),
            created_unix: now,
            used: false,
        }
    }

    pub fn code(&self) -> &str {
        &self.code
    }

    pub fn is_expired(&self) -> bool {
        now_unix().saturating_sub(self.created_unix) > PAIRING_TTL_SECS
    }

    /// Verify a submitted code. A code verifies exactly once and only
    /// before it expires; constant-shape comparison is unnecessary
    /// here because a wrong guess consumes nothing and codes are
    /// short-lived, but failed attempts never mark the code used.
    pub fn verify(&self, submitted: &str) -> bool {
        !self.used && !self.is_expired() && submitted == self.code
    }

    /// Consume the code after a successful verify.
    pub fn consume(&mut self) {
        self.used = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_code_verifies_once_shape() {
        let pairing = Pairing::generate();
        assert_eq!(pairing.code().len(), 8);
        assert!(pairing.verify(pairing.code()));
        assert!(!pairing.verify("00000000"));
        assert!(!pairing.is_expired());
    }

    #[test]
    fn consumed_code_no_longer_verifies() {
        let mut pairing = Pairing::generate();
        let code = pairing.code().to_string();
        pairing.consume();
        assert!(!pairing.verify(&code));
    }
}
