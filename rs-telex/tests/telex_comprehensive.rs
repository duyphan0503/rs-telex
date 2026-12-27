use rs_telex::telex::{TelexAction, TelexBuffer};

fn type_string(input: &str) -> String {
    let mut buf = TelexBuffer::new();
    let mut out = String::new();
    for ch in input.chars() {
        match buf.process_char(ch) {
            TelexAction::PassThrough(c) if c != '\0' => out.push(c),
            TelexAction::Replace {
                backspaces,
                new_text,
            } => {
                for _ in 0..backspaces {
                    out.pop();
                }
                out.push_str(&new_text);
            }
            _ => {}
        }
    }
    out
}

#[test]
fn test_tone_placement_comprehensive() {
    // Open syllables (Unikey standard placement)
    assert_eq!(type_string("hoaf"), "hòa");
    assert_eq!(type_string("hoef"), "hòe");
    assert_eq!(type_string("thuyr"), "thủy");
    assert_eq!(type_string("thuys"), "thúy");
    assert_eq!(type_string("uys"), "úy");

    // Initial "qu" and "gi" clusters
    assert_eq!(type_string("quyf"), "quỳ");
    assert_eq!(type_string("quys"), "quý");
    assert_eq!(type_string("quyeenf"), "quyền");
    assert_eq!(type_string("quyeets"), "quyết");
    assert_eq!(type_string("gif"), "gì");
    assert_eq!(type_string("gir"), "gỉ");
    assert_eq!(type_string("gieengs"), "giếng");
    assert_eq!(type_string("giuwax"), "giữa");
    assert_eq!(type_string("giaf"), "già");

    // Complex triphthongs and diphthongs
    assert_eq!(type_string("khuyur"), "khuỷu");
    assert_eq!(type_string("khuaays"), "khuấy");
    assert_eq!(type_string("ngoawnf"), "ngoằn");
    assert_eq!(type_string("ngoanwf"), "ngoằn");
    assert_eq!(type_string("ngoeof"), "ngoèo");
    assert_eq!(type_string("khoeof"), "khoèo");
    assert_eq!(type_string("ngoeoj"), "ngoẹo");
    assert_eq!(type_string("nguwowif"), "người");
    assert_eq!(type_string("nguowif"), "người");
    assert_eq!(type_string("thuowng"), "thương");
    assert_eq!(type_string("thuwong"), "thương");
    assert_eq!(type_string("huowu"), "hươu");
    assert_eq!(type_string("huwou"), "hươu");
    assert_eq!(type_string("ruowuj"), "rượu");
    assert_eq!(type_string("tieeus"), "tiếu");
    assert_eq!(type_string("yeeus"), "yếu");
    assert_eq!(type_string("ngoaif"), "ngoài");
    assert_eq!(type_string("khoays"), "khoáy");
    assert_eq!(type_string("cuoois"), "cuối");
    assert_eq!(type_string("cuowif"), "cười");
    assert_eq!(type_string("khuya"), "khuya");
    assert_eq!(type_string("khuyeen"), "khuyên");
}

#[test]
fn test_vowel_and_consonant_transforms() {
    assert_eq!(type_string("ww"), "ư");
    assert_eq!(type_string("WW"), "Ư");
    assert_eq!(type_string("uw"), "ư");
    assert_eq!(type_string("ow"), "ơ");
    assert_eq!(type_string("aw"), "ă");
    assert_eq!(type_string("uow"), "ươ");
    assert_eq!(type_string("uwow"), "ươ");
    assert_eq!(type_string("aa"), "â");
    assert_eq!(type_string("ee"), "ê");
    assert_eq!(type_string("oo"), "ô");
    assert_eq!(type_string("dd"), "đ");
    assert_eq!(type_string("uwo"), "ưo");
    assert_eq!(type_string("uwon"), "ươn");
    assert_eq!(type_string("uwong"), "ương");
    assert_eq!(type_string("uwofn"), "ườn");
}

#[test]
fn test_undo_and_double_key_escape() {
    assert_eq!(type_string("aaa"), "aa");
    assert_eq!(type_string("eee"), "ee");
    assert_eq!(type_string("ooo"), "oo");
    assert_eq!(type_string("ddd"), "dd");
    assert_eq!(type_string("www"), "www");
    assert_eq!(type_string("WWW"), "WWW");
    assert_eq!(type_string("ass"), "as");
    assert_eq!(type_string("aff"), "af");
    assert_eq!(type_string("arr"), "ar");
    assert_eq!(type_string("axx"), "ax");
    assert_eq!(type_string("ajj"), "aj");
    assert_eq!(type_string("zz"), "zz");
    assert_eq!(type_string("aasz"), "â");
}

