//! Integration: the full Compact & Resume flow end to end —
//! record a conversation, summarise it, snapshot it with workers
//! and a goal, build the handoff prompt, and pass the resume gate.

use cos_core::session::{compact_snapshot, Goal, GoalStatus, Step};
use cos_core::summarize::{handoff_prompt, resume_allowed, summarize_turns};
use cos_core::turns::{Role, TurnLog};

#[test]
fn compact_flow_end_to_end() {
    // 1. A conversation happens.
    let mut log = TurnLog::new("chat-1");
    for i in 0..10 {
        log.record(
            if i % 2 == 0 {
                Role::User
            } else {
                Role::Assistant
            },
            format!("Turn {i} discusses the migration plan and its database schema in detail."),
        );
    }
    log.toggle_bookmark(3);

    // 2. It is summarised deterministically.
    let summary = summarize_turns(&log.turns, 3);
    assert!(!summary.is_empty());
    assert!(summary.contains("migration"));

    // 3. A goal with a human-only step is still open.
    let mut goal = Goal::new("g1", "chat-1", "finish the migration");
    goal.steps = vec![
        Step {
            title: "write the code".into(),
            done: true,
            human_only: false,
        },
        Step {
            title: "approve the deploy".into(),
            done: false,
            human_only: true,
        },
    ];
    goal.refresh_status();
    assert_eq!(goal.status, GoalStatus::Blocked);

    // 4. Snapshot + handoff prompt carry everything across.
    let snapshot = compact_snapshot(
        "chat-1",
        summary,
        vec![("researcher".into(), "read the docs".into())],
        Some(goal),
    );
    let prompt = handoff_prompt(&snapshot);
    assert!(prompt.contains("migration"));
    assert!(prompt.contains("researcher"));
    assert!(prompt.contains("approve the deploy"));

    // 5. The resume gate passes for a well-formed snapshot and
    // refuses an empty one.
    assert!(resume_allowed(&snapshot).is_ok());
    let empty = compact_snapshot("chat-2", "", vec![], None);
    assert!(resume_allowed(&empty).is_err());

    // 6. The snapshot survives a JSON round-trip (it is persisted).
    let json = serde_json::to_string(&snapshot).expect("serialise");
    let back: cos_core::session::CompactSnapshot =
        serde_json::from_str(&json).expect("deserialise");
    assert_eq!(back.chat_id, "chat-1");
    assert_eq!(back.goal.expect("goal").status, GoalStatus::Blocked);
}
