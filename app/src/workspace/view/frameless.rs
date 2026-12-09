//! No top bar (fork feature, macOS). While the vertical tabs panel is open as
//! the first panel on the left, the window has no bar across its top: the
//! panel's top row holds the traffic lights, the bar's buttons and a file
//! explorer button, and the tab content gets a slim header with the session's
//! name, its folder and the code review button.
//!
//! Both rows sit in the native titlebar band, which keeps the bar's height
//! (see `Workspace::update_titlebar_height`), so their empty space still drags
//! the window and a double-click on it still zooms. Whenever the panel is
//! hidden or elsewhere, the regular bar is back, so its buttons are always
//! reachable and the traffic lights never cover another panel. In full screen
//! the rows stay (there is no bar to hide on its own), without the traffic
//! lights.
//!
//! While the header is there, it also holds the controls of the focused terminal's coding agent
//! toolbar, and the terminals leave the toolbar out under the agent (see
//! `workspace::agent_toolbar_placement`).

use warp_core::context_flag::ContextFlag;
use warp_core::features::FeatureFlag;
use warp_core::ui::theme::color::internal_colors;
use warpui::elements::{
    Align, Border, Clipped, ConstrainedBox, Container, CornerRadius, CrossAxisAlignment,
    DispatchEventResult, Element, EventHandler, Expanded, Flex, Hoverable, MainAxisSize,
    ParentElement, Radius, Rect, SavePosition, Shrinkable, Text,
};
use warpui::fonts::{Properties, Weight};
use warpui::platform::Cursor;
use warpui::text_layout::ClipConfig;
use warpui::{AppContext, SingletonEntity, ViewContext, ViewHandle};

use super::{
    AI_ASSISTANT_BUTTON_ID, TAB_BAR_BORDER_HEIGHT, TAB_BAR_HEIGHT, TAB_BAR_ICON_PADDING,
    TAB_BAR_PADDING_LEFT, TAB_BAR_PADDING_RIGHT, TAB_BAR_POSITION_ID,
    TOGGLE_COMMAND_PALETTE_KEYBINDING_NAME, TOGGLE_PROJECT_EXPLORER_BINDING_NAME, Workspace,
    vertical_tabs,
};
use crate::appearance::Appearance;
use crate::network::NetworkStatus;
use crate::palette::PaletteMode;
use crate::pane_group::PaneGroup;
use crate::server::telemetry::PaletteSource;
use crate::settings::CodeSettings;
use crate::terminal::TerminalView;
use crate::terminal::view::init::{ATTACH_FILE_KEYBINDING, OPEN_CLI_AGENT_RICH_INPUT_KEYBINDING};
use crate::terminal::view::use_agent_footer::{
    SessionHeaderAgentControl, SessionHeaderAgentControls,
};
use crate::ui_components::icons;
use crate::util::bindings::keybinding_name_to_display_string;
use crate::util::traffic_lights::{TrafficLightSide, traffic_light_data};
use crate::workspace::action::WorkspaceAction;
use crate::workspace::agent_toolbar_placement;
use crate::workspace::header_toolbar_item::HeaderToolbarItemKind;
use crate::workspace::tab_settings::{TabSettings, WorkspaceDecorationVisibility};

const SESSION_HEADER_TITLE_FONT_SIZE: f32 = 13.;
const SESSION_HEADER_FOLDER_FONT_SIZE: f32 = 12.;
/// Inset of the session header's title from the tab content's left edge.
const SESSION_HEADER_PADDING_LEFT: f32 = 16.;
const SESSION_HEADER_SPACING: f32 = 10.;
/// Height of the line between the coding agent toolbar's controls and the bar's controls.
const SESSION_HEADER_DIVIDER_HEIGHT: f32 = 16.;

