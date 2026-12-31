use gpui_kit::component::input::CursorBlink;
use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{App, BoxShadow, Hsla, Window, point, px, rgb, rgba};

const UI_FAMILY: &str = "Segoe UI";
const ZH_PRIMARY: &str = "Noto Sans SC";
const ZH_FALLBACK: &str = "Microsoft YaHei UI";
static CHINESE_FAMILY: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();

pub fn chinese_family() -> &'static str {
    CHINESE_FAMILY.get().copied().unwrap_or(ZH_FALLBACK)
}

pub fn ui_font() -> gpui_kit::Font {
    static UI_FONT: std::sync::LazyLock<gpui_kit::Font> = std::sync::LazyLock::new(|| {
        let mut font = gpui_kit::font(UI_FAMILY);
        font.fallbacks = Some(gpui_kit::FontFallbacks::from_fonts(vec![
            ZH_PRIMARY.into(),
            ZH_FALLBACK.into(),
            "Microsoft YaHei".into(),
        ]));
        font
    });
    UI_FONT.clone()
}

pub fn brand_font() -> gpui_kit::Font {
    static BRAND_FONT: std::sync::LazyLock<gpui_kit::Font> = std::sync::LazyLock::new(|| {
        let mut font = gpui_kit::font("Segoe UI Variable Display");
        font.fallbacks = Some(gpui_kit::FontFallbacks::from_fonts(vec![
            "Bahnschrift".into(),
            UI_FAMILY.into(),
        ]));
        font
    });
    BRAND_FONT.clone()
}

/// Apple Human Interface Guidelines (macOS Sequoia / Apple Settings & Passwords)
/// color and elevation token system, audited against `apple-design-skill` WCAG AA (>= 4.5:1)
/// contrast floors for every readable text/control pair in both Light and Dark appearances.
#[derive(Debug, Clone, Copy)]
pub struct ApplePalette {
    pub is_dark: bool,

    // Window & Materials
    pub sidebar_bg: Hsla,
    pub canvas_bg: Hsla,
    pub group_bg: Hsla,
    pub group_border: Hsla,
    pub row_hover_bg: Hsla,
    pub row_active_bg: Hsla,
    pub row_revealed_bg: Hsla,
    pub code_panel_bg: Hsla,
    pub hairline: Hsla,
    pub sidebar_divider: Hsla,

    // Modal & Overlay
    pub overlay: Hsla,
    pub modal_bg: Hsla,
    pub modal_border: Hsla,

    // Sidebar Navigation
    pub nav_selected_bg: Hsla,
    pub nav_selected_border: Hsla,
    pub nav_selected_badge_bg: Hsla,
    pub nav_hover_bg: Hsla,
    pub icon_codex_soft_bg: Hsla,
    pub icon_codex_fg: Hsla,
    pub icon_claude_bg: Hsla,
    pub icon_claude_soft_bg: Hsla,
    pub icon_claude_fg: Hsla,
    pub icon_opencode_soft_bg: Hsla,
    pub icon_opencode_fg: Hsla,
    pub icon_totp_bg: Hsla,
    pub icon_github_soft_bg: Hsla,
    pub icon_github_fg: Hsla,

    // Typography (all readable label tiers meet >= 4.5:1 WCAG AA)
    pub label_primary: Hsla,
    pub label_secondary: Hsla,
    pub label_tertiary: Hsla,
    pub code_text_primary: Hsla,

    // System Semantic Accents (`accent_fill` / `red_fill` reach >= 4.5:1 with white text)
    pub system_blue: Hsla,
    pub accent_fill: Hsla,
    pub accent_fill_hover: Hsla,
    pub system_blue_soft_bg: Hsla,
    pub system_blue_soft_hover: Hsla,
    pub system_blue_soft_text: Hsla,
    pub system_green: Hsla,
    pub system_green_soft_bg: Hsla,
    pub system_green_soft_text: Hsla,
    pub system_orange: Hsla,
    pub system_orange_soft_bg: Hsla,
    pub system_orange_text: Hsla,
    pub system_purple_soft_bg: Hsla,
    pub system_purple_text: Hsla,
    pub system_teal_soft_bg: Hsla,
    pub system_teal_text: Hsla,
    pub system_red: Hsla,
    pub red_fill: Hsla,
    pub red_fill_hover: Hsla,
    pub system_red_soft_bg: Hsla,

