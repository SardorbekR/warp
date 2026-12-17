use super::*;
use crate::terminal::cli_agent_sessions::{CLIAgentInputState, CLIAgentSessionContext};

const CLAUDE_ID: &str = "3f2a9c1e-8d4b-4f6a-9e2d-1b7c5a0f8e3d";
const CODEX_ID: &str = "019a6c2e-7b1d-7e42-a5f3-2c9d8e1b4a60";
const AGY_ID: &str = "19c6e01d-76b4-488b-ac27-c2dbdf7fbcae";

/// The pane's running command is the agent, started from its local shell.
const LOCAL_AGENT: LaunchObservation = LaunchObservation {
    launched_locally: true,
    started_as_agent: true,
};
/// The pane saw nothing about how the agent was started, e.g. it reports from a script.
const UNOBSERVED: LaunchObservation = LaunchObservation {
    launched_locally: false,
    started_as_agent: false,
};

fn record(
    agent: CLIAgent,
    session_id: Option<&str>,
    launch_cwd: Option<&str>,
) -> PersistedCLIAgentSession {
    PersistedCLIAgentSession {
        agent,
        session_id: session_id.map(str::to_owned),
        launch_cwd: launch_cwd.map(str::to_owned),
        title: Some("fix the login bug".to_owned()),
        transcript_path: None,
        status: None,
        remote_host: None,
        launched_locally: true,
        evidently_interactive: true,
        updated_at_unix_ms: 1_000,
        last_activity_at_unix_ms: None,
        session_name: None,
        awaiting_first_prompt: false,
    }
}

fn live_session(agent: CLIAgent, session_context: CLIAgentSessionContext) -> CLIAgentSession {
    CLIAgentSession {
        agent,
        status: CLIAgentSessionStatus::InProgress,
        session_context,
        input_state: CLIAgentInputState::Closed,
        should_auto_toggle_input: false,
        listener: None,
        plugin_version: None,
        remote_host: None,
        draft_text: None,
        custom_command_prefix: None,
        received_rich_notification: true,
    }
}

fn context(
    session_id: Option<&str>,
    launch_cwd: Option<&str>,
    query: Option<&str>,
) -> CLIAgentSessionContext {
    CLIAgentSessionContext {
        session_id: session_id.map(str::to_owned),
        resume_session_id: session_id.map(str::to_owned),
        cwd: launch_cwd.map(str::to_owned),
        launch_cwd: launch_cwd.map(str::to_owned),
        query: query.map(str::to_owned),
        ..Default::default()
    }
}

#[test]
fn json_round_trip() {
    let mut original = record(CLIAgent::Claude, Some(CLAUDE_ID), Some("/Users/me/proj"));
    original.transcript_path = Some("/Users/me/.claude/projects/x/y.jsonl".to_owned());
    original.remote_host = Some("me@devbox".to_owned());
    original.status = Some(PersistedCLIAgentStatus::Blocked);

    let json = original.to_json().expect("record should serialize");
    assert_eq!(PersistedCLIAgentSession::from_json(&json), Some(original));
}

#[test]
fn malformed_json_is_none() {
    for json in [
        "",
        "{",
        "null",
        "[]",
        "42",
        r#"{"agent":"Claude","session_id":7}"#,
    ] {
        assert_eq!(PersistedCLIAgentSession::from_json(json), None, "{json}");
    }
}

