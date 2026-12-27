use crate::syllable::{
    has_invalid_trailing_cluster, is_programming_or_english, is_valid_vietnamese_initial_cluster,
};
use crate::unicode::{
    Tone, apply_tone, get_tone, has_breve, has_hat, has_horn, is_vietnamese_vowel, remove_tone,
    to_base_vowel, to_breve, to_hat, to_horn,
};

#[derive(Debug, PartialEq, Eq)]
pub enum TelexAction {
    /// Commit the character directly without changing buffer
    PassThrough(char),
    /// Replace the last N committed chars with new_text
    Replace { backspaces: usize, new_text: String },
}

/// Computes the minimal suffix replacement needed to transform `old_composed` into `new_composed`
/// without deleting unchanged leading characters of the current word.
pub fn make_minimal_replace(old_composed: &str, new_composed: &str) -> TelexAction {
    let old_chars: Vec<char> = old_composed.chars().collect();
    let new_chars: Vec<char> = new_composed.chars().collect();

    let common_len = old_chars
        .iter()
        .zip(new_chars.iter())
        .take_while(|(a, b)| a == b)
        .count();

    let backspaces = old_chars.len().saturating_sub(common_len);
    let new_suffix: String = new_chars.into_iter().skip(common_len).collect();

    TelexAction::Replace {
        backspaces,
        new_text: new_suffix,
    }
}

#[derive(Default, Debug, Clone)]
pub struct TelexBuffer {
    pub raw: String,
    pub composed: String,
    pub current_tone: Tone,
    pub is_english: bool,
}

impl TelexBuffer {
    pub fn new() -> Self {
        Self {
            raw: String::new(),
            composed: String::new(),
            current_tone: Tone::None,
            is_english: false,
        }
    }

    pub fn reset(&mut self) {
        self.raw.clear();
        self.composed.clear();
        self.current_tone = Tone::None;
        self.is_english = false;
    }

    pub fn is_empty(&self) -> bool {
        self.composed.is_empty()
    }

    pub fn pop_char(&mut self) -> Option<char> {
        let popped = self.composed.pop();
        if self.composed.is_empty() {
            self.reset();
        } else {
            // Rebuild a valid Telex spelling from visible text. Truncating raw by one key is
            // incorrect because several raw keys can compose to one visible character.
            self.raw = composed_to_telex(&self.composed);
            self.is_english = false;
            // Re-detect current tone
            self.current_tone = Tone::None;
            for c in self.composed.chars() {
                let t = get_tone(c);
                if t != Tone::None {
                    self.current_tone = t;
                    break;
                }
            }
            let has_marks = self
                .composed
                .chars()
                .any(|c| has_hat(c) || has_horn(c) || has_breve(c));
            if self.current_tone == Tone::None && !has_marks {
                self.raw = self.composed.clone();
                self.is_english = is_programming_or_english(&self.composed);
            }
        }
        popped
    }

    /// Completes a vowel modification (hat, horn, breve), rebalancing any active tone mark
    /// to its proper vowel position (e.g. "tíe" + 'e' -> "tiế", "túo" + 'w' -> "tướ", "cúo" + 'o' -> "cuố").
    fn finish_vowel_modification(
        &mut self,
        old_composed: &str,
        new_composed: String,
        raw_char: char,
    ) -> TelexAction {
        let final_composed = if self.current_tone != Tone::None {
            rebalance_tone_str(&new_composed, self.current_tone).unwrap_or(new_composed)
        } else {
            new_composed
        };
        self.composed = final_composed;
        self.raw.push(raw_char);
        make_minimal_replace(old_composed, &self.composed)
    }