/// What decides whether a window has no top bar.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct TopBarInputs {
    /// `appearance.vertical_tabs.hide_top_bar`.
    pub(super) is_setting_on: bool,
    /// The traffic lights are the native ones in the window's top-left corner
    /// (macOS without the native window frame).
    pub(super) has_native_traffic_lights_on_the_left: bool,
    /// The vertical tabs panel is open as the first panel on the left.
    pub(super) is_tabs_panel_open_on_the_left: bool,
    /// The bar only shows on hover, which also hides the traffic lights.
    pub(super) shows_decorations_on_hover: bool,
    /// Something needs the regular bar: a tab dragged out into its own
    /// window, or onboarding and the tab configs chip, which point at it.
    pub(super) needs_regular_bar: bool,
}

/// Whether a window has no top bar; see the module docs.
pub(super) fn hides_top_bar(inputs: TopBarInputs) -> bool {
    inputs.is_setting_on
        && inputs.has_native_traffic_lights_on_the_left
        && inputs.is_tabs_panel_open_on_the_left
        && !inputs.shows_decorations_on_hover
        && !inputs.needs_regular_bar
}

/// The terminal the session header describes: the focused pane's, or for a temporary replacement
/// (e.g. an expanded code diff) the pane it replaces.
fn session_header_terminal_view(
    pane_group: &PaneGroup,
    app: &AppContext,
) -> Option<ViewHandle<TerminalView>> {
    let pane_id = pane_group.focused_pane_id(app);
    let display_pane_id = pane_group
        .original_pane_for_replacement(pane_id)
        .unwrap_or(pane_id);
    pane_group.terminal_view_from_pane_id(display_pane_id, app)
}

impl Workspace {
    /// Whether this window has no top bar; see the module docs.
    pub(super) fn hides_top_bar(&self, app: &AppContext) -> bool {
        let tab_settings = TabSettings::as_ref(app);
        let config = &tab_settings.header_toolbar_chip_selection;
        hides_top_bar(TopBarInputs {
            is_setting_on: *tab_settings.vertical_tabs_hide_top_bar,
            has_native_traffic_lights_on_the_left: cfg!(target_os = "macos")
                && traffic_light_data(app, self.window_id)
                    .is_some_and(|data| data.side == TrafficLightSide::Left),
            is_tabs_panel_open_on_the_left: self.vertical_tabs_panel_open
                && HeaderToolbarItemKind::TabsPanel.is_supported(app)
                && config.left_items().first() == Some(&HeaderToolbarItemKind::TabsPanel),
            shows_decorations_on_hover: tab_settings.workspace_decoration_visibility
                == WorkspaceDecorationVisibility::OnHover,
            needs_regular_bar: self.is_tab_drag_preview
                || self.hoa_onboarding_flow.is_some()
                || self.should_show_session_config_tab_config_chip(),
        })
    }

    /// Records whether this window's coding agent toolbar sits in the session header, which it
    /// does exactly while the window has no top bar, and moves the toolbar of each of the
    /// window's terminals when that changes.
    pub(super) fn sync_agent_toolbar_placement(&self, ctx: &mut ViewContext<Self>) {
        if !agent_toolbar_placement::set_in_session_header(self.window_id, self.hides_top_bar(ctx))
        {
            return;
        }
        let terminal_views: Vec<_> = self
            .tabs
            .iter()
            .flat_map(|tab| tab.pane_group.as_ref(ctx).terminal_views(ctx))
            .collect();
        for terminal_view in terminal_views {
            terminal_view.update(ctx, |terminal_view, ctx| {
                terminal_view.refresh_cli_agent_toolbar_placement(ctx);
            });
        }
        ctx.notify();
    }

    /// Runs a coding agent toolbar control from the session header, for the terminal the header
    /// describes.
    pub(super) fn run_session_header_agent_control(
        &mut self,
        control: SessionHeaderAgentControl,
        ctx: &mut ViewContext<Self>,
    ) {
        let terminal_view =
            session_header_terminal_view(self.active_tab_pane_group().as_ref(ctx), ctx);
        if let Some(terminal_view) = terminal_view {
            terminal_view.update(ctx, |terminal_view, ctx| {
                terminal_view.run_session_header_agent_control(control, ctx);
            });
        }
        // What the header shows may have changed with it (e.g. a dismissed plugin chip).
        ctx.notify();
    }

