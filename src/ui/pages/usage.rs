use crate::ui::app::*;
use crate::usage::{self, DailyPoint, FilteredUsage, TimeRange, UsageReport};
use chrono::Datelike;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RightTab {
    Agents,
    Projects,
}

pub(crate) struct Page {
    pub(crate) report: Option<UsageReport>,
    pub(crate) loading: bool,
    spin_gen: u64,
    pub(crate) range: TimeRange,
    pub(crate) agent: Option<AgentProvider>,
    selected_day: Option<chrono::NaiveDate>,
    right_tab: RightTab,
}

impl Default for Page {
    fn default() -> Self {
        Self {
            report: None,
            loading: false,
            spin_gen: 0,
            range: TimeRange::Days7,
            agent: None,
            selected_day: None,
            right_tab: RightTab::Agents,
        }
    }
}

fn agent_bar_color(agent: AgentProvider, is_dark: bool) -> Hsla {
    match agent {
        AgentProvider::Codex => if is_dark { rgb(0x3B82F6) } else { rgb(0x2563EB) }.into(),
        AgentProvider::ClaudeCode => if is_dark { rgb(0xE08A6B) } else { rgb(0xD97757) }.into(),
        AgentProvider::OpenCode => if is_dark { rgb(0x34D399) } else { rgb(0x10B981) }.into(),
        AgentProvider::Agy => if is_dark { rgb(0xA78BFA) } else { rgb(0x7C3AED) }.into(),
    }
}

fn usage_agent_logo(agent: AgentProvider, size: f32, p: &ApplePalette) -> AnyElement {
    let color = match agent {
        AgentProvider::ClaudeCode => p.icon_claude_fg,
        AgentProvider::Codex => p.icon_codex_fg,
        AgentProvider::Agy | AgentProvider::OpenCode => p.label_primary,
    };
    let optical_size = match agent {
        AgentProvider::OpenCode => (size * 0.84).round(),
        AgentProvider::Agy => (size * 1.06).round(),
        AgentProvider::Codex | AgentProvider::ClaudeCode => size,
    };
    div()
        .size(px(size))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .text_color(color)
        .child(render_agent_logo(agent, optical_size, p.is_dark))
        .into_any_element()
}

