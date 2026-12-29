use crate::ui::app::*;
use crate::agy;
const AG: AgentProvider = AgentProvider::Agy;
pub(crate) struct Page {
    name: Entity<InputState>,
    checked: Option<Instant>,
    busy: bool,
    version: Option<Result<String, String>>,
    usage: HashMap<i64, Result<Vec<QuotaWindow>, String>>,
}
impl Page {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<CodeShiftApp>) -> Self {
        Self {
            name: cx.new(|cx| InputState::new(window, cx).placeholder("例如：工作账号")),
            checked: None,
            busy: false,
            version: None,
            usage: HashMap::new(),
        }
    }
}
impl CodeShiftApp {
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
                                return Ok(vec![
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
                            agy::profile(&dir, &a)
                                .and_then(|p| p.usage())
                                .map_err(|e| e.to_string())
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
        self.agy.checked = None;
        self.poll_agy(cx);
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
 .child(div().text_color(p.label_secondary).ui_text(if id.is_some(){"修改名称不会改变登录环境和已有会话。"}else{"保存后，点击「启动所选账号」并在 agy 中完成 Google 登录。新账号使用独立目录，不会更改本机默认登录。"}))
 .child(h_flex().justify_end().items_center().gap_4()
 .child(div().id("ag-cancel").cursor_pointer().ui_text("取消").on_click(|_,w,cx|w.close_dialog(cx)))
 .child(div().id("ag-save").px_4().py_2().rounded(px(8.)).cursor_pointer().bg(p.accent_fill).text_color(rgb(0xffffff)).ui_text("保存账号").on_click(move|_,w,cx|{
 let value=name.read(cx).value().to_string();match e.update(cx,|this,cx|this.save_agy(value,key.clone(),id,cx)){Ok(_)=>w.close_dialog(cx),Err(err)=>w.push_notification(Notification::error(err.to_string()),cx)}
 }))))
 });
    }
    pub(crate) fn render_agy(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette();
        let accounts = self.accounts_for(AG);
        let selected = self
            .db
            .get_setting("agy_selected")
            .and_then(|s| s.parse::<i64>().ok())
            .filter(|id| accounts.iter().any(|a| a.id == *id))
            .or_else(|| accounts.first().map(|a| a.id));
        let status = match &self.agy.version {
            Some(Ok(v)) => format!("agy {v}   ·   每分钟更新额度"),
            Some(Err(e)) => e.clone(),
            None => "正在检查 agy…".to_owned(),
        };
        let mut list = v_flex()
            .rounded(px(13.))
            .bg(p.group_bg)
            .border_1()
            .border_color(p.group_border)
            .overflow_hidden();
        if accounts.is_empty() {
            list = list.child(
                v_flex()
                    .items_center()
                    .py_8()
                    .gap_3()
                    .child(render_agent_soft_badge(AG, 52., 30., &p))
                    .child(
                        div()
                            .font_semibold()
                            .text_size(px(16.))
                            .ui_text("从已有登录开始，或添加独立账号"),
                    )
                    .child(
                        div()
                            .text_color(p.label_secondary)
                            .ui_text("本机环境沿用默认 agy 登录，独立账号分别保存配置和会话。"),
                    ),
            )
        }
        for (idx, a) in accounts.iter().enumerate() {
            let id = a.id;
            let active = Some(id) == selected;
            let edit = a.clone();

            let mut usage = v_flex()
                .gap_1()
                .w(px(252.))
                .text_size(px(type_scale::CAPTION))
                .text_color(p.label_secondary);
            match self.agy.usage.get(&id) {
                Some(Ok(windows)) if matches!(self.agy.version, Some(Ok(_))) => {
                    for w in windows {
                        let color = match w.remaining_pct {
                            50.. => p.system_green,
                            20.. => rgb(0xeabf00).into(),
                            _ => p.system_red,
                        };
                        usage = usage.child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .child(div().flex_1().min_w_0().truncate().child(w.label.clone()))
                                .child(
                                    div()
                                        .w(px(52.))
                                        .h(px(5.))
                                        .bg(p.progress_track)
                                        .rounded_full()
                                        .child(
                                            div()
                                                .h_full()
                                                .rounded_full()
                                                .bg(color)
                                                .w(px(0.52 * w.remaining_pct as f32)),
                                        ),
                                )
                                .child(div().w(px(34.)).child(format!("{}%", w.remaining_pct)))
                                .child(div().w(px(46.)).child(
                                    w.reset_hint(Utc::now().timestamp()).unwrap_or_default(),
                                )),
                        );
                    }
                }
                Some(Err(e)) => usage = usage.child(div().truncate().child(e.clone())),
                _ => {
                    usage = usage.ui_text(if self.agy.busy {
                        "正在查询…"
                    } else {
                        "暂无额度数据"
                    })
                }
            }
            let button = |key: &'static str| {
                h_flex()
                    .id((key, idx))
                    .px_2()
                    .h(px(31.))
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .rounded(px(7.))
                    .text_color(p.label_secondary)
                    .hover(move |s| s.bg(p.secondary_fill))
            };
            list = list.child(
                h_flex()
                    .min_h(px(82.))
                    .py_3()
                    .px_4()
                    .gap_2()
                    .items_center()
                    .when(idx > 0, |e| e.border_t_1().border_color(p.hairline))
                    .child(render_agent_soft_badge(AG, 34., 20., &p))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(div().font_semibold().truncate().ui_text(a.name.clone()))
                            .child(div().text_size(px(type_scale::CAPTION)).text_color(p.label_secondary).ui_text(
                                if a.auth_json == "default" {
                                    "本机默认登录"
                                } else {
                                    "独立登录环境"
                                },
                            )),
                    )
                    .child(usage)
                    .child(
                        button("ag-select")
                            .text_color(if active {
                                p.system_green_soft_text
                            } else {
                                p.label_primary
                            })
                            .ui_text(if active { "已选用" } else { "切换" })
                            .on_click(cx.listener(move |this, _, w, cx| {
                                if let Err(e) = this.db.set_setting("agy_selected", &id.to_string())
                                {
                                    w.push_notification(Notification::error(e.to_string()), cx)
                                }
                                cx.notify()
                            })),
                    )
                    .child(
                        button("ag-bind")
                            .bg(p.system_blue_soft_bg)
                            .text_color(p.system_blue_soft_text)
                            .ui_text("绑定命令")
                            .on_click(cx.listener(move |this, _, w, cx| {
                                if this.cli.busy {
                                    return;
                                }
                                this.cli.agent = AG;
                                this.set_page(NavPage::Cli, cx);
                                this.edit_cli(None, w, cx);
                                this.cli.selected = Some(id);
                                cx.notify()
                            })),
                    )
                    .child(
                        button("ag-edit")
                            .child(Icon::new(LucideIcon::Pencil).size(px(15.)))
                            .on_click(
                                cx.listener(move |this, _, w, cx| this.agy_dialog(Some(id), w, cx)),
                            ),
                    )
                    .child(
                        button("ag-del")
                            .child(Icon::new(LucideIcon::Trash).size(px(15.)))
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.open_delete_account_confirm(AG, edit.clone(), w, cx)
                            })),
                    ),
            );
        }
        v_flex()
            .px_7()
            .pt_4()
            .pb_6()
            .gap_5()
            .text_size(px(type_scale::BODY))
            .text_color(p.label_primary)
            .child(
                h_flex()
                    .gap_3()
                    .items_center()
                    .child(render_agent_soft_badge(AG, 38., 24., &p))
                    .child(
                        div()
                            .flex_1()
                            .font_bold()
                            .text_size(px(type_scale::PAGE_TITLE))
                            .child("Antigravity"),
                    )
                    .when(!accounts.iter().any(|a| a.auth_json == "default"), |el| {
                        el.child(
                            div()
                                .id("ag-local")
                                .cursor_pointer()
                                .text_color(p.system_blue_soft_text)
                                .ui_text("关联本机 agy")
                                .on_click(cx.listener(|this, _, w, cx| {
                                    if let Err(e) =
                                        this.save_agy("本机 agy".into(), "default".into(), None, cx)
                                    {
                                        w.push_notification(Notification::error(e.to_string()), cx)
                                    }
                                })),
                        )
                    })
                    .child(
                        h_flex()
                            .id("ag-new")
                            .cursor_pointer()
                            .bg(p.accent_fill)
                            .hover(move |s| s.bg(p.accent_fill_hover))
                            .px_4()
                            .h(px(36.))
                            .items_center()
                            .gap_2()
                            .rounded(px(8.))
                            .text_color(rgb(0xffffff))
                            .child(Icon::new(IconName::Plus).size(px(15.)))
                            .ui_text("添加账号")
                            .on_click(cx.listener(|this, _, w, cx| this.agy_dialog(None, w, cx))),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(div().flex_1().text_color(p.label_secondary).child(status))
                    .when_some(
                        accounts.iter().find(|a| Some(a.id) == selected).cloned(),
                        |e, launch| {
                            e.child(
                                h_flex()
                                    .id("ag-launch")
                                    .cursor_pointer()
                                    .px_3()
                                    .h(px(32.))
                                    .gap_2()
                                    .items_center()
                                    .rounded(px(8.))
                                    .bg(p.system_blue_soft_bg)
                                    .text_color(p.system_blue_soft_text)
                                    .child(Icon::default().path("icons/cli.svg").size(px(16.)))
                                    .ui_text("启动所选账号")
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        let result = (|| -> anyhow::Result<()> {
                                            anyhow::ensure!(
                                                !quota::is_demo_mode(),
                                                "演示模式不启动客户端"
                                            );
                                            if launch.auth_json != "default" {
                                                anyhow::ensure!(
                                                    matches!(this.agy.version, Some(Ok(_))),
                                                    "需要 agy 1.5.22 或更新版本，请检查版本"
                                                );
                                            }
                                            agy::profile(&this.db.cli_root(), &launch)?.launch()
                                        })();
                                        if let Err(e) = result {
                                            w.push_notification(
                                                Notification::error(e.to_string()),
                                                cx,
                                            )
                                        }
                                    })),
                            )
                        },
                    )
                    .child(
                        div()
                            .id("ag-alias")
                            .cursor_pointer()
                            .text_color(p.system_blue_soft_text)
                            .ui_text("管理 CLI 命令")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.cli.agent = AG;
                                this.set_page(NavPage::Cli, cx)
                            })),
                    ),
            )
            .child(list)
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .text_size(px(type_scale::CAPTION))
                    .text_color(p.label_secondary)
                    .child(Icon::new(LucideIcon::ShieldCheck).size(px(15.)))
                    .ui_text("切换只影响应用内的启动选择。已打开的终端与绑定命令保持原账号。"),
            )
    }
}
