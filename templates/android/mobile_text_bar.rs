//! Floating mobile text selection context menu for egui text fields.
//!
//! Provides a touch-friendly "Select all, Cut, Copy, Paste, Delete" bar that appears
//! above (or below) the currently focused text field on mobile/Android.
//! Cut, Copy, and Delete buttons appear ONLY when text is currently selected.
//! Uses the native egui visuals/styling of the host application, with small outlines
//! around each button.

use egui::{
    pos2, vec2, Align2, Area, Context, CornerRadius, Event, FontId, Id, Key, Modifiers,
    Order, Rect, Stroke,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Cut,
    Copy,
    Paste,
    Delete,
}

static BAR_BUTTONS: std::sync::Mutex<Vec<(Rect, Action)>> = std::sync::Mutex::new(Vec::new());

/// Whether a hardware keyboard is attached.
///
/// With a keyboard the soft keyboard is not needed, and a bar that stands in for it (cut, copy,
/// paste, delete) only gets in the way: the keyboard does all of that with Ctrl+X, Ctrl+C, Ctrl+V
/// and Delete. The state comes from the device's own configuration, which the builder's
/// android-activity keeps up to date.
pub fn hardware_keyboard_connected() -> bool {
    android_activity::hardware_keyboard_connected()
}

static ACTIVE_TOUCH: std::sync::Mutex<Option<(egui::TouchId, Action)>> = std::sync::Mutex::new(None);
static ACTIVE_POINTER: std::sync::Mutex<Option<Action>> = std::sync::Mutex::new(None);

pub static CLIPBOARD_GETTER: std::sync::RwLock<Option<Box<dyn Fn() -> String + Send + Sync>>> =
    std::sync::RwLock::new(None);
pub static CLIPBOARD_SETTER: std::sync::RwLock<Option<Box<dyn Fn(&str) + Send + Sync>>> =
    std::sync::RwLock::new(None);

pub fn set_clipboard_getter<F: Fn() -> String + Send + Sync + 'static>(getter: F) {
    if let Ok(mut g) = CLIPBOARD_GETTER.write() {
        *g = Some(Box::new(getter));
    }
}

pub fn set_clipboard_setter<F: Fn(&str) + Send + Sync + 'static>(setter: F) {
    if let Ok(mut s) = CLIPBOARD_SETTER.write() {
        *s = Some(Box::new(setter));
    }
}

fn get_clipboard_text() -> Option<String> {
    if let Ok(g) = CLIPBOARD_GETTER.read() {
        if let Some(getter) = g.as_ref() {
            let text = getter();
            if !text.is_empty() {
                return Some(text);
            }
        }
    }
    None
}

/// Intercepts touches and pointer events on the mobile text bar before egui sees them.
/// Consumes interactions with the bar so egui does NOT surrender focus on the active TextEdit,
/// and synthesizes the corresponding editing events directly into `raw.events`.
pub fn process_raw_input(ctx: &Context, raw: &mut egui::RawInput) {
    if rebound_overlay::process_raw_input(ctx, raw) { return; }
    if option_env!("ARTCRAFT_NO_BUTTONS").is_some() {
        return;
    }
    if hardware_keyboard_connected() {
        // Nothing to press: the hardware keyboard does it.
        if let Ok(mut b) = BAR_BUTTONS.lock() {
            b.clear();
        }
        return;
    }
    let buttons = {
        if let Ok(g) = BAR_BUTTONS.lock() {
            g.clone()
        } else {
            Vec::new()
        }
    };

    if buttons.is_empty() {
        return;
    }

    let mut tap_action = None;

    raw.events.retain(|event| {
        match event {
            Event::Touch { id, phase, pos, .. } => {
                if *phase == egui::TouchPhase::Start {
                    if let Some((_, action)) = buttons.iter().find(|(r, _)| r.contains(*pos)) {
                        if let Ok(mut touch) = ACTIVE_TOUCH.lock() {
                            *touch = Some((*id, *action));
                        }
                        return false;
                    }
                }

                let mut active = ACTIVE_TOUCH.lock();
                if let Ok(ref mut active_opt) = active {
                    if let Some((t_id, action)) = **active_opt {
                        if t_id == *id {
                            if *phase == egui::TouchPhase::End {
                                if buttons.iter().any(|(r, a)| *a == action && r.contains(*pos)) {
                                    tap_action = Some(action);
                                }
                                **active_opt = None;
                            } else if *phase == egui::TouchPhase::Cancel {
                                **active_opt = None;
                            }
                            return false;
                        }
                    }
                }
                true
            }
            Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, .. } => {
                if *pressed {
                    if let Some((_, action)) = buttons.iter().find(|(r, _)| r.contains(*pos)) {
                        if let Ok(mut ptr) = ACTIVE_POINTER.lock() {
                            *ptr = Some(*action);
                        }
                        return false;
                    }
                } else {
                    let mut ptr = ACTIVE_POINTER.lock();
                    if let Ok(ref mut ptr_opt) = ptr {
                        if let Some(action) = ptr_opt.take() {
                            if buttons.iter().any(|(r, a)| *a == action && r.contains(*pos)) {
                                tap_action = Some(action);
                            }
                            return false;
                        }
                    }
                }
                true
            }
            Event::PointerMoved(_) => {
                if let Ok(ptr) = ACTIVE_POINTER.lock() {
                    if ptr.is_some() {
                        return false;
                    }
                }
                true
            }
            _ => true,
        }
    });

    if let Some(action) = tap_action {
        match action {
            Action::Cut => {
                raw.events.push(Event::Cut);
            }
            Action::Copy => {
                raw.events.push(Event::Copy);
            }
            Action::Paste => {
                if let Some(text) = get_clipboard_text() {
                    raw.events.push(Event::Paste(text));
                } else {
                    for pressed in [true, false] {
                        raw.events.push(Event::Key {
                            key: Key::V,
                            physical_key: None,
                            pressed,
                            repeat: false,
                            modifiers: Modifiers::COMMAND,
                        });
                    }
                }
            }
            Action::Delete => {
                for pressed in [true, false] {
                    raw.events.push(Event::Key {
                        key: Key::Backspace,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers: Modifiers::NONE,
                    });
                }
            }
        }
        ctx.request_repaint();
    }
}

