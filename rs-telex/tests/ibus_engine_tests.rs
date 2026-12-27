use rs_telex::ibus::engine::{CommitStrategy, EngineEffect, IBusEngineService};
use rs_telex::ibus::types::*;

/// Simulates typing a sequence of key events against `IBusEngineService`
/// and returns the resulting screen text.
fn simulate_typing(engine: &mut IBusEngineService, input: &str) -> String {
    let mut screen = String::new();
    for ch in input.chars() {
        let keyval = ch as u32;
        let state = if ch.is_uppercase() {
            IBUS_SHIFT_MASK
        } else {
            0
        };
        let (consumed, effects) = engine.handle_key_event(keyval, 0, state);
        apply_effects(&mut screen, effects);
        if !consumed {
            screen.push(ch);
        }
    }
    screen
}

fn apply_effects(screen: &mut String, effects: Vec<EngineEffect>) {
    for effect in effects {
        match effect {
            EngineEffect::DeleteSurroundingText { nchars, .. } => {
                for _ in 0..nchars {
                    screen.pop();
                }
            }
            EngineEffect::CommitText(text) => {
                screen.push_str(&text);
            }
            EngineEffect::UpdatePreeditText(_) | EngineEffect::HidePreeditText => {}
            EngineEffect::ForwardKeyEvent { keyval, state, .. } => {
                if keyval == IBUS_KEY_BACKSPACE && (state & IBUS_RELEASE_MASK) == 0 {
                    screen.pop();
                }
            }
        }
    }
}

fn new_surrounding_engine() -> IBusEngineService {
    let mut engine = IBusEngineService::new();
    engine.caps = IBUS_CAP_SURROUNDING_TEXT;
    engine.commit_strategy = CommitStrategy::SurroundingText;
    engine
}

#[test]
fn test_key_release_ignored_for_normal_keys() {
    let mut engine = new_surrounding_engine();
    let (consumed, effects) = engine.handle_key_event('a' as u32, 0, IBUS_RELEASE_MASK);
    assert!(!consumed);
    assert!(effects.is_empty());
    assert!(engine.buffer.is_empty());
}

#[test]
fn test_forwarded_ignored_mask_passes_through_immediately() {
    let mut engine = new_surrounding_engine();
    let _ = simulate_typing(&mut engine, "cha");
    let composed_before = engine.buffer.composed.clone();

    // Events with IBUS_IGNORED_MASK / IBUS_FORWARD_MASK must never be re-processed
    let (consumed, effects) = engine.handle_key_event(IBUS_KEY_BACKSPACE, 0, IBUS_IGNORED_MASK);
    assert!(!consumed);
    assert!(effects.is_empty());
    assert_eq!(engine.buffer.composed, composed_before);

    let (consumed2, effects2) = engine.handle_key_event('f' as u32, 0, IBUS_FORWARD_MASK);
    assert!(!consumed2);
    assert!(effects2.is_empty());
    assert_eq!(engine.buffer.composed, composed_before);
}

#[test]
fn test_numlock_mod2_mask_does_not_block_typing() {
    let mut engine = new_surrounding_engine();
    let mut screen = String::new();
    for ch in "chaof".chars() {
        let (consumed, effects) = engine.handle_key_event(ch as u32, 0, IBUS_MOD2_MASK);
        apply_effects(&mut screen, effects);
        if !consumed {
            screen.push(ch);
        }
    }
    assert_eq!(screen, "chào");
}

#[test]
fn test_terminal_clients_use_forward_key_event_and_type_cleanly() {
    let terminals = [
        "gnome-terminal-server",
        "vte",
        "org.gnome.Ptyxis",
        "alacritty",
        "kitty",
        "wezterm",
        "ghostty",
        "konsole",
        "xfce4-terminal",
        "foot",
        "xterm",
        "xim",
    ];

    for term in terminals {
        let mut engine = IBusEngineService::new();
        engine.caps = IBUS_CAP_SURROUNDING_TEXT;
        engine.commit_strategy = CommitStrategy::Auto;
        engine.client_name = term.to_string();

        assert!(
            engine.is_terminal_client(),
            "client '{term}' must be detected as terminal"
        );
        assert!(
            !engine.can_use_surrounding_text("chao", 2),
            "terminal '{term}' must not use DeleteSurroundingText"
        );

        let screen = simulate_typing(&mut engine, "xin chaof");
        assert_eq!(screen, "xin chào", "typing failed on terminal '{term}'");
    }
}