    // Controls
    pub secondary_fill: Hsla,
    pub secondary_fill_hover: Hsla,
    pub segmented_trough: Hsla,
    pub segmented_thumb: Hsla,
    pub input_bg: Hsla,
    pub input_border: Hsla,
    pub code_bg: Hsla,
    pub progress_track: Hsla,
}

impl ApplePalette {
    pub fn for_mode(is_dark: bool) -> Self {
        if is_dark {
            Self::dark()
        } else {
            Self::light()
        }
    }

    pub fn light() -> Self {
        Self {
            is_dark: false,

            sidebar_bg: rgb(0xFFFFFF).into(),
            canvas_bg: rgb(0xF6F8FC).into(),
            group_bg: rgb(0xFFFFFF).into(),
            group_border: rgb(0xE3E8F0).into(),
            row_hover_bg: rgba(0x3563D309).into(),
            row_active_bg: rgba(0x10A37F0B).into(),
            row_revealed_bg: rgba(0x345EE509).into(),
            code_panel_bg: rgb(0xFFFFFF).into(),
            hairline: rgba(0x42547819).into(),
            sidebar_divider: rgba(0x00000016).into(),

            overlay: rgba(0x121A2B80).into(),
            modal_bg: rgb(0xFFFFFF).into(),
            modal_border: rgba(0x0000001C).into(),

            nav_selected_bg: rgba(0x345EE50D).into(),
            nav_selected_border: rgba(0x345EE52E).into(),
            nav_selected_badge_bg: rgba(0x345EE514).into(),
            nav_hover_bg: rgba(0x0000000B).into(),
            icon_codex_soft_bg: rgba(0x18181B12).into(),
            icon_codex_fg: rgb(0x18181B).into(),
            icon_claude_bg: rgb(0xD97757).into(),
            icon_claude_soft_bg: rgba(0xD977571C).into(),
            icon_claude_fg: rgb(0xBE5A39).into(),
            icon_opencode_soft_bg: rgba(0x18233814).into(),
            icon_opencode_fg: rgb(0x182338).into(),
            icon_totp_bg: rgb(0x345EE5).into(),
            icon_github_soft_bg: rgba(0x18233814).into(),
            icon_github_fg: rgb(0x182338).into(),

            label_primary: rgb(0x111827).into(),
            label_secondary: rgb(0x414C5E).into(),
            label_tertiary: rgb(0x566175).into(),
            code_text_primary: rgb(0x182338).into(),

            // `apple-design-skill` tokens.md computed fills:
            // #FFFFFF on #0071EC = 4.59:1 | #FFFFFF on #DE332A = 4.55:1
            system_blue: rgb(0x345EE5).into(),
            accent_fill: rgb(0x345EE5).into(),
            accent_fill_hover: rgb(0x244BC8).into(),
            system_blue_soft_bg: rgba(0x345EE519).into(),
            system_blue_soft_hover: rgba(0x345EE529).into(),
            system_blue_soft_text: rgb(0x274FCD).into(),
            system_green: rgb(0x139763).into(),
            system_green_soft_bg: rgba(0x0FA8751F).into(),
            system_green_soft_text: rgb(0x087650).into(),
            system_orange: rgb(0xFF9500).into(),
            system_orange_soft_bg: rgba(0xFF950018).into(),
            system_orange_text: rgb(0x9A4E00).into(),
            system_purple_soft_bg: rgba(0x8944AB1A).into(),
            system_purple_text: rgb(0x7B2CBF).into(),
            system_teal_soft_bg: rgba(0x0D94881A).into(),
            system_teal_text: rgb(0x0F766E).into(),
            system_red: rgb(0xE4474D).into(),
            red_fill: rgb(0xDE332A).into(),
            red_fill_hover: rgb(0xC22820).into(),
            system_red_soft_bg: rgba(0xE4474D18).into(),

            secondary_fill: rgba(0x0000000B).into(),
            secondary_fill_hover: rgba(0x42547819).into(),
            segmented_trough: rgba(0x48628D13).into(),
            segmented_thumb: rgb(0xFFFFFF).into(),
            input_bg: rgb(0xFFFFFF).into(),
            input_border: rgba(0x334E792D).into(),
            code_bg: rgb(0xF6F7F9).into(),
            progress_track: rgba(0x42547819).into(),
        }
    }

