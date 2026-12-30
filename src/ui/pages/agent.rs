use crate::ui::app::*;

impl CodeShiftApp {
    pub(crate) fn render_filter_pill(
        &self,
        id: &'static str,
        label: &'static str,
        count: usize,
        target: AccountFilter,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let p = self.palette();
        let active = self.filter == target;

        h_flex()
            .id(id)
            .px_3p5()
            .h_full()
            .gap_1p5()
            .items_center()
            .justify_center()
            .rounded(px(7.))
            .cursor_pointer()
            .text_size(px(type_scale::BODY))
            .when(active, |el| {
                el.bg(p.segmented_thumb)
                    .font_semibold()
                    .text_color(p.system_blue_soft_text)
                    .shadow(p.thumb_shadow())
            })
            .when(!active, |el| {
                el.font_medium()
                    .text_color(p.label_secondary)
                    .hover(move |s| s.text_color(p.system_blue_soft_text))
            })
            .active(|s| s.opacity(0.8))
            .ui_text(label)
            .when(count > 0, |el| {
                el.child(
                    div()
                        .text_size(px(type_scale::BADGE))
                        .font_medium()
                        .text_color(if active {
                            p.label_secondary
                        } else {
                            p.label_tertiary
                        })
                        .child(count.to_string()),
                )
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.set_filter(target, cx);
            }))
    }

    pub(crate) fn render_agent_page(
        &self,
        agent: AgentProvider,
        pane_width: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = self.palette();

        // Reserve space for account details and actions before splitting the quota column.
        let wide = pane_width >= 1040.;
        let quota_width = if wide {
            (pane_width * 0.44).round()
        } else {
            (pane_width * 0.27).round().max(184.)
        };
        let meter_width = if wide { (quota_width - 24.) / 2. } else { quota_width };
        let search_width = (pane_width * 0.32).clamp(196., 380.);

        let filtered = self.filtered_accounts(agent);
        let has_filter_or_query =
            !self.search_query.trim().is_empty() || self.filter != AccountFilter::All;
        let (all_count, primary_count, secondary_count) = self.mode_counts(agent);
        let (primary_label, secondary_label) = agent.filter_labels();

        let seg_all =
            self.render_filter_pill("filter-all", "全部", all_count, AccountFilter::All, cx);
        let seg_primary = self.render_filter_pill(
            "filter-primary",
            primary_label,
            primary_count,
            AccountFilter::Primary,
            cx,
        );
        let seg_secondary = self.render_filter_pill(
            "filter-secondary",
            secondary_label,
            secondary_count,
            AccountFilter::Secondary,
            cx,
        );
        let show_quota = filtered.iter().any(|account| self.quota_for(account).is_some());

        let mut account_rows: Vec<AnyElement> = Vec::with_capacity(filtered.len());
        for (idx, account) in filtered.into_iter().enumerate() {
            let is_active = self.is_account_active(agent, &account);
            let account_id = account.id;
            let codex = agent == AgentProvider::Codex;
            let verified = is_active && (!codex || self.codex_verified.as_ref() == Some(&account.content_hash));
            let action = if codex && self.codex_busy == Some(account_id) { "切换中" }
                else if codex && self.codex_failed == Some(account_id) { "切换失败" }
                else if is_active { "待生效" } else { "切换" };
            let acc_edit = account.clone();
            let acc_delete = account.clone();


            let display_name = clean_display_name(&account.name, account.plan_type.as_deref());
            let mut meta_parts: Vec<String> = Vec::new();
            if let Some(email) = &account.email {
                if !display_name
                    .to_lowercase()
                    .contains(&email.to_lowercase())
                {
                    meta_parts.push(email.clone());
                }
            } else if let Ok(parsed) = provider::parse_auth_json(agent, &account.auth_json) {
                if let Some(key) = parsed.api_key_preview {
                    if !display_name.contains(&key) {
                        meta_parts.push(key);
                    }
                }
            }
            let trimmed_note = account.notes.trim();
            if !trimmed_note.is_empty() && !is_auto_import_note(trimmed_note) {
                meta_parts.push(trimmed_note.to_string());
            }
            let split_note = pane_width < 800. && meta_parts.len() > 1;
            let extra_note = if split_note { meta_parts.pop() } else { None };
            let meta_line = meta_parts.join(" · ");

            let tier_label = match agent {
                AgentProvider::ClaudeCode => {
                    if account.auth_mode.eq_ignore_ascii_case("oauth") {
                        account
                            .plan_type
                            .clone()
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or_else(|| "OAuth".to_string())
                    } else {
                        "API Key".to_string()
                    }
                }
                AgentProvider::Agy|AgentProvider::OpenCode => account.auth_mode.clone(),
                AgentProvider::Codex => account
                    .plan_type
                    .clone()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| account.auth_mode.clone()),
            };
            let (tier_bg, tier_fg) = tier_badge_colors(&tier_label, &account.auth_mode, &p);


            let quota = self.quota_for(&account).cloned();
            let now_ts = Utc::now().timestamp();

            let initial = account.email.as_deref().unwrap_or(&display_name)
                .chars().next().unwrap_or('?').to_uppercase().to_string();
            let is_key = account.auth_mode.eq_ignore_ascii_case("api key");
            let row = v_flex()
                .w_full()
                .when(idx > 0, |el| {
                    el.child(div().mx_4().h(px(1.)).bg(p.hairline))
                })
                .child(
                    h_flex()
                        .id(ElementId::Name(format!("agent-row-{account_id}").into()))
                        .w_full()
                        .px_4()
                        .py(px(if pane_width < 800. { 10. } else { 16. }))
                        .min_h(px(86.))
                        .items_center()
                        .justify_between()
                        .gap_4()
                        .when(pane_width >= 800., |row| {
                            row.child(div().size(px(38.)).flex_shrink_0().rounded_full()
                                .flex().items_center().justify_center()
                                .text_size(px(16.)).font_semibold()
                                .bg(tier_bg).text_color(tier_fg)
                                .child(if is_key {
                                    Icon::new(LucideIcon::KeyRound).size(px(18.)).into_any_element()
                                } else {
                                    div().child(initial).into_any_element()
                                }))
                        })
                        .when(verified, |el| el.bg(p.row_active_bg))
                        .hover(move |s| s.bg(p.row_hover_bg))
                        .child(
                            v_flex()
                                .min_w_0()
                                .flex_1()
                                .gap_1()
                                .child(
                                    h_flex()
                                        .min_w_0()
                                        .items_center()
                                        .gap_2()
                                        .child(
                                            div()
                                                .text_size(px(15.))
                                                .font_semibold()
                                                .text_color(p.label_primary)
                                                .truncate()
                                                .ui_text(display_name),
                                        )
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .px_2()
                                                .py(px(1.5))
                                                .rounded(px(6.))
                                                .bg(tier_bg)
                                                .text_size(px(type_scale::BADGE))
                                                .font_semibold()
                                                .text_color(tier_fg)
                                                .child(tier_label),
                                        ),
                                )
                                .when(!meta_line.is_empty(), |col| {
                                    col.child(
                                        div()
                                            .text_size(px(type_scale::BODY))
                                            .text_color(p.label_secondary)
                                            .truncate()
                                            .ui_text(meta_line),
                                    )
                                })
                                .when_some(extra_note, |col, note| {
                                    col.child(div().text_size(px(type_scale::CAPTION)).text_color(p.label_tertiary).truncate().ui_text(note))
                                }),
                        )
                        .when(show_quota, |row| {
                            let windows = quota.as_ref().map(|q| q.windows()).unwrap_or_default();
                            row.child(
                                div()
                                    .flex()
                                    .when(wide, |el| el.flex_row().gap_6().items_center())
                                    .when(!wide, |el| el.flex_col().gap_1())
                                    .w(px(quota_width))
                                    .flex_shrink_0()
                                    .when(windows.is_empty(), |col| {
                                        col.child(div().text_size(px(type_scale::CAPTION)).text_color(p.label_tertiary).ui_text("暂无额度数据"))
                                    })
                                    .children(windows.into_iter().map(|w| render_quota_window(w, now_ts, meter_width, &p))),
                            )
                        })
                        .child(
                            h_flex()
                                .flex_shrink_0()
                                .items_center()
                                .gap_1p5()
                                .child(
                                    div()
                                        .w(px(78.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(if verified {
                                            h_flex()
                                                .h(px(30.))
                                                .w(px(70.))
                                                .gap_1()
                                                .items_center()
                                                .justify_center()
                                                .rounded(px(6.))
                                                .bg(p.system_green_soft_bg)
                                                .text_size(px(type_scale::CAPTION))
                                                .font_semibold()
                                                .text_color(p.system_green_soft_text)
                                                .child(div().size(px(6.)).rounded_full().bg(p.system_green))
                                                .ui_text("使用中")
                                                .into_any_element()
                                        } else {
                                            div()
                                                .id(ElementId::Name(
                                                    format!("agent-switch-{account_id}").into(),
                                                ))
                                                .h(px(30.))
                                                .w(px(70.))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .rounded(px(8.))
                                                .cursor_pointer()
                                                .bg(p.system_blue_soft_bg)
                                                .text_size(px(type_scale::CAPTION))
                                                .font_semibold()
                                                .text_color(if action == "切换失败" { p.system_red } else { p.system_blue_soft_text })
                                                .hover(move |s| s.bg(p.system_blue_soft_hover))
                                                .active(|s| s.opacity(0.78))
                                                .child(action)
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        this.switch_to_account(
                                                            agent, account_id, window, cx,
                                                        );
                                                    },
                                                ))
                                                .into_any_element()
                                        }),
                                )
                                .child(div().mx_0p5().w(px(1.)).h(px(14.)).bg(p.hairline))
                                .child(
                                    div()
                                        .id(ElementId::Name(
                                            format!("agent-copy-{account_id}").into(),
                                        ))
                                        .size(px(28.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(7.))
                                        .cursor_pointer()
                                        .text_color(p.label_secondary)
                                        .hover(move |s| {
                                            s.bg(p.secondary_fill).text_color(p.label_primary)
                                        })
                                        .active(|s| s.opacity(0.75))
                                        .child(Icon::new(IconName::Copy).size(px(15.)))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.copy_account_json(agent, account_id, window, cx);
                                        })),
                                )
                                .child(
                                    div()
                                        .id(ElementId::Name(
                                            format!("agent-edit-{account_id}").into(),
                                        ))
                                        .size(px(28.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(7.))
                                        .cursor_pointer()
                                        .text_color(p.label_secondary)
                                        .hover(move |s| {
                                            s.bg(p.secondary_fill).text_color(p.label_primary)
                                        })
                                        .active(|s| s.opacity(0.75))
                                        .child(Icon::new(LucideIcon::Pencil).size(px(15.)))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.open_account_dialog(
                                                agent,
                                                Some(acc_edit.id),
                                                Some(AccountDraft {
                                                    name: acc_edit.name.clone(),
                                                    notes: acc_edit.notes.clone(),
                                                    auth_json: acc_edit.auth_json.clone(),
                                                }),
                                                window,
                                                cx,
                                            );
                                        })),
                                )
                                .child(
                                    div()
                                        .id(ElementId::Name(
                                            format!("agent-del-{account_id}").into(),
                                        ))
                                        .size(px(28.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(7.))
                                        .cursor_pointer()
                                        .text_color(p.label_secondary)
                                        .hover(move |s| {
                                            s.bg(p.system_red_soft_bg).text_color(p.system_red)
                                        })
                                        .active(|s| s.opacity(0.75))
                                        .child(Icon::new(LucideIcon::Trash).size(px(15.)))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.open_delete_account_confirm(
                                                agent,
                                                acc_delete.clone(),
                                                window,
                                                cx,
                                            );
                                        })),
                                ),
                        ),
                )
                .into_any_element();

            account_rows.push(row);
        }

        v_flex()
            .w_full()
            .px_7()
            .pt_4()
            .pb_6()
            .gap_5()
            // Page Header with Agent Brand Logo
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_3()
                            .child(render_agent_solid_badge(agent, 34., 19., &p))
                            .child(
                                div()
                                    .text_size(px(type_scale::PAGE_TITLE))
                                    .font_bold()
                                    .text_color(p.label_primary)
                                    .child(agent.display_name()),
                            ),
                    )
                    .child(
                        h_flex()
                            .id("agent-add-account")
                            .h(px(36.))
                            .px_4()
                            .gap_1p5()
                            .items_center()
                            .rounded(px(8.))
                            .cursor_pointer()
                            .bg(p.accent_fill)
                            .text_size(px(type_scale::BODY))
                            .font_semibold()
                            .text_color(rgb(0xFFFFFF))
                            .hover(move |s| s.bg(p.accent_fill_hover))
                            .active(|s| s.opacity(0.84))
                            .child(Icon::new(IconName::Plus).size(px(15.)))
                            .ui_text("添加账号")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_account_dialog(agent, None, None, window, cx);
                            })),
                    ),
            )
            // Apple Inset Grouped Section: 已保存账号
            .child(
                v_flex()
                    .gap_3p5()
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(self.render_inline_search(search_width))
                                    .child(
                                        h_flex()
                                            .h(px(36.))
                                            .p(px(3.))
                                            .gap(px(2.))
                                            .items_center()
                                            .rounded(px(8.))
                                            .bg(p.segmented_trough)
                                            .child(seg_all)
                                            .child(seg_primary)
                                            .child(seg_secondary),
                                    ),
                    )
                    .child(if account_rows.is_empty() {
                        v_flex()
                            .w_full()
                            .py_12()
                            .px_6()
                            .items_center()
                            .justify_center()
                            .gap_2p5()
                            .rounded(px(12.))
                            .bg(p.group_bg)
                            .border_1()
                            .border_color(p.group_border)
                            .shadow(p.group_shadow())
                            .child(render_agent_soft_badge(agent, 48., 24., &p))
                            .child(
                                div()
                                    .text_size(px(type_scale::BODY))
                                    .font_semibold()
                                    .text_color(p.label_primary)
                                    .ui_text(if has_filter_or_query {
                                        "无匹配账号".to_string()
                                    } else {
                                        format!("暂无 {} 账号", agent.display_name())
                                    }),
                            )
                            .when(!has_filter_or_query, |el| {
                                el.child(
                                    div()
                                        .text_size(px(type_scale::CAPTION))
                                        .text_color(p.label_secondary)
                                        .ui_text("点击右上角的「添加账号」开始"),
                                )
                            })
                            .into_any_element()
                    } else {
                        v_flex()
                            .w_full()
                            .overflow_hidden()
                            .rounded(px(14.))
                            .bg(p.group_bg)
                            .border_1()
                            .border_color(p.group_border)
                             .child(
                                h_flex()
                                    .h(px(40.))
                                    .px_4()
                                    .items_center()
                                    .gap_4()
                                    .bg(p.code_bg)
                                    .border_b_1()
                                    .border_color(p.hairline)
                                    .text_size(px(type_scale::CAPTION))
                                    .font_medium()
                                    .text_color(p.label_secondary)
                                    .child(div().flex_1().ui_text("账号信息"))
                                    .when(show_quota, |el| el.child(div().w(px(quota_width)).flex_shrink_0().ui_text("剩余额度 / 重置时间")))
                                    .child(div().w(px(191.)).pl_5().ui_text("操作")),
                            )
                            .children(account_rows)
                            .into_any_element()
                    }),
            )
            .when(agent == AgentProvider::Codex && self.codex_busy.is_none(), |el| {
                el.when_some(self.codex_notice.clone(), |el, msg| {
                    el.child(div().text_size(px(type_scale::CAPTION)).text_color(p.system_orange_text).ui_text(msg))
                })
            })
    }

    // ---------- Page 2: 工具 -> 2FA 验证码 (Apple Passwords Inspired) ----------

}

