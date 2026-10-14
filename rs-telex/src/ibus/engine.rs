use std::time::{Duration, Instant};

use crate::agent::TypingAgent;
use crate::ibus::types::*;
use crate::telex::{TelexAction, TelexBuffer, make_minimal_replace};
use crate::unicode::Tone;
use zbus::object_server::SignalEmitter;
use zbus::{Result, interface};

const FAKE_BACKSPACE_TIMEOUT: Duration = Duration::from_millis(150);
const MAX_CONTEXT_WORDS: usize = 16;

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
    SurroundingText,
    ForwardKeyEvent,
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
    pub pending_fake_backspaces: usize,
    pub last_fake_backspace_time: Option<Instant>,
    pub backspace_delay_ms: u64,
    pub agent: TypingAgent,
    pub context_words: Vec<String>,
    pub agent_enabled: bool,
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

        let agent_enabled = !matches!(
            std::env::var("RS_TELEX_AGENT")
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase()
                .as_str(),
            "0" | "false" | "off" | "no"
        );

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
            pending_fake_backspaces: 0,
            last_fake_backspace_time: None,
            backspace_delay_ms,
            agent: TypingAgent::new(),
            context_words: Vec::new(),
            agent_enabled,
        }
    }

    pub fn reset_state(&mut self) {
        self.buffer.reset();
        self.undo_history = None;
        self.pending_fake_backspaces = 0;
        self.last_fake_backspace_time = None;
        self.ctrl_shift_armed = false;
    }

    pub fn reset_context(&mut self) {
        self.reset_state();
        self.context_words.clear();
        self.agent.clear();
    }

    pub fn push_completed_word(&mut self, word: &str) {
        let trimmed = word.trim();
        if trimmed.is_empty() {
            return;
        }
        if self.context_words.len() >= MAX_CONTEXT_WORDS {
            self.context_words.remove(0);
        }
        self.context_words.push(trimmed.to_string());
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
    }

    /// Determines whether `DeleteSurroundingText` should be used for in-place character replacement.
    ///
    /// On Wayland (`zwp_text_input_v3` / GNOME 50), `DeleteSurroundingText` is the native atomic
    /// protocol and must be used consistently across all keystrokes whenever `IBUS_CAP_SURROUNDING_TEXT`
    /// is advertised, without relying on asynchronous `SetSurroundingText` round-trips or UTF-8 byte offsets.
    pub fn can_use_surrounding_text(&self, _prev_composed: &str, _backspaces: usize) -> bool {
        if (self.caps & IBUS_CAP_SURROUNDING_TEXT) == 0 {
            return false;
        }

        match self.commit_strategy {
            CommitStrategy::ForwardKeyEvent => false,
            CommitStrategy::SurroundingText => true,
            CommitStrategy::Auto => !self.is_terminal_client(),
        }
    }

    /// Refreshes the AI Agent suggestion bar (using `UpdateAuxiliaryText` — Zero-Preedit, no underline).
    async fn refresh_agent_auxiliary(&mut self, emitter: &SignalEmitter<'_>) {
        if !self.agent_enabled || self.context_words.is_empty() {
            let _ = Self::hide_auxiliary_text(emitter).await;
            return;
        }
        let context_sentence = self.context_words.join(" ");
        if let Some(suggestion) = self.agent.analyze_context(&context_sentence)
            && !suggestion.is_empty()
        {
            let aux_str = suggestion.format_auxiliary_bar();
            let text_val = make_ibus_text(&aux_str);
            let _ = Self::update_auxiliary_text(emitter, text_val, true).await;
        } else {
            let _ = Self::hide_auxiliary_text(emitter).await;
        }
    }

    /// Executes an in-place character replacement without preedit underline.
    async fn execute_replace(
        &mut self,
        emitter: &SignalEmitter<'_>,
        prev_composed: &str,
        backspaces: usize,
        new_text: &str,
    ) {
        if backspaces == 0 {
            if !new_text.is_empty() {
                let text_val = make_ibus_text(new_text);
                let _ = Self::commit_text(emitter, text_val).await;
            }
            return;
        }

        if self.can_use_surrounding_text(prev_composed, backspaces) {
            super::log::log_info(&format!(
                "Executing Replace via SurroundingText: backspaces={}, new_text='{}'",
                backspaces, new_text
            ));
            let offset = -(backspaces as i32);
            let _ = Self::delete_surrounding_text(emitter, offset, backspaces as u32).await;
            if !new_text.is_empty() {
                let text_val = make_ibus_text(new_text);
                let _ = Self::commit_text(emitter, text_val).await;
            }
        } else {
            super::log::log_info(&format!(
                "Executing Replace via ForwardKeyEvent(BackSpace): backspaces={}, new_text='{}', client='{}'",
                backspaces, new_text, self.client_name
            ));
            self.pending_fake_backspaces += backspaces;
            self.last_fake_backspace_time = Some(Instant::now());

            for _ in 0..backspaces {
                let _ = Self::forward_key_event(
                    emitter,
                    IBUS_KEY_BACKSPACE,
                    IBUS_KEYCODE_BACKSPACE,
                    0,
                )
                .await;
                let _ = Self::forward_key_event(
                    emitter,
                    IBUS_KEY_BACKSPACE,
                    IBUS_KEYCODE_BACKSPACE,
                    IBUS_RELEASE_MASK,
                )
                .await;
            }

            if !new_text.is_empty() {
                // Dispatch CommitText on a detached thread AFTER process_key_event returns `true`
                // so the client application unblocks and processes the forwarded BackSpace events first.
                let owned_emitter = emitter.to_owned();
                let text_to_commit = new_text.to_string();
                let delay = (self.backspace_delay_ms + (backspaces as u64) * 2).min(15);
                std::thread::spawn(move || {
                    if delay > 0 {
                        std::thread::sleep(Duration::from_millis(delay));
                    }
                    let text_val = make_ibus_text(&text_to_commit);
                    let _ = zbus::block_on(async move {
                        Self::commit_text(&owned_emitter, text_val).await
                    });
                });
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
        _keycode: u32,
        state: u32,
    ) -> bool {
        let is_release = (state & IBUS_RELEASE_MASK) != 0;
        let has_ctrl = (state & IBUS_CONTROL_MASK) != 0;
        let has_shift = (state & IBUS_SHIFT_MASK) != 0;
        let has_alt = (state & IBUS_MOD1_MASK) != 0;
        let has_super = (state & IBUS_SUPER_MASK) != 0;

        let is_ctrl_or_shift_key = matches!(
            keyval,
            IBUS_KEY_SHIFT_L | IBUS_KEY_SHIFT_R | IBUS_KEY_CONTROL_L | IBUS_KEY_CONTROL_R
        );

        // 1. Handle Ctrl + Shift mode toggle on key release (so IDE shortcuts like Ctrl+Shift+P/F/C/V are never hijacked)
        if is_release {
            if is_ctrl_or_shift_key && self.ctrl_shift_armed {
                self.ctrl_shift_armed = false;
                self.enabled = !self.enabled;
                self.reset_context();
                let _ = Self::hide_auxiliary_text(&emitter).await;
                super::log::log_info(&format!(
                    "Mode toggled via Ctrl+Shift release: enabled={}",
                    self.enabled
                ));
            }
            return false;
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
            return false;
        } else {
            self.ctrl_shift_armed = false;
        }

        // 3. Ignore other bare modifier key events (Alt, Super, CapsLock, AltGr...)
        if is_modifier_key(keyval) {
            return false;
        }

        // 4. Filter out synthetic BackSpace events looped back from our own ForwardKeyEvent(BackSpace)
        if keyval == IBUS_KEY_BACKSPACE {
            if self.pending_fake_backspaces > 0 {
                if let Some(last_time) = self.last_fake_backspace_time
                    && last_time.elapsed() < FAKE_BACKSPACE_TIMEOUT
                {
                    self.pending_fake_backspaces -= 1;
                    return false;
                }
                self.pending_fake_backspaces = 0;
                self.last_fake_backspace_time = None;
            }
        } else {
            self.pending_fake_backspaces = 0;
            self.last_fake_backspace_time = None;
        }

        super::log::log_info(&format!(
            "process_key_event: keyval={:#x}, state={:#x}, enabled={}",
            keyval, state, self.enabled
        ));

        // 5. Quick Mode Toggle via Alt + Z
        if has_alt && !has_ctrl && !has_super && (keyval == 'z' as u32 || keyval == 'Z' as u32) {
            self.enabled = !self.enabled;
            self.reset_context();
            let _ = Self::hide_auxiliary_text(&emitter).await;
            super::log::log_info(&format!("Mode toggled via Alt+Z: enabled={}", self.enabled));
            return true;
        }

        // 6. Escape key: hide AI suggestion bar if visible, or toggle temporary English / reset buffer
        if keyval == IBUS_KEY_ESCAPE {
            self.agent.clear();
            let _ = Self::hide_auxiliary_text(&emitter).await;
            if !self.buffer.is_empty() {
                self.reset_state();
                self.temporary_english = false;
                return false;
            }
            self.temporary_english = !self.temporary_english;
            return false;
        }

        // 7. If disabled (EN mode) or temporary English, pass-through ALL keys immediately
        if !self.enabled || self.temporary_english {
            if !self.buffer.is_empty() {
                self.reset_state();
            }
            return false;
        }

        // 8. AI Agent & System shortcuts (IDE-safe home-row shortcuts: Ctrl+;, Ctrl+', Alt+[ ] \, Ctrl+Z)
        if has_ctrl || has_alt || has_super {
            // 8a. Ctrl + ; (semicolon on home row): Accept AI Agent spell correction in-place
            // (100% conflict-free with VS Code `Ctrl+.` Quick Fix and JetBrains shortcuts)
            if self.agent_enabled
                && has_ctrl
                && !has_shift
                && !has_alt
                && !has_super
                && keyval == ';' as u32
                && self.buffer.is_empty()
                && let Some(suggestion) = self.agent.get_latest_suggestion()
                && let Some(corr) = suggestion.spell_correction
            {
                let backspaces = corr.original.chars().count() + 1;
                let replacement = format!("{} ", corr.corrected);
                self.execute_replace(&emitter, &corr.original, backspaces, &replacement)
                    .await;

                for _ in 0..corr.replace_word_count.min(self.context_words.len()) {
                    self.context_words.pop();
                }
                for w in corr.corrected.split_whitespace() {
                    self.push_completed_word(w);
                }
                self.refresh_agent_auxiliary(&emitter).await;
                return true;
            }

            // 8b. Ctrl + ' (apostrophe on home row) for top prediction #1,
            // or Alt + [ / Alt + ] / Alt + \ for predictions 1, 2, 3
            // (100% conflict-free with JetBrains/VS Code/Browser `Alt+1..3` tool windows & tabs)
            let predicted_idx = if has_ctrl
                && !has_shift
                && !has_alt
                && !has_super
                && keyval == '\'' as u32
            {
                Some(0usize)
            } else if has_alt && !has_ctrl && !has_shift && !has_super {
                match keyval {
                    0x5b => Some(0usize), // '[' -> prediction #1
                    0x5d => Some(1usize), // ']' -> prediction #2
                    0x5c => Some(2usize), // '\' -> prediction #3
                    _ => None,
                }
            } else {
                None
            };

            if self.agent_enabled
                && self.buffer.is_empty()
                && let Some(idx) = predicted_idx
                && let Some(suggestion) = self.agent.get_latest_suggestion()
                && let Some(chosen_word) = suggestion.next_words.get(idx).cloned()
            {
                let to_commit = format!("{} ", chosen_word);
                let text_val = make_ibus_text(&to_commit);
                let _ = Self::commit_text(&emitter, text_val).await;
                for w in chosen_word.split_whitespace() {
                    self.push_completed_word(w);
                }
                self.refresh_agent_auxiliary(&emitter).await;
                return true;
            }

            // 8c. Ctrl+Z word undo: ONLY active while currently typing a transformed Vietnamese word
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
                if let TelexAction::Replace {
                    backspaces,
                    new_text,
                } = make_minimal_replace(&prev_composed, &raw_restored)
                {
                    self.execute_replace(&emitter, &prev_composed, backspaces, &new_text)
                        .await;
                    self.buffer.composed = raw_restored;
                    self.buffer.current_tone = Tone::None;
                    self.buffer.is_english = true;
                    self.undo_history = None;
                    return true;
                }
            }
            self.reset_state();
            let _ = Self::hide_auxiliary_text(&emitter).await;
            return false;
        }

        // 9. Word delimiters and navigation keys
        match keyval {
            IBUS_KEY_BACKSPACE => {
                if !self.buffer.is_empty() {
                    self.buffer.pop_char();
                    if self.buffer.is_empty() {
                        self.undo_history = None;
                    }
                } else {
                    self.agent.clear();
                    let _ = Self::hide_auxiliary_text(&emitter).await;
                }
                return false;
            }
            IBUS_KEY_SPACE => {
                if !self.buffer.composed.is_empty() {
                    let completed = self.buffer.composed.clone();
                    self.push_completed_word(&completed);
                }
                self.reset_state();
                self.temporary_english = false;
                self.refresh_agent_auxiliary(&emitter).await;
                return false;
            }
            IBUS_KEY_RETURN
            | IBUS_KEY_TAB
            | IBUS_KEY_LEFT
            | IBUS_KEY_RIGHT
            | IBUS_KEY_UP
            | IBUS_KEY_DOWN
            | IBUS_KEY_DELETE
            | 0xff50..=0xff6b // Home, End, PageUp, PageDown, Insert
            | 0xff8d // KP_Enter
            | 0xffbe..=0xffcb => { // F1..F12
                self.reset_context();
                self.temporary_english = false;
                let _ = Self::hide_auxiliary_text(&emitter).await;
                return false;
            }
            _ => {}
        }

        // 10. Extract printable character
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
                self.reset_state();
                return false;
            }
        };

        // 11. Non-alphabetic characters (punctuation, symbols, digits), preserving '_' for snake_case identifiers
        if !ch.is_alphabetic() && ch != '_' {
            if matches!(ch, '.' | ',' | '!' | '?' | ';' | ':') {
                self.reset_context();
            } else {
                self.reset_state();
            }
            let _ = Self::hide_auxiliary_text(&emitter).await;
            return false;
        }

        // Hide previous word's suggestion bar once the user starts typing the next word
        if self.buffer.is_empty() {
            let _ = Self::hide_auxiliary_text(&emitter).await;
        }

        // 12. Process character with TelexBuffer
        let prev_composed = self.buffer.composed.clone();
        let action = self.buffer.process_char(ch);
        super::log::log_info(&format!(
            "Telex action: {:?}, raw='{}', composed='{}'",
            action, self.buffer.raw, self.buffer.composed
        ));

        match action {
            TelexAction::PassThrough('\0') => {
                // Swallow invalid tone key after initial consonant cluster (e.g., "chf", "nghx")
                // so screen text and internal buffer remain 100% synchronized.
                true
            }
            TelexAction::PassThrough(_) => {
                // Character appears on screen IMMEDIATELY via native key event
                false
            }
            TelexAction::Replace {
                backspaces,
                new_text,
            } => {
                // Fast path: if 0 backspaces and new_text is just the typed key itself, let it pass through
                if backspaces == 0 && new_text.len() == ch.len_utf8() && new_text.starts_with(ch) {
                    return false;
                }

                self.execute_replace(&emitter, &prev_composed, backspaces, &new_text)
                    .await;

                self.undo_history = Some((
                    self.buffer.composed.chars().count(),
                    self.buffer.raw.clone(),
                    self.buffer.composed.clone(),
                ));
                true
            }
        }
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
        super::log::log_info("focus_in");
        self.reset_context();
        self.surrounding_valid = false;
        let _ = Self::hide_preedit_text(&emitter).await;
        let _ = Self::hide_auxiliary_text(&emitter).await;
        let _ = Self::require_surrounding_text(&emitter).await;
    }

    async fn focus_in_id(
        &mut self,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
        object_path: &str,
        client: &str,
    ) {
        super::log::log_info(&format!(
            "focus_in_id: object_path='{}', client='{}'",
            object_path, client
        ));
        self.client_name = client.to_string();
        self.reset_context();
        self.surrounding_valid = false;
        let _ = Self::hide_preedit_text(&emitter).await;
        let _ = Self::hide_auxiliary_text(&emitter).await;
        let _ = Self::require_surrounding_text(&emitter).await;
    }

    async fn focus_out(&mut self) {
        super::log::log_info("focus_out");
        self.reset_context();
        self.surrounding_valid = false;
    }

    async fn focus_out_id(&mut self, object_path: &str) {
        super::log::log_info(&format!("focus_out_id: object_path='{}'", object_path));
        self.reset_context();
        self.surrounding_valid = false;
    }

    async fn reset(&mut self, #[zbus(signal_emitter)] emitter: SignalEmitter<'_>) {
        super::log::log_info("reset");
        self.reset_context();
        let _ = Self::hide_preedit_text(&emitter).await;
        let _ = Self::hide_auxiliary_text(&emitter).await;
    }

    async fn enable(&mut self, #[zbus(signal_emitter)] emitter: SignalEmitter<'_>) {
        super::log::log_info("enable");
        self.enabled = true;
        self.reset_context();
        let _ = Self::hide_preedit_text(&emitter).await;
        let _ = Self::hide_auxiliary_text(&emitter).await;
        let _ = Self::require_surrounding_text(&emitter).await;
    }

    async fn disable(&mut self, #[zbus(signal_emitter)] emitter: SignalEmitter<'_>) {
        super::log::log_info("disable");
        self.enabled = false;
        self.reset_context();
        let _ = Self::hide_preedit_text(&emitter).await;
        let _ = Self::hide_auxiliary_text(&emitter).await;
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
