use std::cell::RefCell;
use std::rc::Rc;

use warp_core::settings::Setting as _;
use warp_terminal::model::escape_sequences::{BRACKETED_PASTE_END, BRACKETED_PASTE_START};
use warpui::units::IntoLines;
use warpui::{App, AppContext, SingletonEntity, ViewContext, ViewHandle};

use super::super::{AIBlockMetadata, RichContentMetadata, RichContentType};
use super::*;
use crate::ai::agent::conversation::AIConversationId;
use crate::ai::agent::task::TaskId;
use crate::ai::agent::{AIAgentInput, ServerOutputId, UserQueryMode};
use crate::ai::blocklist::agent_view::AgentViewEntryOrigin;
use crate::ai::blocklist::block::cli_controller::UserTakeOverReason;
use crate::ai::blocklist::model::{
    AIBlockModel, AIBlockOutputStatus, AIRequestType, OutputStatusUpdateCallback,
};
use crate::ai::blocklist::{AIBlock, ClientIdentifiers};
use crate::ai::llms::LLMId;
use crate::features::FeatureFlag;
use crate::settings::{AISettings, FocusedTerminalInfo};
use crate::terminal::block_list_viewport::ScrollPosition;
use crate::terminal::cli_agent_sessions::{
    CLIAgentInputState, CLIAgentSession, CLIAgentSessionContext, CLIAgentSessionStatus,
    CLIAgentSessionsModel,
};
use crate::terminal::model::ansi::{BootstrappedValue, Handler as _, InitShellValue};
use crate::terminal::session_settings::CLIAgentToolbarChipSelection;
use crate::terminal::shared_session::SharedSessionSource;
use crate::terminal::{CLIAgent, Event};
use crate::test_util::add_window_with_terminal;
use crate::test_util::terminal::{
    add_window_with_id_and_terminal, initialize_app_for_terminal_view,
};

struct PendingAIBlockModel {
    conversation_id: AIConversationId,
    input: Vec<AIAgentInput>,
    model_id: LLMId,
}

impl PendingAIBlockModel {
    fn new(conversation_id: AIConversationId, input: Vec<AIAgentInput>) -> Self {
        Self {
            conversation_id,
            input,
            model_id: LLMId::from("fake-llm"),
        }
    }
}

impl AIBlockModel for PendingAIBlockModel {
    type View = AIBlock;

    fn status(&self, _app: &AppContext) -> AIBlockOutputStatus {
        AIBlockOutputStatus::Pending
    }

    fn server_output_id(&self, _app: &AppContext) -> Option<ServerOutputId> {
        None
    }

    fn model_id(&self, _app: &AppContext) -> Option<LLMId> {
        None
    }

    fn base_model<'a>(&'a self, _app: &'a AppContext) -> Option<&'a LLMId> {
        Some(&self.model_id)
    }

    fn inputs_to_render<'a>(&'a self, _app: &'a AppContext) -> &'a [AIAgentInput] {
        &self.input
    }

    fn conversation_id(&self, _app: &AppContext) -> Option<AIConversationId> {
        Some(self.conversation_id)
    }

    fn on_updated_output(
        &self,
        _callback: OutputStatusUpdateCallback<AIBlock>,
        _ctx: &mut ViewContext<AIBlock>,
    ) {
    }

    fn request_type(&self, _app: &AppContext) -> AIRequestType {
        AIRequestType::Active
    }
}

fn simulate_user_started_long_running_command(view: &mut TerminalView) {
    {
        let mut model = view.model.lock();
        model.init_shell(InitShellValue {
            session_id: 0.into(),
            shell: "zsh".to_owned(),
            ..Default::default()
        });
        model.bootstrapped(BootstrappedValue {
            shell: "zsh".to_owned(),
            ..Default::default()
        });
        model.simulate_long_running_block("ssh localhost", "Password:");
    }
}

