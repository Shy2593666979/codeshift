use crate::ui::app::*;

const SETTING_SIDEBAR_AGENT_ORDER: &str = "sidebar_agent_order";
const SETTING_SIDEBAR_TOOL_ORDER: &str = "sidebar_tool_order";
const LONG_PRESS_MS: u64 = 220;

const DEFAULT_AGENT_ORDER: [AgentProvider; 4] = [
    AgentProvider::Codex,
    AgentProvider::ClaudeCode,
    AgentProvider::Agy,
    AgentProvider::OpenCode,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum SidebarTool {
    Usage,
    Totp,
    Schedule,
    Trigger,
    Cli,
    Migration,
}

impl SidebarTool {
    const ALL: [Self; 6] = [
        Self::Totp,
        Self::Schedule,
        Self::Trigger,
        Self::Cli,
        Self::Migration,
        Self::Usage,
    ];

    fn id(self) -> &'static str {
        match self {
            Self::Usage => "usage",
            Self::Totp => "totp",
            Self::Schedule => "schedule",
            Self::Trigger => "trigger",
            Self::Cli => "cli",
            Self::Migration => "migration",
        }
    }

    fn from_id(id: &str) -> Option<Self> {
        match id {
            "usage" => Some(Self::Usage),
            "totp" => Some(Self::Totp),
            "schedule" => Some(Self::Schedule),
            "trigger" => Some(Self::Trigger),
            "cli" => Some(Self::Cli),
            "migration" => Some(Self::Migration),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SidebarGroup {
    Agents,
    Tools,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum SidebarItem {
    Agent(AgentProvider),
    Tool(SidebarTool),
}

impl SidebarItem {
    fn group(self) -> SidebarGroup {
        match self {
            Self::Agent(_) => SidebarGroup::Agents,
            Self::Tool(_) => SidebarGroup::Tools,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct SidebarDrag {
    item: SidebarItem,
    origin_index: usize,
    origin_y: f32,
    current_y: f32,
    row_step: f32,
    active: bool,
    moved: bool,
}

pub(crate) struct SidebarState {
    pub(crate) agent_order: Vec<AgentProvider>,
    pub(crate) tool_order: Vec<SidebarTool>,
    drag: Option<SidebarDrag>,
    floating_item: Option<SidebarItem>,
    visual_y: HashMap<SidebarItem, f32>,
    lift_t: f32,
    animating: bool,
    last_row_step: f32,
    press_token: u64,
    suppress_click: bool,
}

impl SidebarState {
    pub(crate) fn load(db: &Database) -> Self {
        let agent_order = parse_agent_order(
            db.get_setting(SETTING_SIDEBAR_AGENT_ORDER)
                .as_deref()
                .unwrap_or(""),
        );
        let tool_order = parse_tool_order(
            db.get_setting(SETTING_SIDEBAR_TOOL_ORDER)
                .as_deref()
                .unwrap_or(""),
        );
        Self {
            agent_order,
            tool_order,
            drag: None,
            floating_item: None,
            visual_y: HashMap::new(),
            lift_t: 0.0,
            animating: false,
            last_row_step: 44.0,
            press_token: 0,
            suppress_click: false,
        }
    }

    fn active_drag(&self) -> Option<SidebarDrag> {
        self.drag.filter(|d| d.active)
    }

    fn group_len(&self, group: SidebarGroup) -> usize {
        match group {
            SidebarGroup::Agents => self.agent_order.len(),
            SidebarGroup::Tools => self.tool_order.len(),
        }
    }

    fn index_of(&self, item: SidebarItem) -> Option<usize> {
        match item {
            SidebarItem::Agent(a) => self.agent_order.iter().position(|x| *x == a),
            SidebarItem::Tool(t) => self.tool_order.iter().position(|x| *x == t),
        }
    }

    fn snapshot_group_positions(&mut self, group: SidebarGroup, row_step: f32) {
        self.last_row_step = row_step;
        match group {
            SidebarGroup::Agents => {
                for (i, &a) in self.agent_order.iter().enumerate() {
                    self.visual_y
                        .entry(SidebarItem::Agent(a))
                        .or_insert(i as f32 * row_step);
                }
            }
            SidebarGroup::Tools => {
                for (i, &t) in self.tool_order.iter().enumerate() {
                    self.visual_y
                        .entry(SidebarItem::Tool(t))
                        .or_insert(i as f32 * row_step);
                }
            }
        }
    }

    fn step_animation(&mut self, dt_secs: f32) -> bool {
        let dt = dt_secs.clamp(0.001, 0.05);
        let active_drag = self.active_drag();
        let target_lift = if active_drag.is_some() { 1.0 } else { 0.0 };
        let lift_alpha = 1.0 - (-dt * 22.0).exp();
        self.lift_t += (target_lift - self.lift_t) * lift_alpha;
        if (target_lift - self.lift_t).abs() < 0.005 {
            self.lift_t = target_lift;
        }

        let pos_alpha = 1.0 - (-dt * 24.0).exp();
        let row_step = self.last_row_step;
        let mut any_moving = (target_lift - self.lift_t).abs() >= 0.005;

        let keys: Vec<SidebarItem> = self.visual_y.keys().copied().collect();
        for item in keys {
            if active_drag.is_some_and(|d| d.item == item) {
                any_moving = true;
                continue;
            }
            let Some(idx) = self.index_of(item) else {
                self.visual_y.remove(&item);
                continue;
            };
            let target_y = idx as f32 * row_step;
            if let Some(cur) = self.visual_y.get_mut(&item) {
                *cur += (target_y - *cur) * pos_alpha;
                if (target_y - *cur).abs() < 0.25 {
                    *cur = target_y;
                } else {
                    any_moving = true;
                }
            }
        }

        if active_drag.is_none() && !any_moving {
            self.visual_y.clear();
            self.floating_item = None;
            self.lift_t = 0.0;
            self.animating = false;
            return false;
        }
        true
    }

    fn save_group(&self, db: &Database, group: SidebarGroup) {
        match group {
            SidebarGroup::Agents => {
                let raw = self
                    .agent_order
                    .iter()
                    .map(|a| a.id())
                    .collect::<Vec<_>>()
                    .join(",");
                let _ = db.set_setting(SETTING_SIDEBAR_AGENT_ORDER, &raw);
            }
            SidebarGroup::Tools => {
                let raw = self
                    .tool_order
                    .iter()
                    .map(|t| t.id())
                    .collect::<Vec<_>>()
                    .join(",");
                let _ = db.set_setting(SETTING_SIDEBAR_TOOL_ORDER, &raw);
            }
        }
    }
}

fn parse_agent_order(raw: &str) -> Vec<AgentProvider> {
    let mut order = Vec::with_capacity(DEFAULT_AGENT_ORDER.len());
    for part in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        let agent = match part {
            "codex" => Some(AgentProvider::Codex),
            "claude-code" => Some(AgentProvider::ClaudeCode),
            "agy" => Some(AgentProvider::Agy),
            "opencode" => Some(AgentProvider::OpenCode),
            _ => None,
        };
        if let Some(a) = agent
            && !order.contains(&a)
        {
            order.push(a);
        }
    }
    for a in DEFAULT_AGENT_ORDER {
        if !order.contains(&a) {
            order.push(a);
        }
    }
    order
}

fn parse_tool_order(raw: &str) -> Vec<SidebarTool> {
    let mut order = Vec::with_capacity(SidebarTool::ALL.len());
    for part in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(t) = SidebarTool::from_id(part)
            && !order.contains(&t)
        {
            order.push(t);
        }
    }
    for t in SidebarTool::ALL {
        if !order.contains(&t) {
            order.push(t);
        }
    }
    order
}

fn reorder_within_group<T: PartialEq>(list: &mut Vec<T>, item: &T, origin_index: usize, steps: isize) -> bool {
    let len = list.len();
    if len <= 1 {
        return false;
    }
    let Some(current_idx) = list.iter().position(|x| x == item) else {
        return false;
    };
    let target_idx = (origin_index as isize + steps).clamp(0, (len - 1) as isize) as usize;
    if current_idx == target_idx {
        return false;
    }
    let moved = list.remove(current_idx);
    list.insert(target_idx, moved);
    true
}

fn render_drag_grip(color: Hsla) -> impl IntoElement {
    let dot = move || div().size(px(2.5)).rounded_full().bg(color);
    v_flex()
        .gap(px(2.5))
        .px_1()
        .child(h_flex().gap(px(2.5)).child(dot()).child(dot()))
        .child(h_flex().gap(px(2.5)).child(dot()).child(dot()))
        .child(h_flex().gap(px(2.5)).child(dot()).child(dot()))
}

impl CodeShiftApp {
    fn ensure_sidebar_animating(&mut self, cx: &mut Context<Self>) {
        if self.sidebar.animating {
            return;
        }
        self.sidebar.animating = true;
        cx.spawn(async move |weak, cx| {
            let mut last = Instant::now();
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(8))
                    .await;
                let now = Instant::now();
                let dt = now.duration_since(last).as_secs_f32();
                last = now;
                let keep_going = weak
                    .update(cx, |this, cx| {
                        let alive = this.sidebar.step_animation(dt);
                        cx.notify();
                        alive
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        })
        .detach();
    }

    fn start_sidebar_press(
        &mut self,
        item: SidebarItem,
        origin_index: usize,
        origin_y: f32,
        row_step: f32,
        cx: &mut Context<Self>,
    ) {
        self.sidebar.suppress_click = false;
        self.sidebar.press_token = self.sidebar.press_token.wrapping_add(1);
        let token = self.sidebar.press_token;
        self.sidebar.drag = Some(SidebarDrag {
            item,
            origin_index,
            origin_y,
            current_y: origin_y,
            row_step,
            active: false,
            moved: false,
        });
        cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(LONG_PRESS_MS))
                .await;
            let _ = weak.update(cx, |this, cx| {
                if this.sidebar.press_token == token
                    && let Some(mut drag) = this.sidebar.drag
                {
                    drag.active = true;
                    drag.origin_y = drag.current_y;
                    this.sidebar.drag = Some(drag);
                    this.sidebar.floating_item = Some(drag.item);
                    this.sidebar
                        .snapshot_group_positions(drag.item.group(), drag.row_step);
                    this.ensure_sidebar_animating(cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn handle_sidebar_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        cx: &mut Context<Self>,
    ) {
        let Some(mut drag) = self.sidebar.drag else {
            return;
        };
        let cur_y = f32::from(event.position.y);
        drag.current_y = cur_y;
        let delta_y = cur_y - drag.origin_y;
        if !drag.active {
            if delta_y.abs() > 8. {
                self.sidebar.press_token = self.sidebar.press_token.wrapping_add(1);
                self.sidebar.drag = None;
            } else {
                self.sidebar.drag = Some(drag);
            }
            return;
        }
        let len = self.sidebar.group_len(drag.item.group());
        let max_y = (len.saturating_sub(1) as f32) * drag.row_step;
        let floating_y = (drag.origin_index as f32 * drag.row_step + delta_y).clamp(0.0, max_y);
        self.sidebar.visual_y.insert(drag.item, floating_y);

        let target_idx = (floating_y / drag.row_step)
            .round()
            .clamp(0.0, len.saturating_sub(1) as f32) as isize;
        let steps = target_idx - drag.origin_index as isize;
        let changed = match drag.item {
            SidebarItem::Agent(agent) => reorder_within_group(
                &mut self.sidebar.agent_order,
                &agent,
                drag.origin_index,
                steps,
            ),
            SidebarItem::Tool(tool) => reorder_within_group(
                &mut self.sidebar.tool_order,
                &tool,
                drag.origin_index,
                steps,
            ),
        };
        if changed {
            drag.moved = true;
        }
        self.sidebar.drag = Some(drag);
        cx.notify();
    }

    pub(crate) fn handle_sidebar_mouse_up(&mut self, cx: &mut Context<Self>) {
        self.sidebar.press_token = self.sidebar.press_token.wrapping_add(1);
        let Some(drag) = self.sidebar.drag.take() else {
            return;
        };
        if drag.active {
            self.sidebar.suppress_click = true;
            if drag.moved {
                self.sidebar.save_group(&self.db, drag.item.group());
            }
            self.ensure_sidebar_animating(cx);
            cx.notify();
        }
    }

    fn render_sidebar_nav_item(
        &self,
        id: &'static str,
        item: SidebarItem,
        index: usize,
        row_step: f32,
        selected: bool,
        icon: AnyElement,
        label: &'static str,
        count: usize,
        target: NavPage,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let p = self.palette();
        let active_drag = self.sidebar.active_drag();
        let is_dragging = active_drag.is_some_and(|d| d.item == item);
        let is_floating = self.sidebar.floating_item == Some(item);
        let lift_t = if is_floating { self.sidebar.lift_t } else { 0.0 };
        let is_same_group_dragging = active_drag.is_some_and(|d| d.item.group() == item.group());
        let floating_bg: Hsla = if p.is_dark {
            rgba(0x283244F2).into()
        } else {
            rgba(0xFFFFFFFA).into()
        };
        let lift_shadow = vec![
            BoxShadow {
                color: hsla(0., 0., 0., if p.is_dark { 0.42 } else { 0.14 } * lift_t),
                offset: point(px(0.), px(6. * lift_t)),
                blur_radius: px(16. * lift_t),
                spread_radius: px(0.),
                inset: false,
            },
            BoxShadow {
                color: hsla(0., 0., 0., if p.is_dark { 0.24 } else { 0.06 } * lift_t),
                offset: point(px(0.), px(1.5 * lift_t)),
                blur_radius: px(4. * lift_t),
                spread_radius: px(0.),
                inset: false,
            },
        ];

        h_flex()
            .id(id)
            .relative()
            .w_full()
            .h(px(40.))
            .flex_shrink_0()
            .px_2p5()
            .items_center()
            .justify_between()
            .rounded(px(9.))
            .border_1()
            .when(lift_t > 0.02, |el| {
                el.when(is_dragging, |e| e.cursor_grabbing())
                    .when(!is_dragging, |e| e.cursor_pointer())
                    .bg(floating_bg)
                    .border_color(p.system_blue)
                    .shadow(lift_shadow)
            })
            .when(lift_t <= 0.02, |el| {
                el.cursor_pointer()
                    .when(selected, |el| {
                        el.bg(p.nav_selected_bg)
                            .border_color(p.nav_selected_border)
                            .child(
                                div()
                                    .absolute()
                                    .left(px(0.))
                                    .top(px(10.))
                                    .bottom(px(10.))
                                    .w(px(3.))
                                    .rounded_full()
                                    .bg(p.system_blue),
                            )
                    })
                    .when(!selected, |el| {
                        el.border_color(rgba(0x00000000))
                            .when(!is_same_group_dragging, |el| {
                                el.hover(move |s| s.bg(p.nav_hover_bg))
                            })
                    })
                    .active(|s| s.opacity(0.84))
            })
            .child(
                h_flex()
                    .items_center()
                    .gap_2p5()
                    .child(icon)
                    .child(
                        div()
                            .text_size(px(type_scale::NAV))
                            .when(selected || is_floating, |t| t.font_semibold())
                            .when(!selected && !is_floating, |t| t.font_medium())
                            .text_color(if selected || is_floating {
                                p.system_blue_soft_text
                            } else {
                                p.label_primary
                            })
                            .ui_text(label),
                    ),
            )
            .when(lift_t > 0.05, |el| {
                el.child(div().opacity(lift_t).child(render_drag_grip(p.system_blue_soft_text)))
            })
            .when(lift_t <= 0.05 && count > 0, |el| {
                el.child(
                    div()
                        .when(selected, |b| {
                            b.px_1p5()
                                .py(px(1.))
                                .rounded(px(999.))
                                .bg(p.nav_selected_badge_bg)
                                .text_size(px(type_scale::BADGE))
                                .font_semibold()
                                .text_color(p.system_blue_soft_text)
                        })
                        .when(!selected, |b| {
                            b.pr_0p5()
                                .text_size(px(type_scale::CAPTION))
                                .font_semibold()
                                .text_color(p.label_tertiary)
                        })
                        .child(count.to_string()),
                )
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    this.start_sidebar_press(
                        item,
                        index,
                        f32::from(event.position.y),
                        row_step,
                        cx,
                    );
                }),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if this.sidebar.suppress_click {
                    this.sidebar.suppress_click = false;
                    return;
                }
                this.set_page(target, cx);
            }))
    }

    fn render_sidebar_agent_item(
        &self,
        agent: AgentProvider,
        index: usize,
        row_step: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let p = self.palette();
        let selected = self.page == NavPage::Agent(agent);
        let count = self.accounts_for(agent).len();
        let id = match agent {
            AgentProvider::Codex => "nav-codex",
            AgentProvider::ClaudeCode => "nav-claude-code",
            AgentProvider::OpenCode => "nav-opencode",
            AgentProvider::Agy => "nav-agy",
        };
        let icon_fg = match agent {
            AgentProvider::Codex => p.icon_codex_fg,
            AgentProvider::ClaudeCode => p.icon_claude_fg,
            AgentProvider::OpenCode => p.icon_opencode_fg,
            AgentProvider::Agy => rgb(0x4385ed).into(),
        };
        let icon = div()
            .size(px(type_scale::NAV_ICON))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .text_color(icon_fg)
            .child(render_agent_logo(agent, type_scale::NAV_ICON, p.is_dark))
            .into_any_element();

        self.render_sidebar_nav_item(
            id,
            SidebarItem::Agent(agent),
            index,
            row_step,
            selected,
            icon,
            agent.display_name(),
            count,
            NavPage::Agent(agent),
            cx,
        )
    }

    fn render_sidebar_tool_item(
        &self,
        tool: SidebarTool,
        index: usize,
        row_step: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let p = self.palette();
        let tool_icon = |el: AnyElement| {
            div()
                .size(px(type_scale::NAV_ICON))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .text_color(p.system_blue_soft_text)
                .child(el)
                .into_any_element()
        };
        let (id, label, count, target, icon_el) = match tool {
            SidebarTool::Usage => (
                "nav-usage",
                "用量统计",
                0,
                NavPage::Usage,
                Icon::new(LucideIcon::ChartColumn)
                    .size(px(type_scale::NAV_ICON))
                    .into_any_element(),
            ),
            SidebarTool::Totp => (
                "nav-totp",
                "2FA 验证",
                self.totps.len(),
                NavPage::Totp,
                Icon::default()
                    .path(LOGO_2FA)
                    .size(px(type_scale::NAV_ICON))
                    .into_any_element(),
            ),
            SidebarTool::Schedule => (
                "nav-schedule",
                "定时任务",
                0,
                NavPage::Schedule,
                Icon::new(LucideIcon::Calendar)
                    .size(px(type_scale::NAV_ICON))
                    .into_any_element(),
            ),
            SidebarTool::Trigger => (
                "nav-trigger",
                "每日触发",
                0,
                NavPage::Trigger,
                Icon::new(LucideIcon::Clock)
                    .size(px(type_scale::NAV_ICON))
                    .into_any_element(),
            ),
            SidebarTool::Cli => (
                "cli-nav",
                "CLI 命令",
                self.cli.commands.len(),
                NavPage::Cli,
                Icon::default()
                    .path("icons/cli.svg")
                    .size(px(type_scale::NAV_ICON))
                    .into_any_element(),
            ),
            SidebarTool::Migration => (
                "migration-nav",
                "数据迁移",
                0,
                NavPage::Migration,
                Icon::new(LucideIcon::HardDrive)
                    .size(px(type_scale::NAV_ICON))
                    .into_any_element(),
            ),
        };
        self.render_sidebar_nav_item(
            id,
            SidebarItem::Tool(tool),
            index,
            row_step,
            self.page == target,
            tool_icon(icon_el),
            label,
            count,
            target,
            cx,
        )
    }

    pub(crate) fn render_sidebar(&self, compact: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette();
        let settings_selected = self.page == NavPage::Settings;

        let row_gap = if compact { 1. } else { 4. };
        let row_step = 40. + row_gap;
        let active_drag = self.sidebar.active_drag();
        let active_drag_group = active_drag.map(|d| d.item.group());
        let floating_item = self.sidebar.floating_item;
        let lift_t = self.sidebar.lift_t;

        let build_group_list = |group: SidebarGroup,
                                items: Vec<(SidebarItem, usize, AnyElement)>|
         -> AnyElement {
            let len = items.len();
            let total_h = (len as f32 * 40.) + (len.saturating_sub(1) as f32 * row_gap);
            let mut container = div().relative().w_full().h(px(total_h));

            // Recessed drop-slot placeholder behind the floating card
            if let Some(drag) = active_drag
                && drag.item.group() == group
                && let Some(slot_idx) = self.sidebar.index_of(drag.item)
            {
                container = container.child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .top(px(slot_idx as f32 * row_step))
                        .h(px(40.))
                        .rounded(px(9.))
                        .bg(p.nav_selected_bg)
                        .border_1()
                        .border_color(p.nav_selected_border)
                        .opacity(0.65 * lift_t),
                );
            }

            let mut floating_el: Option<AnyElement> = None;
            for (item, idx, el) in items {
                let y = self
                    .sidebar
                    .visual_y
                    .get(&item)
                    .copied()
                    .unwrap_or(idx as f32 * row_step);
                let positioned = div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(y))
                    .h(px(40.))
                    .child(el)
                    .into_any_element();
                if floating_item == Some(item) {
                    floating_el = Some(positioned);
                } else {
                    container = container.child(positioned);
                }
            }
            // Render the floating card last so it always glides smoothly above siblings
            if let Some(el) = floating_el {
                container = container.child(el);
            }
            container.into_any_element()
        };

        let agent_items: Vec<(SidebarItem, usize, AnyElement)> = self
            .sidebar
            .agent_order
            .clone()
            .into_iter()
            .enumerate()
            .map(|(idx, agent)| {
                (
                    SidebarItem::Agent(agent),
                    idx,
                    self.render_sidebar_agent_item(agent, idx, row_step, cx)
                        .into_any_element(),
                )
            })
            .collect();
        let tool_items: Vec<(SidebarItem, usize, AnyElement)> = self
            .sidebar
            .tool_order
            .clone()
            .into_iter()
            .enumerate()
            .map(|(idx, tool)| {
                (
                    SidebarItem::Tool(tool),
                    idx,
                    self.render_sidebar_tool_item(tool, idx, row_step, cx)
                        .into_any_element(),
                )
            })
            .collect();
        let agent_list = build_group_list(SidebarGroup::Agents, agent_items);
        let tool_list = build_group_list(SidebarGroup::Tools, tool_items);

        // Flush edge-to-edge full-height sidebar integrated directly into the window
        v_flex()
            .w(px(SIDEBAR_WIDTH))
            .flex_shrink_0()
            .h_full()
            .bg(p.sidebar_bg)
            .border_r_1()
            .border_color(p.sidebar_divider)
            .px(px(12.))
            .pt(px(if compact { 12. } else { 22. }))
            .pb(px(if compact { 8. } else { 12. }))
            .justify_between()
            .child(
                v_flex().flex_1().min_h_0().overflow_y_scrollbar()
                    // Brand Header (draggable)
                    .child({
                        let brand_ink = if p.is_dark {
                            p.label_primary
                        } else {
                            rgb(0x111032).into()
                        };
                        h_flex()
                            .w_full()
                            .px_2()
                            .pb(px(if compact { 8. } else { 22. }))
                            .items_center()
                            .gap(px(9.))
                            .window_control_area(WindowControlArea::Drag)
                            .child(
                                Icon::default()
                                    .path(crate::LOGO_APP)
                                    .size(px(26.))
                                    .text_color(brand_ink),
                            )
                            .child(
                                h_flex()
                                    .items_baseline()
                                    .mt(px(-1.))
                                    .font(palette::brand_font())
                                    .text_size(px(18.5))
                                    .line_height(px(22.))
                                    .child(
                                        div()
                                            .font_bold()
                                            .text_color(brand_ink)
                                            .child("Code"),
                                    )
                                    .child(
                                        div()
                                            .font_semibold()
                                            .text_color(p.accent_fill)
                                            .child("Shift"),
                                    ),
                            )
                    })
                    // Group 1: Agents
                    .child(
                        v_flex()
                            .gap(px(row_gap))
                            .when(active_drag_group == Some(SidebarGroup::Tools), |el| {
                                el.opacity(1.0 - 0.52 * lift_t)
                            })
                            .child(
                                div()
                                    .px_2p5()
                                    .pt_1()
                                    .pb_1()
                                    .text_size(px(type_scale::CAPTION))
                                    .font_semibold()
                                    .text_color(p.label_tertiary)
                                    .ui_text("账号管理"),
                            )
                            .child(agent_list),
                    )
                    // Group 2: 工具
                    .child(
                        v_flex()
                            .mt(px(if compact { 10. } else { 24. }))
                            .gap(px(row_gap))
                            .when(active_drag_group == Some(SidebarGroup::Agents), |el| {
                                el.opacity(1.0 - 0.52 * lift_t)
                            })
                            .child(
                                div()
                                    .px_2p5()
                                    .pt_1()
                                    .pb_1()
                                    .text_size(px(type_scale::CAPTION))
                                    .font_semibold()
                                    .text_color(p.label_tertiary)
                                    .ui_text("工具"),
                            )
                            .child(tool_list),
                    ),
            )
            // Bottom Footer: Left = Settings, Right = Green Online Dot (or Up-Arrow when update available)
            .child(
                h_flex()
                    .w_full()
                    .pt_2p5()
                    .px_1()
                    .border_t_1()
                    .border_color(p.hairline)
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        h_flex()
                            .id("nav-settings")
                            .flex_shrink_0()
                            .h(px(28.))
                            .px_2p5()
                            .gap_1p5()
                            .items_center()
                            .justify_center()
                            .rounded(px(7.))
                            .border_1()
                            .cursor_pointer()
                            .text_size(px(type_scale::CAPTION))
                            .when(settings_selected, |el| {
                                el.bg(p.nav_selected_bg)
                                    .border_color(p.nav_selected_border)
                                    .font_semibold()
                                    .text_color(p.system_blue_soft_text)
                            })
                            .when(!settings_selected, |el| {
                                el.border_color(rgba(0x00000000))
                                    .font_medium()
                                    .text_color(p.label_secondary)
                                    .hover(move |s| {
                                        s.bg(p.secondary_fill).text_color(p.label_primary)
                                    })
                            })
                            .active(|s| s.opacity(0.75))
                            .child(Icon::new(IconName::Settings).size(px(14.)))
                            .ui_text("设置")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_page(NavPage::Settings, cx);
                            })),
                    )
                    .child(if self.update.available.is_some() {
                        let downloading = self.update.downloading;
                        h_flex()
                            .id("sidebar-update-arrow")
                            .size(px(28.))
                            .flex_shrink_0()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.opacity(0.86))
                            .active(|s| s.opacity(0.72))
                            .child(
                                div()
                                    .size(px(22.))
                                    .rounded_full()
                                    .bg(p.system_green)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_color(rgb(0xFFFFFF))
                                    .child(if downloading {
                                        Icon::default()
                                            .path("icons/refresh.svg")
                                            .size(px(12.))
                                            .with_animation(
                                                "sidebar-dl-spin",
                                                Animation::new(Duration::from_millis(1050))
                                                    .repeat(),
                                                |this, delta| {
                                                    this.transform(Transformation::rotate(
                                                        percentage(delta.clamp(0., 1.)),
                                                    ))
                                                },
                                            )
                                            .into_any_element()
                                    } else {
                                        Icon::new(LucideIcon::ArrowUp)
                                            .size(px(13.))
                                            .into_any_element()
                                    }),
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_page(NavPage::Settings, cx);
                            }))
                            .into_any_element()
                    } else {
                        h_flex()
                            .size(px(28.))
                            .flex_shrink_0()
                            .items_center()
                            .justify_center()
                            .child(div().size(px(8.)).rounded_full().bg(p.system_green))
                            .into_any_element()
                    }),
            )
    }

    pub(crate) fn render_inline_search(&self, width: f32) -> impl IntoElement + use<> {
        let p = self.palette();
        h_flex()
            .w(px(width))
            .h(px(36.))
            .px_2p5()
            .items_center()
            .rounded(px(9.))
            .bg(p.group_bg)
            .border_1()
            .border_color(p.group_border)
            .child(
                Input::new(&self.search_input)
                    .w_full()
                    .small()
                    .appearance(false)
                    .bordered(false)
                    .prefix(
                        Icon::new(IconName::Search)
                            .size(px(15.))
                            .text_color(p.label_tertiary),
                    )
                    .cleanable(true),
            )
    }

    // ---------- Right Pane Seamless Window TitleBar (Drag + Win Controls Only) ----------

    pub(crate) fn render_right_titlebar(&self, window: &Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette();
        let is_maximized = window.is_maximized();
        let hover_bg = p.secondary_fill;
        let close_hover_bg = p.red_fill;

        h_flex()
            .w_full()
            .h(px(36.))
            .flex_shrink_0()
            .bg(p.canvas_bg)
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .window_control_area(WindowControlArea::Drag),
            )
            .child(
                h_flex()
                    .h_full()
                    .flex_shrink_0()
                    .items_center()
                    .child(
                        div()
                            .id("win-min")
                            .w(px(44.))
                            .h_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(p.label_secondary)
                            .hover(move |s| s.bg(hover_bg).text_color(p.label_primary))
                            .window_control_area(WindowControlArea::Min)
                            .child(Icon::new(IconName::WindowMinimize).size(px(12.))),
                    )
                    .child(
                        div()
                            .id("win-max")
                            .w(px(44.))
                            .h_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(p.label_secondary)
                            .hover(move |s| s.bg(hover_bg).text_color(p.label_primary))
                            .window_control_area(WindowControlArea::Max)
                            .child(
                                Icon::new(if is_maximized {
                                    IconName::WindowRestore
                                } else {
                                    IconName::WindowMaximize
                                })
                                .size(px(12.)),
                            ),
                    )
                    .child(
                        div()
                            .id("win-close")
                            .w(px(44.))
                            .h_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(p.label_secondary)
                            .hover(move |s| s.bg(close_hover_bg).text_color(rgb(0xFFFFFF)))
                            .window_control_area(WindowControlArea::Close)
                            .child(Icon::new(IconName::WindowClose).size(px(12.))),
                    ),
            )
    }

    // ---------- Unified Agent Page (Codex / Claude Code / OpenCode) ----------

}

