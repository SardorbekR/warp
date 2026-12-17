//! Crash-recovery records for CLI agent sessions (Claude Code, Codex, and, in the fork, the
//! Antigravity CLI `agy`).
//!
//! The latest CLI agent session seen in a terminal pane is persisted with the app state so that,
//! after a crash or restart, the restored pane can offer to resume it.

use serde::{Deserialize, Deserializer, Serialize};

use super::session_name::clean_session_name;
use super::{CLIAgentSession, CLIAgentSessionStatus};
use crate::terminal::CLIAgent;
use crate::terminal::shell::{ShellType, shell_quote_arg};

/// Longest title (in characters) kept for a persisted session. Plugins already cap prompts at
/// 200 characters; this guards against unexpectedly large values.
const MAX_TITLE_CHARS: usize = 200;

/// Longest accepted agent session id. Claude Code, Codex and agy use 36-character UUIDs.
const MAX_SESSION_ID_LEN: usize = 128;

/// Version of the persisted JSON format, stored under [`VERSION_KEY`]. Records with another
/// version (e.g. written by a newer build) are ignored rather than misread.
const FORMAT_VERSION: u64 = 1;
const VERSION_KEY: &str = "v";

/// Status of a CLI agent session, as written by earlier builds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PersistedCLIAgentStatus {
    InProgress,
    Blocked,
    Success,
    Failed,
    Cancelled,
}

/// The latest CLI agent session seen in a terminal pane, persisted so it can be resumed later.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersistedCLIAgentSession {
    pub agent: CLIAgent,
    /// The agent's own session id (Claude Code session id, Codex thread id, agy conversation id).
    #[serde(default)]
    pub session_id: Option<String>,
    /// The first working directory reported for `session_id`. Agents look sessions up relative
    /// to the directory they were started in, so resuming `cd`s here first.
    #[serde(default)]
    pub launch_cwd: Option<String>,
    /// The latest user prompt, used as the session's title.
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub transcript_path: Option<String>,
    /// Not kept current: status flips are frequent and must not trigger saves, so live
    /// sessions don't fill it in. Kept so records that have it still parse.
    #[serde(
        default,
        deserialize_with = "deserialize_lenient_status",
        skip_serializing_if = "Option::is_none"
    )]
    pub status: Option<PersistedCLIAgentStatus>,
    /// `user@host` when the agent ran over SSH. Such sessions can't be resumed from the fresh
    /// local shell of a restored pane, so only the command is offered.
    #[serde(default)]
    pub remote_host: Option<String>,
    /// Whether Warp saw the agent start from this pane's own local shell: the running command
    /// was the agent (directly or through an alias Warp resolved). Only such sessions are resumed
    /// by typing a command into the restored pane. Others, e.g. an agent in an SSH session Warp
    /// didn't take over, in mosh or in tmux, are copy-only. Missing in older records, which are
    /// treated as copy-only.
    #[serde(default)]
    pub launched_locally: bool,
    /// Whether the session was evidently interactive: the pane's running command was the agent
    /// itself, or the agent showed a prompt only interactive sessions show. A headless run (e.g.
    /// `claude -p` inside `npm test` or a git hook) never is. Only such sessions are resumed
    /// automatically or replace an interrupted session the pane offers. Missing in older records.
    #[serde(default)]
    pub evidently_interactive: bool,
    #[serde(default)]
    pub updated_at_unix_ms: i64,
    /// When the session last changed status (unix ms), so the status-ordered vertical tabs panel
    /// keeps its age and position after a restart. Filled in from the live activity when the app
    /// state is saved, and not compared by [`Self::has_same_content`], so status flips don't
    /// cause saves. Missing in older records.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_activity_at_unix_ms: Option<i64>,
    /// Fork: the session's name (see [`super::session_name`]), so that the restored pane's
    /// banner and its row in the vertical tabs panel show it. Kept in step with the live session
    /// by the pane, and not compared by [`Self::has_same_content`]. Missing in older records.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_name: Option<String>,
    /// Fork: the session hadn't done anything yet (no prompt, reply, summary or status change)
    /// when it was saved, e.g. an agent opened in a tab and not used before Warp quit or
    /// crashed. Such a record only serves a restart: resuming it resumes its conversation when
    /// there is one (e.g. it was started with `--resume`) and otherwise starts a new session in
    /// the launch directory. Missing in older records, which were only saved once the session
    /// had done something.
    #[serde(default, skip_serializing_if = "is_false")]
    pub awaiting_first_prompt: bool,
}