    /// The vertical tabs panel's top row without the top bar: room for the
    /// traffic lights, the bar's buttons except code review (which the session
    /// header shows) with the file explorer button right after the tabs panel
    /// button, search and settings, with `new_tab_button` at the end. Its empty
    /// space is left to the window, to drag it or zoom it.
    pub(super) fn render_tabs_panel_top_row(
        &self,
        new_tab_button: Box<dyn Element>,
        app: &AppContext,
    ) -> Box<dyn Element> {
        let appearance = Appearance::as_ref(app);
        let config = TabSettings::as_ref(app)
            .header_toolbar_chip_selection
            .clone();

        let mut buttons = Flex::row()
            .with_main_axis_size(MainAxisSize::Min)
            .with_cross_axis_alignment(CrossAxisAlignment::Center);
        for item in config.left_items().into_iter().chain(config.right_items()) {
            if item == HeaderToolbarItemKind::CodeReview {
                continue;
            }
            if let Some(button) = self.render_header_toolbar_button(&item, appearance, app) {
                buttons.add_child(button);
            }
            if item == HeaderToolbarItemKind::TabsPanel
                && let Some(button) = self.render_tabs_panel_file_explorer_button(appearance, app)
            {
                buttons.add_child(button);
            }
        }
        buttons.add_child(
            Container::new(self.render_top_bar_search_button(appearance))
                .with_margin_left(TAB_BAR_ICON_PADDING)
                .finish(),
        );
        if FeatureFlag::AvatarInTabBar.is_enabled() {
            buttons.add_child(
                Container::new(self.render_avatar_button(appearance, app))
                    .with_margin_left(TAB_BAR_PADDING_LEFT)
                    .finish(),
            );
        } else {
            if !self.current_workspace_state.is_resource_center_open
                && ContextFlag::WarpEssentials.is_enabled()
            {
                buttons.add_child(
                    Container::new(self.render_resource_center_button(appearance, app))
                        .with_margin_left(TAB_BAR_PADDING_LEFT)
                        .finish(),
                );
            }
            buttons.add_child(
                Container::new(self.render_settings_button(appearance))
                    .with_margin_left(TAB_BAR_PADDING_LEFT)
                    .finish(),
            );
        }

        // On a narrow panel the buttons are cut off rather than the new tab
        // button.
        let row = Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_child(
                Expanded::new(
                    1.,
                    Clipped::new(Align::new(buttons.finish()).left().finish()).finish(),
                )
                .finish(),
            )
            .with_child(new_tab_button)
            .finish();
        self.with_top_bar_behavior(
            ConstrainedBox::new(
                Container::new(row)
                    // The bar's padding, so the buttons keep their place.
                    .with_padding_left(self.compute_tab_bar_left_padding(app))
                    .with_padding_right(TAB_BAR_PADDING_RIGHT)
                    .finish(),
            )
            .with_height(TAB_BAR_HEIGHT)
            .finish(),
        )
    }

    /// The button that opens and closes the file explorer in the left panel, like the coding
    /// agent toolbar's, for whichever tab is active. `None` while the project explorer is turned
    /// off.
    fn render_tabs_panel_file_explorer_button(
        &self,
        appearance: &Appearance,
        app: &AppContext,
    ) -> Option<Box<dyn Element>> {
        if !(cfg!(feature = "local_fs") && *CodeSettings::as_ref(app).show_project_explorer) {
            return None;
        }
        let is_open = self.active_tab_pane_group().as_ref(app).left_panel_open
            && self.left_panel_view.as_ref(app).is_file_tree_active();
        Some(
            Container::new(
                Align::new(
                    self.render_tab_bar_icon_button(
                        appearance,
                        icons::Icon::FileCopy,
                        &self.mouse_states.tabs_panel_file_explorer,
                        WorkspaceAction::ToggleProjectExplorer,
                        "File explorer".to_string(),
                        keybinding_name_to_display_string(
                            TOGGLE_PROJECT_EXPLORER_BINDING_NAME,
                            app,
                        ),
                        is_open,
                        false,
                    )
                    .finish(),
                )
                .finish(),
            )
            .with_margin_left(TAB_BAR_ICON_PADDING)
            .finish(),
        )
    }