/// Renders the mobile text context bar if a text field is currently focused.
/// Safe to call every frame inside the UI pass.
pub fn show_text_bar(ctx: &Context) {
    rebound_overlay::show(ctx);
    if option_env!("ARTCRAFT_NO_BUTTONS").is_some() {
        return;
    }
    if hardware_keyboard_connected() {
        // A hardware keyboard is attached: the soft keyboard is not needed, and neither is a bar
        // that stands in for it.
        if let Ok(mut b) = BAR_BUTTONS.lock() {
            b.clear();
        }
        return;
    }
    let Some(field_id) = ctx.memory(|m| m.focused()) else {
        if let Ok(mut b) = BAR_BUTTONS.lock() {
            b.clear();
        }
        return;
    };

    // Only display if the context actually wants keyboard input or is editing text
    if !ctx.egui_wants_keyboard_input() && ctx.output(|o| o.ime.is_none()) {
        if let Ok(mut b) = BAR_BUTTONS.lock() {
            b.clear();
        }
        return;
    }

    // Determine if text is currently selected
    let has_selection = egui::text_edit::TextEditState::load(ctx, field_id)
        .and_then(|state| state.cursor.char_range())
        .map_or(false, |range| range.primary.index != range.secondary.index);

    // The context bar only appears when text is selected (Cut, Copy, Paste, Delete)
    if !has_selection {
        if let Ok(mut b) = BAR_BUTTONS.lock() {
            b.clear();
        }
        return;
    }

    // Determine field geometry (prefer IME output rect, fallback to response rect)
    let field_rect = ctx
        .output(|o| o.ime.as_ref().map(|i| i.rect))
        .or_else(|| ctx.read_response(field_id).map(|r| r.rect));

    let Some(field) = field_rect else {
        if let Ok(mut b) = BAR_BUTTONS.lock() {
            b.clear();
        }
        return;
    };

    // All 4 buttons appear on selected text
    let actions = [
        ("Cut", Action::Cut),
        ("Copy", Action::Copy),
        ("Paste", Action::Paste),
        ("Delete", Action::Delete),
    ];

    let btn_w = 70.0f32;
    let btn_h = 30.0f32;
    let pad = 4.0f32;
    let spacing = 4.0f32;
    let total_w = 2.0 * pad + actions.len() as f32 * btn_w + actions.len().saturating_sub(1) as f32 * spacing;
    let total_h = btn_h + 2.0 * pad;

    let screen = ctx.content_rect();
    let x = (field.center().x - total_w / 2.0)
        .clamp(screen.left() + 4.0, (screen.right() - total_w - 4.0).max(screen.left() + 4.0));
    let y = if field.top() - total_h - 6.0 >= screen.top() + 4.0 {
        field.top() - total_h - 6.0
    } else {
        field.bottom() + 6.0
    };

    let mut new_buttons = Vec::with_capacity(actions.len());

    // Use non-interactable Area with Order::Tooltip to float above everything without stealing focus
    Area::new(Id::new("artcraft_mobile_text_bar"))
        .order(Order::Tooltip)
        .fixed_pos(pos2(x, y))
        .interactable(false)
        .show(ctx, |ui| {
            let visuals = ui.visuals().clone();
            let bg_color = visuals.window_fill();
            let stroke = visuals.window_stroke();
            let text_color = visuals.widgets.inactive.fg_stroke.color;
            let btn_stroke = Stroke::new(1.0, visuals.widgets.noninteractive.bg_stroke.color);
            let btn_fill = visuals.widgets.inactive.weak_bg_fill;
            let btn_active_fill = visuals.widgets.active.bg_fill;

            let bar_rect = Rect::from_min_size(pos2(x, y), vec2(total_w, total_h));
            ui.painter().rect(
                bar_rect,
                CornerRadius::same(8),
                bg_color,
                stroke,
                egui::StrokeKind::Inside,
            );

            let active_action = {
                let t = ACTIVE_TOUCH.lock().ok().and_then(|g| g.map(|(_, a)| a));
                let p = ACTIVE_POINTER.lock().ok().and_then(|g| *g);
                t.or(p)
            };

            for (i, (label, action)) in actions.iter().enumerate() {
                let btn_x = x + pad + i as f32 * (btn_w + spacing);
                let btn_y = y + pad;
                let r = Rect::from_min_size(pos2(btn_x, btn_y), vec2(btn_w, btn_h));

                let fill = if active_action == Some(*action) {
                    btn_active_fill
                } else {
                    btn_fill
                };

                // Each button has a clean pill fill and a small outline
                ui.painter().rect(
                    r,
                    CornerRadius::same(5),
                    fill,
                    btn_stroke,
                    egui::StrokeKind::Inside,
                );

                ui.painter().text(
                    r.center(),
                    Align2::CENTER_CENTER,
                    *label,
                    FontId::proportional(12.5),
                    text_color,
                );

                new_buttons.push((r, *action));
            }
        });

    if let Ok(mut b) = BAR_BUTTONS.lock() {
        *b = new_buttons;
    }
}

// === REBOUND_OVERLAY_BEGIN ===
#[allow(dead_code, unused_imports)]
mod rebound_overlay {
    use egui::{
        Align2, Color32, Context, CornerRadius, Event, FontId, Id, Key, LayerId, Modifiers,
        MouseWheelSource, MouseWheelUnit, Order, PointerButton, Pos2, RawInput, Rect, Shape,
        Stroke, StrokeKind, TouchId, TouchPhase, Vec2, pos2, vec2,
    };
    use std::path::PathBuf;
    use std::sync::{Mutex, OnceLock};
    use std::time::Instant;

    static ENABLED: OnceLock<bool> = OnceLock::new();
    static STATE: OnceLock<Mutex<OverlayState>> = OnceLock::new();

    fn is_enabled() -> bool {
        *ENABLED.get_or_init(|| std::env::var_os("EFFECTCRAFT_REBOUND").is_some())
    }

    #[derive(Clone, Debug)]
    enum Action {
        DragPill,
        ToggleKb,
        ToggleMouse,
        ToggleDpi,
        ToggleQwerty,
        CloseKb,
        CloseDpi,
        ModCtrl,
        ModShift,
        ModAlt,
        SendKey {
            key: Key,
            text: Option<&'static str>,
            shift_text: Option<&'static str>,
            ctrl: bool,
            shift: bool,
        },
        MouseLeft,
        MouseRight,
        MouseHold,
        MouseScroll(f32),
        DpiStep(f32),
        DpiSet(f32),
        SpeedStep(f32),
        OpacityStep(f32),
    }