    /// Process a newly pressed character
    pub fn process_char(&mut self, c: char) -> TelexAction {
        // Non-alphabetic chars (space, punctuation, digits) commit current word and reset
        if !c.is_alphabetic() && c != '_' {
            self.reset();
            return TelexAction::PassThrough(c);
        }

        if self.is_english {
            if self.raw.eq_ignore_ascii_case("ara") && c.eq_ignore_ascii_case(&'y') {
                let old_composed = self.composed.clone();
                let restored = if self.raw.starts_with('A') {
                    "Array".to_string()
                } else {
                    "array".to_string()
                };
                self.raw = restored.clone();
                self.composed = restored.clone();
                return make_minimal_replace(&old_composed, &restored);
            }
            self.raw.push(c);
            self.composed.push(c);
            return TelexAction::PassThrough(c);
        }

        // Keep distinctive English/code tokens literal from the point where their spelling
        // becomes recognizable. This prevents modifier keys inside words such as "password"
        // and "loop" from being consumed before an end-of-word classifier can see them.
        let mut raw_candidate = self.raw.clone();
        raw_candidate.push(c);
        if raw_candidate.eq_ignore_ascii_case("awa")
            && self.raw.eq_ignore_ascii_case("aw")
            && self.composed.eq_ignore_ascii_case("ă")
        {
            let old_composed = self.composed.clone();
            self.raw = raw_candidate.clone();
            self.composed = raw_candidate;
            self.is_english = true;
            return make_minimal_replace(&old_composed, &self.composed);
        }
        if raw_candidate.eq_ignore_ascii_case("aray") {
            let old_composed = self.composed.clone();
            let mut chars = raw_candidate.chars();
            let first = chars.next().unwrap_or('a');
            let second = chars.next().unwrap_or('r');
            let restored: String = [first, second, second].into_iter().chain(chars).collect();
            self.raw = restored.clone();
            self.composed = restored.clone();
            self.is_english = true;
            return make_minimal_replace(&old_composed, &restored);
        }
        if is_exact_code_keyword(&raw_candidate) {
            let old_composed = self.composed.clone();
            self.raw = raw_candidate.clone();
            self.composed = raw_candidate;
            self.is_english = true;
            return make_minimal_replace(&old_composed, &self.composed);
        }
        if raw_candidate.eq_ignore_ascii_case("pass")
            || raw_candidate.eq_ignore_ascii_case("ref")
            || raw_candidate.eq_ignore_ascii_case("us")
        {
            self.raw.push(c);
            self.composed.push(c);
            return TelexAction::PassThrough(c);
        }
        if raw_candidate.len() >= 3 && "useeffect".starts_with(&raw_candidate.to_ascii_lowercase()) {
            self.raw.push(c);
            self.composed.push(c);
            if raw_candidate.eq_ignore_ascii_case("useeffect") {
                self.is_english = true;
            }
            return TelexAction::PassThrough(c);
        }

        let lower = c.to_ascii_lowercase();

        // If word starts with 'w'/'W' followed by another vowel or consonant (e.g., "web", "wifi", "windows")
        if (self.composed.starts_with('w') || self.composed.starts_with('W'))
            && self.composed.len() == 1
            && lower != 's'
            && lower != 'f'
            && lower != 'r'
            && lower != 'x'
            && lower != 'j'
            && lower != 'w'
        {
            self.raw.push(c);
            self.composed.push(c);
            self.is_english = true;
            return TelexAction::PassThrough(c);
        }

        // 1. Try Vowel / Consonant Modifier keys: 'a', 'e', 'o', 'w', 'd'
        if matches!(lower, 'a' | 'e' | 'o' | 'w' | 'd')
            && let Some(action) = self.try_modify_vowel_or_d(c)
        {
            return action;
        }

        // 2. Try Tone keys: 's', 'f', 'r', 'x', 'j'
        let has_vowel = self.composed.chars().any(is_vietnamese_vowel);
        if has_vowel {
            let target_tone = match lower {
                's' => Some(Tone::Sac),
                'f' => Some(Tone::Huyen),
                'r' => Some(Tone::Hoi),
                'x' => Some(Tone::Nga),
                'j' => Some(Tone::Nang),
                _ => None,
            };

            if let Some(new_tone) = target_tone
                && let Some(action) = self.try_apply_or_undo_tone(c, new_tone)
            {
                return action;
            }
        } else {
            // If no vowel yet and user types 'f' or 'x' after a non-empty valid consonant cluster (e.g. "chf", "nghx"), swallow it.
            // Exception: repeated 'x' (e.g. "xx", "xxx", "XXX") is literal text, not a stray tone key.
            if matches!(lower, 'f' | 'x')
                && !self.composed.is_empty()
                && !(lower == 'x' && self.composed.eq_ignore_ascii_case("x"))
                && is_valid_vietnamese_initial_cluster(&self.composed)
            {
                return TelexAction::PassThrough('\0');
            }
        }

        // 3. Try Tone Removal key: 'z'
        if lower == 'z'
            && let Some(action) = self.try_remove_tone(c)
        {
            return action;
        }

        // 4. Fallback: Regular letter typed
        let mut candidate_composed = self.composed.clone();
        candidate_composed.push(c);

        let mut candidate_raw = self.raw.clone();
        candidate_raw.push(c);

        let is_vietnamese_trailing_repeat = !self.composed.is_empty()
            && self
                .composed
                .chars()
                .last()
                .map(|ch| ch.to_ascii_lowercase())
                == Some(c.to_ascii_lowercase())
            && (self.current_tone != Tone::None
                || self.composed.chars().any(|ch| {
                    crate::unicode::has_hat(ch)
                        || crate::unicode::has_horn(ch)
                        || crate::unicode::has_breve(ch)
                }));

        let is_code_word = is_exact_code_keyword(&candidate_raw)
            || is_exact_code_keyword(&candidate_composed)
            || (!is_vietnamese_trailing_repeat
                && (crate::syllable::is_programming_or_english(&candidate_composed)
                    || crate::syllable::has_invalid_trailing_cluster(&candidate_composed)));

        if is_code_word {
            // Special case for typing rust: if raw is "russt" -> "rust"
            if candidate_composed.eq_ignore_ascii_case("russt")
                || candidate_raw.eq_ignore_ascii_case("russt")
            {
                let old_composed = self.composed.clone();
                let restored = if candidate_composed
                    .chars()
                    .next()
                    .unwrap_or('r')
                    .is_uppercase()
                {
                    "Rust".to_string()
                } else {
                    "rust".to_string()
                };
                self.composed = restored.clone();
                self.raw = restored.clone();
                self.current_tone = Tone::None;
                self.is_english = true;
                return make_minimal_replace(&old_composed, &restored);
            }

            // Auto-restore raw text only for recognized code keywords
            if self.current_tone != Tone::None || self.composed != self.raw {
                let old_composed = self.composed.clone();
                let mut restored = self.raw.clone();
                restored.push(c);
                self.composed = restored.clone();
                self.raw = restored.clone();
                self.current_tone = Tone::None;
                self.is_english = true;
                return make_minimal_replace(&old_composed, &restored);
            }
            self.is_english = true;
            self.raw.push(c);
            self.composed.push(c);
            return TelexAction::PassThrough(c);
        }

        // Normalize "ưo" -> "ươ" when followed by a final consonant or semivowel (e.g. "tuwongf" -> "tường", "nuwocs" -> "nước")
        let mut working_candidate = candidate_composed.clone();
        let mut modified = false;
        if let Some(normalized) = normalize_uo_horn_str(&working_candidate) {
            working_candidate = normalized;
            modified = true;
        }

        // Check if adding this character warrants tone re-balancing (e.g. "tòa" + 'n' -> "toàn", "hóa" + 'c' -> "hoác")
        if self.current_tone != Tone::None
            && !self.composed.is_empty()
            && let Some(rebalanced) = rebalance_tone_str(&working_candidate, self.current_tone)
        {
            working_candidate = rebalanced;
            modified = true;
        }

        if modified {
            let old_composed = self.composed.clone();
            self.composed = working_candidate.clone();
            self.raw.push(c);
            return make_minimal_replace(&old_composed, &working_candidate);
        }

        self.raw.push(c);
        self.composed.push(c);
        TelexAction::PassThrough(c)
    }