#[test]
fn test_ctrl_shift_toggle_on_release_and_not_hijacked_by_shortcut() {
    let mut engine = new_surrounding_engine();
    assert!(engine.enabled);

    // Press Ctrl, then Shift -> armed
    let (c1, _) = engine.handle_key_event(IBUS_KEY_CONTROL_L, 0, 0);
    let (c2, _) = engine.handle_key_event(IBUS_KEY_SHIFT_L, 0, IBUS_CONTROL_MASK);
    assert!(!c1 && !c2);
    assert!(engine.ctrl_shift_armed);

    // Release Shift -> toggles enabled to false
    let (c3, _) = engine.handle_key_event(
        IBUS_KEY_SHIFT_L,
        0,
        IBUS_CONTROL_MASK | IBUS_RELEASE_MASK,
    );
    assert!(!c3);
    assert!(!engine.enabled);
    assert!(!engine.ctrl_shift_armed);

    // Ctrl+Shift+P must NOT toggle enabled
    engine.handle_key_event(IBUS_KEY_CONTROL_L, 0, 0);
    engine.handle_key_event(IBUS_KEY_SHIFT_L, 0, IBUS_CONTROL_MASK);
    assert!(engine.ctrl_shift_armed);
    let (c4, _) = engine.handle_key_event('P' as u32, 0, IBUS_CONTROL_MASK | IBUS_SHIFT_MASK);
    assert!(!c4);
    assert!(!engine.ctrl_shift_armed);
    engine.handle_key_event(
        IBUS_KEY_SHIFT_L,
        0,
        IBUS_CONTROL_MASK | IBUS_RELEASE_MASK,
    );
    assert!(!engine.enabled, "Ctrl+Shift+P must not toggle mode");
}

#[test]
fn test_alt_z_toggles_enabled_and_resets_context() {
    let mut engine = new_surrounding_engine();
    let _ = simulate_typing(&mut engine, "chaof");
    assert!(!engine.buffer.is_empty());

    let (consumed, _) = engine.handle_key_event('z' as u32, 0, IBUS_MOD1_MASK);
    assert!(consumed);
    assert!(!engine.enabled);
    assert!(engine.buffer.is_empty());
    assert!(!engine.temporary_english);

    // Alt+Z again re-enables
    let (consumed2, _) = engine.handle_key_event('Z' as u32, 0, IBUS_MOD1_MASK | IBUS_SHIFT_MASK);
    assert!(consumed2);
    assert!(engine.enabled);
}

#[test]
fn test_ctrl_alt_super_mod4_shortcuts_reset_and_passthrough() {
    let mut engine = new_surrounding_engine();

    for mask in [
        IBUS_CONTROL_MASK,
        IBUS_MOD1_MASK,
        IBUS_SUPER_MASK,
        IBUS_MOD4_MASK,
        IBUS_META_MASK,
    ] {
        let _ = simulate_typing(&mut engine, "cha");
        assert!(!engine.buffer.is_empty());
        let (consumed, _) = engine.handle_key_event('c' as u32, 0, mask);
        assert!(!consumed, "shortcut with mask {mask:#x} must pass through");
        assert!(engine.buffer.is_empty());
    }
}