#[test]
fn test_english_and_code_words() {
    assert_eq!(type_string("windows"), "windows");
    assert_eq!(type_string("software"), "software");
    assert_eq!(type_string("browser"), "browser");
    assert_eq!(type_string("google"), "google");
    assert_eq!(type_string("rust"), "rust");
    assert_eq!(type_string("telex"), "telex");
    assert_eq!(type_string("wood"), "wood");
    assert_eq!(type_string("good"), "good");
    assert_eq!(type_string("book"), "book");
    assert_eq!(type_string("add"), "add");
    assert_eq!(type_string("rss"), "rss");
    assert_eq!(type_string("css"), "css");

    // Typing "card", "hard", "park" both directly and with manual Telex tone-undo ("carrd", "harrd", "parrk")
    assert_eq!(type_string("card"), "card");
    assert_eq!(type_string("carrd"), "card");
    assert_eq!(type_string("hard"), "hard");
    assert_eq!(type_string("harrd"), "hard");
    assert_eq!(type_string("park"), "park");
    assert_eq!(type_string("parrk"), "park");
    assert_eq!(type_string("word"), "word");
}

#[test]
fn test_case_preservation_comprehensive() {
    assert_eq!(type_string("HOAF"), "HÒA");
    assert_eq!(type_string("Hoaf"), "Hòa");
    assert_eq!(type_string("NGUWOWIF"), "NGƯỜI");
    assert_eq!(type_string("Nguwowif"), "Người");
    assert_eq!(type_string("QUYEENF"), "QUYỀN");
    assert_eq!(type_string("Quyeenf"), "Quyền");
    assert_eq!(type_string("GIEENGS"), "GIẾNG");
    assert_eq!(type_string("Gieengs"), "Giếng");
    assert_eq!(type_string("DDUOWCJ"), "ĐƯỢC");
    assert_eq!(type_string("Dduowcj"), "Được");
}

#[test]
fn test_backspace_behavior() {
    let mut buf = TelexBuffer::new();
    for ch in "vieetj".chars() {
        buf.process_char(ch);
    }
    assert_eq!(buf.composed, "việt");

    // Pop 't' -> "việ", tone still Nang
    assert_eq!(buf.pop_char(), Some('t'));
    assert_eq!(buf.composed, "việ");

    // Pop 'ệ' -> "vi", tone cleared
    assert_eq!(buf.pop_char(), Some('ệ'));
    assert_eq!(buf.composed, "vi");

    // Type 'e', 'e', 'n', 's' -> "viến"
    for ch in "eens".chars() {
        buf.process_char(ch);
    }
    assert_eq!(buf.composed, "viến");

    // Pop everything -> empty
    while buf.pop_char().is_some() {}
    assert!(buf.is_empty());
}

#[test]
fn test_backspace_rebases_raw_text_without_resurrecting_deleted_characters() {
    let mut buf = TelexBuffer::new();
    for ch in "tieengs".chars() {
        buf.process_char(ch);
    }
    assert_eq!(buf.composed, "tiếng");
    assert_eq!(buf.pop_char(), Some('g'));
    assert_eq!(buf.composed, "tiến");
    assert_eq!(buf.raw, "tieens");

    let mut buf = TelexBuffer::new();
    for ch in "toans".chars() {
        buf.process_char(ch);
    }
    assert_eq!(buf.composed, "toán");
    assert_eq!(buf.pop_char(), Some('n'));
    assert_eq!(buf.composed, "toá");
    assert_eq!(buf.raw, "toas");
}

#[test]
fn test_punctuation_and_word_boundaries() {
    assert_eq!(
        type_string("Xin chaof, thees giois! (2026)"),
        "Xin chào, thế giói! (2026)"
    );
    assert_eq!(
        type_string("Tooi ddang duwngf rust & telex."),
        "Tôi đang dừng rust & telex."
    );
}

#[test]
fn test_consecutive_x_and_repeated_tone_keys() {
    // Consecutive 'x' characters must not be swallowed
    assert_eq!(type_string("x"), "x");
    assert_eq!(type_string("xx"), "xx");
    assert_eq!(type_string("xxx"), "xxx");
    assert_eq!(type_string("xxxx"), "xxxx");
    assert_eq!(type_string("XXX"), "XXX");
    assert_eq!(type_string("Xxx"), "Xxx");

    // Repeated 'x' after vowels (tone apply -> undo -> literal append)
    assert_eq!(type_string("ax"), "ã");
    assert_eq!(type_string("axx"), "ax");
    assert_eq!(type_string("axxx"), "axx");
    assert_eq!(type_string("ox"), "õ");
    assert_eq!(type_string("oxx"), "ox");
    assert_eq!(type_string("oxxx"), "oxx");

    // Normal Vietnamese words starting with 'x' still work
    assert_eq!(type_string("xin"), "xin");
    assert_eq!(type_string("xax"), "xã");
    assert_eq!(type_string("xanh"), "xanh");

    // Existing consonant-cluster stray tone swallowing still works
    assert_eq!(type_string("chf"), "ch");
    assert_eq!(type_string("nghx"), "ngh");
}