    struct HitBtn {
        rect: Rect,
        action: Action,
    }

    struct OverlayState {
        initialized: bool,
        kb_open: bool,
        qwerty: bool,
        mouse_open: bool,
        dpi_open: bool,
        hold_drag: bool,

        ctrl_on: bool,
        shift_on: bool,
        alt_on: bool,

        zoom: f32,
        zoom_applied: bool,
        mouse_speed: f32,
        kb_opacity: f32,

        pill_pos: Pos2,
        pill_pos_set: bool,
        cursor_pos: Pos2,
        cursor_init: bool,
        last_screen: Rect,

        overlay_rects: Vec<Rect>,
        buttons: Vec<HitBtn>,

        overlay_touches: Vec<TouchId>,
        pill_drag_touch: Option<TouchId>,
        pill_drag_pointer: bool,
        pill_drag_offset: Vec2,

        trackpad_touches: Vec<(TouchId, Pos2)>,
        tap_start: Option<Instant>,
        tap_dist: f32,
        tap_max_fingers: usize,

        out_events: Vec<Event>,
        next_frame_events: Vec<Event>,
    }

    impl OverlayState {
        fn new() -> Self {
            let mut s = Self {
                initialized: false,
                kb_open: false,
                qwerty: false,
                mouse_open: false,
                dpi_open: false,
                hold_drag: false,
                ctrl_on: false,
                shift_on: false,
                alt_on: false,
                zoom: 1.0,
                zoom_applied: false,
                mouse_speed: 1.4,
                kb_opacity: 0.90,
                pill_pos: pos2(20.0, 8.0),
                pill_pos_set: false,
                cursor_pos: pos2(320.0, 200.0),
                cursor_init: false,
                last_screen: Rect::from_min_size(Pos2::ZERO, vec2(960.0, 540.0)),
                overlay_rects: Vec::new(),
                buttons: Vec::new(),
                overlay_touches: Vec::new(),
                pill_drag_touch: None,
                pill_drag_pointer: false,
                pill_drag_offset: Vec2::ZERO,
                trackpad_touches: Vec::new(),
                tap_start: None,
                tap_dist: 0.0,
                tap_max_fingers: 0,
                out_events: Vec::new(),
                next_frame_events: Vec::new(),
            };
            s.load_config();
            s
        }

        fn cfg_path() -> Option<PathBuf> {
            std::env::var_os("EFFECTCRAFT_REBOUND_DIR")
                .map(|d| PathBuf::from(d).join("rebound_overlay.cfg"))
        }

        fn load_config(&mut self) {
            let Some(path) = Self::cfg_path() else { return; };
            let Ok(txt) = std::fs::read_to_string(path) else { return; };
            for line in txt.lines() {
                let Some((k, v)) = line.split_once('=') else { continue; };
                let Ok(val) = v.trim().parse::<f32>() else { continue; };
                match k.trim() {
                    "zoom" => self.zoom = val.clamp(0.60, 1.35),
                    "speed" => self.mouse_speed = val.clamp(0.5, 3.5),
                    "opacity" => self.kb_opacity = val.clamp(0.40, 1.0),
                    "pill_x" => {
                        self.pill_pos.x = val;
                        self.pill_pos_set = true;
                    }
                    "pill_y" => {
                        self.pill_pos.y = val;
                        self.pill_pos_set = true;
                    }
                    _ => {}
                }
            }
        }

        fn save_config(&self) {
            let Some(path) = Self::cfg_path() else { return; };
            let body = format!(
                "zoom={:.2}\nspeed={:.2}\nopacity={:.2}\npill_x={:.1}\npill_y={:.1}\n",
                self.zoom, self.mouse_speed, self.kb_opacity, self.pill_pos.x, self.pill_pos.y
            );
            let _ = std::fs::write(path, body);
        }

        fn hit_overlay(&self, p: Pos2) -> bool {
            self.overlay_rects.iter().any(|r| r.contains(p))
        }

        fn find_button(&self, p: Pos2) -> Option<Action> {
            for b in self.buttons.iter().rev() {
                if b.rect.contains(p) {
                    return Some(b.action.clone());
                }
            }
            None
        }

        fn current_mods(&self, force_ctrl: bool, force_shift: bool) -> Modifiers {
            let ctrl = self.ctrl_on || force_ctrl;
            let shift = self.shift_on || force_shift;
            Modifiers {
                alt: self.alt_on,
                ctrl,
                shift,
                mac_cmd: false,
                command: ctrl,
            }
        }

        fn queue_click(&mut self, button: PointerButton) {
            if self.hold_drag {
                self.hold_drag = false;
                self.out_events.push(Event::PointerButton {
                    pos: self.cursor_pos,
                    button: PointerButton::Primary,
                    pressed: false,
                    modifiers: Modifiers::NONE,
                });
            }
            let mods = self.current_mods(false, false);
            self.out_events.push(Event::PointerMoved(self.cursor_pos));
            self.out_events.push(Event::PointerButton {
                pos: self.cursor_pos,
                button,
                pressed: true,
                modifiers: mods,
            });
            self.next_frame_events.push(Event::PointerMoved(self.cursor_pos));
            self.next_frame_events.push(Event::PointerButton {
                pos: self.cursor_pos,
                button,
                pressed: false,
                modifiers: mods,
            });
        }