#[test]
fn test_escape_lifecycle_and_temporary_english_exit_on_word_boundary() {
    let mut engine = new_surrounding_engine();

    // 1. Escape with non-empty buffer clears buffer without entering temporary_english
    let _ = simulate_typing(&mut engine, "cha");
    assert!(!engine.buffer.is_empty());
    let (consumed, _) = engine.handle_key_event(IBUS_KEY_ESCAPE, 0, 0);
    assert!(!consumed);
    assert!(engine.buffer.is_empty());
    assert!(!engine.temporary_english);

    // 2. Escape with empty buffer enters temporary_english
    let (consumed, _) = engine.handle_key_event(IBUS_KEY_ESCAPE, 0, 0);
    assert!(!consumed);
    assert!(engine.temporary_english);

    // Typing while in temporary_english passes through raw keys
    let out = simulate_typing(&mut engine, "chaof");
    assert_eq!(out, "chaof");
    assert!(engine.temporary_english);

    // Pressing Space exits temporary_english so next word is Vietnamese again
    let (consumed_sp, _) = engine.handle_key_event(IBUS_KEY_SPACE, 0, 0);
    assert!(!consumed_sp);
    assert!(!engine.temporary_english);

    let out2 = simulate_typing(&mut engine, "chaof");
    assert_eq!(out2, "chào");

    // 3. Escape with Ctrl/Alt/Super must NOT toggle temporary_english
    engine.reset_context();
    let (c_esc, _) = engine.handle_key_event(IBUS_KEY_ESCAPE, 0, IBUS_CONTROL_MASK);
    assert!(!c_esc);
    assert!(!engine.temporary_english);

    // 4. Escape when engine is disabled must NOT toggle temporary_english
    engine.enabled = false;
    let (d_esc, _) = engine.handle_key_event(IBUS_KEY_ESCAPE, 0, 0);
    assert!(!d_esc);
    assert!(!engine.temporary_english);
}

#[test]
fn test_capslock_and_shift_case_handling() {
    let mut engine = new_surrounding_engine();
    let mut screen = String::new();
    for ch in "CHAOF".chars() {
        let (consumed, effects) = engine.handle_key_event(ch as u32, 0, IBUS_LOCK_MASK);
        apply_effects(&mut screen, effects);
        if !consumed {
            screen.push(ch);
        }
    }
    assert_eq!(screen, "CHÀO");

    engine.reset_context();
    screen.clear();
    for ch in "chaof".chars() {
        let (consumed, effects) =
            engine.handle_key_event(ch as u32, 0, IBUS_LOCK_MASK | IBUS_SHIFT_MASK);
        apply_effects(&mut screen, effects);
        if !consumed {
            screen.push(ch);
        }
    }
    assert_eq!(screen, "chào");
}

#[test]
fn test_numpad_and_navigation_keys_reset_state_and_context() {
    let mut engine = new_surrounding_engine();

    let nav_keys = [
        IBUS_KEY_RETURN,
        IBUS_KEY_KP_ENTER,
        IBUS_KEY_TAB,
        IBUS_KEY_KP_TAB,
        IBUS_KEY_ISO_LEFT_TAB,
        IBUS_KEY_LEFT,
        IBUS_KEY_RIGHT,
        IBUS_KEY_UP,
        IBUS_KEY_DOWN,
        IBUS_KEY_DELETE,
        0xff50, // Home
        0xff57, // End
        0xff55, // PageUp
        0xff56, // PageDown
        IBUS_KEY_KP_HOME,
        IBUS_KEY_KP_DELETE,
        0xffbe, // F1
    ];

    for key in nav_keys {
        let _ = simulate_typing(&mut engine, "xin chaof");
        assert!(!engine.buffer.is_empty());
        let (consumed, _) = engine.handle_key_event(key, 0, 0);
        assert!(!consumed, "nav key {key:#x} must pass through");
        assert!(engine.buffer.is_empty());
    }

    for kp_key in [
        IBUS_KEY_KP_0,
        IBUS_KEY_KP_9,
        IBUS_KEY_KP_MULTIPLY,
        IBUS_KEY_KP_DIVIDE,
        IBUS_KEY_KP_EQUAL,
    ] {
        let _ = simulate_typing(&mut engine, "cha");
        let (consumed, _) = engine.handle_key_event(kp_key, 0, 0);
        assert!(!consumed);
        assert!(engine.buffer.is_empty());
    }
}

