use crate::ui::app::*;
use crate::cli::{self, CommandBinding};

pub(crate) struct Page {
    pub(crate) agent: AgentProvider,
    input: Entity<InputState>,
    _input_sub: Subscription,
    pub(crate) commands: Vec<CommandBinding>,
    editing: bool,
    old: Option<String>,
    pub(crate) selected: Option<i64>,
    deleting: Option<String>,
    pub(crate) busy: bool,
    error: String,
    notice: String,
}
impl Page {
    pub(crate) fn new(
        db: &Database,
        window: &mut Window,
        cx: &mut Context<CodeShiftApp>,
    ) -> Self {
        let mut error = String::new();
        let commands = cli::list(&db.cli_root()).unwrap_or_else(|e| {
            error = e.to_string();
            Vec::new()
        });
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("例如 work、cx1"));
        let _input_sub = cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.cli.error.clear();
                cx.notify();
            }
        });
        Self {
            input,
            _input_sub,
            commands,
            agent: AgentProvider::Codex,
            editing: false,
            old: None,
            selected: None,
            deleting: None,
            busy: false,
            error,
            notice: String::new(),
        }
    }
}

impl CodeShiftApp {
    fn cli_input_validation(&self, cx: &Context<Self>) -> (bool, Option<&'static str>) {
        let raw = self.cli.input.read(cx).value();
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return (false, None);
        }
        let normalized = trimmed.to_ascii_lowercase();
        if let Err(msg) = cli::validate_name(&normalized) {
            return (false, Some(msg));
        }
        let is_same_as_old = self
            .cli
            .old
            .as_deref()
            .is_some_and(|old| old.eq_ignore_ascii_case(&normalized));
        if !is_same_as_old
            && self
                .cli
                .commands
                .iter()
                .any(|c| c.name.eq_ignore_ascii_case(&normalized))
        {
            return (false, Some("命令名称已存在"));
        }
        (self.cli.selected.is_some(), None)
    }

    pub(crate) fn edit_cli(
        &mut self,
        entry: Option<(String, i64)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.cli.busy || (entry.is_none() && self.accounts_for(self.cli.agent).is_empty()) {
            return;
        }
        let next = (1..)
            .map(|n| format!("{}-{n}", self.cli.agent.id()))
            .find(|s| !self.cli.commands.iter().any(|c| c.name.eq_ignore_ascii_case(s)))
            .unwrap();
        self.cli.selected = entry
            .as_ref()
            .map(|e| e.1)
            .or_else(|| {
                if self.cli.agent != AgentProvider::Agy {
                    return None;
                }
                let id = self.db.get_setting("agy_selected")?.parse::<i64>().ok()?;
                self.accounts_for(AgentProvider::Agy)
                    .iter()
                    .find(|a| a.id == id)
                    .map(|a| a.id)
            })
            .or_else(|| {
                self.accounts_for(self.cli.agent)
                    .iter()
                    .find(|a| !self.cli.commands.iter().any(|c| c.account_id == a.id))
                    .or_else(|| self.accounts_for(self.cli.agent).first())
                    .map(|a| a.id)
            });
        self.cli.old = entry.map(|e| e.0);
        let value = self.cli.old.clone().unwrap_or(next);
        self.cli
            .input
            .update(cx, |s, cx| s.set_value(value, window, cx));
        self.cli.editing = true;
        self.cli.input.focus_handle(cx).focus(window, cx);
        self.cli.deleting = None;
        self.cli.error.clear();
        self.cli.notice.clear();
        cx.notify();
    }
    pub(crate) fn close_cli(&mut self, cx: &mut Context<Self>) {
        if self.cli.busy {
            return;
        }
        self.cli.editing = false;
        self.cli.deleting = None;
        self.cli.error.clear();
        cx.notify();
    }
    fn save_cli(&mut self, delete: bool, cx: &mut Context<Self>) {
        if self.cli.busy {
            return;
        }
        let name = if delete {
            let Some(n) = self.cli.deleting.clone() else {
                return;
            };
            n
        } else {
            let (can_save, err) = self.cli_input_validation(cx);
            if !can_save {
                if let Some(msg) = err {
                    self.cli.error = msg.to_string();
                    cx.notify();
                }
                return;
            }
            self.cli.input.read(cx).value().trim().to_ascii_lowercase()
        };
        let selected = self
            .accounts_for(self.cli.agent)
            .iter()
            .find(|a| Some(a.id) == self.cli.selected)
            .cloned();
        let old = self.cli.old.clone();
        let root = self.db.cli_root();
        self.cli.busy = true;
        self.cli.error.clear();
        self.cli.notice.clear();
        cx.notify();
        let label = name.clone();
        cx.spawn(async move |weak, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    if delete {
                        cli::remove(&root, &name)
                    } else if let Some(a) = selected {
                        cli::save(&root, old.as_deref(), &name, &a)
                    } else {
                        anyhow::bail!("请先选择账号")
                    }
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.cli.busy = false;
                match result {
                    Ok(()) => {
                        this.close_cli(cx);
                        this.cli.notice = if delete {
                            format!("已删除 {label}")
                        } else {
                            format!("已保存 {label}，请重新打开终端后使用")
                        };
                    }
                    Err(e) => this.cli.error = e.to_string(),
                }
                match cli::list(&this.db.cli_root()) {
                    Ok(v) => this.cli.commands = v,
                    Err(e) => this.cli.error = e.to_string(),
                }
                cx.notify();
            });
        })
        .detach()
    }
    pub(crate) fn cli_modal_open(&self) -> bool {
        self.cli.editing || self.cli.deleting.is_some()
    }
    pub(crate) fn cli_modal(&self, height: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let page = &self.cli;
        let p = self.palette();
        let accounts = self.accounts_for(self.cli.agent);
        let mono = cx.theme().mono_font_family.clone();
        let deleting = page.deleting.is_some();
        let title = if deleting {
            "删除命令"
        } else if page.old.is_some() {
            "编辑命令"
        } else {
            "新建命令"
        };
        let mut sheet = v_flex()
            .w(px(if deleting { 448. } else { 560. }))
            .max_w_full()
            .bg(p.modal_bg)
            .border_1()
            .border_color(p.modal_border)
            .shadow(p.modal_shadow())
            .rounded(px(14.))
            .overflow_hidden()
            .occlude()
            .child(
                h_flex()
                    .px_5()
                    .py_4()
                    .gap_3()
                    .items_center()
                    .border_b_1()
                    .border_color(p.hairline)
                    .child(
                        div()
                            .size(px(32.))
                            .rounded(px(9.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(if deleting {
                                p.secondary_fill
                            } else {
                                p.system_blue_soft_bg
                            })
                            .child(
                                if deleting {
                                    Icon::new(LucideIcon::Trash).text_color(p.system_red)
                                } else {
                                    Icon::default()
                                        .path("icons/cli.svg")
                                        .text_color(p.system_blue_soft_text)
                                }
                                .size(px(19.)),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .font_semibold()
                            .text_size(px(18.))
                            .ui_text(title),
                    )
                    .child(
                        div()
                            .id("cli-close")
                            .size(px(28.))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .text_color(p.label_secondary)
                            .hover(move |s| s.bg(p.secondary_fill))
                            .child(Icon::new(IconName::Close).size(px(15.)))
                            .on_click(cx.listener(|this, _, _, cx| this.close_cli(cx))),
                    ),
            );
        if let Some(name) = &page.deleting {
            let account = page
                .commands
                .iter()
                .find(|c| &c.name == name)
                .and_then(|c| accounts.iter().find(|a| a.id == c.account_id));
            sheet = sheet.child(
                v_flex()
                    .p_5()
                    .gap_3()
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_semibold()
                            .ui_text(format!("确认删除 {name}？")),
                    )
                    .when_some(account, |e, a| {
                        e.child(
                            h_flex()
                                .bg(p.code_bg)
                                .rounded(px(9.))
                                .p_3()
                                .child(account_info(a, &p)),
                        )
                    })
                    .child(
                        div()
                            .text_color(p.label_secondary)
                            .ui_text("删除后将无法再用此命令启动客户端。账号和历史会话会保留。"),
                    ),
            );
        } else {
            let mut choices = v_flex()
                .max_h(px((height - 370.).clamp(92., 240.)))
                .overflow_y_scrollbar();
            for (idx, a) in accounts.iter().enumerate() {
                let id = a.id;
                let active = page.selected == Some(id);
                choices = choices.child(
                    h_flex()
                        .id(("cli-choice", id as usize))
                        .h(px(60.))
                        .flex_shrink_0()
                        .px_4()
                        .gap_3()
                        .items_center()
                        .cursor_pointer()
                        .when(idx > 0, |e| e.border_t_1().border_color(p.hairline))
                        .when(active, |e| e.bg(p.system_blue_soft_bg))
                        .when(!active, |e| e.hover(move |s| s.bg(p.row_hover_bg)))
                        .child(account_info(a, &p))
                        .child(
                            div()
                                .size(px(18.))
                                .rounded_full()
                                .flex_shrink_0()
                                .border_1()
                                .border_color(if active {
                                    p.accent_fill
                                } else {
                                    p.input_border
                                })
                                .when(active, |e| {
                                    e.flex()
                                        .items_center()
                                        .justify_center()
                                        .bg(p.accent_fill)
                                        .child(
                                            Icon::new(IconName::Check)
                                                .size(px(12.))
                                                .text_color(rgb(0xffffff)),
                                        )
                                }),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !this.cli.busy {
                                this.cli.selected = Some(id);
                                cx.notify()
                            }
                        })),
                );
            }

            let (_, live_error) = self.cli_input_validation(cx);
            let input_invalid = live_error.is_some();

            sheet = sheet.child(
                v_flex()
                    .px_5()
                    .py_4()
                    .gap_4()
                    .child(
                        v_flex()
                            .gap_2()
                            .child(div().font_semibold().ui_text("命令名称"))
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .h(px(42.))
                                    .px_3()
                                    .rounded(px(8.))
                                    .bg(p.code_bg)
                                    .border_1()
                                    .border_color(if input_invalid {
                                        p.system_red
                                    } else {
                                        p.input_border
                                    })
                                    .child(
                                        Icon::default()
                                            .path("icons/cli.svg")
                                            .size(px(18.))
                                            .text_color(if input_invalid {
                                                p.system_red
                                            } else {
                                                p.system_blue_soft_text
                                            }),
                                    )
                                    .child(div().flex_1().font_family(mono.clone()).child(
                                        Input::new(&page.input).appearance(false).bordered(false),
                                    )),
                            )
                            .when_some(live_error, |e, msg| {
                                e.child(
                                    div()
                                        .text_size(px(type_scale::CAPTION))
                                        .text_color(p.system_red)
                                        .ui_text(msg),
                                )
                            }),
                    )
                    .child(
                        v_flex()
                            .gap_2()
                            .child(
                                div()
                                    .font_semibold()
                                    .ui_text(format!("选择 {} 账号", page.agent.display_name())),
                            )
                            .child(
                                div()
                                    .border_1()
                                    .border_color(p.group_border)
                                    .rounded(px(10.))
                                    .overflow_hidden()
                                    .child(choices),
                            ),
                    ),
            );
        }
        let (can_save_form, _) = self.cli_input_validation(cx);
        let submit_enabled = !page.busy && (deleting || can_save_form);
        sheet = sheet
            .when(!page.error.is_empty(), |e| {
                e.child(
                    div()
                        .px_5()
                        .pb_3()
                        .text_color(p.system_red)
                        .ui_text(page.error.clone()),
                )
            })
            .child(
                h_flex()
                    .px_5()
                    .py_4()
                    .border_t_1()
                    .border_color(p.hairline)
                    .items_center()
                    .gap_3()
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("cancel-cli")
                            .cursor_pointer()
                            .px_3()
                            .py_2()
                            .rounded(px(8.))
                            .hover(move |s| s.bg(p.secondary_fill))
                            .ui_text("取消")
                            .on_click(cx.listener(|this, _, _, cx| this.close_cli(cx))),
                    )
                    .child(
                        div()
                            .id("save-cli")
                            .px_4()
                            .py_2()
                            .rounded(px(8.))
                            .font_semibold()
                            .text_color(rgb(0xffffff))
                            .bg(if deleting {
                                p.system_red
                            } else {
                                p.accent_fill
                            })
                            .when(submit_enabled, |e| {
                                e.cursor_pointer().hover(|s| s.opacity(0.86))
                            })
                            .when(!submit_enabled, |e| e.opacity(0.42))
                            .ui_text(if page.busy {
                                "处理中…"
                            } else if deleting {
                                "确认删除"
                            } else {
                                "保存命令"
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if submit_enabled {
                                    this.save_cli(deleting, cx);
                                }
                            })),
                    ),
            );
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
                rgba(0x121a2b78)
            })
            .text_size(px(type_scale::BODY))
            .text_color(p.label_primary)
            .child(sheet)
    }
    pub(crate) fn render_cli(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette();
        let page = &self.cli;
        let accounts = self.accounts_for(self.cli.agent);
        let mono = cx.theme().mono_font_family.clone();
        let primary = |id: &'static str, label: &'static str| {
            h_flex()
                .id(id)
                .h(px(36.))
                .px_4()
                .gap_2()
                .items_center()
                .rounded(px(8.))
                .cursor_pointer()
                .text_size(px(type_scale::BODY))
                .font_semibold()
                .text_color(rgb(0xffffff))
                .bg(p.accent_fill)
                .hover(move |s| s.bg(p.accent_fill_hover))
                .when(id == "new-cli", |e| {
                    e.child(Icon::new(IconName::Plus).size(px(15.)))
                })
                .ui_text(label)
        };
        let mut content = v_flex()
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
                        v_flex()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(px(type_scale::PAGE_TITLE))
                                    .font_bold()
                                    .ui_text("CLI 命令"),
                            )
                            .child(
                                div()
                                    .text_color(p.label_secondary)
                                    .ui_text("用专属命令启动指定账号，保留终端默认登录。"),
                            ),
                    )
                    .child(div().flex_1())
                    .when(!accounts.is_empty(), |e| {
                        e.child(primary("new-cli", "新建命令").on_click(
                            cx.listener(|this, _, window, cx| this.edit_cli(None, window, cx)),
                        ))
                    }),
            );
        let mut tabs = h_flex()
            .gap_1()
            .items_center()
            .p_1()
            .rounded(px(9.))
            .bg(p.secondary_fill);
        for agent in [AgentProvider::Codex, AgentProvider::Agy] {
            tabs = tabs.child(
                h_flex()
                    .id(agent.id())
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_1p5()
                    .rounded(px(7.))
                    .cursor_pointer()
                    .when(agent == page.agent, |e| {
                        e.bg(p.group_bg).shadow(p.thumb_shadow()).font_semibold()
                    })
                    .child(render_agent_logo(agent, 17., p.is_dark))
                    .child(agent.display_name())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.cli.busy {
                            this.cli.agent = agent;
                            this.cli.error.clear();
                            this.cli.notice.clear();
                            cx.notify()
                        }
                    })),
            );
        }
        content = content.child(h_flex().child(tabs));
        let commands: Vec<_> = page
            .commands
            .iter()
            .filter(|c| c.provider == page.agent)
            .cloned()
            .collect();
        let target = page.agent;
        if !self.cli_modal_open() && !page.error.is_empty() {
            content = content.child(div().text_color(p.system_red).ui_text(page.error.clone()));
        }
        if !page.notice.is_empty() {
            content = content.child(
                div()
                    .text_color(p.system_green_soft_text)
                    .child(page.notice.clone()),
            );
        }
        {
            let unbound = accounts
                .iter()
                .filter(|a| !page.commands.iter().any(|c| c.account_id == a.id))
                .collect::<Vec<_>>();
            let group = || {
                v_flex()
                    .w_full()
                    .rounded(px(13.))
                    .bg(p.group_bg)
                    .border_1()
                    .border_color(p.group_border)
                    .overflow_hidden()
            };
            let heading = |title: &'static str, n: usize| {
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(div().font_semibold().text_size(px(15.)).ui_text(title))
                    .child(div().text_color(p.label_tertiary).child(n.to_string()))
            };
            let mut rows = group();
            for (index, binding) in commands.iter().enumerate() {
                let name = &binding.name;
                let id = binding.account_id;
                let account = accounts.iter().find(|a| a.id == id);
                let copy = name.clone();
                let edit = (name.clone(), id);
                let del = name.clone();
                let icon = |key: &'static str| {
                    div()
                        .id((key, index))
                        .size(px(32.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(7.))
                        .cursor_pointer()
                        .text_color(p.label_secondary)
                        .hover(move |s| s.bg(p.secondary_fill))
                };
                rows = rows.child(
                    h_flex()
                        .items_center()
                        .px_4()
                        .py_4()
                        .gap_3()
                        .when(index > 0, |e| e.border_t_1().border_color(p.hairline))
                        .child(
                            h_flex()
                                .id(("cli-copy", index))
                                .w(px(186.))
                                .flex_shrink_0()
                                .items_center()
                                .gap_2()
                                .px_3()
                                .h(px(36.))
                                .rounded(px(8.))
                                .bg(p.code_bg)
                                .cursor_pointer()
                                .hover(move |e| e.bg(p.system_blue_soft_bg))
                                .child(
                                    div()
                                        .font_family(mono.clone())
                                        .text_size(px(15.))
                                        .font_semibold()
                                        .text_color(p.system_blue_soft_text)
                                        .child("$"),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .font_family(mono.clone())
                                        .text_size(px(15.))
                                        .font_semibold()
                                        .child(name.clone()),
                                )
                                .child(
                                    Icon::new(IconName::Copy)
                                        .size(px(14.))
                                        .text_color(p.label_secondary),
                                )
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
                                    this.cli.notice = format!("已复制 {copy}");
                                    cx.notify()
                                })),
                        )
                        .child(
                            Icon::new(LucideIcon::ChevronRight)
                                .size(px(15.))
                                .text_color(p.label_tertiary),
                        )
                        .child(if let Some(a) = account {
                            account_info(a, &p).into_any_element()
                        } else {
                            div()
                                .flex_1()
                                .text_color(p.system_red)
                                .ui_text("账号已移除")
                                .into_any_element()
                        })
                        .child(
                            icon("cli-edit")
                                .child(Icon::new(LucideIcon::Pencil).size(px(15.)))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.edit_cli(Some(edit.clone()), window, cx)
                                })),
                        )
                        .child(
                            icon("cli-del")
                                .child(Icon::new(LucideIcon::Trash).size(px(15.)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if !this.cli.busy {
                                        this.cli.deleting = Some(del.clone());
                                        this.cli.error.clear();
                                        this.cli.notice.clear();
                                        cx.notify()
                                    }
                                })),
                        ),
                );
            }
            if let Some(first) = commands.first() {
                let sample = &first.name;
                content = content.child(
                    v_flex()
                        .gap_2p5()
                        .child(heading("已绑定命令", commands.len()))
                        .child(rows)
                        .child(
                            h_flex()
                                .gap_1p5()
                                .items_center()
                                .text_size(px(type_scale::CAPTION))
                                .text_color(p.label_secondary)
                                .ui_text("点击命令复制，输入")
                                .child(
                                    div()
                                        .font_family(mono.clone())
                                        .text_color(p.label_primary)
                                        .child(format!(
                                            "{sample} {}",
                                            if target == AgentProvider::Agy {
                                                "--continue"
                                            } else {
                                                "resume"
                                            }
                                        )),
                                )
                                .ui_text("可继续该账号的会话。"),
                        ),
                );
            }
            if !unbound.is_empty() {
                let title = if commands.is_empty() {
                    "选择账号创建命令"
                } else {
                    "未绑定账号"
                };
                let mut others = group();
                for (idx, a) in unbound.iter().enumerate() {
                    let id = a.id;
                    others = others.child(
                        h_flex()
                            .px_4()
                            .py_4()
                            .items_center()
                            .gap_3()
                            .when(idx > 0, |e| e.border_t_1().border_color(p.hairline))
                            .child(account_info(a, &p))
                            .child(
                                h_flex()
                                    .id(("bind-cli", idx))
                                    .gap_1()
                                    .px_3()
                                    .h(px(32.))
                                    .items_center()
                                    .cursor_pointer()
                                    .rounded(px(8.))
                                    .text_color(p.system_blue_soft_text)
                                    .bg(p.system_blue_soft_bg)
                                    .hover(move |s| s.bg(p.system_blue_soft_hover))
                                    .child(Icon::new(IconName::Plus).size(px(13.)))
                                    .ui_text("绑定命令")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        if this.cli.busy {
                                            return;
                                        }
                                        this.edit_cli(None, window, cx);
                                        this.cli.selected = Some(id);
                                        cx.notify()
                                    })),
                            ),
                    );
                }
                content = content.child(
                    v_flex()
                        .gap_2p5()
                        .child(heading(title, unbound.len()))
                        .child(others),
                );
            }
            if accounts.is_empty() {
                content = content.child(
                    group()
                        .py_8()
                        .items_center()
                        .gap_3()
                        .child(render_agent_soft_badge(target, 44., 24., &p))
                        .ui_text(format!(
                            "添加 {} 账号后即可创建专属命令",
                            target.display_name()
                        ))
                        .child(primary("goto-codex", "前往账号页").on_click(cx.listener(
                            move |this, _, _, cx| this.set_page(NavPage::Agent(target), cx),
                        ))),
                );
            } else {
                content = content.child(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .text_size(px(type_scale::CAPTION))
                        .text_color(p.label_secondary)
                        .child(Icon::new(LucideIcon::ShieldCheck).size(px(15.)))
                        .ui_text(if target == AgentProvider::Agy {
                            "独立账号使用各自的登录与历史。本机环境沿用 agy 默认登录。"
                        } else {
                            "各账号的凭证和会话独立，权限、沙箱和 MCP 设置跟随主配置。"
                        }),
                );
            }
        }
        content
    }
}

