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
            let form_header_oauth = form.clone();
            let form_header_apikey = form.clone();
            let is_oauth = form.read(cx).mode == AccountInputMode::OAuth;
            let app_save = app_entity.clone();

            let header_mode_switch = h_flex()
                .h(px(30.))
                .p(px(2.))
                .gap(px(2.))
                .items_center()
                .rounded(px(8.))
                .bg(p.segmented_trough)
                .child(
                    h_flex()
                        .id("account-mode-oauth")
                        .h_full()
                        .px_3()
                        .items_center()
                        .justify_center()
                        .rounded(px(6.))
                        .text_size(px(type_scale::CAPTION))
                        .cursor_pointer()
                        .when(is_oauth, |el| {
                            el.bg(p.segmented_thumb)
                                .shadow(p.thumb_shadow())
                                .font_semibold()
                                .text_color(p.system_blue_soft_text)
                        })
                        .when(!is_oauth, |el| {
                            el.text_color(p.label_secondary)
                                .hover(move |s| s.text_color(p.label_primary))
                        })
                        .child("OAuth")
                        .on_click(move |_, window, cx| {
                            form_header_oauth.update(cx, |f, cx| {
                                f.set_mode(AccountInputMode::OAuth, window, cx);
                            });
                        }),
                )
                .child(
                    h_flex()
                        .id("account-mode-apikey")
                        .h_full()
                        .px_3()
                        .items_center()
                        .justify_center()
                        .rounded(px(6.))
                        .text_size(px(type_scale::CAPTION))
                        .cursor_pointer()
                        .when(!is_oauth, |el| {
                            el.bg(p.segmented_thumb)
                                .shadow(p.thumb_shadow())
                                .font_semibold()
                                .text_color(p.system_blue_soft_text)
                        })
                        .when(is_oauth, |el| {
                            el.text_color(p.label_secondary)
                                .hover(move |s| s.text_color(p.label_primary))
                        })
                        .child("API Key")
                        .on_click(move |_, window, cx| {
                            form_header_apikey.update(cx, |f, cx| {
                                f.set_mode(AccountInputMode::ApiKey, window, cx);
                            });
                        }),
                );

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
                        .gap_3()
                        .border_b_1()
                        .border_color(p.hairline)
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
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
                        .child(header_mode_switch)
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
                                            let draft = match form_save.read(cx).build_draft(cx) {
                                                Ok(d) => d,
                                                Err(msg) => {
                                                    window.push_notification(
                                                        Notification::error(msg),
                                                        cx,
                                                    );
                                                    return;
                                                }
                                            };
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AccountInputMode {
    OAuth,
    ApiKey,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ParsedApiKeyFields {
    api_key: String,
    base_url: String,
    model: String,
    vendor: String,
    claude_uses_auth_token: bool,
}

fn extract_api_key_fields(provider: AgentProvider, raw: &str) -> Option<ParsedApiKeyFields> {
    let val: serde_json::Value = serde_json::from_str(raw.trim()).ok()?;
    let obj = val.as_object()?;
    match provider {
        AgentProvider::Codex => {
            if obj.contains_key("tokens") {
                return None;
            }
            let key = obj
                .get("OPENAI_API_KEY")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())?;
            let base_url = obj
                .get("base_url")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .unwrap_or_default()
                .to_string();
            let model = obj
                .get("model")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .unwrap_or_default()
                .to_string();
            Some(ParsedApiKeyFields {
                api_key: key.to_string(),
                base_url,
                model,
                vendor: String::new(),
                claude_uses_auth_token: false,
            })
        }
        AgentProvider::ClaudeCode => {
            if obj.contains_key("claudeAiOauth")
                || (obj.contains_key("accessToken") && obj.contains_key("refreshToken"))
            {
                return None;
            }
            let env = obj.get("env").and_then(|v| v.as_object()).unwrap_or(obj);
            let (key, uses_auth_token) = if let Some(tok) = env
                .get("ANTHROPIC_AUTH_TOKEN")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                (tok.to_string(), true)
            } else if let Some(k) = env
                .get("ANTHROPIC_API_KEY")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                (k.to_string(), false)
            } else {
                return None;
            };
            let base_url = env
                .get("ANTHROPIC_BASE_URL")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .unwrap_or_default()
                .to_string();
            let model = obj
                .get("model")
                .or_else(|| env.get("ANTHROPIC_MODEL"))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .unwrap_or_default()
                .to_string();
            Some(ParsedApiKeyFields {
                api_key: key,
                base_url,
                model,
                vendor: String::new(),
                claude_uses_auth_token: uses_auth_token,
            })
        }
        AgentProvider::OpenCode => {
            if obj.len() != 1 {
                return None;
            }
            let (vendor, entry) = obj.iter().next()?;
            let entry_obj = entry.as_object()?;
            let kind = entry_obj.get("type").and_then(|v| v.as_str());
            if kind.is_some_and(|t| !t.eq_ignore_ascii_case("api")) {
                return None;
            }
            let key = entry_obj
                .get("key")
                .or_else(|| entry_obj.get("apiKey"))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())?;
            let base_url = entry_obj
                .get("baseURL")
                .or_else(|| entry_obj.get("base_url"))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .unwrap_or_default()
                .to_string();
            Some(ParsedApiKeyFields {
                api_key: key.to_string(),
                base_url,
                model: String::new(),
                vendor: vendor.clone(),
                claude_uses_auth_token: false,
            })
        }
        AgentProvider::Agy => None,
    }
}