#[test]
fn test_backspace_non_empty_last_char_and_empty_buffer() {
    let mut engine = new_surrounding_engine();
    let mut screen = simulate_typing(&mut engine, "chaof");
    assert_eq!(screen, "chào");
    assert_eq!(engine.buffer.composed, "chào");

    let (consumed, _) = engine.handle_key_event(IBUS_KEY_BACKSPACE, 0, 0);
    assert!(!consumed);
    screen.pop();
    assert_eq!(screen, "chà");
    assert_eq!(engine.buffer.composed, "chà");

    for _ in 0..3 {
        let (c, _) = engine.handle_key_event(IBUS_KEY_BACKSPACE, 0, 0);
        assert!(!c);
        screen.pop();
    }
    assert!(engine.buffer.is_empty());
    assert!(engine.undo_history.is_none());

    // Backspace when buffer is already empty passes through cleanly
    let (c_empty, effects) = engine.handle_key_event(IBUS_KEY_BACKSPACE, 0, 0);
    assert!(!c_empty);
    assert!(effects.is_empty());
}

#[test]
fn test_physical_backspace_is_not_swallowed_after_forward_key_replacement() {
    let mut engine = IBusEngineService::new();
    engine.commit_strategy = CommitStrategy::ForwardKeyEvent;

    let _ = simulate_typing(&mut engine, "chao");
    let (consumed, effects) = engine.handle_key_event('f' as u32, 0, 0);
    assert!(consumed);
    assert!(effects.iter().any(|e| matches!(
        e,
        EngineEffect::CommitText(text) if text == "ào"
    )));

    let (consumed, _) = engine.handle_key_event(IBUS_KEY_BACKSPACE, 0, 0);
    assert!(!consumed);
    assert_eq!(engine.buffer.composed, "chà");
}

#[test]
fn test_surrounding_delete_requires_matching_text_at_collapsed_cursor() {
    let mut engine = new_surrounding_engine();
    engine.surrounding_text = "lo!".to_string();
    engine.surrounding_cursor = 3;
    engine.surrounding_anchor = 3;
    engine.surrounding_valid = true;
    assert!(!engine.can_use_surrounding_text("lo", 2));

    engine.surrounding_text = "lo".to_string();
    engine.surrounding_cursor = 2;
    engine.surrounding_anchor = 2;
    assert!(engine.can_use_surrounding_text("lo", 2));

    engine.surrounding_anchor = 1;
    assert!(!engine.can_use_surrounding_text("lo", 2));
}

#[test]
fn test_ctrl_z_word_undo_and_passthrough_when_untransformed() {
    let mut engine = new_surrounding_engine();
    let mut screen = simulate_typing(&mut engine, "chaof");
    assert_eq!(screen, "chào");

    let (consumed, effects) = engine.handle_key_event('z' as u32, 0, IBUS_CONTROL_MASK);
    assert!(consumed);
    apply_effects(&mut screen, effects);
    assert_eq!(screen, "chaof");
    assert_eq!(engine.buffer.composed, "chaof");
    assert!(engine.buffer.is_english);

    let (consumed2, _) = engine.handle_key_event('z' as u32, 0, IBUS_CONTROL_MASK);
    assert!(!consumed2);
    assert!(engine.buffer.is_empty());
}

#[test]
fn test_ctrl_z_after_backspace_does_not_restore_deleted_character() {
    let mut engine = new_surrounding_engine();
    let mut screen = simulate_typing(&mut engine, "tieengs");
    assert_eq!(screen, "tiếng");

    let (consumed, _effects) = engine.handle_key_event(IBUS_KEY_BACKSPACE, 0, 0);
    assert!(!consumed);
    screen.pop();
    assert_eq!(screen, "tiến");

    let (consumed, effects) = engine.handle_key_event('z' as u32, 0, IBUS_CONTROL_MASK);
    assert!(consumed);
    apply_effects(&mut screen, effects);
    assert_eq!(screen, "tieens");
    assert!(!screen.contains('g'));
}