fn account_info(a: &Account, p: &ApplePalette) -> impl IntoElement + use<> {
    let title = clean_display_name(&a.name, a.plan_type.as_deref());
    let email = a.email.clone().filter(|s| !title.eq_ignore_ascii_case(s));
    let plan = a.plan_type.clone().unwrap_or_else(|| a.auth_mode.clone());
    let (bg, fg) = tier_badge_colors(&plan, &a.auth_mode, p);
    h_flex()
        .flex_1()
        .min_w_0()
        .gap_3()
        .items_center()
        .child(render_agent_soft_badge(
            AgentProvider::from_id(&a.provider),
            34.,
            19.,
            p,
        ))
        .child(
            v_flex()
                .min_w_0()
                .flex_1()
                .gap_0p5()
                .child(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .font_semibold()
                                .text_size(px(type_scale::BODY))
                                .ui_text(title),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .bg(bg)
                                .text_color(fg)
                                .rounded(px(5.))
                                .px_1p5()
                                .py(px(1.))
                                .text_size(px(type_scale::BADGE))
                                .font_semibold()
                                .child(plan),
                        ),
                )
                .when_some(email, |el, email| {
                    el.child(
                        div()
                            .truncate()
                            .text_size(px(type_scale::CAPTION))
                            .text_color(p.label_secondary)
                            .child(email),
                    )
                }),
        )
}