    /// Puts the session header above `content`, the active tab's content.
    pub(super) fn with_session_header(
        &self,
        content: Box<dyn Element>,
        appearance: &Appearance,
        app: &AppContext,
    ) -> Box<dyn Element> {
        Flex::column()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_child(self.render_session_header(appearance, app))
            .with_child(Shrinkable::new(1., content).finish())
            .finish()
    }

    /// The session's title and folder, then the bar's controls that belong
    /// to the tab content: the update and offline indicators, code review and
    /// the team switcher. A coding agent's toolbar adds its git branch and its controls.
    fn render_session_header(&self, appearance: &Appearance, app: &AppContext) -> Box<dyn Element> {
        let theme = appearance.theme();
        let pane_group = self.active_tab_pane_group().as_ref(app);
        let agent_controls = if agent_toolbar_placement::is_in_session_header(self.window_id) {
            session_header_terminal_view(pane_group, app).and_then(|terminal_view| {
                terminal_view.as_ref(app).session_header_agent_controls(app)
            })
        } else {
            None
        };

        let mut text_row = Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(SESSION_HEADER_SPACING);
        if let Some(vertical_tabs::SessionHeaderText {
            title,
            is_monospace,
            folder,
        }) = vertical_tabs::session_header_text(pane_group, app)
        {
            let title_font = if is_monospace {
                appearance.monospace_font_family()
            } else {
                appearance.ui_font_family()
            };
            text_row.add_child(
                Shrinkable::new(
                    2.,
                    Text::new_inline(title, title_font, SESSION_HEADER_TITLE_FONT_SIZE)
                        .with_clip(ClipConfig::end())
                        .with_color(theme.main_text_color(theme.background()).into_solid())
                        .with_style(Properties::default().weight(Weight::Semibold))
                        .finish(),
                )
                .finish(),
            );
            if let Some(folder) = folder {
                // A long path keeps its end, the folder's own name.
                text_row.add_child(
                    Shrinkable::new(
                        1.,
                        Text::new_inline(
                            folder,
                            appearance.ui_font_family(),
                            SESSION_HEADER_FOLDER_FONT_SIZE,
                        )
                        .with_clip(ClipConfig::start())
                        .with_color(theme.sub_text_color(theme.background()).into_solid())
                        .finish(),
                    )
                    .finish(),
                );
            }
        }
        if let Some(branch) = agent_controls
            .as_ref()
            .and_then(|controls| controls.git_branch.as_deref())
        {
            text_row.add_child(
                Shrinkable::new(
                    1.,
                    vertical_tabs::render_git_branch_text(
                        branch,
                        theme.sub_text_color(theme.background()),
                        SESSION_HEADER_FOLDER_FONT_SIZE,
                        appearance,
                    ),
                )
                .finish(),
            );
        }

        let mut controls = Flex::row()
            .with_main_axis_size(MainAxisSize::Min)
            .with_cross_axis_alignment(CrossAxisAlignment::Center);
        if let Some(update_pill) = self.render_tab_overflow_menu(app, appearance) {
            controls.add_child(
                Container::new(update_pill)
                    .with_margin_left(TAB_BAR_PADDING_LEFT)
                    .finish(),
            );
        }
        let is_online = NetworkStatus::as_ref(app).is_online();
        if !is_online {
            controls.add_child(
                Container::new(self.render_offline_button(appearance))
                    .with_margin_right(4.)
                    .finish(),
            );
        }
        let config = TabSettings::as_ref(app)
            .header_toolbar_chip_selection
            .clone();
        if config.contains_item(&HeaderToolbarItemKind::CodeReview)
            && let Some(button) = self.render_header_toolbar_button(
                &HeaderToolbarItemKind::CodeReview,
                appearance,
                app,
            )
        {
            controls.add_child(button);
        }
        let is_web_anonymous_user = self
            .auth_state
            .is_user_web_anonymous_user()
            .unwrap_or_default();
        if is_online
            && !FeatureFlag::AgentMode.is_enabled()
            && !is_web_anonymous_user
            && !self.current_workspace_state.is_ai_assistant_panel_open
        {
            controls.add_child(
                Container::new(
                    SavePosition::new(
                        self.render_legacy_warp_ai_entrypoint_button(appearance),
                        AI_ASSISTANT_BUTTON_ID,
                    )
                    .finish(),
                )
                .with_margin_left(TAB_BAR_PADDING_LEFT)
                .finish(),
            );
        }
        if let Some(pill) = self.render_team_switcher_pill(appearance, app) {
            controls.add_child(pill);
        }

        let mut row = Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(SESSION_HEADER_SPACING)
            .with_child(Expanded::new(1., text_row.finish()).finish());
        if let Some(agent_controls) = agent_controls.as_ref().and_then(|agent_controls| {
            self.render_session_header_agent_controls(agent_controls, appearance, app)
        }) {
            row.add_child(agent_controls);
            // A line sets them apart from the bar's controls.
            if !controls.is_empty() {
                row.add_child(
                    ConstrainedBox::new(Rect::new().with_background(theme.outline()).finish())
                        .with_width(1.)
                        .with_height(SESSION_HEADER_DIVIDER_HEIGHT)
                        .finish(),
                );
            }
        }
        let row = row.with_child(controls.finish()).finish();
        let header = Container::new(
            ConstrainedBox::new(
                Container::new(row)
                    .with_padding_left(SESSION_HEADER_PADDING_LEFT)
                    .with_padding_right(TAB_BAR_PADDING_RIGHT)
                    .finish(),
            )
            .with_height(TAB_BAR_HEIGHT)
            .finish(),
        )
        .with_border(Border::bottom(TAB_BAR_BORDER_HEIGHT).with_border_fill(theme.outline()))
        .finish();
        // Toasts that hang off the bar hang off the header instead.
        SavePosition::new(self.with_top_bar_behavior(header), TAB_BAR_POSITION_ID).finish()
    }