#[test]
fn test_punctuation_and_snake_case_word_boundaries() {
    let mut engine = new_surrounding_engine();
    let out = simulate_typing(&mut engine, "chaof, banj!");
    assert_eq!(out, "chào, bạn!");
    assert!(engine.buffer.is_empty());

    let out2 = simulate_typing(&mut engine, "my_var_name");
    assert_eq!(out2, "my_var_name");

    let mut url_engine = new_surrounding_engine();
    let url = simulate_typing(&mut url_engine, "www.example.com xin chaof");
    assert_eq!(url, "www.example.com xin chào");

    let mut scheme_engine = new_surrounding_engine();
    let scheme = simulate_typing(&mut scheme_engine, "https://example.com/path?var=foo xin chaof");
    assert_eq!(scheme, "https://example.com/path?var=foo xin chào");
}

#[test]
fn test_stale_surrounding_snapshot_passes_through_current_key_without_deleting_sentinel() {
    let mut engine = new_surrounding_engine();
    let mut screen = simulate_typing(&mut engine, "lo");
    assert_eq!(screen, "lo");
    screen.push('!');
    engine.surrounding_text = "lo!".to_string();
    engine.surrounding_cursor = 3;
    engine.surrounding_anchor = 3;
    engine.surrounding_valid = true;

    let (consumed, effects) = engine.handle_key_event('o' as u32, 0, 0);
    assert!(!consumed);
    assert!(effects.is_empty());
    screen.push('o');
    assert_eq!(screen, "lo!o");
    assert!(engine.buffer.is_empty());
}

#[test]
fn test_temporary_english_preserves_ambiguous_code_tokens_and_case() {
    let mut engine = new_surrounding_engine();
    for token in [
        "var", "char", "ARRAY", "aRrAy", "aray", "ARRAYS", "error", "UTF-8", "pass",
    ] {
        let (consumed, _) = engine.handle_key_event(IBUS_KEY_ESCAPE, 0, 0);
        assert!(!consumed);
        assert!(engine.temporary_english);
        let output = simulate_typing(&mut engine, &format!("{token} "));
        assert_eq!(output, format!("{token} "), "code token changed: {token}");
        assert!(!engine.temporary_english);
    }
}

#[test]
fn test_surrounding_shadow_tracks_own_replacements_until_client_snapshot_arrives() {
    let mut engine = new_surrounding_engine();
    engine.surrounding_text = "muc".to_string();
    engine.surrounding_cursor = 3;
    engine.surrounding_anchor = 3;
    engine.surrounding_valid = true;
    let mut screen = simulate_typing(&mut engine, "muc");

    let (consumed_w, effects_w) = engine.handle_key_event('w' as u32, 0, 0);
    assert!(consumed_w);
    apply_effects(&mut screen, effects_w);
    assert_eq!(engine.surrounding_text, "mưc");

    let (consumed_j, effects_j) = engine.handle_key_event('j' as u32, 0, 0);
    assert!(consumed_j);
    apply_effects(&mut screen, effects_j);
    assert_eq!(screen, "mực");
}

