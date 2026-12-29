use crate::core::services::trigger::{
    Action, Clock, Cycle, GRACE, WINDOW, check_usage, default_minute, eligible, isolated_request,
    setting, time,
};
use crate::ui::app::*;
use chrono::Local;
use std::collections::HashSet;

pub(crate) struct Page {
    minute: i64,
    checked: i64,
    error: String,
    running: HashSet<i64>,
    probing: HashSet<i64>,
    unavailable: HashSet<i64>,
}
impl Page {
    pub(crate) fn new(db: &Database) -> Self {
        Self {
            minute: default_minute(db),
            checked: -1,
            error: String::new(),
            running: HashSet::new(),
            probing: HashSet::new(),
            unavailable: HashSet::new(),
        }
    }
}
impl CodeShiftApp {
    pub(crate) fn poll_trigger(&mut self, cx: &mut Context<Self>) {
        let now = Utc::now().timestamp();
        if now < self.trigger.checked && self.trigger.checked - now <= 60 {
            return;
        }
        self.trigger.checked = (now.div_euclid(60) + 1) * 60;
        let clock = Clock::local(self.trigger.minute);
        for a in self
            .accounts_for(AgentProvider::Codex)
            .iter()
            .filter(|a| eligible(a))
            .cloned()
            .collect::<Vec<_>>()
        {
            let id = a.id;
            if self.trigger.running.contains(&id) || self.trigger.probing.contains(&id) {
                continue;
            }
            let c = match self.db.trigger_cycle(&a) {
                Ok(Some((c, _))) => c,
                Ok(None) => continue,
                Err(_) => {
                    self.trigger.error = "无法读取窗口计划".into();
                    continue;
                }
            };
            let due = clock.next(c);
            if due > now {
                self.trigger.checked = self.trigger.checked.min(due);
            }
            if quota::is_demo_mode() {
                if now >= due {
                    self.start_trigger(a, c, None, cx)
                }
                continue;
            }
            self.probe_trigger(a, c, cx);
        }
        if self.page == NavPage::Trigger {
            cx.notify()
        }
    }
    pub(crate) fn probing_trigger(&self, id: i64) -> bool {
        self.trigger.probing.contains(&id) || self.trigger.running.contains(&id)
    }
    fn probe_trigger(&mut self, a: Account, c: Cycle, cx: &mut Context<Self>) {
        let id = a.id;
        self.trigger.probing.insert(id);
        let minute = self.trigger.minute;
        let account = a.clone();
        cx.spawn(async move |weak, cx| {
            let probe = cx
                .background_executor()
                .spawn(async move { check_usage(&account, c, minute) })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.trigger.probing.remove(&id);
                if this.migration.moving
                    || this.trigger.minute != minute
                    || !matches!(this.db.trigger_cycle(&a),Ok(Some((current,_))) if current==c)
                {
                    return;
                }
                let clock = Clock::local(minute);
                let Some((action, usage)) = probe else {
                    this.trigger.unavailable.insert(id);
                    cx.notify();
                    return;
                };
                let quota = quota::parse_codex_usage_response(&usage, clock.now);
                this.quotas.insert(
                    id,
                    CachedQuota {
                        content_hash: a.content_hash.clone(),
                        quota,
                        requested_at: Instant::now(),
                    },
                );
                this.trigger.unavailable.remove(&id);
                match action {
                    Action::Track(reset) => {
                        if reset + GRACE > clock.now {
                            this.trigger.checked = this.trigger.checked.min(reset + GRACE);
                        }
                        if (!c.verified || c.reset != reset)
                            && this
                                .db
                                .save_cycle(
                                    &a,
                                    Cycle {
                                        reset,
                                        verified: true,
                                        ..c
                                    },
                                    None,
                                )
                                .is_err()
                        {
                            this.trigger.error = "无法更新窗口时间".into();
                        }
                    }
                    Action::Send if clock.now >= clock.next(c) => {
                        this.start_trigger(a, c, Some(usage), cx)
                    }
                    Action::Recover if clock.should_probe_early(c) => {
                        this.start_trigger(a, c, Some(usage), cx)
                    }
                    Action::Unavailable => {
                        this.trigger.unavailable.insert(id);
                    }
                    _ => {}
                }
                cx.notify()
            });
        })
        .detach()
    }
    fn start_trigger(
        &mut self,
        a: Account,
        c: Cycle,
        usage: Option<serde_json::Value>,
        cx: &mut Context<Self>,
    ) {
        let id = a.id;
        let now = Utc::now().timestamp();
        // Reserve this cycle before launching the CLI. Never turn a timeout,
        // stale empty reading or restart into a rapid retry loop.
        let mut reserved = Cycle {
            attempted: now,
            reset: now + WINDOW,
            verified: false,
            ..c
        };
        match self.db.save_cycle(&a, reserved, Some("结果待确认")) {
            Ok(true) => reserved.revision += 1,
            Ok(false) => return,
            Err(_) => {
                self.trigger.error = "无法保存触发计划".into();
                return;
            }
        }
        self.trigger.running.insert(id);
        let account = a.clone();
        cx.spawn(async move |weak, cx| {
            let outcome = cx
                .background_executor()
                .spawn(async move { isolated_request(&account, usage) })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.trigger.running.remove(&id);
                let msg = match outcome {
                    Ok((result, reset)) => {
                        if let Some(reset) = reset {
                            reserved.reset = reset;
                            reserved.verified = matches!(result, "新窗口已确认" | "沿用已有窗口");
                        }
                        result.to_owned()
                    }
                    Err(e) => e.to_string(),
                };
                if this.db.save_cycle(&a, reserved, Some(&msg)).is_err() {
                    this.trigger.error = "无法保存触发结果".into()
                }
                this.quotas.remove(&id);
                this.trigger.checked = -1;
                cx.notify();
            });
        })
        .detach();
    }
    pub(crate) fn trigger_nav(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette();
        h_flex()
            .id("nav-trigger")
            .h(px(40.))
            .px_2p5()
            .gap_2p5()
            .items_center()
            .rounded(px(9.))
            .cursor_pointer()
            .text_size(px(type_scale::NAV))
            .text_color(p.label_primary)
            .when(self.page == NavPage::Trigger, |e| {
                e.bg(p.system_blue_soft_bg)
                    .text_color(p.system_blue_soft_text)
                    .font_semibold()
            })
            .when(self.page != NavPage::Trigger, |e| {
                e.hover(move |e| e.bg(p.nav_hover_bg))
            })
            .child(
                Icon::new(LucideIcon::Clock)
                    .size(px(type_scale::NAV_ICON))
                    .text_color(p.system_blue_soft_text),
            )
            .ui_text("定时触发")
            .on_click(cx.listener(|this, _, _, cx| this.set_page(NavPage::Trigger, cx)))
    }
    pub(crate) fn render_trigger(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette();
        let m = self.trigger.minute;
        let mut controls = h_flex().items_center().gap_2();
        for (id, delta, label) in [("earlier", -15, "−"), ("later", 15, "+")] {
            if delta > 0 {
                controls = controls.child(
                    div()
                        .w(px(78.))
                        .text_center()
                        .text_size(px(type_scale::PAGE_TITLE))
                        .font_semibold()
                        .child(time(m)),
                );
            }
            controls = controls.child(
                div()
                    .id(id)
                    .size(px(30.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(8.))
                    .cursor_pointer()
                    .text_size(px(18.))
                    .bg(p.system_blue_soft_bg)
                    .text_color(p.system_blue_soft_text)
                    .hover(move |s| s.bg(p.system_blue_soft_hover))
                    .ui_text(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let next = (this.trigger.minute + delta).rem_euclid(1440);
                        if this.db.set_setting(setting(), &next.to_string()).is_ok() {
                            this.trigger.minute = next;
                            this.trigger.checked = -1;
                            this.trigger.error.clear()
                        } else {
                            this.trigger.error = "时间保存失败".into()
                        }
                        cx.notify();
                    })),
            );
        }
        let mut rows = v_flex()
            .bg(p.group_bg)
            .rounded(px(14.))
            .border_1()
            .border_color(p.group_border)
            .overflow_hidden();
        let mut count = 0;
        let mut enabled = 0;
        let clock = Clock::local(m);
        for account in self
            .accounts_for(AgentProvider::Codex)
            .iter()
            .filter(|a| eligible(a))
        {
            let a = account.clone();
            let id = a.id;
            let state = self.db.trigger_cycle(&a).ok().flatten();
            let on = state.is_some();
            let (cycle, result) = state.unwrap_or_default();
            enabled += usize::from(on);
            let running = self.trigger.running.contains(&id);
            let unavailable = self.trigger.unavailable.contains(&id);
            let due = clock.next(cycle);
            let stamp = |ts: i64| {
                chrono::DateTime::from_timestamp(ts, 0)
                    .map(|t| {
                        t.with_timezone(&Local)
                            .format(if ts >= clock.tomorrow {
                                "明天 %H:%M"
                            } else {
                                "%H:%M"
                            })
                            .to_string()
                    })
                    .unwrap_or_else(|| "—".into())
            };
            let reset = if on && cycle.reset > clock.now && cycle.verified {
                stamp(cycle.reset)
            } else {
                "—".into()
            };
            let next = if !on {
                "已关闭".into()
            } else if running {
                "触发中".into()
            } else if unavailable && due <= clock.now {
                "待核实".into()
            } else if due <= clock.now {
                "核对中".into()
            } else {
                stamp(due)
            };
            let hint = if !on {
                "开启后按此账号的窗口自动触发".into()
            } else if running {
                "正在发送请求…".into()
            } else if unavailable {
                "额度暂不可用，稍后自动复查".into()
            } else if cycle.attempted >= clock.midnight {
                format!(
                    "{}  ·  {}",
                    stamp(cycle.attempted),
                    result.unwrap_or_default()
                )
            } else if cycle.verified && cycle.reset > clock.now {
                format!("本轮开始  {}", stamp(cycle.reset - WINDOW))
            } else if self.trigger.probing.contains(&id) && cycle.reset == 0 {
                "正在读取窗口…".into()
            } else {
                "等待首次使用".into()
            };
            let metric = |label: &'static str, value: String, accent: bool| {
                v_flex()
                    .w(px(92.))
                    .flex_shrink_0()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(type_scale::CAPTION))
                            .text_color(p.label_secondary)
                            .ui_text(label),
                    )
                    .child(
                        div()
                            .font_semibold()
                            .text_size(px(if value.contains(' ') { 14. } else { 17. }))
                            .text_color(if accent {
                                p.system_blue_soft_text
                            } else {
                                p.label_primary
                            })
                            .ui_text(value),
                    )
            };
            if count > 0 {
                rows = rows.child(div().mx_5().h(px(1.)).bg(p.hairline))
            }
            count += 1;
            rows = rows.child(
                h_flex()
                    .items_center()
                    .px_5()
                    .py_4()
                    .gap_3()
                    .child(render_agent_soft_badge(AgentProvider::Codex, 38., 22., &p))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(px(15.))
                                            .font_semibold()
                                            .child(clean_display_name(
                                                &a.name,
                                                a.plan_type.as_deref(),
                                            )),
                                    )
                                    .child(
                                        div()
                                            .px_2()
                                            .rounded(px(5.))
                                            .text_size(px(type_scale::CAPTION))
                                            .bg(p.system_blue_soft_bg)
                                            .text_color(p.system_blue_soft_text)
                                            .child("Plus"),
                                    ),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(type_scale::CAPTION))
                                    .text_color(p.label_secondary)
                                    .ui_text(hint),
                            ),
                    )
                    .child(metric("窗口重置", reset, false))
                    .child(metric(
                        if on && !cycle.verified && cycle.reset > clock.now {
                            "暂定触发"
                        } else {
                            "下次触发"
                        },
                        next,
                        on,
                    ))
                    .child(
                        h_flex()
                            .id(("enable-trigger", id as usize))
                            .w(px(42.))
                            .h(px(24.))
                            .p(px(3.))
                            .rounded_full()
                            .cursor_pointer()
                            .bg(if on {
                                p.accent_fill
                            } else if p.is_dark {
                                rgb(0x515867).into()
                            } else {
                                rgb(0xCBD3DF).into()
                            })
                            .when(on, |el| el.justify_end())
                            .items_center()
                            .child(div().size(px(18.)).rounded_full().bg(rgb(0xffffff)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.trigger.checked = -1;
                                this.trigger.unavailable.remove(&id);
                                this.trigger.error = if this.db.enable_daily(&a, !on).is_err() {
                                    "开关保存失败".into()
                                } else {
                                    String::new()
                                };
                                cx.notify();
                            })),
                    ),
            );
        }
        if count == 0 {
            rows = rows.child(
                v_flex()
                    .py_6()
                    .items_center()
                    .gap_2()
                    .child(div().font_semibold().ui_text("暂无 Codex Plus 账号"))
                    .child(
                        div()
                            .id("add-plus")
                            .cursor_pointer()
                            .text_color(p.system_blue_soft_text)
                            .ui_text("前往 Codex 添加账号")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_page(NavPage::Agent(AgentProvider::Codex), cx)
                            })),
                    ),
            );
        }
        v_flex()
            .w_full()
            .px_7()
            .pt_4()
            .pb_6()
            .gap_5()
            .text_size(px(type_scale::BODY))
            .text_color(p.label_primary)
            .child(
                h_flex()
                    .items_center()
                    .gap_3()
                    .child(
                        h_flex()
                            .size(px(34.))
                            .rounded(px(9.))
                            .items_center()
                            .justify_center()
                            .bg(p.accent_fill)
                            .text_color(rgb(0xffffff))
                            .child(Icon::new(LucideIcon::Clock).size(px(20.))),
                    )
                    .child(
                        div()
                            .text_size(px(type_scale::PAGE_TITLE))
                            .font_semibold()
                            .ui_text("定时触发"),
                    ),
            )
            .child(
                v_flex()
                    .rounded(px(14.))
                    .bg(p.group_bg)
                    .border_1()
                    .border_color(p.group_border)
                    .px_5()
                    .py_4()
                    .gap_3()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_4()
                            .child(
                                v_flex()
                                    .flex_1()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_size(px(16.))
                                            .font_semibold()
                                            .ui_text("每日首次触发"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(type_scale::CAPTION))
                                            .text_color(p.label_secondary)
                                            .ui_text("如果今天已提前使用，自动跳过这个时间。"),
                                    ),
                            )
                            .child(controls),
                    )
                    .child(div().h(px(1.)).bg(p.hairline))
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(
                                Icon::new(LucideIcon::Clock)
                                    .size(px(16.))
                                    .text_color(p.system_blue_soft_text),
                            )
                            .child(div().font_semibold().ui_text("后续触发"))
                            .child(
                                div()
                                    .flex_1()
                                    .text_color(p.label_secondary)
                                    .ui_text("每次 5 小时窗口重置后等 1 分钟，已有新窗口就顺延。"),
                            ),
                    ),
            )
            .child(
                v_flex()
                    .gap_3()
                    .child(
                        h_flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(16.))
                                    .font_semibold()
                                    .ui_text("Codex Plus 账号"),
                            )
                            .child(
                                div()
                                    .text_size(px(type_scale::CAPTION))
                                    .text_color(p.label_secondary)
                                    .ui_text(format!("已开启 {enabled} / {count}")),
                            ),
                    )
                    .child(rows)
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .text_size(px(type_scale::CAPTION))
                            .text_color(p.label_secondary)
                            .child(Icon::new(IconName::Info).size(px(14.)))
                            .child(div().flex_1().ui_text(if quota::is_demo_mode() {
                                "演示模式仅模拟触发"
                            } else {
                                "每次触发会消耗少量额度。请保持应用运行。"
                            })),
                    )
                    .when(!self.trigger.error.is_empty(), |e| {
                        e.child(
                            div()
                                .text_color(p.system_red)
                                .ui_text(self.trigger.error.clone()),
                        )
                    }),
            )
    }
}
