use crate::ui::app::*;

impl CodeShiftApp {
    pub(crate) fn open_destructive_confirm(
        &self,
        title: String,
        description: String,
        warning_note: Option<String>,
        confirm_label: &'static str,
        on_confirm: impl Fn(&mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let p = self.palette();
        let on_confirm = Rc::new(on_confirm);

        window.open_dialog(cx, move |dialog, _, _| {
            let on_confirm = on_confirm.clone();
            let title = title.clone();
            let description = description.clone();
            let warning_note = warning_note.clone();

            let sheet = v_flex()
                .w_full()
                .rounded(px(13.))
                .overflow_hidden()
                .bg(p.modal_bg)
                .child(
                    v_flex()
                        .w_full()
                        .px_6()
                        .pt_6()
                        .pb_5()
                        .items_center()
                        .gap_3()
                        .child(
                            div()
                                .size(px(46.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(12.))
                                .bg(p.system_red_soft_bg)
                                .text_color(p.system_red)
                                .child(Icon::new(LucideIcon::Trash).size(px(20.))),
                        )
                        .child(
                            v_flex()
                                .w_full()
                                .items_center()
                                .gap_1p5()
                                .child(
                                    div()
                                        .text_base()
                                        .font_semibold()
                                        .text_color(p.label_primary)
                                        .text_center()
                                        .ui_text(title),
                                )
                                .child(
                                    div()
                                        .text_size(px(type_scale::CAPTION))
                                        .text_color(p.label_secondary)
                                        .text_center()
                                        .line_height(px(18.))
                                        .child(description),
                                ),
                        )
                        .when_some(warning_note, |el, note| {
                            el.child(
                                h_flex()
                                    .w_full()
                                    .mt_1()
                                    .px_3()
                                    .py_2p5()
                                    .gap_2()
                                    .items_start()
                                    .rounded(px(9.))
                                    .bg(p.system_orange_soft_bg)
                                    .border_1()
                                    .border_color(p.system_orange.opacity(0.24))
                                    .text_size(px(type_scale::CAPTION))
                                    .line_height(px(17.))
                                    .text_color(p.system_orange_text)
                                    .child(
                                        div()
                                            .pt(px(2.))
                                            .flex_shrink_0()
                                            .child(Icon::new(IconName::Info).size(px(13.))),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .whitespace_normal()
                                            .ui_text(note),
                                    ),
                            )
                        }),
                )
                .child(
                    h_flex()
                        .w_full()
                        .px_6()
                        .py_3p5()
                        .gap_2p5()
                        .bg(p.modal_bg)
                        .border_t_1()
                        .border_color(p.hairline)
                        .child(
                            div()
                                .id("confirm-cancel")
                                .flex_1()
                                .h(px(34.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(8.))
                                .cursor_pointer()
                                .bg(p.group_bg)
                                .border_1()
                                .border_color(p.input_border)
                                .text_size(px(type_scale::BODY))
                                .font_medium()
                                .text_color(p.label_primary)
                                .hover(move |s| s.bg(p.secondary_fill))
                                .active(|s| s.opacity(0.8))
                                .ui_text("取消")
                                .on_click(|_, window, cx| {
                                    window.close_dialog(cx);
                                }),
                        )
                        .child(
                            div()
                                .id("confirm-delete")
                                .flex_1()
                                .h(px(34.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(8.))
                                .cursor_pointer()
                                .bg(p.red_fill)
                                .text_size(px(type_scale::BODY))
                                .font_semibold()
                                .text_color(rgb(0xFFFFFF))
                                .hover(move |s| s.bg(p.red_fill_hover))
                                .active(|s| s.opacity(0.84))
                                .child(confirm_label)
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    on_confirm(window, cx);
                                }),
                        ),
                );

            dialog
                .w(px(416.))
                .centered()
                .close_button(false)
                .p_0()
                .overflow_hidden()
                .bg(p.modal_bg)
                .border_1()
                .border_color(p.modal_border)
                .rounded(px(14.))
                .shadow(p.modal_shadow())
                .child(sheet)
        });
    }

    pub(crate) fn open_delete_account_confirm(
        &mut self,
        provider: AgentProvider,
        account: Account,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let app_entity = cx.entity();
        let account_id = account.id;
        let account_name = account.name.clone();
        let is_active = self.is_account_active(provider, &account);

        let desc = format!("删除「{account_name}」后将无法恢复。");
        let warning = if provider==AgentProvider::Agy {Some("仅移除账号记录，独立登录文件和会话仍保留在本机。请先在 agy 中退出登录。".into())} else if is_active {
            Some("当前正在使用该配置，删除仅移除列表记录，不影响磁盘文件。".to_string())
        } else {
            None
        };

        self.open_destructive_confirm(
            format!("删除 {} 账号", provider.display_name()),
            desc,
            warning,
            "确认删除",
            move |window, cx| {
                app_entity.update(cx, |this, cx| match this.db.delete_account(account_id) {
                    Ok(_) => {
                        this.reload(cx);
                        window.push_notification(
                            Notification::success(format!("已删除账号「{account_name}」")),
                            cx,
                        );
                    }
                    Err(err) => {
                        window.push_notification(
                            Notification::error(format!("删除失败：{err}")),
                            cx,
                        );
                    }
                });
            },
            window,
            cx,
        );
    }

    // ---------- Custom Apple HIG Add / Edit Agent Account Sheet ----------

    pub(crate) fn open_account_dialog(
        &mut self,
        provider: AgentProvider,
        editing_id: Option<i64>,
        initial_draft: Option<AccountDraft>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if provider==AgentProvider::Agy {self.agy_dialog(editing_id,window,cx);return;}
        let app_entity = cx.entity();
        let is_dark = self.is_dark;
        let p = ApplePalette::for_mode(is_dark);
        let is_editing = editing_id.is_some();
        let title_text = if is_editing {
            format!("编辑 {} 账号", provider.display_name())
        } else {
            format!("添加 {} 账号", provider.display_name())
        };

        let form = cx.new(|cx| AccountFormView::new(provider, initial_draft, is_dark, window, cx));
        let initial_focus = Cell::new(true);

        window.open_dialog(cx, move |dialog, window, cx| {
            if initial_focus.replace(false) {
                let focus_handle = form.read(cx).initial_focus_handle(cx);
                focus_handle.focus(window, cx);
            }

            let form_save = form.clone();
            let app_save = app_entity.clone();

            let sheet = v_flex()
                .w_full()
                .rounded(px(16.))
                .overflow_hidden()
                .bg(p.modal_bg)
                // Apple Sheet Header
                .child(
                    h_flex()
                        .w_full()
                        .px_6()
                        .py_4()
                        .items_center()
                        .justify_between()
                        .border_b_1()
                        .border_color(p.hairline)
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2p5()
                                .child(render_agent_solid_badge(provider, 32., 18., &p))
                                .child(
                                    div()
                                        .text_size(px(18.))
                                        .font_semibold()
                                        .text_color(p.label_primary)
                                        .child(title_text.clone()),
                                ),
                        )
                        .child(
                            div()
                                .id("account-sheet-close")
                                .size(px(28.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(999.))
                                .cursor_pointer()
                                .text_color(p.label_secondary)
                                .hover(move |s| {
                                    s.bg(p.secondary_fill).text_color(p.label_primary)
                                })
                                .child(Icon::new(IconName::Close).size(px(14.)))
                                .on_click(|_, window, cx| {
                                    window.close_dialog(cx);
                                }),
                        ),
                )
                // Body
                .child(div().w_full().px_6().py_5().child(form.clone()))
                // Clean Apple Sheet Footer
                .child(
                    h_flex()
                        .w_full()
                        .px_6()
                        .py_3p5()
                        .items_center()
                        .justify_end()
                        .bg(p.modal_bg)
                        .border_t_1()
                        .border_color(p.hairline)
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .id("dialog-cancel")
                                        .px_3p5()
                                        .h(px(36.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(8.))
                                        .cursor_pointer()
                                        .bg(p.group_bg)
                                        .border_1()
                                        .border_color(p.input_border)
                                        .text_size(px(type_scale::BODY))
                                        .font_medium()
                                        .text_color(p.label_primary)
                                        .hover(move |s| s.bg(p.secondary_fill))
                                        .active(|s| s.opacity(0.8))
                                        .ui_text("取消")
                                        .on_click(|_, window, cx| {
                                            window.close_dialog(cx);
                                        }),
                                )
                                .child(
                                    h_flex()
                                        .id("dialog-save")
                                        .px_4()
                                        .h(px(36.))
                                        .gap_1p5()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(8.))
                                        .cursor_pointer()
                                        .bg(p.accent_fill)
                                        .text_size(px(type_scale::BODY))
                                        .font_semibold()
                                        .text_color(rgb(0xFFFFFF))
                                        .hover(move |s| s.bg(p.accent_fill_hover))
                                        .active(|s| s.opacity(0.84))
                                        .child(Icon::new(IconName::Check).size(px(13.)))
                                        .ui_text("保存")
                                        .on_click(move |_, window, cx| {
                                            let draft = form_save.read(cx).draft(cx);
                                            if let Err(err) =
                                                provider::parse_auth_json(provider, &draft.auth_json)
                                            {
                                                window.push_notification(
                                                    Notification::error(err.to_string()),
                                                    cx,
                                                );
                                                return;
                                            }

                                            let result = app_save.update(cx, |this, cx| {
                                                let saved = match editing_id {
                                                    Some(id) => this.db.update_account(id, &draft),
                                                    None => {
                                                        this.db.create_account(provider.id(), &draft)
                                                    }
                                                };
                                                match saved {
                                                    Ok(account) => {
                                                        this.reload(cx);
                                                        if editing_id.is_some() {
                                                            Ok(format!("已更新「{}」", account.name))
                                                        } else {
                                                            Ok(format!("已添加「{}」", account.name))
                                                        }
                                                    }
                                                    Err(err) => Err(err.to_string()),
                                                }
                                            });

                                            match result {
                                                Ok(msg) => {
                                                    window.close_dialog(cx);
                                                    window.push_notification(
                                                        Notification::success(msg),
                                                        cx,
                                                    );
                                                }
                                                Err(msg) => {
                                                    window.push_notification(
                                                        Notification::error(msg),
                                                        cx,
                                                    );
                                                }
                                            }
                                        }),
                                ),
                        ),
                );

            dialog
                .w(px(610.))
                .centered()
                .overlay_closable(false)
                .close_button(false)
                .p_0()
                .overflow_hidden()
                .bg(p.modal_bg)
                .border_1()
                .border_color(p.modal_border)
                .rounded(px(14.))
                .shadow(p.modal_shadow())
                .child(sheet)
        });
    }