fn start_claude_session(view: &TerminalView, ctx: &mut ViewContext<TerminalView>) {
    let view_id = view.id();
    CLIAgentSessionsModel::handle(ctx).update(ctx, |sessions, ctx| {
        sessions.set_session(
            view_id,
            CLIAgentSession {
                agent: CLIAgent::Claude,
                status: CLIAgentSessionStatus::InProgress,
                session_context: CLIAgentSessionContext::default(),
                input_state: CLIAgentInputState::Closed,
                listener: None,
                plugin_version: None,
                remote_host: None,
                draft_text: None,
                custom_command_prefix: None,
                received_rich_notification: false,
                should_auto_toggle_input: false,
            },
            ctx,
        );
    });
}

fn is_use_agent_footer_in_blocklist(view: &TerminalView) -> bool {
    view.model
        .lock()
        .block_list()
        .removable_blocklist_item_position(&RemovableBlocklistItem::RichContent(
            view.use_agent_footer.id(),
        ))
        .is_some()
}

/// Records `terminal` as the focused terminal, as focusing it in a tab or pane does. Returns
/// whether that changed the focused terminal.
fn move_terminal_focus_to(app: &mut App, terminal: &ViewHandle<TerminalView>) -> bool {
    let terminal = terminal.downgrade();
    FocusedTerminalInfo::handle(&*app)
        .update(app, |info, ctx| info.update(terminal, false, false, ctx))
}

fn transition_to_user_handoff_state(
    view: &mut TerminalView,
    reason: UserTakeOverReason,
    ctx: &mut ViewContext<TerminalView>,
) -> AIConversationId {
    let conversation_id = view.agent_view_controller().update(ctx, |controller, ctx| {
        controller
            .try_enter_inline_agent_view(None, AgentViewEntryOrigin::LongRunningCommand, ctx)
            .expect("inline agent view should create a conversation")
    });
    view.model
        .lock()
        .block_list_mut()
        .active_block_mut()
        .set_is_agent_tagged_in(true);

    let task_id = TaskId::new("test-task".to_owned());
    view.model
        .lock()
        .block_list_mut()
        .active_block_mut()
        .set_agent_interaction_mode_for_agent_monitored_command(&task_id, conversation_id)
        .expect("tagged-in command should transition to agent-monitored");

    view.cli_subagent_controller.update(ctx, |controller, ctx| {
        controller.switch_control_to_user(reason, ctx);
    });

    conversation_id
}

fn insert_pending_ai_block(
    view: &mut TerminalView,
    conversation_id: AIConversationId,
    ctx: &mut ViewContext<TerminalView>,
) {
    let ai_block_model = Rc::new(PendingAIBlockModel::new(
        conversation_id,
        vec![AIAgentInput::UserQuery {
            query: "help with this running command".to_owned(),
            context: vec![].into(),
            static_query_type: None,
            referenced_attachments: Default::default(),
            user_query_mode: UserQueryMode::default(),
            running_command: None,
            intended_agent: None,
            base: None,
        }],
    ));
    let ai_block = ctx.add_typed_action_view(|ctx| {
        AIBlock::new(
            ai_block_model.clone(),
            view.model.clone(),
            ClientIdentifiers {
                client_exchange_id: Default::default(),
                conversation_id,
                response_stream_id: None,
            },
            view.ai_controller.clone(),
            view.get_relevant_files_controller.clone(),
            None,
            None,
            view.ai_action_model.clone(),
            view.ai_context_model.clone(),
            view.find_model.clone(),
            view.active_session.clone(),
            &view.cli_subagent_controller,
            &view.model_events_handle,
            view.agent_view_controller.clone(),
            view.ambient_agent_view_model.clone(),
            view.view_handle.clone(),
            view.id(),
            ctx,
        )
    });

    view.insert_rich_content(
        Some(RichContentType::AIBlock),
        ai_block.clone(),
        Some(RichContentMetadata::AIBlock(AIBlockMetadata {
            exchange_id: Default::default(),
            conversation_id,
            ai_block_handle: ai_block,
        })),
        RichContentInsertionPosition::Append {
            insert_below_long_running_block: false,
        },
        ctx,
    );
}

