use crate::state::{
    ActiveField, AppState, AuthKind, BodyKind, DeleteConfirmation, RequestTab, ResponseTab,
};
use crate::theme::{format_bytes, method_text_color, status_solid_color, ThemeColors};
use core_db::{KeyValue, Protocol};
use core_export::{generate_snippet, SnippetLanguage};
use core_net::{
    AssertionOp, AssertionRule, HttpMethod, ResponseFormat, VariableExtractor, WsDirection,
};
use gpui::{
    canvas, div, prelude::*, px, rgb, size, ClipboardItem, Context, FocusHandle, Focusable, Hsla,
    KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, ScrollDelta,
    ScrollWheelEvent, SharedString, Window,
};
use std::cell::Cell;
use std::rc::Rc;

const URL_CHAR_WIDTH_PX: f32 = 7.25;
const URL_PADDING_LEFT_PX: f32 = 8.0;

pub struct ApiClientView {
    pub state: AppState,
    pub focus_handle: FocusHandle,
    url_origin_x: Rc<Cell<f32>>,
    last_window_height: f32,
    caret_visible: bool,
    caret_ticks: u32,
}

impl ApiClientView {
    pub fn new(state: AppState, cx: &mut Context<Self>) -> Self {
        let focus_handle = cx.focus_handle();

        cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(50))
                .await;
            let should_continue = this
                .update(cx, |view, cx| {
                    let changed = view.state.poll_async_results();
                    let loading = view.state.tab().is_loading || view.state.is_running_collection;
                    view.caret_ticks = view.caret_ticks.wrapping_add(1);
                    let blink_toggled = if view.caret_ticks % 10 == 0 {
                        view.caret_visible = !view.caret_visible;
                        true
                    } else {
                        false
                    };
                    if changed || loading || view.state.undo_toast.is_some() || blink_toggled {
                        cx.notify();
                    }
                })
                .is_ok();
            if !should_continue {
                break;
            }
        })
        .detach();

        Self {
            state,
            focus_handle,
            url_origin_x: Rc::new(Cell::new(140.0)),
            last_window_height: 54.0,
            caret_visible: true,
            caret_ticks: 0,
        }
    }

    /// Crisp vertical text-input caret bar (1.5px blue line) shown whenever an input is focused.
    fn caret_bar(&self, t: ThemeColors) -> impl IntoElement {
        div()
            .w(px(1.5))
            .h(px(14.0))
            .bg(if self.caret_visible {
                t.accent
            } else {
                gpui::transparent_black()
            })
    }

    /// Reusable monochrome inline text display with vertical caret even when empty.
    fn render_field_text(
        &self,
        value: &str,
        placeholder: &str,
        focused: bool,
        value_color: Hsla,
        t: ThemeColors,
    ) -> impl IntoElement {
        if value.is_empty() {
            div()
                .flex()
                .items_center()
                .when(focused, |el| el.child(self.caret_bar(t)))
                .child(div().text_color(t.text_muted).child(placeholder.to_string()))
        } else {
            div()
                .flex()
                .items_center()
                .child(div().text_color(value_color).child(value.to_string()))
                .when(focused, |el| el.child(self.caret_bar(t)))
        }
    }

    /// Crisp monochrome GPUI checkbox (zero OS color emoji).
    fn render_checkbox(&self, checked: bool, t: ThemeColors) -> impl IntoElement {
        div()
            .w(px(13.0))
            .h(px(13.0))
            .rounded(px(2.0))
            .border_1()
            .border_color(if checked { t.accent } else { t.border })
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(10.0))
            .text_color(t.accent)
            .child(if checked { "✓" } else { "" })
    }

    /// Single-color geometric Trash Can icon (no emoji, no background, no text).
    fn render_trash_icon(&self, color: Hsla) -> impl IntoElement {
        div()
            .w(px(14.0))
            .h(px(14.0))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(1.0))
            // Lid handle
            .child(div().w(px(4.0)).h(px(1.5)).bg(color))
            // Lid bar
            .child(div().w(px(11.0)).h(px(1.5)).bg(color))
            // Bin body with 2 subtle inner vertical ribs
            .child(
                div()
                    .w(px(9.0))
                    .h(px(8.0))
                    .border_l_1()
                    .border_r_1()
                    .border_b_1()
                    .border_color(color)
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(2.0))
                    .child(div().w(px(1.0)).h(px(4.5)).bg(color))
                    .child(div().w(px(1.0)).h(px(4.5)).bg(color)),
            )
    }

    fn on_history_scroll(
        &mut self,
        event: &ScrollWheelEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let delta: i32 = match event.delta {
            ScrollDelta::Lines(pt) => -(pt.y.round() as i32) * 2,
            ScrollDelta::Pixels(pt) => -(f32::from(pt.y) / 24.0).round() as i32,
        };
        let max_off = self.state.history_page.items.len().saturating_sub(12);
        if delta > 0 {
            self.state.history_scroll_offset =
                (self.state.history_scroll_offset + delta as usize).min(max_off);
        } else {
            self.state.history_scroll_offset = self
                .state
                .history_scroll_offset
                .saturating_sub(delta.unsigned_abs() as usize);
        }
        cx.notify();
    }

    fn theme(&self) -> ThemeColors {
        if self.state.dark_mode {
            ThemeColors::dark()
        } else {
            ThemeColors::light()
        }
    }

    fn sync_window_height(&mut self, window: &mut Window) {
        let tab = self.state.tab();
        let has_live = tab.ws_session.is_some()
            || tab.sse_rx.is_some()
            || !tab.live_messages.is_empty();

        let desired_h: f32 = if self.state.show_history_view || self.state.show_sidebar {
            620.0
        } else if !self.state.compact_mode {
            if tab.response_expanded || has_live {
                680.0
            } else {
                380.0
            }
        } else if tab.response_expanded || has_live {
            460.0
        } else if self.state.protocol_dropdown_open
            || self.state.method_dropdown_open
            || (self.state.show_suggestions && !self.state.suggestions.is_empty())
        {
            240.0
        } else if tab.response.is_some()
            || tab.last_error.is_some()
            || tab.is_loading
            || self.state.status_banner.is_some()
            || self.state.undo_toast.is_some()
        {
            96.0
        } else {
            54.0
        };

        if (self.last_window_height - desired_h).abs() > 1.0 {
            self.last_window_height = desired_h;
            let current_w = window.viewport_size().width;
            let width = if current_w > px(400.0) {
                current_w
            } else {
                px(920.0)
            };
            window.resize(size(width, px(desired_h)));
        }
    }

    fn x_to_char_index(&self, mouse_x: Pixels) -> usize {
        let rel = f32::from(mouse_x) - self.url_origin_x.get() - URL_PADDING_LEFT_PX;
        if rel <= 0.0 {
            0
        } else {
            (rel / URL_CHAR_WIDTH_PX).round() as usize
        }
    }

    fn on_url_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.state.active_field = ActiveField::Url;
        self.state.close_dropdowns();
        if event.click_count >= 2 {
            self.state.tab_mut().url_input.select_all();
            self.state.tab_mut().url_input.is_dragging = false;
        } else {
            let idx = self.x_to_char_index(event.position.x);
            self.state
                .tab_mut()
                .url_input
                .set_cursor_from_click(idx, event.modifiers.shift);
        }
        cx.notify();
    }

    fn on_url_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.state.tab().url_input.is_dragging {
            let idx = self.x_to_char_index(event.position.x);
            self.state.tab_mut().url_input.update_drag(idx);
            cx.notify();
        }
    }

    fn on_mouse_up(&mut self, _event: &MouseUpEvent, _window: &mut Window, cx: &mut Context<Self>) {
        if self.state.tab().url_input.is_dragging {
            self.state.tab_mut().url_input.end_drag();
            cx.notify();
        }
    }

    fn on_response_scroll(
        &mut self,
        event: &ScrollWheelEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let delta_lines: i32 = match event.delta {
            ScrollDelta::Lines(pt) => -(pt.y.round() as i32) * 3,
            ScrollDelta::Pixels(pt) => -(f32::from(pt.y) / 14.0).round() as i32,
        };
        let tab = self.state.tab_mut();
        if delta_lines > 0 {
            tab.response_scroll_offset = tab
                .response_scroll_offset
                .saturating_add(delta_lines as usize);
        } else {
            tab.response_scroll_offset = tab
                .response_scroll_offset
                .saturating_sub(delta_lines.unsigned_abs() as usize);
        }
        cx.notify();
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        let ctrl = event.keystroke.modifiers.control || event.keystroke.modifiers.platform;
        let shift = event.keystroke.modifiers.shift;

        if key == "escape" {
            if self.state.confirm_delete.is_some() {
                self.state.confirm_delete = None;
            } else if self.state.protocol_dropdown_open || self.state.method_dropdown_open {
                self.state.close_dropdowns();
            } else if self.state.show_suggestions {
                self.state.show_suggestions = false;
            } else if self.state.show_history_view {
                self.state.show_history_view = false;
            } else if self.state.tab().response_expanded {
                self.state.tab_mut().response_expanded = false;
            } else if !self.state.compact_mode {
                self.state.compact_mode = true;
                self.state.show_sidebar = false;
            }
            cx.notify();
            return;
        }

        // Global shortcuts
        if ctrl && key.eq_ignore_ascii_case("e") {
            self.state.compact_mode = !self.state.compact_mode;
            self.state.show_history_view = false;
            cx.notify();
            return;
        }
        if ctrl && key.eq_ignore_ascii_case("t") {
            self.state.add_tab();
            self.state.compact_mode = false;
            cx.notify();
            return;
        }
        if ctrl && key.eq_ignore_ascii_case("s") {
            self.state.save_current_request();
            cx.notify();
            return;
        }
        if ctrl && key.eq_ignore_ascii_case("f") && self.state.tab().response_expanded {
            self.state.active_field = ActiveField::ResponseSearch;
            cx.notify();
            return;
        }

        // URL-specific rich editing & selection shortcuts
        if self.state.active_field == ActiveField::Url {
            if ctrl && key.eq_ignore_ascii_case("a") {
                self.state.tab_mut().url_input.select_all();
                cx.notify();
                return;
            }
            if ctrl && key.eq_ignore_ascii_case("c") {
                let to_copy = self
                    .state
                    .tab()
                    .url_input
                    .selected_text()
                    .unwrap_or_else(|| self.state.tab().url_input.text.clone());
                cx.write_to_clipboard(ClipboardItem::new_string(to_copy));
                cx.notify();
                return;
            }
            if ctrl && key.eq_ignore_ascii_case("x") {
                if let Some(sel) = self.state.tab().url_input.selected_text() {
                    cx.write_to_clipboard(ClipboardItem::new_string(sel));
                    self.state.tab_mut().url_input.replace_selection("");
                    self.state.refresh_suggestions();
                    cx.notify();
                }
                return;
            }
            if ctrl && key.eq_ignore_ascii_case("v") {
                if let Some(item) = cx.read_from_clipboard() {
                    if let Some(text) = item.text() {
                        // Smart cURL auto-import on paste!
                        if !self.state.try_import_curl(&text) {
                            let single_line = text.replace(['\r', '\n'], "");
                            self.state.tab_mut().url_input.replace_selection(&single_line);
                            self.state.refresh_suggestions();
                        }
                        cx.notify();
                    }
                }
                return;
            }
            match key {
                "enter" => {
                    self.state.send_request();
                    cx.notify();
                    return;
                }
                "backspace" => {
                    self.state.tab_mut().url_input.backspace();
                    self.state.refresh_suggestions();
                    cx.notify();
                    return;
                }
                "delete" => {
                    self.state.tab_mut().url_input.delete();
                    self.state.refresh_suggestions();
                    cx.notify();
                    return;
                }
                "left" => {
                    self.state.tab_mut().url_input.move_left(shift);
                    cx.notify();
                    return;
                }
                "right" => {
                    self.state.tab_mut().url_input.move_right(shift);
                    cx.notify();
                    return;
                }
                "home" => {
                    self.state.tab_mut().url_input.move_home(shift);
                    cx.notify();
                    return;
                }
                "end" => {
                    self.state.tab_mut().url_input.move_end(shift);
                    cx.notify();
                    return;
                }
                _ => {}
            }

            if !ctrl && !event.keystroke.modifiers.alt {
                if let Some(ref ch) = event.keystroke.key_char {
                    if !ch.is_empty() && !ch.chars().all(|c| c.is_control()) {
                        self.state.tab_mut().url_input.replace_selection(ch);
                        self.state.refresh_suggestions();
                        cx.notify();
                    }
                }
            }
            return;
        }

        // Non-URL field editing
        if key == "enter" {
            match self.state.active_field {
                ActiveField::Body => {
                    self.state.tab_mut().body_text.push('\n');
                    cx.notify();
                    return;
                }
                ActiveField::WsMessage => {
                    self.state.send_ws_message();
                    cx.notify();
                    return;
                }
                ActiveField::HistorySearch => {
                    self.state.history_filter.page = 0;
                    self.state.refresh_history();
                    cx.notify();
                    return;
                }
                ActiveField::EnvKey(_) | ActiveField::EnvValue(_) => {
                    self.state.persist_active_env();
                    cx.notify();
                    return;
                }
                _ => {}
            }
        }

        if key == "backspace" {
            let field = self.state.active_field;
            if let Some(buf) = self.state.non_url_field_mut() {
                buf.pop();
            }
            if field == ActiveField::HistorySearch {
                self.state.history_filter.page = 0;
                self.state.refresh_history();
            } else if matches!(field, ActiveField::EnvKey(_) | ActiveField::EnvValue(_)) {
                self.state.persist_active_env();
            }
            cx.notify();
            return;
        }

        if ctrl && key.eq_ignore_ascii_case("v") {
            if let Some(item) = cx.read_from_clipboard() {
                if let Some(text) = item.text() {
                    if let Some(buf) = self.state.non_url_field_mut() {
                        buf.push_str(&text);
                    }
                    cx.notify();
                }
            }
            return;
        }

        if ctrl && key.eq_ignore_ascii_case("a") {
            if let Some(buf) = self.state.non_url_field_mut() {
                buf.clear();
            }
            cx.notify();
            return;
        }

        if !ctrl && !event.keystroke.modifiers.alt {
            if let Some(ref ch) = event.keystroke.key_char {
                if !ch.is_empty() && !ch.chars().all(|c| c.is_control()) {
                    let field = self.state.active_field;
                    if let Some(buf) = self.state.non_url_field_mut() {
                        buf.push_str(ch);
                    }
                    if field == ActiveField::HistorySearch {
                        self.state.history_filter.page = 0;
                        self.state.refresh_history();
                    } else if matches!(field, ActiveField::EnvKey(_) | ActiveField::EnvValue(_)) {
                        self.state.persist_active_env();
                    }
                    cx.notify();
                }
            }
        }
    }

    fn render_tab_strip(&self, t: ThemeColors, cx: &mut Context<Self>) -> impl IntoElement {
        if self.state.compact_mode && self.state.tabs.len() <= 1 {
            return div();
        }

        let mut strip = div()
            .flex()
            .items_center()
            .gap(px(4.0))
            .px(px(10.0))
            .py(px(4.0))
            .bg(t.bg_window)
            .border_b_1()
            .border_color(t.border);

        for (idx, tab) in self.state.tabs.iter().enumerate() {
            let active = idx == self.state.active_tab_idx;
            let m_col = method_text_color(tab.method, self.state.dark_mode);
            strip = strip.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .px(px(8.0))
                    .py(px(3.0))
                    .border_b_2()
                    .border_color(if active { t.accent } else { t.bg_window })
                    .cursor_pointer()
                    .hover(|s| s.bg(t.bg_hover))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.state.active_tab_idx = idx;
                            cx.notify();
                        }),
                    )
                    .child(div().text_xs().text_color(m_col).child(tab.method.as_str()))
                    .child(
                        div()
                            .text_xs()
                            .text_color(if active {
                                t.text_primary
                            } else {
                                t.text_muted
                            })
                            .child(tab.short_label()),
                    )
                    .when(self.state.tabs.len() > 1, |el| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(t.text_muted)
                                .hover(|s| s.text_color(t.danger))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        this.state.close_tab(idx);
                                        cx.notify();
                                    }),
                                )
                                .child("×"),
                        )
                    }),
            );
        }

        strip.child(
            div()
                .px(px(6.0))
                .py(px(2.0))
                .text_xs()
                .text_color(t.text_muted)
                .cursor_pointer()
                .hover(|s| s.text_color(t.accent))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.state.add_tab();
                        cx.notify();
                    }),
                )
                .child("+"),
        )
    }

    fn render_url_input(&self, t: ThemeColors, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.state.active_field == ActiveField::Url;
        let origin_tracker = self.url_origin_x.clone();
        let url_input = &self.state.tab().url_input;

        let content_el = if url_input.text.is_empty() {
            div()
                .flex()
                .items_center()
                .when(focused, |el| el.child(self.caret_bar(t)))
                .child(
                    div()
                        .text_color(t.text_muted)
                        .child("https://{{base_url}}/api/v1/... (pega un cURL aquí)"),
                )
                .into_any_element()
        } else if url_input.selection_range().is_some() {
            let (before, selected, after) = url_input.split_for_render();
            div()
                .flex()
                .items_center()
                .child(div().text_color(t.text_primary).child(before))
                .child(
                    div()
                        .bg(t.selection_bg)
                        .text_color(t.selection_text)
                        .child(selected),
                )
                .child(div().text_color(t.text_primary).child(after))
                .into_any_element()
        } else {
            let chars: Vec<char> = url_input.text.chars().collect();
            let cur = url_input.cursor.min(chars.len());
            let left: String = chars[..cur].iter().collect();
            let right: String = chars[cur..].iter().collect();
            div()
                .flex()
                .items_center()
                .child(div().text_color(t.text_primary).child(left))
                .when(focused, |el| el.child(self.caret_bar(t)))
                .child(div().text_color(t.text_primary).child(right))
                .into_any_element()
        };

        div()
            .relative()
            .flex_1()
            .h(px(32.0))
            .px(px(URL_PADDING_LEFT_PX))
            .flex()
            .items_center()
            .overflow_hidden()
            .rounded(px(2.0))
            .bg(t.bg_input)
            .border_1()
            .border_color(if focused { t.border_focus } else { t.border })
            .font_family("Consolas")
            .text_size(px(13.0))
            .cursor_text()
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_url_mouse_down))
            .on_mouse_move(cx.listener(Self::on_url_mouse_move))
            .child(
                canvas(
                    move |bounds, _, _| {
                        origin_tracker.set(f32::from(bounds.origin.x));
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .child(content_el)
    }

    fn render_top_bar(&self, t: ThemeColors, cx: &mut Context<Self>) -> impl IntoElement {
        let tab = self.state.tab();
        let method_color = method_text_color(tab.method, self.state.dark_mode);

        div()
            .flex()
            .items_center()
            .gap(px(5.0))
            .px(px(10.0))
            .py(px(9.0))
            .bg(t.bg_surface)
            .border_b_1()
            .border_color(t.border)
            // Collections Sidebar Toggle (monochrome blue icon, NO background)
            .child(
                div()
                    .px(px(5.0))
                    .py(px(4.0))
                    .text_sm()
                    .text_color(t.accent)
                    .cursor_pointer()
                    .hover(|s| s.text_color(t.text_primary))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.state.show_sidebar = !this.state.show_sidebar;
                            if this.state.show_sidebar {
                                this.state.compact_mode = false;
                                this.state.refresh_collections();
                            }
                            cx.notify();
                        }),
                    )
                    .child("≡"),
            )
            // Protocol Dropdown Trigger (white/primary text, NO background)
            .child(
                div()
                    .px(px(5.0))
                    .py(px(4.0))
                    .rounded(px(2.0))
                    .text_color(t.text_primary)
                    .text_xs()
                    .cursor_pointer()
                    .hover(|s| s.bg(t.bg_hover))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.state.protocol_dropdown_open = !this.state.protocol_dropdown_open;
                            this.state.method_dropdown_open = false;
                            this.state.show_suggestions = false;
                            cx.notify();
                        }),
                    )
                    .child(format!("{} ▾", tab.protocol.display_label())),
            )
            // Method Dropdown Trigger (semantic colored text, NO background)
            .child(
                div()
                    .px(px(5.0))
                    .py(px(4.0))
                    .rounded(px(2.0))
                    .text_color(method_color)
                    .text_xs()
                    .cursor_pointer()
                    .hover(|s| s.bg(t.bg_hover))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.state.method_dropdown_open = !this.state.method_dropdown_open;
                            this.state.protocol_dropdown_open = false;
                            this.state.show_suggestions = false;
                            cx.notify();
                        }),
                    )
                    .child(format!("{} ▾", tab.method.as_str())),
            )
            // Selectable URL Input
            .child(self.render_url_input(t, cx))
            // Send Icon Button (NO background)
            .child(
                div()
                    .px(px(7.0))
                    .py(px(4.0))
                    .rounded(px(2.0))
                    .text_color(if tab.is_loading {
                        t.text_muted
                    } else {
                        t.accent
                    })
                    .text_sm()
                    .cursor_pointer()
                    .hover(|s| s.bg(t.bg_hover))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.state.send_request();
                            cx.notify();
                        }),
                    )
                    .child(if tab.is_loading { "⋯" } else { "▶" }),
            )
            // Save to Collection (monochrome blue icon, zero emoji)
            .child(
                div()
                    .px(px(5.0))
                    .py(px(4.0))
                    .text_sm()
                    .text_color(t.accent)
                    .cursor_pointer()
                    .hover(|s| s.text_color(t.text_primary))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.state.save_current_request();
                            cx.notify();
                        }),
                    )
                    .child("⤓"),
            )
            // Copy cURL (monochrome blue icon, NO background)
            .child(
                div()
                    .px(px(5.0))
                    .py(px(4.0))
                    .text_sm()
                    .text_color(t.accent)
                    .cursor_pointer()
                    .hover(|s| s.text_color(t.text_primary))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            let saved = this.state.tab().to_saved_request(None);
                            let curl_cmd = core_export::to_curl(&saved);
                            cx.write_to_clipboard(ClipboardItem::new_string(curl_cmd));
                            this.state.status_banner = Some("cURL copiado".into());
                            cx.notify();
                        }),
                    )
                    .child("⎘"),
            )
            // History (monochrome blue icon, NO background)
            .child(
                div()
                    .px(px(5.0))
                    .py(px(4.0))
                    .text_sm()
                    .text_color(t.accent)
                    .cursor_pointer()
                    .hover(|s| s.text_color(t.text_primary))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.state.show_history_view = !this.state.show_history_view;
                            this.state.close_dropdowns();
                            if this.state.show_history_view {
                                this.state.refresh_history();
                            }
                            cx.notify();
                        }),
                    )
                    .child("◷"),
            )
            // Quick Mode / Expand Mode (monochrome blue icon, NO background)
            .child(
                div()
                    .px(px(5.0))
                    .py(px(4.0))
                    .text_sm()
                    .text_color(t.accent)
                    .cursor_pointer()
                    .hover(|s| s.text_color(t.text_primary))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.state.compact_mode = !this.state.compact_mode;
                            if this.state.compact_mode {
                                this.state.show_sidebar = false;
                            }
                            this.state.show_history_view = false;
                            this.state.close_dropdowns();
                            cx.notify();
                        }),
                    )
                    .child(if self.state.compact_mode { "⊞" } else { "⊟" }),
            )
            // Theme toggle (monochrome blue half-circle icon, zero emoji)
            .child(
                div()
                    .px(px(5.0))
                    .py(px(4.0))
                    .text_sm()
                    .text_color(t.accent)
                    .cursor_pointer()
                    .hover(|s| s.text_color(t.text_primary))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.state.dark_mode = !this.state.dark_mode;
                            cx.notify();
                        }),
                    )
                    .child("◐"),
            )
    }

    fn render_sidebar(&self, t: ThemeColors, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.state.show_sidebar {
            return div();
        }

        let col_name = self
            .state
            .collections
            .first()
            .map(|c| c.name.clone())
            .unwrap_or_else(|| "Colección".into());

        let mut list = div()
            .w(px(230.0))
            .flex()
            .flex_col()
            .bg(t.bg_surface)
            .border_r_1()
            .border_color(t.border)
            .p(px(8.0))
            .gap(px(6.0))
            // Header with Collection Runner trigger
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .pb(px(6.0))
                    .border_b_1()
                    .border_color(t.border)
                    .child(div().text_xs().text_color(t.text_primary).child(col_name))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(if self.state.is_running_collection {
                                        t.text_muted
                                    } else {
                                        t.accent
                                    })
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.state.run_active_collection();
                                            cx.notify();
                                        }),
                                    )
                                    .child(if self.state.is_running_collection {
                                        "⋯"
                                    } else {
                                        "▶▶"
                                    }),
                            ),
                    ),
            );

        if self.state.saved_requests.is_empty() {
            list = list.child(
                div()
                    .text_xs()
                    .text_color(t.text_muted)
                    .child("Usa ⤓ o Ctrl+S para guardar peticiones."),
            );
        } else {
            for req in &self.state.saved_requests {
                let req_clone = req.clone();
                let id_del = req.id.clone();
                let m = HttpMethod::from_str_lossy(&req.method);
                let m_col = method_text_color(m, self.state.dark_mode);
                list = list.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .px(px(6.0))
                        .py(px(4.0))
                        .rounded(px(2.0))
                        .hover(|s| s.bg(t.bg_hover))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .overflow_hidden()
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        this.state.load_saved_request(&req_clone);
                                        cx.notify();
                                    }),
                                )
                                .child(div().text_xs().text_color(m_col).child(m.as_str()))
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(t.text_primary)
                                        .child(req.name.clone()),
                                ),
                        )
                        .child(
                            div()
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        this.state.delete_saved_request(&id_del);
                                        cx.notify();
                                    }),
                                )
                                .child(self.render_trash_icon(t.accent)),
                        ),
                );
            }
        }

        // Collection Runner summary inside sidebar
        if let Some(ref report) = self.state.runner_report {
            let mut rep_box = div()
                .mt(px(8.0))
                .pt(px(8.0))
                .border_t_1()
                .border_color(t.border)
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div().text_xs().text_color(t.text_secondary).child(format!(
                        "Runner: {}/{} ({:.0} ms)",
                        report.passed_count(),
                        report.steps.len(),
                        report.total_duration_ms
                    )),
                );
            for step in &report.steps {
                let ok = step.passed();
                rep_box = rep_box.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .text_xs()
                        .child(
                            div()
                                .text_color(if ok {
                                    rgb(0x22C55E).into()
                                } else {
                                    t.danger
                                })
                                .child(if ok { "✓" } else { "✕" }),
                        )
                        .child(
                            div()
                                .text_color(t.text_primary)
                                .child(format!(
                                    "{} ({})",
                                    step.name,
                                    step.status_code
                                        .map(|s| s.to_string())
                                        .unwrap_or_else(|| "ERR".into())
                                )),
                        ),
                );
            }
            list = list.child(rep_box);
        }

        list
    }

    /// Floating dropdown menus rendered OVER content (never shifts layout below).
    fn render_dropdowns(&self, t: ThemeColors, cx: &mut Context<Self>) -> impl IntoElement {
        let top_offset = if self.state.compact_mode && self.state.tabs.len() <= 1 {
            px(48.0)
        } else {
            px(76.0)
        };
        let left_shift = if self.state.show_sidebar { 230.0 } else { 0.0 };

        let mut overlay = div().absolute().top(top_offset).left(px(0.0));

        if self.state.protocol_dropdown_open {
            let mut menu = div()
                .ml(px(34.0 + left_shift))
                .w(px(140.0))
                .p(px(4.0))
                .rounded(px(2.0))
                .bg(t.bg_elevated)
                .border_1()
                .border_color(t.border)
                .shadow_md()
                .flex()
                .flex_col()
                .gap(px(2.0));

            for &proto in Protocol::all() {
                let active = self.state.tab().protocol == proto;
                menu = menu.child(
                    div()
                        .px(px(8.0))
                        .py(px(5.0))
                        .rounded(px(2.0))
                        .text_xs()
                        .text_color(if active { t.accent } else { t.text_primary })
                        .cursor_pointer()
                        .hover(|s| s.bg(t.bg_hover))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                let tab = this.state.tab_mut();
                                tab.protocol = proto;
                                if proto == Protocol::Graphql {
                                    tab.method = HttpMethod::Post;
                                    tab.body_kind = BodyKind::Graphql;
                                }
                                this.state.protocol_dropdown_open = false;
                                cx.notify();
                            }),
                        )
                        .child(proto.display_label()),
                );
            }
            overlay = overlay.child(menu);
        }

        if self.state.method_dropdown_open {
            let mut menu = div()
                .ml(px(96.0 + left_shift))
                .w(px(120.0))
                .p(px(4.0))
                .rounded(px(2.0))
                .bg(t.bg_elevated)
                .border_1()
                .border_color(t.border)
                .shadow_md()
                .flex()
                .flex_col()
                .gap(px(2.0));

            for &m in HttpMethod::all() {
                let col = method_text_color(m, self.state.dark_mode);
                menu = menu.child(
                    div()
                        .px(px(8.0))
                        .py(px(5.0))
                        .rounded(px(2.0))
                        .text_xs()
                        .text_color(col)
                        .cursor_pointer()
                        .hover(|s| s.bg(t.bg_hover))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                this.state.tab_mut().method = m;
                                this.state.method_dropdown_open = false;
                                cx.notify();
                            }),
                        )
                        .child(m.as_str()),
                );
            }
            overlay = overlay.child(menu);
        }

        overlay
    }

    /// Floating URL autocomplete suggestions rendered OVER content.
    fn render_autocomplete(&self, t: ThemeColors, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.state.show_suggestions
            || self.state.suggestions.is_empty()
            || self.state.protocol_dropdown_open
            || self.state.method_dropdown_open
        {
            return div();
        }

        let top_offset = if self.state.compact_mode && self.state.tabs.len() <= 1 {
            px(48.0)
        } else {
            px(76.0)
        };
        let left_shift = if self.state.show_sidebar { 230.0 } else { 0.0 };

        let mut container = div()
            .absolute()
            .top(top_offset)
            .left(px(140.0 + left_shift))
            .right(px(140.0))
            .p(px(4.0))
            .rounded(px(2.0))
            .bg(t.bg_elevated)
            .border_1()
            .border_color(t.border)
            .shadow_md()
            .flex()
            .flex_col();

        for item in &self.state.suggestions {
            let url_clone = item.url.clone();
            let method = HttpMethod::from_str_lossy(&item.method);
            let proto = item.protocol;
            container = container.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .px(px(8.0))
                    .py(px(4.0))
                    .rounded(px(2.0))
                    .cursor_pointer()
                    .hover(|s| s.bg(t.bg_hover))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            let tab = this.state.tab_mut();
                            tab.url_input.set_text(url_clone.clone());
                            tab.method = method;
                            tab.protocol = proto;
                            this.state.show_suggestions = false;
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .w(px(44.0))
                            .text_xs()
                            .text_color(method_text_color(method, self.state.dark_mode))
                            .child(method.as_str()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(t.text_primary)
                            .child(item.url.clone()),
                    ),
            );
        }

        container
    }

    fn render_request_tabs(&self, t: ThemeColors, cx: &mut Context<Self>) -> impl IntoElement {
        let tabs = [
            (RequestTab::Params, "Params"),
            (RequestTab::Headers, "Headers"),
            (RequestTab::Auth, "Auth"),
            (RequestTab::Body, "Body"),
            (RequestTab::Tests, "Tests"),
            (RequestTab::Env, "Env"),
            (RequestTab::Settings, "❖"),
        ];

        let active_tab = self.state.tab().request_tab;
        let mut tab_bar = div()
            .flex()
            .items_center()
            .gap(px(14.0))
            .px(px(12.0))
            .bg(t.bg_surface)
            .border_b_1()
            .border_color(t.border);

        for (tab, label) in tabs {
            let active = active_tab == tab;
            tab_bar = tab_bar.child(
                div()
                    .py(px(7.0))
                    .border_b_2()
                    .border_color(if active { t.accent } else { t.bg_surface })
                    .text_color(if active {
                        t.text_primary
                    } else {
                        t.text_muted
                    })
                    .text_xs()
                    .cursor_pointer()
                    .hover(|s| s.text_color(t.text_primary))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.state.tab_mut().request_tab = tab;
                            cx.notify();
                        }),
                    )
                    .child(label),
            );
        }

        let body_panel = match active_tab {
            RequestTab::Params => self.render_kv_editor(t, true, cx).into_any_element(),
            RequestTab::Headers => self.render_kv_editor(t, false, cx).into_any_element(),
            RequestTab::Auth => self.render_auth_editor(t, cx).into_any_element(),
            RequestTab::Body => self.render_body_editor(t, cx).into_any_element(),
            RequestTab::Tests => self.render_tests_editor(t, cx).into_any_element(),
            RequestTab::Env => self.render_env_editor(t, cx).into_any_element(),
            RequestTab::Settings => self.render_settings_editor(t, cx).into_any_element(),
        };

        div()
            .flex()
            .flex_col()
            .child(tab_bar)
            .child(div().p(px(10.0)).bg(t.bg_window).child(body_panel))
    }

    fn render_kv_editor(
        &self,
        t: ThemeColors,
        is_params: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let rows = if is_params {
            &self.state.tab().params
        } else {
            &self.state.tab().headers
        };

        let mut list = div().flex().flex_col().gap(px(5.0));
        for (idx, kv) in rows.iter().enumerate() {
            let key_field = if is_params {
                ActiveField::ParamKey(idx)
            } else {
                ActiveField::HeaderKey(idx)
            };
            let val_field = if is_params {
                ActiveField::ParamValue(idx)
            } else {
                ActiveField::HeaderValue(idx)
            };
            let key_focused = self.state.active_field == key_field;
            let val_focused = self.state.active_field == val_field;

            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .flex_1()
                            .px(px(8.0))
                            .py(px(5.0))
                            .rounded(px(2.0))
                            .bg(t.bg_input)
                            .border_1()
                            .border_color(if key_focused {
                                t.border_focus
                            } else {
                                t.border
                            })
                            .text_xs()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.state.active_field = key_field;
                                    cx.notify();
                                }),
                            )
                            .child(self.render_field_text(
                                &kv.key,
                                "Clave",
                                key_focused,
                                t.text_primary,
                                t,
                            )),
                    )
                    .child(
                        div()
                            .flex_1()
                            .px(px(8.0))
                            .py(px(5.0))
                            .rounded(px(2.0))
                            .bg(t.bg_input)
                            .border_1()
                            .border_color(if val_focused {
                                t.border_focus
                            } else {
                                t.border
                            })
                            .text_xs()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.state.active_field = val_field;
                                    cx.notify();
                                }),
                            )
                            .child(self.render_field_text(
                                &kv.value,
                                "Valor (usa @ruta para archivo en Form-Data)",
                                val_focused,
                                t.text_primary,
                                t,
                            )),
                    )
                    .child(
                        div()
                            .px(px(4.0))
                            .py(px(4.0))
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    if is_params {
                                        this.state.remove_param(idx);
                                    } else {
                                        this.state.remove_header(idx);
                                    }
                                    cx.notify();
                                }),
                            )
                            .child(self.render_trash_icon(t.accent)),
                    ),
            );
        }

        list.child(
            div()
                .mt(px(2.0))
                .py(px(4.0))
                .text_xs()
                .text_color(t.text_secondary)
                .cursor_pointer()
                .hover(|s| s.text_color(t.accent))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        if is_params {
                            this.state.tab_mut().params.push(KeyValue::new("", ""));
                        } else {
                            this.state.tab_mut().headers.push(KeyValue::new("", ""));
                        }
                        cx.notify();
                    }),
                )
                .child("+"),
        )
    }

    fn render_auth_editor(&self, t: ThemeColors, cx: &mut Context<Self>) -> impl IntoElement {
        let tab = self.state.tab();
        let kinds = [
            (AuthKind::None, "None"),
            (AuthKind::Bearer, "Bearer"),
            (AuthKind::Basic, "Basic"),
            (AuthKind::ApiKey, "API Key"),
            (AuthKind::OAuth2, "OAuth2"),
        ];

        let mut bar = div().flex().items_center().gap(px(12.0));
        for (kind, label) in kinds {
            let active = tab.auth_kind == kind;
            bar = bar.child(
                div()
                    .py(px(3.0))
                    .border_b_2()
                    .border_color(if active { t.accent } else { t.bg_window })
                    .text_color(if active {
                        t.text_primary
                    } else {
                        t.text_muted
                    })
                    .text_xs()
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.state.tab_mut().auth_kind = kind;
                            cx.notify();
                        }),
                    )
                    .child(label),
            );
        }

        let mut col = div().flex().flex_col().gap(px(8.0)).child(bar);

        if tab.auth_kind != AuthKind::None {
            let p_focused = self.state.active_field == ActiveField::AuthPrimary;
            let primary_label = match tab.auth_kind {
                AuthKind::Bearer | AuthKind::OAuth2 => "Token (keyring)",
                AuthKind::Basic => "Usuario",
                AuthKind::ApiKey => "Header (ej. X-API-Key)",
                AuthKind::None => "",
            };
            col = col.child(
                div()
                    .px(px(8.0))
                    .py(px(5.0))
                    .rounded(px(2.0))
                    .bg(t.bg_input)
                    .border_1()
                    .border_color(if p_focused { t.border_focus } else { t.border })
                    .text_xs()
                    .text_color(t.text_primary)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.state.active_field = ActiveField::AuthPrimary;
                            cx.notify();
                        }),
                    )
                    .child(self.render_field_text(
                        &if matches!(tab.auth_kind, AuthKind::Bearer | AuthKind::OAuth2)
                            && !tab.auth_primary.is_empty()
                        {
                            "*".repeat(tab.auth_primary.len().min(16))
                        } else {
                            tab.auth_primary.clone()
                        },
                        primary_label,
                        p_focused,
                        t.text_primary,
                        t,
                    )),
            );

            if matches!(tab.auth_kind, AuthKind::Basic | AuthKind::ApiKey) {
                let s_focused = self.state.active_field == ActiveField::AuthSecondary;
                col = col.child(
                    div()
                        .px(px(8.0))
                        .py(px(5.0))
                        .rounded(px(2.0))
                        .bg(t.bg_input)
                        .border_1()
                        .border_color(if s_focused { t.border_focus } else { t.border })
                        .text_xs()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.state.active_field = ActiveField::AuthSecondary;
                                cx.notify();
                            }),
                        )
                        .child(self.render_field_text(
                            &if tab.auth_secondary.is_empty() {
                                String::new()
                            } else {
                                "*".repeat(tab.auth_secondary.len().min(16))
                            },
                            "Secreto (keyring)",
                            s_focused,
                            t.text_primary,
                            t,
                        )),
                );
            }
        }

        col
    }

    fn render_body_editor(&self, t: ThemeColors, cx: &mut Context<Self>) -> impl IntoElement {
        let tab = self.state.tab();
        let kinds = [
            (BodyKind::None, "None"),
            (BodyKind::Json, "JSON"),
            (BodyKind::FormUrlEncoded, "Form-URL"),
            (BodyKind::FormData, "Form-Data"),
            (BodyKind::Raw, "Raw"),
            (BodyKind::Graphql, "GraphQL"),
        ];

        let mut bar = div().flex().items_center().gap(px(12.0));
        for (kind, label) in kinds {
            let active = tab.body_kind == kind;
            bar = bar.child(
                div()
                    .py(px(3.0))
                    .border_b_2()
                    .border_color(if active { t.accent } else { t.bg_window })
                    .text_color(if active {
                        t.text_primary
                    } else {
                        t.text_muted
                    })
                    .text_xs()
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.state.tab_mut().body_kind = kind;
                            cx.notify();
                        }),
                    )
                    .child(label),
            );
        }

        let focused = self.state.active_field == ActiveField::Body;
        div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(bar)
            .child(
                div()
                    .min_h(px(64.0))
                    .max_h(px(130.0))
                    .p(px(8.0))
                    .rounded(px(2.0))
                    .bg(t.bg_input)
                    .border_1()
                    .border_color(if focused { t.border_focus } else { t.border })
                    .font_family("Consolas")
                    .text_xs()
                    .text_color(t.text_primary)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.state.active_field = ActiveField::Body;
                            cx.notify();
                        }),
                    )
                    .child(self.render_field_text(
                        &tab.body_text,
                        "{ \"key\": \"value\" }",
                        focused,
                        t.text_primary,
                        t,
                    )),
            )
    }

    fn render_tests_editor(&self, t: ThemeColors, cx: &mut Context<Self>) -> impl IntoElement {
        let tab = self.state.tab();
        let mut col = div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div()
                    .text_xs()
                    .text_color(t.text_secondary)
                    .child("Aserciones (ej. status = 200, body.status = ok, latency_ms < 500)"),
            );

        for (idx, rule) in tab.assertions.iter().enumerate() {
            let tf = ActiveField::AssertionTarget(idx);
            let ef = ActiveField::AssertionExpected(idx);
            col = col.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .flex_1()
                            .px(px(6.0))
                            .py(px(4.0))
                            .rounded(px(2.0))
                            .bg(t.bg_input)
                            .border_1()
                            .border_color(if self.state.active_field == tf {
                                t.border_focus
                            } else {
                                t.border
                            })
                            .text_xs()
                            .text_color(t.text_primary)
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.state.active_field = tf;
                                    cx.notify();
                                }),
                            )
                            .child(rule.target.clone()),
                    )
                    .child(
                        div()
                            .px(px(6.0))
                            .text_xs()
                            .text_color(t.accent)
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    if let Some(a) = this.state.tab_mut().assertions.get_mut(idx) {
                                        a.op = match a.op {
                                            AssertionOp::Equals => AssertionOp::NotEquals,
                                            AssertionOp::NotEquals => AssertionOp::Contains,
                                            AssertionOp::Contains => AssertionOp::LessThan,
                                            AssertionOp::LessThan => AssertionOp::Exists,
                                            AssertionOp::Exists => AssertionOp::Equals,
                                        };
                                    }
                                    cx.notify();
                                }),
                            )
                            .child(match rule.op {
                                AssertionOp::Equals => "==",
                                AssertionOp::NotEquals => "!=",
                                AssertionOp::Contains => "contains",
                                AssertionOp::LessThan => "<",
                                AssertionOp::Exists => "exists",
                            }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .px(px(6.0))
                            .py(px(4.0))
                            .rounded(px(2.0))
                            .bg(t.bg_input)
                            .border_1()
                            .border_color(if self.state.active_field == ef {
                                t.border_focus
                            } else {
                                t.border
                            })
                            .text_xs()
                            .text_color(t.text_primary)
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.state.active_field = ef;
                                    cx.notify();
                                }),
                            )
                            .child(rule.expected.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(t.text_muted)
                            .cursor_pointer()
                            .hover(|s| s.text_color(t.danger))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.state.tab_mut().assertions.remove(idx);
                                    cx.notify();
                                }),
                            )
                            .child(self.render_trash_icon(t.accent)),
                    ),
            );
        }

        col = col.child(
            div()
                .flex()
                .gap(px(12.0))
                .child(
                    div()
                        .text_xs()
                        .text_color(t.text_secondary)
                        .cursor_pointer()
                        .hover(|s| s.text_color(t.accent))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.state.tab_mut().assertions.push(AssertionRule {
                                    target: "body.status".into(),
                                    op: AssertionOp::Equals,
                                    expected: "ok".into(),
                                });
                                cx.notify();
                            }),
                        )
                        .child("+ Aserción"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(t.text_secondary)
                        .cursor_pointer()
                        .hover(|s| s.text_color(t.accent))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.state.tab_mut().extractors.push(VariableExtractor {
                                    json_path: "$.token".into(),
                                    env_var: "access_token".into(),
                                });
                                cx.notify();
                            }),
                        )
                        .child("+ Extractor {{var}}"),
                ),
        );

        for (idx, ext) in tab.extractors.iter().enumerate() {
            let pf = ActiveField::ExtractorPath(idx);
            let vf = ActiveField::ExtractorVar(idx);
            col = col.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .flex_1()
                            .px(px(6.0))
                            .py(px(4.0))
                            .rounded(px(2.0))
                            .bg(t.bg_input)
                            .border_1()
                            .border_color(if self.state.active_field == pf {
                                t.border_focus
                            } else {
                                t.border
                            })
                            .text_xs()
                            .text_color(t.text_primary)
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.state.active_field = pf;
                                    cx.notify();
                                }),
                            )
                            .child(ext.json_path.clone()),
                    )
                    .child(div().text_xs().text_color(t.text_muted).child("→"))
                    .child(
                        div()
                            .flex_1()
                            .px(px(6.0))
                            .py(px(4.0))
                            .rounded(px(2.0))
                            .bg(t.bg_input)
                            .border_1()
                            .border_color(if self.state.active_field == vf {
                                t.border_focus
                            } else {
                                t.border
                            })
                            .text_xs()
                            .text_color(t.accent)
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.state.active_field = vf;
                                    cx.notify();
                                }),
                            )
                            .child(ext.env_var.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(t.text_muted)
                            .cursor_pointer()
                            .hover(|s| s.text_color(t.danger))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.state.tab_mut().extractors.remove(idx);
                                    cx.notify();
                                }),
                            )
                            .child(self.render_trash_icon(t.accent)),
                    ),
            );
        }

        col
    }

    fn render_env_editor(&self, t: ThemeColors, cx: &mut Context<Self>) -> impl IntoElement {
        let mut col = div()
            .flex()
            .flex_col()
            .gap(px(5.0))
            .child(
                div()
                    .text_xs()
                    .text_color(t.text_secondary)
                    .child("Variables de entorno (úsalas como {{clave}} en URL, headers o body)"),
            );

        for (idx, kv) in self.state.env_rows.iter().enumerate() {
            let kf = ActiveField::EnvKey(idx);
            let vf = ActiveField::EnvValue(idx);
            col = col.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .flex_1()
                            .px(px(8.0))
                            .py(px(4.0))
                            .rounded(px(2.0))
                            .bg(t.bg_input)
                            .border_1()
                            .border_color(if self.state.active_field == kf {
                                t.border_focus
                            } else {
                                t.border
                            })
                            .text_xs()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.state.active_field = kf;
                                    cx.notify();
                                }),
                            )
                            .child(self.render_field_text(
                                &kv.key,
                                "clave",
                                self.state.active_field == kf,
                                t.accent,
                                t,
                            )),
                    )
                    .child(
                        div()
                            .flex_1()
                            .px(px(8.0))
                            .py(px(4.0))
                            .rounded(px(2.0))
                            .bg(t.bg_input)
                            .border_1()
                            .border_color(if self.state.active_field == vf {
                                t.border_focus
                            } else {
                                t.border
                            })
                            .text_xs()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.state.active_field = vf;
                                    cx.notify();
                                }),
                            )
                            .child(self.render_field_text(
                                &kv.value,
                                "valor",
                                self.state.active_field == vf,
                                t.text_primary,
                                t,
                            )),
                    )
                    .child(
                        div()
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.state.env_rows.remove(idx);
                                    this.state.persist_active_env();
                                    cx.notify();
                                }),
                            )
                            .child(self.render_trash_icon(t.accent)),
                    ),
            );
        }

        col.child(
            div()
                .text_xs()
                .text_color(t.text_secondary)
                .cursor_pointer()
                .hover(|s| s.text_color(t.accent))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.state.env_rows.push(KeyValue::new("", ""));
                        cx.notify();
                    }),
                )
                .child("+ Variable"),
        )
    }

    fn render_settings_editor(&self, t: ThemeColors, cx: &mut Context<Self>) -> impl IntoElement {
        let proxy_focused = self.state.active_field == ActiveField::ProxyUrl;
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(16.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .text_xs()
                            .text_color(if self.state.accept_invalid_certs {
                                t.text_primary
                            } else {
                                t.text_muted
                            })
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.state.accept_invalid_certs =
                                        !this.state.accept_invalid_certs;
                                    cx.notify();
                                }),
                            )
                            .child(self.render_checkbox(self.state.accept_invalid_certs, t))
                            .child("Aceptar SSL autofirmados"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .text_xs()
                            .text_color(t.text_secondary)
                            .child(format!("Timeout: {}s", self.state.timeout_secs))
                            .child(
                                div()
                                    .text_color(t.accent)
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.state.timeout_secs = match this.state.timeout_secs
                                            {
                                                10 => 30,
                                                30 => 60,
                                                60 => 120,
                                                _ => 10,
                                            };
                                            cx.notify();
                                        }),
                                    )
                                    .child("↻"),
                            ),
                    ),
            )
            .child(
                div()
                    .px(px(8.0))
                    .py(px(5.0))
                    .rounded(px(2.0))
                    .bg(t.bg_input)
                    .border_1()
                    .border_color(if proxy_focused {
                        t.border_focus
                    } else {
                        t.border
                    })
                    .text_xs()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.state.active_field = ActiveField::ProxyUrl;
                            cx.notify();
                        }),
                    )
                    .child(self.render_field_text(
                        &self.state.proxy_url,
                        "Proxy HTTP/SOCKS opcional (ej. http://127.0.0.1:8888)",
                        proxy_focused,
                        t.text_primary,
                        t,
                    )),
            )
    }

    fn render_live_console(&self, t: ThemeColors, cx: &mut Context<Self>) -> impl IntoElement {
        let tab = self.state.tab();
        let draft_focused = self.state.active_field == ActiveField::WsMessage;

        let mut msgs = div().flex().flex_col().gap(px(3.0)).font_family("Consolas");
        for m in tab.live_messages.iter().rev().take(40).rev() {
            let (prefix, col): (&str, Hsla) = match m.direction {
                WsDirection::Sent => ("↑", rgb(0x60A5FA).into()),
                WsDirection::Received => ("↓", rgb(0x22C55E).into()),
                WsDirection::System => ("•", t.text_muted),
            };
            msgs = msgs.child(
                div()
                    .flex()
                    .gap(px(6.0))
                    .text_xs()
                    .child(div().text_color(col).child(prefix))
                    .child(div().text_color(t.text_primary).child(m.payload.clone())),
            );
        }

        div()
            .flex()
            .flex_col()
            .border_t_1()
            .border_color(t.border)
            .bg(t.bg_input)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(12.0))
                    .py(px(6.0))
                    .bg(t.bg_surface)
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(0x22C55E))
                            .child(format!("● Stream activo ({} eventos)", tab.live_messages.len())),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(t.danger)
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    let t = this.state.tab_mut();
                                    t.ws_session = None;
                                    t.sse_rx = None;
                                    cx.notify();
                                }),
                            )
                            .child("Desconectar"),
                    ),
            )
            .when(tab.ws_session.is_some(), |el| {
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .px(px(12.0))
                        .py(px(6.0))
                        .border_b_1()
                        .border_color(t.border)
                        .child(
                            div()
                                .flex_1()
                                .px(px(8.0))
                                .py(px(4.0))
                                .rounded(px(2.0))
                                .bg(t.bg_window)
                                .border_1()
                                .border_color(if draft_focused {
                                    t.border_focus
                                } else {
                                    t.border
                                })
                                .text_xs()
                                .text_color(if tab.ws_draft.is_empty() {
                                    t.text_muted
                                } else {
                                    t.text_primary
                                })
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.state.active_field = ActiveField::WsMessage;
                                        cx.notify();
                                    }),
                                )
                                .child(if tab.ws_draft.is_empty() {
                                    "Mensaje WebSocket (Enter para enviar)...".into()
                                } else {
                                    tab.ws_draft.clone()
                                }),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(t.accent)
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.state.send_ws_message();
                                        cx.notify();
                                    }),
                                )
                                .child("▶"),
                        ),
                )
            })
            .child(div().p(px(10.0)).max_h(px(240.0)).child(msgs))
    }

    fn render_response_panel(&self, t: ThemeColors, cx: &mut Context<Self>) -> impl IntoElement {
        let tab = self.state.tab();

        if tab.ws_session.is_some() || tab.sse_rx.is_some() || !tab.live_messages.is_empty() {
            return self.render_live_console(t, cx).into_any_element();
        }

        if tab.is_loading {
            return div()
                .flex()
                .items_center()
                .gap(px(10.0))
                .px(px(12.0))
                .py(px(8.0))
                .bg(t.bg_surface)
                .border_t_1()
                .border_color(t.border)
                .child(div().w(px(64.0)).h(px(18.0)).rounded(px(2.0)).bg(t.skeleton))
                .child(div().w(px(48.0)).h(px(12.0)).rounded(px(2.0)).bg(t.skeleton))
                .child(div().w(px(48.0)).h(px(12.0)).rounded(px(2.0)).bg(t.skeleton))
                .into_any_element();
        }

        if let Some(ref err) = tab.last_error {
            return div()
                .px(px(12.0))
                .py(px(8.0))
                .bg(t.bg_surface)
                .border_t_1()
                .border_color(t.danger)
                .text_xs()
                .text_color(t.danger)
                .child(format!("✕ {}", err))
                .into_any_element();
        }

        let Some(ref resp) = tab.response else {
            if self.state.compact_mode {
                return div().into_any_element();
            }
            return div()
                .px(px(12.0))
                .py(px(8.0))
                .bg(t.bg_surface)
                .border_t_1()
                .border_color(t.border)
                .text_xs()
                .text_color(t.text_muted)
                .child("Enter enviar · Ctrl+E modo rápido · Ctrl+T nueva pestaña · Ctrl+S guardar")
                .into_any_element();
        };

        // LEVEL 1: Compact Status Strip — ONLY the status code has a solid colored badge
        let status_bg = status_solid_color(resp.status_code);
        let passed_tests = tab.assertion_results.iter().filter(|a| a.passed).count();
        let total_tests = tab.assertion_results.len();

        let summary_bar = div()
            .flex()
            .items_center()
            .justify_between()
            .px(px(12.0))
            .py(px(7.0))
            .bg(t.bg_surface)
            .border_t_1()
            .border_color(t.border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .child(
                        div()
                            .px(px(7.0))
                            .py(px(2.0))
                            .rounded(px(2.0))
                            .bg(status_bg)
                            .text_color(rgb(0xFFFFFF))
                            .text_xs()
                            .child(format!("{} {}", resp.status_code, resp.status_text)),
                    )
                    .child(
                        div()
                            .text_color(t.text_secondary)
                            .text_xs()
                            .child(format!("{:.0} ms", resp.timings.total_ms)),
                    )
                    .child(
                        div()
                            .text_color(t.text_secondary)
                            .text_xs()
                            .child(format_bytes(resp.size_bytes)),
                    )
                    .child(
                        div()
                            .text_color(t.text_muted)
                            .text_xs()
                            .child(resp.format.label()),
                    )
                    .when(total_tests > 0, |el| {
                        let all_ok = passed_tests == total_tests;
                        el.child(
                            div()
                                .text_xs()
                                .text_color(if all_ok {
                                    rgb(0x22C55E).into()
                                } else {
                                    t.danger
                                })
                                .child(format!("✓ {}/{}", passed_tests, total_tests)),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    // Copy response body icon (NO background)
                    .child(
                        div()
                            .text_xs()
                            .text_color(t.text_secondary)
                            .cursor_pointer()
                            .hover(|s| s.text_color(t.text_primary))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    if let Some(ref r) = this.state.tab().response {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            r.pretty_body(),
                                        ));
                                        this.state.status_banner = Some("Respuesta copiada".into());
                                        cx.notify();
                                    }
                                }),
                            )
                            .child("⎘"),
                    )
                    // Expand/Collapse detail icon
                    .child(
                        div()
                            .px(px(4.0))
                            .text_xs()
                            .text_color(t.text_secondary)
                            .cursor_pointer()
                            .hover(|s| s.text_color(t.text_primary))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    let t = this.state.tab_mut();
                                    t.response_expanded = !t.response_expanded;
                                    cx.notify();
                                }),
                            )
                            .child(if tab.response_expanded { "▲" } else { "▼" }),
                    ),
            );

        let mut wrapper = div().flex().flex_col().child(summary_bar);

        if tab.response_expanded {
            let tabs = [
                (ResponseTab::Body, "Body"),
                (ResponseTab::Headers, "Headers"),
                (ResponseTab::Cookies, "Cookies"),
                (ResponseTab::Timeline, "Timeline"),
                (ResponseTab::Tests, "Tests"),
                (ResponseTab::Code, "Code"),
            ];
            let mut detail_tabs = div()
                .flex()
                .items_center()
                .justify_between()
                .px(px(12.0))
                .bg(t.bg_surface)
                .border_t_1()
                .border_color(t.border);

            let mut left_tabs = div().flex().gap(px(14.0));
            for (rtab, label) in tabs {
                let active = tab.response_tab == rtab;
                left_tabs = left_tabs.child(
                    div()
                        .py(px(6.0))
                        .border_b_2()
                        .border_color(if active { t.accent } else { t.bg_surface })
                        .text_color(if active {
                            t.text_primary
                        } else {
                            t.text_muted
                        })
                        .text_xs()
                        .cursor_pointer()
                        .hover(|s| s.text_color(t.text_primary))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                this.state.tab_mut().response_tab = rtab;
                                cx.notify();
                            }),
                        )
                        .child(label),
                );
            }

            let search_focused = self.state.active_field == ActiveField::ResponseSearch;
            let right_tools = div()
                .flex()
                .items_center()
                .gap(px(10.0))
                .when(tab.response_tab == ResponseTab::Body, |el| {
                    el.child(
                        div()
                            .w(px(150.0))
                            .px(px(6.0))
                            .py(px(2.0))
                            .rounded(px(2.0))
                            .bg(t.bg_input)
                            .border_1()
                            .border_color(if search_focused {
                                t.border_focus
                            } else {
                                t.border
                            })
                            .text_xs()
                            .text_color(if tab.response_search.is_empty() {
                                t.text_muted
                            } else {
                                t.text_primary
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.state.active_field = ActiveField::ResponseSearch;
                                    cx.notify();
                                }),
                            )
                            .child(if tab.response_search.is_empty() {
                                "⌕ Ctrl+F".into()
                            } else {
                                tab.response_search.clone()
                            }),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(if tab.response_minified {
                                t.accent
                            } else {
                                t.text_muted
                            })
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    let t = this.state.tab_mut();
                                    t.response_minified = !t.response_minified;
                                    cx.notify();
                                }),
                            )
                            .child("{}"),
                    )
                });

            detail_tabs = detail_tabs.child(left_tabs).child(right_tools);

            let detail_content = match tab.response_tab {
                ResponseTab::Body => {
                    let text = if tab.response_minified {
                        String::from_utf8_lossy(&resp.body).to_string()
                    } else {
                        resp.pretty_body()
                    };
                    let filter = tab.response_search.trim().to_ascii_lowercase();
                    let all_lines: Vec<&str> = text
                        .lines()
                        .filter(|l| filter.is_empty() || l.to_ascii_lowercase().contains(&filter))
                        .collect();
                    let offset = tab
                        .response_scroll_offset
                        .min(all_lines.len().saturating_sub(1));

                    let mut lines_col = div().flex().flex_col().gap(px(2.0)).font_family("Consolas");
                    for line in all_lines.iter().skip(offset).take(80) {
                        let color = syntax_line_color(line, resp.format, t);
                        lines_col = lines_col.child(
                            div()
                                .text_xs()
                                .text_color(color)
                                .child(SharedString::from((*line).to_string())),
                        );
                    }
                    lines_col.into_any_element()
                }
                ResponseTab::Headers => {
                    let mut col = div().flex().flex_col().gap(px(4.0)).font_family("Consolas");
                    for h in &resp.headers {
                        col = col.child(
                            div()
                                .flex()
                                .gap(px(8.0))
                                .text_xs()
                                .child(div().text_color(t.accent).child(h.key.clone()))
                                .child(div().text_color(t.text_primary).child(h.value.clone())),
                        );
                    }
                    col.into_any_element()
                }
                ResponseTab::Cookies => {
                    let mut col = div().flex().flex_col().gap(px(4.0));
                    if resp.cookies.is_empty() {
                        col = col.child(
                            div()
                                .text_xs()
                                .text_color(t.text_muted)
                                .child("Sin cookies."),
                        );
                    } else {
                        for c in &resp.cookies {
                            col = col.child(div().text_xs().text_color(t.text_primary).child(
                                format!(
                                    "{}={} (HttpOnly: {}, Secure: {})",
                                    c.name, c.value, c.http_only, c.secure
                                ),
                            ));
                        }
                    }
                    col.into_any_element()
                }
                ResponseTab::Timeline => {
                    let tm = resp.timings;
                    let total = tm.total_ms.max(1.0);
                    let phases: [(&str, f64, Hsla); 5] = [
                        ("DNS", tm.dns_ms, rgb(0x0EA5E9).into()),
                        ("TCP", tm.tcp_ms, rgb(0xF97316).into()),
                        ("TLS", tm.tls_ms, rgb(0xA855F7).into()),
                        ("TTFB", tm.ttfb_ms, rgb(0x22C55E).into()),
                        ("Descarga", tm.download_ms, rgb(0x3B82F6).into()),
                    ];
                    let mut col = div().flex().flex_col().gap(px(6.0));
                    for (name, ms, color) in phases {
                        let bar_w = ((ms / total) * 260.0).clamp(4.0, 260.0) as f32;
                        col = col.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(10.0))
                                .text_xs()
                                .child(div().w(px(66.0)).text_color(t.text_secondary).child(name))
                                .child(div().w(px(bar_w)).h(px(8.0)).rounded(px(2.0)).bg(color))
                                .child(
                                    div()
                                        .text_color(t.text_primary)
                                        .child(format!("{:.1} ms", ms)),
                                ),
                        );
                    }
                    col.into_any_element()
                }
                ResponseTab::Tests => {
                    let mut col = div().flex().flex_col().gap(px(4.0));
                    if tab.assertion_results.is_empty() {
                        col = col.child(
                            div()
                                .text_xs()
                                .text_color(t.text_muted)
                                .child("Agrega aserciones en la pestaña Tests."),
                        );
                    } else {
                        for res in &tab.assertion_results {
                            col = col.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .text_xs()
                                    .child(
                                        div()
                                            .text_color(if res.passed {
                                                rgb(0x22C55E).into()
                                            } else {
                                                t.danger
                                            })
                                            .child(if res.passed { "✓" } else { "✕" }),
                                    )
                                    .child(div().text_color(t.text_primary).child(format!(
                                        "{} {:?} {} (actual: {})",
                                        res.rule.target,
                                        res.rule.op,
                                        res.rule.expected,
                                        res.actual
                                    ))),
                            );
                        }
                    }
                    col.into_any_element()
                }
                ResponseTab::Code => {
                    let saved = tab.to_saved_request(None);
                    let snippet = generate_snippet(&saved, tab.snippet_lang);
                    let snippet_copy = snippet.clone();

                    let mut lang_bar = div().flex().items_center().justify_between().pb(px(6.0));
                    let mut langs = div().flex().gap(px(10.0));
                    for &lang in SnippetLanguage::all() {
                        let active = tab.snippet_lang == lang;
                        langs = langs.child(
                            div()
                                .text_xs()
                                .text_color(if active { t.accent } else { t.text_muted })
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        this.state.tab_mut().snippet_lang = lang;
                                        cx.notify();
                                    }),
                                )
                                .child(lang.label()),
                        );
                    }
                    lang_bar = lang_bar.child(langs).child(
                        div()
                            .text_xs()
                            .text_color(t.accent)
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        snippet_copy.clone(),
                                    ));
                                    this.state.status_banner = Some("Snippet copiado".into());
                                    cx.notify();
                                }),
                            )
                            .child("⎘ Copiar"),
                    );

                    let mut code_lines = div().flex().flex_col().gap(px(2.0)).font_family("Consolas");
                    for line in snippet.lines() {
                        code_lines = code_lines.child(
                            div()
                                .text_xs()
                                .text_color(t.text_primary)
                                .child(SharedString::from(line.to_string())),
                        );
                    }

                    div()
                        .flex()
                        .flex_col()
                        .child(lang_bar)
                        .child(code_lines)
                        .into_any_element()
                }
            };

            wrapper = wrapper.child(detail_tabs).child(
                div()
                    .p(px(12.0))
                    .max_h(px(290.0))
                    .overflow_hidden()
                    .bg(t.bg_input)
                    .on_scroll_wheel(cx.listener(Self::on_response_scroll))
                    .child(detail_content),
            );
        }

        wrapper.into_any_element()
    }

    fn render_history_view(&self, t: ThemeColors, cx: &mut Context<Self>) -> impl IntoElement {
        let search_text = self
            .state
            .history_filter
            .search
            .clone()
            .unwrap_or_default();
        let search_focused = self.state.active_field == ActiveField::HistorySearch;
        let selected_count = self.state.selected_history_ids.len();
        let total_records = self.state.history_page.total_count;
        let all_selected = total_records > 0 && selected_count >= total_records;

        let toolbar = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(10.0))
            .px(px(10.0))
            .py(px(8.0))
            .bg(t.bg_surface)
            .border_b_1()
            .border_color(t.border)
            // Global Select-All Checkbox (selects ALL records across ALL pages)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.state.toggle_select_all_history();
                            cx.notify();
                        }),
                    )
                    .child(self.render_checkbox(all_selected, t))
                    .child(
                        div()
                            .text_xs()
                            .text_color(if all_selected {
                                t.accent
                            } else {
                                t.text_secondary
                            })
                            .child("Todos"),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .px(px(8.0))
                    .py(px(5.0))
                    .rounded(px(2.0))
                    .bg(t.bg_input)
                    .border_1()
                    .border_color(if search_focused {
                        t.border_focus
                    } else {
                        t.border
                    })
                    .text_xs()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.state.active_field = ActiveField::HistorySearch;
                            cx.notify();
                        }),
                    )
                    .child(self.render_field_text(
                        &search_text,
                        "⌕ Buscar en el historial...",
                        search_focused,
                        t.text_primary,
                        t,
                    )),
            )
            // Single-color Trash Can button to delete selected records (no background, no text)
            .when(selected_count > 0, |el| {
                el.child(
                    div()
                        .px(px(6.0))
                        .py(px(4.0))
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                if this.state.selected_history_ids.len()
                                    >= this.state.history_page.total_count
                                    && this.state.history_page.total_count > 0
                                {
                                    this.state.request_delete_all_history();
                                } else {
                                    let ids: Vec<String> =
                                        this.state.selected_history_ids.iter().cloned().collect();
                                    this.state.request_delete_history(ids);
                                }
                                cx.notify();
                            }),
                        )
                        .child(self.render_trash_icon(t.danger)),
                )
            });

        let mut rows = div()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .p(px(8.0))
            .flex_1()
            .max_h(px(450.0))
            .overflow_hidden()
            .on_scroll_wheel(cx.listener(Self::on_history_scroll));
        if self.state.history_page.items.is_empty() {
            rows = rows.child(
                div()
                    .p(px(8.0))
                    .text_xs()
                    .text_color(t.text_muted)
                    .child("Sin registros."),
            );
        } else {
            let offset = self
                .state
                .history_scroll_offset
                .min(self.state.history_page.items.len().saturating_sub(1));
            for entry in self.state.history_page.items.iter().skip(offset) {
                let id_for_select = entry.id.clone();
                let id_for_del = entry.id.clone();
                let url_load = entry.url.clone();
                let method = HttpMethod::from_str_lossy(&entry.method);
                let proto = entry.protocol;
                let checked = self.state.selected_history_ids.contains(&entry.id);
                let status = entry.status_code.unwrap_or(0) as u16;

                rows = rows.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .px(px(8.0))
                        .py(px(5.0))
                        .rounded(px(2.0))
                        .border_b_1()
                        .border_color(t.border)
                        .hover(|s| s.bg(t.bg_hover))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(10.0))
                                .child(
                                    div()
                                        .cursor_pointer()
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                if this
                                                    .state
                                                    .selected_history_ids
                                                    .contains(&id_for_select)
                                                {
                                                    this.state
                                                        .selected_history_ids
                                                        .remove(&id_for_select);
                                                } else {
                                                    this.state
                                                        .selected_history_ids
                                                        .insert(id_for_select.clone());
                                                }
                                                cx.notify();
                                            }),
                                        )
                                        .child(self.render_checkbox(checked, t)),
                                )
                                .child(
                                    div()
                                        .w(px(46.0))
                                        .text_xs()
                                        .text_color(method_text_color(method, self.state.dark_mode))
                                        .child(method.as_str()),
                                )
                                .child(
                                    div()
                                        .px(px(5.0))
                                        .py(px(1.0))
                                        .rounded(px(2.0))
                                        .bg(status_solid_color(status))
                                        .text_color(rgb(0xFFFFFF))
                                        .text_xs()
                                        .child(status.to_string()),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(t.text_primary)
                                        .cursor_pointer()
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                let tab = this.state.tab_mut();
                                                tab.url_input.set_text(url_load.clone());
                                                tab.method = method;
                                                tab.protocol = proto;
                                                this.state.show_history_view = false;
                                                cx.notify();
                                            }),
                                        )
                                        .child(entry.url.clone()),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(10.0))
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(t.text_muted)
                                        .child(format!("{} ms", entry.duration_ms.unwrap_or(0))),
                                )
                                .child(
                                    div()
                                        .cursor_pointer()
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                this.state
                                                    .request_delete_history(vec![id_for_del.clone()]);
                                                cx.notify();
                                            }),
                                        )
                                        .child(self.render_trash_icon(t.accent)),
                                ),
                        ),
                );
            }
        }

        let total_pages = (total_records + 29) / 30;
        let current_page = self.state.history_filter.page;

        let pagination = div()
            .flex()
            .items_center()
            .justify_between()
            .px(px(12.0))
            .py(px(7.0))
            .bg(t.bg_surface)
            .border_t_1()
            .border_color(t.border)
            .child(div().text_xs().text_color(t.text_muted).child(format!(
                "{} / {} ({})",
                current_page + 1,
                total_pages.max(1),
                total_records
            )))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .child(
                        div()
                            .px(px(6.0))
                            .text_sm()
                            .text_color(if current_page > 0 {
                                t.text_primary
                            } else {
                                t.text_muted
                            })
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    if this.state.history_filter.page > 0 {
                                        this.state.history_filter.page -= 1;
                                        this.state.refresh_history();
                                        cx.notify();
                                    }
                                }),
                            )
                            .child("‹"),
                    )
                    .child(
                        div()
                            .px(px(6.0))
                            .text_sm()
                            .text_color(if current_page + 1 < total_pages {
                                t.text_primary
                            } else {
                                t.text_muted
                            })
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    if this.state.history_filter.page + 1 < total_pages {
                                        this.state.history_filter.page += 1;
                                        this.state.refresh_history();
                                        cx.notify();
                                    }
                                }),
                            )
                            .child("›"),
                    ),
            );

        div()
            .flex()
            .flex_col()
            .flex_1()
            .child(toolbar)
            .child(rows)
            .child(pagination)
    }

    /// Centered confirmation modal overlay (always visible above any list).
    fn render_confirm_modal(&self, t: ThemeColors, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(ref confirm) = self.state.confirm_delete else {
            return div();
        };

        let msg = match confirm {
            DeleteConfirmation::Selected(ids) if ids.len() == 1 => {
                "¿Estás seguro de que deseas eliminar este registro de la base de datos?".to_string()
            }
            DeleteConfirmation::Selected(ids) => {
                format!(
                    "¿Estás seguro de que deseas eliminar los {} registros seleccionados de la base de datos?",
                    ids.len()
                )
            }
            DeleteConfirmation::All => {
                format!(
                    "¿Estás seguro de que deseas eliminar todos los {} registros de la base de datos?",
                    self.state.history_page.total_count
                )
            }
        };

        div()
            .absolute()
            .inset_0()
            .bg(gpui::rgba(0x00000099))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w(px(400.0))
                    .p(px(16.0))
                    .rounded(px(3.0))
                    .bg(t.bg_elevated)
                    .border_1()
                    .border_color(t.border)
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    .child(
                        div()
                            .text_sm()
                            .text_color(t.text_primary)
                            .child("Confirmar eliminación"),
                    )
                    .child(div().text_xs().text_color(t.text_secondary).child(msg))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap(px(16.0))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(t.text_secondary)
                                    .cursor_pointer()
                                    .hover(|s| s.text_color(t.text_primary))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.state.confirm_delete = None;
                                            cx.notify();
                                        }),
                                    )
                                    .child("Cancelar"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(t.danger)
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.state.confirm_delete_action();
                                            this.state.history_scroll_offset = 0;
                                            cx.notify();
                                        }),
                                    )
                                    .child("Eliminar"),
                            ),
                    ),
            )
    }

    fn render_overlays(&self, t: ThemeColors, cx: &mut Context<Self>) -> impl IntoElement {
        let mut overlay = div().flex().flex_col();

        if let Some(ref banner) = self.state.status_banner {
            overlay = overlay.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(12.0))
                    .py(px(4.0))
                    .bg(t.bg_surface)
                    .border_t_1()
                    .border_color(t.border)
                    .child(div().text_xs().text_color(t.accent).child(banner.clone()))
                    .child(
                        div()
                            .text_xs()
                            .text_color(t.text_muted)
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.state.status_banner = None;
                                    cx.notify();
                                }),
                            )
                            .child("×"),
                    ),
            );
        }

        if let Some(ref toast) = self.state.undo_toast {
            let pct = (toast.remaining_fraction() * 100.0).max(0.0);
            overlay = overlay.child(
                div()
                    .flex()
                    .flex_col()
                    .bg(t.bg_elevated)
                    .border_t_1()
                    .border_color(t.border)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .px(px(12.0))
                            .py(px(6.0))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(t.text_secondary)
                                    .child(toast.message.clone()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(t.accent)
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.state.undo_delete();
                                            cx.notify();
                                        }),
                                    )
                                    .child("↺ Deshacer"),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(2.0))
                            .bg(t.bg_surface)
                            .child(div().w(px(pct * 3.0)).h(px(2.0)).bg(t.accent)),
                    ),
            );
        }

        overlay
    }
}