    // ---------- 2FA TOTP Actions ----------

    pub(crate) fn open_totp_dialog(
        &mut self,
        editing_id: Option<i64>,
        initial_draft: Option<TotpDraft>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let app_entity = cx.entity();
        let is_dark = self.is_dark;
        let p = ApplePalette::for_mode(is_dark);
        let title_text = if editing_id.is_some() {
            "编辑 2FA 密钥"
        } else {
            "添加 2FA 密钥"
        };

        let form = cx.new(|cx| TotpFormView::new(initial_draft, is_dark, window, cx));
        let initial_focus = Cell::new(true);

        window.open_dialog(cx, move |dialog, window, cx| {
            if initial_focus.replace(false) {
                let focus_handle = form.read(cx).initial_focus_handle(cx);
                focus_handle.focus(window, cx);
            }

            let form_save = form.clone();
            let app_save = app_entity.clone();

            let sheet = v_flex()
                .w_full()
                .rounded(px(16.))
                .overflow_hidden()
                .bg(p.modal_bg)
                .child(
                    h_flex()
                        .w_full()
                        .px_6()
                        .py_4()
                        .items_center()
                        .justify_between()
                        .border_b_1()
                        .border_color(p.hairline)
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2p5()
                                .child(
                                    div()
                                        .size(px(28.))
                                        .flex_shrink_0()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(8.))
                                        .bg(p.icon_totp_bg)
                                        .text_color(rgb(0xFFFFFF))
                                        .child(Icon::default().path(LOGO_2FA).size(px(16.))),
                                )
                                .child(
                                    div()
                                        .text_size(px(18.))
                                        .font_semibold()
                                        .text_color(p.label_primary)
                                        .child(title_text),
                                ),
                        )
                        .child(
                            div()
                                .id("totp-sheet-close")
                                .size(px(28.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(999.))
                                .cursor_pointer()
                                .text_color(p.label_secondary)
                                .hover(move |s| {
                                    s.bg(p.secondary_fill).text_color(p.label_primary)
                                })
                                .child(Icon::new(IconName::Close).size(px(14.)))
                                .on_click(|_, window, cx| {
                                    window.close_dialog(cx);
                                }),
                        ),
                )
                .child(div().w_full().px_6().py_5().child(form.clone()))
                .child(
                    h_flex()
                        .w_full()
                        .px_6()
                        .py_3p5()
                        .items_center()
                        .justify_end()
                        .bg(p.modal_bg)
                        .border_t_1()
                        .border_color(p.hairline)
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .id("totp-dialog-cancel")
                                        .px_3p5()
                                        .h(px(36.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(8.))
                                        .cursor_pointer()
                                        .bg(p.group_bg)
                                        .border_1()
                                        .border_color(p.input_border)
                                        .text_size(px(type_scale::BODY))
                                        .font_medium()
                                        .text_color(p.label_primary)
                                        .hover(move |s| s.bg(p.secondary_fill))
                                        .active(|s| s.opacity(0.8))
                                        .ui_text("取消")
                                        .on_click(|_, window, cx| {
                                            window.close_dialog(cx);
                                        }),
                                )
                                .child(
                                    h_flex()
                                        .id("totp-dialog-save")
                                        .px_4()
                                        .h(px(36.))
                                        .gap_1p5()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(8.))
                                        .cursor_pointer()
                                        .bg(p.accent_fill)
                                        .text_size(px(type_scale::BODY))
                                        .font_semibold()
                                        .text_color(rgb(0xFFFFFF))
                                        .hover(move |s| s.bg(p.accent_fill_hover))
                                        .active(|s| s.opacity(0.84))
                                        .child(Icon::new(IconName::Check).size(px(13.)))
                                        .ui_text("保存")
                                        .on_click(move |_, window, cx| {
                                            let draft = form_save.read(cx).draft(cx);
                                            if let Err(err) = totp::parse_totp_secret(&draft.secret) {
                                                window.push_notification(
                                                    Notification::error(err.to_string()),
                                                    cx,
                                                );
                                                return;
                                            }

                                            let result = app_save.update(cx, |this, cx| {
                                                let res = match editing_id {
                                                    Some(id) => this.db.update_totp_entry(id, &draft),
                                                    None => this.db.create_totp_entry(&draft),
                                                };
                                                match res {
                                                    Ok(entry) => {
                                                        this.reload(cx);
                                                        if editing_id.is_some() {
                                                            Ok(format!("已更新 2FA「{}」", entry.name))
                                                        } else {
                                                            Ok(format!("已添加 2FA「{}」", entry.name))
                                                        }
                                                    }
                                                    Err(err) => Err(err.to_string()),
                                                }
                                            });

                                            match result {
                                                Ok(msg) => {
                                                    window.close_dialog(cx);
                                                    window.push_notification(
                                                        Notification::success(msg),
                                                        cx,
                                                    );
                                                }
                                                Err(msg) => {
                                                    window.push_notification(
                                                        Notification::error(msg),
                                                        cx,
                                                    );
                                                }
                                            }
                                        }),
                                ),
                        ),
                );