#[test]
fn use_agent_footer_renders_for_manual_handoff_even_when_user_command_footer_setting_disabled() {
    App::test((), |mut app| async move {
        initialize_app_for_terminal_view(&mut app);
        FeatureFlag::AgentView.set_enabled(true);
        AISettings::handle(&app).update(&mut app, |settings, ctx| {
            let _ = settings
                .should_render_use_agent_footer_for_user_commands
                .set_value(false, ctx);
        });

        let terminal = add_window_with_terminal(&mut app, None);

        terminal.update(&mut app, |view, ctx| {
            simulate_user_started_long_running_command(view);

            view.maybe_show_use_agent_footer_in_blocklist(ctx);
            {
                let model = view.model.lock();
                assert!(!view.should_render_use_agent_footer(&model, ctx));
                let active_block_index = model.block_list().active_block_index();
                assert!(
                    model
                        .block_list()
                        .last_non_hidden_rich_content_block_after_block(Some(active_block_index))
                        .is_none()
                );
            }

            transition_to_user_handoff_state(view, UserTakeOverReason::Manual, ctx);

            view.maybe_show_use_agent_footer_in_blocklist(ctx);
            let model = view.model.lock();
            assert!(view.should_render_use_agent_footer(&model, ctx));
            let active_block_index = model.block_list().active_block_index();
            let rendered_footer_view_id = model
                .block_list()
                .last_non_hidden_rich_content_block_after_block(Some(active_block_index))
                .map(|(_, item)| item.view_id);
            assert_eq!(rendered_footer_view_id, Some(view.use_agent_footer.id()));
        });
    })
}

#[test]
fn use_agent_footer_renders_for_manual_handoff_when_unfinished_ai_block_remains() {
    App::test((), |mut app| async move {
        initialize_app_for_terminal_view(&mut app);
        FeatureFlag::AgentView.set_enabled(true);

        let terminal = add_window_with_terminal(&mut app, None);

        terminal.update(&mut app, |view, ctx| {
            simulate_user_started_long_running_command(view);

            let conversation_id = view.agent_view_controller().update(ctx, |controller, ctx| {
                controller
                    .try_enter_inline_agent_view(
                        None,
                        AgentViewEntryOrigin::LongRunningCommand,
                        ctx,
                    )
                    .expect("inline agent view should create a conversation")
            });
            view.model
                .lock()
                .block_list_mut()
                .active_block_mut()
                .set_is_agent_tagged_in(true);
            let task_id = TaskId::new("test-task".to_owned());
            view.model
                .lock()
                .block_list_mut()
                .active_block_mut()
                .set_agent_interaction_mode_for_agent_monitored_command(&task_id, conversation_id)
                .expect("tagged-in command should transition to agent-monitored");

            insert_pending_ai_block(view, conversation_id, ctx);
            assert!(view.active_ai_block(ctx).is_some());

            view.cli_subagent_controller.update(ctx, |controller, ctx| {
                controller.switch_control_to_user(UserTakeOverReason::Manual, ctx);
            });
        });

        terminal.read(&app, |view, ctx| {
            let model = view.model.lock();
            assert!(view.should_render_use_agent_footer(&model, ctx));
            let active_block_index = model.block_list().active_block_index();
            let rendered_footer_view_id = model
                .block_list()
                .last_non_hidden_rich_content_block_after_block(Some(active_block_index))
                .map(|(_, item)| item.view_id);
            assert_eq!(rendered_footer_view_id, Some(view.use_agent_footer.id()));
        });
    })
}

/// During the setup phase of a cloud agent (ambient) shared session — LRCs
/// running before any CLI agent has started — the use-agent footer must stay
/// hidden.
#[test]
fn use_agent_footer_hidden_during_cloud_agent_setup_lrc() {
    App::test((), |mut app| async move {
        initialize_app_for_terminal_view(&mut app);

        let terminal = add_window_with_terminal(&mut app, None);

        terminal.update(&mut app, |view, ctx| {
            simulate_user_started_long_running_command(view);

            // Cloud agent setup phase: ambient source type set, LRC running,
            // NO CLIAgentSession registered yet.
            view.model
                .lock()
                .set_shared_session_source(SharedSessionSource::ambient_agent(None));
            assert!(view.model.lock().is_shared_ambient_agent_session());
            assert!(
                CLIAgentSessionsModel::as_ref(ctx)
                    .session(view.id())
                    .is_none(),
                "precondition: no CLI agent session yet",
            );

            view.maybe_show_use_agent_footer_in_blocklist(ctx);

            let model = view.model.lock();
            assert!(
                !view.should_render_use_agent_footer(&model, ctx),
                "footer should be hidden during cloud agent setup LRCs",
            );
            let active_block_index = model.block_list().active_block_index();
            assert!(
                model
                    .block_list()
                    .last_non_hidden_rich_content_block_after_block(Some(active_block_index))
                    .is_none(),
                "footer rich content should not be in the blocklist during cloud setup",
            );
        });
    })
}