    /// Tries to apply vowel modifications (a->â, e->ê, o->ô, w->ư/ơ/ă/ươ/ưu, d->đ) or undo them.
    fn try_modify_vowel_or_d(&mut self, c: char) -> Option<TelexAction> {
        let lower = c.to_ascii_lowercase();

        if self.composed.is_empty() {
            return None;
        }

        let mut candidate_raw = self.raw.clone();
        candidate_raw.push(c);
        if is_exact_code_keyword(&candidate_raw) {
            return None;
        }

        let old_composed = self.composed.clone();
        let chars: Vec<char> = self.composed.chars().collect();
        let starts_with_qu = chars.len() >= 2
            && chars[0].eq_ignore_ascii_case(&'q')
            && to_base_vowel(chars[1]).eq_ignore_ascii_case(&'u');

        match lower {
            'w' => {
                // Special case: "w" at start of word -> "ư" when followed by another 'w'
                if chars.len() == 1 && (chars[0] == 'w' || chars[0] == 'W') {
                    let u_char = if chars[0].is_uppercase() { 'Ư' } else { 'ư' };
                    self.composed = u_char.to_string();
                    self.raw.push(c);
                    return Some(make_minimal_replace(&old_composed, &self.composed));
                }

                // Case 1: "uo" or "ưo" -> "ươ" (e.g., "đuoc" + "w" -> "đươc", "tuwo" + "w" -> "tươ")
                for i in 0..chars.len().saturating_sub(1) {
                    if starts_with_qu && i == 1 {
                        continue;
                    }
                    let base_u = to_base_vowel(chars[i]).to_ascii_lowercase();
                    let base_o = to_base_vowel(chars[i + 1]).to_ascii_lowercase();
                    if base_u == 'u'
                        && base_o == 'o'
                        && (!has_horn(chars[i]) || !has_horn(chars[i + 1]))
                    {
                        let mut new_chars = chars.clone();
                        let tone_u = get_tone(chars[i]);
                        let tone_o = get_tone(chars[i + 1]);
                        let u_horn = if chars[i].is_uppercase() { 'Ư' } else { 'ư' };
                        let o_horn = if chars[i + 1].is_uppercase() {
                            'Ơ'
                        } else {
                            'ơ'
                        };
                        new_chars[i] = apply_tone(u_horn, tone_u);
                        new_chars[i + 1] = apply_tone(o_horn, tone_o);

                        let new_composed: String = new_chars.into_iter().collect();
                        return Some(self.finish_vowel_modification(&old_composed, new_composed, c));
                    }
                }

                // Case 2: "uu" -> "ưu" (e.g., "luu" + "w" -> "lưu", "huu" + "w" -> "hưu", "muu" + "w" -> "mưu")
                for i in 0..chars.len().saturating_sub(1) {
                    if starts_with_qu && i == 1 {
                        continue;
                    }
                    let base_u1 = to_base_vowel(chars[i]).to_ascii_lowercase();
                    let base_u2 = to_base_vowel(chars[i + 1]).to_ascii_lowercase();
                    if base_u1 == 'u'
                        && base_u2 == 'u'
                        && !has_horn(chars[i])
                        && !has_horn(chars[i + 1])
                    {
                        let mut new_chars = chars.clone();
                        let tone_u1 = get_tone(chars[i]);
                        let u_horn = if chars[i].is_uppercase() { 'Ư' } else { 'ư' };
                        new_chars[i] = apply_tone(u_horn, tone_u1);
                        // chars[i+1] stays 'u'

                        let new_composed: String = new_chars.into_iter().collect();
                        return Some(self.finish_vowel_modification(&old_composed, new_composed, c));
                    }
                }

                // Case 3: "oa" -> "oă" (e.g., "hoac" + "w" -> "hoăc", "khoan" + "w" -> "khoăn", "ngoat" + "w" -> "ngoăt")
                for i in 0..chars.len().saturating_sub(1) {
                    let base_o = to_base_vowel(chars[i]).to_ascii_lowercase();
                    let base_a = to_base_vowel(chars[i + 1]).to_ascii_lowercase();
                    if base_o == 'o'
                        && base_a == 'a'
                        && !has_breve(chars[i + 1])
                        && !has_hat(chars[i + 1])
                    {
                        let mut new_chars = chars.clone();
                        let tone_a = get_tone(chars[i + 1]);
                        let a_breve = if chars[i + 1].is_uppercase() {
                            'Ă'
                        } else {
                            'ă'
                        };
                        new_chars[i + 1] = apply_tone(a_breve, tone_a);

                        let new_composed: String = new_chars.into_iter().collect();
                        return Some(self.finish_vowel_modification(&old_composed, new_composed, c));
                    }
                }

                // Case 4: "ua" -> "ưa" (e.g., "chua" + "w" -> "chưa", "mua" + "w" -> "mưa", but NEVER "qua" -> "qưa"!)
                for i in 0..chars.len().saturating_sub(1) {
                    if starts_with_qu && i == 1 {
                        continue;
                    }
                    let base_u = to_base_vowel(chars[i]).to_ascii_lowercase();
                    let base_a = to_base_vowel(chars[i + 1]).to_ascii_lowercase();
                    if base_u == 'u' && base_a == 'a' && !has_horn(chars[i]) {
                        let mut new_chars = chars.clone();
                        let tone_u = get_tone(chars[i]);
                        let u_horn = if chars[i].is_uppercase() { 'Ư' } else { 'ư' };
                        new_chars[i] = apply_tone(u_horn, tone_u);

                        let new_composed: String = new_chars.into_iter().collect();
                        return Some(self.finish_vowel_modification(&old_composed, new_composed, c));
                    }
                }

                // Case 5: Modifier Transition â -> ă (e.g. "mất" + "w" -> "mắt", "cân" + "w" -> "căn", "bấn" + "w" -> "bắn")
                for i in (0..chars.len()).rev() {
                    if has_hat(chars[i]) && to_base_vowel(chars[i]).eq_ignore_ascii_case(&'a') {
                        let tone = get_tone(chars[i]);
                        let is_upper = chars[i].is_uppercase();
                        let a_breve = if is_upper { 'Ă' } else { 'ă' };
                        let mut new_chars = chars.clone();
                        new_chars[i] = apply_tone(a_breve, tone);
                        let new_composed: String = new_chars.into_iter().collect();
                        return Some(self.finish_vowel_modification(&old_composed, new_composed, c));
                    }
                }

                // Case 6: Modifier Transition ô -> ơ (e.g. "bố" + "w" -> "bớ", "công" + "w" -> "cơng")
                for i in (0..chars.len()).rev() {
                    if has_hat(chars[i]) && to_base_vowel(chars[i]).eq_ignore_ascii_case(&'o') {
                        let tone = get_tone(chars[i]);
                        let is_upper = chars[i].is_uppercase();
                        let o_horn = if is_upper { 'Ơ' } else { 'ơ' };
                        let mut new_chars = chars.clone();
                        new_chars[i] = apply_tone(o_horn, tone);
                        let new_composed: String = new_chars.into_iter().collect();
                        return Some(self.finish_vowel_modification(&old_composed, new_composed, c));
                    }
                }

                // Case 7: Single 'u' -> 'ư' (skip 'u' in initial "qu" cluster so "quă" reaches Case 8)
                for i in (0..chars.len()).rev() {
                    if starts_with_qu && i == 1 {
                        continue;
                    }
                    let base = to_base_vowel(chars[i]).to_ascii_lowercase();
                    if base == 'u'
                        && !has_horn(chars[i])
                        && let Some(horned) = to_horn(chars[i])
                    {
                        let mut new_chars = chars.clone();
                        new_chars[i] = horned;
                        let new_composed: String = new_chars.into_iter().collect();
                        return Some(self.finish_vowel_modification(&old_composed, new_composed, c));
                    }
                }

                // Case 8: Single 'a' -> 'ă'
                for i in (0..chars.len()).rev() {
                    let base = to_base_vowel(chars[i]).to_ascii_lowercase();
                    if base == 'a'
                        && !has_breve(chars[i])
                        && !has_hat(chars[i])
                        && let Some(breved) = to_breve(chars[i])
                    {
                        let mut new_chars = chars.clone();
                        new_chars[i] = breved;
                        let new_composed: String = new_chars.into_iter().collect();
                        return Some(self.finish_vowel_modification(&old_composed, new_composed, c));
                    }
                }

                // Case 9: Single 'o' -> 'ơ' (only if not preceded or followed by 'a' as in 'oa')
                for i in (0..chars.len()).rev() {
                    let base = to_base_vowel(chars[i]).to_ascii_lowercase();
                    let is_in_oa = (i > 0
                        && to_base_vowel(chars[i - 1]).eq_ignore_ascii_case(&'o'))
                        || (i + 1 < chars.len()
                            && to_base_vowel(chars[i + 1]).eq_ignore_ascii_case(&'a'));

                    if base == 'o'
                        && !has_horn(chars[i])
                        && !has_hat(chars[i])
                        && !is_in_oa
                        && let Some(horned) = to_horn(chars[i])
                    {
                        let mut new_chars = chars.clone();
                        new_chars[i] = horned;
                        let new_composed: String = new_chars.into_iter().collect();
                        return Some(self.finish_vowel_modification(&old_composed, new_composed, c));
                    }
                }

                // Case 10: Undo 'w' modification (e.g. "tư" + "w" -> "tuw", "căn" + "w" -> "canw", "ww" -> "ư" + "w" -> "ww")
                let has_any_w_mod = chars.iter().any(|&ch| has_horn(ch) || has_breve(ch));
                if has_any_w_mod {
                    if chars.len() == 1 && self.raw.eq_ignore_ascii_case("ww") {
                        self.composed = self.raw.clone();
                        return Some(make_minimal_replace(&old_composed, &self.composed));
                    }
                    let mut unmod = String::new();
                    for &ch in &chars {
                        let tone = get_tone(ch);
                        let base = to_base_vowel(ch);
                        unmod.push(apply_tone(base, tone));
                    }
                    unmod.push(c);
                    self.composed = unmod.clone();
                    self.raw = unmod;
                    return Some(make_minimal_replace(&old_composed, &self.composed));
                }
            }

            'a' => {
                // 1. Modifier Transition: 'ă' -> 'â' (e.g., "mắt" + "a" -> "mất", "căn" + "a" -> "cân", "bắn" + "a" -> "bấn")
                for i in (0..chars.len()).rev() {
                    if has_breve(chars[i]) {
                        let tone = get_tone(chars[i]);
                        let is_upper = chars[i].is_uppercase();
                        let a_hat = if is_upper { 'Â' } else { 'â' };
                        let mut new_chars = chars.clone();
                        new_chars[i] = apply_tone(a_hat, tone);
                        let new_composed: String = new_chars.into_iter().collect();
                        return Some(self.finish_vowel_modification(&old_composed, new_composed, c));
                    }
                }

                // 2. Find 'a' without hat in current syllable -> 'â' (e.g., "van" + "a" -> "vân", "aa" -> "â")
                if let Some(idx) = find_vowel_target_in_current_syllable(&chars, 'a')
                    && !has_hat(chars[idx])
                    && !has_breve(chars[idx])
                    && let Some(hatted) = to_hat(chars[idx])
                {
                    let mut new_chars = chars.clone();
                    new_chars[idx] = hatted;
                    let new_composed: String = new_chars.into_iter().collect();
                    return Some(self.finish_vowel_modification(&old_composed, new_composed, c));
                }

                // 3. Undo 'a' modification if 'â' already exists (e.g., "vân" + "a" -> "vana", "AA" + "A" -> "AA")
                let has_a_hat = chars
                    .iter()
                    .any(|&ch| has_hat(ch) && to_base_vowel(ch).eq_ignore_ascii_case(&'a'));
                if has_a_hat {
                    let mut unmod = String::new();
                    for &ch in &chars {
                        if has_hat(ch) && to_base_vowel(ch).eq_ignore_ascii_case(&'a') {
                            let tone = get_tone(ch);
                            let base_a = if ch.is_uppercase() { 'A' } else { 'a' };
                            unmod.push(apply_tone(base_a, tone));
                        } else {
                            unmod.push(ch);
                        }
                    }
                    unmod.push(c);
                    self.composed = unmod.clone();
                    self.raw = unmod;
                    return Some(make_minimal_replace(&old_composed, &self.composed));
                }
            }

            'e' => {
                // Find 'e' without hat in current syllable -> 'ê' (e.g., "ee" -> "ê", "men" + "e" -> "mên")
                if let Some(idx) = find_vowel_target_in_current_syllable(&chars, 'e')
                    && !has_hat(chars[idx])
                    && let Some(hatted) = to_hat(chars[idx])
                {
                    let mut new_chars = chars.clone();
                    new_chars[idx] = hatted;
                    let new_composed: String = new_chars.into_iter().collect();
                    return Some(self.finish_vowel_modification(&old_composed, new_composed, c));
                }

                // Undo 'e' modification if 'ê' already exists (preserving case: "EE" + "E" -> "EE")
                let has_e_hat = chars
                    .iter()
                    .any(|&ch| has_hat(ch) && to_base_vowel(ch).eq_ignore_ascii_case(&'e'));
                if has_e_hat {
                    let mut unmod = String::new();
                    for &ch in &chars {
                        if has_hat(ch) && to_base_vowel(ch).eq_ignore_ascii_case(&'e') {
                            let tone = get_tone(ch);
                            let base_e = if ch.is_uppercase() { 'E' } else { 'e' };
                            unmod.push(apply_tone(base_e, tone));
                        } else {
                            unmod.push(ch);
                        }
                    }
                    unmod.push(c);
                    self.composed = unmod.clone();
                    self.raw = unmod;
                    return Some(make_minimal_replace(&old_composed, &self.composed));
                }
            }

            'o' => {
                // 1. Modifier Transition: 'ơ' -> 'ô' (e.g., "bớ" + "o" -> "bố", "cơng" + "o" -> "công")
                for i in (0..chars.len()).rev() {
                    if has_horn(chars[i]) && to_base_vowel(chars[i]).eq_ignore_ascii_case(&'o') {
                        let tone = get_tone(chars[i]);
                        let is_upper = chars[i].is_uppercase();
                        let o_hat = if is_upper { 'Ô' } else { 'ô' };
                        let mut new_chars = chars.clone();
                        new_chars[i] = apply_tone(o_hat, tone);
                        let new_composed: String = new_chars.into_iter().collect();
                        return Some(self.finish_vowel_modification(&old_composed, new_composed, c));
                    }
                }

                // 2. Find 'o' without hat/horn in current syllable -> 'ô' (e.g., "khong" + "o" -> "không", "loi" + "o" -> "lôi")
                // Skip if 'o' is immediately followed by 'e' (e.g. "ngoe" + "o" -> "ngoeo" for "ngoèo", never "ngôe").
                if let Some(idx) = find_vowel_target_in_current_syllable(&chars, 'o')
                    && !(idx + 1 < chars.len()
                        && to_base_vowel(chars[idx + 1]).eq_ignore_ascii_case(&'e'))
                    && !has_hat(chars[idx])
                    && !has_horn(chars[idx])
                    && let Some(hatted) = to_hat(chars[idx])
                {
                    let mut new_chars = chars.clone();
                    new_chars[idx] = hatted;
                    let new_composed: String = new_chars.into_iter().collect();
                    return Some(self.finish_vowel_modification(&old_composed, new_composed, c));
                }

                // 3. Undo 'o' modification if 'ô' already exists (e.g., "không" + "o" -> "khongo", "OO" + "O" -> "OO")
                let has_o_hat = chars
                    .iter()
                    .any(|&ch| has_hat(ch) && to_base_vowel(ch).eq_ignore_ascii_case(&'o'));
                if has_o_hat {
                    let mut unmod = String::new();
                    for &ch in &chars {
                        if has_hat(ch) && to_base_vowel(ch).eq_ignore_ascii_case(&'o') {
                            let tone = get_tone(ch);
                            let base_o = if ch.is_uppercase() { 'O' } else { 'o' };
                            unmod.push(apply_tone(base_o, tone));
                        } else {
                            unmod.push(ch);
                        }
                    }
                    unmod.push(c);
                    self.composed = unmod.clone();
                    self.raw = unmod;
                    return Some(make_minimal_replace(&old_composed, &self.composed));
                }
            }

            'd' => {
                // First char is 'd' or 'D' -> 'đ' or 'Đ' (e.g. "dd" -> "đ", "da" + "d" -> "đa")
                let first = chars[0];
                let is_first_upper = first.is_uppercase();
                let lower_first = first.to_ascii_lowercase();

                if lower_first == 'd' {
                    if chars.len() > 1 {
                        if is_programming_or_english(&self.composed)
                            || has_invalid_trailing_cluster(&self.composed)
                        {
                            return None;
                        }
                        let vc = crate::syllable::extract_vowel_cluster(&self.composed);
                        if !vc.is_empty() && !crate::syllable::is_valid_vietnamese_vowel_cluster(&vc)
                        {
                            return None;
                        }
                    }
                    let mut new_chars = chars.clone();
                    new_chars[0] = if is_first_upper { 'Đ' } else { 'đ' };
                    let new_composed: String = new_chars.into_iter().collect();
                    self.composed = new_composed;
                    self.raw.push(c);
                    return Some(make_minimal_replace(&old_composed, &self.composed));
                } else if first == 'đ' || first == 'Đ' {
                    // Undo 'đ' -> 'dd'
                    let mut unmod = String::new();
                    unmod.push(if is_first_upper { 'D' } else { 'd' });
                    unmod.push(c);
                    for &ch in &chars[1..] {
                        unmod.push(ch);
                    }
                    self.composed = unmod.clone();
                    self.raw = unmod;
                    return Some(make_minimal_replace(&old_composed, &self.composed));
                }
            }

            _ => {}
        }

        None
    }