fn build_api_key_json(
    provider: AgentProvider,
    api_key: &str,
    base_url: &str,
    model: &str,
    vendor: &str,
    prefer_auth_token: bool,
) -> Result<String, String> {
    let key = api_key.trim();
    if key.is_empty() {
        return Err("请输入 API Key".to_string());
    }
    let val = match provider {
        AgentProvider::Codex => {
            let mut root = serde_json::Map::new();
            root.insert(
                "auth_mode".to_string(),
                serde_json::Value::String("apikey".to_string()),
            );
            root.insert(
                "OPENAI_API_KEY".to_string(),
                serde_json::Value::String(key.to_string()),
            );
            let url = base_url.trim();
            if !url.is_empty() {
                root.insert(
                    "base_url".to_string(),
                    serde_json::Value::String(url.to_string()),
                );
            }
            let m = model.trim();
            if !m.is_empty() {
                root.insert(
                    "model".to_string(),
                    serde_json::Value::String(m.to_string()),
                );
            }
            serde_json::Value::Object(root)
        }
        AgentProvider::ClaudeCode => {
            let url = base_url.trim();
            let mut env = serde_json::Map::new();
            let key_field = if prefer_auth_token || !url.is_empty() {
                "ANTHROPIC_AUTH_TOKEN"
            } else {
                "ANTHROPIC_API_KEY"
            };
            env.insert(key_field.to_string(), serde_json::Value::String(key.to_string()));
            if !url.is_empty() {
                env.insert(
                    "ANTHROPIC_BASE_URL".to_string(),
                    serde_json::Value::String(url.to_string()),
                );
            }
            let mut root = serde_json::Map::new();
            root.insert("env".to_string(), serde_json::Value::Object(env));
            let m = model.trim();
            if !m.is_empty() {
                root.insert("model".to_string(), serde_json::Value::String(m.to_string()));
            }
            serde_json::Value::Object(root)
        }
        AgentProvider::OpenCode => {
            let v = vendor.trim().to_ascii_lowercase();
            if v.is_empty() {
                return Err("请输入供应商标识（如 openai、anthropic）".to_string());
            }
            let mut entry = serde_json::Map::new();
            entry.insert(
                "type".to_string(),
                serde_json::Value::String("api".to_string()),
            );
            entry.insert(
                "key".to_string(),
                serde_json::Value::String(key.to_string()),
            );
            let url = base_url.trim();
            if !url.is_empty() {
                entry.insert(
                    "baseURL".to_string(),
                    serde_json::Value::String(url.to_string()),
                );
            }
            let mut root = serde_json::Map::new();
            root.insert(v, serde_json::Value::Object(entry));
            serde_json::Value::Object(root)
        }
        AgentProvider::Agy => return Err("Antigravity 不支持 API Key 配置".to_string()),
    };
    serde_json::to_string_pretty(&val).map_err(|e| e.to_string())
}