/// When viewing a shared cloud-agent (ambient agent) session whose sharer is
/// running a CLI agent, the CLI agent footer should still render.
#[test]
fn cli_agent_footer_renders_for_viewer_of_shared_cloud_agent_session() {
    App::test((), |mut app| async move {
        initialize_app_for_terminal_view(&mut app);

        let terminal = add_window_with_terminal(&mut app, None);

        terminal.update(&mut app, |view, ctx| {
            simulate_user_started_long_running_command(view);

            // Mark the model as a shared ambient (cloud) agent session, mirroring
            // what the viewer's terminal manager does on `JoinedSuccessfully`.
            view.model
                .lock()
                .set_shared_session_source(SharedSessionSource::ambient_agent(None));
            assert!(view.model.lock().is_shared_ambient_agent_session());

            // Inject a CLI agent session as `apply_cli_agent_state_update` would on
            // the viewer when the sharer reports an active CLI agent.
            let view_id = view.id();
            CLIAgentSessionsModel::handle(ctx).update(ctx, |sessions, ctx| {
                sessions.set_session(
                    view_id,
                    CLIAgentSession {
                        agent: CLIAgent::Claude,
                        status: CLIAgentSessionStatus::InProgress,
                        session_context: CLIAgentSessionContext::default(),
                        input_state: CLIAgentInputState::Closed,
                        listener: None,
                        plugin_version: None,
                        remote_host: None,
                        draft_text: None,
                        custom_command_prefix: None,
                        received_rich_notification: false,
                        should_auto_toggle_input: false,
                    },
                    ctx,
                );
            });

            view.maybe_show_use_agent_footer_in_blocklist(ctx);

            let model = view.model.lock();
            assert!(
                view.should_render_use_agent_footer(&model, ctx),
                "footer should render for viewer of shared cloud agent session with CLI agent",
            );
            let active_block_index = model.block_list().active_block_index();
            let rendered_footer_view_id = model
                .block_list()
                .last_non_hidden_rich_content_block_after_block(Some(active_block_index))
                .map(|(_, item)| item.view_id);
            assert_eq!(rendered_footer_view_id, Some(view.use_agent_footer.id()));
        });
    })
}

#[test]
fn cli_agent_footer_does_not_render_for_warp_tui_session() {
    App::test((), |mut app| async move {
        initialize_app_for_terminal_view(&mut app);

        let terminal = add_window_with_terminal(&mut app, None);

        terminal.update(&mut app, |view, ctx| {
            simulate_user_started_long_running_command(view);

            CLIAgentSessionsModel::handle(ctx).update(ctx, |sessions, ctx| {
                sessions.set_session(
                    view.id(),
                    CLIAgentSession {
                        agent: CLIAgent::WarpTui,
                        status: CLIAgentSessionStatus::InProgress,
                        session_context: CLIAgentSessionContext::default(),
                        input_state: CLIAgentInputState::Closed,
                        listener: None,
                        plugin_version: None,
                        remote_host: None,
                        draft_text: None,
                        custom_command_prefix: None,
                        received_rich_notification: false,
                        should_auto_toggle_input: false,
                    },
                    ctx,
                );
            });

            view.maybe_show_use_agent_footer_in_blocklist(ctx);

            let model = view.model.lock();
            assert!(!view.should_render_use_agent_footer(&model, ctx));
            let active_block_index = model.block_list().active_block_index();
            assert!(
                model
                    .block_list()
                    .last_non_hidden_rich_content_block_after_block(Some(active_block_index))
                    .is_none()
            );
        });
    })
}
#[test]
fn test_rich_input_submit_strategy_for_muse_uses_bracketed_paste() {
    assert_eq!(
        rich_input_submit_strategy(CLIAgent::Muse),
        RichInputSubmitStrategy::BracketedPaste
    );
}

