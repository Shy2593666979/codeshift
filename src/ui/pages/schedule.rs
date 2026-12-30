use crate::ui::app::*;
use crate::scheduler::{self, Job, Session};
use chrono::{Datelike, Local, NaiveDate, TimeDelta};

pub(crate) struct SchedulePage {
    provider: AgentProvider,
    sessions: Vec<Session>,
    selected_project: Option<String>,
    selection: Option<Session>,
    pub(crate) search: Entity<InputState>,
    date: Entity<InputState>,
    time: Entity<InputState>,
    pub(crate) editing: bool,
    pub(crate) choosing: bool,
    history: bool,
    expanded: Option<i64>,
    pub(crate) confirming: Option<Job>,
    selected_day: Option<NaiveDate>,
    week_offset: i64,
    today: NaiveDate,
    pub(crate) filter: Entity<InputState>,
    _filter_sub: Subscription,
    prompt: Entity<TextareaState>,
    jobs: Vec<Job>,
    generation: u64,
    search_revision: usize,
    message: String,
    pub(crate) error: String,
    _subscription: Subscription,
}

fn later(minutes: i64) -> String {
    (Local::now() + chrono::Duration::minutes(minutes))
        .format("%Y-%m-%d %H:%M")
        .to_string()
}

impl SchedulePage {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<CodeShiftApp>) -> Self {
        let search =
            cx.new(|cx| InputState::new(window, cx).placeholder("搜索项目或会话"));
        let sub = cx.subscribe(&search, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.schedule.search_revision += 1;
                cx.notify();
            }
        });
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("搜索任务或会话"));
        let filter_sub = cx.subscribe(&filter, |_, _, _: &InputEvent, cx| cx.notify());
        let initial = later(30);
        Self {
            filter,
            _filter_sub: filter_sub,
            editing: false,
            choosing: false,
            history: false,
            expanded: None,
            confirming: None,
            selected_day: None,
            week_offset: 0,
            today: Local::now().date_naive(),
            date: cx.new(|cx| InputState::new(window, cx).default_value(initial[..10].to_string())),
            provider: AgentProvider::Codex,
            sessions: vec![],
            selected_project: None,
            selection: None,
            search,
            time: cx.new(|cx| InputState::new(window, cx).default_value(initial[11..].to_string())),
            prompt: cx.new(|cx| {
                TextareaState::new(window, cx)
                    .rows(3)
                    .soft_wrap(true)
                    .placeholder("例如，运行测试并汇总失败原因。")
            }),
            jobs: vec![],
            generation: 0,
            search_revision: 0,
            message: String::new(),
            error: String::new(),
            _subscription: sub,
        }
    }
}

impl CodeShiftApp {
    pub(crate) fn poll_schedule(&mut self, cx: &mut Context<Self>) {
        if let Err(e) = self.db.tick_jobs() {
            self.schedule.error = e.to_string();
        }
        if self.page == NavPage::Schedule {
            let now = Local::now().date_naive();
            if self.schedule.today != now {
                self.schedule.today = now;
                cx.notify();
            }
            match self.db.jobs() {
                Ok(jobs) if jobs == self.schedule.jobs => return,
                Ok(jobs) => self.schedule.jobs = jobs,
                Err(e) => self.schedule.error = e.to_string(),
            }
            cx.notify();
        }
    }