#[test]
fn test_out_of_order_and_late_diacritics() {
    assert_eq!(type_string("loixo"), "lỗi");
    assert_eq!(type_string("looix"), "lỗi");
    assert_eq!(type_string("loiox"), "lỗi");
    assert_eq!(type_string("thuowngf"), "thường");
    assert_eq!(type_string("thuowfng"), "thường");
    assert_eq!(type_string("nguwowif"), "người");
    assert_eq!(type_string("nguwoif"), "người");
    assert_eq!(type_string("vieetj"), "việt");
    assert_eq!(type_string("tieengs"), "tiếng");
    assert_eq!(type_string("tieesng"), "tiếng");
    assert_eq!(type_string("tieensg"), "tiếng");
    assert_eq!(type_string("quyeenf"), "quyền");
    assert_eq!(type_string("quyeefn"), "quyền");
    assert_eq!(type_string("giuwax"), "giữa");
    assert_eq!(type_string("giuawx"), "giữa");
    assert_eq!(type_string("duwowngf"), "dường");
    assert_eq!(type_string("duowngf"), "dường");
}

#[test]
fn test_full_vietnamese_sentences() {
    assert_eq!(
        type_string("Tooi ddang gox tieengs Vieetj treen Linux bawngf rs-telex."),
        "Tôi đang gõ tiếng Việt trên Linux bằng rs-telex."
    );
    assert_eq!(
        type_string("Con dduowngf ngoawnf ngoeof giuwax ruwngf xuaan."),
        "Con đường ngoằn ngoèo giữa rừng xuân."
    );
    assert_eq!(
        type_string("Nguowif Vieetj Nam yeeu thuowng ddaast nuowcs."),
        "Người Việt Nam yêu thương đất nước."
    );
    assert_eq!(
        type_string("Khuyur tay cuar anh aays bij ddau."),
        "Khuỷu tay của anh ấy bị đau."
    );
}

#[test]
fn test_common_english_and_programming_words() {
    // Common English & programming words that do not collide with valid Vietnamese Telex spellings
    // (note: "list"->"lít", "last"->"lát", "rest"->"rét", "best"->"bét", "must"->"mút", "max"->"mã", "box"->"bõ"
    // are intentionally valid Vietnamese words in Telex)
    let words = [
        "card", "word", "hard", "park", "mark", "dark", "start", "part",
        "form", "fork", "work", "port", "sort", "short", "world", "first",
        "test", "fast", "just",
        "next", "text", "exit", "fix", "min", "git",
        "commit", "push", "pull", "cargo", "rust", "async", "await",
        "struct", "impl", "match", "enum", "serde", "tokio", "ibus",
        "wayland", "terminal", "linux", "ubuntu", "firefox", "chrome",
        "vscode", "python", "server", "client", "http", "https",
        "localhost", "json", "yaml", "toml", "html", "css", "sql",
    ];
    for word in words {
        assert_eq!(type_string(word), word, "English/code word mangled: {word}");
    }
}

#[test]
fn test_reported_unambiguous_english_and_code_tokens() {
    for word in [
        "await", "loop", "push", "merge", "useEffect", "www", "chown",
        "data", "list",
    ] {
        assert_eq!(type_string(word), word, "reported token changed: {word}");
    }
}

#[test]
fn test_ambiguous_tokens_keep_vietnamese_telex_behavior() {
    assert_eq!(type_string("bar"), "bả");
    assert_eq!(type_string("us"), "ú");
    assert_eq!(type_string("ref"), "rè");
    assert_eq!(type_string("pass"), "pas");
}

#[test]
fn test_tone_overwrite_undo_and_double_key_escapes() {
    // Tone overwrite chain: s -> f -> r -> x -> j -> z
    assert_eq!(type_string("asfrxj"), "ạ");
    assert_eq!(type_string("asfrxjz"), "a");
    assert_eq!(type_string("aasfrxjz"), "â");

    // Double-key escapes
    assert_eq!(type_string("aww"), "aw");
    assert_eq!(type_string("oww"), "ow");
    assert_eq!(type_string("uww"), "uw");
    assert_eq!(type_string("zzz"), "zzz");
}

#[test]
fn test_caps_and_identifier_styles() {
    assert_eq!(type_string("VIEETJ NAM"), "VIỆT NAM");
    assert_eq!(type_string("HAF NOOIJ"), "HÀ NỘI");
    assert_eq!(type_string("DDAF NAWNGX"), "ĐÀ NẴNG");
    assert_eq!(type_string("LOOIX"), "LỖI");
    assert_eq!(type_string("DDUOWCJ"), "ĐƯỢC");
    assert_eq!(type_string("NGUWOWIF"), "NGƯỜI");
    assert_eq!(type_string("camelCaseVar"), "camelCaseVar");
    assert_eq!(type_string("snake_case_var"), "snake_case_var");
    assert_eq!(type_string("UPPER_CASE_CONST"), "UPPER_CASE_CONST");
}