impl Focusable for ApiClientView {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for ApiClientView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_window_height(window);
        let t = self.theme();

        let center = if self.state.show_history_view {
            self.render_history_view(t, cx).into_any_element()
        } else if self.state.compact_mode {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .child(self.render_response_panel(t, cx))
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .child(self.render_request_tabs(t, cx))
                .child(self.render_response_panel(t, cx))
                .into_any_element()
        };

        div()
            .relative()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .flex()
            .flex_col()
            .size_full()
            .bg(t.bg_window)
            .text_color(t.text_primary)
            .child(self.render_tab_strip(t, cx))
            .child(self.render_top_bar(t, cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .child(self.render_sidebar(t, cx))
                    .child(center),
            )
            .child(self.render_overlays(t, cx))
            .child(self.render_dropdowns(t, cx))
            .child(self.render_autocomplete(t, cx))
            .child(self.render_confirm_modal(t, cx))
    }
}

fn syntax_line_color(line: &str, format: ResponseFormat, t: ThemeColors) -> Hsla {
    if format == ResponseFormat::Json {
        let trimmed = line.trim_start();
        if trimmed.starts_with('"') && trimmed.contains("\":") {
            return rgb(0x60A5FA).into();
        }
        if trimmed.starts_with('{')
            || trimmed.starts_with('}')
            || trimmed.starts_with('[')
            || trimmed.starts_with(']')
        {
            return t.text_muted;
        }
    }
    t.text_primary
}