            dialog
                .w(px(500.))
                .centered()
                .overlay_closable(false)
                .close_button(false)
                .p_0()
                .overflow_hidden()
                .bg(p.modal_bg)
                .border_1()
                .border_color(p.modal_border)
                .rounded(px(14.))
                .shadow(p.modal_shadow())
                .child(sheet)
        });
    }

    pub(crate) fn open_delete_totp_confirm(
        &mut self,
        entry: TotpEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let app_entity = cx.entity();
        let id = entry.id;
        let name = entry.name.clone();

        self.open_destructive_confirm(
            "删除 2FA 密钥".to_string(),
            format!("删除「{name}」后将无法恢复。"),
            None,
            "确认删除",
            move |window, cx| {
                app_entity.update(cx, |this, cx| match this.db.delete_totp_entry(id) {
                    Ok(_) => {
                        this.reload(cx);
                        window.push_notification(
                            Notification::success(format!("已删除 2FA「{name}」")),
                            cx,
                        );
                    }
                    Err(err) => {
                        window.push_notification(
                            Notification::error(format!("删除失败：{err}")),
                            cx,
                        );
                    }
                });
            },
            window,
            cx,
        );
    }

    // ---------- Filtering & Active-First Sorting ----------

}

struct AccountFormView {
    provider: AgentProvider,
    name_input: Entity<InputState>,
    notes_input: Entity<InputState>,
    json_input: Entity<TextareaState>,
    parsed_preview: Option<Result<ParsedAuthMeta, String>>,
    is_dark: bool,
    _subscriptions: Vec<Subscription>,
}