impl CodeShiftApp {
    pub(crate) fn scan_usage(&mut self, force: bool, cx: &mut Context<Self>) {
        if self.usage.loading || (!force && self.usage.report.is_some()) {
            return;
        }
        self.usage.loading = true;
        self.usage.spin_gen = self.usage.spin_gen.wrapping_add(1);
        let cli_root = self.db.cli_root();
        let started = Instant::now();
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let report = cx
                .background_executor()
                .spawn(async move { usage::scan_all(&cli_root) })
                .await;
            if force {
                let min_spin = Duration::from_millis(750);
                let elapsed = started.elapsed();
                if elapsed < min_spin {
                    cx.background_executor().timer(min_spin - elapsed).await;
                }
            }
            let _ = weak.update(cx, |this, cx| {
                this.usage.report = Some(report);
                this.usage.loading = false;
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn render_usage(&self, pane_width: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette();
        let page = &self.usage;
        let mono = cx.theme().mono_font_family.clone();

        // Header: Title + TimeRange Segmented Control + Refresh Button
        let mut range_seg = h_flex()
            .h(px(36.))
            .p(px(3.))
            .gap(px(2.))
            .items_center()
            .rounded(px(9.))
            .bg(p.segmented_trough);
        for range in TimeRange::ALL {
            let active = page.range == range;
            range_seg = range_seg.child(
                h_flex()
                    .id(("usage-range", range as usize))
                    .h_full()
                    .px_3()
                    .items_center()
                    .rounded(px(7.))
                    .text_size(px(type_scale::CAPTION))
                    .cursor_pointer()
                    .when(active, |el| {
                        el.bg(p.segmented_thumb)
                            .shadow(p.thumb_shadow())
                            .font_semibold()
                            .text_color(p.system_blue_soft_text)
                    })
                    .when(!active, |el| {
                        el.text_color(p.label_secondary)
                            .hover(move |s| s.text_color(p.label_primary))
                    })
                    .ui_text(range.label())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.usage.range != range {
                            this.usage.range = range;
                            this.usage.selected_day = None;
                            cx.notify();
                        }
                    })),
            );
        }

        let refresh_icon: AnyElement = if page.loading {
            Icon::default()
                .path("icons/refresh.svg")
                .size(px(15.))
                .with_animation(
                    ("usage-refresh-spin", page.spin_gen),
                    Animation::new(Duration::from_millis(1050)).repeat(),
                    |this, delta| {
                        this.transform(Transformation::rotate(percentage(delta.clamp(0., 1.))))
                    },
                )
                .into_any_element()
        } else {
            Icon::default()
                .path("icons/refresh.svg")
                .size(px(15.))
                .into_any_element()
        };

        let refresh_btn = h_flex()
            .id("usage-refresh")
            .h(px(36.))
            .px_3()
            .gap_1p5()
            .items_center()
            .rounded(px(9.))
            .bg(p.secondary_fill)
            .text_size(px(type_scale::CAPTION))
            .font_medium()
            .text_color(p.label_primary)
            .when(!page.loading, |el| {
                el.cursor_pointer()
                    .hover(move |s| s.bg(p.secondary_fill_hover))
            })
            .child(refresh_icon)
            .ui_text("刷新")
            .on_click(cx.listener(|this, _, _, cx| {
                this.scan_usage(true, cx);
            }));

        // Agent Filter Bar (order: 全部 · Codex · Claude Code · Antigravity · OpenCode)
        let mut agent_tabs = h_flex()
            .h(px(38.))
            .p(px(3.))
            .gap(px(2.))
            .items_center()
            .rounded(px(10.))
            .bg(p.segmented_trough);

        let all_active = page.agent.is_none();
        agent_tabs = agent_tabs.child(
            h_flex()
                .id("usage-agent-all")
                .h_full()
                .px_3p5()
                .items_center()
                .rounded(px(7.))
                .text_size(px(type_scale::BODY))
                .cursor_pointer()
                .when(all_active, |el| {
                    el.bg(p.segmented_thumb)
                        .shadow(p.thumb_shadow())
                        .font_semibold()
                        .text_color(p.system_blue_soft_text)
                })
                .when(!all_active, |el| {
                    el.text_color(p.label_secondary)
                        .hover(move |s| s.text_color(p.label_primary))
                })
                .ui_text("全部")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.usage.agent = None;
                    this.usage.selected_day = None;
                    this.usage.right_tab = RightTab::Agents;
                    cx.notify();
                })),
        );

        for (idx, agent) in usage::AGENT_ORDER.into_iter().enumerate() {
            let active = page.agent == Some(agent);
            agent_tabs = agent_tabs.child(
                h_flex()
                    .id(("usage-agent", idx))
                    .h_full()
                    .items_center()
                    .gap_2()
                    .px_3p5()
                    .rounded(px(7.))
                    .text_size(px(type_scale::BODY))
                    .cursor_pointer()
                    .when(active, |el| {
                        el.bg(p.segmented_thumb)
                            .shadow(p.thumb_shadow())
                            .font_semibold()
                            .text_color(p.system_blue_soft_text)
                    })
                    .when(!active, |el| {
                        el.text_color(p.label_secondary)
                            .hover(move |s| s.text_color(p.label_primary))
                    })
                    .child(usage_agent_logo(agent, 16., &p))
                    .child(agent.display_name())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.usage.agent = Some(agent);
                        this.usage.selected_day = None;
                        this.usage.right_tab = RightTab::Projects;
                        cx.notify();
                    })),
            );
        }

        let mut root = v_flex()
            .w_full()
            .px_7()
            .pt_4()
            .pb_8()
            .gap_4()
            .text_size(px(type_scale::BODY))
            .text_color(p.label_primary)
            .child(
                h_flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .text_size(px(type_scale::PAGE_TITLE))
                            .font_bold()
                            .ui_text("用量统计"),
                    )
                    .child(div().flex_1())
                    .child(range_seg)
                    .child(refresh_btn),
            )
            .child(h_flex().items_center().child(agent_tabs));

        let Some(report) = &page.report else {
            return root.child(
                v_flex()
                    .w_full()
                    .py_12()
                    .items_center()
                    .justify_center()
                    .rounded(px(13.))
                    .bg(p.group_bg)
                    .border_1()
                    .border_color(p.group_border)
                    .text_color(p.label_secondary)
                    .ui_text("正在扫描本地使用记录…"),
            );
        };

        let filtered = report.filter(page.range, page.agent);
        let wide_kpi = pane_width >= 700.;

        // 1. Top 4 KPI Cards (unified across all 4 agents including Antigravity!)
        let cache_pct = filtered
            .total
            .cache_hit_rate()
            .map(|r| format!("{:.1}%", r * 100.0))
            .unwrap_or_else(|| "--".to_string());
        let kpi_cards = vec![
            kpi_card(
                "总 Token",
                usage::format_tokens(filtered.total.total()),
                &p,
                None,
            ),
            kpi_card(
                "估算费用",
                usage::format_usd(filtered.total.cost_usd),
                &p,
                Some(p.system_blue_soft_text),
            ),
            kpi_card(
                "缓存命中",
                cache_pct,
                &p,
                Some(p.system_green_soft_text),
            ),
            kpi_card(
                "活跃会话",
                filtered.total_sessions.to_string(),
                &p,
                None,
            ),
        ];

        let mut iter = kpi_cards.into_iter();
        let c1 = iter.next().unwrap();
        let c2 = iter.next().unwrap();
        let c3 = iter.next().unwrap();
        let c4 = iter.next().unwrap();
        if wide_kpi {
            root = root.child(h_flex().w_full().gap_3().child(c1).child(c2).child(c3).child(c4));
        } else {
            root = root.child(
                v_flex()
                    .w_full()
                    .gap_3()
                    .child(h_flex().w_full().gap_3().child(c1).child(c2))
                    .child(h_flex().w_full().gap_3().child(c3).child(c4)),
            );
        }

        // 2. Daily Trend Chart Card
        root = root.child(self.render_daily_chart(&filtered, &mono, &p, cx));

        // 3. Bottom Breakdown Cards (Models + Agents/Projects)
        let left_card = render_models_card(&filtered, &mono, &p);
        let right_card = self.render_right_breakdown_card(&filtered, &mono, &p, cx);
        if pane_width >= 760. {
            root = root.child(
                h_flex()
                    .w_full()
                    .gap_4()
                    .items_start()
                    .child(div().flex_1().min_w_0().child(left_card))
                    .child(div().flex_1().min_w_0().child(right_card)),
            );
        } else {
            root = root.child(
                v_flex()
                    .w_full()
                    .gap_4()
                    .child(left_card)
                    .child(right_card),
            );
        }

        root
    }

    fn render_daily_chart(
        &self,
        filtered: &FilteredUsage,
        mono: &SharedString,
        p: &ApplePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = *p;
        let selected_day = self.usage.selected_day;
        let active_point: Option<&DailyPoint> = selected_day
            .and_then(|d| filtered.daily.iter().find(|pt| pt.date == d))
            .or_else(|| filtered.daily.iter().rev().find(|pt| pt.total.total() > 0));

        let max_val: u64 = filtered
            .daily
            .iter()
            .map(|pt| pt.total.total())
            .max()
            .unwrap_or(0);

        let bar_area_h: f32 = 152.;
        let count = filtered.daily.len();
        let bar_gap = if count <= 10 { 10. } else if count <= 18 { 6. } else { 4. };
        let bar_radius = if count <= 10 { 6. } else { 4. };
        let label_stride = if count <= 8 {
            1
        } else if count <= 16 {
            2
        } else {
            5
        };

        let mut legend = h_flex().gap_3().items_center();
        if let Some(agent) = self.usage.agent {
            legend = legend.child(legend_dot(
                agent_bar_color(agent, p.is_dark),
                agent.display_name(),
                &p,
            ));
        } else {
            legend = legend
                .child(legend_dot(
                    agent_bar_color(AgentProvider::Codex, p.is_dark),
                    "Codex",
                    &p,
                ))
                .child(legend_dot(
                    agent_bar_color(AgentProvider::ClaudeCode, p.is_dark),
                    "Claude Code",
                    &p,
                ))
                .child(legend_dot(
                    agent_bar_color(AgentProvider::Agy, p.is_dark),
                    "Antigravity",
                    &p,
                ))
                .child(legend_dot(
                    agent_bar_color(AgentProvider::OpenCode, p.is_dark),
                    "OpenCode",
                    &p,
                ));
        }

        let mut card = v_flex()
            .w_full()
            .p_5()
            .gap_4()
            .rounded(px(13.))
            .bg(p.group_bg)
            .border_1()
            .border_color(p.group_border)
            .child(
                h_flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .font_semibold()
                            .text_size(px(15.))
                            .ui_text("每日趋势"),
                    )
                    .child(div().flex_1())
                    .child(legend),
            );

        if max_val == 0 {
            return card.child(
                div()
                    .h(px(140.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(p.label_tertiary)
                    .ui_text("所选时间范围内暂无使用记录"),
            );
        }

        let mut bars_row = h_flex()
            .relative()
            .w_full()
            .h(px(bar_area_h))
            .items_end()
            .gap(px(bar_gap));

        // Faint horizontal guide lines
        let guides = div()
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .justify_between()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .child(div().w_full().h(px(1.)).bg(p.hairline)),
            )
            .child(div().w_full().h(px(1.)).bg(p.hairline))
            .child(div().w_full().h(px(1.)).bg(p.hairline));

        let codex_col = agent_bar_color(AgentProvider::Codex, p.is_dark);
        let claude_col = agent_bar_color(AgentProvider::ClaudeCode, p.is_dark);
        let opencode_col = agent_bar_color(AgentProvider::OpenCode, p.is_dark);
        let agy_col = agent_bar_color(AgentProvider::Agy, p.is_dark);

        for (idx, pt) in filtered.daily.iter().enumerate() {
            let date = pt.date;
            let is_selected = active_point.is_some_and(|a| a.date == date);
            let value = pt.total.total();
            let total_h = if value == 0 {
                0.0
            } else {
                ((value as f32 / max_val as f32) * (bar_area_h - 6.0)).max(4.0)
            };

            let bar_el = if total_h <= 0.0 {
                div().w_full().h(px(2.)).rounded(px(1.)).bg(p.progress_track)
            } else if let Some(agent) = self.usage.agent {
                div()
                    .w_full()
                    .h(px(total_h))
                    .rounded_t(px(bar_radius))
                    .bg(agent_bar_color(agent, p.is_dark))
            } else {
                let sum = (pt.codex + pt.claude + pt.opencode + pt.agy).max(1) as f32;
                let h_codex = if pt.codex > 0 {
                    (total_h * (pt.codex as f32 / sum)).max(2.0)
                } else {
                    0.0
                };
                let h_claude = if pt.claude > 0 {
                    (total_h * (pt.claude as f32 / sum)).max(2.0)
                } else {
                    0.0
                };
                let h_agy = if pt.agy > 0 {
                    (total_h * (pt.agy as f32 / sum)).max(2.0)
                } else {
                    0.0
                };
                let h_open = if pt.opencode > 0 {
                    (total_h * (pt.opencode as f32 / sum)).max(2.0)
                } else {
                    0.0
                };
                let mut stack = v_flex()
                    .w_full()
                    .h(px(total_h))
                    .rounded_t(px(bar_radius))
                    .overflow_hidden()
                    .justify_end();
                if h_open > 0.0 {
                    stack = stack.child(div().w_full().h(px(h_open)).bg(opencode_col));
                }
                if h_agy > 0.0 {
                    stack = stack.child(div().w_full().h(px(h_agy)).bg(agy_col));
                }
                if h_claude > 0.0 {
                    stack = stack.child(div().w_full().h(px(h_claude)).bg(claude_col));
                }
                if h_codex > 0.0 {
                    stack = stack.child(div().w_full().h(px(h_codex)).bg(codex_col));
                }
                stack
            };

            bars_row = bars_row.child(
                div()
                    .id(("usage-day", idx))
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_end()
                    .px(px(if count <= 10 { 4. } else { 1. }))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .when(is_selected, |el| el.bg(p.nav_selected_bg))
                    .when(!is_selected, |el| el.hover(move |s| s.bg(p.row_hover_bg)))
                    .child(div().w_full().max_w(px(36.)).child(bar_el))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.usage.selected_day = Some(date);
                        cx.notify();
                    })),
            );
        }

        // X-axis date labels
        let mut x_labels = h_flex().w_full().gap(px(bar_gap));
        for (idx, pt) in filtered.daily.iter().enumerate() {
            let show = idx == 0 || idx + 1 == count || idx % label_stride == 0;
            let text = if show {
                format!("{}/{}", pt.date.month(), pt.date.day())
            } else {
                String::new()
            };
            let is_selected = active_point.is_some_and(|a| a.date == pt.date);
            x_labels = x_labels.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .justify_center()
                    .font_family(mono.clone())
                    .text_size(px(11.))
                    .text_color(if is_selected {
                        p.label_primary
                    } else {
                        p.label_tertiary
                    })
                    .when(is_selected, |el| el.font_semibold())
                    .child(text),
            );
        }

        let max_label = usage::format_tokens(max_val);

        card = card.child(
            v_flex()
                .w_full()
                .gap_2()
                .child(
                    div()
                        .relative()
                        .w_full()
                        .h(px(bar_area_h))
                        .child(guides)
                        .child(
                            div()
                                .absolute()
                                .top(px(4.))
                                .left_0()
                                .font_family(mono.clone())
                                .text_size(px(11.))
                                .text_color(p.label_tertiary)
                                .child(max_label),
                        )
                        .child(bars_row),
                )
                .child(x_labels),
        );

        card
    }

    fn render_right_breakdown_card(
        &self,
        filtered: &FilteredUsage,
        mono: &SharedString,
        p: &ApplePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = *p;
        let show_tabs = self.usage.agent.is_none();
        let active_tab = if show_tabs {
            self.usage.right_tab
        } else {
            RightTab::Projects
        };

        let mut header = h_flex().items_center().justify_between().child(
            div()
                .font_semibold()
                .text_size(px(15.))
                .ui_text(if active_tab == RightTab::Agents {
                    "各 Agent 分布"
                } else {
                    "热门项目"
                }),
        );

        if show_tabs {
            header = header.child(
                h_flex()
                    .p(px(2.))
                    .gap(px(2.))
                    .rounded(px(7.))
                    .bg(p.segmented_trough)
                    .child(
                        div()
                            .id("usage-tab-agents")
                            .px_2p5()
                            .py(px(3.))
                            .rounded(px(5.))
                            .text_size(px(type_scale::BADGE))
                            .cursor_pointer()
                            .when(active_tab == RightTab::Agents, |el| {
                                el.bg(p.segmented_thumb)
                                    .shadow(p.thumb_shadow())
                                    .font_semibold()
                                    .text_color(p.label_primary)
                            })
                            .when(active_tab != RightTab::Agents, |el| {
                                el.text_color(p.label_secondary)
                            })
                            .ui_text("Agent")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.usage.right_tab = RightTab::Agents;
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .id("usage-tab-projects")
                            .px_2p5()
                            .py(px(3.))
                            .rounded(px(5.))
                            .text_size(px(type_scale::BADGE))
                            .cursor_pointer()
                            .when(active_tab == RightTab::Projects, |el| {
                                el.bg(p.segmented_thumb)
                                    .shadow(p.thumb_shadow())
                                    .font_semibold()
                                    .text_color(p.label_primary)
                            })
                            .when(active_tab != RightTab::Projects, |el| {
                                el.text_color(p.label_secondary)
                            })
                            .ui_text("项目")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.usage.right_tab = RightTab::Projects;
                                cx.notify();
                            })),
                    ),
            );
        }

        let mut card = v_flex()
            .w_full()
            .p_5()
            .gap_3p5()
            .rounded(px(13.))
            .bg(p.group_bg)
            .border_1()
            .border_color(p.group_border)
            .child(header);

        if active_tab == RightTab::Agents {
            let grand_total: u64 = filtered
                .agents
                .iter()
                .map(|a| a.tokens.total())
                .sum::<u64>()
                .max(1);
            let mut list = v_flex().gap_3();
            for (idx, item) in filtered.agents.iter().enumerate() {
                let agent = item.agent;
                let color = agent_bar_color(agent, p.is_dark);
                let ratio = (item.tokens.total() as f32 / grand_total as f32).clamp(0.0, 1.0);
                let right_text = if item.tokens.total() > 0 {
                    format!(
                        "{} · {}",
                        usage::format_tokens(item.tokens.total()),
                        usage::format_usd(item.tokens.cost_usd)
                    )
                } else {
                    "0".to_string()
                };

                list = list.child(
                    v_flex()
                        .id(("usage-agent-row", idx))
                        .gap_1p5()
                        .px_2()
                        .py_1p5()
                        .rounded(px(8.))
                        .cursor_pointer()
                        .hover(move |s| s.bg(p.row_hover_bg))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.usage.agent = Some(agent);
                            this.usage.selected_day = None;
                            this.usage.right_tab = RightTab::Projects;
                            cx.notify();
                        }))
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2()
                                .child(usage_agent_logo(agent, 16., &p))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .font_medium()
                                        .text_size(px(type_scale::BODY))
                                        .child(agent.display_name()),
                                )
                                .child(
                                    div()
                                        .font_family(mono.clone())
                                        .text_size(px(type_scale::CAPTION))
                                        .text_color(p.label_secondary)
                                        .child(right_text),
                                ),
                        )
                        .child(progress_bar(ratio, color, &p)),
                );
            }
            card = card.child(list);
        } else if filtered.projects.is_empty() {
            card = card.child(
                div()
                    .py_8()
                    .flex()
                    .justify_center()
                    .text_color(p.label_tertiary)
                    .ui_text("暂无项目记录"),
            );
        } else {
            let max_proj = filtered
                .projects
                .first()
                .map(|x| x.tokens.total())
                .unwrap_or(1)
                .max(1);
            let mut list = v_flex().gap_3();
            for proj in filtered.projects.iter().take(6) {
                let ratio = (proj.tokens.total() as f32 / max_proj as f32).clamp(0.0, 1.0);
                let color = agent_bar_color(proj.agent, p.is_dark);
                list = list.child(
                    v_flex()
                        .gap_1p5()
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2()
                                .child(usage_agent_logo(proj.agent, 15., &p))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .font_medium()
                                        .text_size(px(type_scale::BODY))
                                        .child(proj.name.clone()),
                                )
                                .child(
                                    div()
                                        .font_family(mono.clone())
                                        .text_size(px(type_scale::CAPTION))
                                        .text_color(p.label_secondary)
                                        .child(format!(
                                            "{} · {}",
                                            usage::format_tokens(proj.tokens.total()),
                                            usage::format_usd(proj.tokens.cost_usd)
                                        )),
                                ),
                        )
                        .child(progress_bar(ratio, color, &p)),
                );
            }
            card = card.child(list);
        }

        card
    }
}