#[test]
fn test_rich_input_submit_strategy_for_oh_my_pi() {
    assert_eq!(
        rich_input_submit_strategy(CLIAgent::OhMyPi),
        RichInputSubmitStrategy::BracketedPaste
    );
}

#[test]
fn test_rich_input_submit_strategy_for_antigravity() {
    assert_eq!(
        rich_input_submit_strategy(CLIAgent::Antigravity),
        RichInputSubmitStrategy::DelayedEnter
    );
}

/// Hermes interprets embedded newlines as submit actions when text is written
/// directly. Bracketed paste preserves them as part of one input payload.
#[test]
fn test_rich_input_submit_strategy_for_hermes_uses_bracketed_paste() {
    assert_eq!(
        rich_input_submit_strategy(CLIAgent::Hermes),
        RichInputSubmitStrategy::BracketedPaste
    );
}

#[test]
fn insert_cli_agent_voice_text_hermes_multiline_uses_bracketed_paste_without_submitting() {
    App::test((), |mut app| async move {
        initialize_app_for_terminal_view(&mut app);

        let terminal = add_window_with_terminal(&mut app, None);
        let pty_writes = Rc::new(RefCell::new(Vec::new()));
        let writes = pty_writes.clone();
        app.update(|ctx| {
            ctx.subscribe_to_view(&terminal, move |_, event, _| {
                if let Event::WriteBytesToPty { bytes } = event {
                    writes.borrow_mut().push(bytes.to_vec());
                }
            });
        });

        terminal.update(&mut app, |view, ctx| {
            CLIAgentSessionsModel::handle(ctx).update(ctx, |sessions, ctx| {
                sessions.set_session(
                    view.view_id,
                    CLIAgentSession {
                        agent: CLIAgent::Hermes,
                        status: CLIAgentSessionStatus::InProgress,
                        session_context: CLIAgentSessionContext::default(),
                        input_state: CLIAgentInputState::Closed,
                        should_auto_toggle_input: false,
                        listener: None,
                        remote_host: None,
                        plugin_version: None,
                        draft_text: None,
                        custom_command_prefix: None,
                        received_rich_notification: false,
                    },
                    ctx,
                );
            });

            view.handle_use_agent_footer_event(
                &UseAgentToolbarEvent::InsertIntoCLIPty("line1\nline2".to_owned()),
                ctx,
            );
        });

        let writes = pty_writes.borrow();
        assert_eq!(
            writes.len(),
            1,
            "voice transcription should be inserted without a separate submit"
        );

        let mut expected_paste =
            Vec::with_capacity(BRACKETED_PASTE_START.len() + 11 + BRACKETED_PASTE_END.len());
        expected_paste.extend_from_slice(BRACKETED_PASTE_START);
        expected_paste.extend_from_slice(b"line1\nline2");
        expected_paste.extend_from_slice(BRACKETED_PASTE_END);
        assert_eq!(writes[0], expected_paste);
    })
}

/// Moving focus to another terminal (switching tabs, panes or windows) makes `AISettings`
/// re-emit `IsAnyAIEnabled` to every terminal. A terminal whose CLI agent footer is already shown
/// must leave it in place: re-inserting it scrolled the terminal to the bottom, so the user lost
/// their place in an agent's output after switching to another tab and back.
#[test]
fn cli_agent_footer_keeps_scroll_position_when_focus_moves_to_another_terminal() {
    App::test((), |mut app| async move {
        initialize_app_for_terminal_view(&mut app);

        let terminal = add_window_with_terminal(&mut app, None);
        let scrolled_position = terminal.update(&mut app, |view, ctx| {
            {
                let mut model = view.model.lock();
                model.simulate_long_running_block("claude", "");
                model.process_bytes("agent output\r\n".repeat(200).as_str());
            }
            start_claude_session(view, ctx);
            view.maybe_show_use_agent_footer_in_blocklist(ctx);
            assert!(is_use_agent_footer_in_blocklist(view));

            view.scroll(5.into_lines(), ctx);
            let position = view.scroll_position();
            assert!(
                matches!(position, ScrollPosition::FixedWithinLongRunningBlock { .. }),
                "scrolling up should fix the position inside the agent's output, got {position:?}",
            );
            position
        });

        // Focus this terminal, then another one, as switching to another tab does.
        let other_terminal = add_window_with_terminal(&mut app, None);
        move_terminal_focus_to(&mut app, &terminal);
        assert!(
            move_terminal_focus_to(&mut app, &other_terminal),
            "focus should move to the other terminal",
        );

        terminal.read(&app, |view, _| {
            assert_eq!(view.scroll_position(), scrolled_position);
            assert!(is_use_agent_footer_in_blocklist(view));
        });
    })
}