    /// A coding agent toolbar's controls in the session header: the plugin chip, then its
    /// buttons. `None` when there are none.
    fn render_session_header_agent_controls(
        &self,
        agent_controls: &SessionHeaderAgentControls,
        appearance: &Appearance,
        app: &AppContext,
    ) -> Option<Box<dyn Element>> {
        let mut row = Flex::row()
            .with_main_axis_size(MainAxisSize::Min)
            .with_cross_axis_alignment(CrossAxisAlignment::Center);
        if let Some(label) = agent_controls.plugin_chip_label {
            row.add_child(self.render_session_header_plugin_chip(label, appearance));
        }
        for control in &agent_controls.buttons {
            if let Some(button) = self.render_session_header_agent_button(
                *control,
                agent_controls.is_rich_input_open,
                appearance,
                app,
            ) {
                row.add_child(
                    Container::new(button)
                        .with_margin_left(TAB_BAR_ICON_PADDING)
                        .finish(),
                );
            }
        }
        (!row.is_empty()).then(|| row.finish())
    }

    /// One of a coding agent toolbar's buttons in the session header, like the toolbar's own:
    /// same icon, tooltip and shortcut. `None` for a control that isn't a button.
    fn render_session_header_agent_button(
        &self,
        control: SessionHeaderAgentControl,
        is_rich_input_open: bool,
        appearance: &Appearance,
        app: &AppContext,
    ) -> Option<Box<dyn Element>> {
        let (icon, mouse_state, tooltip, keybinding_name, is_active) = match control {
            SessionHeaderAgentControl::ToggleRichInput => (
                icons::Icon::TextInput,
                &self.mouse_states.session_header_rich_input,
                if is_rich_input_open {
                    "Close Rich Input"
                } else {
                    "Open Rich Input"
                },
                OPEN_CLI_AGENT_RICH_INPUT_KEYBINDING,
                is_rich_input_open,
            ),
            SessionHeaderAgentControl::AttachFile => (
                icons::Icon::Plus,
                &self.mouse_states.session_header_attach_file,
                "Attach file",
                ATTACH_FILE_KEYBINDING,
                false,
            ),
            SessionHeaderAgentControl::PluginChip
            | SessionHeaderAgentControl::DismissPluginChip => return None,
        };
        Some(
            Align::new(
                self.render_tab_bar_icon_button(
                    appearance,
                    icon,
                    mouse_state,
                    WorkspaceAction::SessionHeaderAgentControl(control),
                    tooltip.to_string(),
                    keybinding_name_to_display_string(keybinding_name, app),
                    is_active,
                    false,
                )
                .finish(),
            )
            .finish(),
        )
    }