#[test]
fn test_explicit_preedit_mode_prevents_looix_duplication() {
    let mut engine = IBusEngineService::new();
    engine.caps = IBUS_CAP_PREEDIT_TEXT | IBUS_CAP_SURROUNDING_TEXT;
    engine.commit_strategy = CommitStrategy::Preedit;

    assert!(engine.use_preedit());

    let mut committed = String::new();
    let mut preedit = String::new();

    for ch in "loiox ".chars() {
        let (consumed, effects) = engine.handle_key_event(ch as u32, 0, 0);
        for effect in effects {
            match effect {
                EngineEffect::UpdatePreeditText(t) => preedit = t,
                EngineEffect::HidePreeditText => preedit.clear(),
                EngineEffect::CommitText(t) => committed.push_str(&t),
                EngineEffect::ForwardKeyEvent { .. }
                | EngineEffect::DeleteSurroundingText { .. }
                => {
                    panic!("explicit preedit mode must not emit backspace/surrounding effects");
                }
            }
        }
        if !consumed {
            committed.push(ch);
        }
    }
    assert_eq!(committed, "lỗi ");
    assert!(preedit.is_empty());

    // Also test looix + Backspace + Enter + Ctrl+Z in Preedit mode
    for ch in "looix".chars() {
        let (consumed, effects) = engine.handle_key_event(ch as u32, 0, 0);
        assert!(consumed);
        for effect in effects {
            if let EngineEffect::UpdatePreeditText(t) = effect {
                preedit = t;
            }
        }
    }
    assert_eq!(preedit, "lỗi");

    let (c_undo, eff_undo) = engine.handle_key_event('z' as u32, 0, IBUS_CONTROL_MASK);
    assert!(c_undo);
    assert_eq!(eff_undo, vec![EngineEffect::UpdatePreeditText("looix".to_string())]);

    let (c_bs, eff_bs) = engine.handle_key_event(IBUS_KEY_BACKSPACE, 0, 0);
    assert!(c_bs);
    assert_eq!(eff_bs, vec![EngineEffect::UpdatePreeditText("looi".to_string())]);

    let (c_ret, eff_ret) = engine.handle_key_event(IBUS_KEY_RETURN, 0, 0);
    assert!(!c_ret);
    assert_eq!(
        eff_ret,
        vec![
            EngineEffect::HidePreeditText,
            EngineEffect::CommitText("looi".to_string()),
        ]
    );
}

#[test]
fn test_auto_strategy_uses_consistent_surrounding_text_on_gui_clients_for_rapid_replaces() {
    let mut engine = IBusEngineService::new();
    engine.caps = IBUS_CAP_PREEDIT_TEXT | IBUS_CAP_SURROUNDING_TEXT;
    engine.commit_strategy = CommitStrategy::Auto;
    engine.client_name = "".to_string(); // Firefox Wayland often reports empty client_name

    // Auto must NOT hide text in preedit
    assert!(!engine.use_preedit());

    // Type "muc" -> immediate pass-through
    let mut screen = simulate_typing(&mut engine, "muc");
    assert_eq!(screen, "muc");

    // 1st rapid replace ('w' -> "mưc"): uses DeleteSurroundingText
    let (c1, e1) = engine.handle_key_event('w' as u32, 0, 0);
    assert!(c1);
    assert_eq!(
        e1,
        vec![
            EngineEffect::DeleteSurroundingText { offset: -2, nchars: 2 },
            EngineEffect::CommitText("ưc".to_string()),
        ]
    );
    apply_effects(&mut screen, e1);
    assert_eq!(screen, "mưc");

    // 2nd rapid replace ('j' -> "mực") BEFORE SetSurroundingText round-trips:
    // MUST still use DeleteSurroundingText (NOT ForwardKeyEvent, which Firefox Wayland drops -> "mưcực")
    let (c2, e2) = engine.handle_key_event('j' as u32, 0, 0);
    assert!(c2);
    assert_eq!(
        e2,
        vec![
            EngineEffect::DeleteSurroundingText { offset: -2, nchars: 2 },
            EngineEffect::CommitText("ực".to_string()),
        ]
    );
    apply_effects(&mut screen, e2);
    assert_eq!(screen, "mực");
}