/// What the commands that bring a saved session back do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionCommand {
    /// Resume the saved session's conversation.
    Resume,
    /// Start a new session of the same agent, for a saved session that had no conversation.
    StartNew,
}

/// What a pane saw of how the agent session reporting through it was started.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LaunchObservation {
    /// The pane's running command started the agent in its local shell (see
    /// [`PersistedCLIAgentSession::launched_locally`]).
    pub launched_locally: bool,
    /// The pane's running command is the agent itself (directly or through an alias), rather
    /// than e.g. a script that runs it.
    pub started_as_agent: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// Unknown statuses (e.g. written by a newer build) are dropped instead of invalidating the
/// whole record.
fn deserialize_lenient_status<'de, D>(
    deserializer: D,
) -> Result<Option<PersistedCLIAgentStatus>, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(value.and_then(|value| serde_json::from_value(value).ok()))
}

/// Whether Warp knows how to resume sessions of this agent.
///
/// Fork: agy (the Antigravity CLI) too. It reports its conversation id through the WarpOss agy
/// hook (`session_id` in its `prompt_submit` and `stop` messages), and `agy --conversation=<id>`
/// resumes that conversation.
pub fn is_resumable_agent(agent: CLIAgent) -> bool {
    match agent {
        CLIAgent::Claude | CLIAgent::Codex | CLIAgent::Antigravity => true,
        CLIAgent::Gemini
        | CLIAgent::Amp
        | CLIAgent::Droid
        | CLIAgent::OpenCode
        | CLIAgent::Copilot
        | CLIAgent::Pi
        | CLIAgent::OhMyPi
        | CLIAgent::Auggie
        | CLIAgent::CursorCli
        | CLIAgent::Goose
        | CLIAgent::Hermes
        | CLIAgent::Vibe
        | CLIAgent::Grok
        | CLIAgent::Kiro
        | CLIAgent::Muse
        | CLIAgent::WarpTui
        | CLIAgent::Unknown => false,
    }
}

/// Fork: whether the agent reports the session it runs as soon as it starts, so a resume is
/// confirmed by the agent reporting the resumed session's id. Claude Code's and Codex's plugins
/// send a `SessionStart` with it. agy runs its hooks only once a prompt is sent (a resumed
/// conversation fires none before that), so its resume can only be confirmed by the resume
/// command having started it: the command names the conversation.
pub fn reports_session_on_start(agent: CLIAgent) -> bool {
    match agent {
        CLIAgent::Antigravity => false,
        CLIAgent::Claude
        | CLIAgent::Codex
        | CLIAgent::Gemini
        | CLIAgent::Amp
        | CLIAgent::Droid
        | CLIAgent::OpenCode
        | CLIAgent::Copilot
        | CLIAgent::Pi
        | CLIAgent::OhMyPi
        | CLIAgent::Auggie
        | CLIAgent::CursorCli
        | CLIAgent::Goose
        | CLIAgent::Hermes
        | CLIAgent::Vibe
        | CLIAgent::Grok
        | CLIAgent::Kiro
        | CLIAgent::Muse
        | CLIAgent::WarpTui
        | CLIAgent::Unknown => true,
    }
}

/// The valid session id the live session's agent instance would be resumed with, if any. See
/// [`super::CLIAgentSessionContext::resume_session_id`].
pub(crate) fn reported_session_id(session: &CLIAgentSession) -> Option<&str> {
    session
        .session_context
        .resume_session_id
        .as_deref()
        .and_then(valid_session_id)
}

/// Returns the trimmed value, or `None` if it is empty.
pub(crate) fn non_empty(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|value| !value.is_empty())
}

