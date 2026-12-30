use crate::agy::{self, UsageStatus};
use crate::ui::app::*;
use std::collections::HashSet;
const AG: AgentProvider = AgentProvider::Agy;
pub(crate) struct Page {
    name: Entity<InputState>,
    checked: Option<Instant>,
    busy: bool,
    pending_refresh: bool,
    logging_in: HashSet<i64>,
    version: Option<Result<String, String>>,
    usage: HashMap<i64, UsageStatus>,
}
impl Page {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<CodeShiftApp>) -> Self {
        Self {
            name: cx.new(|cx| InputState::new(window, cx).placeholder("例如：工作账号")),
            checked: None,
            busy: false,
            pending_refresh: false,
            logging_in: HashSet::new(),
            version: None,
            usage: HashMap::new(),
        }
    }
}
impl CodeShiftApp {
    pub(crate) fn refresh_agy(&mut self, cx: &mut Context<Self>) {
        self.agy.checked = None;
        if self.agy.busy {
            self.agy.pending_refresh = true;
            return;
        }
        self.poll_agy(cx);
    }
    fn start_agy_login(&mut self, account: Account, window: &mut Window, cx: &mut Context<Self>) {
        if self.agy.logging_in.contains(&account.id) {
            return;
        }
        let child = (|| -> anyhow::Result<std::process::Child> {
            anyhow::ensure!(!quota::is_demo_mode(), "演示模式不启动客户端");
            if account.auth_json != "default" {
                anyhow::ensure!(
                    matches!(self.agy.version, Some(Ok(_))),
                    "需要 agy 1.5.22 或更新版本，请检查版本"
                );
            }
            agy::profile(&self.db.cli_root(), &account)?.login()
        })();
        let mut child = match child {
            Ok(c) => c,
            Err(e) => {
                window.push_notification(Notification::error(e.to_string()), cx);
                return;
            }
        };
        let id = account.id;
        self.agy.logging_in.insert(id);
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let _ = cx
                .background_executor()
                .spawn(async move { child.wait() })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.agy.logging_in.remove(&id);
                this.refresh_agy(cx);
                cx.notify();
            });
        })
        .detach();
    }
    pub(crate) fn poll_agy(&mut self, cx: &mut Context<Self>) {
        if self.agy.busy
            || self
                .agy
                .checked
                .is_some_and(|v| v.elapsed() < QUOTA_REFRESH_INTERVAL)
        {
            return;
        }
        self.agy.checked = Some(Instant::now());
        self.agy.busy = true;
        self.agy.pending_refresh = false;
        let accounts = self.accounts_for(AG).to_vec();
        let root = self.db.cli_root();
        cx.spawn(async move |weak, cx| {
            let v = cx
                .background_executor()
                .spawn(async move {
                    if quota::is_demo_mode() {
                        Ok("演示".to_string())
                    } else {
                        agy::inspect().map_err(|e| e.to_string())
                    }
                })
                .await;
            let ready = v.is_ok();
            let _ = weak.update(cx, |this, cx| {
                this.agy.version = Some(v);
                cx.notify()
            });
            if ready {
                for a in accounts {
                    let id = a.id;
                    let dir = root.clone();
                    let usage = cx
                        .background_executor()
                        .spawn(async move {
                            if quota::is_demo_mode() {
                                return UsageStatus::Ready(vec![
                                    QuotaWindow {
                                        label: "Gemini".into(),
                                        remaining_pct: 82,
                                        reset_at: None,
                                    },
                                    QuotaWindow {
                                        label: "Claude".into(),
                                        remaining_pct: 39,
                                        reset_at: None,
                                    },
                                ]);
                            }
                            match agy::profile(&dir, &a) {
                                Ok(p) => p.usage(),
                                Err(e) => UsageStatus::Error(e.to_string()),
                            }
                        })
                        .await;
                    let _ = weak.update(cx, |this, cx| {
                        this.agy.usage.insert(id, usage);
                        cx.notify()
                    });
                }
            }
            let _ = weak.update(cx, |this, cx| {
                this.agy.busy = false;
                if this.agy.pending_refresh {
                    this.agy.pending_refresh = false;
                    this.agy.checked = None;
                    this.poll_agy(cx);
                }
                cx.notify()
            });
        })
        .detach();
    }
    fn save_agy(
        &mut self,
        name: String,
        key: String,
        id: Option<i64>,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        anyhow::ensure!(!name.trim().is_empty(), "请填写账号名称");
        anyhow::ensure!(
            !self
                .accounts_for(AG)
                .iter()
                .any(|a| Some(a.id) != id && a.name.eq_ignore_ascii_case(name.trim())),
            "已有同名账号"
        );
        let draft = AccountDraft {
            name,
            auth_json: key,
            notes: String::new(),
        };
        let a = if let Some(id) = id {
            self.db.update_account(id, &draft)?
        } else {
            self.db.create_account("agy", &draft)?
        };
        if id.is_none() {
            self.db.set_setting("agy_selected", &a.id.to_string())?;
        }
        self.reload(cx);
        self.refresh_agy(cx);
        Ok(())
    }
    pub(crate) fn agy_dialog(
        &mut self,
        id: Option<i64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let p = self.palette();
        let entity = cx.entity();
        let input = self.agy.name.clone();
        let current = self.accounts_for(AG).iter().find(|a| Some(a.id) == id);
        let key = current.map(|a| a.auth_json.clone()).unwrap_or_else(|| {
            format!(
                "{:032x}",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos()
            )
        });
        input.update(cx, |s, cx| {
            s.set_value(
                current.map(|a| a.name.clone()).unwrap_or_default(),
                window,
                cx,
            )
        });
        window.open_dialog(cx,move|d,_,_|{
 let e=entity.clone();let name=input.clone();let key=key.clone();
 d.w(px(470.)).centered().overlay_closable(false).close_button(false).p_0().bg(p.modal_bg).rounded(px(14.)).shadow(p.modal_shadow()).child(
 v_flex().gap_4().p_5().text_size(px(type_scale::BODY)).text_color(p.label_primary)
 .child(h_flex().gap_3().items_center().child(render_agent_soft_badge(AG,34.,21.,&p)).child(div().font_semibold().text_size(px(18.)).ui_text(if id.is_some(){"编辑账号"}else{"添加 Antigravity 账号"})))
 .child(v_flex().gap_2().child(div().font_semibold().ui_text("账号名称")).child(Input::new(&input)))
 .child(div().text_color(p.label_secondary).ui_text(if id.is_some(){"修改名称不会改变登录环境和已有会话。"}else{"保存后，点击账号行中的「去登录」即可完成 Google 授权。新账号使用独立目录，不会影响本机默认登录。"}))
 .child(h_flex().justify_end().items_center().gap_4()
 .child(div().id("ag-cancel").cursor_pointer().ui_text("取消").on_click(|_,w,cx|w.close_dialog(cx)))
 .child(div().id("ag-save").px_4().py_2().rounded(px(8.)).cursor_pointer().bg(p.accent_fill).text_color(rgb(0xffffff)).ui_text("保存账号").on_click(move|_,w,cx|{
 let value=name.read(cx).value().to_string();match e.update(cx,|this,cx|this.save_agy(value,key.clone(),id,cx)){Ok(_)=>w.close_dialog(cx),Err(err)=>w.push_notification(Notification::error(err.to_string()),cx)}
 }))))
 });
    }
    pub(crate) fn render_agy(&self, pane_width: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette();
        let all_accounts = self.accounts_for(AG);
        let filtered = self.filtered_accounts(AG);
        let has_filter_or_query =
            !self.search_query.trim().is_empty() || self.filter != AccountFilter::All;
        let (all_count, primary_count, secondary_count) = self.mode_counts(AG);
        let (primary_label, secondary_label) = AG.filter_labels();

        let wide = pane_width >= 1040.;
        let quota_width = if wide {
            (pane_width * 0.44).round()
        } else {
            (pane_width * 0.27).round().max(210.)
        };
        let search_width = (pane_width * 0.32).clamp(196., 380.);

        let seg_all =
            self.render_filter_pill("agy-filter-all", "全部", all_count, AccountFilter::All, cx);
        let seg_primary = self.render_filter_pill(
            "agy-filter-primary",
            primary_label,
            primary_count,
            AccountFilter::Primary,
            cx,
        );
        let seg_secondary = self.render_filter_pill(
            "agy-filter-secondary",
            secondary_label,
            secondary_count,
            AccountFilter::Secondary,
            cx,
        );

        let selected = self
            .db
            .get_setting("agy_selected")
            .and_then(|s| s.parse::<i64>().ok())
            .filter(|id| all_accounts.iter().any(|a| a.id == *id))
            .or_else(|| all_accounts.first().map(|a| a.id));

        let now_ts = Utc::now().timestamp();
        let mut account_rows: Vec<AnyElement> = Vec::with_capacity(filtered.len());

        for (idx, a) in filtered.into_iter().enumerate() {
            let id = a.id;
            let active = Some(id) == selected;
            let is_default = a.auth_json == "default";
            let edit = a.clone();
            let launch_acc = a.clone();
            let login_acc = a.clone();
            let is_logging_in = self.agy.logging_in.contains(&id);

            let (tier_label, tier_bg, tier_fg) = if is_default {
                ("本机", p.system_teal_soft_bg, p.system_teal_text)
            } else {
                ("独立", p.system_blue_soft_bg, p.system_blue_soft_text)
            };
            let initial = a
                .name
                .chars()
                .next()
                .unwrap_or('A')
                .to_uppercase()
                .to_string();

            let mut usage = v_flex()
                .gap_1()
                .w(px(quota_width))
                .flex_shrink_0()
                .text_size(px(type_scale::CAPTION))
                .text_color(p.label_secondary);

            match self.agy.usage.get(&id) {
                Some(UsageStatus::Ready(windows)) if matches!(self.agy.version, Some(Ok(_))) => {
                    let track_w = (quota_width - 178.).clamp(48., 116.);
                    for w in windows {
                        let pct = w.remaining_pct.min(100);
                        let (bar_color, pct_color) = match pct {
                            50.. => (p.system_green, p.system_green_soft_text),
                            20..=49 if p.is_dark => (rgb(0xFACC15).into(), rgb(0xFDE047).into()),
                            20..=49 => (rgb(0xEABF00).into(), rgb(0x826600).into()),
                            _ => (p.system_red, p.system_red),
                        };
                        let fill_w = if pct == 0 {
                            0.0
                        } else {
                            (track_w * pct as f32 / 100.0).max(4.0)
                        };
                        usage = usage.child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .child(
                                    div()
                                        .w(px(74.))
                                        .flex_shrink_0()
                                        .truncate()
                                        .font_medium()
                                        .text_color(p.label_tertiary)
                                        .child(w.label.clone()),
                                )
                                .child(
                                    div()
                                        .w(px(track_w))
                                        .flex_shrink_0()
                                        .h(px(5.))
                                        .bg(p.progress_track)
                                        .rounded_full()
                                        .overflow_hidden()
                                        .child(
                                            div()
                                                .h_full()
                                                .rounded_full()
                                                .bg(bar_color)
                                                .w(px(fill_w)),
                                        ),
                                )
                                .child(
                                    div()
                                        .w(px(34.))
                                        .flex_shrink_0()
                                        .font_semibold()
                                        .text_color(pct_color)
                                        .child(format!("{pct}%")),
                                )
                                .child(
                                    div()
                                        .w(px(44.))
                                        .flex_shrink_0()
                                        .text_color(p.label_tertiary)
                                        .child(w.reset_hint(now_ts).unwrap_or_default()),
                                ),
                        );
                    }
                }
                Some(UsageStatus::NotSignedIn) => {
                    if is_logging_in {
                        usage = usage.child(
                            h_flex().items_center().gap_2().child(
                                div()
                                    .px_2p5()
                                    .py(px(4.))
                                    .rounded(px(6.))
                                    .bg(p.system_blue_soft_bg)
                                    .text_color(p.system_blue_soft_text)
                                    .font_medium()
                                    .ui_text("请在终端完成登录…"),
                            ),
                        );
                    } else {
                        usage = usage.child(
                            h_flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .px_2()
                                        .py(px(3.))
                                        .rounded(px(6.))
                                        .bg(p.system_orange_soft_bg)
                                        .text_color(p.system_orange_text)
                                        .font_medium()
                                        .ui_text("尚未登录"),
                                )
                                .child(
                                    h_flex()
                                        .id(("ag-login", idx))
                                        .cursor_pointer()
                                        .px(px(10.))
                                        .h(px(26.))
                                        .items_center()
                                        .rounded(px(6.))
                                        .bg(p.system_blue_soft_bg)
                                        .hover(move |s| s.bg(p.system_blue_soft_hover))
                                        .text_color(p.system_blue_soft_text)
                                        .font_medium()
                                        .ui_text("去登录")
                                        .on_click(cx.listener(move |this, _, w, cx| {
                                            this.start_agy_login(login_acc.clone(), w, cx)
                                        })),
                                ),
                        );
                    }
                }
                Some(UsageStatus::Error(e)) => {
                    usage = usage.child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(div().flex_1().min_w_0().truncate().child(e.clone()))
                            .child(
                                div()
                                    .id(("ag-retry", idx))
                                    .cursor_pointer()
                                    .text_color(p.system_blue_soft_text)
                                    .ui_text("重试")
                                    .on_click(cx.listener(|this, _, _, cx| this.refresh_agy(cx))),
                            ),
                    )
                }
                _ => {
                    usage = usage.child(
                        div()
                            .text_color(p.label_tertiary)
                            .ui_text(if self.agy.busy {
                                "正在查询…"
                            } else {
                                "暂无额度数据"
                            }),
                    )
                }
            }

            let row = v_flex()
                .w_full()
                .when(idx > 0, |el| {
                    el.child(div().mx_4().h(px(1.)).bg(p.hairline))
                })
                .child(
                    h_flex()
                        .id(ElementId::Name(format!("agy-row-{id}").into()))
                        .w_full()
                        .px_4()
                        .py(px(if pane_width < 800. { 10. } else { 16. }))
                        .min_h(px(86.))
                        .items_center()
                        .justify_between()
                        .gap_4()
                        .when(pane_width >= 800., |row| {
                            row.child(
                                div()
                                    .size(px(38.))
                                    .flex_shrink_0()
                                    .rounded_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(16.))
                                    .font_semibold()
                                    .bg(tier_bg)
                                    .text_color(tier_fg)
                                    .child(initial),
                            )
                        })
                        .when(active, |el| el.bg(p.row_active_bg))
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
                                                .ui_text(a.name.clone()),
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
                                                .ui_text(tier_label),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_size(px(type_scale::BODY))
                                        .text_color(p.label_secondary)
                                        .truncate()
                                        .ui_text(if is_default {
                                            "本机默认登录"
                                        } else {
                                            "独立登录环境"
                                        }),
                                ),
                        )
                        .child(usage)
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
                                        .child(if active {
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
                                                .child(
                                                    div()
                                                        .size(px(6.))
                                                        .rounded_full()
                                                        .bg(p.system_green),
                                                )
                                                .ui_text("使用中")
                                                .into_any_element()
                                        } else {
                                            div()
                                                .id(("ag-select", idx))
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
                                                .text_color(p.system_blue_soft_text)
                                                .hover(move |s| s.bg(p.system_blue_soft_hover))
                                                .active(|s| s.opacity(0.78))
                                                .ui_text("切换")
                                                .on_click(cx.listener(move |this, _, w, cx| {
                                                    if let Err(e) = this
                                                        .db
                                                        .set_setting("agy_selected", &id.to_string())
                                                    {
                                                        w.push_notification(
                                                            Notification::error(e.to_string()),
                                                            cx,
                                                        )
                                                    }
                                                    cx.notify()
                                                }))
                                                .into_any_element()
                                        }),
                                )
                                .child(div().mx_0p5().w(px(1.)).h(px(14.)).bg(p.hairline))
                                .child(
                                    div()
                                        .id(("ag-launch-row", idx))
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
                                        .child(Icon::default().path("icons/cli.svg").size(px(15.)))
                                        .on_click(cx.listener(move |this, _, w, cx| {
                                            let result = (|| -> anyhow::Result<()> {
                                                anyhow::ensure!(
                                                    !quota::is_demo_mode(),
                                                    "演示模式不启动客户端"
                                                );
                                                if launch_acc.auth_json != "default" {
                                                    anyhow::ensure!(
                                                        matches!(this.agy.version, Some(Ok(_))),
                                                        "需要 agy 1.5.22 或更新版本，请检查版本"
                                                    );
                                                }
                                                agy::profile(&this.db.cli_root(), &launch_acc)?
                                                    .launch()
                                            })();
                                            if let Err(e) = result {
                                                w.push_notification(
                                                    Notification::error(e.to_string()),
                                                    cx,
                                                )
                                            }
                                        })),
                                )
                                .child(
                                    div()
                                        .id(("ag-edit", idx))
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
                                        .on_click(cx.listener(move |this, _, w, cx| {
                                            this.agy_dialog(Some(id), w, cx)
                                        })),
                                )
                                .child(
                                    div()
                                        .id(("ag-del", idx))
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
                                        .on_click(cx.listener(move |this, _, w, cx| {
                                            this.open_delete_account_confirm(
                                                AG,
                                                edit.clone(),
                                                w,
                                                cx,
                                            )
                                        })),
                                ),
                        ),
                )
                .into_any_element();

            account_rows.push(row);
        }

        let version_error = match &self.agy.version {
            Some(Err(e)) => Some(e.clone()),
            _ => None,
        };

        v_flex()
            .w_full()
            .px_7()
            .pt_4()
            .pb_6()
            .gap_5()
            // Page Header matching Codex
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
                            .child(render_agent_solid_badge(AG, 34., 19., &p))
                            .child(
                                div()
                                    .text_size(px(type_scale::PAGE_TITLE))
                                    .font_bold()
                                    .text_color(p.label_primary)
                                    .child(AG.display_name()),
                            ),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2p5()
                            .when(!all_accounts.iter().any(|a| a.auth_json == "default"), |el| {
                                el.child(
                                    div()
                                        .id("ag-local")
                                        .px_3()
                                        .h(px(36.))
                                        .flex()
                                        .items_center()
                                        .rounded(px(8.))
                                        .cursor_pointer()
                                        .bg(p.group_bg)
                                        .border_1()
                                        .border_color(p.group_border)
                                        .text_size(px(type_scale::BODY))
                                        .font_medium()
                                        .text_color(p.system_blue_soft_text)
                                        .hover(move |s| s.bg(p.secondary_fill))
                                        .ui_text("关联本机 agy")
                                        .on_click(cx.listener(|this, _, w, cx| {
                                            if let Err(e) = this.save_agy(
                                                "本机 agy".into(),
                                                "default".into(),
                                                None,
                                                cx,
                                            ) {
                                                w.push_notification(
                                                    Notification::error(e.to_string()),
                                                    cx,
                                                )
                                            }
                                        })),
                                )
                            })
                            .child(
                                h_flex()
                                    .id("ag-refresh")
                                    .cursor_pointer()
                                    .size(px(36.))
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(8.))
                                    .bg(p.group_bg)
                                    .border_1()
                                    .border_color(p.group_border)
                                    .text_color(p.label_secondary)
                                    .hover(move |s| {
                                        s.bg(p.secondary_fill).text_color(p.label_primary)
                                    })
                                    .active(|s| s.opacity(0.8))
                                    .child(Icon::new(LucideIcon::RefreshCw).size(px(15.)))
                                    .on_click(cx.listener(|this, _, _, cx| this.refresh_agy(cx))),
                            )
                            .child(
                                h_flex()
                                    .id("ag-new")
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
                                    .on_click(cx.listener(|this, _, w, cx| {
                                        this.agy_dialog(None, w, cx)
                                    })),
                            ),
                    ),
            )
            // Search + Segmented Filter + Inset Grouped Table (matching Codex)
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
                            .child(render_agent_soft_badge(AG, 48., 24., &p))
                            .child(
                                div()
                                    .text_size(px(type_scale::BODY))
                                    .font_semibold()
                                    .text_color(p.label_primary)
                                    .ui_text(if has_filter_or_query {
                                        "无匹配账号"
                                    } else {
                                        "暂无 Antigravity 账号"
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
                                    .child(
                                        div()
                                            .w(px(quota_width))
                                            .flex_shrink_0()
                                            .ui_text("剩余额度 / 重置时间"),
                                    )
                                    .child(div().w(px(191.)).pl_5().ui_text("操作")),
                            )
                            .children(account_rows)
                            .into_any_element()
                    }),
            )
            .when_some(version_error, |el, msg| {
                el.child(
                    div()
                        .text_size(px(type_scale::CAPTION))
                        .text_color(p.system_orange_text)
                        .ui_text(msg),
                )
            })
    }
}