/// Simulates typing in Preedit mode and returns `(committed_text, current_preedit)`.
fn simulate_preedit(engine: &mut IBusEngineService, input: &str) -> (String, String) {
    let mut committed = String::new();
    let mut preedit = String::new();
    for ch in input.chars() {
        let state = if ch.is_uppercase() {
            IBUS_SHIFT_MASK
        } else {
            0
        };
        let (consumed, effects) = engine.handle_key_event(ch as u32, 0, state);
        for effect in effects {
            match effect {
                EngineEffect::UpdatePreeditText(t) => preedit = t,
                EngineEffect::HidePreeditText => preedit.clear(),
                EngineEffect::CommitText(t) => committed.push_str(&t),
                EngineEffect::DeleteSurroundingText { .. }
                | EngineEffect::ForwardKeyEvent { .. }
                => {
                    panic!("unexpected non-preedit effect in preedit mode");
                }
            }
        }
        if !consumed {
            committed.push(ch);
        }
    }
    (committed, preedit)
}

#[test]
fn test_preedit_sentences_punctuation_and_digits() {
    let mut engine = IBusEngineService::new();
    engine.caps = IBUS_CAP_PREEDIT_TEXT;
    engine.commit_strategy = CommitStrategy::Preedit;

    let (committed, preedit) =
        simulate_preedit(&mut engine, "Xin chaof, Rust 2026! (v2: 100%, a1) ");
    assert_eq!(committed, "Xin chào, Rust 2026! (v2: 100%, a1) ");
    assert!(preedit.is_empty());

    // All ASCII punctuation characters flush preedit cleanly
    let puncts = ".,;:!?()[]{}/\\-'\"@#$%^&*+=<>";
    for p in puncts.chars() {
        let input = format!("loiox{p}");
        let (c, pe) = simulate_preedit(&mut engine, &input);
        assert_eq!(c, format!("lỗi{p}"), "punctuation '{p}' failed to flush preedit");
        assert!(pe.is_empty());
    }
}

#[test]
fn test_preedit_backspace_char_by_char_then_passthrough() {
    let mut engine = IBusEngineService::new();
    engine.caps = IBUS_CAP_PREEDIT_TEXT;
    engine.commit_strategy = CommitStrategy::Preedit;

    let (_, preedit) = simulate_preedit(&mut engine, "loiox");
    assert_eq!(preedit, "lỗi");

    // 1st Backspace: "lỗi" -> "lỗ"
    let (c1, e1) = engine.handle_key_event(IBUS_KEY_BACKSPACE, 0, 0);
    assert!(c1);
    assert_eq!(e1, vec![EngineEffect::UpdatePreeditText("lỗ".to_string())]);

    // 2nd Backspace: "lỗ" -> "l"
    let (c2, e2) = engine.handle_key_event(IBUS_KEY_BACKSPACE, 0, 0);
    assert!(c2);
    assert_eq!(e2, vec![EngineEffect::UpdatePreeditText("l".to_string())]);

    // 3rd Backspace: "l" -> empty + HidePreeditText
    let (c3, e3) = engine.handle_key_event(IBUS_KEY_BACKSPACE, 0, 0);
    assert!(c3);
    assert_eq!(e3, vec![EngineEffect::HidePreeditText]);
    assert!(engine.buffer.is_empty());

    // 4th Backspace on empty buffer passes through to delete committed text
    let (c4, e4) = engine.handle_key_event(IBUS_KEY_BACKSPACE, 0, 0);
    assert!(!c4);
    assert!(e4.is_empty());
}