/// Returns the session id if it is safe to pass to an agent's resume command: a non-empty token
/// of ASCII alphanumerics, `-`, `_`, `.` or `:` that doesn't look like a flag.
pub(crate) fn valid_session_id(session_id: &str) -> Option<&str> {
    let session_id = session_id.trim();
    let is_valid = !session_id.is_empty()
        && session_id.len() <= MAX_SESSION_ID_LEN
        && !session_id.starts_with('-')
        && session_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':'));
    is_valid.then_some(session_id)
}

fn truncate_title(title: &str) -> String {
    title.chars().take(MAX_TITLE_CHARS).collect()
}

/// Returns the trimmed value if it's non-empty and has no control characters. Used for paths
/// and host names, which are typed into a shell or shown verbatim, so a value with control
/// characters is dropped rather than repaired.
pub(crate) fn non_empty_without_control_chars(value: Option<&str>) -> Option<&str> {
    non_empty(value).filter(|value| !value.chars().any(char::is_control))
}

/// Characters that could reorder or hide displayed text.
fn is_bidi_control(c: char) -> bool {
    matches!(c, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

impl PersistedCLIAgentSession {
    /// Parses a persisted record. Returns `None` (logging a warning) for malformed JSON, an
    /// unknown format version, an agent that can't be resumed, or a missing or unsafe session id.
    /// Other empty or invalid fields are dropped rather than rejecting the record.
    pub fn from_json(json: &str) -> Option<Self> {
        let value = match serde_json::from_str::<serde_json::Value>(json) {
            Ok(value) => value,
            Err(err) => {
                log::warn!("Ignoring malformed persisted CLI agent session: {err}");
                return None;
            }
        };
        // Records without a version predate versioning and use the first format.
        let version = match value.get(VERSION_KEY) {
            None => Some(FORMAT_VERSION),
            Some(version) => version.as_u64(),
        };
        if version != Some(FORMAT_VERSION) {
            log::warn!("Ignoring persisted CLI agent session with unknown format version");
            return None;
        }
        match serde_json::from_value::<Self>(value) {
            Ok(record) => record.sanitized(),
            Err(err) => {
                log::warn!("Ignoring malformed persisted CLI agent session: {err}");
                None
            }
        }
    }

    pub fn to_json(&self) -> Option<String> {
        let mut value = serde_json::to_value(self)
            .inspect_err(|err| log::warn!("Failed to serialize CLI agent session: {err}"))
            .ok()?;
        let Some(object) = value.as_object_mut() else {
            log::warn!("CLI agent session didn't serialize to a JSON object");
            return None;
        };
        object.insert(VERSION_KEY.to_owned(), FORMAT_VERSION.into());
        Some(value.to_string())
    }

    fn sanitized(self) -> Option<Self> {
        if !is_resumable_agent(self.agent) {
            return None;
        }
        let Some(session_id) = self.session_id.as_deref().and_then(valid_session_id) else {
            log::warn!("Ignoring persisted CLI agent session without a usable session id");
            return None;
        };
        let owned = |value: Option<String>| {
            non_empty_without_control_chars(value.as_deref()).map(str::to_owned)
        };
        Some(Self {
            agent: self.agent,
            session_id: Some(session_id.to_owned()),
            launch_cwd: owned(self.launch_cwd),
            title: non_empty(self.title.as_deref()).map(truncate_title),
            transcript_path: owned(self.transcript_path),
            status: self.status,
            remote_host: owned(self.remote_host),
            launched_locally: self.launched_locally,
            evidently_interactive: self.evidently_interactive,
            updated_at_unix_ms: self.updated_at_unix_ms,
            last_activity_at_unix_ms: self.last_activity_at_unix_ms.filter(|at| *at > 0),
            session_name: self.session_name.as_deref().and_then(clean_session_name),
            awaiting_first_prompt: self.awaiting_first_prompt,
        })
    }

    /// Builds the record for a live session, or `None` if it isn't worth resuming.
    ///
    /// A session is only persisted once it has a session id and has done something beyond
    /// starting (a prompt, a status change, a summary or a response): resuming a session that
    /// never received a prompt is pointless, and without an id the only fallback
    /// (`claude --continue` / `codex resume --last`) could pick another pane's session.
    ///
    /// Fields the live session hasn't reported yet are carried over from `previous` when it
    /// describes the same agent session (e.g. a restored record that is being resumed), and the
    /// launch directory stays pinned to the first one seen for a session id. `pane_cwd` is the
    /// fallback launch directory for agents that don't report one. `launch` is what the pane saw
    /// of the running command (see [`Self::launched_locally`] and
    /// [`Self::evidently_interactive`]); once seen, either sticks for the session.
    /// `updated_at_unix_ms` only advances when the content changes.
    pub fn from_live_session(
        session: &CLIAgentSession,
        pane_cwd: Option<&str>,
        previous: Option<&Self>,
        launch: LaunchObservation,
        now_unix_ms: i64,
    ) -> Option<Self> {
        Self::from_live(session, pane_cwd, previous, launch, now_unix_ms, false)
    }

    /// Fork: like [`Self::from_live_session`], but an evidently interactive session that hasn't
    /// done anything yet is kept too, marked [`Self::awaiting_first_prompt`], so that a restart
    /// brings back the agent that was open in the pane.
    pub fn from_live_session_or_awaiting_first_prompt(
        session: &CLIAgentSession,
        pane_cwd: Option<&str>,
        previous: Option<&Self>,
        launch: LaunchObservation,
        now_unix_ms: i64,
    ) -> Option<Self> {
        Self::from_live(session, pane_cwd, previous, launch, now_unix_ms, true)
    }

    fn from_live(
        session: &CLIAgentSession,
        pane_cwd: Option<&str>,
        previous: Option<&Self>,
        launch: LaunchObservation,
        now_unix_ms: i64,
        keep_awaiting_first_prompt: bool,
    ) -> Option<Self> {
        let agent = session.agent;
        if !is_resumable_agent(agent) {
            return None;
        }
        let context = &session.session_context;
        let previous_same_agent = previous.filter(|previous| previous.agent == agent);
        let session_id = reported_session_id(session)
            .map(str::to_owned)
            .or_else(|| previous_same_agent.and_then(|previous| previous.session_id.clone()))?;
        let previous_same_session = previous_same_agent
            .filter(|previous| previous.session_id.as_deref() == Some(session_id.as_str()));

        let launch_cwd = previous_same_session
            .and_then(|previous| previous.launch_cwd.as_deref())
            .or_else(|| non_empty_without_control_chars(context.launch_cwd.as_deref()))
            .or_else(|| non_empty_without_control_chars(pane_cwd))
            .map(str::to_owned);
        let title = context
            .latest_user_prompt()
            // A prompt reported by a nested run (e.g. `claude -p` started by the agent's shell
            // tool) or another agent describes that run, not the session this record resumes.
            .filter(|_| !context.query_from_other_session)
            .map(|title| truncate_title(&title))
            .or_else(|| previous_same_session.and_then(|previous| previous.title.clone()));
        let transcript_path = non_empty_without_control_chars(context.transcript_path.as_deref())
            .map(str::to_owned)
            .or_else(|| {
                previous_same_session.and_then(|previous| previous.transcript_path.clone())
            });

        let has_activity = title.is_some()
            || context.title_like_text().is_some()
            || non_empty(context.response.as_deref()).is_some()
            || !matches!(session.status, CLIAgentSessionStatus::InProgress)
            // Once saved with activity, a session stays a conversation to resume.
            || previous_same_session.is_some_and(|previous| !previous.awaiting_first_prompt);

        let launched_locally = launch.launched_locally
            || previous_same_session.is_some_and(|previous| previous.launched_locally);
        let evidently_interactive = launch.started_as_agent
            || context.showed_interactive_prompt
            || previous_same_session.is_some_and(|previous| previous.evidently_interactive);
        if !(has_activity || (keep_awaiting_first_prompt && evidently_interactive)) {
            return None;
        }
        let mut record = Self {
            agent,
            session_id: Some(session_id),
            launch_cwd,
            title,
            transcript_path,
            status: None,
            remote_host: non_empty_without_control_chars(session.remote_host.as_deref())
                .map(str::to_owned),
            launched_locally,
            evidently_interactive,
            updated_at_unix_ms: now_unix_ms,
            // Taken from the live activity when the app state is saved.
            last_activity_at_unix_ms: previous_same_session
                .and_then(|previous| previous.last_activity_at_unix_ms),
            // Kept in step with the live session by the pane.
            session_name: previous_same_session.and_then(|previous| previous.session_name.clone()),
            awaiting_first_prompt: !has_activity,
        };
        if let Some(previous) = previous
            && previous.has_same_content(&record)
        {
            record.updated_at_unix_ms = previous.updated_at_unix_ms;
        }
        Some(record)
    }

    /// Whether both records describe the same session, ignoring when they were updated and the
    /// (unread) status, so status flips don't cause saves.
    pub fn has_same_content(&self, other: &Self) -> bool {
        self.agent == other.agent
            && self.session_id == other.session_id
            && self.launch_cwd == other.launch_cwd
            && self.title == other.title
            && self.transcript_path == other.transcript_path
            && self.remote_host == other.remote_host
            && self.launched_locally == other.launched_locally
            && self.evidently_interactive == other.evidently_interactive
            && self.awaiting_first_prompt == other.awaiting_first_prompt
    }

    pub fn is_remote(&self) -> bool {
        self.remote_host.is_some()
    }

    /// Whether the session can be resumed by typing its command into the restored pane's local
    /// shell. Other sessions are informational: the banner and the sidebar only offer to copy
    /// the command.
    pub fn can_resume_here(&self) -> bool {
        !self.is_remote() && self.launched_locally
    }

    /// Fork: how to bring this session back, given whether its transcript exists on this
    /// machine (see [`transcript_exists`]; `None` when that can't be determined). Only a session
    /// saved before it did anything, and known to have no conversation, starts anew: resuming it
    /// would fail. Whether the transcript exists only matters for such sessions.
    pub fn session_command(&self, transcript_exists: Option<bool>) -> SessionCommand {
        if self.awaiting_first_prompt && transcript_exists == Some(false) {
            SessionCommand::StartNew
        } else {
            SessionCommand::Resume
        }
    }

    /// Fork: what to call the session: its name, else [`Self::display_title`].
    pub fn display_name(&self) -> Option<String> {
        self.session_name
            .as_deref()
            .and_then(clean_session_name)
            .or_else(|| self.display_title())
    }

    /// Single-line title for display, if the session has one, without control characters.
    pub fn display_title(&self) -> Option<String> {
        let title = non_empty(self.title.as_deref())?;
        let title = title
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .filter(|&c| !c.is_control() && !is_bidi_control(c))
            .collect::<String>();
        non_empty(Some(title.as_str())).map(str::to_owned)
    }

    /// The agent command that resumes this session, without changing directories.
    pub fn agent_resume_command(&self, shell_type: ShellType) -> Option<String> {
        self.agent_command(SessionCommand::Resume, shell_type)
    }

    /// The agent command that brings this session back as `command` says, without changing
    /// directories.
    pub fn agent_command(&self, command: SessionCommand, shell_type: ShellType) -> Option<String> {
        let session_id = self.session_id.as_deref().and_then(valid_session_id);
        let command = match (self.agent, command, session_id) {
            (CLIAgent::Claude, SessionCommand::StartNew, _) => "claude".to_owned(),
            (CLIAgent::Claude, SessionCommand::Resume, Some(id)) => {
                format!("claude --resume {}", quote_shell_arg(id, shell_type))
            }
            (CLIAgent::Claude, SessionCommand::Resume, None) => "claude --continue".to_owned(),
            (CLIAgent::Codex, SessionCommand::StartNew, _) => "codex".to_owned(),
            (CLIAgent::Codex, SessionCommand::Resume, Some(id)) => {
                format!("codex resume {}", quote_shell_arg(id, shell_type))
            }
            (CLIAgent::Codex, SessionCommand::Resume, None) => "codex resume --last".to_owned(),
            // Fork: the command agy itself prints when it exits. Without an id there's nothing
            // to resume: `agy --continue` picks the most recent conversation, which may be
            // another tab's.
            (CLIAgent::Antigravity, SessionCommand::StartNew, _) => "agy".to_owned(),
            (CLIAgent::Antigravity, SessionCommand::Resume, Some(id)) => {
                format!("agy --conversation={}", quote_shell_arg(id, shell_type))
            }
            (CLIAgent::Antigravity, SessionCommand::Resume, None) => return None,
            (
                CLIAgent::Gemini
                | CLIAgent::Amp
                | CLIAgent::Droid
                | CLIAgent::OpenCode
                | CLIAgent::Copilot
                | CLIAgent::Pi
                | CLIAgent::OhMyPi
                | CLIAgent::Auggie
                | CLIAgent::CursorCli
                | CLIAgent::Goose
                | CLIAgent::Hermes
                | CLIAgent::Vibe
                | CLIAgent::Grok
                | CLIAgent::Kiro
                | CLIAgent::Muse
                | CLIAgent::WarpTui
                | CLIAgent::Unknown,
                _,
                _,
            ) => return None,
        };
        Some(command)
    }

    /// The commands that resume this session in a shell whose working directory is `pane_cwd`:
    /// a `cd` to the launch directory (omitted when the pane is already there), then the agent
    /// command. They're meant to run as separate blocks, the agent only if `cd` succeeds, so
    /// Warp's command detection recognizes the agent.
    pub fn resume_command_steps(
        &self,
        shell_type: ShellType,
        pane_cwd: Option<&str>,
    ) -> Option<Vec<String>> {
        self.command_steps(SessionCommand::Resume, shell_type, pane_cwd)
    }

    /// Like [`Self::resume_command_steps`], for `command`.
    pub fn command_steps(
        &self,
        command: SessionCommand,
        shell_type: ShellType,
        pane_cwd: Option<&str>,
    ) -> Option<Vec<String>> {
        let agent_command = self.agent_command(command, shell_type)?;
        let mut steps = Vec::with_capacity(2);
        if let Some(launch_cwd) = non_empty(self.launch_cwd.as_deref())
            && !paths_match(launch_cwd, pane_cwd)
        {
            steps.push(change_directory_command(launch_cwd, shell_type));
        }
        steps.push(agent_command);
        Some(steps)
    }

    /// A single command line that resumes this session from any directory.
    pub fn resume_command_line(&self, shell_type: ShellType) -> Option<String> {
        self.command_line(SessionCommand::Resume, shell_type)
    }

    /// Like [`Self::resume_command_line`], for `command`.
    pub fn command_line(&self, command: SessionCommand, shell_type: ShellType) -> Option<String> {
        let agent_command = self.agent_command(command, shell_type)?;
        let Some(launch_cwd) = non_empty(self.launch_cwd.as_deref()) else {
            return Some(agent_command);
        };
        let cd = change_directory_command(launch_cwd, shell_type);
        Some(match shell_type {
            // Windows PowerShell 5.1 doesn't support `&&`.
            ShellType::PowerShell => format!("{cd}; if ($?) {{ {agent_command} }}"),
            ShellType::Bash | ShellType::Zsh | ShellType::Fish => {
                format!("{cd} && {agent_command}")
            }
        })
    }
}

fn change_directory_command(path: &str, shell_type: ShellType) -> String {
    // `cd` would treat a leading `-` as an option even when quoted.
    let path = if path.starts_with('-') {
        format!("./{path}")
    } else {
        path.to_owned()
    };
    let quoted = quote_shell_arg(&path, shell_type);
    match shell_type {
        ShellType::PowerShell => format!("Set-Location -LiteralPath {quoted}"),
        ShellType::Bash | ShellType::Zsh | ShellType::Fish => format!("cd {quoted}"),
    }
}

fn paths_match(launch_cwd: &str, pane_cwd: Option<&str>) -> bool {
    fn normalize(path: &str) -> &str {
        let trimmed = path.trim_end_matches(['/', '\\']);
        if trimmed.is_empty() { path } else { trimmed }
    }
    non_empty(pane_cwd).is_some_and(|pane_cwd| normalize(launch_cwd) == normalize(pane_cwd))
}

/// Whether `value` can be passed to `shell_type` unquoted. Deliberately conservative: anything
/// beyond a path-like token is quoted.
fn is_bare_word(value: &str, shell_type: ShellType) -> bool {
    match shell_type {
        ShellType::PowerShell => false,
        ShellType::Bash | ShellType::Zsh | ShellType::Fish => {
            !value.is_empty()
                && value
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '_' | '-' | ':'))
        }
    }
}

