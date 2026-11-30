//! Sound cues: the little earcons the app plays on events.
//!
//! Upstream (sound-cues.ts) maps session events to short sounds
//! with a master switch and quiet hours. This is that policy as
//! pure logic: event + clock -> cue or silence. The actual audio
//! file per cue is a shell concern; the names here are the cue ids
//! the shell resolves to its bundled sounds.

use serde::{Deserialize, Serialize};

/// Events that can make a sound.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CueEvent {
    ChatFinished,
    NeedsHuman,
    ChatFailed,
    MessageSent,
    WorkersDone,
    Stuck,
}

/// The cue to play, if any.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cue {
    Success,
    Attention,
    Error,
    Send,
    Done,
    Warn,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SoundPolicy {
    pub enabled: bool,
    /// Quiet hours, local clock: [start_hour, end_hour) — may wrap
    /// midnight (e.g. 22..7). None = never quiet.
    pub quiet_start: Option<u8>,
    pub quiet_end: Option<u8>,
}

impl Default for SoundPolicy {
    fn default() -> Self {
        Self {
            enabled: true,
            quiet_start: None,
            quiet_end: None,
        }
    }
}

impl SoundPolicy {
    /// Is `hour` (0-23, local) inside quiet hours?
    pub fn is_quiet(&self, hour: u8) -> bool {
        match (self.quiet_start, self.quiet_end) {
            (Some(start), Some(end)) if start != end => {
                if start < end {
                    hour >= start && hour < end
                } else {
                    hour >= start || hour < end
                }
            }
            _ => false,
        }
    }
}

/// Decide the cue for an event at a local hour.
pub fn cue_for(policy: &SoundPolicy, event: CueEvent, hour: u8) -> Option<Cue> {
    if !policy.enabled || policy.is_quiet(hour) {
        return None;
    }
    Some(match event {
        CueEvent::ChatFinished => Cue::Success,
        CueEvent::NeedsHuman => Cue::Attention,
        CueEvent::ChatFailed => Cue::Error,
        CueEvent::MessageSent => Cue::Send,
        CueEvent::WorkersDone => Cue::Done,
        CueEvent::Stuck => Cue::Warn,
    })
}