#[cfg(test)]
mod tests {
    use super::*;

    #[core::prelude::v1::test]
    fn parses_orders_with_dedup_and_fallback() {
        assert_eq!(
            parse_agent_order("opencode,codex,codex,unknown"),
            vec![
                AgentProvider::OpenCode,
                AgentProvider::Codex,
                AgentProvider::ClaudeCode,
                AgentProvider::Agy,
            ]
        );
        assert_eq!(
            parse_tool_order("cli,totp,invalid"),
            vec![
                SidebarTool::Cli,
                SidebarTool::Totp,
                SidebarTool::Schedule,
                SidebarTool::Trigger,
                SidebarTool::Migration,
                SidebarTool::Usage,
            ]
        );
    }

    #[core::prelude::v1::test]
    fn reorders_strictly_within_group_bounds() {
        let mut tools = SidebarTool::ALL.to_vec();
        let last = tools.len() - 1;
        // Dragging a tool way above index 0 clamps to top of Tools (never leaves Tools group).
        assert!(reorder_within_group(&mut tools, &SidebarTool::Usage, last, -50));
        assert_eq!(tools[0], SidebarTool::Usage);
        assert_eq!(tools.len(), SidebarTool::ALL.len());

        // Dragging way below clamps to bottom of Tools.
        assert!(reorder_within_group(&mut tools, &SidebarTool::Usage, 0, 99));
        assert_eq!(*tools.last().unwrap(), SidebarTool::Usage);

        // Moving to same position returns false.
        assert!(!reorder_within_group(&mut tools, &SidebarTool::Usage, last, 0));
    }
}