/// Quotes `value` as a single literal argument for `shell_type`.
pub fn quote_shell_arg(value: &str, shell_type: ShellType) -> String {
    if is_bare_word(value, shell_type) {
        return value.to_owned();
    }
    match shell_type {
        // `shell_quote_arg` leaves backslashes alone, but fish treats `\\` and `\'` as escapes
        // inside single quotes.
        ShellType::Fish => format!("'{}'", value.replace('\\', r"\\").replace('\'', r"\'")),
        // PowerShell also treats typographic single quotes as quote characters; doubling any
        // of them inside a single-quoted string yields that character literally.
        ShellType::PowerShell => {
            let mut quoted = String::with_capacity(value.len() + 2);
            quoted.push('\'');
            for c in value.chars() {
                if matches!(c, '\'' | '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}') {
                    quoted.push(c);
                }
                quoted.push(c);
            }
            quoted.push('\'');
            quoted
        }
        ShellType::Bash | ShellType::Zsh => shell_quote_arg(value, shell_type),
    }
}

/// Whether the agent's transcript for `record` exists on this machine: `Some(false)` when it's
/// known to be missing, `None` when it can't be determined. Does blocking file system I/O, so
/// it must run off the main thread.
#[cfg(not(target_family = "wasm"))]
pub fn transcript_exists(record: &PersistedCLIAgentSession) -> Option<bool> {
    use std::path::Path;

    use crate::ai::agent_sdk::driver::harness::{claude_transcript, codex_transcript};

    if record.is_remote() {
        return None;
    }
    if let Some(path) = non_empty(record.transcript_path.as_deref())
        && Path::new(path).is_file()
    {
        return Some(true);
    }
    let session_id = record.session_id.as_deref().and_then(valid_session_id)?;
    match record.agent {
        CLIAgent::Claude => {
            let projects_dir = claude_transcript::claude_config_dir()
                .ok()?
                .join("projects");
            let file_name = format!("{session_id}.jsonl");
            let entries = std::fs::read_dir(&projects_dir).ok()?;
            let found = entries
                .flatten()
                .any(|entry| entry.path().join(&file_name).is_file());
            Some(found)
        }
        CLIAgent::Codex => {
            let session_id = uuid::Uuid::parse_str(session_id).ok()?;
            let sessions_root = codex_transcript::codex_sessions_root().ok()?;
            Some(codex_transcript::find_session_file(&sessions_root, session_id).is_some())
        }
        CLIAgent::Gemini
        | CLIAgent::Amp
        | CLIAgent::Droid
        | CLIAgent::OpenCode
        | CLIAgent::Copilot
        | CLIAgent::Pi
        | CLIAgent::OhMyPi
        | CLIAgent::Auggie
        | CLIAgent::CursorCli
        | CLIAgent::Goose
        | CLIAgent::Hermes
        | CLIAgent::Vibe
        | CLIAgent::Antigravity
        | CLIAgent::Grok
        | CLIAgent::Kiro
        | CLIAgent::Muse
        | CLIAgent::WarpTui
        | CLIAgent::Unknown => None,
    }
}

#[cfg(test)]
#[path = "restore_tests.rs"]
mod tests;
