use std::sync::mpsc::{self, Sender};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use crate::ibus::types::*;
use crate::telex::{TelexAction, TelexBuffer, make_minimal_replace};
use crate::unicode::Tone;
use zbus::object_server::SignalEmitter;
use zbus::{Result, interface};

struct QueuedEffect {
    emitter: SignalEmitter<'static>,
    effect: EngineEffect,
    generation: u64,
}

fn is_modifier_key(keyval: u32) -> bool {
    matches!(
        keyval,
        IBUS_KEY_SHIFT_L
            | IBUS_KEY_SHIFT_R
            | IBUS_KEY_CONTROL_L
            | IBUS_KEY_CONTROL_R
            | IBUS_KEY_ALT_L
            | IBUS_KEY_ALT_R
            | IBUS_KEY_SUPER_L
            | IBUS_KEY_SUPER_R
            | IBUS_KEY_CAPS_LOCK
            | 0xfe03 // ISO_Level3_Shift (AltGr)
            | 0xfe08 // ISO_Group_Shift
            | 0xffe1..=0xffee
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CommitStrategy {
    #[default]
    Auto,
    Preedit,
    SurroundingText,
    ForwardKeyEvent,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineEffect {
    CommitText(String),
    UpdatePreeditText(String),
    HidePreeditText,
    DeleteSurroundingText { offset: i32, nchars: u32 },
    ForwardKeyEvent { keyval: u32, keycode: u32, state: u32 },
    DelayedCommitText { text: String, delay_ms: u64 },
}

pub struct IBusEngineService {
    pub buffer: TelexBuffer,
    pub caps: u32,
    pub enabled: bool,
    pub temporary_english: bool,
    pub undo_history: Option<(usize, String, String)>,
    pub commit_strategy: CommitStrategy,
    pub client_name: String,
    pub surrounding_text: String,
    pub surrounding_cursor: u32,
    pub surrounding_anchor: u32,
    pub surrounding_valid: bool,
    pub ctrl_shift_armed: bool,
    pub url_mode: bool,
    pub backspace_delay_ms: u64,
    effect_generation: Arc<AtomicU64>,
    effect_tx: Sender<QueuedEffect>,
}

impl Default for IBusEngineService {
    fn default() -> Self {
        Self::new()
    }
}

impl IBusEngineService {
    pub fn new() -> Self {
        let commit_strategy = match std::env::var("RS_TELEX_COMMIT_STRATEGY")
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "preedit" => CommitStrategy::Preedit,
            "surrounding" | "surrounding-text" | "surrounding_text" => {
                CommitStrategy::SurroundingText
            }
            "forward" | "forward-key-event" | "forward_key_event" | "backspace" => {
                CommitStrategy::ForwardKeyEvent
            }
            _ => CommitStrategy::Auto,
        };

        let backspace_delay_ms = std::env::var("RS_TELEX_BACKSPACE_DELAY_MS")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .unwrap_or(6);

        let (effect_tx, effect_rx) = mpsc::channel::<QueuedEffect>();
        let effect_generation = Arc::new(AtomicU64::new(0));
        let worker_generation = Arc::clone(&effect_generation);
        std::thread::spawn(move || {
            while let Ok(item) = effect_rx.recv() {
                if worker_generation.load(Ordering::Acquire) != item.generation {
                    continue;
                }
                match item.effect {
                    EngineEffect::ForwardKeyEvent {
                        keyval,
                        keycode,
                        state,
                    } => {
                        let _ = zbus::block_on(async {
                            Self::forward_key_event(&item.emitter, keyval, keycode, state).await
                        });
                    }
                    EngineEffect::DelayedCommitText { text, delay_ms } => {
                        if delay_ms > 0 {
                            std::thread::sleep(Duration::from_millis(delay_ms));
                        }
                        if worker_generation.load(Ordering::Acquire) != item.generation {
                            continue;
                        }
                        let text_val = make_ibus_text(&text);
                        let _ = zbus::block_on(async {
                            Self::commit_text(&item.emitter, text_val).await
                        });
                    }
                    _ => {}
                }
            }
        });

        Self {
            buffer: TelexBuffer::new(),
            caps: 0,
            enabled: true,
            temporary_english: false,
            undo_history: None,
            commit_strategy,
            client_name: String::new(),
            surrounding_text: String::new(),
            surrounding_cursor: 0,
            surrounding_anchor: 0,
            surrounding_valid: false,
            ctrl_shift_armed: false,
            url_mode: false,
            backspace_delay_ms,
            effect_generation,
            effect_tx,
        }
    }

    pub fn reset_state(&mut self) {
        self.buffer.reset();
        self.undo_history = None;
        self.ctrl_shift_armed = false;
    }

    pub fn reset_context(&mut self) {
        self.reset_state();
        self.temporary_english = false;
        self.url_mode = false;
    }

    fn cancel_pending_effects(&self) {
        self.effect_generation.fetch_add(1, Ordering::AcqRel);
    }

    /// Returns true only if the focused client is a pure terminal emulator or legacy XIM client
    /// where `DeleteSurroundingText` is a no-op even if capabilities are advertised.
    pub fn is_terminal_client(&self) -> bool {
        let lower = self.client_name.to_ascii_lowercase();
        if lower.is_empty() {
            return false;
        }
        lower.contains("xim")
            || lower.contains("vte")
            || lower.contains("ptyxis")
            || lower.contains("gnome-terminal")
            || lower.contains("alacritty")
            || lower.contains("kitty")
            || lower.contains("wezterm")
            || lower.contains("ghostty")
            || lower.contains("tilix")
            || lower.contains("terminator")
            || lower.contains("xterm")
            || lower.contains("konsole")
            || lower.contains("xfce4-terminal")
            || lower.contains("foot")
            || lower.contains("urxvt")
            || lower.contains("rxvt")
            || lower.contains("mate-terminal")
            || lower.contains("lxterminal")
            || lower.contains("qterminal")
            || lower.contains("guake")
            || lower.contains("yakuake")
            || lower.contains("sakura")
            || lower.contains("terminology")
            || lower.contains("rio")
            || lower.contains("contour")
            || lower.contains("blackbox")
            || lower.contains("kgx")
            || lower.contains("console")
    }

    /// Determines whether `DeleteSurroundingText` should be used for in-place character replacement.
    ///
    /// On Wayland (`zwp_text_input_v3` / GNOME 50), `DeleteSurroundingText` is the native atomic
    /// protocol and must be used consistently across all keystrokes whenever `IBUS_CAP_SURROUNDING_TEXT`
    /// is advertised, without relying on asynchronous `SetSurroundingText` round-trips or UTF-8 byte offsets.
    pub fn can_use_surrounding_text(&self, prev_composed: &str, backspaces: usize) -> bool {
        if (self.caps & IBUS_CAP_SURROUNDING_TEXT) == 0 {
            return false;
        }

        // When the client has supplied a snapshot, only delete from a collapsed cursor whose
        // preceding text still matches the engine's last composed word. A stale/moved cursor
        // must never cause us to delete unrelated surrounding text.
        if self.surrounding_valid {
            let chars: Vec<char> = self.surrounding_text.chars().collect();
            let cursor = self.surrounding_cursor as usize;
            let expected: Vec<char> = prev_composed
                .chars()
                .rev()
                .take(backspaces)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            if cursor > chars.len()
                || self.surrounding_anchor != self.surrounding_cursor
                || backspaces > cursor
                || expected.len() != backspaces
                || !chars[cursor - backspaces..cursor]
                    .iter()
                    .copied()
                    .eq(expected)
            {
                return false;
            }
        }

        match self.commit_strategy {
            CommitStrategy::Preedit | CommitStrategy::ForwardKeyEvent => false,
            CommitStrategy::SurroundingText => true,
            CommitStrategy::Auto => !self.is_terminal_client(),
        }
    }

    /// Returns true only when `CommitStrategy::Preedit` is explicitly requested.
    /// In `CommitStrategy::Auto`, rs-telex uses immediate direct commit so every typed
    /// character appears immediately without being held in a preedit buffer.
    pub fn use_preedit(&self) -> bool {
        matches!(self.commit_strategy, CommitStrategy::Preedit)
    }

    /// Commits any active preedit buffer and hides the preedit text.
    fn flush_preedit(&mut self, effects: &mut Vec<EngineEffect>) {
        if self.use_preedit() && !self.buffer.composed.is_empty() {
            let text = self.buffer.composed.clone();
            effects.push(EngineEffect::HidePreeditText);
            effects.push(EngineEffect::CommitText(text));
        }
    }

    /// Plans an in-place character replacement without preedit underline.
    fn plan_replace(
        &mut self,
        prev_composed: &str,
        backspaces: usize,
        new_text: &str,
        effects: &mut Vec<EngineEffect>,
    ) {
        if backspaces == 0 {
            if !new_text.is_empty() {
                effects.push(EngineEffect::CommitText(new_text.to_string()));
            }
            return;
        }

        if self.can_use_surrounding_text(prev_composed, backspaces) {
            let offset = -(backspaces as i32);
            effects.push(EngineEffect::DeleteSurroundingText {
                offset,
                nchars: backspaces as u32,
            });
            if !new_text.is_empty() {
                effects.push(EngineEffect::CommitText(new_text.to_string()));
            }
        } else {
            for _ in 0..backspaces {
                effects.push(EngineEffect::ForwardKeyEvent {
                    keyval: IBUS_KEY_BACKSPACE,
                    keycode: IBUS_KEYCODE_BACKSPACE,
                    state: 0,
                });
                effects.push(EngineEffect::ForwardKeyEvent {
                    keyval: IBUS_KEY_BACKSPACE,
                    keycode: IBUS_KEYCODE_BACKSPACE,
                    state: IBUS_RELEASE_MASK,
                });
            }

            if !new_text.is_empty() {
                let delay_ms = (self.backspace_delay_ms + (backspaces as u64) * 2).min(15);
                effects.push(EngineEffect::DelayedCommitText {
                    text: new_text.to_string(),
                    delay_ms,
                });
            }
        }
    }

    /// Pure state-machine handler for key events, returning `(consumed, effects)`.
    /// Decoupled from D-Bus `SignalEmitter` so all key-handling logic is directly testable.
    pub fn handle_key_event(
        &mut self,
        keyval: u32,
        _keycode: u32,
        state: u32,
    ) -> (bool, Vec<EngineEffect>) {
        let mut effects = Vec::new();

        // 0. Never re-process events already forwarded by IBus (critical for terminal ForwardKeyEvent)
        if (state & IBUS_IGNORED_MASK) != 0 {
            return (false, effects);
        }

        let is_release = (state & IBUS_RELEASE_MASK) != 0;
        let has_ctrl = (state & IBUS_CONTROL_MASK) != 0;
        let has_shift = (state & IBUS_SHIFT_MASK) != 0;
        let has_alt = (state & IBUS_MOD1_MASK) != 0;
        let has_super = (state & (IBUS_SUPER_MASK | IBUS_MOD4_MASK | IBUS_META_MASK)) != 0;

        let is_ctrl_or_shift_key = matches!(
            keyval,
            IBUS_KEY_SHIFT_L | IBUS_KEY_SHIFT_R | IBUS_KEY_CONTROL_L | IBUS_KEY_CONTROL_R
        );

        // 1. Handle Ctrl + Shift mode toggle on key release (so IDE shortcuts like Ctrl+Shift+P/F/C/V are never hijacked)
        if is_release {
            if is_ctrl_or_shift_key && self.ctrl_shift_armed {
                self.ctrl_shift_armed = false;
                self.flush_preedit(&mut effects);
                self.enabled = !self.enabled;
                self.reset_context();
                super::log::log_info(&format!(
                    "Mode toggled via Ctrl+Shift release: enabled={}",
                    self.enabled
                ));
            }
            return (false, effects);
        }

        // 2. Arm Ctrl + Shift when the second modifier of the pair is pressed alone; disarm on any other key
        if is_ctrl_or_shift_key {
            if !has_alt
                && !has_super
                && ((has_ctrl && matches!(keyval, IBUS_KEY_SHIFT_L | IBUS_KEY_SHIFT_R))
                    || (has_shift && matches!(keyval, IBUS_KEY_CONTROL_L | IBUS_KEY_CONTROL_R)))
            {
                self.ctrl_shift_armed = true;
            }
            return (false, effects);
        } else {
            self.ctrl_shift_armed = false;
        }

        // 3. Ignore other bare modifier key events (Alt, Super, CapsLock, AltGr...)
        if is_modifier_key(keyval) {
            return (false, effects);
        }

        // 5. Quick Mode Toggle via Alt + Z
        if has_alt && !has_ctrl && !has_super && (keyval == 'z' as u32 || keyval == 'Z' as u32) {
            self.flush_preedit(&mut effects);
            self.enabled = !self.enabled;
            self.reset_context();
            super::log::log_info(&format!("Mode toggled via Alt+Z: enabled={}", self.enabled));
            return (true, effects);
        }

        // 6. If disabled (EN mode), pass-through ALL keys immediately
        if !self.enabled {
            if !self.buffer.is_empty() {
                self.flush_preedit(&mut effects);
                self.reset_state();
            }
            return (false, effects);
        }

        // 7. Bare Escape key: reset buffer if non-empty, or toggle temporary English
        if keyval == IBUS_KEY_ESCAPE && !has_ctrl && !has_alt && !has_super {
            if !self.buffer.is_empty() {
                self.flush_preedit(&mut effects);
                self.reset_state();
                self.temporary_english = false;
                return (false, effects);
            }
            self.temporary_english = !self.temporary_english;
            return (false, effects);
        }

        // 8. If in temporary English mode, exit on word boundary/navigation keys, otherwise pass-through
        if self.temporary_english {
            if !self.buffer.is_empty() {
                self.reset_state();
            }
            if matches!(
                keyval,
                IBUS_KEY_SPACE
                    | IBUS_KEY_KP_SPACE
                    | IBUS_KEY_RETURN
                    | IBUS_KEY_KP_ENTER
                    | IBUS_KEY_TAB
                    | IBUS_KEY_KP_TAB
                    | IBUS_KEY_ISO_LEFT_TAB
                    | IBUS_KEY_LEFT
                    | IBUS_KEY_RIGHT
                    | IBUS_KEY_UP
                    | IBUS_KEY_DOWN
                    | IBUS_KEY_DELETE
                    | 0xff50..=0xff6b
                    | IBUS_KEY_KP_HOME..=IBUS_KEY_KP_DELETE
                    | 0xffbe..=0xffcb
            ) {
                self.temporary_english = false;
            }
            return (false, effects);
        }

        // 9. System shortcuts & Ctrl+Z word undo
        if has_ctrl || has_alt || has_super {
            // Ctrl+Z word undo: ONLY active while currently typing a transformed Vietnamese word
            if has_ctrl
                && !has_shift
                && !has_alt
                && !has_super
                && (keyval == 'z' as u32 || keyval == 'Z' as u32)
                && !self.buffer.is_empty()
                && self.buffer.composed != self.buffer.raw
            {
                let prev_composed = self.buffer.composed.clone();
                let raw_restored = self.buffer.raw.clone();
                if self.use_preedit() {
                    self.buffer.composed = raw_restored.clone();
                    self.buffer.current_tone = Tone::None;
                    self.buffer.is_english = true;
                    self.undo_history = None;
                    effects.push(EngineEffect::UpdatePreeditText(raw_restored));
                    return (true, effects);
                }
                if let TelexAction::Replace {
                    backspaces,
                    new_text,
                } = make_minimal_replace(&prev_composed, &raw_restored)
                {
                    self.plan_replace(&prev_composed, backspaces, &new_text, &mut effects);
                    self.buffer.composed = raw_restored;
                    self.buffer.current_tone = Tone::None;
                    self.buffer.is_english = true;
                    self.undo_history = None;
                    return (true, effects);
                }
            }
            self.flush_preedit(&mut effects);
            self.reset_state();
            return (false, effects);
        }

        // 10. Word delimiters, numpad keys, and navigation keys
        match keyval {
            IBUS_KEY_BACKSPACE => {
                if !self.buffer.is_empty() {
                    self.buffer.pop_char();
                    if self.buffer.is_empty() {
                        self.undo_history = None;
                    }
                    if self.use_preedit() {
                        if self.buffer.is_empty() {
                            effects.push(EngineEffect::HidePreeditText);
                        } else {
                            effects.push(EngineEffect::UpdatePreeditText(
                                self.buffer.composed.clone(),
                            ));
                        }
                        return (true, effects);
                    }
                }
                return (false, effects);
            }
            IBUS_KEY_SPACE | IBUS_KEY_KP_SPACE => {
                self.flush_preedit(&mut effects);
                self.reset_state();
                self.temporary_english = false;
                return (false, effects);
            }
            IBUS_KEY_RETURN
            | IBUS_KEY_KP_ENTER
            | IBUS_KEY_TAB
            | IBUS_KEY_KP_TAB
            | IBUS_KEY_ISO_LEFT_TAB
            | IBUS_KEY_LEFT
            | IBUS_KEY_RIGHT
            | IBUS_KEY_UP
            | IBUS_KEY_DOWN
            | IBUS_KEY_DELETE
            | 0xff50..=0xff6b // Home, End, PageUp, PageDown, Insert
            | IBUS_KEY_KP_HOME..=IBUS_KEY_KP_DELETE
            | 0xffbe..=0xffcb // F1..F12
            | IBUS_KEY_KP_DECIMAL => {
                self.flush_preedit(&mut effects);
                self.reset_context();
                return (false, effects);
            }
            IBUS_KEY_KP_0..=IBUS_KEY_KP_9
            | IBUS_KEY_KP_MULTIPLY..=IBUS_KEY_KP_DIVIDE
            | IBUS_KEY_KP_EQUAL => {
                self.flush_preedit(&mut effects);
                self.reset_state();
                return (false, effects);
            }
            _ => {}
        }

        // 11. Extract printable character
        let ch = if (0x20..=0x7e).contains(&keyval) {
            char::from_u32(keyval)
        } else if (0x01000000..=0x0110ffff).contains(&keyval) {
            char::from_u32(keyval - 0x01000000)
        } else {
            None
        };

        let ch = match ch {
            Some(c) if !c.is_control() => c,
            _ => {
                self.flush_preedit(&mut effects);
                self.reset_state();
                return (false, effects);
            }
        };

        if self.url_mode {
            if ch.is_ascii_alphanumeric() || ".:/?&=%#@+-_~".contains(ch) {
                return (false, effects);
            }
            self.url_mode = false;
            self.reset_state();
        }

        // 12. Non-alphabetic characters (punctuation, symbols, digits), preserving '_' for snake_case identifiers
        if !ch.is_alphabetic() && ch != '_' {
            self.flush_preedit(&mut effects);
            if matches!(ch, '.' | ',' | '!' | '?' | ';' | ':') {
                self.reset_context();
            } else {
                self.reset_state();
            }
            return (false, effects);
        }

        // 13. Process character with TelexBuffer
        let prev_composed = self.buffer.composed.clone();
        let action = self.buffer.process_char(ch);
        if self.buffer.composed.eq_ignore_ascii_case("www") {
            self.url_mode = true;
        }
        if self.use_preedit() {
            match action {
                TelexAction::PassThrough('\0') => return (true, effects),
                TelexAction::PassThrough(_) => {
                    effects.push(EngineEffect::UpdatePreeditText(
                        self.buffer.composed.clone(),
                    ));
                    return (true, effects);
                }
                TelexAction::Replace { .. } => {
                    effects.push(EngineEffect::UpdatePreeditText(
                        self.buffer.composed.clone(),
                    ));
                    self.undo_history = Some((
                        self.buffer.composed.chars().count(),
                        self.buffer.raw.clone(),
                        self.buffer.composed.clone(),
                    ));
                    return (true, effects);
                }
            }
        }

        match action {
            TelexAction::PassThrough('\0') => {
                // Swallow invalid tone key after initial consonant cluster (e.g., "chf", "nghx")
                // so screen text and internal buffer remain 100% synchronized.
                (true, effects)
            }
            TelexAction::PassThrough(_) => {
                // Character appears on screen IMMEDIATELY via native key event
                (false, effects)
            }
            TelexAction::Replace {
                backspaces,
                new_text,
            } => {
                // Fast path: if 0 backspaces and new_text is just the typed key itself, let it pass through
                if backspaces == 0 && new_text.len() == ch.len_utf8() && new_text.starts_with(ch) {
                    return (false, effects);
                }

                self.plan_replace(&prev_composed, backspaces, &new_text, &mut effects);

                self.undo_history = Some((
                    self.buffer.composed.chars().count(),
                    self.buffer.raw.clone(),
                    self.buffer.composed.clone(),
                ));
                (true, effects)
            }
        }
    }

    async fn dispatch_effects(&self, emitter: &SignalEmitter<'_>, effects: Vec<EngineEffect>) {
        for effect in effects {
            match effect {
                EngineEffect::CommitText(text) => {
                    let text_val = make_ibus_text(&text);
                    let _ = Self::commit_text(emitter, text_val).await;
                }
                EngineEffect::UpdatePreeditText(text) => {
                    let cursor_pos = text.chars().count() as u32;
                    let text_val = make_ibus_preedit_text(&text);
                    let _ = Self::update_preedit_text_with_mode(
                        emitter,
                        text_val,
                        cursor_pos,
                        true,
                        IBUS_ENGINE_PREEDIT_COMMIT,
                    )
                    .await;
                }
                EngineEffect::HidePreeditText => {
                    let _ = Self::hide_preedit_text(emitter).await;
                }
                EngineEffect::DeleteSurroundingText { offset, nchars } => {
                    let _ = Self::delete_surrounding_text(emitter, offset, nchars).await;
                }
                EngineEffect::ForwardKeyEvent {
                    keyval,
                    keycode,
                    state,
                } => {
                    let _ = self.effect_tx.send(QueuedEffect {
                        emitter: emitter.to_owned(),
                        effect: EngineEffect::ForwardKeyEvent {
                            keyval,
                            keycode,
                            state,
                        },
                        generation: self.effect_generation.load(Ordering::Acquire),
                    });
                }
                EngineEffect::DelayedCommitText { text, delay_ms } => {
                    // Enqueue onto the single FIFO worker so key N's BackSpace + CommitText
                    // always completes before key N+1's BackSpace begins.
                    let _ = self.effect_tx.send(QueuedEffect {
                        emitter: emitter.to_owned(),
                        effect: EngineEffect::DelayedCommitText { text, delay_ms },
                        generation: self.effect_generation.load(Ordering::Acquire),
                    });
                }
            }
        }
    }
}

#[interface(name = "org.freedesktop.IBus.Engine")]
impl IBusEngineService {
    /// Process incoming key events from the IBus daemon.
    ///
    /// Direct in-place typing (Zero-Preedit):
    /// - Normal characters appear on screen IMMEDIATELY (PassThrough -> return false).
    /// - Character transformations delete only the changed suffix and commit new text in-place.
    async fn process_key_event(
        &mut self,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
        keyval: u32,
        keycode: u32,
        state: u32,
    ) -> bool {
        let (consumed, effects) = self.handle_key_event(keyval, keycode, state);
        self.dispatch_effects(&emitter, effects).await;
        consumed
    }

    async fn set_capabilities(
        &mut self,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
        caps: u32,
    ) {
        super::log::log_info(&format!("set_capabilities: {:#x}", caps));
        self.caps = caps;
        let _ = Self::hide_preedit_text(&emitter).await;
        if (caps & IBUS_CAP_SURROUNDING_TEXT) != 0 {
            let _ = Self::require_surrounding_text(&emitter).await;
        }
    }

    async fn set_surrounding_text(
        &mut self,
        text: zvariant::Value<'_>,
        cursor_pos: u32,
        anchor_pos: u32,
    ) {
        if let Some(extracted) = extract_ibus_text(&text) {
            self.surrounding_text = extracted;
            self.surrounding_cursor = cursor_pos;
            self.surrounding_anchor = anchor_pos;
            self.surrounding_valid = true;
        }
        super::log::log_info(&format!(
            "set_surrounding_text: cursor_pos={}, anchor_pos={}, valid={}",
            cursor_pos, anchor_pos, self.surrounding_valid
        ));
    }

    async fn focus_in(&mut self, #[zbus(signal_emitter)] emitter: SignalEmitter<'_>) {
        self.cancel_pending_effects();
        super::log::log_info("focus_in");
        self.client_name.clear();
        self.reset_context();
        self.surrounding_valid = false;
        let _ = Self::hide_preedit_text(&emitter).await;
        if (self.caps & IBUS_CAP_SURROUNDING_TEXT) != 0 {
            let _ = Self::require_surrounding_text(&emitter).await;
        }
    }

    async fn focus_in_id(
        &mut self,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
        object_path: &str,
        client: &str,
    ) {
        self.cancel_pending_effects();
        super::log::log_info(&format!(
            "focus_in_id: object_path='{}', client='{}'",
            object_path, client
        ));
        self.client_name = client.to_string();
        self.reset_context();
        self.surrounding_valid = false;
        let _ = Self::hide_preedit_text(&emitter).await;
        if (self.caps & IBUS_CAP_SURROUNDING_TEXT) != 0 {
            let _ = Self::require_surrounding_text(&emitter).await;
        }
    }

    async fn focus_out(&mut self, #[zbus(signal_emitter)] emitter: SignalEmitter<'_>) {
        self.cancel_pending_effects();
        super::log::log_info("focus_out");
        self.reset_context();
        self.surrounding_valid = false;
        let _ = Self::hide_preedit_text(&emitter).await;
    }

    async fn focus_out_id(
        &mut self,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
        object_path: &str,
    ) {
        self.cancel_pending_effects();
        super::log::log_info(&format!("focus_out_id: object_path='{}'", object_path));
        self.reset_context();
        self.surrounding_valid = false;
        let _ = Self::hide_preedit_text(&emitter).await;
    }

    async fn reset(&mut self, #[zbus(signal_emitter)] emitter: SignalEmitter<'_>) {
        super::log::log_info("reset");
        self.reset_context();
        let _ = Self::hide_preedit_text(&emitter).await;
    }

    async fn enable(&mut self, #[zbus(signal_emitter)] emitter: SignalEmitter<'_>) {
        super::log::log_info("enable");
        self.enabled = true;
        self.reset_context();
        let _ = Self::hide_preedit_text(&emitter).await;
        if (self.caps & IBUS_CAP_SURROUNDING_TEXT) != 0 {
            let _ = Self::require_surrounding_text(&emitter).await;
        }
    }

    async fn disable(&mut self, #[zbus(signal_emitter)] emitter: SignalEmitter<'_>) {
        super::log::log_info("disable");
        self.enabled = false;
        self.reset_context();
        let _ = Self::hide_preedit_text(&emitter).await;
    }

    async fn set_cursor_location(&mut self, x: i32, y: i32, w: i32, h: i32) {
        super::log::log_info(&format!(
            "set_cursor_location: x={}, y={}, w={}, h={}",
            x, y, w, h
        ));
    }

    async fn property_activate(&mut self, prop_name: &str, prop_state: u32) {
        super::log::log_info(&format!(
            "property_activate: prop_name='{}', prop_state={}",
            prop_name, prop_state
        ));
    }

    // Signals emitted by the Engine to IBus InputContext
    #[zbus(signal)]
    async fn commit_text(emitter: &SignalEmitter<'_>, text: zvariant::Value<'_>) -> Result<()>;

    #[zbus(signal)]
    async fn update_preedit_text(
        emitter: &SignalEmitter<'_>,
        text: zvariant::Value<'_>,
        cursor_pos: u32,
        visible: bool,
    ) -> Result<()>;

    #[zbus(signal)]
    async fn update_preedit_text_with_mode(
        emitter: &SignalEmitter<'_>,
        text: zvariant::Value<'_>,
        cursor_pos: u32,
        visible: bool,
        mode: u32,
    ) -> Result<()>;

    #[zbus(signal)]
    async fn show_preedit_text(emitter: &SignalEmitter<'_>) -> Result<()>;

    #[zbus(signal)]
    async fn hide_preedit_text(emitter: &SignalEmitter<'_>) -> Result<()>;

    #[zbus(signal)]
    async fn update_auxiliary_text(
        emitter: &SignalEmitter<'_>,
        text: zvariant::Value<'_>,
        visible: bool,
    ) -> Result<()>;

    #[zbus(signal)]
    async fn hide_auxiliary_text(emitter: &SignalEmitter<'_>) -> Result<()>;

    #[zbus(signal)]
    async fn delete_surrounding_text(
        emitter: &SignalEmitter<'_>,
        offset_from_cursor: i32,
        nchars: u32,
    ) -> Result<()>;

    #[zbus(signal)]
    async fn forward_key_event(
        emitter: &SignalEmitter<'_>,
        keyval: u32,
        keycode: u32,
        state: u32,
    ) -> Result<()>;

    #[zbus(signal)]
    async fn require_surrounding_text(emitter: &SignalEmitter<'_>) -> Result<()>;
}