    pub(crate) fn load_sessions(&mut self, cx: &mut Context<Self>) {
        self.poll_schedule(cx);
        let page = &mut self.schedule;
        page.generation += 1;
        let generation = page.generation;
        let agent = page.provider;
        let profiles=crate::agy::profiles(&self.db);
        page.sessions.clear();
        page.selected_project = None;
        page.selection = None;
        page.message = "正在读取本机会话…".into();
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { scheduler::sessions_for(agent,&profiles) })
                .await;
            let _ = weak.update(cx, |this, cx| {
                let page = &mut this.schedule;
                if page.generation != generation {
                    return;
                }
                match result {
                    Ok(list) => {
                        page.message = if list.is_empty() {
                            format!(
                                "未找到 {} 本地会话，请先在客户端开始会话。",
                                agent.display_name()
                            )
                        } else {
                            String::new()
                        };
                        page.sessions = list;
                    }
                    Err(e) => page.message = format!("无法读取会话 · {e}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn save_schedule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let page = &mut self.schedule;
        let result = (|| -> anyhow::Result<()> {
            let session = page
                .selection
                .as_ref()
                .ok_or_else(|| anyhow::anyhow!("请先选择会话"))?;
            let due = scheduler::parse_time(&format!(
                "{} {}",
                page.date.read(cx).value().trim(),
                page.time.read(cx).value().trim()
            ))?;
            self.db
                .schedule(session, due, &page.prompt.read(cx).value())
        })();
        match result {
            Ok(()) => {
                page.error.clear();
                page.editing = false;
                page.selected_project = None;
                page.selection = None;
                page.history = false;
                page.filter.update(cx, |s, cx| s.set_value("", window, cx));
                page.selected_day = None;
                page.week_offset = 0;
                page.choosing = false;
                page.prompt.update(cx, |s, cx| s.set_value("", window, cx));
                window.push_notification(Notification::info("定时任务已保存"), cx);
                self.poll_schedule(cx);
            }
            Err(e) => page.error = e.to_string(),
        }
        cx.notify();
    }

    pub(crate) fn show_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let page = &mut self.schedule;
        if page.prompt.read(cx).value().is_empty() {
            let t = later(30);
            let day = page
                .selected_day
                .filter(|d| *d >= Local::now().date_naive())
                .map(|d| d.to_string())
                .unwrap_or_else(|| t[..10].to_owned());
            page.date.update(cx, |s, cx| s.set_value(day, window, cx));
            page.time
                .update(cx, |s, cx| s.set_value(t[11..].to_owned(), window, cx));
        }
        page.error.clear();
        page.search.update(cx, |s, cx| s.set_value("", window, cx));
        self.schedule.editing = true;
        self.schedule.choosing = false;
        if self.schedule.selection.is_none() {
            self.load_sessions(cx);
        } else {
            cx.notify();
        }
    }

    pub(crate) fn render_schedule(
        &self,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = self.palette();
        let page = &self.schedule;
        let compact = width < 770.;
        let accent = p.system_blue_soft_text;
        let pending = |j: &Job| matches!(j.status.as_str(), "等待中" | "执行中");
        let filter = page.filter.read(cx).value().trim().to_lowercase();
        let job_date = |j: &Job| {
            chrono::DateTime::from_timestamp(j.due, 0)
                .unwrap_or_default()
                .with_timezone(&Local)
                .date_naive()
        };
        let today = Local::now().date_naive();
        let monday = today - TimeDelta::days(today.weekday().num_days_from_monday() as i64)
            + TimeDelta::weeks(page.week_offset);
        let visible = |j: &Job| match page.selected_day {
            Some(day) => job_date(j) == day,
            None if page.week_offset != 0 => (0..7).contains(&(job_date(j) - monday).num_days()),
            None => true,
        };
        let count = page
            .jobs
            .iter()
            .filter(|j| pending(j) && visible(j))
            .count();
        let mut list = v_flex().w_full();
        let mut day = None;

        for job in page
            .jobs
            .iter()
            .filter(|j| pending(j) != page.history && visible(j))
            .filter(|j| {
                filter.is_empty()
                    || format!(
                        "{} {} {}",
                        j.prompt,
                        j.session.title,
                        j.session.agent.display_name()
                    )
                    .to_lowercase()
                    .contains(&filter)
            })
            .cloned()
        {
            let date = chrono::DateTime::from_timestamp(job.due, 0)
                .unwrap_or_default()
                .with_timezone(&Local);
            if day != Some(date.date_naive()) {
                day = Some(date.date_naive());
                let label = match (date.date_naive() - today).num_days() {
                    0 => "今天".into(),
                    1 => "明天".into(),
                    -1 => "昨天".into(),
                    _ => date.format("%Y-%m-%d").to_string(),
                };
                list = list.child(
                    div()
                        .pt_5()
                        .pb_2()
                        .text_size(px(16.))
                        .font_semibold()
                        .ui_text(label),
                );
            }
            let id = job.id;
            let expanded = page.expanded == Some(id);
            let color = match job.status.as_str() {
                "失败" | "待核对" => p.system_red,
                "已取消" => p.label_tertiary,
                "已完成" | "已模拟" => p.system_green_soft_text,
                _ => accent,
            };
            list = list.child(
                v_flex()
                    .bg(p.group_bg)
                    .border_1()
                    .border_color(p.group_border)
                    .rounded(px(12.))
                    .overflow_hidden()
                    .flex_shrink_0()
                    .mb_2()
                    .child(
                        h_flex()
                            .id(("task", id as usize))
                            .items_center()
                            .gap_4()
                            .h(px(76.))
                            .px_4()
                            .cursor_pointer()
                            .hover(move |e| e.bg(p.row_hover_bg))
                            .child(
                                div()
                                    .w(px(62.))
                                    .flex_shrink_0()
                                    .font_semibold()
                                    .text_size(px(17.))
                                    .child(date.format("%H:%M").to_string()),
                            )
                            .child(render_agent_soft_badge(job.session.agent, 39., 22., &p))
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_1()
                                    .child(
                                        div().truncate().font_semibold().text_size(px(15.)).child(
                                            job.prompt
                                                .lines()
                                                .next()
                                                .unwrap_or_default()
                                                .to_string(),
                                        ),
                                    )
                                    .child(div().truncate().text_color(p.label_secondary).child(
                                        format!(
                                            "{}  ·  {}",
                                            job.session.agent.display_name(),
                                            job.session.title
                                        ),
                                    )),
                            )
                            .child(
                                h_flex()
                                    .flex_shrink_0()
                                    .items_center()
                                    .gap_1p5()
                                    .text_size(px(type_scale::CAPTION))
                                    .text_color(color)
                                    .child(div().size(px(6.)).rounded_full().bg(color))
                                    .child(job.status.clone()),
                            )
                            .when(job.status == "等待中", |row| {
                                let target = job.clone();
                                row.child(
                                    div()
                                        .id(("cancel-job", id as usize))
                                        .flex_shrink_0()
                                        .px_3()
                                        .py_1p5()
                                        .rounded(px(7.))
                                        .border_1()
                                        .border_color(p.input_border)
                                        .text_size(px(type_scale::CAPTION))
                                        .font_medium()
                                        .text_color(p.label_secondary)
                                        .cursor_pointer()
                                        .hover(move |e| {
                                            e.bg(p.system_red_soft_bg)
                                                .border_color(p.system_red)
                                                .text_color(p.system_red)
                                        })
                                        .ui_text("取消任务")
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.schedule.confirming = Some(target.clone());
                                            cx.notify();
                                        })),
                                )
                            })
                            .child(
                                Icon::new(LucideIcon::ChevronDown)
                                    .size(px(15.))
                                    .text_color(p.label_tertiary),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.schedule.expanded = if expanded { None } else { Some(id) };
                                cx.notify();
                            })),
                    )
                    .when(expanded, |e| {
                        e.child(
                            v_flex()
                                .p_4()
                                .gap_2()
                                .rounded(px(9.))
                                .bg(p.code_bg)
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_2()
                                        .text_size(px(type_scale::CAPTION))
                                        .text_color(p.label_secondary)
                                        .child(Icon::new(LucideIcon::MessageSquare).size(px(14.)))
                                        .child(div().flex_1().min_w_0().truncate().child(format!(
                                            "{}  ·  {}  ·  {}",
                                            job.session.title,
                                            job.session.cwd,
                                            session_suffix(&job.session)
                                        ))),
                                )
                                .child(div().child(job.prompt.clone()))
                                .when(!job.detail.is_empty(), |e| {
                                    e.child(
                                        div().text_color(p.system_red).child(job.detail.clone()),
                                    )
                                })
                                .when(!pending(&job), |e| {
                                    e.child(
                                        h_flex().justify_end().child(
                                            div()
                                                .id(("remove-job", id as usize))
                                                .cursor_pointer()
                                                .text_size(px(type_scale::CAPTION))
                                                .text_color(p.label_secondary)
                                                .hover(move |e| e.text_color(p.system_red))
                                                .ui_text("移除记录")
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.schedule.confirming = Some(job.clone());
                                                    cx.notify();
                                                })),
                                        ),
                                    )
                                }),
                        )
                    }),
            );
        }
        if day.is_none() {
            let empty = if !filter.is_empty() {
                "没有匹配的任务"
            } else if page.history {
                "暂无执行记录"
            } else if page.selected_day.is_some() {
                "当天没有待执行任务"
            } else if page.week_offset != 0 {
                "这周没有待执行任务"
            } else {
                "暂无待执行任务"
            };
            list = list.child(
                v_flex()
                    .py_10()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .size(px(54.))
                            .rounded(px(15.))
                            .bg(p.system_blue_soft_bg)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                Icon::new(LucideIcon::Calendar)
                                    .size(px(26.))
                                    .text_color(accent),
                            ),
                    )
                    .child(div().text_size(px(16.)).font_semibold().child(empty))
                    .child(
                        div()
                            .text_color(p.label_secondary)
                            .ui_text(if !filter.is_empty() {
                                "试试其他任务名称或会话关键词"
                            } else if page.history {
                                "任务执行后，结果会显示在这里"
                            } else {
                                "选择一个已有会话，安排稍后执行的任务"
                            }),
                    ),
            );
        }
        let weekdays = ["一", "二", "三", "四", "五", "六", "日"];
        let focused = page.selected_day.unwrap_or(today);
        let arrow = |step: i64, cx: &mut Context<Self>| {
            div()
                .id(if step < 0 { "prev-week" } else { "next-week" })
                .cursor_pointer()
                .p_1p5()
                .rounded(px(6.))
                .hover(move |e| e.bg(p.nav_hover_bg))
                .child(
                    Icon::new(if step < 0 {
                        LucideIcon::ChevronLeft
                    } else {
                        LucideIcon::ChevronRight
                    })
                    .size(px(17.)),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    let state = &mut this.schedule;
                    let next = state.week_offset + step;
                    if !(-5200..=5200).contains(&next) {
                        return;
                    }
                    state.week_offset = next;
                    state.selected_day = state.selected_day.map(|d| d + TimeDelta::weeks(step));
                    cx.notify();
                }))
        };
        let mut strip = h_flex()
            .items_center()
            .w_full()
            .px_2()
            .py_2()
            .rounded(px(14.))
            .bg(p.group_bg)
            .border_1()
            .border_color(p.group_border)
            .child(arrow(-1, cx));
        for (i, weekday) in weekdays.into_iter().enumerate() {
            let date = monday + TimeDelta::days(i as i64);
            let active = date == focused;
            let dots = page
                .jobs
                .iter()
                .filter(|j| pending(j) != page.history && job_date(j) == date)
                .take(3)
                .count();
            let mut markers = h_flex().h(px(6.)).gap_1().items_center();
            for _ in 0..dots {
                markers = markers.child(div().size(px(5.)).rounded_full().bg(if active {
                    rgb(0xffffff).into()
                } else {
                    p.system_blue
                }));
            }
            strip = strip.child(
                h_flex().flex_1().justify_center().child(
                    v_flex()
                        .id(("date", i))
                        .w_full()
                        .max_w(px(74.))
                        .h(px(70.))
                        .rounded(px(11.))
                        .gap_1()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .when(active, |e| e.bg(p.accent_fill).text_color(rgb(0xffffff)))
                        .when(!active, |e| e.hover(move |e| e.bg(p.nav_hover_bg)))
                        .child(
                            div()
                                .text_size(px(type_scale::CAPTION))
                                .font_medium()
                                .when(!active, |e| e.text_color(p.label_secondary))
                                .child(weekday),
                        )
                        .child(
                            div()
                                .text_size(px(19.))
                                .font_semibold()
                                .child(date.day().to_string()),
                        )
                        .child(markers)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let state = &mut this.schedule;
                            state.selected_day = if state.selected_day == Some(date) {
                                None
                            } else {
                                Some(date)
                            };
                            state.expanded = None;
                            cx.notify();
                        })),
                ),
            );
        }
        strip = strip.child(arrow(1, cx));
        let mut navigation = h_flex()
            .items_center()
            .gap_5()
            .border_b_1()
            .border_color(p.hairline);
        for (history, label) in [
            (false, format!("待执行  {count}")),
            (true, "执行记录".into()),
        ] {
            navigation = navigation.child(
                div()
                    .id(if history { "history" } else { "pending" })
                    .py_3()
                    .text_size(px(type_scale::BODY))
                    .font_semibold()
                    .border_b_2()
                    .border_color(rgba(0))
                    .cursor_pointer()
                    .text_color(p.label_secondary)
                    .when(history == page.history, |e| {
                        e.text_color(accent).border_color(p.system_blue)
                    })
                    .ui_text(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.schedule.history = history;
                        this.schedule.expanded = None;
                        cx.notify();
                    })),
            );
        }
        navigation = navigation.child(div().flex_1()).child(
            div().w(px((width * 0.29).clamp(172., 340.))).child(
                Input::new(&page.filter)
                    .cleanable(true)
                    .prefix(Icon::new(IconName::Search).size(px(15.))),
            ),
        );
        let agenda = v_flex()
            .w_full()
            .h_full()
            .px(px(if compact { 22. } else { 28. }))
            .pt_4()
            .pb_4()
            .child(
                h_flex()
                    .items_center()
                    .gap_3()
                    .pb_5()
                    .child(
                        div()
                            .text_size(px(type_scale::PAGE_TITLE))
                            .font_bold()
                            .ui_text("定时任务"),
                    )
                    .child(div().flex_1())
                    .child(
                        h_flex()
                            .id("add-schedule")
                            .h(px(36.))
                            .px_4()
                            .gap_2()
                            .items_center()
                            .rounded(px(8.))
                            .cursor_pointer()
                            .bg(p.accent_fill)
                            .text_color(rgb(0xffffff))
                            .hover(move |e| e.bg(p.accent_fill_hover))
                            .font_semibold()
                            .text_size(px(type_scale::BODY))
                            .child(Icon::new(IconName::Plus).size(px(15.)))
                            .ui_text("新建任务")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.show_editor(window, cx)),
                            ),
                    ),
            )
            .child(strip)
            .child(div().pt_3().child(navigation))
            .child(
                div()
                    .id(("agenda-list", page.history as usize))
                    .min_h_0()
                    .flex_1()
                    .overflow_y_scroll()
                    .child(list),
            );
        h_flex()
            .w_full()
            .h(px(height - 37.))
            .text_size(px(type_scale::BODY))
            .text_color(p.label_primary)
            .child(agenda)
    }

    pub(crate) fn render_job_confirm(&self, job: Job, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette();
        let cancel = job.status == "等待中";
        let date = chrono::DateTime::from_timestamp(job.due, 0)
            .unwrap_or_default()
            .with_timezone(&Local);
        let close = |this: &mut Self, cx: &mut Context<Self>| {
            this.schedule.confirming = None;
            cx.notify();
        };
        let sheet = v_flex()
            .w(px(438.))
            .p_5()
            .gap_4()
            .rounded(px(15.))
            .bg(p.modal_bg)
            .border_1()
            .border_color(p.modal_border)
            .shadow(p.modal_shadow())
            .occlude()
            .child(
                h_flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .size(px(36.))
                            .rounded(px(10.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(p.system_red_soft_bg)
                            .text_color(p.system_red)
                            .child(
                                Icon::new(if cancel {
                                    LucideIcon::Calendar
                                } else {
                                    LucideIcon::Trash
                                })
                                .size(px(19.)),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(18.))
                            .font_semibold()
                            .ui_text(if cancel {
                                "取消这条定时任务？"
                            } else {
                                "移除这条执行记录？"
                            }),
                    )
                    .child(
                        div()
                            .id("dismiss-job")
                            .p_1()
                            .cursor_pointer()
                            .rounded(px(5.))
                            .hover(move |e| e.bg(p.secondary_fill))
                            .child(
                                Icon::new(IconName::Close)
                                    .size(px(16.))
                                    .text_color(p.label_secondary),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| close(this, cx))),
                    ),
            )
            .child(
                v_flex()
                    .bg(p.code_bg)
                    .rounded(px(10.))
                    .p_3()
                    .gap_3()
                    .child(
                        h_flex()
                            .gap_3()
                            .items_center()
                            .child(render_agent_soft_badge(job.session.agent, 34., 19., &p))
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_1()
                                    .child(div().font_semibold().truncate().child(format!(
                                        "{}  ·  {}",
                                        job.session.agent.display_name(),
                                        job.session.title
                                    )))
                                    .child(
                                        div()
                                            .text_size(px(type_scale::CAPTION))
                                            .text_color(p.label_secondary)
                                            .truncate()
                                            .child(format!(
                                                "{}   ·   {}",
                                                date.format("%Y-%m-%d  %H:%M"),
                                                session_suffix(&job.session)
                                            )),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .id("job-confirm-prompt")
                            .max_h(px(94.))
                            .overflow_y_scroll()
                            .border_t_1()
                            .border_color(p.hairline)
                            .pt_2()
                            .child(job.prompt.clone()),
                    ),
            )
            .child(div().text_color(p.label_secondary).ui_text(if cancel {
                "确认后，这条需求不会发送到会话。原对话不受影响。"
            } else {
                "仅移除本地任务记录，原对话不受影响。"
            }))
            .child(
                h_flex()
                    .justify_end()
                    .gap_2p5()
                    .pt_1()
                    .child(
                        div()
                            .id("keep-job")
                            .cursor_pointer()
                            .px_4()
                            .py_2()
                            .border_1()
                            .border_color(p.input_border)
                            .rounded(px(7.))
                            .hover(move |e| e.bg(p.secondary_fill))
                            .ui_text(if cancel {
                                "保留任务"
                            } else {
                                "保留记录"
                            })
                            .on_click(cx.listener(move |this, _, _, cx| close(this, cx))),
                    )
                    .child(
                        div()
                            .id("confirm-job")
                            .cursor_pointer()
                            .px_4()
                            .py_2()
                            .rounded(px(7.))
                            .font_semibold()
                            .bg(p.red_fill)
                            .text_color(rgb(0xffffff))
                            .hover(move |e| e.bg(p.red_fill_hover))
                            .ui_text(if cancel {
                                "确认取消"
                            } else {
                                "确认移除"
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let result = if cancel {
                                    this.db.cancel_job(job.id)
                                } else {
                                    this.db.remove_job(&job)
                                };
                                close(this, cx);
                                let notice = match result {
                                    Ok(()) => {
                                        this.schedule.expanded = None;
                                        Notification::info(if cancel {
                                            "任务已取消，可在执行记录中查看"
                                        } else {
                                            "已移除记录"
                                        })
                                    }
                                    Err(err) => Notification::error(err.to_string()),
                                };
                                this.poll_schedule(cx);
                                window.push_notification(notice, cx);
                            })),
                    ),
            );
        div()
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x121A2B91))
            .text_color(p.label_primary)
            .text_size(px(type_scale::BODY))
            .child(sheet)
    }

    pub(crate) fn close_picker_or_editor(&mut self, cx: &mut Context<Self>) {
        if self.schedule.choosing {
            self.schedule.choosing = false;
        } else {
            self.schedule.editing = false;
        }
        cx.notify();
    }

    pub(crate) fn render_schedule_editor(
        &self,
        height: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = self.palette();
        let page = &self.schedule;
        let compact = height < 640.;
        let accent = p.system_blue_soft_text;
        let modal_h = (height - 36.).min(620.);
        let pad = if compact { 16. } else { 24. };
        let gap = if compact { 9. } else { 15. };
        let session_row_h = if compact { 44. } else { 48. };
        let mut project_rows = Vec::new();
        let mut session_rows = Vec::new();
        let mut has_any_match = false;
        if page.choosing {
            let query = page.search.read(cx).value().trim().to_lowercase();
            let terms: Vec<&str> = query.split_whitespace().collect();
            let is_selected = |s: &Session| page.selection.as_ref().is_some_and(|v| v.id == s.id);

            struct ProjectGroup<'a> {
                key: String,
                cwd: &'a str,
                label: String,
                sessions: Vec<(usize, &'a Session)>,
            }
            let mut groups: Vec<ProjectGroup<'_>> = Vec::new();
            let mut index_by_key: HashMap<String, usize> = HashMap::new();
            for (idx, s) in page.sessions.iter().enumerate() {
                let key = project_key(&s.cwd);
                if let Some(&pos) = index_by_key.get(&key) {
                    groups[pos].sessions.push((idx, s));
                } else {
                    let pos = groups.len();
                    index_by_key.insert(key.clone(), pos);
                    groups.push(ProjectGroup {
                        key,
                        cwd: &s.cwd,
                        label: folder_name(&s.cwd),
                        sessions: vec![(idx, s)],
                    });
                }
            }
            // Disambiguate duplicate folder basenames with parent folder name.
            let mut label_counts: HashMap<String, usize> = HashMap::new();
            for g in &groups {
                *label_counts.entry(g.label.to_lowercase()).or_insert(0) += 1;
            }
            for g in &mut groups {
                if label_counts.get(&g.label.to_lowercase()).copied().unwrap_or(0) > 1 {
                    g.label = disambiguated_folder_name(g.cwd);
                }
            }

            // Apply search filter across project names and session titles.
            let mut filtered_groups: Vec<ProjectGroup<'_>> = Vec::new();
            for mut g in groups {
                if terms.is_empty() {
                    filtered_groups.push(g);
                    continue;
                }
                let proj_haystack = format!("{} {}", g.label, g.cwd).to_lowercase();
                let proj_matches = terms.iter().all(|t| proj_haystack.contains(t));
                if proj_matches {
                    filtered_groups.push(g);
                } else {
                    g.sessions.retain(|(_, s)| {
                        let text = format!("{} {} {}", s.title, s.cwd, s.id).to_lowercase();
                        terms.iter().all(|t| text.contains(t))
                    });
                    if !g.sessions.is_empty() {
                        filtered_groups.push(g);
                    }
                }
            }

            let active_key = page
                .selected_project
                .as_ref()
                .filter(|k| filtered_groups.iter().any(|g| &g.key == *k))
                .cloned()
                .or_else(|| {
                    page.selection
                        .as_ref()
                        .map(|s| project_key(&s.cwd))
                        .filter(|k| filtered_groups.iter().any(|g| &g.key == k))
                })
                .or_else(|| filtered_groups.first().map(|g| g.key.clone()));

            has_any_match = !filtered_groups.is_empty();

            for (p_idx, g) in filtered_groups.iter().enumerate() {
                let is_proj_active = active_key.as_deref() == Some(g.key.as_str());
                let key_for_click = g.key.clone();
                let count = g.sessions.len();
                project_rows.push(
                    h_flex()
                        .id(("proj", p_idx))
                        .w_full()
                        .min_w_0()
                        .flex_shrink_0()
                        .h(px(38.))
                        .px_2p5()
                        .gap_2()
                        .items_center()
                        .rounded(px(7.))
                        .cursor_pointer()
                        .when(is_proj_active, |e| e.bg(p.system_blue_soft_bg))
                        .when(!is_proj_active, |e| e.hover(move |s| s.bg(p.nav_hover_bg)))
                        .child(
                            Icon::new(LucideIcon::Folder)
                                .size(px(14.))
                                .text_color(if is_proj_active {
                                    accent
                                } else {
                                    p.label_tertiary
                                }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(type_scale::BODY))
                                .when(is_proj_active, |e| {
                                    e.font_semibold().text_color(p.system_blue_soft_text)
                                })
                                .when(!is_proj_active, |e| {
                                    e.font_medium().text_color(p.label_primary)
                                })
                                .ui_text(g.label.clone()),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(type_scale::BADGE))
                                .text_color(if is_proj_active {
                                    p.system_blue_soft_text
                                } else {
                                    p.label_tertiary
                                })
                                .child(count.to_string()),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.schedule.selected_project = Some(key_for_click.clone());
                            cx.notify();
                        }))
                        .into_any_element(),
                );
            }

            if let Some(active_group) = filtered_groups
                .into_iter()
                .find(|g| active_key.as_deref() == Some(g.key.as_str()))
            {
                let mut sessions = active_group.sessions;
                if let Some(index) = sessions.iter().position(|(_, s)| is_selected(s)) {
                    sessions[..=index].rotate_right(1);
                }
                for (i, s) in sessions {
                    let selected = is_selected(s);
                    let session = s.clone();
                    let proj_key_for_click = project_key(&s.cwd);
                    let updated = s
                        .updated
                        .and_then(|ts| chrono::DateTime::from_timestamp(ts, 0))
                        .map(|t| {
                            let t = t.with_timezone(&Local);
                            match (Local::now().date_naive() - t.date_naive()).num_days() {
                                0 => t.format("%H:%M").to_string(),
                                1 => "昨天".to_owned(),
                                _ => t.format("%Y/%m/%d").to_string(),
                            }
                        })
                        .unwrap_or_default();
                    session_rows.push(
                        h_flex()
                            .id(("session", i))
                            .w_full()
                            .min_w_0()
                            .flex_shrink_0()
                            .h(px(session_row_h))
                            .items_center()
                            .gap_2p5()
                            .px_2p5()
                            .rounded(px(8.))
                            .cursor_pointer()
                            .when(selected, |e| e.bg(p.system_blue_soft_bg))
                            .when(!selected, |e| e.hover(move |s| s.bg(p.nav_hover_bg)))
                            .child(
                                div()
                                    .size(px(28.))
                                    .rounded(px(8.))
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .bg(if selected {
                                        p.group_bg
                                    } else {
                                        p.system_blue_soft_bg
                                    })
                                    .border_1()
                                    .border_color(if selected {
                                        p.nav_selected_border
                                    } else {
                                        rgba(0x00000000).into()
                                    })
                                    .child(
                                        Icon::default()
                                            .path("icons/session-chat.svg")
                                            .size(px(14.))
                                            .text_color(accent),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .when(selected, |e| {
                                        e.font_semibold().text_color(p.system_blue_soft_text)
                                    })
                                    .when(!selected, |e| e.font_medium())
                                    .ui_text(s.title.clone()),
                            )
                            .when(!selected, |e| {
                                e.child(
                                    div()
                                        .flex_shrink_0()
                                        .text_size(px(type_scale::CAPTION))
                                        .text_color(p.label_tertiary)
                                        .child(updated),
                                )
                            })
                            .when(selected, |e| {
                                e.child(
                                    Icon::new(IconName::Check)
                                        .size(px(15.))
                                        .text_color(p.system_blue_soft_text),
                                )
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.schedule.selected_project = Some(proj_key_for_click.clone());
                                this.schedule.selection = Some(session.clone());
                                this.schedule.choosing = false;
                                this.schedule.error.clear();
                                cx.notify();
                            }))
                            .into_any_element(),
                    );
                }
            }
        }
        let mut tabs = h_flex().w_full().items_center().gap_1().p(px(3.)).rounded(px(10.)).bg(p.segmented_trough);
        for agent in AgentProvider::ALL {
            let active = page.provider == agent;
            tabs = tabs.child(
                h_flex()
                    .id(agent.id())
                    .flex_1()
                    .h(px(if compact { 32. } else { 41. }))
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .rounded(px(8.))
                    .font_medium()
                    .cursor_pointer()
                    .when(active, |e| {
                        e.bg(p.segmented_thumb)
                            .shadow(p.thumb_shadow())
                            .text_color(accent)
                            .font_semibold()
                    })
                    .when(!active, |e| e.hover(move |s| s.bg(p.row_hover_bg)))
                    .child(
                        div()
                            .size(px(21.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(match agent {
                                AgentProvider::Codex => p.icon_codex_fg,
                                AgentProvider::ClaudeCode => p.icon_claude_fg,
                                AgentProvider::OpenCode => p.icon_opencode_fg,
                                AgentProvider::Agy => p.system_blue_soft_text,
                            })
                            .child(render_agent_logo(agent, 21., p.is_dark)),
                    )
                    .child(if agent==AgentProvider::Agy {"agy"} else {agent.display_name()})
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.schedule.provider = agent;
                        this.schedule.choosing = true;
                        this.schedule
                            .search
                            .update(cx, |s, cx| s.set_value("", window, cx));
                        this.schedule.error.clear();
                        this.load_sessions(cx);
                    })),
            );
        }
        let label = |t: &'static str| div().font_semibold().text_size(px(type_scale::BODY)).child(t);
        let section = || {
            v_flex()
                .gap(px(if compact { 4. } else { 7. }))
                .flex_shrink_0()
        };
        let picker =
            section().child(label("目标会话")).child(
                h_flex()
                    .id("pick-session")
                    .h(px(if compact { 40. } else { 48. }))
                    .w_full()
                    .px_2p5()
                    .items_center()
                    .gap_2p5()
                    .border_1()
                    .border_color(if page.choosing {
                        p.system_blue
                    } else {
                        p.input_border
                    })
                    .rounded(px(9.))
                    .cursor_pointer()
                    .hover(move |e| e.bg(p.row_hover_bg))
                    .child(
                        div()
                            .size(px(28.))
                            .rounded(px(7.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(p.system_blue_soft_bg)
                            .child(
                                Icon::default()
                                    .path("icons/session-chat.svg")
                                    .size(px(15.))
                                    .text_color(accent),
                            ),
                    )
                    .child(div().flex_1().min_w_0().child(
                        if let Some(s) = page.selection.as_ref() {
                            v_flex()
                                .child(div().truncate().font_medium().ui_text(s.title.clone()))
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(px(type_scale::BADGE))
                                        .text_color(p.label_tertiary)
                                        .child(folder_name(&s.cwd)),
                                )
                                .into_any_element()
                        } else {
                            div()
                                .text_color(p.label_secondary)
                                .ui_text(format!("选择 {} 会话", page.provider.display_name()))
                                .into_any_element()
                        },
                    ))
                    .child(
                        Icon::new(LucideIcon::ChevronDown)
                            .size(px(16.))
                            .text_color(p.label_secondary),
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.schedule.choosing = !this.schedule.choosing;
                        this.schedule.search_revision += 1;
                        if this.schedule.choosing {
                            this.schedule
                                .search
                                .update(cx, |s, cx| s.set_value("", window, cx));
                            this.schedule.search.focus_handle(cx).focus(window, cx);
                        }
                        cx.notify();
                    })),
            );
        let heading = h_flex()
            .items_center()
            .gap_3()
            .flex_shrink_0()
            .child(
                div()
                    .size(px(if compact { 32. } else { 38. }))
                    .rounded(px(10.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(p.system_blue_soft_bg)
                    .child(
                        Icon::new(LucideIcon::CalendarPlus)
                            .size(px(21.))
                            .text_color(accent),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .font_semibold()
                    .text_size(px(20.))
                    .ui_text("新建任务"),
            )
            .child(
                div()
                    .id("close-editor")
                    .p_1()
                    .cursor_pointer()
                    .rounded(px(6.))
                    .hover(move |e| e.bg(p.secondary_fill))
                    .child(
                        Icon::new(IconName::Close)
                            .size(px(18.))
                            .text_color(p.label_secondary),
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.schedule.editing = false;
                        this.schedule.choosing = false;
                        cx.notify();
                    })),
            );
        let when = section()
            .child(label("执行时间"))
            .child(
                h_flex()
                    .gap_3()
                    .child(
                        div().flex_1().child(
                            Input::new(&page.date)
                                .prefix(Icon::new(LucideIcon::Calendar).size(px(16.))),
                        ),
                    )
                    .child(div().flex_1().child(
                        Input::new(&page.time).prefix(Icon::new(LucideIcon::Clock).size(px(16.))),
                    )),
            );
        let footer = h_flex()
            .flex_shrink_0()
            .items_center()
            .gap_2p5()
            .border_t_1()
            .border_color(p.hairline)
            .pt(px(gap))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(type_scale::CAPTION))
                    .text_color(p.system_red)
                    .child(page.error.clone()),
            )
            .child(
                div()
                    .id("cancel-schedule")
                    .cursor_pointer()
                    .rounded(px(7.))
                    .border_1()
                    .border_color(p.input_border)
                    .px_5()
                    .py_2()
                    .hover(move |e| e.bg(p.secondary_fill))
                    .ui_text("取消")
                    .on_click(cx.listener(|this, _, window, cx| {
                        let page = &mut this.schedule;
                        page.editing = false;
                        page.choosing = false;
                        page.selected_project = None;
                        page.selection = None;
                        page.error.clear();
                        page.prompt.update(cx, |s, cx| s.set_value("", window, cx));
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .id("save-job")
                    .cursor_pointer()
                    .rounded(px(7.))
                    .bg(p.accent_fill)
                    .text_color(rgb(0xffffff))
                    .font_semibold()
                    .px_4()
                    .py_2()
                    .hover(move |e| e.bg(p.accent_fill_hover))
                    .ui_text("创建任务")
                    .on_click(cx.listener(|this, _, window, cx| this.save_schedule(window, cx))),
            );
        let editor = v_flex()
            .relative()
            .w(px(570.))
            .h(px(modal_h))
            .p(px(pad))
            .gap(px(gap))
            .rounded(px(16.))
            .bg(p.modal_bg)
            .border_1()
            .border_color(p.modal_border)
            .shadow(p.modal_shadow())
            .occlude()
            .child(heading)
            .child(section().child(label("执行平台")).child(tabs))
            .child(picker)
            .child(when)
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .gap_1p5()
                    .child(label("任务需求"))
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .rounded(px(8.))
                            .bg(p.code_bg)
                            .border_1()
                            .border_color(p.input_border)
                            .overflow_hidden()
                            .child(
                                Textarea::new(&page.prompt)
                                    .h_full()
                                    .appearance(false)
                                    .bordered(false),
                            ),
                    ),
            )
            .child(footer)
            .when(page.choosing, |el| {
                el.child(
                    div()
                        .absolute()
                        .inset_0()
                        .id("dismiss-dropdown")
                        .occlude()
                        .on_click(cx.listener(|this, _, _, cx| this.close_picker_or_editor(cx))),
                )
                .child(
                    v_flex()
                        .absolute()
                        .top(px(if compact { 199. } else { 254. }))
                        .left(px(pad))
                        .right(px(pad))
                        .rounded(px(10.))
                        .border_1()
                        .border_color(p.input_border)
                        .bg(p.modal_bg)
                        .shadow(p.group_shadow())
                        .occlude()
                        .p_2()
                        .gap_2()
                        .child(
                            Input::new(&page.search)
                                .cleanable(true)
                                .prefix(Icon::new(IconName::Search).size(px(15.))),
                        )
                        .child(if !has_any_match {
                            div()
                                .p_4()
                                .text_color(p.label_secondary)
                                .ui_text(if page.message.is_empty() {
                                    "没有匹配的项目或会话".to_string()
                                } else {
                                    page.message.clone()
                                })
                                .into_any_element()
                        } else {
                            let list_h = if compact { 176. } else { 232. };
                            h_flex()
                                .w_full()
                                .h(px(list_h))
                                .gap_2()
                                .child(
                                    v_flex()
                                        .id(("projects", page.search_revision))
                                        .w(px(176.))
                                        .flex_shrink_0()
                                        .h_full()
                                        .pr_2()
                                        .gap(px(2.))
                                        .border_r_1()
                                        .border_color(p.hairline)
                                        .overflow_y_scroll()
                                        .children(project_rows),
                                )
                                .child(
                                    v_flex()
                                        .id(("sessions", page.search_revision))
                                        .flex_1()
                                        .min_w_0()
                                        .h_full()
                                        .gap(px(2.))
                                        .overflow_y_scroll()
                                        .children(session_rows),
                                )
                                .into_any_element()
                        }),
                )
            });
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .occlude()
            .bg(if p.is_dark {
                rgba(0x00000099)
            } else {
                rgba(0x121A2B91)
            })
            .text_size(px(type_scale::BODY))
            .text_color(p.label_primary)
            .child(editor)
    }
}

fn session_suffix(s: &Session) -> String {
    let start = s.id.char_indices().rev().nth(7).map_or(0, |(i, _)| i);
    s.id[start..].to_owned()
}

fn project_key(cwd: &str) -> String {
    cwd.trim_end_matches(['\\', '/']).to_ascii_lowercase()
}

fn folder_name(cwd: &str) -> String {
    let trimmed = cwd.trim_end_matches(['\\', '/']);
    std::path::Path::new(trimmed)
        .file_name()
        .and_then(|v| v.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(trimmed)
        .to_owned()
}

fn disambiguated_folder_name(cwd: &str) -> String {
    let trimmed = cwd.trim_end_matches(['\\', '/']);
    let path = std::path::Path::new(trimmed);
    let name = folder_name(trimmed);
    match path
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|v| v.to_str())
        .filter(|s| !s.is_empty())
    {
        Some(parent) => format!("{parent}/{name}"),
        None => name,
    }
}