    pub fn dark() -> Self {
        Self {
            is_dark: true,

            sidebar_bg: rgb(0x1C1D22).into(),
            canvas_bg: rgb(0x15161A).into(),
            group_bg: rgb(0x222227).into(),
            group_border: rgba(0xFFFFFF14).into(),
            row_hover_bg: rgba(0xFFFFFF08).into(),
            row_active_bg: rgba(0x10A37F14).into(),
            row_revealed_bg: rgba(0x0A84FF10).into(),
            code_panel_bg: rgb(0x1A1B20).into(),
            hairline: rgba(0xFFFFFF14).into(),
            sidebar_divider: rgba(0xFFFFFF16).into(),

            overlay: rgba(0x00000078).into(),
            modal_bg: rgb(0x26262C).into(),
            modal_border: rgba(0xFFFFFF20).into(),

            nav_selected_bg: rgba(0x0A84FF1A).into(),
            nav_selected_border: rgba(0x52ACFF3A).into(),
            nav_selected_badge_bg: rgba(0x0A84FF22).into(),
            nav_hover_bg: rgba(0xFFFFFF0D).into(),
            icon_codex_soft_bg: rgba(0xFFFFFF16).into(),
            icon_codex_fg: rgb(0xF5F5F7).into(),
            icon_claude_bg: rgb(0xD97757).into(),
            icon_claude_soft_bg: rgba(0xD977572E).into(),
            icon_claude_fg: rgb(0xF09B7E).into(),
            icon_opencode_soft_bg: rgba(0xFFFFFF18).into(),
            icon_opencode_fg: rgb(0xF5F5F7).into(),
            icon_totp_bg: rgb(0x0974DF).into(),
            icon_github_soft_bg: rgba(0xFFFFFF1A).into(),
            icon_github_fg: rgb(0xF5F5F7).into(),

            // Verified WCAG AA contrast ratios on #222227 / #1F2024:
            label_primary: rgb(0xF5F5F7).into(),
            label_secondary: rgb(0xC1C6D0).into(),
            label_tertiary: rgb(0xABB2C0).into(),
            code_text_primary: rgb(0xF5F5F7).into(),

            // `apple-design-skill` tokens.md computed fills:
            // #FFFFFF on #0974DF = 4.59:1 | #FFFFFF on #D83B31 = 4.58:1
            system_blue: rgb(0x0A84FF).into(),
            accent_fill: rgb(0x0974DF).into(),
            accent_fill_hover: rgb(0x1C84ED).into(),
            system_blue_soft_bg: rgba(0x0A84FF28).into(),
            system_blue_soft_hover: rgba(0x0A84FF3A).into(),
            system_blue_soft_text: rgb(0x52ACFF).into(),
            system_green: rgb(0x30D158).into(),
            system_green_soft_bg: rgba(0x30D15824).into(),
            system_green_soft_text: rgb(0x4ADE80).into(),
            system_orange: rgb(0xFF9F0A).into(),
            system_orange_soft_bg: rgba(0xFF9F0A24).into(),
            system_orange_text: rgb(0xFFB84D).into(),
            system_purple_soft_bg: rgba(0xBF5AF228).into(),
            system_purple_text: rgb(0xD896FF).into(),
            system_teal_soft_bg: rgba(0x2DD4BF24).into(),
            system_teal_text: rgb(0x5EEAD4).into(),
            system_red: rgb(0xFF453A).into(),
            red_fill: rgb(0xD83B31).into(),
            red_fill_hover: rgb(0xE64B40).into(),
            system_red_soft_bg: rgba(0xFF453A26).into(),

            secondary_fill: rgba(0xFFFFFF12).into(),
            secondary_fill_hover: rgba(0xFFFFFF1E).into(),
            segmented_trough: rgba(0x0000003C).into(),
            segmented_thumb: rgb(0x3A3A40).into(),
            input_bg: rgb(0x1A1A1F).into(),
            input_border: rgba(0xFFFFFF22).into(),
            code_bg: rgb(0x141418).into(),
            progress_track: rgba(0xFFFFFF18).into(),
        }
    }

    pub fn group_shadow(&self) -> Vec<BoxShadow> {
        if self.is_dark {
            vec![]
        } else {
            vec![BoxShadow {
                color: rgba(0x0000000B).into(),
                offset: point(px(0.), px(1.)),
                blur_radius: px(4.),
                spread_radius: px(0.),
                inset: false,
            }]
        }
    }