        fn trigger_action(&mut self, action: Action, ctx: &Context) {
            match action {
                Action::DragPill => {}
                Action::ToggleKb => {
                    self.kb_open = !self.kb_open;
                    if self.kb_open {
                        self.dpi_open = false;
                    }
                }
                Action::ToggleMouse => {
                    self.mouse_open = !self.mouse_open;
                    if !self.mouse_open && self.hold_drag {
                        self.hold_drag = false;
                        self.out_events.push(Event::PointerButton {
                            pos: self.cursor_pos,
                            button: PointerButton::Primary,
                            pressed: false,
                            modifiers: Modifiers::NONE,
                        });
                    }
                    if self.mouse_open {
                        self.dpi_open = false;
                        if !self.cursor_init {
                            self.cursor_pos = self.last_screen.center();
                            self.cursor_init = true;
                        }
                        self.out_events.push(Event::PointerMoved(self.cursor_pos));
                    }
                }
                Action::ToggleDpi => {
                    self.dpi_open = !self.dpi_open;
                }
                Action::ToggleQwerty => {
                    self.qwerty = !self.qwerty;
                }
                Action::CloseKb => {
                    self.kb_open = false;
                }
                Action::CloseDpi => {
                    self.dpi_open = false;
                }
                Action::ModCtrl => self.ctrl_on = !self.ctrl_on,
                Action::ModShift => self.shift_on = !self.shift_on,
                Action::ModAlt => self.alt_on = !self.alt_on,
                Action::SendKey {
                    key,
                    text,
                    shift_text,
                    ctrl,
                    shift,
                } => {
                    let mods = self.current_mods(ctrl, shift);
                    self.out_events.push(Event::Key {
                        key,
                        physical_key: Some(key),
                        pressed: true,
                        repeat: false,
                        modifiers: mods,
                    });
                    if !mods.ctrl && !mods.alt {
                        let chosen = if mods.shift { shift_text.or(text) } else { text };
                        if let Some(t) = chosen {
                            self.out_events.push(Event::Text(t.to_owned()));
                        }
                    }
                    self.out_events.push(Event::Key {
                        key,
                        physical_key: Some(key),
                        pressed: false,
                        repeat: false,
                        modifiers: mods,
                    });
                    if !ctrl && !shift && (self.ctrl_on || self.shift_on || self.alt_on) {
                        self.ctrl_on = false;
                        self.shift_on = false;
                        self.alt_on = false;
                    }
                }
                Action::MouseLeft => self.queue_click(PointerButton::Primary),
                Action::MouseRight => self.queue_click(PointerButton::Secondary),
                Action::MouseHold => {
                    self.hold_drag = !self.hold_drag;
                    let mods = self.current_mods(false, false);
                    self.out_events.push(Event::PointerMoved(self.cursor_pos));
                    self.out_events.push(Event::PointerButton {
                        pos: self.cursor_pos,
                        button: PointerButton::Primary,
                        pressed: self.hold_drag,
                        modifiers: mods,
                    });
                }
                Action::MouseScroll(dy) => {
                    let mods = self.current_mods(false, false);
                    self.out_events.push(Event::PointerMoved(self.cursor_pos));
                    self.out_events.push(Event::MouseWheel {
                        unit: MouseWheelUnit::Point,
                        delta: vec2(0.0, dy),
                        phase: TouchPhase::Move,
                        source: MouseWheelSource::Trackpad,
                        modifiers: mods,
                    });
                }
                Action::DpiStep(d) => {
                    self.zoom = ((self.zoom + d) * 20.0).round() / 20.0;
                    self.zoom = self.zoom.clamp(0.60, 1.35);
                    ctx.set_zoom_factor(self.zoom);
                    self.zoom_applied = true;
                    self.save_config();
                }
                Action::DpiSet(v) => {
                    self.zoom = v.clamp(0.60, 1.35);
                    ctx.set_zoom_factor(self.zoom);
                    self.zoom_applied = true;
                    self.save_config();
                }
                Action::SpeedStep(d) => {
                    self.mouse_speed = ((self.mouse_speed + d) * 10.0).round() / 10.0;
                    self.mouse_speed = self.mouse_speed.clamp(0.6, 3.0);
                    self.save_config();
                }
                Action::OpacityStep(d) => {
                    self.kb_opacity = ((self.kb_opacity + d) * 20.0).round() / 20.0;
                    self.kb_opacity = self.kb_opacity.clamp(0.45, 1.0);
                    self.save_config();
                }
            }
            ctx.request_repaint();
        }
    }

    pub fn process_raw_input(ctx: &Context, raw: &mut RawInput) -> bool {
        if !is_enabled() {
            return false;
        }
        let mut st = match STATE.get_or_init(|| Mutex::new(OverlayState::new())).lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };

        if !st.zoom_applied && (st.zoom - 1.0).abs() > 0.01 {
            ctx.set_zoom_factor(st.zoom);
            st.zoom_applied = true;
        }

        if !st.next_frame_events.is_empty() {
            let pending: Vec<Event> = st.next_frame_events.drain(..).collect();
            raw.events.extend(pending);
            ctx.request_repaint();
        }

        let mut touches: Vec<(TouchId, TouchPhase, Pos2)> = Vec::new();
        for ev in &raw.events {
            if let Event::Touch { id, phase, pos, .. } = *ev {
                touches.push((id, phase, pos));
            }
        }

        let mut consume_raw = false;