struct AccountFormView {
    provider: AgentProvider,
    mode: AccountInputMode,
    name_input: Entity<InputState>,
    notes_input: Entity<InputState>,
    json_input: Entity<TextareaState>,
    api_key_input: Entity<InputState>,
    base_url_input: Entity<InputState>,
    model_input: Entity<InputState>,
    vendor_input: Entity<InputState>,
    claude_uses_auth_token: bool,
    fetched_models: Vec<String>,
    fetching_models: bool,
    model_picker_open: bool,
    model_spin_gen: u64,
    model_fetch_error: Option<String>,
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

        let extracted = extract_api_key_fields(provider, &initial_json);
        let initial_mode = if extracted.is_some() {
            AccountInputMode::ApiKey
        } else {
            AccountInputMode::OAuth
        };
        let init_key = extracted
            .as_ref()
            .map(|f| f.api_key.clone())
            .unwrap_or_default();
        let init_url = extracted
            .as_ref()
            .map(|f| f.base_url.clone())
            .unwrap_or_default();
        let init_model = extracted
            .as_ref()
            .map(|f| f.model.clone())
            .unwrap_or_default();
        let init_vendor = extracted
            .as_ref()
            .map(|f| f.vendor.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "openai".to_string());
        let claude_uses_auth_token = extracted
            .as_ref()
            .map(|f| f.claude_uses_auth_token)
            .unwrap_or(false);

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
                .rows(8)
                .soft_wrap(true);
            if initial_json.is_empty() {
                s
            } else {
                s.default_value(initial_json.clone())
            }
        });

        let key_placeholder = match provider {
            AgentProvider::ClaudeCode => "sk-ant-... 或中转站令牌",
            _ => "sk-...",
        };
        let api_key_input = cx.new(|cx| {
            let s = InputState::new(window, cx).placeholder(key_placeholder);
            if init_key.is_empty() {
                s
            } else {
                s.default_value(init_key)
            }
        });

        let url_placeholder = match provider {
            AgentProvider::Codex => "https://api.openai.com/v1（第三方中转填写，留空默认官方）",
            AgentProvider::ClaudeCode => "https://api.anthropic.com（第三方中转填写，留空默认官方）",
            _ => "https://...（自定义中转地址，选填）",
        };
        let base_url_input = cx.new(|cx| {
            let s = InputState::new(window, cx).placeholder(url_placeholder);
            if init_url.is_empty() {
                s
            } else {
                s.default_value(init_url)
            }
        });

        let model_placeholder = match provider {
            AgentProvider::Codex => "如 gpt-5.3-codex，选填",
            _ => "如 claude-sonnet-4-6，选填",
        };
        let model_input = cx.new(|cx| {
            let s = InputState::new(window, cx).placeholder(model_placeholder);
            if init_model.is_empty() {
                s
            } else {
                s.default_value(init_model)
            }
        });

        let vendor_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("如 openai、anthropic、deepseek")
                .default_value(init_vendor)
        });

        let parsed_preview = parse_json_preview(provider, &initial_json);
        let sub_json = cx.subscribe(&json_input, move |this, state, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) && this.mode == AccountInputMode::OAuth {
                let text = state.read(cx).value().to_string();
                this.parsed_preview = parse_json_preview(this.provider, &text);
                cx.notify();
            }
        });
        let sub_key = cx.subscribe(&api_key_input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) && this.mode == AccountInputMode::ApiKey {
                this.model_fetch_error = None;
                this.refresh_api_key_preview(cx);
                cx.notify();
            }
        });
        let sub_url = cx.subscribe(&base_url_input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) && this.mode == AccountInputMode::ApiKey {
                this.model_fetch_error = None;
                this.refresh_api_key_preview(cx);
                cx.notify();
            }
        });
        let sub_model = cx.subscribe(&model_input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) && this.mode == AccountInputMode::ApiKey {
                this.refresh_api_key_preview(cx);
                cx.notify();
            }
        });
        let sub_vendor = cx.subscribe(&vendor_input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) && this.mode == AccountInputMode::ApiKey {
                this.refresh_api_key_preview(cx);
                cx.notify();
            }
        });

        Self {
            provider,
            mode: initial_mode,
            name_input,
            notes_input,
            json_input,
            api_key_input,
            base_url_input,
            model_input,
            vendor_input,
            claude_uses_auth_token,
            fetched_models: Vec::new(),
            fetching_models: false,
            model_picker_open: false,
            model_spin_gen: 0,
            model_fetch_error: None,
            parsed_preview,
            is_dark,
            _subscriptions: vec![sub_json, sub_key, sub_url, sub_model, sub_vendor],
        }
    }

    fn initial_focus_handle(&self, cx: &App) -> FocusHandle {
        self.name_input.focus_handle(cx)
    }

    fn refresh_api_key_preview(&mut self, cx: &App) {
        let key = self.api_key_input.read(cx).value().to_string();
        if key.trim().is_empty() {
            self.parsed_preview = None;
            return;
        }
        let url = self.base_url_input.read(cx).value().to_string();
        let model = self.model_input.read(cx).value().to_string();
        let vendor = self.vendor_input.read(cx).value().to_string();
        match build_api_key_json(
            self.provider,
            &key,
            &url,
            &model,
            &vendor,
            self.claude_uses_auth_token,
        ) {
            Ok(json) => self.parsed_preview = parse_json_preview(self.provider, &json),
            Err(err) => self.parsed_preview = Some(Err(err)),
        }
    }

    fn set_mode(&mut self, next: AccountInputMode, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode == next {
            return;
        }
        match next {
            AccountInputMode::ApiKey => {
                // If JSON editor currently contains a recognizable API Key config, sync it into fields.
                let raw = self.json_input.read(cx).value().to_string();
                if let Some(fields) = extract_api_key_fields(self.provider, &raw) {
                    self.claude_uses_auth_token = fields.claude_uses_auth_token;
                    self.api_key_input
                        .update(cx, |s, cx| s.set_value(fields.api_key, window, cx));
                    self.base_url_input
                        .update(cx, |s, cx| s.set_value(fields.base_url, window, cx));
                    self.model_input
                        .update(cx, |s, cx| s.set_value(fields.model, window, cx));
                    if !fields.vendor.is_empty() {
                        self.vendor_input
                            .update(cx, |s, cx| s.set_value(fields.vendor, window, cx));
                    }
                }
                self.mode = next;
                self.refresh_api_key_preview(cx);
            }
            AccountInputMode::OAuth => {
                // If user filled in API Key fields, sync generated JSON into textarea only when textarea is empty.
                if self.json_input.read(cx).value().trim().is_empty() {
                    let key = self.api_key_input.read(cx).value().to_string();
                    let url = self.base_url_input.read(cx).value().to_string();
                    let model = self.model_input.read(cx).value().to_string();
                    let vendor = self.vendor_input.read(cx).value().to_string();
                    if let Ok(json) = build_api_key_json(
                        self.provider,
                        &key,
                        &url,
                        &model,
                        &vendor,
                        self.claude_uses_auth_token,
                    ) {
                        self.json_input
                            .update(cx, |s, cx| s.set_value(json, window, cx));
                    }
                }
                self.mode = next;
                let text = self.json_input.read(cx).value().to_string();
                self.parsed_preview = parse_json_preview(self.provider, &text);
            }
        }
        window.refresh();
        cx.notify();
    }

    fn fetch_model_list(&mut self, cx: &mut Context<Self>) {
        if self.fetching_models {
            return;
        }
        let api_key = self.api_key_input.read(cx).value().to_string();
        let base_url = self.base_url_input.read(cx).value().to_string();
        if api_key.trim().is_empty() {
            self.model_fetch_error = Some("请先填写 API Key".to_string());
            cx.notify();
            return;
        }
        let provider = self.provider;
        self.fetching_models = true;
        self.model_spin_gen = self.model_spin_gen.wrapping_add(1);
        self.model_fetch_error = None;
        let started = Instant::now();
        cx.notify();

        cx.spawn(async move |weak, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { provider::fetch_models(provider, &api_key, &base_url) })
                .await;
            let min_spin = Duration::from_millis(650);
            let elapsed = started.elapsed();
            if elapsed < min_spin {
                cx.background_executor().timer(min_spin - elapsed).await;
            }
            let _ = weak.update(cx, |this, cx| {
                this.fetching_models = false;
                match res {
                    Ok(models) => {
                        this.fetched_models = models;
                        this.model_picker_open = true;
                        this.model_fetch_error = None;
                    }
                    Err(err) => {
                        this.model_picker_open = false;
                        this.model_fetch_error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn build_draft(&self, cx: &App) -> Result<AccountDraft, String> {
        let auth_json = match self.mode {
            AccountInputMode::OAuth => self.json_input.read(cx).value().to_string(),
            AccountInputMode::ApiKey => {
                let key = self.api_key_input.read(cx).value().to_string();
                let url = self.base_url_input.read(cx).value().to_string();
                let model = self.model_input.read(cx).value().to_string();
                let vendor = self.vendor_input.read(cx).value().to_string();
                build_api_key_json(
                    self.provider,
                    &key,
                    &url,
                    &model,
                    &vendor,
                    self.claude_uses_auth_token,
                )?
            }
        };
        Ok(AccountDraft {
            name: self.name_input.read(cx).value().to_string(),
            notes: self.notes_input.read(cx).value().to_string(),
            auth_json,
        })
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
        let is_oauth = self.mode == AccountInputMode::OAuth;
        let current_vendor = self.vendor_input.read(cx).value().trim().to_ascii_lowercase();

        let styled_input_box = |state: &Entity<InputState>, extra: Option<AnyElement>| {
            h_flex()
                .w_full()
                .h(px(38.))
                .px_3()
                .gap_2()
                .items_center()
                .rounded(px(9.))
                .bg(p.code_bg)
                .border_1()
                .border_color(p.input_border)
                .child(
                    div().flex_1().min_w_0().child(
                        Input::new(state)
                            .w_full()
                            .appearance(false)
                            .bordered(false)
                            .text_size(px(type_scale::BODY)),
                    ),
                )
                .when_some(extra, |el, right| el.child(right))
        };

        let body: AnyElement = if is_oauth {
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
                                .h(px(164.))
                                .appearance(false)
                                .bordered(false)
                                .font_family(mono_font.clone())
                                .text_size(px(type_scale::CAPTION)),
                        ),
                )
                .into_any_element()
        } else {
            let mut fields = v_flex().w_full().gap_3p5();

            if self.provider == AgentProvider::OpenCode {
                let presets = ["openai", "anthropic", "google", "deepseek"];
                let mut preset_row = h_flex().items_center().gap_1p5();
                for (idx, preset) in presets.into_iter().enumerate() {
                    let active = current_vendor == preset;
                    preset_row = preset_row.child(
                        div()
                            .id(("vendor-preset", idx))
                            .px_2p5()
                            .h(px(26.))
                            .flex()
                            .items_center()
                            .rounded(px(6.))
                            .cursor_pointer()
                            .text_size(px(type_scale::BADGE))
                            .font_medium()
                            .when(active, |el| {
                                el.bg(p.system_blue_soft_bg)
                                    .text_color(p.system_blue_soft_text)
                            })
                            .when(!active, |el| {
                                el.bg(p.secondary_fill)
                                    .text_color(p.label_secondary)
                                    .hover(move |s| s.text_color(p.label_primary))
                            })
                            .child(preset)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.vendor_input.update(cx, |s, cx| {
                                    s.set_value(preset.to_string(), window, cx);
                                });
                                this.refresh_api_key_preview(cx);
                                cx.notify();
                            })),
                    );
                }

                fields = fields.child(
                    v_flex()
                        .gap_1p5()
                        .child(
                            h_flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .text_size(px(type_scale::BODY))
                                        .font_semibold()
                                        .text_color(p.label_primary)
                                        .ui_text("供应商"),
                                )
                                .child(preset_row),
                        )
                        .child(styled_input_box(&self.vendor_input, None)),
                );
            }

            fields = fields.child(
                v_flex()
                    .gap_1p5()
                    .child(
                        div()
                            .text_size(px(type_scale::BODY))
                            .font_semibold()
                            .text_color(p.label_primary)
                            .child("API Key"),
                    )
                    .child(styled_input_box(&self.api_key_input, None)),
            );

            fields = fields.child(
                v_flex()
                    .gap_1p5()
                    .child(
                        div()
                            .text_size(px(type_scale::BODY))
                            .font_semibold()
                            .text_color(p.label_primary)
                            .child("Base URL"),
                    )
                    .child(styled_input_box(&self.base_url_input, None)),
            );

            if matches!(self.provider, AgentProvider::Codex | AgentProvider::ClaudeCode) {
                let current_model = self.model_input.read(cx).value().trim().to_string();
                let query = current_model.to_ascii_lowercase();
                let exact_match = !query.is_empty()
                    && self
                        .fetched_models
                        .iter()
                        .any(|m| m.eq_ignore_ascii_case(&current_model));
                let visible_models: Vec<String> = if exact_match || query.is_empty() {
                    self.fetched_models.clone()
                } else {
                    self.fetched_models
                        .iter()
                        .filter(|m| m.to_ascii_lowercase().contains(&query))
                        .cloned()
                        .collect()
                };

                let fetch_icon: AnyElement = if self.fetching_models {
                    Icon::default()
                        .path("icons/refresh.svg")
                        .size(px(13.))
                        .with_animation(
                            ("model-fetch-spin", self.model_spin_gen),
                            Animation::new(Duration::from_millis(1050)).repeat(),
                            |this, delta| {
                                this.transform(Transformation::rotate(percentage(
                                    delta.clamp(0., 1.),
                                )))
                            },
                        )
                        .into_any_element()
                } else {
                    Icon::default()
                        .path("icons/refresh.svg")
                        .size(px(13.))
                        .into_any_element()
                };

                let fetch_btn = h_flex()
                    .id("form-fetch-models")
                    .px_2p5()
                    .h(px(26.))
                    .gap_1()
                    .items_center()
                    .rounded(px(7.))
                    .bg(p.system_blue_soft_bg)
                    .text_size(px(type_scale::CAPTION))
                    .font_medium()
                    .text_color(p.system_blue_soft_text)
                    .when(!self.fetching_models, |el| {
                        el.cursor_pointer()
                            .hover(move |s| s.bg(p.system_blue_soft_hover))
                            .active(|s| s.opacity(0.8))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.fetch_model_list(cx);
                            }))
                    })
                    .child(fetch_icon)
                    .ui_text("获取模型");

                let picker_toggle = (!self.fetched_models.is_empty()).then(|| {
                    let is_open = self.model_picker_open;
                    div()
                        .id("toggle-model-picker")
                        .size(px(24.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(6.))
                        .cursor_pointer()
                        .text_color(p.label_secondary)
                        .hover(move |s| s.bg(p.secondary_fill).text_color(p.label_primary))
                        .child(
                            Icon::new(if is_open {
                                LucideIcon::ChevronUp
                            } else {
                                LucideIcon::ChevronDown
                            })
                            .size(px(14.)),
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.model_picker_open = !this.model_picker_open;
                            cx.notify();
                        }))
                        .into_any_element()
                });

                let mut model_section = v_flex()
                    .gap_1p5()
                    .child(
                        h_flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(type_scale::BODY))
                                    .font_semibold()
                                    .text_color(p.label_primary)
                                    .ui_text("默认模型"),
                            )
                            .child(fetch_btn),
                    )
                    .child(styled_input_box(&self.model_input, picker_toggle));

                if let Some(err) = &self.model_fetch_error {
                    model_section = model_section.child(
                        div()
                            .text_size(px(type_scale::CAPTION))
                            .text_color(p.system_red)
                            .ui_text(err.clone()),
                    );
                }

                if self.model_picker_open && !self.fetched_models.is_empty() {
                    let row_count = visible_models.len().max(1);
                    let picker_h = ((row_count as f32) * 32.0 + 8.0).min(168.0);
                    let mut picker = v_flex().w_full().p_1();
                    if visible_models.is_empty() {
                        picker = picker.child(
                            div()
                                .px_2p5()
                                .py_2()
                                .text_size(px(type_scale::CAPTION))
                                .text_color(p.label_tertiary)
                                .ui_text("无匹配模型"),
                        );
                    } else {
                        for (idx, model_id) in visible_models.into_iter().enumerate() {
                            let selected = model_id.eq_ignore_ascii_case(&current_model);
                            let pick = model_id.clone();
                            picker = picker.child(
                                h_flex()
                                    .id(("fetched-model-item", idx))
                                    .w_full()
                                    .h(px(32.))
                                    .flex_shrink_0()
                                    .px_2p5()
                                    .gap_2()
                                    .items_center()
                                    .rounded(px(6.))
                                    .cursor_pointer()
                                    .when(selected, |el| {
                                        el.bg(p.system_blue_soft_bg)
                                            .text_color(p.system_blue_soft_text)
                                            .font_semibold()
                                    })
                                    .when(!selected, |el| {
                                        el.text_color(p.label_primary)
                                            .hover(move |s| s.bg(p.row_hover_bg))
                                    })
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(px(type_scale::CAPTION))
                                            .child(model_id),
                                    )
                                    .when(selected, |el| {
                                        el.child(Icon::new(IconName::Check).size(px(13.)))
                                    })
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.model_input.update(cx, |s, cx| {
                                            s.set_value(pick.clone(), window, cx);
                                        });
                                        this.model_picker_open = false;
                                        this.refresh_api_key_preview(cx);
                                        cx.notify();
                                    })),
                            );
                        }
                    }
                    model_section = model_section.child(
                        div()
                            .w_full()
                            .h(px(picker_h))
                            .rounded(px(9.))
                            .bg(p.group_bg)
                            .border_1()
                            .border_color(p.input_border)
                            .shadow(p.thumb_shadow())
                            .overflow_hidden()
                            .child(
                                div()
                                    .id("model-picker-scroll")
                                    .size_full()
                                    .overflow_y_scrollbar()
                                    .child(picker),
                            ),
                    );
                }

                fields = fields.child(model_section);
            }

            fields.into_any_element()
        };

        let show_preview = if is_oauth {
            self.parsed_preview.clone()
        } else {
            self.parsed_preview
                .as_ref()
                .filter(|r| r.is_err())
                .cloned()
        };

        v_flex()
            .w_full()
            .gap_3p5()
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
                            .child(styled_input_box(&self.name_input, None)),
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
                            .child(styled_input_box(&self.notes_input, None)),
                    ),
            )
            .child(body)
            .when_some(show_preview, |el, preview| {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[core::prelude::v1::test]
    fn api_key_form_round_trips_for_all_three_providers() {
        // Codex (third-party relay with Base URL + model)
        let codex_json = build_api_key_json(
            AgentProvider::Codex,
            "sk-test-codex-123456",
            "https://aiapi.icloudsky.com/v1",
            "gpt-5.3-codex",
            "",
            false,
        )
        .unwrap();
        let meta = provider::parse_auth_json(AgentProvider::Codex, &codex_json).unwrap();
        assert_eq!(meta.auth_mode, "API Key");
        assert_eq!(meta.email.as_deref(), Some("aiapi.icloudsky.com"));
        let extracted = extract_api_key_fields(AgentProvider::Codex, &codex_json).unwrap();
        assert_eq!(extracted.api_key, "sk-test-codex-123456");
        assert_eq!(extracted.base_url, "https://aiapi.icloudsky.com/v1");
        assert_eq!(extracted.model, "gpt-5.3-codex");

        // Claude Code (relay with Base URL & model)
        let cc_json = build_api_key_json(
            AgentProvider::ClaudeCode,
            "sk-ant-relay-987654",
            "https://relay.example.com/v1",
            "claude-sonnet-4-6",
            "",
            false,
        )
        .unwrap();
        let meta = provider::parse_auth_json(AgentProvider::ClaudeCode, &cc_json).unwrap();
        assert_eq!(meta.auth_mode, "API Key");
        assert_eq!(meta.email.as_deref(), Some("relay.example.com"));
        let extracted = extract_api_key_fields(AgentProvider::ClaudeCode, &cc_json).unwrap();
        assert_eq!(extracted.api_key, "sk-ant-relay-987654");
        assert_eq!(extracted.base_url, "https://relay.example.com/v1");
        assert_eq!(extracted.model, "claude-sonnet-4-6");
        assert!(extracted.claude_uses_auth_token);

        // OpenCode
        let oc_json = build_api_key_json(
            AgentProvider::OpenCode,
            "sk-ds-5555555555",
            "",
            "",
            "deepseek",
            false,
        )
        .unwrap();
        let meta = provider::parse_auth_json(AgentProvider::OpenCode, &oc_json).unwrap();
        assert_eq!(meta.auth_mode, "API Key");
        assert_eq!(meta.email.as_deref(), Some("deepseek"));
        let extracted = extract_api_key_fields(AgentProvider::OpenCode, &oc_json).unwrap();
        assert_eq!(extracted.vendor, "deepseek");
        assert_eq!(extracted.api_key, "sk-ds-5555555555");
    }
}