impl AccountFormView {
    fn new(
        provider: AgentProvider,
        initial: Option<AccountDraft>,
        is_dark: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let initial_name = initial
            .as_ref()
            .map(|d| d.name.clone())
            .unwrap_or_default();
        let initial_notes = initial
            .as_ref()
            .map(|d| d.notes.clone())
            .unwrap_or_default();
        let initial_json = initial
            .as_ref()
            .map(|d| d.auth_json.clone())
            .unwrap_or_default();

        let name_input = cx.new(|cx| {
            let s = InputState::new(window, cx).placeholder("留空自动识别");
            if initial_name.is_empty() {
                s
            } else {
                s.default_value(initial_name)
            }
        });

        let notes_input = cx.new(|cx| {
            let s = InputState::new(window, cx).placeholder("选填");
            if initial_notes.is_empty() {
                s
            } else {
                s.default_value(initial_notes)
            }
        });

        let json_input = cx.new(|cx| {
            let s = TextareaState::new(window, cx)
                .placeholder("在这里粘贴 JSON，或从上方导入配置")
                .rows(9)
                .soft_wrap(true);
            if initial_json.is_empty() {
                s
            } else {
                s.default_value(initial_json.clone())
            }
        });

        let parsed_preview = parse_json_preview(provider, &initial_json);
        let sub = cx.subscribe(&json_input, move |this, state, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let text = state.read(cx).value().to_string();
                this.parsed_preview = parse_json_preview(this.provider, &text);
                cx.notify();
            }
        });

        Self {
            provider,
            name_input,
            notes_input,
            json_input,
            parsed_preview,
            is_dark,
            _subscriptions: vec![sub],
        }
    }

    fn initial_focus_handle(&self, cx: &App) -> FocusHandle {
        self.name_input.focus_handle(cx)
    }

    fn draft(&self, cx: &App) -> AccountDraft {
        AccountDraft {
            name: self.name_input.read(cx).value().to_string(),
            notes: self.notes_input.read(cx).value().to_string(),
            auth_json: self.json_input.read(cx).value().to_string(),
        }
    }

    fn apply_json_content(&mut self, raw: String, window: &mut Window, cx: &mut Context<Self>) {
        let preview = parse_json_preview(self.provider, &raw);
        let text_to_set = match &preview {
            Some(Ok(meta)) => {
                if self.name_input.read(cx).value().trim().is_empty() {
                    let suggested = provider::suggest_account_name(self.provider, meta);
                    self.name_input.update(cx, |state, cx| {
                        state.set_value(suggested, window, cx);
                    });
                }
                meta.pretty_json.clone()
            }
            _ => raw,
        };

        self.json_input.update(cx, |state, cx| {
            state.set_value(text_to_set, window, cx);
        });
        self.parsed_preview = preview;
        cx.notify();
    }

    fn import_from_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let provider = self.provider;
        let start_dir = provider::provider_dir(provider).ok().filter(|d| d.exists());
        let dialog_title = format!("选择 {} 配置文件", provider.file_label());
        let window_handle = window.window_handle();

        cx.spawn(async move |weak, cx| {
            let picked = cx
                .background_executor()
                .spawn(async move {
                    let mut dialog = rfd::FileDialog::new()
                        .set_title(dialog_title)
                        .add_filter("JSON 或加密备份", &["json", "dpapi"]);
                    if let Some(dir) = start_dir {
                        dialog = dialog.set_directory(dir);
                    }
                    dialog.pick_file().map(|path| crate::vault::open(&fs::read_to_string(path)?))
                })
                .await;

            if let Some(read_res) = picked {
                let _ = window_handle.update(cx, |_, window, cx| {
                    let _ = weak.update(cx, |this, cx| match read_res {
                        Ok(content) => this.apply_json_content(content, window, cx),
                        Err(err) => {
                            window.push_notification(
                                Notification::error(format!("读取失败：{err}")),
                                cx,
                            );
                        }
                    });
                });
            }
        })
        .detach();
    }

    fn load_from_current_disk(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let disk = provider::read_disk_auth(self.provider);
        if let Some(raw) = disk.raw_json {
            self.apply_json_content(raw, window, cx);
        } else {
            let msg = disk.error.unwrap_or_else(|| {
                format!("本机未检测到 {}", self.provider.display_path())
            });
            window.push_notification(Notification::warning(msg), cx);
        }
    }

    fn paste_from_clipboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            if text.trim().is_empty() {
                window.push_notification(Notification::warning("剪贴板内容为空"), cx);
            } else {
                self.apply_json_content(text, window, cx);
            }
        } else {
            window.push_notification(Notification::warning("剪贴板中没有文本"), cx);
        }
    }

    fn format_json(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let raw = self.json_input.read(cx).value().to_string();
        match provider::parse_auth_json(self.provider, &raw) {
            Ok(meta) => self.apply_json_content(meta.pretty_json, window, cx),
            Err(err) => window.push_notification(Notification::error(err.to_string()), cx),
        }
    }
}