    /// Tries to apply a tone or toggle/undo an existing tone.
    fn try_apply_or_undo_tone(
        &mut self,
        original_char: char,
        new_tone: Tone,
    ) -> Option<TelexAction> {
        if self.composed.is_empty() {
            return None;
        }

        let has_vowel = self.composed.chars().any(is_vietnamese_vowel);
        if !has_vowel {
            return None;
        }

        let mut candidate_raw = self.raw.clone();
        candidate_raw.push(original_char);
        if is_exact_code_keyword(&candidate_raw) {
            return None;
        }

        // Do not apply tone if word is English/programming or ends with invalid trailing clusters
        if is_programming_or_english(&self.composed) || has_invalid_trailing_cluster(&self.composed)
        {
            return None;
        }

        // Validate that the vowel cluster is legitimate in Vietnamese (reject meaningless words like "lio" + 'x' -> "lĩo")
        let vowel_cluster = crate::syllable::extract_vowel_cluster(&self.composed);
        if !crate::syllable::is_valid_vietnamese_vowel_cluster(&vowel_cluster) {
            return None;
        }

        let old_composed = self.composed.clone();

        // If the same tone is pressed again -> undo tone and append the raw key (e.g. "má" + "s" -> "mas")
        if self.current_tone == new_tone {
            let mut unaccented = String::new();
            for ch in self.composed.chars() {
                unaccented.push(remove_tone(ch));
            }
            unaccented.push(original_char);
            self.composed = unaccented.clone();
            self.raw = unaccented;
            self.current_tone = Tone::None;

            return Some(make_minimal_replace(&old_composed, &self.composed));
        }

        // Find standard tone target vowel index
        let vowel_idx = self.find_tone_target_index();
        if let Some(idx) = vowel_idx {
            let chars: Vec<char> = self.composed.chars().collect();
            let mut new_chars = Vec::new();

            for (i, &ch) in chars.iter().enumerate() {
                if i == idx {
                    new_chars.push(apply_tone(ch, new_tone));
                } else {
                    new_chars.push(remove_tone(ch));
                }
            }

            let new_composed: String = new_chars.into_iter().collect();
            self.current_tone = new_tone;
            self.raw.push(original_char);
            self.composed = new_composed;

            return Some(make_minimal_replace(&old_composed, &self.composed));
        }

        None
    }