fn render_models_card(
    filtered: &FilteredUsage,
    mono: &SharedString,
    p: &ApplePalette,
) -> impl IntoElement + use<> {
    let p = *p;
    let card = v_flex()
        .w_full()
        .p_5()
        .gap_3p5()
        .rounded(px(13.))
        .bg(p.group_bg)
        .border_1()
        .border_color(p.group_border)
        .child(
            div()
                .font_semibold()
                .text_size(px(15.))
                .ui_text("模型分布"),
        );

    if filtered.models.is_empty() {
        return card.child(
            div()
                .py_8()
                .flex()
                .justify_center()
                .text_color(p.label_tertiary)
                .ui_text("暂无模型消耗记录"),
        );
    }

    let grand = filtered.total.total().max(1) as f32;
    let mut list = v_flex().gap_3();
    for m in filtered.models.iter().take(6) {
        let ratio = (m.tokens.total() as f32 / grand).clamp(0.0, 1.0);
        let pct = (ratio * 100.0).round() as u32;
        let color = agent_bar_color(m.agent, p.is_dark);
        list = list.child(
            v_flex()
                .gap_1p5()
                .child(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .child(usage_agent_logo(m.agent, 15., &p))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .font_family(mono.clone())
                                .font_medium()
                                .text_size(px(type_scale::CAPTION))
                                .child(m.model.clone()),
                        )
                        .child(
                            div()
                                .font_family(mono.clone())
                                .text_size(px(type_scale::CAPTION))
                                .text_color(p.label_secondary)
                                .child(format!(
                                    "{} · {} ({pct}%)",
                                    usage::format_tokens(m.tokens.total()),
                                    usage::format_usd(m.tokens.cost_usd)
                                )),
                        ),
                )
                .child(progress_bar(ratio, color, &p)),
        );
    }
    card.child(list)
}