pub(crate) fn render_agent_logo(
    agent: AgentProvider,
    icon_size: f32,
    is_dark: bool,
) -> AnyElement {
    match agent {
        AgentProvider::Codex => Icon::default()
            .path(LOGO_CODEX)
            .size(px(icon_size))
            .into_any_element(),
        AgentProvider::Agy => img(LOGO_AGY)
            .size(px(icon_size))
            .flex_shrink_0()
            .into_any_element(),
        AgentProvider::OpenCode => img(if is_dark {
            LOGO_OPENCODE_DARK
        } else {
            LOGO_OPENCODE
        })
        .size(px(icon_size))
        .flex_shrink_0()
        .into_any_element(),
        AgentProvider::ClaudeCode => Icon::default()
            .path(LOGO_CLAUDE_CODE)
            .size(px(icon_size))
            .into_any_element(),
    }
}

pub(crate) fn render_agent_solid_badge(
    agent: AgentProvider,
    box_size: f32,
    icon_size: f32,
    p: &ApplePalette,
) -> Div {
    let radius = (box_size * 0.26).clamp(6., 11.);
    match agent {
        AgentProvider::Codex => div()
            .size(px(box_size))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(radius))
            .bg(p.group_bg)
            .border_1()
            .border_color(p.group_border)
            .text_color(p.icon_codex_fg)
            .child(render_agent_logo(agent, (icon_size + 1.).min(box_size - 10.), p.is_dark)),
        AgentProvider::Agy | AgentProvider::OpenCode => {
            let size = match agent {
                AgentProvider::OpenCode => icon_size.min(box_size - 12.),
                _ => (icon_size + 3.).min(box_size - 8.),
            };
            div()
                .size(px(box_size))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(radius))
                .bg(p.group_bg)
                .border_1()
                .border_color(p.group_border)
                .child(render_agent_logo(agent, size, p.is_dark))
        }
        AgentProvider::ClaudeCode => div()
            .size(px(box_size))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(radius))
            .bg(p.icon_claude_bg)
            .text_color(rgb(0xFFFFFF))
            .child(render_agent_logo(agent, icon_size, p.is_dark)),
    }
}