    /// The coding agent toolbar's plugin chip in the session header: its label, which installs
    /// or updates the agent's Warp plugin (or shows how to), and a button that dismisses it.
    fn render_session_header_plugin_chip(
        &self,
        label: &'static str,
        appearance: &Appearance,
    ) -> Box<dyn Element> {
        let theme = appearance.theme();
        let text_color = theme.foreground();
        let background = internal_colors::fg_overlay_1(theme);
        let hovered_background = internal_colors::fg_overlay_2(theme);
        let chip = Hoverable::new(
            self.mouse_states.session_header_plugin_chip.clone(),
            |state| {
                Container::new(
                    Text::new_inline(
                        label,
                        appearance.ui_font_family(),
                        SESSION_HEADER_FOLDER_FONT_SIZE,
                    )
                    .with_color(text_color.into())
                    .finish(),
                )
                .with_background(if state.is_hovered() {
                    hovered_background
                } else {
                    background
                })
                .with_corner_radius(CornerRadius::with_all(Radius::Pixels(6.)))
                .with_padding_left(8.)
                .with_padding_right(8.)
                .with_padding_top(3.)
                .with_padding_bottom(3.)
                .finish()
            },
        )
        .with_cursor(Cursor::PointingHand)
        .on_click(|ctx, _, _| {
            ctx.dispatch_typed_action(WorkspaceAction::SessionHeaderAgentControl(
                SessionHeaderAgentControl::PluginChip,
            ));
        })
        .finish();
        let dismiss = self
            .render_tab_bar_icon_button(
                appearance,
                icons::Icon::X,
                &self.mouse_states.session_header_plugin_chip_dismiss,
                WorkspaceAction::SessionHeaderAgentControl(
                    SessionHeaderAgentControl::DismissPluginChip,
                ),
                "Dismiss".to_string(),
                None,
                false,
                false,
            )
            .finish();
        Flex::row()
            .with_main_axis_size(MainAxisSize::Min)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_child(chip)
            .with_child(dismiss)
            .finish()
    }

    /// The bar's search box as an icon: it opens the command palette.
    fn render_top_bar_search_button(&self, appearance: &Appearance) -> Box<dyn Element> {
        Align::new(
            self.render_tab_bar_icon_button(
                appearance,
                icons::Icon::Search,
                &self.mouse_states.title_bar_search_bar,
                WorkspaceAction::OpenPalette {
                    mode: PaletteMode::Command,
                    source: PaletteSource::TitleBarSearchBar,
                    query: None,
                },
                "Search sessions, agents, files".to_string(),
                self.cached_keybindings
                    .get(TOGGLE_COMMAND_PALETTE_KEYBINDING_NAME)
                    .cloned()
                    .flatten(),
                false,
                false,
            )
            .finish(),
        )
        .finish()
    }

    /// Like the bar, a right-click opens the menu that picks its buttons.
    /// Left clicks on empty space aren't handled, so they reach the window.
    fn with_top_bar_behavior(&self, row: Box<dyn Element>) -> Box<dyn Element> {
        EventHandler::new(row)
            .on_right_mouse_down(|ctx, _, position, _| {
                ctx.dispatch_typed_action(WorkspaceAction::ShowHeaderToolbarContextMenu {
                    position,
                });
                DispatchEventResult::StopPropagation
            })
            .finish()
    }
}

#[cfg(test)]
#[path = "frameless_tests.rs"]
mod tests;
