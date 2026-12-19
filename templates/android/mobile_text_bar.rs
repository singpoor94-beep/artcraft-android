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
    use std::time::{Duration, Instant};

    static ENABLED: OnceLock<bool> = OnceLock::new();
    static STATE: OnceLock<Mutex<OverlayState>> = OnceLock::new();

    fn is_enabled() -> bool {
        *ENABLED.get_or_init(|| std::env::var_os("EFFECTCRAFT_REBOUND").is_some())
    }

    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    enum ModMode {
        Off,
        Sticky,
        Locked,
    }

    impl ModMode {
        fn cycle(self) -> Self {
            match self {
                Self::Off => Self::Sticky,
                Self::Sticky => Self::Locked,
                Self::Locked => Self::Off,
            }
        }
        fn is_on(self) -> bool {
            self != Self::Off
        }
        fn clear_sticky(&mut self) {
            if *self == Self::Sticky {
                *self = Self::Off;
            }
        }
    }

    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    enum DragKind {
        Pill,
        KbMove,
        KbResize,
        MouseMove,
        MouseResize,
    }

    #[derive(Clone, Debug)]
    enum Action {
        Drag(DragKind),
        ToggleKb,
        ToggleMouse,
        ToggleDpi,
        ToggleKbCompact,
        ToggleFullPad,
        CloseKb,
        CloseMouse,
        CloseDpi,
        ModCtrl,
        ModShift,
        ModAlt,
        ModWin,
        ToggleCaps,
        SendKey {
            key: Key,
            text: Option<&'static str>,
            shift_text: Option<&'static str>,
            ctrl: bool,
            shift: bool,
            repeatable: bool,
        },
        MouseLeft,
        MouseRight,
        MouseMiddle,
        MouseGrab,
        MouseScroll(f32),
        DpiStep(f32),
        DpiSet(f32),
        SpeedStep(f32),
        CursorStep(f32),
        OpacityStep(f32),
        ResetLayout,
    }

    struct HitBtn {
        rect: Rect,
        action: Action,
    }

    struct OverlayState {
        kb_open: bool,
        kb_compact: bool,
        mouse_open: bool,
        full_pad: bool,
        dpi_open: bool,

        hold_drag: bool,
        dbl_tap_drag: bool,

        ctrl: ModMode,
        shift: ModMode,
        alt: ModMode,
        win: ModMode,
        caps: bool,

        zoom: f32,
        zoom_applied: bool,
        mouse_speed: f32,
        cursor_scale: f32,
        kb_opacity: f32,

        pill_pos: Pos2,
        pill_pos_set: bool,
        kb_pos: Pos2,
        kb_size: Vec2,
        kb_layout_set: bool,
        mouse_pos: Pos2,
        mouse_size: Vec2,
        mouse_layout_set: bool,

        cursor_pos: Pos2,
        cursor_init: bool,
        cursor_tint_until: Option<(Instant, Color32)>,
        last_screen: Rect,

        overlay_rects: Vec<Rect>,
        pad_rect: Option<Rect>,
        buttons: Vec<HitBtn>,

        overlay_touches: Vec<TouchId>,
        drag_touch: Option<(TouchId, DragKind)>,
        drag_pointer: Option<DragKind>,
        drag_start_pos: Pos2,
        drag_orig_pos: Pos2,
        drag_orig_size: Vec2,

        held_key: Option<(TouchId, Action, Instant, Instant)>,

        pad_touches: Vec<(TouchId, Pos2)>,
        tap_start: Option<Instant>,
        tap_dist: f32,
        tap_max_fingers: usize,
        last_tap_time: Option<Instant>,

        out_events: Vec<Event>,
        next_frame_events: Vec<Event>,
    }

    impl OverlayState {
        fn new() -> Self {
            let mut s = Self {
                kb_open: false,
                kb_compact: false,
                mouse_open: false,
                full_pad: false,
                dpi_open: false,
                hold_drag: false,
                dbl_tap_drag: false,
                ctrl: ModMode::Off,
                shift: ModMode::Off,
                alt: ModMode::Off,
                win: ModMode::Off,
                caps: false,
                zoom: 1.0,
                zoom_applied: false,
                mouse_speed: 1.4,
                cursor_scale: 1.0,
                kb_opacity: 0.90,
                pill_pos: pos2(20.0, 6.0),
                pill_pos_set: false,
                kb_pos: pos2(40.0, 260.0),
                kb_size: vec2(660.0, 224.0),
                kb_layout_set: false,
                mouse_pos: pos2(660.0, 180.0),
                mouse_size: vec2(236.0, 174.0),
                mouse_layout_set: false,
                cursor_pos: pos2(320.0, 200.0),
                cursor_init: false,
                cursor_tint_until: None,
                last_screen: Rect::from_min_size(Pos2::ZERO, vec2(960.0, 540.0)),
                overlay_rects: Vec::new(),
                pad_rect: None,
                buttons: Vec::new(),
                overlay_touches: Vec::new(),
                drag_touch: None,
                drag_pointer: None,
                drag_start_pos: Pos2::ZERO,
                drag_orig_pos: Pos2::ZERO,
                drag_orig_size: Vec2::ZERO,
                held_key: None,
                pad_touches: Vec::new(),
                tap_start: None,
                tap_dist: 0.0,
                tap_max_fingers: 0,
                last_tap_time: None,
                out_events: Vec::new(),
                next_frame_events: Vec::new(),
            };
            s.load_config();
            s
        }

        fn cfg_path() -> Option<PathBuf> {
            std::env::var_os("EFFECTCRAFT_REBOUND_DIR")
                .map(|d| PathBuf::from(d).join("rebound_overlay_v2.cfg"))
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
                    "cursor" => self.cursor_scale = val.clamp(0.7, 2.0),
                    "opacity" => self.kb_opacity = val.clamp(0.40, 1.0),
                    "pill_x" => { self.pill_pos.x = val; self.pill_pos_set = true; }
                    "pill_y" => { self.pill_pos.y = val; self.pill_pos_set = true; }
                    "kb_x" => { self.kb_pos.x = val; self.kb_layout_set = true; }
                    "kb_y" => { self.kb_pos.y = val; self.kb_layout_set = true; }
                    "kb_w" => { self.kb_size.x = val.clamp(320.0, 1200.0); self.kb_layout_set = true; }
                    "kb_h" => { self.kb_size.y = val.clamp(108.0, 420.0); self.kb_layout_set = true; }
                    "mouse_x" => { self.mouse_pos.x = val; self.mouse_layout_set = true; }
                    "mouse_y" => { self.mouse_pos.y = val; self.mouse_layout_set = true; }
                    "mouse_w" => { self.mouse_size.x = val.clamp(185.0, 800.0); self.mouse_layout_set = true; }
                    "mouse_h" => { self.mouse_size.y = val.clamp(124.0, 600.0); self.mouse_layout_set = true; }
                    "kb_compact" => self.kb_compact = val > 0.5,
                    "full_pad" => self.full_pad = val > 0.5,
                    _ => {}
                }
            }
        }

        fn save_config(&self) {
            let Some(path) = Self::cfg_path() else { return; };
            let body = format!(
                "zoom={:.2}\nspeed={:.2}\ncursor={:.2}\nopacity={:.2}\n\
                 pill_x={:.1}\npill_y={:.1}\n\
                 kb_x={:.1}\nkb_y={:.1}\nkb_w={:.1}\nkb_h={:.1}\n\
                 mouse_x={:.1}\nmouse_y={:.1}\nmouse_w={:.1}\nmouse_h={:.1}\n\
                 kb_compact={}\nfull_pad={}\n",
                self.zoom,
                self.mouse_speed,
                self.cursor_scale,
                self.kb_opacity,
                self.pill_pos.x,
                self.pill_pos.y,
                self.kb_pos.x,
                self.kb_pos.y,
                self.kb_size.x,
                self.kb_size.y,
                self.mouse_pos.x,
                self.mouse_pos.y,
                self.mouse_size.x,
                self.mouse_size.y,
                if self.kb_compact { 1 } else { 0 },
                if self.full_pad { 1 } else { 0 },
            );
            let _ = std::fs::write(path, body);
        }

        fn reset_layout(&mut self, ctx: &Context) {
            self.pill_pos_set = false;
            self.kb_layout_set = false;
            self.mouse_layout_set = false;
            self.kb_compact = false;
            self.full_pad = false;
            self.zoom = 1.0;
            self.mouse_speed = 1.4;
            self.cursor_scale = 1.0;
            self.kb_opacity = 0.90;
            ctx.set_zoom_factor(1.0);
            self.zoom_applied = true;
            self.save_config();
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
            let ctrl = self.ctrl.is_on() || force_ctrl;
            let shift = self.shift.is_on() || force_shift;
            let win = self.win.is_on();
            Modifiers {
                alt: self.alt.is_on(),
                ctrl,
                shift,
                mac_cmd: win,
                command: ctrl || win,
            }
        }

        fn flash_cursor(&mut self, color: Color32) {
            self.cursor_tint_until = Some((Instant::now() + Duration::from_millis(180), color));
        }

        fn release_grab_if_active(&mut self) {
            if self.hold_drag || self.dbl_tap_drag {
                self.hold_drag = false;
                self.dbl_tap_drag = false;
                self.out_events.push(Event::PointerMoved(self.cursor_pos));
                self.out_events.push(Event::PointerButton {
                    pos: self.cursor_pos,
                    button: PointerButton::Primary,
                    pressed: false,
                    modifiers: Modifiers::NONE,
                });
            }
        }

        fn queue_click(&mut self, button: PointerButton) {
            self.release_grab_if_active();
            let tint = match button {
                PointerButton::Primary => Color32::from_rgb(75, 190, 255),
                PointerButton::Secondary => Color32::from_rgb(255, 165, 60),
                PointerButton::Middle => Color32::from_rgb(90, 230, 150),
                _ => Color32::from_rgb(180, 180, 255),
            };
            self.flash_cursor(tint);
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

        fn begin_drag(&mut self, kind: DragKind, pos: Pos2) {
            self.drag_start_pos = pos;
            match kind {
                DragKind::Pill => {
                    self.drag_orig_pos = self.pill_pos;
                }
                DragKind::KbMove | DragKind::KbResize => {
                    self.drag_orig_pos = self.kb_pos;
                    self.drag_orig_size = self.kb_size;
                }
                DragKind::MouseMove | DragKind::MouseResize => {
                    self.drag_orig_pos = self.mouse_pos;
                    self.drag_orig_size = self.mouse_size;
                }
            }
        }

        fn update_drag(&mut self, kind: DragKind, pos: Pos2) {
            let delta = pos - self.drag_start_pos;
            let sw = self.last_screen.width().max(360.0);
            let sh = self.last_screen.height().max(240.0);
            match kind {
                DragKind::Pill => {
                    self.pill_pos = self.drag_orig_pos + delta;
                    self.pill_pos_set = true;
                }
                DragKind::KbMove => {
                    self.kb_pos = self.drag_orig_pos + delta;
                    self.kb_layout_set = true;
                }
                DragKind::KbResize => {
                    self.kb_size = vec2(
                        (self.drag_orig_size.x + delta.x).clamp(320.0, (sw - 12.0).max(340.0)),
                        (self.drag_orig_size.y + delta.y).clamp(112.0, (sh * 0.78).max(150.0)),
                    );
                    self.kb_layout_set = true;
                }
                DragKind::MouseMove => {
                    self.mouse_pos = self.drag_orig_pos + delta;
                    self.mouse_layout_set = true;
                }
                DragKind::MouseResize => {
                    self.mouse_size = vec2(
                        (self.drag_orig_size.x + delta.x).clamp(190.0, (sw * 0.78).max(220.0)),
                        (self.drag_orig_size.y + delta.y).clamp(124.0, (sh * 0.78).max(160.0)),
                    );
                    self.mouse_layout_set = true;
                }
            }
        }

        fn trigger_action(&mut self, action: Action, ctx: &Context) {
            match action {
                Action::Drag(_) => {}
                Action::ToggleKb => {
                    self.kb_open = !self.kb_open;
                    if self.kb_open {
                        self.dpi_open = false;
                    }
                }
                Action::ToggleMouse => {
                    self.mouse_open = !self.mouse_open;
                    if !self.mouse_open {
                        self.release_grab_if_active();
                    } else {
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
                Action::ToggleKbCompact => {
                    self.kb_compact = !self.kb_compact;
                    self.save_config();
                }
                Action::ToggleFullPad => {
                    self.full_pad = !self.full_pad;
                    self.save_config();
                }
                Action::CloseKb => {
                    self.kb_open = false;
                }
                Action::CloseMouse => {
                    self.mouse_open = false;
                    self.release_grab_if_active();
                }
                Action::CloseDpi => {
                    self.dpi_open = false;
                }
                Action::ModCtrl => self.ctrl = self.ctrl.cycle(),
                Action::ModShift => self.shift = self.shift.cycle(),
                Action::ModAlt => self.alt = self.alt.cycle(),
                Action::ModWin => self.win = self.win.cycle(),
                Action::ToggleCaps => self.caps = !self.caps,
                Action::SendKey {
                    key,
                    text,
                    shift_text,
                    ctrl,
                    shift,
                    ..
                } => {
                    let mods = self.current_mods(ctrl, shift);
                    self.out_events.push(Event::Key {
                        key,
                        physical_key: Some(key),
                        pressed: true,
                        repeat: false,
                        modifiers: mods,
                    });
                    if !mods.ctrl && !mods.alt && !mods.mac_cmd {
                        let is_letter = text
                            .map(|t| t.len() == 1 && t.as_bytes()[0].is_ascii_lowercase())
                            .unwrap_or(false);
                        let use_upper = if is_letter {
                            mods.shift ^ self.caps
                        } else {
                            mods.shift
                        };
                        let chosen = if use_upper { shift_text.or(text) } else { text };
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
                    if !ctrl && !shift {
                        self.ctrl.clear_sticky();
                        self.shift.clear_sticky();
                        self.alt.clear_sticky();
                        self.win.clear_sticky();
                    }
                }
                Action::MouseLeft => self.queue_click(PointerButton::Primary),
                Action::MouseRight => self.queue_click(PointerButton::Secondary),
                Action::MouseMiddle => self.queue_click(PointerButton::Middle),
                Action::MouseGrab => {
                    self.dbl_tap_drag = false;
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
                    self.zoom = (((self.zoom + d) * 20.0).round() / 20.0).clamp(0.60, 1.35);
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
                    self.mouse_speed = (((self.mouse_speed + d) * 10.0).round() / 10.0).clamp(0.6, 3.0);
                    self.save_config();
                }
                Action::CursorStep(d) => {
                    self.cursor_scale = (((self.cursor_scale + d) * 10.0).round() / 10.0).clamp(0.7, 2.0);
                    self.save_config();
                }
                Action::OpacityStep(d) => {
                    self.kb_opacity = (((self.kb_opacity + d) * 20.0).round() / 20.0).clamp(0.45, 1.0);
                    self.save_config();
                }
                Action::ResetLayout => self.reset_layout(ctx),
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

        // Capture prior frame's scheduled release events BEFORE touching raw.events,
        // and emit them AFTER raw.events.retain() so releases are never swallowed.
        let prev_next: Vec<Event> = std::mem::take(&mut st.next_frame_events);

        // Hold-to-repeat for held Backspace/Delete/Space/Arrow/Scroll buttons
        let mut repeat_act: Option<Action> = None;
        if let Some((_, ref act, pressed_at, ref mut last_rep)) = st.held_key {
            if pressed_at.elapsed().as_millis() >= 380 && last_rep.elapsed().as_millis() >= 65 {
                *last_rep = Instant::now();
                repeat_act = Some(act.clone());
            }
            ctx.request_repaint();
        }
        if let Some(act) = repeat_act {
            st.trigger_action(act, ctx);
        }

        let mut touches: Vec<(TouchId, TouchPhase, Pos2)> = Vec::new();
        for ev in &raw.events {
            if let Event::Touch { id, phase, pos, .. } = *ev {
                touches.push((id, phase, pos));
            }
        }

        let mut consume_raw = false;

        if !touches.is_empty() {
            let mut scroll_dx = 0.0f32;
            let mut scroll_dy = 0.0f32;
            let mut scroll_count = 0usize;

            for (id, phase, pos) in touches {
                match phase {
                    TouchPhase::Start => {
                        if let Some(act) = st.find_button(pos) {
                            if !st.overlay_touches.contains(&id) {
                                st.overlay_touches.push(id);
                            }
                            if let Action::Drag(kind) = act {
                                st.drag_touch = Some((id, kind));
                                st.begin_drag(kind, pos);
                            } else {
                                let is_rep = matches!(
                                    act,
                                    Action::SendKey { repeatable: true, .. } | Action::MouseScroll(_)
                                );
                                if is_rep {
                                    let now = Instant::now();
                                    st.held_key = Some((id, act.clone(), now, now));
                                }
                                st.trigger_action(act, ctx);
                            }
                            consume_raw = true;
                        } else if st.mouse_open
                            && (st.full_pad
                                || st.pad_rect.map(|r| r.contains(pos)).unwrap_or(false))
                        {
                            if !st.pad_touches.iter().any(|(tid, _)| *tid == id) {
                                if st.pad_touches.is_empty() {
                                    // Double-Tap & Drag (Grab) detection
                                    let is_dbl = st
                                        .last_tap_time
                                        .map(|t| t.elapsed().as_millis() <= 320)
                                        .unwrap_or(false);
                                    if is_dbl && !st.hold_drag {
                                        st.dbl_tap_drag = true;
                                        st.last_tap_time = None;
                                        let mods = st.current_mods(false, false);
                                        let cp = st.cursor_pos;
                                        st.out_events.push(Event::PointerMoved(cp));
                                        st.out_events.push(Event::PointerButton {
                                            pos: cp,
                                            button: PointerButton::Primary,
                                            pressed: true,
                                            modifiers: mods,
                                        });
                                    }
                                    st.tap_start = Some(Instant::now());
                                    st.tap_dist = 0.0;
                                    st.tap_max_fingers = 1;
                                }
                                st.pad_touches.push((id, pos));
                                if st.pad_touches.len() > st.tap_max_fingers {
                                    st.tap_max_fingers = st.pad_touches.len();
                                }
                            }
                            consume_raw = true;
                        } else if st.hit_overlay(pos) {
                            if !st.overlay_touches.contains(&id) {
                                st.overlay_touches.push(id);
                            }
                            consume_raw = true;
                        }
                    }
                    TouchPhase::Move => {
                        if st.overlay_touches.contains(&id) {
                            if let Some((tid, kind)) = st.drag_touch {
                                if tid == id {
                                    st.update_drag(kind, pos);
                                    ctx.request_repaint();
                                }
                            }
                            consume_raw = true;
                        } else if st.pad_touches.iter().any(|(tid, _)| *tid == id) {
                            let n_fingers = st.pad_touches.len();
                            if let Some((_, prev)) =
                                st.pad_touches.iter_mut().find(|(tid, _)| *tid == id)
                            {
                                let delta = pos - *prev;
                                *prev = pos;
                                st.tap_dist += delta.length();
                                if n_fingers >= 2 {
                                    scroll_dx += delta.x;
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
                            if let Some((tid, _)) = st.drag_touch {
                                if tid == id {
                                    st.drag_touch = None;
                                    st.save_config();
                                }
                            }
                            if let Some((tid, _, _, _)) = st.held_key {
                                if tid == id {
                                    st.held_key = None;
                                }
                            }
                            consume_raw = true;
                        } else if st.pad_touches.iter().any(|(tid, _)| *tid == id) {
                            st.pad_touches.retain(|(tid, _)| *tid != id);
                            if st.pad_touches.is_empty() {
                                if st.dbl_tap_drag {
                                    st.dbl_tap_drag = false;
                                    let mods = st.current_mods(false, false);
                                    let cp = st.cursor_pos;
                                    st.out_events.push(Event::PointerMoved(cp));
                                    st.out_events.push(Event::PointerButton {
                                        pos: cp,
                                        button: PointerButton::Primary,
                                        pressed: false,
                                        modifiers: mods,
                                    });
                                } else {
                                    let quick = st
                                        .tap_start
                                        .map(|t| t.elapsed().as_millis() < 260)
                                        .unwrap_or(false);
                                    if phase == TouchPhase::End && quick && st.tap_dist < 14.0 {
                                        if st.tap_max_fingers >= 2 {
                                            st.last_tap_time = None;
                                            st.queue_click(PointerButton::Secondary);
                                        } else {
                                            st.last_tap_time = Some(Instant::now());
                                            st.queue_click(PointerButton::Primary);
                                        }
                                    }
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
                let avg_x = scroll_dx / (scroll_count as f32);
                let avg_y = scroll_dy / (scroll_count as f32);
                if avg_x.abs() > 0.35 || avg_y.abs() > 0.35 {
                    let mods = st.current_mods(false, false);
                    let cp = st.cursor_pos;
                    st.out_events.push(Event::PointerMoved(cp));
                    st.out_events.push(Event::MouseWheel {
                        unit: MouseWheelUnit::Point,
                        delta: vec2(avg_x * 1.4, avg_y * 1.5),
                        phase: TouchPhase::Move,
                        source: MouseWheelSource::Trackpad,
                        modifiers: mods,
                    });
                }
            }
        } else {
            // Physical mouse / stylus support on the overlay panels
            let mut ptr_events: Vec<(bool, Pos2, bool)> = Vec::new();
            for ev in &raw.events {
                match *ev {
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        ..
                    } => ptr_events.push((true, pos, pressed)),
                    Event::PointerMoved(pos) => ptr_events.push((false, pos, false)),
                    _ => {}
                }
            }
            for (is_btn, pos, pressed) in ptr_events {
                if is_btn {
                    if pressed {
                        if let Some(act) = st.find_button(pos) {
                            if let Action::Drag(kind) = act {
                                st.drag_pointer = Some(kind);
                                st.begin_drag(kind, pos);
                            } else {
                                st.trigger_action(act, ctx);
                            }
                            consume_raw = true;
                        } else if st.hit_overlay(pos) {
                            consume_raw = true;
                        }
                    } else if st.drag_pointer.is_some() {
                        st.drag_pointer = None;
                        st.save_config();
                        consume_raw = true;
                    }
                } else if let Some(kind) = st.drag_pointer {
                    st.update_drag(kind, pos);
                    ctx.request_repaint();
                    consume_raw = true;
                }
            }
        }

        // 1. Strip raw Android touch/pointer events ONLY when handled by our overlay
        if consume_raw || !st.overlay_touches.is_empty() || !st.pad_touches.is_empty() {
            raw.events.retain(|ev| {
                !matches!(
                    ev,
                    Event::Touch { .. } | Event::PointerMoved(_) | Event::PointerButton { .. }
                )
            });
            consume_raw = true;
        }

        // 2. Inject scheduled release events from previous frame AFTER retain()
        if !prev_next.is_empty() {
            raw.events.extend(prev_next);
            ctx.request_repaint();
        }

        // 3. Inject current frame's synthetic pointer, scroll & keyboard events
        if !st.out_events.is_empty() {
            let emit: Vec<Event> = st.out_events.drain(..).collect();
            raw.events.extend(emit);
            ctx.request_repaint();
        }

        if !st.next_frame_events.is_empty() {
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
        st.pad_rect = None;

        let painter = ctx.layer_painter(LayerId::new(
            Order::Tooltip,
            Id::new("effectcraft_rebound_overlay"),
        ));

        // -------------------------------------------------------------------
        // 1. Draggable Pill: [ :: | KB | Mouse | DPI ]
        // -------------------------------------------------------------------
        let pill_w = 188.0f32;
        let pill_h = 28.0f32;
        if !st.pill_pos_set {
            st.pill_pos = pos2(screen.max.x - pill_w - 10.0, screen.min.y + 6.0);
            st.pill_pos_set = true;
        }
        st.pill_pos = pos2(
            st.pill_pos.x.clamp(screen.min.x + 4.0, (screen.max.x - pill_w - 4.0).max(screen.min.x + 4.0)),
            st.pill_pos.y.clamp(screen.min.y + 4.0, (screen.max.y - pill_h - 4.0).max(screen.min.y + 4.0)),
        );

        let pill_rect = Rect::from_min_size(st.pill_pos, vec2(pill_w, pill_h));
        st.overlay_rects.push(pill_rect);

        painter.rect(
            pill_rect,
            CornerRadius::same(12),
            Color32::from_rgba_unmultiplied(16, 16, 19, 236),
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 95)),
            StrokeKind::Inside,
        );

        let pill_items: [(&str, f32, bool, Action); 4] = [
            ("::", 28.0, false, Action::Drag(DragKind::Pill)),
            ("KB", 44.0, st.kb_open, Action::ToggleKb),
            ("Mouse", 60.0, st.mouse_open, Action::ToggleMouse),
            ("DPI", 44.0, st.dpi_open, Action::ToggleDpi),
        ];
        let mut px_btn = pill_rect.min.x + 3.0;
        for (lbl, w, active, act) in pill_items {
            let r = Rect::from_min_size(pos2(px_btn, pill_rect.min.y + 3.0), vec2(w, pill_h - 6.0));
            draw_btn(&painter, r, lbl, active, false, 11.0, 240);
            st.buttons.push(HitBtn { rect: r, action: act });
            px_btn += w + 2.0;
        }

        // -------------------------------------------------------------------
        // 2. Live DPI / Mouse / Cursor / Opacity / Reset Panel
        // -------------------------------------------------------------------
        if st.dpi_open {
            let panel_w = 286.0f32.min(screen.width() - 16.0);
            let panel_h = 194.0f32;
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
                Color32::from_rgba_unmultiplied(16, 16, 19, 246),
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 95)),
                StrokeKind::Inside,
            );

            painter.text(
                pos2(pr.min.x + 10.0, pr.min.y + 14.0),
                Align2::LEFT_CENTER,
                format!("Rebound Settings (DPI {:.0}%)", st.zoom * 100.0),
                FontId::proportional(11.5),
                Color32::WHITE,
            );
            let close_r = Rect::from_min_size(pos2(pr.max.x - 28.0, pr.min.y + 4.0), vec2(22.0, 20.0));
            draw_btn(&painter, close_r, "X", false, false, 10.5, 240);
            st.buttons.push(HitBtn { rect: close_r, action: Action::CloseDpi });

            // Row 1: DPI presets
            let y1 = pr.min.y + 30.0;
            let dpi_btns: [(&str, f32, bool, Action); 6] = [
                ("-", 28.0, false, Action::DpiStep(-0.05)),
                ("70%", 46.0, (st.zoom - 0.70).abs() < 0.02, Action::DpiSet(0.70)),
                ("85%", 46.0, (st.zoom - 0.85).abs() < 0.02, Action::DpiSet(0.85)),
                ("100%", 50.0, (st.zoom - 1.00).abs() < 0.02, Action::DpiSet(1.00)),
                ("115%", 50.0, (st.zoom - 1.15).abs() < 0.02, Action::DpiSet(1.15)),
                ("+", 28.0, false, Action::DpiStep(0.05)),
            ];
            let mut bx = pr.min.x + 8.0;
            for (lbl, w, act_on, act) in dpi_btns {
                let r = Rect::from_min_size(pos2(bx, y1), vec2(w, 24.0));
                draw_btn(&painter, r, lbl, act_on, false, 10.5, 242);
                st.buttons.push(HitBtn { rect: r, action: act });
                bx += w + 4.0;
            }

            // Row 2: Mouse Speed
            let y2 = pr.min.y + 62.0;
            painter.text(
                pos2(pr.min.x + 10.0, y2 + 12.0),
                Align2::LEFT_CENTER,
                format!("Pointer Speed: {:.1}x", st.mouse_speed),
                FontId::proportional(11.0),
                Color32::from_rgb(215, 215, 222),
            );
            let rm1 = Rect::from_min_size(pos2(pr.max.x - 68.0, y2), vec2(28.0, 24.0));
            let rm2 = Rect::from_min_size(pos2(pr.max.x - 36.0, y2), vec2(28.0, 24.0));
            draw_btn(&painter, rm1, "-", false, false, 12.0, 242);
            draw_btn(&painter, rm2, "+", false, false, 12.0, 242);
            st.buttons.push(HitBtn { rect: rm1, action: Action::SpeedStep(-0.2) });
            st.buttons.push(HitBtn { rect: rm2, action: Action::SpeedStep(0.2) });

            // Row 3: Cursor Size
            let y3 = pr.min.y + 94.0;
            painter.text(
                pos2(pr.min.x + 10.0, y3 + 12.0),
                Align2::LEFT_CENTER,
                format!("Cursor Size: {:.1}x", st.cursor_scale),
                FontId::proportional(11.0),
                Color32::from_rgb(215, 215, 222),
            );
            let rc1 = Rect::from_min_size(pos2(pr.max.x - 68.0, y3), vec2(28.0, 24.0));
            let rc2 = Rect::from_min_size(pos2(pr.max.x - 36.0, y3), vec2(28.0, 24.0));
            draw_btn(&painter, rc1, "-", false, false, 12.0, 242);
            draw_btn(&painter, rc2, "+", false, false, 12.0, 242);
            st.buttons.push(HitBtn { rect: rc1, action: Action::CursorStep(-0.1) });
            st.buttons.push(HitBtn { rect: rc2, action: Action::CursorStep(0.1) });

            // Row 4: Keyboard Opacity
            let y4 = pr.min.y + 126.0;
            painter.text(
                pos2(pr.min.x + 10.0, y4 + 12.0),
                Align2::LEFT_CENTER,
                format!("Panel Opacity: {:.0}%", st.kb_opacity * 100.0),
                FontId::proportional(11.0),
                Color32::from_rgb(215, 215, 222),
            );
            let ro1 = Rect::from_min_size(pos2(pr.max.x - 68.0, y4), vec2(28.0, 24.0));
            let ro2 = Rect::from_min_size(pos2(pr.max.x - 36.0, y4), vec2(28.0, 24.0));
            draw_btn(&painter, ro1, "-", false, false, 12.0, 242);
            draw_btn(&painter, ro2, "+", false, false, 12.0, 242);
            st.buttons.push(HitBtn { rect: ro1, action: Action::OpacityStep(-0.10) });
            st.buttons.push(HitBtn { rect: ro2, action: Action::OpacityStep(0.10) });

            // Row 5: Reset Panel Positions & Sizes
            let y5 = pr.min.y + 160.0;
            let rst = Rect::from_min_size(pos2(pr.min.x + 8.0, y5), vec2(panel_w - 16.0, 24.0));
            draw_btn(&painter, rst, "Reset Panel Positions & Sizes", false, false, 10.5, 242);
            st.buttons.push(HitBtn { rect: rst, action: Action::ResetLayout });
        }

        let panel_alpha = (st.kb_opacity * 255.0).round().clamp(110.0, 255.0) as u8;

        // -------------------------------------------------------------------
        // 3. Draggable & Resizable Virtual Mouse + Touchpad Panel
        // -------------------------------------------------------------------
        if st.mouse_open {
            if !st.mouse_layout_set {
                st.mouse_size = vec2(246.0f32.min(screen.width() * 0.42), 178.0f32.min(screen.height() * 0.46));
                st.mouse_pos = pos2(
                    screen.max.x - st.mouse_size.x - 10.0,
                    (screen.max.y - st.mouse_size.y - 12.0).max(screen.min.y + 42.0),
                );
                st.mouse_layout_set = true;
            }
            let mw = st.mouse_size.x.clamp(190.0, (screen.width() - 12.0).max(200.0));
            let mh = st.mouse_size.y.clamp(124.0, (screen.height() - 16.0).max(140.0));
            st.mouse_size = vec2(mw, mh);
            st.mouse_pos = pos2(
                st.mouse_pos.x.clamp(screen.min.x + 4.0, (screen.max.x - mw - 4.0).max(screen.min.x + 4.0)),
                st.mouse_pos.y.clamp(screen.min.y + 4.0, (screen.max.y - mh - 4.0).max(screen.min.y + 4.0)),
            );

            let mr = Rect::from_min_size(st.mouse_pos, st.mouse_size);
            st.overlay_rects.push(mr);

            painter.rect(
                mr,
                CornerRadius::same(10),
                Color32::from_rgba_unmultiplied(15, 15, 18, panel_alpha),
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 88)),
                StrokeKind::Inside,
            );

            // Header bar: [ :: Mouse (drag) ] [ Full ] [ X ]
            let hdr_h = 24.0f32;
            let close_w = 24.0f32;
            let full_w = 52.0f32;
            let drag_r = Rect::from_min_size(
                pos2(mr.min.x + 4.0, mr.min.y + 4.0),
                vec2((mw - close_w - full_w - 14.0).max(40.0), hdr_h),
            );
            draw_header_drag(&painter, drag_r, ":: Virtual Mouse", panel_alpha);
            st.buttons.push(HitBtn { rect: drag_r, action: Action::Drag(DragKind::MouseMove) });

            let full_r = Rect::from_min_size(
                pos2(mr.max.x - close_w - full_w - 7.0, mr.min.y + 4.0),
                vec2(full_w, hdr_h),
            );
            draw_btn(&painter, full_r, "FullPad", st.full_pad, false, 9.8, panel_alpha);
            st.buttons.push(HitBtn { rect: full_r, action: Action::ToggleFullPad });

            let mclose_r = Rect::from_min_size(
                pos2(mr.max.x - close_w - 4.0, mr.min.y + 4.0),
                vec2(close_w, hdr_h),
            );
            draw_btn(&painter, mclose_r, "X", false, false, 10.5, panel_alpha);
            st.buttons.push(HitBtn { rect: mclose_r, action: Action::CloseMouse });

            // Dedicated Mouse Button Strip at bottom: [ L | Grab | R | M | ^ | v ] + [ ◢ resize ]
            let strip_h = 30.0f32;
            let resize_w = 24.0f32;
            let strip_y = mr.max.y - strip_h - 4.0;
            let strip_w = (mw - resize_w - 10.0).max(120.0);

            // Interactive Touchpad surface between header and button strip
            let pad_top = mr.min.y + hdr_h + 8.0;
            let pad_bot = (strip_y - 4.0).max(pad_top + 28.0);
            let pad_r = Rect::from_min_max(pos2(mr.min.x + 5.0, pad_top), pos2(mr.max.x - 5.0, pad_bot));
            st.pad_rect = Some(pad_r);

            painter.rect(
                pad_r,
                CornerRadius::same(7),
                Color32::from_rgba_unmultiplied(28, 29, 34, panel_alpha),
                Stroke::new(
                    1.0,
                    if st.hold_drag || st.dbl_tap_drag {
                        Color32::from_rgb(75, 190, 255)
                    } else if st.full_pad {
                        Color32::from_rgb(230, 230, 238)
                    } else {
                        Color32::from_rgba_unmultiplied(255, 255, 255, 45)
                    },
                ),
                StrokeKind::Inside,
            );

            let pad_hint = if st.hold_drag || st.dbl_tap_drag {
                "GRABBING (Drag to move)"
            } else if st.full_pad {
                "FullPad ON (Touch anywhere)"
            } else {
                "1F Move/Tap | 2xTap Drag | 2F RMB/Scroll"
            };
            painter.text(
                pad_r.center(),
                Align2::CENTER_CENTER,
                pad_hint,
                FontId::proportional(9.5),
                Color32::from_rgba_unmultiplied(210, 212, 220, 145),
            );

            let m_btns: [(&str, f32, bool, Action); 6] = [
                ("L", 1.15, false, Action::MouseLeft),
                ("Grab", 1.45, st.hold_drag || st.dbl_tap_drag, Action::MouseGrab),
                ("R", 1.15, false, Action::MouseRight),
                ("M", 0.95, false, Action::MouseMiddle),
                ("^", 0.85, false, Action::MouseScroll(56.0)),
                ("v", 0.85, false, Action::MouseScroll(-56.0)),
            ];
            let m_total: f32 = m_btns.iter().map(|(_, w, _, _)| *w).sum();
            let m_gap = 3.0f32;
            let m_unit = (strip_w - m_gap * 5.0) / m_total;
            let mut mx = mr.min.x + 5.0;
            for (lbl, wt, active, act) in m_btns {
                let bw = m_unit * wt;
                let r = Rect::from_min_size(pos2(mx, strip_y), vec2(bw, strip_h));
                draw_btn(&painter, r, lbl, active, false, 10.5, panel_alpha);
                st.buttons.push(HitBtn { rect: r, action: act });
                mx += bw + m_gap;
            }

            // Bottom-right resize handle ◢
            let m_res_r = Rect::from_min_size(pos2(mr.max.x - resize_w - 2.0, mr.max.y - strip_h - 2.0), vec2(resize_w, strip_h));
            draw_resize_grip(&painter, m_res_r, panel_alpha);
            st.buttons.push(HitBtn { rect: m_res_r, action: Action::Drag(DragKind::MouseResize) });

            // Crisp vector cursor with live state feedback
            let tint = if st.hold_drag || st.dbl_tap_drag {
                Color32::from_rgb(75, 190, 255)
            } else if let Some((until, col)) = st.cursor_tint_until {
                if Instant::now() < until {
                    ctx.request_repaint();
                    col
                } else {
                    st.cursor_tint_until = None;
                    Color32::WHITE
                }
            } else {
                Color32::WHITE
            };
            draw_cursor(&painter, st.cursor_pos, st.cursor_scale, tint);
        }

        // -------------------------------------------------------------------
        // 4. Draggable & Resizable Keyboard Panel (6-Row Laptop / Compact Bar)
        // -------------------------------------------------------------------
        if st.kb_open {
            if !st.kb_layout_set {
                let def_w = (screen.width() - 24.0).min(760.0).max(340.0);
                let def_h = if st.kb_compact { 126.0 } else { 226.0f32.min(screen.height() * 0.56) };
                st.kb_size = vec2(def_w, def_h);
                st.kb_pos = pos2(
                    screen.center().x - def_w * 0.5,
                    (screen.max.y - def_h - 6.0).max(screen.min.y + 38.0),
                );
                st.kb_layout_set = true;
            }

            let kw = st.kb_size.x.clamp(320.0, (screen.width() - 8.0).max(340.0));
            let min_kh = if st.kb_compact { 104.0 } else { 156.0 };
            let kh = st.kb_size.y.clamp(min_kh, (screen.height() - 14.0).max(min_kh));
            st.kb_size = vec2(kw, kh);
            st.kb_pos = pos2(
                st.kb_pos.x.clamp(screen.min.x + 4.0, (screen.max.x - kw - 4.0).max(screen.min.x + 4.0)),
                st.kb_pos.y.clamp(screen.min.y + 4.0, (screen.max.y - kh - 4.0).max(screen.min.y + 4.0)),
            );

            let kr = Rect::from_min_size(st.kb_pos, st.kb_size);
            st.overlay_rects.push(kr);

            painter.rect(
                kr,
                CornerRadius::same(10),
                Color32::from_rgba_unmultiplied(14, 14, 17, panel_alpha),
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 85)),
                StrokeKind::Inside,
            );

            // Top header & Macro bar: [ :: KB ] [ Play | Undo | Redo | Copy | Paste | Save | Split ] [ Bar/Lap ] [ X ]
            let hdr_h = 22.0f32;
            let pad = 4.0f32;
            let top_items: Vec<(&str, f32, bool, Action)> = vec![
                (":: KB", 1.35, false, Action::Drag(DragKind::KbMove)),
                ("Play", 1.0, false, k_act(Key::Space, Some(" "), Some(" "), false, false, false)),
                ("Undo", 1.05, false, k_act(Key::Z, None, None, true, false, false)),
                ("Redo", 1.05, false, k_act(Key::Z, None, None, true, true, false)),
                ("Copy", 1.05, false, k_act(Key::C, None, None, true, false, false)),
                ("Paste", 1.15, false, k_act(Key::V, None, None, true, false, false)),
                ("Save", 1.0, false, k_act(Key::S, None, None, true, false, false)),
                ("Split", 1.05, false, k_act(Key::D, None, None, true, true, false)),
                (if st.kb_compact { "Laptop" } else { "Bar" }, 1.25, st.kb_compact, Action::ToggleKbCompact),
                ("X", 0.72, false, Action::CloseKb),
            ];
            let inner_w = kw - pad * 2.0;
            let top_total: f32 = top_items.iter().map(|(_, w, _, _)| *w).sum();
            let top_unit = (inner_w - 2.5 * ((top_items.len() - 1) as f32)) / top_total;
            let mut tx = kr.min.x + pad;
            let ty = kr.min.y + pad;
            for (lbl, wt, active, act) in top_items {
                let bw = top_unit * wt;
                let r = Rect::from_min_size(pos2(tx, ty), vec2(bw, hdr_h));
                if matches!(act, Action::Drag(_)) {
                    draw_header_drag(&painter, r, lbl, panel_alpha);
                } else {
                    draw_btn(&painter, r, lbl, active, false, 9.6, panel_alpha);
                }
                st.buttons.push(HitBtn { rect: r, action: act });
                tx += bw + 2.5;
            }

            // Key rows: (label, weight, is_active, is_locked, action)
            let rows: Vec<Vec<(&str, f32, bool, bool, Action)>> = if st.kb_compact {
                vec![
                    vec![
                        ("Ctrl", 1.2, st.ctrl.is_on(), st.ctrl == ModMode::Locked, Action::ModCtrl),
                        ("Shift", 1.3, st.shift.is_on(), st.shift == ModMode::Locked, Action::ModShift),
                        ("Alt", 1.0, st.alt.is_on(), st.alt == ModMode::Locked, Action::ModAlt),
                        ("Esc", 1.0, false, false, k_act(Key::Escape, None, None, false, false, false)),
                        ("Tab", 1.0, false, false, k_act(Key::Tab, None, None, false, false, false)),
                        ("P", 0.85, false, false, k_act(Key::P, Some("p"), Some("P"), false, false, false)),
                        ("S", 0.85, false, false, k_act(Key::S, Some("s"), Some("S"), false, false, false)),
                        ("R", 0.85, false, false, k_act(Key::R, Some("r"), Some("R"), false, false, false)),
                        ("T", 0.85, false, false, k_act(Key::T, Some("t"), Some("T"), false, false, false)),
                        ("A", 0.85, false, false, k_act(Key::A, Some("a"), Some("A"), false, false, false)),
                        ("U", 0.85, false, false, k_act(Key::U, Some("u"), Some("U"), false, false, false)),
                        ("M", 0.85, false, false, k_act(Key::M, Some("m"), Some("M"), false, false, false)),
                        ("E", 0.85, false, false, k_act(Key::E, Some("e"), Some("E"), false, false, false)),
                        ("Del", 1.0, false, false, k_act(Key::Delete, None, None, false, false, true)),
                        ("Bksp", 1.2, false, false, k_act(Key::Backspace, None, None, false, false, true)),
                    ],
                    vec![
                        ("B", 0.85, false, false, k_act(Key::B, Some("b"), Some("B"), false, false, false)),
                        ("N", 0.85, false, false, k_act(Key::N, Some("n"), Some("N"), false, false, false)),
                        ("[", 0.85, false, false, k_act(Key::OpenBracket, Some("["), Some("{"), false, false, false)),
                        ("]", 0.85, false, false, k_act(Key::CloseBracket, Some("]"), Some("}"), false, false, false)),
                        ("Home", 1.15, false, false, k_act(Key::Home, None, None, false, false, false)),
                        ("Space", 3.6, false, false, k_act(Key::Space, Some(" "), Some(" "), false, false, true)),
                        ("End", 1.05, false, false, k_act(Key::End, None, None, false, false, false)),
                        ("<", 0.9, false, false, k_act(Key::ArrowLeft, None, None, false, false, true)),
                        ("^", 0.9, false, false, k_act(Key::ArrowUp, None, None, false, false, true)),
                        ("v", 0.9, false, false, k_act(Key::ArrowDown, None, None, false, false, true)),
                        (">", 0.9, false, false, k_act(Key::ArrowRight, None, None, false, false, true)),
                        ("Enter", 1.45, false, false, k_act(Key::Enter, None, None, false, false, false)),
                    ],
                ]
            } else {
                // Full 6-Row Laptop Keyboard
                vec![
                    vec![
                        ("Esc", 1.15, false, false, k_act(Key::Escape, None, None, false, false, false)),
                        ("F1", 1.0, false, false, k_act(Key::F1, None, None, false, false, false)),
                        ("F2", 1.0, false, false, k_act(Key::F2, None, None, false, false, false)),
                        ("F3", 1.0, false, false, k_act(Key::F3, None, None, false, false, false)),
                        ("F4", 1.0, false, false, k_act(Key::F4, None, None, false, false, false)),
                        ("F5", 1.0, false, false, k_act(Key::F5, None, None, false, false, false)),
                        ("F6", 1.0, false, false, k_act(Key::F6, None, None, false, false, false)),
                        ("F7", 1.0, false, false, k_act(Key::F7, None, None, false, false, false)),
                        ("F8", 1.0, false, false, k_act(Key::F8, None, None, false, false, false)),
                        ("F9", 1.0, false, false, k_act(Key::F9, None, None, false, false, false)),
                        ("F10", 1.0, false, false, k_act(Key::F10, None, None, false, false, false)),
                        ("F11", 1.0, false, false, k_act(Key::F11, None, None, false, false, false)),
                        ("F12", 1.0, false, false, k_act(Key::F12, None, None, false, false, false)),
                        ("Ins", 1.05, false, false, k_act(Key::Insert, None, None, false, false, false)),
                        ("Del", 1.15, false, false, k_act(Key::Delete, None, None, false, false, true)),
                    ],
                    vec![
                        ("`", 0.9, false, false, k_act(Key::Backtick, Some("`"), Some("~"), false, false, false)),
                        ("1", 1.0, false, false, k_act(Key::Num1, Some("1"), Some("!"), false, false, false)),
                        ("2", 1.0, false, false, k_act(Key::Num2, Some("2"), Some("@"), false, false, false)),
                        ("3", 1.0, false, false, k_act(Key::Num3, Some("3"), Some("#"), false, false, false)),
                        ("4", 1.0, false, false, k_act(Key::Num4, Some("4"), Some("$"), false, false, false)),
                        ("5", 1.0, false, false, k_act(Key::Num5, Some("5"), Some("%"), false, false, false)),
                        ("6", 1.0, false, false, k_act(Key::Num6, Some("6"), Some("^"), false, false, false)),
                        ("7", 1.0, false, false, k_act(Key::Num7, Some("7"), Some("&"), false, false, false)),
                        ("8", 1.0, false, false, k_act(Key::Num8, Some("8"), Some("*"), false, false, false)),
                        ("9", 1.0, false, false, k_act(Key::Num9, Some("9"), Some("("), false, false, false)),
                        ("0", 1.0, false, false, k_act(Key::Num0, Some("0"), Some(")"), false, false, false)),
                        ("-", 1.0, false, false, k_act(Key::Minus, Some("-"), Some("_"), false, false, false)),
                        ("=", 1.0, false, false, k_act(Key::Equals, Some("="), Some("+"), false, false, false)),
                        ("Bksp", 1.75, false, false, k_act(Key::Backspace, None, None, false, false, true)),
                    ],
                    vec![
                        ("Tab", 1.4, false, false, k_act(Key::Tab, None, None, false, false, false)),
                        ("Q", 1.0, false, false, k_act(Key::Q, Some("q"), Some("Q"), false, false, false)),
                        ("W", 1.0, false, false, k_act(Key::W, Some("w"), Some("W"), false, false, false)),
                        ("E", 1.0, false, false, k_act(Key::E, Some("e"), Some("E"), false, false, false)),
                        ("R", 1.0, false, false, k_act(Key::R, Some("r"), Some("R"), false, false, false)),
                        ("T", 1.0, false, false, k_act(Key::T, Some("t"), Some("T"), false, false, false)),
                        ("Y", 1.0, false, false, k_act(Key::Y, Some("y"), Some("Y"), false, false, false)),
                        ("U", 1.0, false, false, k_act(Key::U, Some("u"), Some("U"), false, false, false)),
                        ("I", 1.0, false, false, k_act(Key::I, Some("i"), Some("I"), false, false, false)),
                        ("O", 1.0, false, false, k_act(Key::O, Some("o"), Some("O"), false, false, false)),
                        ("P", 1.0, false, false, k_act(Key::P, Some("p"), Some("P"), false, false, false)),
                        ("[", 0.95, false, false, k_act(Key::OpenBracket, Some("["), Some("{"), false, false, false)),
                        ("]", 0.95, false, false, k_act(Key::CloseBracket, Some("]"), Some("}"), false, false, false)),
                        ("\\", 1.15, false, false, k_act(Key::Backslash, Some("\\"), Some("|"), false, false, false)),
                    ],
                    vec![
                        ("Caps", 1.55, st.caps, st.caps, Action::ToggleCaps),
                        ("A", 1.0, false, false, k_act(Key::A, Some("a"), Some("A"), false, false, false)),
                        ("S", 1.0, false, false, k_act(Key::S, Some("s"), Some("S"), false, false, false)),
                        ("D", 1.0, false, false, k_act(Key::D, Some("d"), Some("D"), false, false, false)),
                        ("F", 1.0, false, false, k_act(Key::F, Some("f"), Some("F"), false, false, false)),
                        ("G", 1.0, false, false, k_act(Key::G, Some("g"), Some("G"), false, false, false)),
                        ("H", 1.0, false, false, k_act(Key::H, Some("h"), Some("H"), false, false, false)),
                        ("J", 1.0, false, false, k_act(Key::J, Some("j"), Some("J"), false, false, false)),
                        ("K", 1.0, false, false, k_act(Key::K, Some("k"), Some("K"), false, false, false)),
                        ("L", 1.0, false, false, k_act(Key::L, Some("l"), Some("L"), false, false, false)),
                        (";", 0.95, false, false, k_act(Key::Semicolon, Some(";"), Some(":"), false, false, false)),
                        ("'", 0.95, false, false, k_act(Key::Quote, Some("'"), Some("\""), false, false, false)),
                        ("Enter", 1.95, false, false, k_act(Key::Enter, None, None, false, false, false)),
                    ],
                    vec![
                        ("Shift", 1.75, st.shift.is_on(), st.shift == ModMode::Locked, Action::ModShift),
                        ("Z", 1.0, false, false, k_act(Key::Z, Some("z"), Some("Z"), false, false, false)),
                        ("X", 1.0, false, false, k_act(Key::X, Some("x"), Some("X"), false, false, false)),
                        ("C", 1.0, false, false, k_act(Key::C, Some("c"), Some("C"), false, false, false)),
                        ("V", 1.0, false, false, k_act(Key::V, Some("v"), Some("V"), false, false, false)),
                        ("B", 1.0, false, false, k_act(Key::B, Some("b"), Some("B"), false, false, false)),
                        ("N", 1.0, false, false, k_act(Key::N, Some("n"), Some("N"), false, false, false)),
                        ("M", 1.0, false, false, k_act(Key::M, Some("m"), Some("M"), false, false, false)),
                        (",", 0.95, false, false, k_act(Key::Comma, Some(","), Some("<"), false, false, false)),
                        (".", 0.95, false, false, k_act(Key::Period, Some("."), Some(">"), false, false, false)),
                        ("/", 0.95, false, false, k_act(Key::Slash, Some("/"), Some("?"), false, false, false)),
                        ("^", 0.95, false, false, k_act(Key::ArrowUp, None, None, false, false, true)),
                        ("PgUp", 1.15, false, false, k_act(Key::PageUp, None, None, false, false, false)),
                    ],
                    vec![
                        ("Ctrl", 1.25, st.ctrl.is_on(), st.ctrl == ModMode::Locked, Action::ModCtrl),
                        ("Win", 1.05, st.win.is_on(), st.win == ModMode::Locked, Action::ModWin),
                        ("Alt", 1.05, st.alt.is_on(), st.alt == ModMode::Locked, Action::ModAlt),
                        ("Space", 4.15, false, false, k_act(Key::Space, Some(" "), Some(" "), false, false, true)),
                        ("Home", 1.15, false, false, k_act(Key::Home, None, None, false, false, false)),
                        ("<", 0.95, false, false, k_act(Key::ArrowLeft, None, None, false, false, true)),
                        ("v", 0.95, false, false, k_act(Key::ArrowDown, None, None, false, false, true)),
                        (">", 0.95, false, false, k_act(Key::ArrowRight, None, None, false, false, true)),
                        ("End", 1.05, false, false, k_act(Key::End, None, None, false, false, false)),
                        ("PgDn", 1.15, false, false, k_act(Key::PageDown, None, None, false, false, false)),
                    ],
                ]
            };

            let rows_top = kr.min.y + pad + hdr_h + 4.0;
            let avail_h = (kr.max.y - pad - rows_top).max(40.0);
            let r_gap = 2.5f32;
            let n_rows = rows.len();
            let row_h = ((avail_h - r_gap * ((n_rows - 1) as f32)) / (n_rows as f32)).max(16.0);
            let font_sz = (row_h * 0.40).clamp(8.5, 11.5);
            let resize_w = 22.0f32;

            let mut ry = rows_top;
            for (r_idx, row) in rows.into_iter().enumerate() {
                let is_last = r_idx + 1 == n_rows;
                let usable_w = if is_last { (inner_w - resize_w - 3.0).max(160.0) } else { inner_w };
                let total_w: f32 = row.iter().map(|(_, w, _, _, _)| *w).sum();
                let gaps = ((row.len().saturating_sub(1)) as f32) * 2.5;
                let unit = (usable_w - gaps) / total_w.max(1.0);
                let mut rx = kr.min.x + pad;
                for (lbl, wt, active, locked, act) in row {
                    let bw = unit * wt;
                    let r = Rect::from_min_size(pos2(rx, ry), vec2(bw, row_h));
                    draw_btn(&painter, r, lbl, active, locked, font_sz, panel_alpha);
                    st.buttons.push(HitBtn { rect: r, action: act });
                    rx += bw + 2.5;
                }
                if is_last {
                    let k_res_r = Rect::from_min_size(pos2(kr.max.x - resize_w - 2.0, ry), vec2(resize_w, row_h));
                    draw_resize_grip(&painter, k_res_r, panel_alpha);
                    st.buttons.push(HitBtn { rect: k_res_r, action: Action::Drag(DragKind::KbResize) });
                }
                ry += row_h + r_gap;
            }
        }
    }

    fn k_act(
        key: Key,
        text: Option<&'static str>,
        shift_text: Option<&'static str>,
        ctrl: bool,
        shift: bool,
        repeatable: bool,
    ) -> Action {
        Action::SendKey {
            key,
            text,
            shift_text,
            ctrl,
            shift,
            repeatable,
        }
    }

    fn draw_header_drag(painter: &egui::Painter, rect: Rect, label: &str, alpha: u8) {
        painter.rect(
            rect,
            CornerRadius::same(5),
            Color32::from_rgba_unmultiplied(30, 31, 36, alpha),
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 40)),
            StrokeKind::Inside,
        );
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(9.8),
            Color32::from_rgb(205, 208, 218),
        );
    }

    fn draw_resize_grip(painter: &egui::Painter, rect: Rect, alpha: u8) {
        painter.rect(
            rect,
            CornerRadius::same(5),
            Color32::from_rgba_unmultiplied(34, 34, 39, alpha),
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 48)),
            StrokeKind::Inside,
        );
        let p1 = pos2(rect.max.x - 4.0, rect.min.y + 6.0);
        let p2 = pos2(rect.max.x - 4.0, rect.max.y - 4.0);
        let p3 = pos2(rect.min.x + 6.0, rect.max.y - 4.0);
        painter.add(Shape::convex_polygon(
            vec![p1, p2, p3],
            Color32::from_rgba_unmultiplied(215, 218, 226, 200),
            Stroke::NONE,
        ));
    }

    fn draw_btn(
        painter: &egui::Painter,
        rect: Rect,
        label: &str,
        active: bool,
        locked: bool,
        font_sz: f32,
        alpha: u8,
    ) {
        let (fill, fg, border) = if locked {
            (
                Color32::from_rgba_unmultiplied(246, 248, 252, alpha),
                Color32::from_rgb(12, 14, 18),
                Color32::from_rgb(75, 190, 255),
            )
        } else if active {
            (
                Color32::from_rgba_unmultiplied(215, 220, 230, alpha),
                Color32::from_rgb(16, 16, 20),
                Color32::from_rgba_unmultiplied(255, 255, 255, alpha),
            )
        } else {
            (
                Color32::from_rgba_unmultiplied(38, 39, 44, alpha),
                Color32::from_rgb(238, 238, 242),
                Color32::from_rgba_unmultiplied(255, 255, 255, 52),
            )
        };
        painter.rect(
            rect,
            CornerRadius::same(5),
            fill,
            Stroke::new(if locked { 1.4 } else { 1.0 }, border),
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

    fn draw_cursor(painter: &egui::Painter, p: Pos2, scale: f32, fill: Color32) {
        let s = scale.clamp(0.7, 2.0);
        let tip = p;
        let left_bot = p + vec2(0.0, 17.5 * s);
        let right_mid = p + vec2(12.8 * s, 11.8 * s);
        painter.add(Shape::convex_polygon(
            vec![tip, left_bot, right_mid],
            fill,
            Stroke::new(1.4, Color32::BLACK),
        ));
        painter.line_segment(
            [p + vec2(5.0 * s, 12.6 * s), p + vec2(9.2 * s, 21.0 * s)],
            Stroke::new(3.2 * s, Color32::BLACK),
        );
        painter.line_segment(
            [p + vec2(5.0 * s, 12.6 * s), p + vec2(9.2 * s, 21.0 * s)],
            Stroke::new(1.6 * s, fill),
        );
    }
}
// === REBOUND_OVERLAY_END ===