#[test]
fn test_preedit_commits_cleanly_on_mode_toggles_and_escape() {
    let mut engine = IBusEngineService::new();
    engine.caps = IBUS_CAP_PREEDIT_TEXT;
    engine.commit_strategy = CommitStrategy::Preedit;

    // Alt+Z with active preedit must commit it before disabling
    let _ = simulate_preedit(&mut engine, "chaof");
    let (consumed, effects) = engine.handle_key_event('z' as u32, 0, IBUS_MOD1_MASK);
    assert!(consumed);
    assert!(!engine.enabled);
    assert_eq!(
        effects,
        vec![
            EngineEffect::HidePreeditText,
            EngineEffect::CommitText("chào".to_string()),
        ]
    );

    // Re-enable and test Ctrl+Shift release with active preedit
    engine.enabled = true;
    let _ = simulate_preedit(&mut engine, "loiox");
    engine.handle_key_event(IBUS_KEY_CONTROL_L, 0, 0);
    engine.handle_key_event(IBUS_KEY_SHIFT_L, 0, IBUS_CONTROL_MASK);
    let (c_rel, eff_rel) = engine.handle_key_event(
        IBUS_KEY_SHIFT_L,
        0,
        IBUS_CONTROL_MASK | IBUS_RELEASE_MASK,
    );
    assert!(!c_rel);
    assert!(!engine.enabled);
    assert_eq!(
        eff_rel,
        vec![
            EngineEffect::HidePreeditText,
            EngineEffect::CommitText("lỗi".to_string()),
        ]
    );

    // Re-enable and test Escape with active preedit
    engine.enabled = true;
    let _ = simulate_preedit(&mut engine, "vieetj");
    let (c_esc, eff_esc) = engine.handle_key_event(IBUS_KEY_ESCAPE, 0, 0);
    assert!(!c_esc);
    assert!(!engine.temporary_english);
    assert_eq!(
        eff_esc,
        vec![
            EngineEffect::HidePreeditText,
            EngineEffect::CommitText("việt".to_string()),
        ]
    );
}

#[test]
fn test_preedit_commits_before_nav_and_ctrl_shortcuts() {
    let mut engine = IBusEngineService::new();
    engine.caps = IBUS_CAP_PREEDIT_TEXT;
    engine.commit_strategy = CommitStrategy::Preedit;

    let keys_and_states = [
        (IBUS_KEY_RETURN, 0),
        (IBUS_KEY_TAB, 0),
        (IBUS_KEY_ISO_LEFT_TAB, IBUS_SHIFT_MASK),
        (IBUS_KEY_LEFT, 0),
        (IBUS_KEY_RIGHT, 0),
        (IBUS_KEY_UP, 0),
        (IBUS_KEY_DOWN, 0),
        (0xff50, 0), // Home
        (0xff57, 0), // End
        (IBUS_KEY_DELETE, 0),
        ('a' as u32, IBUS_CONTROL_MASK),
        ('c' as u32, IBUS_CONTROL_MASK),
        ('v' as u32, IBUS_CONTROL_MASK),
        ('x' as u32, IBUS_CONTROL_MASK),
    ];

    for (keyval, state) in keys_and_states {
        let _ = simulate_preedit(&mut engine, "chaof");
        let (consumed, effects) = engine.handle_key_event(keyval, 0, state);
        assert!(!consumed, "key {keyval:#x} state {state:#x} must pass through");
        assert_eq!(
            effects,
            vec![
                EngineEffect::HidePreeditText,
                EngineEffect::CommitText("chào".to_string()),
            ],
            "key {keyval:#x} must commit active preedit first"
        );
        assert!(engine.buffer.is_empty());
    }
}

#[test]
fn test_fallback_when_preedit_cap_is_absent() {
    let mut engine = IBusEngineService::new();
    engine.commit_strategy = CommitStrategy::Auto;

    // 1. Only IBUS_CAP_SURROUNDING_TEXT on GUI client with valid surrounding -> SurroundingText
    engine.caps = IBUS_CAP_SURROUNDING_TEXT;
    engine.client_name = "gtk4-im".to_string();
    engine.surrounding_valid = true;
    engine.surrounding_text = "chao".to_string();
    engine.surrounding_cursor = 4;
    engine.surrounding_anchor = 4;
    assert!(!engine.use_preedit());
    assert!(engine.can_use_surrounding_text("chao", 2));

    // 2. No caps at all (caps == 0) -> ForwardKeyEvent fallback
    engine.caps = 0;
    engine.client_name = "xim".to_string();
    assert!(!engine.use_preedit());
    assert!(!engine.can_use_surrounding_text("chao", 2));
    let out = simulate_typing(&mut engine, "xin chaof");
    assert_eq!(out, "xin chào");
}