/// Settings changes still hide and re-show the CLI agent footer; only a footer that stays
/// visible is left in place.
#[test]
fn cli_agent_footer_follows_toolbar_setting() {
    App::test((), |mut app| async move {
        initialize_app_for_terminal_view(&mut app);

        let terminal = add_window_with_terminal(&mut app, None);
        terminal.update(&mut app, |view, ctx| {
            simulate_user_started_long_running_command(view);
            start_claude_session(view, ctx);
            view.maybe_show_use_agent_footer_in_blocklist(ctx);
            assert!(is_use_agent_footer_in_blocklist(view));
        });

        for show_toolbar in [false, true] {
            AISettings::handle(&app).update(&mut app, |settings, ctx| {
                let _ = settings
                    .should_render_cli_agent_footer
                    .set_value(show_toolbar, ctx);
            });
            terminal.read(&app, |view, _| {
                assert_eq!(
                    is_use_agent_footer_in_blocklist(view),
                    show_toolbar,
                    "footer visibility should follow the toolbar setting",
                );
            });
        }
    })
}

/// Fork: a window whose session header holds the coding agent toolbar leaves the toolbar out of
/// the blocklist, and puts it back once the toolbar returns under the agent.
#[test]
fn cli_agent_footer_moves_to_the_session_header_and_back() {
    App::test((), |mut app| async move {
        initialize_app_for_terminal_view(&mut app);

        let (window_id, terminal) = add_window_with_id_and_terminal(&mut app, None);
        terminal.update(&mut app, |view, ctx| {
            simulate_user_started_long_running_command(view);
            start_claude_session(view, ctx);
            view.maybe_show_use_agent_footer_in_blocklist(ctx);
            assert!(is_use_agent_footer_in_blocklist(view));
        });

        for in_session_header in [true, false] {
            agent_toolbar_placement::set_in_session_header(window_id, in_session_header);
            terminal.update(&mut app, |view, ctx| {
                view.refresh_cli_agent_toolbar_placement(ctx);
            });
            terminal.read(&app, |view, ctx| {
                assert_eq!(
                    is_use_agent_footer_in_blocklist(view),
                    !in_session_header,
                    "the toolbar should be under the agent only while it isn't in the header",
                );
                let model = view.model.lock();
                assert!(view.should_render_use_agent_footer(&model, ctx));
                assert_eq!(
                    view.should_render_use_agent_footer_under_agent(&model, ctx),
                    !in_session_header,
                );
            });
        }
    })
}

/// Fork: only the terminals of a window whose session header holds the toolbar leave it out.
#[test]
fn cli_agent_footer_stays_under_the_agent_in_other_windows() {
    App::test((), |mut app| async move {
        initialize_app_for_terminal_view(&mut app);

        let terminal = add_window_with_terminal(&mut app, None);
        let (other_window_id, _) = add_window_with_id_and_terminal(&mut app, None);
        terminal.update(&mut app, |view, ctx| {
            simulate_user_started_long_running_command(view);
            start_claude_session(view, ctx);
            view.maybe_show_use_agent_footer_in_blocklist(ctx);
        });

        agent_toolbar_placement::set_in_session_header(other_window_id, true);
        terminal.update(&mut app, |view, ctx| {
            view.refresh_cli_agent_toolbar_placement(ctx);
        });

        terminal.read(&app, |view, _| {
            assert!(is_use_agent_footer_in_blocklist(view));
        });
    })
}