fn parse_json_preview(
    provider: AgentProvider,
    raw: &str,
) -> Option<Result<ParsedAuthMeta, String>> {
    if raw.trim().is_empty() {
        return None;
    }
    Some(provider::parse_auth_json(provider, raw).map_err(|e| e.to_string()))
}

impl Render for AccountFormView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = ApplePalette::for_mode(self.is_dark);
        let mono_font = cx.theme().mono_font_family.clone();
        let field_label = self.provider.file_label();

        v_flex()
            .w_full()
            .gap_4()
            .child(
                h_flex()
                    .w_full()
                    .gap_3()
                    .child(
                        v_flex()
                            .flex_1()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_size(px(type_scale::BODY))
                                    .font_semibold()
                                    .text_color(p.label_primary)
                                    .ui_text("名称"),
                            )
                            .child(
                                h_flex()
                                    .h(px(36.))
                                    .px_2()
                                    .items_center()
                                    .rounded(px(9.))
                                    .bg(p.input_bg)
                                    .border_1()
                                    .border_color(p.input_border)
                                    .child(
                                        Input::new(&self.name_input)
                                            .w_full()
                                            .small()
                                            .appearance(false)
                                            .bordered(false),
                                    ),
                            ),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_size(px(type_scale::BODY))
                                    .font_semibold()
                                    .text_color(p.label_primary)
                                    .ui_text("备注"),
                            )
                            .child(
                                h_flex()
                                    .h(px(36.))
                                    .px_2()
                                    .items_center()
                                    .rounded(px(9.))
                                    .bg(p.input_bg)
                                    .border_1()
                                    .border_color(p.input_border)
                                    .child(
                                        Input::new(&self.notes_input)
                                            .w_full()
                                            .small()
                                            .appearance(false)
                                            .bordered(false),
                                    ),
                            ),
                    ),
            )
            .child(
                v_flex()
                    .gap_2()
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(type_scale::BODY))
                                    .font_semibold()
                                    .text_color(p.label_primary)
                                    .child(field_label),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .id("form-pick-file")
                                            .px_2p5()
                                            .h(px(28.))
                                            .flex()
                                            .items_center()
                                            .rounded(px(7.))
                                            .cursor_pointer()
                                            .bg(p.system_blue_soft_bg)
                                            .text_size(px(type_scale::CAPTION))
                                            .font_medium()
                                            .text_color(p.system_blue_soft_text)
                                            .hover(move |s| s.bg(p.system_blue_soft_hover))
                                            .active(|s| s.opacity(0.78))
                                            .ui_text("选择文件")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.import_from_file(window, cx);
                                            })),
                                    )
                                    .child(
                                        div()
                                            .id("form-load-disk")
                                            .px_2p5()
                                            .h(px(28.))
                                            .flex()
                                            .items_center()
                                            .rounded(px(7.))
                                            .cursor_pointer()
                                            .bg(p.system_blue_soft_bg)
                                            .text_size(px(type_scale::CAPTION))
                                            .font_medium()
                                            .text_color(p.system_blue_soft_text)
                                            .hover(move |s| s.bg(p.system_blue_soft_hover))
                                            .active(|s| s.opacity(0.78))
                                            .ui_text("读取本机配置")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.load_from_current_disk(window, cx);
                                            })),
                                    )
                                    .child(
                                        div()
                                            .id("form-paste")
                                            .px_2p5()
                                            .h(px(28.))
                                            .flex()
                                            .items_center()
                                            .rounded(px(7.))
                                            .cursor_pointer()
                                            .bg(p.system_blue_soft_bg)
                                            .text_size(px(type_scale::CAPTION))
                                            .font_medium()
                                            .text_color(p.system_blue_soft_text)
                                            .hover(move |s| s.bg(p.system_blue_soft_hover))
                                            .active(|s| s.opacity(0.78))
                                            .ui_text("粘贴")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.paste_from_clipboard(window, cx);
                                            })),
                                    )
                                    .child(
                                        div()
                                            .id("form-format")
                                            .px_2p5()
                                            .h(px(28.))
                                            .flex()
                                            .items_center()
                                            .rounded(px(7.))
                                            .cursor_pointer()
                                            .bg(p.system_blue_soft_bg)
                                            .text_size(px(type_scale::CAPTION))
                                            .font_medium()
                                            .text_color(p.system_blue_soft_text)
                                            .hover(move |s| s.bg(p.system_blue_soft_hover))
                                            .active(|s| s.opacity(0.78))
                                            .ui_text("格式化")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.format_json(window, cx);
                                            })),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .overflow_hidden()
                            .px_2p5()
                            .py_2()
                            .rounded(px(10.))
                            .bg(p.code_bg)
                            .border_1()
                            .border_color(p.input_border)
                            .child(
                                Textarea::new(&self.json_input)
                                    .h(px(176.))
                                    .appearance(false)
                                    .bordered(false)
                                    .font_family(mono_font)
                                    .text_size(px(type_scale::CAPTION)),
                            ),
                    ),
            )
            .when_some(self.parsed_preview.clone(), |el, preview| {
                el.child(match preview {
                    Ok(meta) => {
                        let mut parts = vec![meta.auth_mode];
                        if let Some(email) = meta.email {
                            parts.push(email);
                        }
                        if let Some(plan) = meta.plan_type {
                            parts.push(plan);
                        }
                        if let Some(key) = meta.api_key_preview {
                            parts.push(key);
                        }
                        h_flex()
                            .w_full()
                            .px_3()
                            .py_2p5()
                            .rounded(px(9.))
                            .bg(p.system_green_soft_bg)
                            .border_1()
                            .border_color(p.system_green.opacity(0.24))
                            .items_center()
                            .gap_2()
                            .text_size(px(type_scale::CAPTION))
                            .font_medium()
                            .text_color(p.system_green_soft_text)
                            .child(Icon::new(IconName::CircleCheck).size(px(14.)))
                            .child(div().truncate().child(parts.join(" · ")))
                    }
                    Err(err) => h_flex()
                        .w_full()
                        .px_3()
                        .py_2p5()
                        .rounded(px(9.))
                        .bg(p.system_red_soft_bg)
                        .border_1()
                        .border_color(p.system_red.opacity(0.24))
                        .items_center()
                        .gap_2()
                        .text_size(px(type_scale::CAPTION))
                        .font_medium()
                        .text_color(p.system_red)
                        .child(Icon::new(IconName::CircleX).size(px(14.)))
                        .child(div().truncate().child(err)),
                })
            })
    }
}

