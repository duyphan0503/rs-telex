use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread;

pub const HF_MODEL_ID: &str = "onnx-community/Qwen2.5-0.5B-Instruct";
pub const DEFAULT_ONNX_FILE: &str = "onnx/model_int8.onnx";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentSource {
    BuiltInHeuristic,
    QwenOnnx,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpellCorrection {
    pub original: String,
    pub corrected: String,
    pub replace_word_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentSuggestion {
    pub spell_correction: Option<SpellCorrection>,
    pub next_words: Vec<String>,
    pub source: AgentSource,
}

impl AgentSuggestion {
    pub fn is_empty(&self) -> bool {
        self.spell_correction.is_none() && self.next_words.is_empty()
    }

    /// Formats the suggestion for IBus AuxiliaryText (floating bar without preedit underline).
    /// Uses IDE-safe home-row shortcuts:
    /// - `Ctrl+;` to apply spell correction (avoids VS Code `Ctrl+.` Quick Fix)
    /// - `Ctrl+'` for top prediction #1, or `Alt+[` / `Alt+]` / `Alt+\` for predictions 1..3 (avoids JetBrains/Browser `Alt+1..3`)
    pub fn format_auxiliary_bar(&self) -> String {
        let mut parts = Vec::new();
        if let Some(ref corr) = self.spell_correction {
            parts.push(format!(
                "Sửa: \"{}\" → \"{}\" [Ctrl+;]",
                corr.original, corr.corrected
            ));
        }
        if !self.next_words.is_empty() {
            let formatted_words: Vec<String> = self
                .next_words
                .iter()
                .take(3)
                .enumerate()
                .map(|(i, w)| format!("{}.{}", i + 1, w))
                .collect();
            parts.push(format!(
                "Gợi ý: {} [Ctrl+' | Alt+[ ] \\]",
                formatted_words.join("  ")
            ));
        }
        parts.join("  |  ")
    }
}

struct QwenWorkerProcess {
    _child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

pub type WorkerQueryResult = (Option<(String, String, usize)>, Vec<String>);

impl QwenWorkerProcess {
    fn try_spawn() -> Option<Self> {
        let home = std::env::var("HOME").ok()?;
        let model_dir = std::env::var("RS_TELEX_MODEL_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| {
                PathBuf::from(&home).join(".local/share/rs-telex/models/Qwen2.5-0.5B-Instruct")
            });

        let onnx_int8 = model_dir.join("onnx/model_int8.onnx");
        let onnx_q4f16 = model_dir.join("onnx/model_q4f16.onnx");
        let tokenizer_path = model_dir.join("tokenizer.json");

        let model_path = if onnx_int8.is_file() {
            onnx_int8
        } else if onnx_q4f16.is_file() {
            onnx_q4f16
        } else {
            return None;
        };

        if !tokenizer_path.is_file() {
            return None;
        }

        let worker_script = PathBuf::from(&home).join(".local/share/rs-telex/qwen_onnx_worker.py");
        let script_to_run = if worker_script.is_file() {
            worker_script
        } else {
            PathBuf::from("scripts/qwen_onnx_worker.py")
        };

        if !script_to_run.is_file() {
            return None;
        }

        let mut child = Command::new("python3")
            .arg(script_to_run)
            .arg("--model")
            .arg(model_path)
            .arg("--tokenizer")
            .arg(tokenizer_path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;

        let stdin = child.stdin.take()?;
        let stdout = BufReader::new(child.stdout.take()?);

        Some(Self {
            _child: child,
            stdin,
            stdout,
        })
    }

    fn query(&mut self, context: &str) -> Option<WorkerQueryResult> {
        let escaped = context
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\n', " ");
        let req = format!("{{\"context\":\"{}\"}}\n", escaped);
        self.stdin.write_all(req.as_bytes()).ok()?;
        self.stdin.flush().ok()?;

        let mut line = String::new();
        let n = self.stdout.read_line(&mut line).ok()?;
        if n == 0 {
            return None;
        }

        let next_words = extract_json_string_array(&line, "next");
        let corr_orig = extract_json_string(&line, "corr_orig");
        let corr_fix = extract_json_string(&line, "corr_fix");
        let corr_n = extract_json_usize(&line, "corr_n").unwrap_or(1);

        let spell = match (corr_orig, corr_fix) {
            (Some(o), Some(f)) if !o.is_empty() && !f.is_empty() && o != f => Some((o, f, corr_n)),
            _ => None,
        };

        Some((spell, next_words))
    }
}

fn extract_json_string(json: &str, key: &str) -> Option<String> {
    let pattern = format!("\"{}\":\"", key);
    let start = json.find(&pattern)? + pattern.len();
    let rest = &json[start..];
    let mut out = String::new();
    let mut escaped = false;
    for ch in rest.chars() {
        if escaped {
            out.push(ch);
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == '"' {
            return Some(out);
        } else {
            out.push(ch);
        }
    }
    None
}

fn extract_json_usize(json: &str, key: &str) -> Option<usize> {
    let pattern = format!("\"{}\":", key);
    let start = json.find(&pattern)? + pattern.len();
    let rest = json[start..].trim_start();
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse::<usize>().ok()
}

fn extract_json_string_array(json: &str, key: &str) -> Vec<String> {
    let pattern = format!("\"{}\":[", key);
    let Some(pos) = json.find(&pattern) else {
        return Vec::new();
    };
    let rest = &json[pos + pattern.len()..];
    let Some(end) = rest.find(']') else {
        return Vec::new();
    };
    let inner = &rest[..end];
    let mut results = Vec::new();
    let mut in_str = false;
    let mut current = String::new();
    let mut escaped = false;

    for ch in inner.chars() {
        if !in_str {
            if ch == '"' {
                in_str = true;
                current.clear();
            }
        } else if escaped {
            current.push(ch);
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == '"' {
            in_str = false;
            let trimmed = current.trim().to_string();
            if !trimmed.is_empty() {
                results.push(trimmed);
            }
        } else {
            current.push(ch);
        }
    }
    results
}

/// Evaluates contextual spell-checking and next-word predictions synchronously
/// using the built-in bilingual (Vietnamese + English + Code) language model rules.
pub fn analyze_context_builtin(context: &str) -> AgentSuggestion {
    let trimmed = context.trim_end();
    if trimmed.is_empty() {
        return AgentSuggestion {
            spell_correction: None,
            next_words: Vec::new(),
            source: AgentSource::BuiltInHeuristic,
        };
    }

    let words: Vec<&str> = trimmed.split_whitespace().collect();
    if words.is_empty() {
        return AgentSuggestion {
            spell_correction: None,
            next_words: Vec::new(),
            source: AgentSource::BuiltInHeuristic,
        };
    }

    let last_word = words[words.len() - 1];
    let prev_word = if words.len() >= 2 {
        Some(words[words.len() - 2])
    } else {
        None
    };

    // 1. Check 2-word compound spelling/homophone errors (Vietnamese & English)
    let mut spell_correction = None;
    if let Some(pw) = prev_word {
        let pair = format!("{} {}", pw, last_word);
        if let Some(fixed_pair) = check_compound_spell_error(&pair) {
            spell_correction = Some(SpellCorrection {
                original: pair,
                corrected: fixed_pair,
                replace_word_count: 2,
            });
        }
    }

    // 2. Check single-word spelling error (English typos & Vietnamese malformed/unaccented words in context)
    if spell_correction.is_none()
        && let Some(fixed_single) = check_single_word_spell_error(prev_word, last_word)
    {
        spell_correction = Some(SpellCorrection {
            original: last_word.to_string(),
            corrected: fixed_single,
            replace_word_count: 1,
        });
    }

    // 3. Predict top-3 next words based on the effective context (after applying any correction)
    let effective_last = spell_correction
        .as_ref()
        .and_then(|c| c.corrected.split_whitespace().last())
        .unwrap_or(last_word);
    let effective_prev = if let Some(ref c) = spell_correction
        && c.replace_word_count == 2
    {
        c.corrected.split_whitespace().next()
    } else {
        prev_word
    };

    let next_words = predict_next_words(effective_prev, effective_last);

    AgentSuggestion {
        spell_correction,
        next_words,
        source: AgentSource::BuiltInHeuristic,
    }
}

fn check_compound_spell_error(pair: &str) -> Option<String> {
    let lower = pair.to_lowercase();
    let fixed = match lower.as_str() {
        // Common Vietnamese compound spelling & tone mistakes
        "bài toan" | "bai toán" | "bai toan" => "bài toán",
        "chương trinh" | "chuong trình" | "chuong trinh" => "chương trình",
        "hệ thong" | "he thống" | "he thong" => "hệ thống",
        "dữ lệu" | "dữ liêu" | "du liệu" => "dữ liệu",
        "phần mêm" | "phan mềm" | "phần mền" => "phần mềm",
        "ứng dung" | "ưng dụng" => "ứng dụng",
        "ngôn ngư" | "ngon ngữ" => "ngôn ngữ",
        "lập trinh" | "lâp trình" => "lập trình",
        "máy tinh" | "may tính" => "máy tính",
        "môi trương" | "moi trường" => "môi trường",
        "tài nguyên" if pair == "tài nguyên" => return None,
        "tai nguyên" | "tài nguyen" => "tài nguyên",
        "kiểm thư" | "kiem thử" => "kiểm thử",
        "triển khải" => "triển khai",
        "bổ xung" => "bổ sung",
        "sắc xuất" | "xác xuất" | "sác suất" => "xác suất",
        "chuẩn đoán" => "chẩn đoán",
        "sáng lạng" | "xán lạng" => "xán lạn",
        "thăm quan" => "tham quan",
        "ngỉ ngơi" | "nghĩ ngơi" => "nghỉ ngơi",
        "suy nghỉ" => "suy nghĩ",
        "xử lí" | "sử lý" | "sử lí" => "xử lý",
        "quản lí" => "quản lý",
        "vật lí" => "vật lý",
        "hợp lí" => "hợp lý",
        "đồng bộ hoá" => "đồng bộ hóa",
        "tối ưu hoá" => "tối ưu hóa",
        "cảm on" | "cam ơn" => "cảm ơn",
        "xin chao" => "xin chào",
        "xin lôi" | "xin lổi" => "xin lỗi",
        "việt nam" if pair == "việt nam" => "Việt Nam",
        "hà nội" if pair == "hà nội" => "Hà Nội",
        _ => return None,
    };

    // Preserve capitalized first letter if user capitalized it
    if pair.chars().next().map(|c| c.is_uppercase()).unwrap_or(false)
        && fixed != "Việt Nam"
        && fixed != "Hà Nội"
    {
        let mut chars = fixed.chars();
        if let Some(first) = chars.next() {
            let cap: String = first.to_uppercase().chain(chars).collect();
            if cap != pair {
                return Some(cap);
            }
        }
    }

    if fixed != pair {
        Some(fixed.to_string())
    } else {
        None
    }
}

fn check_single_word_spell_error(prev_word: Option<&str>, word: &str) -> Option<String> {
    let lower = word.to_lowercase();

    // 1. Common English & Developer typos
    let en_fixed = match lower.as_str() {
        "teh" => Some("the"),
        "recieve" => Some("receive"),
        "seperate" => Some("separate"),
        "occured" => Some("occurred"),
        "definately" => Some("definitely"),
        "enviroment" => Some("environment"),
        "arguement" => Some("argument"),
        "strng" | "stirng" => Some("string"),
        "funtion" | "fuction" | "funciton" => Some("function"),
        "retun" | "retrun" => Some("return"),
        "improt" => Some("import"),
        "exprot" => Some("export"),
        "asycn" => Some("async"),
        "stuct" | "sturct" => Some("struct"),
        "implemnet" => Some("implement"),
        "conection" => Some("connection"),
        "mesage" => Some("message"),
        "repsonse" | "resonse" => Some("response"),
        "reqeust" => Some("request"),
        "calback" => Some("callback"),
        "vaiable" | "varible" => Some("variable"),
        "pacakge" => Some("package"),
        "ubutnu" => Some("Ubuntu"),
        _ => None,
    };

    if let Some(fixed) = en_fixed {
        if word.chars().next().map(|c| c.is_uppercase()).unwrap_or(false) {
            let mut chars = fixed.chars();
            if let Some(first) = chars.next() {
                return Some(first.to_uppercase().chain(chars).collect());
            }
        }
        return Some(fixed.to_string());
    }

    // 2. Common single-word Vietnamese spelling mistakes (e.g., ng-/ngh-, g-/gh-, k-/c-)
    let vn_fixed = match lower.as_str() {
        "ngỉ" => Some("nghỉ"),
        "ngĩ" => Some("nghĩ"),
        "ngề" => Some("nghề"),
        "ngiệp" => Some("nghiệp"),
        "ngiên" => Some("nghiên"),
        "ngiêng" => Some("nghiêng"),
        "ngiệm" => Some("nghiệm"),
        "gế" => Some("ghế"),
        "gép" => Some("ghép"),
        "gét" => Some("ghét"),
        "gĩ" => Some("nghĩ"),
        "kỉ" if prev_word.map(|p| p.eq_ignore_ascii_case("thế")).unwrap_or(false) => Some("kỷ"),
        "lệu" if prev_word.map(|p| p.to_lowercase() == "dữ").unwrap_or(false) => Some("liệu"),
        _ => None,
    };

    if let Some(fixed) = vn_fixed {
        if word.chars().next().map(|c| c.is_uppercase()).unwrap_or(false) {
            let mut chars = fixed.chars();
            if let Some(first) = chars.next() {
                return Some(first.to_uppercase().chain(chars).collect());
            }
        }
        return Some(fixed.to_string());
    }

    None
}

fn predict_next_words(prev_word: Option<&str>, last_word: &str) -> Vec<String> {
    let lower_last = last_word.to_lowercase();
    let lower_prev = prev_word.map(|w| w.to_lowercase()).unwrap_or_default();

    // 1. Check 2-word bigram context first
    let pair = format!("{} {}", lower_prev, lower_last);
    let bigram_preds: Option<&[&str]> = match pair.as_str() {
        "xin chào" => Some(&["bạn", "mọi người", "anh"]),
        "cảm ơn" => Some(&["bạn", "nhiều", "anh"]),
        "lập trình" => Some(&["viên", "hệ thống", "ứng dụng"]),
        "hệ thống" => Some(&["hoạt động", "bộ gõ", "Ubuntu"]),
        "ứng dụng" => Some(&["trên", "máy tính", "di động"]),
        "bộ gõ" => Some(&["tiếng Việt", "Telex", "IBus"]),
        "tiếng việt" => Some(&["trên", "chuẩn", "không"]),
        "kiểm tra" => Some(&["chính tả", "lỗi", "dữ liệu"]),
        "chính tả" => Some(&["tiếng Việt", "tự động", "theo"]),
        "dữ liệu" => Some(&["đầu vào", "người dùng", "hệ thống"]),
        "môi trường" => Some(&["làm việc", "phát triển", "Linux"]),
        "trí tuệ" => Some(&["nhân tạo", "con người"]),
        "machine learning" => Some(&["model", "inference", "pipeline"]),
        "input method" => Some(&["engine", "framework", "protocol"]),
        "open source" => Some(&["project", "software", "community"]),
        _ => None,
    };

    if let Some(preds) = bigram_preds {
        return preds.iter().map(|s| s.to_string()).collect();
    }

    // 2. Single-word context predictions (Vietnamese, English & Rust/Code)
    let unigram_preds: Option<&[&str]> = match lower_last.as_str() {
        // Vietnamese context predictions
        "xin" => Some(&["chào", "lỗi", "cảm ơn"]),
        "chào" => Some(&["bạn", "buổi sáng", "mọi người"]),
        "cảm" => Some(&["ơn", "thấy", "nhận"]),
        "tôi" | "mình" => Some(&["đang", "muốn", "cần"]),
        "chúng" => Some(&["tôi", "ta", "mình"]),
        "đang" => Some(&["làm", "gõ", "phát triển"]),
        "không" => Some(&["thể", "cần", "bị"]),
        "được" => Some(&["sử dụng", "tích hợp", "hỗ trợ"]),
        "trong" => Some(&["quá trình", "hệ thống", "ứng dụng"]),
        "trên" => Some(&["Ubuntu", "Linux", "màn hình"]),
        "với" => Some(&["các", "những", "mọi"]),
        "những" | "các" => Some(&["ứng dụng", "tính năng", "từ"]),
        "lập" => Some(&["trình", "tức", "kế hoạch"]),
        "phát" => Some(&["triển", "hiện", "sinh"]),
        "kiểm" => Some(&["tra", "thử", "soát"]),
        "chương" => Some(&["trình", "mục", "đầu"]),
        "hệ" => Some(&["thống", "điều hành", "sinh thái"]),
        "dữ" => Some(&["liệu", "kiện"]),
        "ngôn" => Some(&["ngữ", "từ"]),
        "máy" => Some(&["tính", "ảo", "chủ"]),
        "phần" => Some(&["mềm", "cứng", "lớn"]),
        "tốc" => Some(&["độ", "hành"]),
        "hiệu" => Some(&["năng", "quả", "suất"]),
        "tương" => Some(&["thích", "tác", "tự"]),
        "hoạt" => Some(&["động", "hóa"]),
        "xử" => Some(&["lý", "phạt"]),
        "quản" => Some(&["lý", "trị"]),
        "nghiên" => Some(&["cứu", "ngẫm"]),
        "thực" => Some(&["hiện", "tế", "thi"]),
        "tự" => Some(&["động", "nhiên", "do"]),
        "hỗ" => Some(&["trợ", "tương"]),
        "cài" => Some(&["đặt", "cấu hình"]),
        "sử" => Some(&["dụng", "sách"]),
        "gợi" => Some(&["ý", "nhớ", "mở"]),
        "ngữ" => Some(&["cảnh", "pháp", "nghĩa"]),
        "bài" => Some(&["toán", "viết", "kiểm tra"]),
        "kết" => Some(&["quả", "nối", "thúc"]),
        "thông" => Some(&["tin", "minh", "báo"]),
        // English & Programming context predictions
        "the" => Some(&["system", "application", "user"]),
        "this" => Some(&["is", "function", "module"]),
        "can" => Some(&["be", "use", "run"]),
        "will" => Some(&["be", "automatically", "return"]),
        "should" => Some(&["be", "work", "return"]),
        "please" => Some(&["check", "make", "use"]),
        "async" => Some(&["fn", "move", "await"]),
        "pub" => Some(&["fn", "struct", "enum"]),
        "let" => Some(&["mut", "result", "value"]),
        "return" => Some(&["Ok(())", "false", "true"]),
        "import" => Some(&["from", "as"]),
        _ => None,
    };

    if let Some(preds) = unigram_preds {
        return preds.iter().map(|s| s.to_string()).collect();
    }

    Vec::new()
}

/// Asynchronous non-blocking AI Typing Agent powered by `onnx-community/Qwen2.5-0.5B-Instruct`
/// with built-in instant bilingual fallback.
pub struct TypingAgent {
    tx: SyncSender<String>,
    latest_suggestion: Arc<Mutex<Option<AgentSuggestion>>>,
}

impl Default for TypingAgent {
    fn default() -> Self {
        Self::new()
    }
}

impl TypingAgent {
    pub fn new() -> Self {
        let (tx, rx): (SyncSender<String>, Receiver<String>) = mpsc::sync_channel(8);
        let latest_suggestion = Arc::new(Mutex::new(None));
        let shared_suggestion = Arc::clone(&latest_suggestion);

        thread::spawn(move || {
            let mut qwen_worker = QwenWorkerProcess::try_spawn();
            while let Ok(mut context) = rx.recv() {
                // Drain channel to only process the most recent typing context
                while let Ok(newer) = rx.try_recv() {
                    context = newer;
                }

                let mut suggestion = analyze_context_builtin(&context);

                if let Some(ref mut worker) = qwen_worker {
                    if let Some((qwen_spell, qwen_next)) = worker.query(&context) {
                        if suggestion.spell_correction.is_none()
                            && let Some((orig, fix, n)) = qwen_spell
                        {
                            suggestion.spell_correction = Some(SpellCorrection {
                                original: orig,
                                corrected: fix,
                                replace_word_count: n,
                            });
                            suggestion.source = AgentSource::QwenOnnx;
                        }
                        if !qwen_next.is_empty() {
                            for w in qwen_next {
                                if !suggestion.next_words.contains(&w)
                                    && suggestion.next_words.len() < 3
                                {
                                    suggestion.next_words.push(w);
                                }
                            }
                            suggestion.source = AgentSource::QwenOnnx;
                        }
                    } else {
                        qwen_worker = None;
                    }
                }

                if let Ok(mut guard) = shared_suggestion.lock() {
                    *guard = if suggestion.is_empty() {
                        None
                    } else {
                        Some(suggestion)
                    };
                }
            }
        });

        Self {
            tx,
            latest_suggestion,
        }
    }

    /// Evaluates context immediately on the calling thread for instant feedback on Space/Idle,
    /// and also dispatches to the background `Qwen2.5-0.5B-Instruct` ONNX worker if active.
    pub fn analyze_context(&self, context: &str) -> Option<AgentSuggestion> {
        let fast = analyze_context_builtin(context);
        let _ = self.tx.try_send(context.to_string());

        if !fast.is_empty() {
            if let Ok(mut guard) = self.latest_suggestion.lock() {
                *guard = Some(fast.clone());
            }
            return Some(fast);
        }

        if let Ok(guard) = self.latest_suggestion.lock() {
            return guard.clone();
        }
        None
    }

    pub fn take_latest_suggestion(&self) -> Option<AgentSuggestion> {
        if let Ok(mut guard) = self.latest_suggestion.lock() {
            guard.take()
        } else {
            None
        }
    }

    pub fn get_latest_suggestion(&self) -> Option<AgentSuggestion> {
        if let Ok(guard) = self.latest_suggestion.lock() {
            guard.clone()
        } else {
            None
        }
    }

    pub fn clear(&self) {
        if let Ok(mut guard) = self.latest_suggestion.lock() {
            *guard = None;
        }
    }
}