        if !touches.is_empty() {
            let mut scroll_dy = 0.0f32;
            let mut scroll_count = 0usize;

            for (id, phase, pos) in touches {
                match phase {
                    TouchPhase::Start => {
                        if st.hit_overlay(pos) {
                            if !st.overlay_touches.contains(&id) {
                                st.overlay_touches.push(id);
                            }
                            if let Some(act) = st.find_button(pos) {
                                if matches!(act, Action::DragPill) {
                                    st.pill_drag_touch = Some(id);
                                    st.pill_drag_offset = pos - st.pill_pos;
                                } else {
                                    st.trigger_action(act, ctx);
                                }
                            }
                            consume_raw = true;
                        } else if st.mouse_open {
                            if !st.trackpad_touches.iter().any(|(tid, _)| *tid == id) {
                                if st.trackpad_touches.is_empty() {
                                    st.tap_start = Some(Instant::now());
                                    st.tap_dist = 0.0;
                                    st.tap_max_fingers = 1;
                                }
                                st.trackpad_touches.push((id, pos));
                                if st.trackpad_touches.len() > st.tap_max_fingers {
                                    st.tap_max_fingers = st.trackpad_touches.len();
                                }
                            }
                            consume_raw = true;
                        }
                    }
                    TouchPhase::Move => {
                        if st.overlay_touches.contains(&id) {
                            if st.pill_drag_touch == Some(id) {
                                st.pill_pos = pos - st.pill_drag_offset;
                                ctx.request_repaint();
                            }
                            consume_raw = true;
                        } else if st.mouse_open {
                            let n_fingers = st.trackpad_touches.len();
                            if let Some((_, prev)) =
                                st.trackpad_touches.iter_mut().find(|(tid, _)| *tid == id)
                            {
                                let delta = pos - *prev;
                                *prev = pos;
                                st.tap_dist += delta.length();
                                if n_fingers >= 2 {
                                    scroll_dy += delta.y;
                                    scroll_count += 1;
                                } else {
                                    let speed = st.mouse_speed;
                                    let screen = st.last_screen;
                                    let next = st.cursor_pos + delta * speed;
                                    if screen.width() > 2.0 && screen.height() > 2.0 {
                                        st.cursor_pos = pos2(
                                            next.x.clamp(screen.min.x, screen.max.x - 1.0),
                                            next.y.clamp(screen.min.y, screen.max.y - 1.0),
                                        );
                                    } else {
                                        st.cursor_pos = next;
                                    }
                                    st.cursor_init = true;
                                    let cp = st.cursor_pos;
                                    st.out_events.push(Event::PointerMoved(cp));
                                }
                                ctx.request_repaint();
                                consume_raw = true;
                            }
                        }
                    }
                    TouchPhase::End | TouchPhase::Cancel => {
                        if st.overlay_touches.contains(&id) {
                            st.overlay_touches.retain(|tid| *tid != id);
                            if st.pill_drag_touch == Some(id) {
                                st.pill_drag_touch = None;
                                st.save_config();
                            }
                            consume_raw = true;
                        } else if st.trackpad_touches.iter().any(|(tid, _)| *tid == id) {
                            st.trackpad_touches.retain(|(tid, _)| *tid != id);
                            if st.trackpad_touches.is_empty() {
                                let quick = st
                                    .tap_start
                                    .map(|t| t.elapsed().as_millis() < 280)
                                    .unwrap_or(false);
                                if phase == TouchPhase::End && quick && st.tap_dist < 14.0 {
                                    let btn = if st.tap_max_fingers >= 2 {
                                        PointerButton::Secondary
                                    } else {
                                        PointerButton::Primary
                                    };
                                    st.queue_click(btn);
                                }
                                st.tap_start = None;
                                st.tap_dist = 0.0;
                                st.tap_max_fingers = 0;
                            }
                            ctx.request_repaint();
                            consume_raw = true;
                        }
                    }
                }
            }

            if scroll_count > 0 {
                let avg = scroll_dy / (scroll_count as f32);
                if avg.abs() > 0.4 {
                    let mods = st.current_mods(false, false);
                    let cp = st.cursor_pos;
                    st.out_events.push(Event::PointerMoved(cp));
                    st.out_events.push(Event::MouseWheel {
                        unit: MouseWheelUnit::Point,
                        delta: vec2(0.0, avg * 1.5),
                        phase: TouchPhase::Move,
                        source: MouseWheelSource::Trackpad,
                        modifiers: mods,
                    });
                }
            }
        } else {
            // Physical mouse / stylus clicks directly on the overlay controls
            let mut ptr_events: Vec<(bool, Option<Pos2>, bool)> = Vec::new();
            for ev in &raw.events {
                match *ev {
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        ..
                    } => ptr_events.push((true, Some(pos), pressed)),
                    Event::PointerMoved(pos) => ptr_events.push((false, Some(pos), false)),
                    _ => {}
                }
            }
            for (is_btn, pos_opt, pressed) in ptr_events {
                let Some(pos) = pos_opt else { continue; };
                if is_btn {
                    if pressed && st.hit_overlay(pos) {
                        if let Some(act) = st.find_button(pos) {
                            if matches!(act, Action::DragPill) {
                                st.pill_drag_pointer = true;
                                st.pill_drag_offset = pos - st.pill_pos;
                            } else {
                                st.trigger_action(act, ctx);
                            }
                        }
                        consume_raw = true;
                    } else if !pressed && st.pill_drag_pointer {
                        st.pill_drag_pointer = false;
                        st.save_config();
                        consume_raw = true;
                    }
                } else if st.pill_drag_pointer {
                    st.pill_pos = pos - st.pill_drag_offset;
                    ctx.request_repaint();
                    consume_raw = true;
                }
            }
        }

        if consume_raw || !st.overlay_touches.is_empty() || !st.trackpad_touches.is_empty() {
            raw.events.retain(|ev| {
                !matches!(
                    ev,
                    Event::Touch { .. } | Event::PointerMoved(_) | Event::PointerButton { .. }
                )
            });
            consume_raw = true;
        }

        if !st.out_events.is_empty() {
            let emit: Vec<Event> = st.out_events.drain(..).collect();
            raw.events.extend(emit);
            ctx.request_repaint();
        }

        consume_raw
    }

    pub fn show(ctx: &Context) {
        if !is_enabled() {
            return;
        }
        let mut st = match STATE.get_or_init(|| Mutex::new(OverlayState::new())).lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };

        let screen = ctx.content_rect();
        if screen.width() < 40.0 || screen.height() < 40.0 {
            return;
        }
        st.last_screen = screen;
        if !st.cursor_init {
            st.cursor_pos = screen.center();
            st.cursor_init = true;
        }

        st.overlay_rects.clear();
        st.buttons.clear();

        let painter = ctx.layer_painter(LayerId::new(
            Order::Tooltip,
            Id::new("effectcraft_rebound_overlay"),
        ));

        // -------------------------------------------------------------------
        // 1. Draggable Pill: [ ⋮⋮ | KB | Mouse | DPI ]
        // -------------------------------------------------------------------
        let pill_w = 186.0f32;
        let pill_h = 28.0f32;
        if !st.pill_pos_set {
            st.pill_pos = pos2(screen.max.x - pill_w - 10.0, screen.min.y + 6.0);
            st.pill_pos_set = true;
        }
        let max_px = (screen.max.x - pill_w - 4.0).max(screen.min.x + 4.0);
        let max_py = (screen.max.y - pill_h - 4.0).max(screen.min.y + 4.0);
        st.pill_pos = pos2(
            st.pill_pos.x.clamp(screen.min.x + 4.0, max_px),
            st.pill_pos.y.clamp(screen.min.y + 4.0, max_py),
        );

        let pill_rect = Rect::from_min_size(st.pill_pos, vec2(pill_w, pill_h));
        st.overlay_rects.push(pill_rect);

        painter.rect(
            pill_rect,
            CornerRadius::same(12),
            Color32::from_rgba_unmultiplied(18, 18, 20, 232),
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 95)),
            StrokeKind::Inside,
        );

        let pill_items: [(&str, f32, bool, Action); 4] = [
            ("::", 28.0, false, Action::DragPill),
            ("KB", 44.0, st.kb_open, Action::ToggleKb),
            ("Mouse", 58.0, st.mouse_open, Action::ToggleMouse),
            ("DPI", 44.0, st.dpi_open, Action::ToggleDpi),
        ];
        let mut x = pill_rect.min.x + 3.0;
        for (lbl, w, active, act) in pill_items {
            let r = Rect::from_min_size(pos2(x, pill_rect.min.y + 3.0), vec2(w, pill_h - 6.0));
            draw_btn(&painter, r, lbl, active, 11.0, 235);
            st.buttons.push(HitBtn { rect: r, action: act });
            x += w + 2.0;
        }

        // -------------------------------------------------------------------
        // 2. Live DPI / Mouse Speed / Opacity Panel
        // -------------------------------------------------------------------
        if st.dpi_open {
            let panel_w = 276.0f32.min(screen.width() - 16.0);
            let panel_h = 132.0f32;
            let px = (pill_rect.max.x - panel_w)
                .clamp(screen.min.x + 8.0, (screen.max.x - panel_w - 8.0).max(screen.min.x + 8.0));
            let py = if pill_rect.max.y + panel_h + 10.0 <= screen.max.y {
                pill_rect.max.y + 6.0
            } else {
                (pill_rect.min.y - panel_h - 6.0).max(screen.min.y + 8.0)
            };
            let pr = Rect::from_min_size(pos2(px, py), vec2(panel_w, panel_h));
            st.overlay_rects.push(pr);

            painter.rect(
                pr,
                CornerRadius::same(10),
                Color32::from_rgba_unmultiplied(18, 18, 20, 244),
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 95)),
                StrokeKind::Inside,
            );

            painter.text(
                pos2(pr.min.x + 10.0, pr.min.y + 14.0),
                Align2::LEFT_CENTER,
                format!("DPI / Controls (Scale {:.0}%)", st.zoom * 100.0),
                FontId::proportional(11.5),
                Color32::WHITE,
            );
            let close_r = Rect::from_min_size(pos2(pr.max.x - 28.0, pr.min.y + 4.0), vec2(22.0, 20.0));
            draw_btn(&painter, close_r, "X", false, 10.5, 240);
            st.buttons.push(HitBtn {
                rect: close_r,
                action: Action::CloseDpi,
            });

            // Row 1: DPI presets & +/-
            let y1 = pr.min.y + 30.0;
            let dpi_btns: [(&str, f32, bool, Action); 6] = [
                ("-", 28.0, false, Action::DpiStep(-0.05)),
                ("70%", 44.0, (st.zoom - 0.70).abs() < 0.02, Action::DpiSet(0.70)),
                ("85%", 44.0, (st.zoom - 0.85).abs() < 0.02, Action::DpiSet(0.85)),
                ("100%", 48.0, (st.zoom - 1.00).abs() < 0.02, Action::DpiSet(1.00)),
                ("115%", 48.0, (st.zoom - 1.15).abs() < 0.02, Action::DpiSet(1.15)),
                ("+", 28.0, false, Action::DpiStep(0.05)),
            ];
            let mut bx = pr.min.x + 8.0;
            for (lbl, w, act_on, act) in dpi_btns {
                let r = Rect::from_min_size(pos2(bx, y1), vec2(w, 24.0));
                draw_btn(&painter, r, lbl, act_on, 10.5, 240);
                st.buttons.push(HitBtn { rect: r, action: act });
                bx += w + 4.0;
            }

            // Row 2: Mouse Speed
            let y2 = pr.min.y + 64.0;
            painter.text(
                pos2(pr.min.x + 10.0, y2 + 12.0),
                Align2::LEFT_CENTER,
                format!("Mouse Speed: {:.1}x", st.mouse_speed),
                FontId::proportional(11.0),
                Color32::from_rgb(215, 215, 220),
            );
            let rm1 = Rect::from_min_size(pos2(pr.max.x - 68.0, y2), vec2(28.0, 24.0));
            let rm2 = Rect::from_min_size(pos2(pr.max.x - 36.0, y2), vec2(28.0, 24.0));
            draw_btn(&painter, rm1, "-", false, 12.0, 240);
            draw_btn(&painter, rm2, "+", false, 12.0, 240);
            st.buttons.push(HitBtn { rect: rm1, action: Action::SpeedStep(-0.2) });
            st.buttons.push(HitBtn { rect: rm2, action: Action::SpeedStep(0.2) });

            // Row 3: Keyboard Opacity
            let y3 = pr.min.y + 96.0;
            painter.text(
                pos2(pr.min.x + 10.0, y3 + 12.0),
                Align2::LEFT_CENTER,
                format!("KB Opacity: {:.0}%", st.kb_opacity * 100.0),
                FontId::proportional(11.0),
                Color32::from_rgb(215, 215, 220),
            );
            let ro1 = Rect::from_min_size(pos2(pr.max.x - 68.0, y3), vec2(28.0, 24.0));
            let ro2 = Rect::from_min_size(pos2(pr.max.x - 36.0, y3), vec2(28.0, 24.0));
            draw_btn(&painter, ro1, "-", false, 12.0, 240);
            draw_btn(&painter, ro2, "+", false, 12.0, 240);
            st.buttons.push(HitBtn { rect: ro1, action: Action::OpacityStep(-0.10) });
            st.buttons.push(HitBtn { rect: ro2, action: Action::OpacityStep(0.10) });
        }

        // -------------------------------------------------------------------
        // 3. Mouse Dock (right edge) + Vector Cursor
        // -------------------------------------------------------------------
        if st.mouse_open {
            let dock_w = 42.0f32;
            let btn_h = 28.0f32;
            let gap = 3.0f32;
            let dock_h = 5.0 * btn_h + 4.0 * gap + 8.0;
            let dy = (screen.center().y - dock_h * 0.5)
                .clamp(screen.min.y + 42.0, (screen.max.y - dock_h - 8.0).max(screen.min.y + 42.0));
            let dock_rect = Rect::from_min_size(pos2(screen.max.x - dock_w - 8.0, dy), vec2(dock_w, dock_h));
            st.overlay_rects.push(dock_rect);

            painter.rect(
                dock_rect,
                CornerRadius::same(9),
                Color32::from_rgba_unmultiplied(18, 18, 20, 225),
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 85)),
                StrokeKind::Inside,
            );

            let dock_items: [(&str, bool, Action); 5] = [
                ("L", false, Action::MouseLeft),
                ("R", false, Action::MouseRight),
                ("Hold", st.hold_drag, Action::MouseHold),
                ("^", false, Action::MouseScroll(48.0)),
                ("v", false, Action::MouseScroll(-48.0)),
            ];
            let mut y = dock_rect.min.y + 4.0;
            for (lbl, active, act) in dock_items {
                let r = Rect::from_min_size(pos2(dock_rect.min.x + 4.0, y), vec2(dock_w - 8.0, btn_h));
                draw_btn(&painter, r, lbl, active, 11.0, 235);
                st.buttons.push(HitBtn { rect: r, action: act });
                y += btn_h + gap;
            }

            draw_cursor(&painter, st.cursor_pos, st.hold_drag);
        }

        // -------------------------------------------------------------------
        // 4. Virtual Keyboard Panel (bottom center: AE Shortcuts / QWERTY)
        // -------------------------------------------------------------------
        if st.kb_open {
            let alpha = (st.kb_opacity * 255.0).round().clamp(100.0, 255.0) as u8;
            let kb_w = (screen.width() - 16.0).min(760.0).max(260.0);
            let rows: Vec<Vec<(&str, f32, bool, Action)>> = if !st.qwerty {
                vec![
                    vec![
                        ("Ctrl", 1.25, st.ctrl_on, Action::ModCtrl),
                        ("Shift", 1.35, st.shift_on, Action::ModShift),
                        ("Alt", 1.1, st.alt_on, Action::ModAlt),
                        ("Esc", 1.1, false, key_act(Key::Escape, None, None, false, false)),
                        ("Tab", 1.1, false, key_act(Key::Tab, None, None, false, false)),
                        ("Undo", 1.3, false, key_act(Key::Z, None, None, true, false)),
                        ("Redo", 1.3, false, key_act(Key::Z, None, None, true, true)),
                        ("Copy", 1.25, false, key_act(Key::C, None, None, true, false)),
                        ("Paste", 1.35, false, key_act(Key::V, None, None, true, false)),
                        ("Split", 1.25, false, key_act(Key::D, None, None, true, true)),
                        ("Del", 1.1, false, key_act(Key::Delete, None, None, false, false)),
                        ("Bksp", 1.25, false, key_act(Key::Backspace, None, None, false, false)),
                        ("ABC", 1.2, false, Action::ToggleQwerty),
                        ("X", 0.9, false, Action::CloseKb),
                    ],
                    vec![
                        ("P", 1.0, false, key_act(Key::P, Some("p"), Some("P"), false, false)),
                        ("S", 1.0, false, key_act(Key::S, Some("s"), Some("S"), false, false)),
                        ("R", 1.0, false, key_act(Key::R, Some("r"), Some("R"), false, false)),
                        ("T", 1.0, false, key_act(Key::T, Some("t"), Some("T"), false, false)),
                        ("A", 1.0, false, key_act(Key::A, Some("a"), Some("A"), false, false)),
                        ("U", 1.0, false, key_act(Key::U, Some("u"), Some("U"), false, false)),
                        ("M", 1.0, false, key_act(Key::M, Some("m"), Some("M"), false, false)),
                        ("E", 1.0, false, key_act(Key::E, Some("e"), Some("E"), false, false)),
                        ("B", 1.0, false, key_act(Key::B, Some("b"), Some("B"), false, false)),
                        ("N", 1.0, false, key_act(Key::N, Some("n"), Some("N"), false, false)),
                        ("[", 1.0, false, key_act(Key::OpenBracket, Some("["), Some("{"), false, false)),
                        ("]", 1.0, false, key_act(Key::CloseBracket, Some("]"), Some("}"), false, false)),
                        ("Home", 1.35, false, key_act(Key::Home, None, None, false, false)),
                        ("End", 1.25, false, key_act(Key::End, None, None, false, false)),
                    ],
                    vec![
                        ("Space (Play)", 4.6, false, key_act(Key::Space, Some(" "), Some(" "), false, false)),
                        ("<", 1.15, false, key_act(Key::ArrowLeft, None, None, false, false)),
                        ("^", 1.15, false, key_act(Key::ArrowUp, None, None, false, false)),
                        ("v", 1.15, false, key_act(Key::ArrowDown, None, None, false, false)),
                        (">", 1.15, false, key_act(Key::ArrowRight, None, None, false, false)),
                        ("Enter", 1.9, false, key_act(Key::Enter, None, None, false, false)),
                    ],
                ]
            } else {
                vec![
                    vec![
                        ("1", 1.0, false, key_act(Key::Num1, Some("1"), Some("!"), false, false)),
                        ("2", 1.0, false, key_act(Key::Num2, Some("2"), Some("@"), false, false)),
                        ("3", 1.0, false, key_act(Key::Num3, Some("3"), Some("#"), false, false)),
                        ("4", 1.0, false, key_act(Key::Num4, Some("4"), Some("$"), false, false)),
                        ("5", 1.0, false, key_act(Key::Num5, Some("5"), Some("%"), false, false)),
                        ("6", 1.0, false, key_act(Key::Num6, Some("6"), Some("^"), false, false)),
                        ("7", 1.0, false, key_act(Key::Num7, Some("7"), Some("&"), false, false)),
                        ("8", 1.0, false, key_act(Key::Num8, Some("8"), Some("*"), false, false)),
                        ("9", 1.0, false, key_act(Key::Num9, Some("9"), Some("("), false, false)),
                        ("0", 1.0, false, key_act(Key::Num0, Some("0"), Some(")"), false, false)),
                        ("-", 1.0, false, key_act(Key::Minus, Some("-"), Some("_"), false, false)),
                        ("Bksp", 1.6, false, key_act(Key::Backspace, None, None, false, false)),
                    ],
                    vec![
                        ("Q", 1.0, false, key_act(Key::Q, Some("q"), Some("Q"), false, false)),
                        ("W", 1.0, false, key_act(Key::W, Some("w"), Some("W"), false, false)),
                        ("E", 1.0, false, key_act(Key::E, Some("e"), Some("E"), false, false)),
                        ("R", 1.0, false, key_act(Key::R, Some("r"), Some("R"), false, false)),
                        ("T", 1.0, false, key_act(Key::T, Some("t"), Some("T"), false, false)),
                        ("Y", 1.0, false, key_act(Key::Y, Some("y"), Some("Y"), false, false)),
                        ("U", 1.0, false, key_act(Key::U, Some("u"), Some("U"), false, false)),
                        ("I", 1.0, false, key_act(Key::I, Some("i"), Some("I"), false, false)),
                        ("O", 1.0, false, key_act(Key::O, Some("o"), Some("O"), false, false)),
                        ("P", 1.0, false, key_act(Key::P, Some("p"), Some("P"), false, false)),
                        ("[", 0.9, false, key_act(Key::OpenBracket, Some("["), Some("{"), false, false)),
                        ("]", 0.9, false, key_act(Key::CloseBracket, Some("]"), Some("}"), false, false)),
                    ],
                    vec![
                        ("Shift", 1.4, st.shift_on, Action::ModShift),
                        ("A", 1.0, false, key_act(Key::A, Some("a"), Some("A"), false, false)),
                        ("S", 1.0, false, key_act(Key::S, Some("s"), Some("S"), false, false)),
                        ("D", 1.0, false, key_act(Key::D, Some("d"), Some("D"), false, false)),
                        ("F", 1.0, false, key_act(Key::F, Some("f"), Some("F"), false, false)),
                        ("G", 1.0, false, key_act(Key::G, Some("g"), Some("G"), false, false)),
                        ("H", 1.0, false, key_act(Key::H, Some("h"), Some("H"), false, false)),
                        ("J", 1.0, false, key_act(Key::J, Some("j"), Some("J"), false, false)),
                        ("K", 1.0, false, key_act(Key::K, Some("k"), Some("K"), false, false)),
                        ("L", 1.0, false, key_act(Key::L, Some("l"), Some("L"), false, false)),
                        ("Enter", 1.6, false, key_act(Key::Enter, None, None, false, false)),
                    ],
                    vec![
                        ("Ctrl", 1.2, st.ctrl_on, Action::ModCtrl),
                        ("Alt", 1.0, st.alt_on, Action::ModAlt),
                        ("Z", 1.0, false, key_act(Key::Z, Some("z"), Some("Z"), false, false)),
                        ("X", 1.0, false, key_act(Key::X, Some("x"), Some("X"), false, false)),
                        ("C", 1.0, false, key_act(Key::C, Some("c"), Some("C"), false, false)),
                        ("V", 1.0, false, key_act(Key::V, Some("v"), Some("V"), false, false)),
                        ("B", 1.0, false, key_act(Key::B, Some("b"), Some("B"), false, false)),
                        ("N", 1.0, false, key_act(Key::N, Some("n"), Some("N"), false, false)),
                        ("M", 1.0, false, key_act(Key::M, Some("m"), Some("M"), false, false)),
                        (".", 0.9, false, key_act(Key::Period, Some("."), Some(">"), false, false)),
                        ("Space", 2.0, false, key_act(Key::Space, Some(" "), Some(" "), false, false)),
                        ("AE", 1.1, false, Action::ToggleQwerty),
                        ("X", 0.9, false, Action::CloseKb),
                    ],
                ]
            };

            let row_h = 28.0f32;
            let row_gap = 3.0f32;
            let pad = 5.0f32;
            let kb_h = (rows.len() as f32) * row_h + ((rows.len() - 1) as f32) * row_gap + pad * 2.0;
            let kb_rect = Rect::from_min_size(
                pos2(screen.center().x - kb_w * 0.5, (screen.max.y - kb_h - 6.0).max(screen.min.y + 40.0)),
                vec2(kb_w, kb_h),
            );
            st.overlay_rects.push(kb_rect);

            painter.rect(
                kb_rect,
                CornerRadius::same(10),
                Color32::from_rgba_unmultiplied(14, 14, 16, alpha),
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 80)),
                StrokeKind::Inside,
            );

            let inner_w = kb_w - pad * 2.0;
            let mut ry = kb_rect.min.y + pad;
            for row in rows {
                let total_w: f32 = row.iter().map(|(_, w, _, _)| *w).sum();
                let gaps = ((row.len().saturating_sub(1)) as f32) * 3.0;
                let unit = (inner_w - gaps) / total_w.max(1.0);
                let mut rx = kb_rect.min.x + pad;
                for (lbl, weight, active, act) in row {
                    let bw = unit * weight;
                    let r = Rect::from_min_size(pos2(rx, ry), vec2(bw, row_h));
                    draw_btn(&painter, r, lbl, active, 10.5, alpha);
                    st.buttons.push(HitBtn { rect: r, action: act });
                    rx += bw + 3.0;
                }
                ry += row_h + row_gap;
            }
        }
    }

    fn key_act(
        key: Key,
        text: Option<&'static str>,
        shift_text: Option<&'static str>,
        ctrl: bool,
        shift: bool,
    ) -> Action {
        Action::SendKey {
            key,
            text,
            shift_text,
            ctrl,
            shift,
        }
    }

    fn draw_btn(painter: &egui::Painter, rect: Rect, label: &str, active: bool, font_sz: f32, alpha: u8) {
        let (fill, fg, border) = if active {
            (
                Color32::from_rgba_unmultiplied(245, 245, 248, alpha),
                Color32::from_rgb(16, 16, 18),
                Color32::from_rgba_unmultiplied(255, 255, 255, alpha),
            )
        } else {
            (
                Color32::from_rgba_unmultiplied(38, 38, 42, alpha),
                Color32::from_rgb(238, 238, 242),
                Color32::from_rgba_unmultiplied(255, 255, 255, 55),
            )
        };
        painter.rect(
            rect,
            CornerRadius::same(6),
            fill,
            Stroke::new(1.0, border),
            StrokeKind::Inside,
        );
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(font_sz),
            fg,
        );
    }

    fn draw_cursor(painter: &egui::Painter, p: Pos2, dragging: bool) {
        let fill = if dragging {
            Color32::from_rgb(120, 215, 255)
        } else {
            Color32::WHITE
        };
        let tip = p;
        let left_bot = p + vec2(0.0, 17.0);
        let right_mid = p + vec2(12.5, 11.5);
        painter.add(Shape::convex_polygon(
            vec![tip, left_bot, right_mid],
            fill,
            Stroke::new(1.4, Color32::BLACK),
        ));
        painter.line_segment(
            [p + vec2(5.0, 12.5), p + vec2(9.0, 20.5)],
            Stroke::new(3.2, Color32::BLACK),
        );
        painter.line_segment(
            [p + vec2(5.0, 12.5), p + vec2(9.0, 20.5)],
            Stroke::new(1.6, fill),
        );
    }
}
// === REBOUND_OVERLAY_END ===