    pub fn modal_shadow(&self) -> Vec<BoxShadow> {
        if self.is_dark {
            vec![
                BoxShadow {
                    color: rgba(0x00000070).into(),
                    offset: point(px(0.), px(16.)),
                    blur_radius: px(40.),
                    spread_radius: px(0.),
                    inset: false,
                },
                BoxShadow {
                    color: rgba(0x00000040).into(),
                    offset: point(px(0.), px(4.)),
                    blur_radius: px(12.),
                    spread_radius: px(0.),
                    inset: false,
                },
            ]
        } else {
            vec![
                BoxShadow {
                    color: rgba(0x0000002B).into(),
                    offset: point(px(0.), px(18.)),
                    blur_radius: px(42.),
                    spread_radius: px(0.),
                    inset: false,
                },
                BoxShadow {
                    color: rgba(0x42547819).into(),
                    offset: point(px(0.), px(4.)),
                    blur_radius: px(12.),
                    spread_radius: px(0.),
                    inset: false,
                },
            ]
        }
    }

    pub fn thumb_shadow(&self) -> Vec<BoxShadow> {
        if self.is_dark {
            vec![
                BoxShadow {
                    color: rgba(0x00000044).into(),
                    offset: point(px(0.), px(1.)),
                    blur_radius: px(2.),
                    spread_radius: px(0.),
                    inset: false,
                },
                BoxShadow {
                    color: rgba(0x334E792D).into(),
                    offset: point(px(0.), px(2.)),
                    blur_radius: px(5.),
                    spread_radius: px(0.),
                    inset: false,
                },
            ]
        } else {
            vec![
                BoxShadow {
                    color: rgba(0x00000018).into(),
                    offset: point(px(0.), px(1.)),
                    blur_radius: px(2.),
                    spread_radius: px(0.),
                    inset: false,
                },
                BoxShadow {
                    color: rgba(0x0000000D).into(),
                    offset: point(px(0.), px(2.)),
                    blur_radius: px(6.),
                    spread_radius: px(0.),
                    inset: false,
                },
            ]
        }
    }
}

pub fn apply_theme(is_dark: bool, window: Option<&mut Window>, cx: &mut App) {
    CHINESE_FAMILY.get_or_init(|| {
        if cx.text_system().all_font_names().iter().any(|name| name.eq_ignore_ascii_case(ZH_PRIMARY)) {
            ZH_PRIMARY
        } else {
            ZH_FALLBACK
        }
    });
    let mode = if is_dark {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    Theme::change(mode, window, cx);

    let p = ApplePalette::for_mode(is_dark);
    Theme::update(cx, |theme| {
        #[cfg(target_os = "windows")]
        {
            theme.font_family = UI_FAMILY.into();
            theme.mono_font_family = "Consolas".into();
        }
        theme.colors.background = p.canvas_bg;
        theme.colors.foreground = p.label_primary;
        // Keep input placeholder gentle so empty fields look quiet and clearly distinct from entered values.
        theme.colors.muted_foreground = if is_dark {
            rgb(0xA1A7B2).into()
        } else {
            rgb(0x616D80).into()
        };
        theme.colors.border = p.group_border;
        theme.colors.input = p.input_border;
        theme.colors.ring = p.system_blue.opacity(0.24);
        theme.colors.overlay = p.overlay;
        theme.colors.popover = p.modal_bg;
        theme.colors.popover_foreground = p.label_primary;
        theme.colors.sidebar = p.sidebar_bg;
        theme.colors.sidebar_border = p.sidebar_divider;
        theme.colors.sidebar_foreground = p.label_primary;
        theme.colors.title_bar = p.canvas_bg;
        theme.colors.title_bar_border = p.hairline;
        theme.colors.primary = p.accent_fill;
        theme.colors.primary_hover = p.accent_fill_hover;
        theme.colors.primary_foreground = rgb(0xFFFFFF).into();
        theme.colors.secondary = p.secondary_fill;
        theme.colors.secondary_hover = p.secondary_fill_hover;
        theme.colors.secondary_foreground = p.label_primary;
        theme.colors.success = p.system_green;
        theme.colors.danger = p.red_fill;
        theme.colors.danger_hover = p.red_fill_hover;
        theme.colors.danger_foreground = rgb(0xFFFFFF).into();
        theme.cursor_blink = CursorBlink::steady();
        theme.radius = px(9.);
        theme.radius_lg = px(14.);
    });
    cx.refresh_windows();
}