// ---------- Add / Edit 2FA TOTP Form ----------

struct TotpFormView {
    name_input: Entity<InputState>,
    secret_input: Entity<InputState>,
    note_input: Entity<InputState>,
    parsed: Option<Result<ParsedTotpInput, String>>,
    is_dark: bool,
    _subscriptions: Vec<Subscription>,
}

impl TotpFormView {
    fn new(
        initial: Option<TotpDraft>,
        is_dark: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let init_name = initial.as_ref().map(|d| d.name.clone()).unwrap_or_default();
        let init_secret = initial
            .as_ref()
            .map(|d| d.secret.clone())
            .unwrap_or_default();
        let init_note = initial.as_ref().map(|d| d.note.clone()).unwrap_or_default();

        let name_input = cx.new(|cx| {
            let s = InputState::new(window, cx).placeholder("如 OpenAI");
            if init_name.is_empty() {
                s
            } else {
                s.default_value(init_name)
            }
        });

        let secret_input = cx.new(|cx| {
            let s = InputState::new(window, cx).placeholder("Base32 或 otpauth://");
            if init_secret.is_empty() {
                s
            } else {
                s.default_value(init_secret.clone())
            }
        });

        let note_input = cx.new(|cx| {
            let s = InputState::new(window, cx).placeholder("选填");
            if init_note.is_empty() {
                s
            } else {
                s.default_value(init_note)
            }
        });

        let parsed = parse_totp_preview(&init_secret);
        let sub = cx.subscribe(&secret_input, |this, state, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let text = state.read(cx).value().to_string();
                this.parsed = parse_totp_preview(&text);
                cx.notify();
            }
        });

        Self {
            name_input,
            secret_input,
            note_input,
            parsed,
            is_dark,
            _subscriptions: vec![sub],
        }
    }

    fn initial_focus_handle(&self, cx: &App) -> FocusHandle {
        self.name_input.focus_handle(cx)
    }

    fn draft(&self, cx: &App) -> TotpDraft {
        TotpDraft {
            name: self.name_input.read(cx).value().to_string(),
            secret: self.secret_input.read(cx).value().to_string(),
            note: self.note_input.read(cx).value().to_string(),
        }
    }

    fn paste_secret(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|i| i.text()) {
            let trimmed = text.trim().to_string();
            if trimmed.is_empty() {
                window.push_notification(Notification::warning("剪贴板为空"), cx);
                return;
            }
            let parsed = parse_totp_preview(&trimmed);
            if let Some(Ok(p)) = &parsed {
                if self.name_input.read(cx).value().trim().is_empty() {
                    if let Some(suggested) = &p.suggested_name {
                        self.name_input.update(cx, |s, cx| {
                            s.set_value(suggested.clone(), window, cx);
                        });
                    }
                }
            }
            self.secret_input.update(cx, |s, cx| {
                s.set_value(trimmed, window, cx);
            });
            self.parsed = parsed;
            cx.notify();
        } else {
            window.push_notification(Notification::warning("剪贴板中没有文本"), cx);
        }
    }
}