    /// Tries to remove tone (keeps hats/horns) via 'z' key.
    fn try_remove_tone(&mut self, _original_char: char) -> Option<TelexAction> {
        if self.composed.is_empty() || self.current_tone == Tone::None {
            return None;
        }

        let old_composed = self.composed.clone();
        let mut new_composed = String::new();
        for ch in self.composed.chars() {
            new_composed.push(remove_tone(ch));
        }

        if new_composed != self.composed {
            self.current_tone = Tone::None;
            self.composed = new_composed.clone();
            self.raw = new_composed;
            return Some(make_minimal_replace(&old_composed, &self.composed));
        }

        None
    }

    /// Finds vowel position using standard Vietnamese placement rule (Unikey default - "hòa", "được", "lỗi", "quà", "giá", "triều")
    fn find_tone_target_index(&self) -> Option<usize> {
        let chars: Vec<char> = self.composed.chars().collect();
        find_tone_target_index_for_chars(&chars)
    }
}

fn composed_to_telex(text: &str) -> String {
    let mut raw = String::new();
    let mut tone = Tone::None;
    for ch in text.chars() {
        let detected = get_tone(ch);
        if detected != Tone::None {
            tone = detected;
        }
        if ch == 'đ' || ch == 'Đ' {
            raw.push(if ch.is_uppercase() { 'D' } else { 'd' });
            raw.push(if ch.is_uppercase() { 'D' } else { 'd' });
            continue;
        }
        let base = remove_tone(ch);
        let letter = to_base_vowel(base);
        raw.push(letter);
        if has_hat(base) {
            raw.push(letter);
        } else if has_horn(base) || has_breve(base) {
            raw.push(if letter.is_uppercase() { 'W' } else { 'w' });
        }
    }
    raw.push(match tone {
        Tone::Sac => 's',
        Tone::Huyen => 'f',
        Tone::Hoi => 'r',
        Tone::Nga => 'x',
        Tone::Nang => 'j',
        Tone::None => return raw,
    });
    raw
}