/// Fork: the session header shows the toolbar's Rich Input, file explorer and attach buttons
/// that the toolbar's layout has, in the header's own order, and nothing for a terminal without a
/// coding agent or with the toolbar turned off.
#[test]
fn session_header_agent_controls_follow_the_toolbar() {
    App::test((), |mut app| async move {
        initialize_app_for_terminal_view(&mut app);
        let _rich_input = FeatureFlag::CLIAgentRichInput.override_enabled(true);

        let terminal = add_window_with_terminal(&mut app, None);
        terminal.read(&app, |view, ctx| {
            assert_eq!(view.session_header_agent_controls(ctx), None);
        });

        terminal.update(&mut app, |view, ctx| start_claude_session(view, ctx));
        SessionSettings::handle(&app).update(&mut app, |settings, ctx| {
            let _ = settings.cli_agent_footer_chip_selection.set_value(
                CLIAgentToolbarChipSelection::Custom {
                    left: vec![
                        AgentToolbarItemKind::FileAttach,
                        AgentToolbarItemKind::ContextChip(ContextChipKind::GitDiffStats),
                        AgentToolbarItemKind::FileExplorer,
                        AgentToolbarItemKind::RichInput,
                    ],
                    right: vec![AgentToolbarItemKind::Settings],
                },
                ctx,
            );
        });
        terminal.read(&app, |view, ctx| {
            let controls = view
                .session_header_agent_controls(ctx)
                .expect("a Claude session should have toolbar controls");
            let mut expected = vec![SessionHeaderAgentControl::ToggleRichInput];
            if AgentToolbarItemKind::FileExplorer.is_available(ctx) {
                expected.push(SessionHeaderAgentControl::ToggleFileExplorer);
            }
            expected.push(SessionHeaderAgentControl::AttachFile);
            assert_eq!(controls.buttons, expected);
            assert_eq!(controls.git_branch, None);
            assert!(!controls.is_rich_input_open);
        });

        SessionSettings::handle(&app).update(&mut app, |settings, ctx| {
            let _ = settings.cli_agent_footer_chip_selection.set_value(
                CLIAgentToolbarChipSelection::Custom {
                    left: vec![AgentToolbarItemKind::RichInput],
                    right: vec![],
                },
                ctx,
            );
        });
        terminal.read(&app, |view, ctx| {
            let controls = view
                .session_header_agent_controls(ctx)
                .expect("a Claude session should have toolbar controls");
            assert_eq!(
                controls.buttons,
                vec![SessionHeaderAgentControl::ToggleRichInput],
                "buttons the layout leaves out should stay out of the header",
            );
        });

        AISettings::handle(&app).update(&mut app, |settings, ctx| {
            let _ = settings
                .should_render_cli_agent_footer
                .set_value(false, ctx);
        });
        terminal.read(&app, |view, ctx| {
            assert_eq!(view.session_header_agent_controls(ctx), None);
        });
    })
}

/// Fork: the session header's Rich Input button opens and closes Rich Input like the toolbar's.
#[test]
fn session_header_rich_input_button_toggles_rich_input() {
    App::test((), |mut app| async move {
        initialize_app_for_terminal_view(&mut app);
        let _rich_input = FeatureFlag::CLIAgentRichInput.override_enabled(true);

        let terminal = add_window_with_terminal(&mut app, None);
        terminal.update(&mut app, |view, ctx| start_claude_session(view, ctx));

        for expect_open in [true, false] {
            terminal.update(&mut app, |view, ctx| {
                view.run_session_header_agent_control(
                    SessionHeaderAgentControl::ToggleRichInput,
                    ctx,
                );
            });
            terminal.read(&app, |view, ctx| {
                assert_eq!(view.has_active_cli_agent_input_session(ctx), expect_open);
                assert_eq!(
                    view.session_header_agent_controls(ctx)
                        .map(|controls| controls.is_rich_input_open),
                    Some(expect_open),
                );
            });
        }
    })
}