pub(crate) fn render_agent_soft_badge(
    agent: AgentProvider,
    box_size: f32,
    icon_size: f32,
    p: &ApplePalette,
) -> Div {
    let radius = (box_size * 0.26).clamp(6., 12.);
    match agent {
        AgentProvider::Codex => div()
            .size(px(box_size))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(radius))
            .bg(p.group_bg)
            .border_1()
            .border_color(p.group_border)
            .text_color(p.icon_codex_fg)
            .child(render_agent_logo(agent, icon_size, p.is_dark)),
        AgentProvider::Agy | AgentProvider::OpenCode => {
            let size = match agent {
                AgentProvider::OpenCode => icon_size.min(box_size - 12.),
                _ => (icon_size + 2.).min(box_size - 8.),
            };
            div()
                .size(px(box_size))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(radius))
                .bg(p.group_bg)
                .border_1()
                .border_color(p.group_border)
                .child(render_agent_logo(agent, size, p.is_dark))
        }
        AgentProvider::ClaudeCode => div()
            .size(px(box_size))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(radius))
            .bg(p.icon_claude_soft_bg)
            .text_color(p.icon_claude_fg)
            .child(render_agent_logo(agent, icon_size, p.is_dark)),
    }
}

pub(crate) fn render_quota_window(window: &QuotaWindow, now_ts: i64, meter_width: f32, p: &ApplePalette) -> impl IntoElement {
    let pct = window.remaining_pct.min(100);
    let (bar_color, pct_color) = match pct {
        50.. => (p.system_green, p.system_green_soft_text),
        20..=49 if p.is_dark => (rgb(0xFACC15).into(), rgb(0xFDE047).into()),
        20..=49 => (rgb(0xEABF00).into(), rgb(0x826600).into()),
        _ => (p.system_red, p.system_red),
    };
    let track_w = meter_width - 134.;
    let fill_w = if pct == 0 {
        0.0
    } else {
        (track_w * pct as f32 / 100.0).max(4.0)
    };
    let reset_hint = window.reset_hint(now_ts);

    h_flex()
        .w(px(meter_width))
        .items_center()
        .gap_1p5()
        .child(
            div()
                .text_size(px(type_scale::CAPTION))
                .font_medium()
                .text_color(p.label_tertiary)
                .w(px(23.))
                .ui_text(window.label.clone()),
        )
        .child(
            div()
                .w(px(track_w))
                .h(px(6.))
                .rounded(px(999.))
                .bg(p.progress_track)
                .overflow_hidden()
                .child(
                    div()
                        .h_full()
                        .w(px(fill_w))
                        .rounded(px(999.))
                        .bg(bar_color),
                ),
        )
        .child(
            div()
                .text_size(px(type_scale::CAPTION))
                .font_medium()
                .w(px(40.))
                .text_color(pct_color)
                .child(format!("{pct}%")),
        )
        .when_some(reset_hint, |el, hint| {
            el.child(
                div()
                    .text_size(px(type_scale::CAPTION))
                    .text_color(p.label_tertiary)
                    .ui_text(hint),
            )
        })
}