/// Finds vowel position for any character slice using standard Vietnamese placement rules
pub fn find_tone_target_index_for_chars(chars: &[char]) -> Option<usize> {
    let mut vowels: Vec<(usize, char)> = chars
        .iter()
        .enumerate()
        .filter_map(|(i, &c)| {
            if is_vietnamese_vowel(c) {
                Some((i, c))
            } else {
                None
            }
        })
        .collect();

    if vowels.is_empty() {
        return None;
    }

    // Special handling for initial "qu" and "gi" clusters:
    // In "qu", 'u' acts as a semivowel consonant modifier (e.g. "quà", "quán", "quê", "quýt")
    let starts_with_qu = chars.len() >= 2
        && chars[0].eq_ignore_ascii_case(&'q')
        && to_base_vowel(chars[1]).eq_ignore_ascii_case(&'u');
    let starts_with_gi = chars.len() >= 2
        && chars[0].eq_ignore_ascii_case(&'g')
        && to_base_vowel(chars[1]).eq_ignore_ascii_case(&'i');
    if starts_with_qu && vowels.len() >= 2 && vowels[0].0 == 1 {
        vowels.remove(0); // Ignore 'u' in "qu"
    } else if starts_with_gi && vowels.len() >= 2 && vowels[0].0 == 1 {
        vowels.remove(0); // Ignore 'i' in "gi" when followed by another vowel
    }

    if vowels.len() == 1 {
        return Some(vowels[0].0);
    }

    // Special case for "ươ": tone ALWAYS goes on 'ơ' (e.g. "được", "người", "rượu", "nước", "cười")
    for i in 0..vowels.len().saturating_sub(1) {
        let v1 = to_base_vowel(vowels[i].1).to_ascii_lowercase();
        let v2 = to_base_vowel(vowels[i + 1].1).to_ascii_lowercase();
        if v1 == 'u' && v2 == 'o' && has_horn(vowels[i].1) && has_horn(vowels[i + 1].1) {
            return Some(vowels[i + 1].0);
        }
    }

    // Special case for "ưu": tone ALWAYS goes on 'ư' (e.g. "lưu", "hưu", "mưu", "cứu")
    for i in 0..vowels.len().saturating_sub(1) {
        let v1 = to_base_vowel(vowels[i].1).to_ascii_lowercase();
        let v2 = to_base_vowel(vowels[i + 1].1).to_ascii_lowercase();
        if v1 == 'u' && v2 == 'u' && has_horn(vowels[i].1) {
            return Some(vowels[i].0);
        }
    }

    // Priority rule for vowels with hats/horns/breves (ê, ô, ơ, â, ă, ư):
    // In Vietnamese diphthongs like "iê", "uô", "yê", "uâ", tone ALWAYS goes to the vowel with mark!
    // E.g., "triều", "tiến", "cuộn", "yến", "xuân"
    for &(idx, ch) in vowels.iter().rev() {
        if has_hat(ch) || has_horn(ch) || has_breve(ch) {
            return Some(idx);
        }
    }

    // Check if there is a trailing consonant after the last vowel
    let last_vowel_idx = vowels.last()?.0;
    let has_ending_consonant = last_vowel_idx < chars.len() - 1;

    if vowels.len() == 2 {
        if has_ending_consonant {
            // When there is an ending consonant (e.g. "toàn", "hoán", "xoèn", "huýt", "thuýt"):
            // Tone always goes to the second vowel!
            return Some(vowels[1].0);
        } else {
            // No ending consonant:
            // Standard Unikey placement puts tone on first vowel for "oa", "oe", "uy" ("hòa", "hòe", "thủy")
            // and for all other plain diphthongs ("ua", "ia", "oi", "ai", "ay", "au", "ao", "eo", "iu", "ui")
            return Some(vowels[0].0);
        }
    }

    if vowels.len() >= 3 {
        if has_ending_consonant {
            // In triphthongs with ending consonant (e.g. "uyên" in "nguyễn", "khuyên", "tuyệt", "chuyến"):
            // Tone ALWAYS goes to the third vowel (e/ê)!
            return Some(vowels[2].0);
        } else {
            // In triphthongs without ending consonant (e.g., "ngoài", "khoái", "khuỷu", "rượu", "chuối"):
            // Tone goes to the middle vowel (second vowel)!
            return Some(vowels[1].0);
        }
    }

    Some(vowels[0].0)
}

