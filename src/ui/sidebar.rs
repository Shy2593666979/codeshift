use crate::ui::app::*;

impl CodeShiftApp {
    // ---------- Scheme A: macOS Sequoia Floating Inset Card Sidebar ----------

    fn render_sidebar_agent_item(
        &self,
        agent: AgentProvider,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let p = self.palette();
        let selected = self.page == NavPage::Agent(agent);
        let count = self.accounts_for(agent).len();
        let id = match agent {
            AgentProvider::Codex => "nav-codex",
            AgentProvider::ClaudeCode => "nav-claude-code",
            AgentProvider::OpenCode => "nav-opencode",AgentProvider::Agy=>"nav-agy",
        };
        let icon_fg = match agent {
            AgentProvider::Codex => p.icon_codex_fg,
            AgentProvider::ClaudeCode => p.icon_claude_fg,
            AgentProvider::OpenCode => p.icon_opencode_fg,AgentProvider::Agy=>rgb(0x4385ed).into(),
        };

        h_flex()
            .id(id)
            .w_full()
            .h(px(42.))
            .px_2p5()
            .items_center()
            .justify_between()
            .rounded(px(9.))
            .cursor_pointer()
            .when(selected, |el| {
                el.bg(p.system_blue_soft_bg)
            })
            .when(!selected, |el| el.hover(move |s| s.bg(p.nav_hover_bg)))
            .active(|s| s.opacity(0.84))
            .child(
                h_flex()
                    .items_center()
                    .gap_2p5()
                    .child(
                        div()
                            .size(px(type_scale::NAV_ICON))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(if selected { p.system_blue_soft_text } else { icon_fg })
                            .child(Icon::default().path(agent_logo_path(agent)).size(px(type_scale::NAV_ICON))),
                    )
                    .child(
                        div()
                            .text_size(px(type_scale::NAV))
                            .when(selected, |t| t.font_bold())
                            .when(!selected, |t| t.font_medium())
                            .text_color(if selected {
                                p.system_blue_soft_text
                            } else {
                                p.label_primary
                            })
                            .child(agent.display_name()),
                    ),
            )
            .when(count > 0, |el| {
                el.child(
                    div()
                        .when(selected, |b| {
                            b.px_1p5()
                                .py(px(1.))
                                .rounded(px(999.))
                                .bg(p.system_blue_soft_bg)
                                .text_size(px(type_scale::BADGE))
                                .font_semibold()
                                .text_color(p.system_blue_soft_text)
                        })
                        .when(!selected, |b| {
                            b.pr_0p5()
                                .text_size(px(type_scale::CAPTION))
                                .font_semibold()
                                .text_color(p.label_tertiary)
                        })
                        .child(count.to_string()),
                )
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.set_page(NavPage::Agent(agent), cx);
            }))
    }

    pub(crate) fn render_sidebar(&self, compact: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette();
        let is_dark = self.is_dark;
        let totp_selected = self.page == NavPage::Totp;
        let totp_count = self.totps.len();
        let synced_agents = AgentProvider::ALL
            .iter()
            .filter(|&&agent| self.matched_active_account(agent).is_some_and(|account| {
                agent != AgentProvider::Codex || self.codex_verified.as_ref() == Some(&account.content_hash)
            }))
            .count();
        let total_accounts: usize = AgentProvider::ALL
            .iter()
            .map(|&agent| self.accounts_for(agent).len())
            .sum();
        let status_text = if synced_agents > 0 {
            format!("已同步 {synced_agents} 项")
        } else if total_accounts > 0 {
            format!("共 {total_accounts} 个账号")
        } else {
            "本机就绪".to_string()
        };

        let nav_codex = self.render_sidebar_agent_item(AgentProvider::Codex, cx);
        let nav_claude = self.render_sidebar_agent_item(AgentProvider::ClaudeCode, cx);
        let nav_agy = self.render_sidebar_agent_item(AgentProvider::Agy, cx);
        let nav_opencode = self.render_sidebar_agent_item(AgentProvider::OpenCode, cx);

        // Flush edge-to-edge full-height sidebar integrated directly into the window
        v_flex()
            .w(px(SIDEBAR_WIDTH))
            .flex_shrink_0()
            .h_full()
            .bg(p.sidebar_bg)
            .border_r_1()
            .border_color(p.sidebar_divider)
            .px(px(12.))
            .pt(px(if compact { 12. } else { 22. }))
            .pb(px(if compact { 8. } else { 12. }))
            .justify_between()
            .child(
                v_flex().flex_1().min_h_0().overflow_y_scrollbar()
                    // Brand Header (draggable)
                    .child(
                        h_flex()
                            .w_full()
                            .px_2()
                            .pb(px(if compact { 8. } else { 24. }))
                            .items_center()
                            .gap_2()
                            .window_control_area(WindowControlArea::Drag)
                            .child(
                                Icon::default()
                                    .path(crate::LOGO_APP)
                                    .size(px(28.))
                                    .text_color(if p.is_dark {
                                        p.label_primary
                                    } else {
                                        rgb(0x111032).into()
                                    }),
                            )
                            .child(
                                div()
                                    .text_size(px(16.))
                                    .font_bold()
                                    .text_color(p.label_primary)
                                    .child("CodeShift"),
                            ),
                    )
                    // Group 1: Agents
                    .child(
                        v_flex()
                            .gap(px(if compact { 1. } else { 4. }))
                            .child(
                                div()
                                    .px_2p5()
                                    .pt_1()
                                    .pb_1()
                                    .text_size(px(type_scale::CAPTION))
                                    .font_semibold()
                                    .text_color(p.label_tertiary)
                                    .ui_text("账号管理"),
                            )
                            .child(nav_codex)
                            .child(nav_claude)
                            .child(nav_agy)
                            .child(nav_opencode),
                    )
                    // Group 2: 工具
                    .child(
                        v_flex()
                            .mt(px(if compact { 10. } else { 24. }))
                            .gap(px(if compact { 1. } else { 4. }))
                            .child(
                                div()
                                    .px_2p5()
                                    .pt_1()
                                    .pb_1()
                                    .text_size(px(type_scale::CAPTION))
                                    .font_semibold()
                                    .text_color(p.label_tertiary)
                                    .ui_text("工具"),
                            )
                            .child(
                                h_flex()
                                    .id("nav-totp")
                                    .w_full()
                                    .h(px(42.))
                                    .px_2p5()
                                    .items_center()
                                    .justify_between()
                                    .rounded(px(9.))
                                    .cursor_pointer()
                                    .when(totp_selected, |el| {
                                        el.bg(p.system_blue_soft_bg)
                                    })
                                    .when(!totp_selected, |el| {
                                        el.hover(move |s| s.bg(p.nav_hover_bg))
                                    })
                                    .active(|s| s.opacity(0.84))
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_2p5()
                                            .child(
                                                div()
                                                    .size(px(type_scale::NAV_ICON))
                                                    .flex_shrink_0()
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .text_color(if totp_selected {
                                                        p.system_blue_soft_text
                                                    } else {
                                                        p.system_blue_soft_text
                                                    })
                                                    .child(
                                                        Icon::default()
                                                            .path(LOGO_2FA)
                                                            .size(px(type_scale::NAV_ICON)),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(type_scale::NAV))
                                                    .when(totp_selected, |t| t.font_semibold())
                                                    .text_color(if totp_selected {
                                                        p.system_blue_soft_text
                                                    } else {
                                                        p.label_primary
                                                    })
                                                    .ui_text("2FA 验证码"),
                                            ),
                                    )
                                    .when(totp_count > 0, |el| {
                                        el.child(
                                            div()
                                                .when(totp_selected, |b| {
                                                    b.px_1p5()
                                                        .py(px(1.))
                                                        .rounded(px(999.))
                                                        .bg(p.system_blue_soft_bg)
                                                        .text_size(px(type_scale::BADGE))
                                                        .font_semibold()
                                                        .text_color(p.system_blue_soft_text)
                                                })
                                                .when(!totp_selected, |b| {
                                                    b.pr_0p5()
                                                        .text_size(px(type_scale::CAPTION))
                                                        .font_semibold()
                                                        .text_color(p.label_tertiary)
                                                })
                                                .child(totp_count.to_string()),
                                        )
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.set_page(NavPage::Totp, cx);
                                    })),
                            )
                            .child(self.schedule_nav(cx))
                            .child(self.trigger_nav(cx))
                            .child(self.cli_nav(cx))
                            .child(self.migration_nav(cx)),
                    ),
            )
            // Bottom Status + Compact Theme Icon Button
            .child(
                h_flex()
                    .w_full()
                    .pt_2p5()
                    .px_1p5()
                    .border_t_1()
                    .border_color(p.hairline)
                    .items_center()
                    .justify_between()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1p5()
                            .child(
                                div()
                                    .size(px(6.))
                                    .rounded(px(999.))
                                    .bg(if synced_agents > 0 {
                                        p.system_green
                                    } else {
                                        p.label_tertiary
                                    }),
                            )
                            .child(
                                div()
                                    .text_size(px(type_scale::BADGE))
                                    .font_medium()
                                    .text_color(p.label_secondary)
                                    .ui_text(status_text),
                            ),
                    )
                    .child(
                        div()
                            .id("theme-toggle-btn")
                            .size(px(28.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(7.))
                            .cursor_pointer()
                            .text_color(p.label_secondary)
                            .hover(move |s| s.bg(p.secondary_fill).text_color(p.label_primary))
                            .active(|s| s.opacity(0.75))
                            .child(
                                Icon::new(if is_dark {
                                    IconName::Sun
                                } else {
                                    IconName::Moon
                                })
                                .size(px(14.)),
                            )
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.set_theme_mode(!is_dark, window, cx);
                            })),
                    ),
            )
    }

    pub(crate) fn render_inline_search(&self, width: f32) -> impl IntoElement + use<> {
        let p = self.palette();
        h_flex()
            .w(px(width))
            .h(px(36.))
            .px_2p5()
            .items_center()
            .rounded(px(9.))
            .bg(p.group_bg)
            .border_1()
            .border_color(p.group_border)
            .child(
                Input::new(&self.search_input)
                    .w_full()
                    .small()
                    .appearance(false)
                    .bordered(false)
                    .prefix(
                        Icon::new(IconName::Search)
                            .size(px(15.))
                            .text_color(p.label_tertiary),
                    )
                    .cleanable(true),
            )
    }

    // ---------- Right Pane Seamless Window TitleBar (Drag + Win Controls Only) ----------

    pub(crate) fn render_right_titlebar(&self, window: &Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette();
        let is_maximized = window.is_maximized();
        let hover_bg = p.secondary_fill;
        let close_hover_bg = p.red_fill;

        h_flex()
            .w_full()
            .h(px(36.))
            .flex_shrink_0()
            .bg(p.canvas_bg)
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .window_control_area(WindowControlArea::Drag),
            )
            .child(
                h_flex()
                    .h_full()
                    .flex_shrink_0()
                    .items_center()
                    .child(
                        div()
                            .id("win-min")
                            .w(px(44.))
                            .h_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(p.label_secondary)
                            .hover(move |s| s.bg(hover_bg).text_color(p.label_primary))
                            .window_control_area(WindowControlArea::Min)
                            .child(Icon::new(IconName::WindowMinimize).size(px(12.))),
                    )
                    .child(
                        div()
                            .id("win-max")
                            .w(px(44.))
                            .h_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(p.label_secondary)
                            .hover(move |s| s.bg(hover_bg).text_color(p.label_primary))
                            .window_control_area(WindowControlArea::Max)
                            .child(
                                Icon::new(if is_maximized {
                                    IconName::WindowRestore
                                } else {
                                    IconName::WindowMaximize
                                })
                                .size(px(12.)),
                            ),
                    )
                    .child(
                        div()
                            .id("win-close")
                            .w(px(44.))
                            .h_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(p.label_secondary)
                            .hover(move |s| s.bg(close_hover_bg).text_color(rgb(0xFFFFFF)))
                            .window_control_area(WindowControlArea::Close)
                            .child(Icon::new(IconName::WindowClose).size(px(12.))),
                    ),
            )
    }

    // ---------- Unified Agent Page (Codex / Claude Code / OpenCode) ----------

}