pub(crate) fn clean_display_name(name: &str, plan_type: Option<&str>) -> String {
    let trimmed = name.trim();
    if let Some(plan) = plan_type {
        let suffix = format!(" ({plan})");
        if let Some(start) = trimmed.len().checked_sub(suffix.len()) {
            if let Some(tail) = trimmed.get(start..) {
                if tail.eq_ignore_ascii_case(&suffix) {
                    return trimmed[..start].trim_end().to_string();
                }
            }
        }
    }
    trimmed.to_string()
}

fn is_auto_import_note(note: &str) -> bool {
    note.starts_with("从本机 ") && note.ends_with(" 导入")
}

pub(crate) fn tier_badge_colors(label: &str, auth_mode: &str, p: &ApplePalette) -> (Hsla, Hsla) {
    let lower = label.to_ascii_lowercase();
    if lower == "pro" || lower == "max" || lower.contains("opus") {
        (p.system_purple_soft_bg, p.system_purple_text)
    } else if lower == "plus" || lower == "oauth" || lower.contains("sonnet") {
        (p.system_blue_soft_bg, p.system_blue_soft_text)
    } else if lower == "team" || lower == "enterprise" {
        (p.system_teal_soft_bg, p.system_teal_text)
    } else if lower == "api key"
        || lower.contains("api")
        || auth_mode.eq_ignore_ascii_case("api key")
        || auth_mode == "API / 中转"
    {
        (p.system_orange_soft_bg, p.system_orange_text)
    } else if lower == "混合" || lower.contains("供应商") {
        (p.system_teal_soft_bg, p.system_teal_text)
    } else {
        (p.secondary_fill, p.label_secondary)
    }
}

// ---------- Add / Edit Agent Account Form ----------