/// Normalizes intermediate "ưo" into "ươ" when followed by a valid Vietnamese ending consonant or semivowel
/// (e.g. "tuwongf" -> "tường", "nuwocs" -> "nước", "nguwoif" -> "người").
pub fn normalize_uo_horn_str(composed: &str) -> Option<String> {
    let chars: Vec<char> = composed.chars().collect();
    if chars.len() < 3 {
        return None;
    }
    for i in 0..chars.len().saturating_sub(2) {
        if to_base_vowel(chars[i]).eq_ignore_ascii_case(&'u')
            && has_horn(chars[i])
            && to_base_vowel(chars[i + 1]).eq_ignore_ascii_case(&'o')
            && !has_horn(chars[i + 1])
            && !has_hat(chars[i + 1])
        {
            let next_base = to_base_vowel(chars[i + 2]).to_ascii_lowercase();
            if matches!(next_base, 'c' | 'm' | 'n' | 'p' | 't' | 'i' | 'u') {
                let mut new_chars = chars.clone();
                let tone_o = get_tone(chars[i + 1]);
                let o_horn = if chars[i + 1].is_uppercase() {
                    'Ơ'
                } else {
                    'ơ'
                };
                new_chars[i + 1] = apply_tone(o_horn, tone_o);
                return Some(new_chars.into_iter().collect());
            }
        }
    }
    None
}