#[test]
fn json_is_versioned() {
    let original = record(CLIAgent::Codex, Some(CODEX_ID), Some("/proj"));
    let json = original.to_json().expect("record should serialize");
    let value: serde_json::Value = serde_json::from_str(&json).expect("valid JSON");
    assert_eq!(value.get("v"), Some(&serde_json::json!(1)));

    // Records written before versioning are read as the first version.
    let unversioned = format!(r#"{{"agent":"Codex","session_id":"{CODEX_ID}"}}"#);
    assert!(PersistedCLIAgentSession::from_json(&unversioned).is_some());

    for version in ["2", "0", r#""1""#, "null"] {
        let json = format!(r#"{{"v":{version},"agent":"Codex","session_id":"{CODEX_ID}"}}"#);
        assert_eq!(PersistedCLIAgentSession::from_json(&json), None, "{json}");
    }
}

#[test]
fn missing_optional_fields_default() {
    let json = format!(r#"{{"v":1,"agent":"Codex","session_id":"{CODEX_ID}"}}"#);
    let restored =
        PersistedCLIAgentSession::from_json(&json).expect("agent and session id are enough");
    assert_eq!(restored.agent, CLIAgent::Codex);
    assert_eq!(restored.session_id.as_deref(), Some(CODEX_ID));
    assert_eq!(restored.launch_cwd, None);
    assert_eq!(restored.title, None);
    assert_eq!(restored.status, None);
    assert_eq!(restored.updated_at_unix_ms, 0);
    assert_eq!(restored.last_activity_at_unix_ms, None);
}

#[test]
fn last_activity_round_trips_and_does_not_count_as_content() {
    let mut original = record(CLIAgent::Claude, Some(CLAUDE_ID), Some("/proj"));
    original.last_activity_at_unix_ms = Some(1_759_999_000_000);
    let json = original.to_json().expect("record should serialize");
    let restored = PersistedCLIAgentSession::from_json(&json).expect("valid record");
    assert_eq!(restored.last_activity_at_unix_ms, Some(1_759_999_000_000));

    // Only the activity time differs, which must not cause a save.
    let mut later = restored.clone();
    later.last_activity_at_unix_ms = Some(1_760_000_000_000);
    assert!(later.has_same_content(&restored));

    // A record without it doesn't write the key at all.
    let without = record(CLIAgent::Claude, Some(CLAUDE_ID), Some("/proj"));
    let json = without.to_json().expect("record should serialize");
    assert!(!json.contains("last_activity_at_unix_ms"), "{json}");
}

#[test]
fn session_name_round_trips_cleaned_and_does_not_count_as_content() {
    let mut original = record(CLIAgent::Claude, Some(CLAUDE_ID), Some("/proj"));
    original.session_name = Some("Paywall free trial A/B test".to_owned());
    let json = original.to_json().expect("record should serialize");
    let restored = PersistedCLIAgentSession::from_json(&json).expect("valid record");
    assert_eq!(
        restored.session_name.as_deref(),
        Some("Paywall free trial A/B test")
    );
    assert_eq!(
        restored.display_name().as_deref(),
        Some("Paywall free trial A/B test")
    );

    // A new name alone must not cause a save.
    let mut renamed = restored.clone();
    renamed.session_name = Some("Paywall copy".to_owned());
    assert!(renamed.has_same_content(&restored));

    // Names read back are cleaned like titles; blank ones are dropped.
    let json = format!(
        r#"{{"v":1,"agent":"Claude","session_id":"{CLAUDE_ID}","session_name":"a\u202eb\u0007c"}}"#
    );
    let restored = PersistedCLIAgentSession::from_json(&json).expect("valid record");
    assert_eq!(restored.session_name.as_deref(), Some("ab c"));
    let json =
        format!(r#"{{"v":1,"agent":"Claude","session_id":"{CLAUDE_ID}","session_name":"   "}}"#);
    let restored = PersistedCLIAgentSession::from_json(&json).expect("valid record");
    assert_eq!(restored.session_name, None);

    // Older records have none, and a record without one doesn't write the key.
    let without = record(CLIAgent::Claude, Some(CLAUDE_ID), Some("/proj"));
    let json = without.to_json().expect("record should serialize");
    assert!(!json.contains("session_name"), "{json}");
    assert_eq!(
        PersistedCLIAgentSession::from_json(&json).and_then(|record| record.session_name),
        None
    );
}

#[test]
fn display_name_falls_back_to_the_title() {
    let mut named = record(CLIAgent::Codex, Some(CODEX_ID), Some("/proj"));
    assert_eq!(named.display_name().as_deref(), Some("fix the login bug"));
    named.session_name = Some("Login fix".to_owned());
    assert_eq!(named.display_name().as_deref(), Some("Login fix"));
    named.title = None;
    named.session_name = None;
    assert_eq!(named.display_name(), None);
}

#[test]
fn live_record_keeps_the_name_of_the_same_session_only() {
    let mut restored = record(CLIAgent::Codex, Some(CODEX_ID), Some("/proj"));
    restored.session_name = Some("fix the login bug".to_owned());

    let same = live_session(
        CLIAgent::Codex,
        context(Some(CODEX_ID), Some("/proj"), Some("next prompt")),
    );
    let live =
        PersistedCLIAgentSession::from_live_session(&same, None, Some(&restored), LOCAL_AGENT, 9)
            .expect("Codex sessions are persisted");
    assert_eq!(live.session_name.as_deref(), Some("fix the login bug"));

    let other_id = "019a6c2e-7b1d-7e42-a5f3-2c9d8e1b4a61";
    let other = live_session(
        CLIAgent::Codex,
        context(Some(other_id), Some("/proj"), Some("a new session")),
    );
    let live =
        PersistedCLIAgentSession::from_live_session(&other, None, Some(&restored), LOCAL_AGENT, 9)
            .expect("Codex sessions are persisted");
    assert_eq!(live.session_name, None);
}

#[test]
fn non_positive_last_activity_is_dropped() {
    for value in ["0", "-5"] {
        let json = format!(
            r#"{{"v":1,"agent":"Claude","session_id":"{CLAUDE_ID}","last_activity_at_unix_ms":{value}}}"#
        );
        let restored = PersistedCLIAgentSession::from_json(&json).expect("valid record");
        assert_eq!(restored.last_activity_at_unix_ms, None, "{json}");
    }
}

#[test]
fn unknown_status_and_fields_are_ignored() {
    let json = format!(
        r#"{{"agent":"Claude","session_id":"{CLAUDE_ID}","status":"thinking_hard","future_field":{{"a":1}}}}"#
    );
    let restored = PersistedCLIAgentSession::from_json(&json).expect("record should parse");
    assert_eq!(restored.session_id.as_deref(), Some(CLAUDE_ID));
    assert_eq!(restored.status, None);
}

#[test]
fn unknown_or_unsupported_agents_are_none() {
    assert_eq!(
        PersistedCLIAgentSession::from_json(r#"{"agent":"NotAnAgent"}"#),
        None
    );
    assert_eq!(
        PersistedCLIAgentSession::from_json(r#"{"agent":"Gemini"}"#),
        None
    );
    assert_eq!(
        PersistedCLIAgentSession::from_json(r#"{"session_id":"abc"}"#),
        None
    );
}

#[test]
fn records_without_a_usable_session_id_are_none() {
    for session_id in [
        "null",
        r#""""#,
        r#""   ""#,
        r#""--dangerously-skip-permissions""#,
        r#""abc; rm -rf ~""#,
    ] {
        let json = format!(r#"{{"agent":"Claude","session_id":{session_id}}}"#);
        assert_eq!(PersistedCLIAgentSession::from_json(&json), None, "{json}");
    }
    assert_eq!(
        PersistedCLIAgentSession::from_json(r#"{"agent":"Claude"}"#),
        None
    );
}

#[test]
fn empty_fields_are_dropped() {
    let json = format!(
        r#"{{"agent":"Claude","session_id":" {CLAUDE_ID} ","launch_cwd":"  ","title":"","transcript_path":"","remote_host":""}}"#
    );
    let restored = PersistedCLIAgentSession::from_json(&json).expect("record should parse");
    assert_eq!(restored.session_id.as_deref(), Some(CLAUDE_ID));
    assert_eq!(restored.launch_cwd, None);
    assert_eq!(restored.title, None);
    assert_eq!(restored.transcript_path, None);
    assert_eq!(restored.remote_host, None);
}

#[test]
fn session_id_validation() {
    assert_eq!(valid_session_id(CLAUDE_ID), Some(CLAUDE_ID));
    assert_eq!(valid_session_id(" abc_1.2:3 "), Some("abc_1.2:3"));
    assert_eq!(valid_session_id(""), None);
    assert_eq!(valid_session_id("-r"), None);
    assert_eq!(valid_session_id("abc; rm -rf ~"), None);
    assert_eq!(valid_session_id("$(whoami)"), None);
    assert_eq!(valid_session_id(&"a".repeat(MAX_SESSION_ID_LEN + 1)), None);
}

#[test]
fn long_titles_are_truncated_on_char_boundaries() {
    let title = "é".repeat(MAX_TITLE_CHARS + 50);
    let json = serde_json::json!({ "agent": "Claude", "session_id": CLAUDE_ID, "title": title })
        .to_string();
    let restored = PersistedCLIAgentSession::from_json(&json).expect("record should parse");
    assert_eq!(
        restored.title.map(|title| title.chars().count()),
        Some(MAX_TITLE_CHARS)
    );
}

#[test]
fn display_title_collapses_whitespace() {
    let mut restored = record(CLIAgent::Claude, None, None);
    restored.title = Some("  fix\nthe   login\tbug ".to_owned());
    assert_eq!(
        restored.display_title().as_deref(),
        Some("fix the login bug")
    );
    restored.title = Some(" \n ".to_owned());
    assert_eq!(restored.display_title(), None);
}

#[test]
fn live_session_record() {
    let session = live_session(
        CLIAgent::Claude,
        CLIAgentSessionContext {
            transcript_path: Some("/t.jsonl".to_owned()),
            ..context(Some(CLAUDE_ID), Some("/proj"), Some("  add tests  "))
        },
    );
    let live = PersistedCLIAgentSession::from_live_session(
        &session,
        Some("/elsewhere"),
        None,
        LOCAL_AGENT,
        5,
    )
    .expect("Claude sessions are persisted");
    assert_eq!(live.agent, CLIAgent::Claude);
    assert_eq!(live.session_id.as_deref(), Some(CLAUDE_ID));
    assert_eq!(live.launch_cwd.as_deref(), Some("/proj"));
    assert_eq!(live.title.as_deref(), Some("add tests"));
    assert_eq!(live.transcript_path.as_deref(), Some("/t.jsonl"));
    // Status flips are frequent and nothing reads them back, so they aren't persisted.
    assert_eq!(live.status, None);
    assert!(live.launched_locally);
    assert!(live.can_resume_here());
    assert_eq!(live.updated_at_unix_ms, 5);
}

#[test]
fn live_session_of_unsupported_agent_is_not_persisted() {
    let session = live_session(CLIAgent::Gemini, context(Some("abc"), Some("/proj"), None));
    assert_eq!(
        PersistedCLIAgentSession::from_live_session(&session, None, None, LOCAL_AGENT, 5),
        None
    );
}

#[test]
fn live_session_falls_back_to_pane_cwd() {
    let session = live_session(
        CLIAgent::Codex,
        CLIAgentSessionContext {
            session_id: Some(CODEX_ID.to_owned()),
            resume_session_id: Some(CODEX_ID.to_owned()),
            query: Some("refactor".to_owned()),
            ..Default::default()
        },
    );
    let live =
        PersistedCLIAgentSession::from_live_session(&session, Some("/pane"), None, LOCAL_AGENT, 5)
            .expect("Codex sessions are persisted");
    assert_eq!(live.session_id.as_deref(), Some(CODEX_ID));
    assert_eq!(live.launch_cwd.as_deref(), Some("/pane"));
}

#[test]
fn live_session_without_session_id_is_not_persisted() {
    let session = live_session(
        CLIAgent::Claude,
        context(None, Some("/proj"), Some("a prompt")),
    );
    assert_eq!(
        PersistedCLIAgentSession::from_live_session(&session, None, None, LOCAL_AGENT, 5),
        None
    );
}

#[test]
fn fresh_session_without_activity_is_not_persisted() {
    // Only `SessionStart` was seen: the session is `InProgress` with an id but no prompt.
    let session = live_session(
        CLIAgent::Claude,
        context(Some(CLAUDE_ID), Some("/proj"), None),
    );
    assert_eq!(
        PersistedCLIAgentSession::from_live_session(&session, None, None, LOCAL_AGENT, 5),
        None
    );
}

#[test]
fn status_or_summary_counts_as_activity() {
    let mut session = live_session(
        CLIAgent::Claude,
        context(Some(CLAUDE_ID), Some("/proj"), None),
    );
    session.status = CLIAgentSessionStatus::Blocked {
        message: None,
        source: crate::terminal::cli_agent_sessions::BlockedSource::PermissionRequest,
    };
    let live = PersistedCLIAgentSession::from_live_session(&session, None, None, LOCAL_AGENT, 5)
        .expect("a blocked session has done something");
    assert_eq!(live.title, None);

    let mut session = live_session(
        CLIAgent::Claude,
        context(Some(CLAUDE_ID), Some("/proj"), None),
    );
    session.session_context.summary = Some("Wants to run Bash".to_owned());
    assert!(
        PersistedCLIAgentSession::from_live_session(&session, None, None, LOCAL_AGENT, 5).is_some()
    );
}

#[test]
fn resumed_session_inherits_restored_record_until_plugin_reports() {
    let restored = record(CLIAgent::Claude, Some(CLAUDE_ID), Some("/proj"));
    // Command detection creates the session before the plugin reports anything.
    let session = live_session(CLIAgent::Claude, CLIAgentSessionContext::default());
    let live = PersistedCLIAgentSession::from_live_session(
        &session,
        Some("/other"),
        Some(&restored),
        LOCAL_AGENT,
        9,
    )
    .expect("Claude sessions are persisted");
    assert_eq!(live.session_id.as_deref(), Some(CLAUDE_ID));
    assert_eq!(live.launch_cwd.as_deref(), Some("/proj"));
    assert_eq!(live.title.as_deref(), Some("fix the login bug"));
    // Same content as the restored record, so the timestamp doesn't move.
    assert_eq!(live.updated_at_unix_ms, restored.updated_at_unix_ms);
}

#[test]
fn live_record_keeps_the_last_activity_of_the_same_session_only() {
    let mut restored = record(CLIAgent::Claude, Some(CLAUDE_ID), Some("/proj"));
    restored.last_activity_at_unix_ms = Some(1_759_999_000_000);

    let same = live_session(
        CLIAgent::Claude,
        context(Some(CLAUDE_ID), Some("/proj"), Some("next prompt")),
    );
    let live =
        PersistedCLIAgentSession::from_live_session(&same, None, Some(&restored), LOCAL_AGENT, 9)
            .expect("Claude sessions are persisted");
    assert_eq!(live.last_activity_at_unix_ms, Some(1_759_999_000_000));

    let other_id = "7c1d2e3f-4a5b-4c6d-8e9f-0a1b2c3d4e5f";
    let other = live_session(
        CLIAgent::Claude,
        context(Some(other_id), Some("/proj"), Some("a new session")),
    );
    let live =
        PersistedCLIAgentSession::from_live_session(&other, None, Some(&restored), LOCAL_AGENT, 9)
            .expect("Claude sessions are persisted");
    assert_eq!(live.last_activity_at_unix_ms, None);
}

#[test]
fn launch_cwd_stays_pinned_for_the_same_session_id() {
    let previous = record(CLIAgent::Claude, Some(CLAUDE_ID), Some("/proj"));
    let session = live_session(
        CLIAgent::Claude,
        context(Some(CLAUDE_ID), Some("/proj/subdir"), Some("next prompt")),
    );
    let live = PersistedCLIAgentSession::from_live_session(
        &session,
        None,
        Some(&previous),
        LOCAL_AGENT,
        9,
    )
    .expect("Claude sessions are persisted");
    assert_eq!(live.launch_cwd.as_deref(), Some("/proj"));
    assert_eq!(live.title.as_deref(), Some("next prompt"));
    assert_eq!(live.updated_at_unix_ms, 9);
}

#[test]
fn new_session_id_replaces_previous_session_fields() {
    let mut previous = record(CLIAgent::Claude, Some(CLAUDE_ID), Some("/proj"));
    previous.transcript_path = Some("/old.jsonl".to_owned());
    let session = live_session(
        CLIAgent::Claude,
        context(
            Some("new-session"),
            Some("/proj/subdir"),
            Some("first prompt"),
        ),
    );
    let live = PersistedCLIAgentSession::from_live_session(
        &session,
        None,
        Some(&previous),
        LOCAL_AGENT,
        9,
    )
    .expect("Claude sessions are persisted");
    assert_eq!(live.session_id.as_deref(), Some("new-session"));
    assert_eq!(live.launch_cwd.as_deref(), Some("/proj/subdir"));
    assert_eq!(live.title.as_deref(), Some("first prompt"));
    assert_eq!(live.transcript_path, None);

    // Until the new session does something, it isn't worth persisting.
    let session = live_session(
        CLIAgent::Claude,
        context(Some("new-session"), Some("/proj/subdir"), None),
    );
    assert_eq!(
        PersistedCLIAgentSession::from_live_session(
            &session,
            None,
            Some(&previous),
            LOCAL_AGENT,
            9
        ),
        None
    );
}

#[test]
fn different_agent_does_not_inherit_previous_record() {
    let previous = record(CLIAgent::Claude, Some(CLAUDE_ID), Some("/proj"));
    let session = live_session(CLIAgent::Codex, CLIAgentSessionContext::default());
    // Without its own session id the Codex session can't be persisted.
    assert_eq!(
        PersistedCLIAgentSession::from_live_session(
            &session,
            Some("/pane"),
            Some(&previous),
            LOCAL_AGENT,
            9
        ),
        None
    );
}

#[test]
fn status_change_alone_is_not_a_content_change() {
    let previous = record(CLIAgent::Claude, Some(CLAUDE_ID), Some("/proj"));
    let mut session = live_session(CLIAgent::Claude, CLIAgentSessionContext::default());
    for status in [
        CLIAgentSessionStatus::Success,
        CLIAgentSessionStatus::InProgress,
        CLIAgentSessionStatus::Cancelled,
    ] {
        session.status = status;
        let live = PersistedCLIAgentSession::from_live_session(
            &session,
            None,
            Some(&previous),
            LOCAL_AGENT,
            9,
        )
        .expect("Claude sessions are persisted");
        assert!(live.has_same_content(&previous));
        assert_eq!(live.updated_at_unix_ms, previous.updated_at_unix_ms);
    }
}

#[test]
fn nested_agent_prompt_keeps_the_title() {
    let mut session = live_session(
        CLIAgent::Claude,
        context(Some(CLAUDE_ID), Some("/repo"), Some("fix the build")),
    );
    let record = PersistedCLIAgentSession::from_live_session(&session, None, None, LOCAL_AGENT, 5)
        .expect("Claude sessions are persisted");
    assert_eq!(record.title.as_deref(), Some("fix the build"));

    // e.g. a `claude -p` run by the agent's shell tool reported its own session and prompt.
    session.session_context.session_id = Some("nested".to_owned());
    session.session_context.query = Some("summarize the logs".to_owned());
    session.session_context.query_from_other_session = true;
    let live =
        PersistedCLIAgentSession::from_live_session(&session, None, Some(&record), LOCAL_AGENT, 9)
            .expect("Claude sessions are persisted");
    assert!(live.has_same_content(&record));

    // The agent's own next prompt retitles the record.
    session.session_context.session_id = Some(CLAUDE_ID.to_owned());
    session.session_context.query = Some("now add tests".to_owned());
    session.session_context.query_from_other_session = false;
    let live =
        PersistedCLIAgentSession::from_live_session(&session, None, Some(&record), LOCAL_AGENT, 9)
            .expect("Claude sessions are persisted");
    assert_eq!(live.session_id.as_deref(), Some(CLAUDE_ID));
    assert_eq!(live.title.as_deref(), Some("now add tests"));
}

#[test]
fn sessions_not_started_from_the_local_command_line_are_copy_only() {
    let session = live_session(
        CLIAgent::Claude,
        context(Some(CLAUDE_ID), Some("/srv/app"), Some("deploy")),
    );
    // e.g. the plugin reported from an SSH session Warp didn't take over, or from tmux.
    let live = PersistedCLIAgentSession::from_live_session(&session, None, None, UNOBSERVED, 5)
        .expect("the session is still persisted, to show and copy");
    assert!(!live.launched_locally);
    assert!(!live.is_remote());
    assert!(!live.can_resume_here());

    // Once seen running locally, the session stays resumable while it's tracked.
    let local = PersistedCLIAgentSession::from_live_session(&session, None, None, LOCAL_AGENT, 5)
        .expect("Claude sessions are persisted");
    let later =
        PersistedCLIAgentSession::from_live_session(&session, None, Some(&local), UNOBSERVED, 6)
            .expect("Claude sessions are persisted");
    assert!(later.can_resume_here());

    // A remote host always makes it copy-only.
    let mut remote = local.clone();
    remote.remote_host = Some("me@devbox".to_owned());
    assert!(!remote.can_resume_here());

    // Records from before this field existed are copy-only.
    let json = format!(r#"{{"v":1,"agent":"Claude","session_id":"{CLAUDE_ID}"}}"#);
    let restored = PersistedCLIAgentSession::from_json(&json).expect("record should parse");
    assert!(!restored.can_resume_here());
}

#[test]
fn paths_with_control_characters_are_dropped() {
    let json = serde_json::json!({
        "agent": "Claude",
        "session_id": CLAUDE_ID,
        "launch_cwd": "/tmp/x\n; rm -rf ~",
        "transcript_path": "/t/\u{1b}[2J.jsonl",
        "remote_host": "me@host\u{7}",
        "launched_locally": true,
    })
    .to_string();
    let restored = PersistedCLIAgentSession::from_json(&json).expect("record should parse");
    assert_eq!(restored.launch_cwd, None);
    assert_eq!(restored.transcript_path, None);
    assert_eq!(restored.remote_host, None);
    assert_eq!(
        restored.resume_command_steps(ShellType::Zsh, Some("/home/me")),
        Some(vec![format!("claude --resume {CLAUDE_ID}")])
    );

    let session = live_session(
        CLIAgent::Claude,
        CLIAgentSessionContext {
            launch_cwd: Some("/repo\r\u{1b}]0;x\u{7}".to_owned()),
            ..context(Some(CLAUDE_ID), None, Some("a prompt"))
        },
    );
    let live = PersistedCLIAgentSession::from_live_session(
        &session,
        Some("/pane\u{0}"),
        None,
        LOCAL_AGENT,
        5,
    )
    .expect("Claude sessions are persisted");
    assert_eq!(live.launch_cwd, None);
    let live =
        PersistedCLIAgentSession::from_live_session(&session, Some("/pane"), None, LOCAL_AGENT, 5)
            .expect("Claude sessions are persisted");
    assert_eq!(live.launch_cwd.as_deref(), Some("/pane"));
}

#[test]
fn display_title_drops_control_and_bidi_characters() {
    let mut restored = record(CLIAgent::Claude, Some(CLAUDE_ID), None);
    restored.title = Some("fix \u{1b}[31mthe\u{7} \u{202E}bug\u{2066}".to_owned());
    assert_eq!(restored.display_title().as_deref(), Some("fix [31mthe bug"));
    restored.title = Some("\u{1b}\u{7}".to_owned());
    assert_eq!(restored.display_title(), None);
}

#[test]
fn json_omits_unset_status() {
    let original = record(CLIAgent::Claude, Some(CLAUDE_ID), Some("/proj"));
    let json = original.to_json().expect("record should serialize");
    let value: serde_json::Value = serde_json::from_str(&json).expect("valid JSON");
    assert_eq!(value.get("status"), None);
    assert_eq!(
        value.get("launched_locally"),
        Some(&serde_json::json!(true))
    );
}

#[test]
fn resume_steps_skip_cd_when_pane_is_already_there() {
    let restored = record(CLIAgent::Claude, Some(CLAUDE_ID), Some("/Users/me/proj"));
    for pane_cwd in ["/Users/me/proj", "/Users/me/proj/"] {
        assert_eq!(
            restored.resume_command_steps(ShellType::Zsh, Some(pane_cwd)),
            Some(vec![format!("claude --resume {CLAUDE_ID}")])
        );
    }
}

#[test]
fn resume_steps_cd_to_launch_directory_first() {
    let restored = record(CLIAgent::Codex, Some(CODEX_ID), Some("/Users/me/my proj"));
    assert_eq!(
        restored.resume_command_steps(ShellType::Bash, Some("/Users/me")),
        Some(vec![
            "cd '/Users/me/my proj'".to_owned(),
            format!("codex resume {CODEX_ID}"),
        ])
    );
    assert_eq!(
        restored.resume_command_steps(ShellType::Bash, None),
        Some(vec![
            "cd '/Users/me/my proj'".to_owned(),
            format!("codex resume {CODEX_ID}"),
        ])
    );
}

#[test]
fn resume_without_session_id_uses_most_recent_session() {
    let claude = record(CLIAgent::Claude, None, None);
    assert_eq!(
        claude.resume_command_steps(ShellType::Zsh, Some("/proj")),
        Some(vec!["claude --continue".to_owned()])
    );
    let codex = record(CLIAgent::Codex, None, Some("/proj"));
    assert_eq!(
        codex.resume_command_line(ShellType::Fish),
        Some("cd /proj && codex resume --last".to_owned())
    );
}

#[test]
fn resume_ignores_unsafe_session_ids() {
    let restored = record(CLIAgent::Claude, Some("x; rm -rf ~"), None);
    assert_eq!(
        restored.resume_command_line(ShellType::Bash),
        Some("claude --continue".to_owned())
    );
}

#[test]
fn resume_command_line_per_shell() {
    let restored = record(
        CLIAgent::Claude,
        Some(CLAUDE_ID),
        Some("/Users/me/it's here"),
    );
    assert_eq!(
        restored.resume_command_line(ShellType::Bash),
        Some(format!(
            r#"cd '/Users/me/it'"'"'s here' && claude --resume {CLAUDE_ID}"#
        ))
    );
    assert_eq!(
        restored.resume_command_line(ShellType::Zsh),
        Some(format!(
            r#"cd '/Users/me/it'"'"'s here' && claude --resume {CLAUDE_ID}"#
        ))
    );
    assert_eq!(
        restored.resume_command_line(ShellType::Fish),
        Some(format!(
            r"cd '/Users/me/it\'s here' && claude --resume {CLAUDE_ID}"
        ))
    );
    assert_eq!(
        restored.resume_command_line(ShellType::PowerShell),
        Some(format!(
            "Set-Location -LiteralPath '/Users/me/it''s here'; if ($?) {{ claude --resume '{CLAUDE_ID}' }}"
        ))
    );
}

#[test]
fn resume_cd_into_dash_prefixed_relative_path() {
    let restored = record(CLIAgent::Claude, None, Some("-weird"));
    assert_eq!(
        restored.resume_command_steps(ShellType::Bash, None),
        Some(vec![
            "cd ./-weird".to_owned(),
            "claude --continue".to_owned()
        ])
    );
}

#[test]
fn quote_shell_arg_leaves_simple_paths_bare() {
    for shell_type in [ShellType::Bash, ShellType::Zsh, ShellType::Fish] {
        assert_eq!(
            quote_shell_arg("/Users/me/code/warp-fork_2.0", shell_type),
            "/Users/me/code/warp-fork_2.0"
        );
    }
    assert_eq!(quote_shell_arg("/tmp", ShellType::PowerShell), "'/tmp'");
}

#[test]
fn quote_shell_arg_quotes_special_characters() {
    for (value, expected) in [
        ("my proj", "'my proj'"),
        ("~/proj", "'~/proj'"),
        ("$HOME", "'$HOME'"),
        ("a;b", "'a;b'"),
        ("a\"b", "'a\"b'"),
        ("a'b", r#"'a'"'"'b'"#),
        ("a\\b", r"'a\b'"),
        ("=cmd", "'=cmd'"),
        ("", "''"),
    ] {
        assert_eq!(quote_shell_arg(value, ShellType::Bash), expected, "{value}");
        assert_eq!(quote_shell_arg(value, ShellType::Zsh), expected, "{value}");
    }
}

#[test]
fn quote_shell_arg_escapes_backslashes_for_fish() {
    assert_eq!(
        quote_shell_arg(r"C:\proj dir\", ShellType::Fish),
        r"'C:\\proj dir\\'"
    );
    assert_eq!(quote_shell_arg(r"a\'b", ShellType::Fish), r"'a\\\'b'");
    assert_eq!(quote_shell_arg("my proj", ShellType::Fish), "'my proj'");
}

#[test]
fn quote_shell_arg_doubles_all_powershell_quote_characters() {
    assert_eq!(
        quote_shell_arg("C:\\Users\\me\\it's", ShellType::PowerShell),
        "'C:\\Users\\me\\it''s'"
    );
    assert_eq!(
        quote_shell_arg("Bob’s $proj", ShellType::PowerShell),
        "'Bob’’s $proj'"
    );
}

#[test]
fn sessions_are_evidently_interactive_once_seen_as_such() {
    let session = live_session(
        CLIAgent::Claude,
        context(Some(CLAUDE_ID), Some("/repo"), Some("run the tests")),
    );
    // e.g. `claude -p` run by `npm test`: the pane's running command is the script.
    let script = LaunchObservation {
        launched_locally: true,
        started_as_agent: false,
    };
    let headless = PersistedCLIAgentSession::from_live_session(&session, None, None, script, 5)
        .expect("headless runs are still persisted");
    assert!(!headless.evidently_interactive);
    assert!(headless.can_resume_here());

    let started = PersistedCLIAgentSession::from_live_session(&session, None, None, LOCAL_AGENT, 5)
        .expect("Claude sessions are persisted");
    assert!(started.evidently_interactive);
    assert!(!headless.has_same_content(&started), "gaining it is saved");
    // Once seen, it sticks for the session.
    let later =
        PersistedCLIAgentSession::from_live_session(&session, None, Some(&started), UNOBSERVED, 6)
            .expect("Claude sessions are persisted");
    assert!(later.evidently_interactive);

    // An idle prompt or permission request is evidence too.
    let mut prompted = session.clone();
    prompted.session_context.showed_interactive_prompt = true;
    let prompted = PersistedCLIAgentSession::from_live_session(&prompted, None, None, script, 5)
        .expect("Claude sessions are persisted");
    assert!(prompted.evidently_interactive);

    let round_trip = started
        .to_json()
        .and_then(|json| PersistedCLIAgentSession::from_json(&json))
        .expect("record should round-trip");
    assert!(round_trip.evidently_interactive);
    // Records from before this field existed aren't.
    let json =
        format!(r#"{{"v":1,"agent":"Claude","session_id":"{CLAUDE_ID}","launched_locally":true}}"#);
    let restored = PersistedCLIAgentSession::from_json(&json).expect("record should parse");
    assert!(!restored.evidently_interactive);
    assert!(restored.can_resume_here());
}

#[test]
fn a_session_awaiting_its_first_prompt_is_kept_only_when_interactive() {
    // Only `SessionStart` was seen: the session has an id but hasn't done anything.
    let session = live_session(
        CLIAgent::Claude,
        context(Some(CLAUDE_ID), Some("/proj"), None),
    );
    let awaiting = PersistedCLIAgentSession::from_live_session_or_awaiting_first_prompt(
        &session,
        None,
        None,
        LOCAL_AGENT,
        5,
    )
    .expect("an interactive session is kept for a restart");
    assert!(awaiting.awaiting_first_prompt);
    assert_eq!(awaiting.session_id.as_deref(), Some(CLAUDE_ID));
    assert_eq!(awaiting.launch_cwd.as_deref(), Some("/proj"));
    assert_eq!(awaiting.title, None);
    assert!(awaiting.can_resume_here());

    // A run Warp can't tell is interactive (e.g. `claude -p` in a script) isn't.
    assert_eq!(
        PersistedCLIAgentSession::from_live_session_or_awaiting_first_prompt(
            &session, None, None, UNOBSERVED, 5,
        ),
        None
    );
    // An idle prompt shows it is.
    let mut idle = session.clone();
    idle.session_context.showed_interactive_prompt = true;
    assert!(
        PersistedCLIAgentSession::from_live_session_or_awaiting_first_prompt(
            &idle, None, None, UNOBSERVED, 5,
        )
        .is_some_and(|record| record.awaiting_first_prompt)
    );
}

#[test]
fn activity_ends_awaiting_the_first_prompt() {
    let session = live_session(
        CLIAgent::Claude,
        context(Some(CLAUDE_ID), Some("/proj"), None),
    );
    let awaiting = PersistedCLIAgentSession::from_live_session_or_awaiting_first_prompt(
        &session,
        None,
        None,
        LOCAL_AGENT,
        5,
    )
    .expect("an interactive session is kept for a restart");

    let prompted = live_session(
        CLIAgent::Claude,
        context(Some(CLAUDE_ID), Some("/proj"), Some("fix the login bug")),
    );
    for live in [
        PersistedCLIAgentSession::from_live_session(
            &prompted,
            None,
            Some(&awaiting),
            LOCAL_AGENT,
            6,
        ),
        PersistedCLIAgentSession::from_live_session_or_awaiting_first_prompt(
            &prompted,
            None,
            Some(&awaiting),
            LOCAL_AGENT,
            6,
        ),
    ] {
        let live = live.expect("a prompted session is persisted");
        assert!(!live.awaiting_first_prompt);
        assert_eq!(live.title.as_deref(), Some("fix the login bug"));
        assert!(!awaiting.has_same_content(&live), "the change is saved");
        assert_eq!(live.updated_at_unix_ms, 6);
    }
}

#[test]
fn a_session_saved_with_activity_never_awaits_its_first_prompt_again() {
    // e.g. a restored session that only ever asked for a permission, resumed in a new instance
    // that hasn't reported anything yet.
    let mut previous = record(CLIAgent::Claude, Some(CLAUDE_ID), Some("/proj"));
    previous.title = None;
    let session = live_session(
        CLIAgent::Claude,
        context(Some(CLAUDE_ID), Some("/proj"), None),
    );
    let live = PersistedCLIAgentSession::from_live_session_or_awaiting_first_prompt(
        &session,
        None,
        Some(&previous),
        LOCAL_AGENT,
        6,
    )
    .expect("the session is persisted");
    assert!(!live.awaiting_first_prompt);
    assert!(previous.has_same_content(&live));
}

#[test]
fn awaiting_first_prompt_round_trips_and_is_omitted_when_unset() {
    let mut awaiting = record(CLIAgent::Codex, Some(CODEX_ID), Some("/proj"));
    awaiting.title = None;
    awaiting.awaiting_first_prompt = true;
    let json = awaiting.to_json().expect("record should serialize");
    assert_eq!(PersistedCLIAgentSession::from_json(&json), Some(awaiting));

    let used = record(CLIAgent::Codex, Some(CODEX_ID), Some("/proj"));
    let json = used.to_json().expect("record should serialize");
    let value: serde_json::Value = serde_json::from_str(&json).expect("valid JSON");
    assert_eq!(value.get("awaiting_first_prompt"), None);

    // Records from before this field existed were only saved once the session had done
    // something.
    let json = format!(r#"{{"v":1,"agent":"Codex","session_id":"{CODEX_ID}"}}"#);
    let older = PersistedCLIAgentSession::from_json(&json).expect("record should parse");
    assert!(!older.awaiting_first_prompt);
}

#[test]
fn a_minimal_record_written_outside_warp_resumes_in_its_folder() {
    // The keys a record written by a migration script has.
    let json = format!(
        r#"{{"v":1,"agent":"Claude","session_id":"{CLAUDE_ID}","launch_cwd":"/Users/me/SideProjects/Chorsu — Project Inbox","launched_locally":true,"evidently_interactive":true,"updated_at_unix_ms":1792740000000,"session_name":"Glass border styling"}}"#
    );
    let restored = PersistedCLIAgentSession::from_json(&json).expect("record should parse");
    assert!(restored.can_resume_here());
    assert!(restored.evidently_interactive);
    assert!(!restored.awaiting_first_prompt);
    assert_eq!(restored.session_command(None), SessionCommand::Resume);
    assert_eq!(
        restored.display_name().as_deref(),
        Some("Glass border styling")
    );
    assert_eq!(
        restored.resume_command_steps(ShellType::Zsh, Some("/Users/me")),
        Some(vec![
            "cd '/Users/me/SideProjects/Chorsu — Project Inbox'".to_owned(),
            format!("claude --resume {CLAUDE_ID}"),
        ])
    );
}

#[test]
fn only_an_awaiting_session_without_a_conversation_starts_anew() {
    let used = record(CLIAgent::Claude, Some(CLAUDE_ID), Some("/proj"));
    let mut awaiting = used.clone();
    awaiting.awaiting_first_prompt = true;
    for transcript_exists in [Some(true), Some(false), None] {
        assert_eq!(
            used.session_command(transcript_exists),
            SessionCommand::Resume,
            "{transcript_exists:?}"
        );
    }
    // e.g. started with `--resume` and not used since.
    assert_eq!(awaiting.session_command(Some(true)), SessionCommand::Resume);
    // Unknown: resuming is what earlier builds did.
    assert_eq!(awaiting.session_command(None), SessionCommand::Resume);
    assert_eq!(
        awaiting.session_command(Some(false)),
        SessionCommand::StartNew
    );
}

#[test]
fn start_new_commands_open_the_agent_in_the_launch_directory() {
    let claude = record(CLIAgent::Claude, Some(CLAUDE_ID), Some("/Users/me/my proj"));
    assert_eq!(
        claude.command_steps(SessionCommand::StartNew, ShellType::Zsh, Some("/Users/me")),
        Some(vec![
            "cd '/Users/me/my proj'".to_owned(),
            "claude".to_owned()
        ])
    );
    assert_eq!(
        claude.command_steps(
            SessionCommand::StartNew,
            ShellType::Zsh,
            Some("/Users/me/my proj")
        ),
        Some(vec!["claude".to_owned()])
    );
    assert_eq!(
        claude.command_line(SessionCommand::StartNew, ShellType::Bash),
        Some("cd '/Users/me/my proj' && claude".to_owned())
    );
    let codex = record(CLIAgent::Codex, Some(CODEX_ID), None);
    assert_eq!(
        codex.command_line(SessionCommand::StartNew, ShellType::Fish),
        Some("codex".to_owned())
    );
    // Resuming is unchanged.
    assert_eq!(
        codex.command_line(SessionCommand::Resume, ShellType::Fish),
        codex.resume_command_line(ShellType::Fish)
    );
    let mut gemini = claude.clone();
    gemini.agent = CLIAgent::Gemini;
    assert_eq!(
        gemini.command_line(SessionCommand::StartNew, ShellType::Bash),
        None
    );
}

#[test]
fn agy_records_round_trip_and_are_resumable() {
    let original = record(CLIAgent::Antigravity, Some(AGY_ID), Some("/proj"));
    let json = original.to_json().expect("record should serialize");
    assert!(json.contains(r#""agent":"Antigravity""#), "{json}");
    assert_eq!(PersistedCLIAgentSession::from_json(&json), Some(original));
    let minimal = format!(r#"{{"v":1,"agent":"Antigravity","session_id":"{AGY_ID}"}}"#);
    let restored = PersistedCLIAgentSession::from_json(&minimal).expect("record should parse");
    assert_eq!(restored.agent, CLIAgent::Antigravity);
    assert!(is_resumable_agent(CLIAgent::Antigravity));
}

#[test]
fn live_agy_session_is_persisted_once_it_reports_its_conversation() {
    let reported = live_session(
        CLIAgent::Antigravity,
        context(Some(AGY_ID), Some("/proj"), Some("fix the login page")),
    );
    let live = PersistedCLIAgentSession::from_live_session(&reported, None, None, LOCAL_AGENT, 5)
        .expect("agy sessions are persisted");
    assert_eq!(live.agent, CLIAgent::Antigravity);
    assert_eq!(live.session_id.as_deref(), Some(AGY_ID));
    assert_eq!(live.launch_cwd.as_deref(), Some("/proj"));
    assert_eq!(live.title.as_deref(), Some("fix the login page"));
    assert!(live.can_resume_here());
    assert!(!live.awaiting_first_prompt);

    // Before the hook reports the conversation (it does with the first prompt), there's nothing
    // to resume.
    let detected = live_session(CLIAgent::Antigravity, CLIAgentSessionContext::default());
    assert_eq!(
        PersistedCLIAgentSession::from_live_session_or_awaiting_first_prompt(
            &detected,
            Some("/proj"),
            None,
            LOCAL_AGENT,
            5
        ),
        None
    );
}

#[test]
fn agy_resumes_with_the_command_it_prints_on_exit() {
    let restored = record(
        CLIAgent::Antigravity,
        Some(AGY_ID),
        Some("/Users/me/my proj"),
    );
    assert_eq!(
        restored.resume_command_steps(ShellType::Zsh, Some("/Users/me")),
        Some(vec![
            "cd '/Users/me/my proj'".to_owned(),
            format!("agy --conversation={AGY_ID}"),
        ])
    );
    assert_eq!(
        restored.resume_command_steps(ShellType::Zsh, Some("/Users/me/my proj")),
        Some(vec![format!("agy --conversation={AGY_ID}")])
    );
    assert_eq!(
        restored.resume_command_line(ShellType::Bash),
        Some(format!(
            "cd '/Users/me/my proj' && agy --conversation={AGY_ID}"
        ))
    );
    assert_eq!(
        restored.resume_command_line(ShellType::Fish),
        Some(format!(
            "cd '/Users/me/my proj' && agy --conversation={AGY_ID}"
        ))
    );
    assert_eq!(
        restored.resume_command_line(ShellType::PowerShell),
        Some(format!(
            "Set-Location -LiteralPath '/Users/me/my proj'; if ($?) {{ agy --conversation='{AGY_ID}' }}"
        ))
    );
    assert_eq!(
        restored.command_line(SessionCommand::StartNew, ShellType::Zsh),
        Some("cd '/Users/me/my proj' && agy".to_owned())
    );
}

#[test]
fn agy_is_never_resumed_without_its_conversation_id() {
    // `agy -c` would pick the most recent conversation, which may be another tab's.
    for session_id in [None, Some("x; rm -rf ~"), Some("-c")] {
        let restored = record(CLIAgent::Antigravity, session_id, Some("/proj"));
        assert_eq!(
            restored.resume_command_line(ShellType::Zsh),
            None,
            "{session_id:?}"
        );
        assert_eq!(
            restored.resume_command_steps(ShellType::Zsh, None),
            None,
            "{session_id:?}"
        );
    }
}

#[test]
fn only_agy_reports_its_session_late() {
    assert!(!reports_session_on_start(CLIAgent::Antigravity));
    assert!(reports_session_on_start(CLIAgent::Claude));
    assert!(reports_session_on_start(CLIAgent::Codex));
}