fn parse_totp_preview(raw: &str) -> Option<Result<ParsedTotpInput, String>> {
    if raw.trim().is_empty() {
        return None;
    }
    Some(totp::parse_totp_secret(raw).map_err(|e| e.to_string()))
}

impl Render for TotpFormView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = ApplePalette::for_mode(self.is_dark);
        let mono_font = cx.theme().mono_font_family.clone();

        v_flex()
            .w_full()
            .gap_4()
            .child(
                v_flex()
                    .gap_1p5()
                    .child(
                        div()
                            .text_size(px(type_scale::CAPTION))
                            .font_semibold()
                            .text_color(p.label_secondary)
                            .ui_text("名称"),
                    )
                    .child(
                        h_flex()
                            .h(px(36.))
                            .px_2()
                            .items_center()
                            .rounded(px(9.))
                            .bg(p.input_bg)
                            .border_1()
                            .border_color(p.input_border)
                            .child(
                                Input::new(&self.name_input)
                                    .w_full()
                                    .small()
                                    .appearance(false)
                                    .bordered(false),
                            ),
                    ),
            )
            .child(
                v_flex()
                    .gap_1p5()
                    .child(
                        h_flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(type_scale::CAPTION))
                                    .font_semibold()
                                    .text_color(p.label_secondary)
                                    .ui_text("密钥"),
                            )
                            .child(
                                div()
                                    .id("totp-form-paste")
                                    .px_2p5()
                                    .h(px(28.))
                                    .flex()
                                    .items_center()
                                    .rounded(px(7.))
                                    .cursor_pointer()
                                    .bg(p.secondary_fill)
                                    .text_size(px(type_scale::CAPTION))
                                    .font_medium()
                                    .text_color(p.label_primary)
                                    .hover(move |s| s.bg(p.secondary_fill_hover))
                                    .active(|s| s.opacity(0.78))
                                    .ui_text("粘贴")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.paste_secret(window, cx);
                                    })),
                            ),
                    )
                    .child(
                        h_flex()
                            .h(px(36.))
                            .px_2()
                            .items_center()
                            .rounded(px(9.))
                            .bg(p.input_bg)
                            .border_1()
                            .border_color(p.input_border)
                            .child(
                                Input::new(&self.secret_input)
                                    .w_full()
                                    .small()
                                    .appearance(false)
                                    .bordered(false)
                                    .font_family(mono_font.clone()),
                            ),
                    ),
            )
            .child(
                v_flex()
                    .gap_1p5()
                    .child(
                        div()
                            .text_size(px(type_scale::CAPTION))
                            .font_semibold()
                            .text_color(p.label_secondary)
                            .ui_text("备注"),
                    )
                    .child(
                        h_flex()
                            .h(px(36.))
                            .px_2()
                            .items_center()
                            .rounded(px(9.))
                            .bg(p.input_bg)
                            .border_1()
                            .border_color(p.input_border)
                            .child(
                                Input::new(&self.note_input)
                                    .w_full()
                                    .small()
                                    .appearance(false)
                                    .bordered(false),
                            ),
                    ),
            )
            .when_some(self.parsed.clone(), |el, parsed| {
                el.child(match parsed {
                    Ok(parsed) => {
                        match totp::generate_now(
                            &parsed.normalized_secret,
                            parsed.digits,
                            parsed.period,
                        ) {
                            Ok(c) => h_flex()
                                .w_full()
                                .px_3p5()
                                .py_3()
                                .rounded(px(10.))
                                .bg(p.system_green_soft_bg)
                                .border_1()
                                .border_color(p.system_green.opacity(0.24))
                                .items_center()
                                .justify_between()
                                .gap_3()
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_2()
                                        .text_size(px(type_scale::CAPTION))
                                        .font_medium()
                                        .text_color(p.system_green_soft_text)
                                        .child(Icon::new(IconName::CircleCheck).size(px(15.)))
                                        .ui_text("实时预览"),
                                )
                                .child(
                                    h_flex()
                                        .items_baseline()
                                        .gap_2()
                                        .child(
                                            div()
                                                .text_lg()
                                                .font_bold()
                                                .font_family(mono_font.clone())
                                                .text_color(p.code_text_primary)
                                                .child(c.formatted_code),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(type_scale::CAPTION))
                                                .font_family(mono_font)
                                                .text_color(p.label_secondary)
                                                .child(format!("{}s", c.remaining_secs)),
                                        ),
                                )
                                .into_any_element(),
                            Err(e) => h_flex()
                                .w_full()
                                .px_3()
                                .py_2p5()
                                .rounded(px(9.))
                                .bg(p.system_red_soft_bg)
                                .border_1()
                                .border_color(p.system_red.opacity(0.24))
                                .items_center()
                                .gap_2()
                                .text_size(px(type_scale::CAPTION))
                                .font_medium()
                                .text_color(p.system_red)
                                .child(Icon::new(IconName::CircleX).size(px(14.)))
                                .child(div().truncate().ui_text(format!("校验失败：{e}")))
                                .into_any_element(),
                        }
                    }
                    Err(err) => h_flex()
                        .w_full()
                        .px_3()
                        .py_2p5()
                        .rounded(px(9.))
                        .bg(p.system_red_soft_bg)
                        .border_1()
                        .border_color(p.system_red.opacity(0.24))
                        .items_center()
                        .gap_2()
                        .text_size(px(type_scale::CAPTION))
                        .font_medium()
                        .text_color(p.system_red)
                        .child(Icon::new(IconName::CircleX).size(px(14.)))
                        .child(div().truncate().child(err))
                        .into_any_element(),
                })
            })
    }
}