/// Rebalances the tone position of a composed word if necessary (e.g. "tòa" + 'n' -> "toàn", "hóa" + 'c' -> "hoác")
pub fn rebalance_tone_str(composed: &str, current_tone: Tone) -> Option<String> {
    if current_tone == Tone::None || composed.is_empty() {
        return None;
    }
    let chars: Vec<char> = composed.chars().collect();
    let unaccented: Vec<char> = chars.iter().map(|&c| remove_tone(c)).collect();

    let target_idx = find_tone_target_index_for_chars(&unaccented)?;

    let mut new_chars = unaccented.clone();
    new_chars[target_idx] = apply_tone(unaccented[target_idx], current_tone);
    let new_composed: String = new_chars.into_iter().collect();

    if new_composed != composed {
        Some(new_composed)
    } else {
        None
    }
}

/// Checks if a word matches exact programming/tech keywords
fn is_exact_code_keyword(word: &str) -> bool {
    let lower = word.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "async"
            | "await"
            | "struct"
            | "const"
            | "from"
            | "import"
            | "export"
            | "null"
            | "void"
            | "test"
            | "true"
            | "false"
            | "function"
            | "return"
            | "class"
            | "string"
            | "printf"
            | "println"
            | "main"
            | "default"
            | "break"
            | "continue"
            | "package"
            | "software"
            | "hardware"
            | "computer"
            | "server"
            | "client"
            | "script"
            | "rust"
            | "engine"
            | "engineer"
            | "system"
            | "service"
            | "socket"
            | "window"
            | "buffer"
            | "process"
            | "commit"
            | "cargo"
            | "error"
            | "user"
            | "users"
            | "uses"
            | "used"
            | "sure"
            | "sort"
            | "part"
            | "port"
            | "next"
            | "exit"
            | "loop"
            | "push"
            | "merge"
            | "password"
            | "refresh"
            | "www"
            | "chown"
            | "data"
            | "list"
            | "array"
            | "bar"
            | "useeffect"
            | "term"
            | "text"
            | "this"
            | "turn"
            | "defined"
            | "dead"
            | "deed"
            | "died"
            | "does"
            | "down"
    )
}

/// Scans backwards from the end of `chars` for a vowel matching `target_base`.
/// Strictly confines the search within the current syllable's vowel cluster.
/// Allows diphthongs (e.g. 'oi' in 'loi' + 'o' -> 'lôi'), but stops immediately
/// if a consonant separates the current vowel from a previous vowel (e.g. 'e...ng...i...n' in 'engin').
fn find_vowel_target_in_current_syllable(chars: &[char], target_base: char) -> Option<usize> {
    if chars.is_empty() {
        return None;
    }
    let mut i = chars.len();
    let mut trailing_consonants = String::new();
    let mut in_vowel_cluster = false;

    while i > 0 {
        i -= 1;
        let ch = chars[i];
        if is_vietnamese_vowel(ch) {
            in_vowel_cluster = true;
            let base = to_base_vowel(ch).to_ascii_lowercase();
            if base == target_base {
                return Some(i);
            }
            // If it's a different vowel within the same contiguous vowel cluster (e.g. 'i' in "loi" when target is 'o'),
            // continue looking backwards within the contiguous vowel cluster.
        } else {
            if in_vowel_cluster {
                // We were in the vowel cluster and have now hit a preceding consonant (e.g., 'ng' in "engin" before 'i').
                // Stop immediately: cannot cross into a preceding syllable!
                return None;
            }
            trailing_consonants.insert(0, ch.to_ascii_lowercase());
            // Valid single or ending consonant endings in Vietnamese:
            // "c", "ch", "m", "n", "ng", "nh", "p", "t", and transient prefixes during typing ("g", "h")
            if !matches!(
                trailing_consonants.as_str(),
                "c" | "ch" | "m" | "n" | "ng" | "nh" | "p" | "t" | "g" | "h"
            ) {
                return None;
            }
        }
    }
    None
}