fn kpi_card(
    label: &'static str,
    value: String,
    p: &ApplePalette,
    value_color: Option<Hsla>,
) -> AnyElement {
    let p = *p;
    v_flex()
        .flex_1()
        .min_w_0()
        .px_4()
        .py_4()
        .gap_2()
        .rounded(px(13.))
        .bg(p.group_bg)
        .border_1()
        .border_color(p.group_border)
        .child(
            div()
                .text_size(px(type_scale::BODY))
                .font_medium()
                .text_color(p.label_primary)
                .ui_text(label),
        )
        .child(
            div()
                .text_size(px(26.))
                .font_bold()
                .text_color(value_color.unwrap_or(p.label_primary))
                .truncate()
                .child(value),
        )
        .into_any_element()
}

fn legend_dot(color: Hsla, label: &'static str, p: &ApplePalette) -> impl IntoElement + use<> {
    let p = *p;
    h_flex()
        .items_center()
        .gap_1p5()
        .child(div().size(px(8.)).rounded_full().bg(color))
        .child(
            div()
                .text_size(px(type_scale::BADGE))
                .text_color(p.label_secondary)
                .ui_text(label),
        )
}

fn progress_bar(ratio: f32, color: Hsla, p: &ApplePalette) -> impl IntoElement + use<> {
    let p = *p;
    let fill_pct = if ratio > 0.0 {
        (ratio * 100.0).clamp(2.0, 100.0)
    } else {
        0.0
    };
    div()
        .w_full()
        .h(px(5.))
        .rounded_full()
        .bg(p.progress_track)
        .overflow_hidden()
        .when(fill_pct > 0.0, |el| {
            el.child(
                div()
                    .h_full()
                    .w(relative(fill_pct / 100.0))
                    .rounded_full()
                    .bg(color),
            )
        })
}
