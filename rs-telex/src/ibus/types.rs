use std::collections::HashMap;
use zvariant::{Structure, StructureBuilder, Value};

// Standard IBus Key Codes, Hardware Keycodes (evdev), and Masks
pub const IBUS_KEY_BACKSPACE: u32 = 0xff08;
pub const IBUS_KEYCODE_BACKSPACE: u32 = 14;
pub const IBUS_KEY_TAB: u32 = 0xff09;
pub const IBUS_KEY_RETURN: u32 = 0xff0d;
pub const IBUS_KEY_ESCAPE: u32 = 0xff1b;
pub const IBUS_KEY_DELETE: u32 = 0xffff;
pub const IBUS_KEY_SPACE: u32 = 0x0020;
pub const IBUS_KEY_CAPS_LOCK: u32 = 0xffe5;
pub const IBUS_KEY_SHIFT_L: u32 = 0xffe1;
pub const IBUS_KEY_SHIFT_R: u32 = 0xffe2;
pub const IBUS_KEY_CONTROL_L: u32 = 0xffe3;
pub const IBUS_KEY_CONTROL_R: u32 = 0xffe4;
pub const IBUS_KEY_ALT_L: u32 = 0xffe9;
pub const IBUS_KEY_ALT_R: u32 = 0xffea;
pub const IBUS_KEY_SUPER_L: u32 = 0xffeb;
pub const IBUS_KEY_SUPER_R: u32 = 0xffec;

pub const IBUS_KEY_LEFT: u32 = 0xff51;
pub const IBUS_KEY_UP: u32 = 0xff52;
pub const IBUS_KEY_RIGHT: u32 = 0xff53;
pub const IBUS_KEY_DOWN: u32 = 0xff54;
pub const IBUS_KEY_ISO_LEFT_TAB: u32 = 0xfe20;
pub const IBUS_KEY_KP_SPACE: u32 = 0xff80;
pub const IBUS_KEY_KP_TAB: u32 = 0xff89;
pub const IBUS_KEY_KP_ENTER: u32 = 0xff8d;
pub const IBUS_KEY_KP_HOME: u32 = 0xff95;
pub const IBUS_KEY_KP_DELETE: u32 = 0xff9f;
pub const IBUS_KEY_KP_MULTIPLY: u32 = 0xffaa;
pub const IBUS_KEY_KP_DECIMAL: u32 = 0xffae;
pub const IBUS_KEY_KP_DIVIDE: u32 = 0xffaf;
pub const IBUS_KEY_KP_0: u32 = 0xffb0;
pub const IBUS_KEY_KP_9: u32 = 0xffb9;
pub const IBUS_KEY_KP_EQUAL: u32 = 0xffbd;

pub const IBUS_RELEASE_MASK: u32 = 1 << 30;
pub const IBUS_SHIFT_MASK: u32 = 1 << 0;
pub const IBUS_LOCK_MASK: u32 = 1 << 1;
pub const IBUS_CONTROL_MASK: u32 = 1 << 2;
pub const IBUS_MOD1_MASK: u32 = 1 << 3; // Alt
pub const IBUS_MOD2_MASK: u32 = 1 << 4; // NumLock
pub const IBUS_MOD4_MASK: u32 = 1 << 6; // Super/Meta on X11/Wayland
pub const IBUS_FORWARD_MASK: u32 = 1 << 25;
pub const IBUS_IGNORED_MASK: u32 = IBUS_FORWARD_MASK;
pub const IBUS_SUPER_MASK: u32 = 1 << 26;
pub const IBUS_META_MASK: u32 = 1 << 28;

// Client Capabilities
pub const IBUS_CAP_PREEDIT_TEXT: u32 = 1 << 0;
pub const IBUS_CAP_AUXILIARY_TEXT: u32 = 1 << 1;
pub const IBUS_CAP_LOOKUP_TABLE: u32 = 1 << 2;
pub const IBUS_CAP_FOCUS: u32 = 1 << 3;
pub const IBUS_CAP_PROPERTY: u32 = 1 << 4;
pub const IBUS_CAP_SURROUNDING_TEXT: u32 = 1 << 5;

// Preedit Underline Attributes & Mode
pub const IBUS_ATTR_TYPE_UNDERLINE: u32 = 1;
pub const IBUS_ATTR_UNDERLINE_NONE: u32 = 0;
pub const IBUS_ENGINE_PREEDIT_CLEAR: u32 = 0;
pub const IBUS_ENGINE_PREEDIT_COMMIT: u32 = 1;

// Bus and Interface names
pub const IBUS_SERVICE: &str = "org.freedesktop.IBus";
pub const IBUS_PATH: &str = "/org/freedesktop/IBus";
pub const IBUS_INTERFACE: &str = "org.freedesktop.IBus";
pub const IBUS_FACTORY_PATH: &str = "/org/freedesktop/IBus/Factory";
pub const IBUS_FACTORY_INTERFACE: &str = "org.freedesktop.IBus.Factory";
pub const IBUS_ENGINE_INTERFACE: &str = "org.freedesktop.IBus.Engine";

pub const ENGINE_NAME: &str = "rs-telex";
pub const COMPONENT_NAME: &str = "org.freedesktop.IBus.rs-telex";

/// Builds an `IBusText` D-Bus value for CommitText.
///
/// Signature: `(sa{sv}sv)` containing:
/// - "IBusText"
/// - attachments dict
/// - actual text string
/// - "IBusAttrList" struct
pub fn make_ibus_text(text: &str) -> Value<'static> {
    let empty_attachments: HashMap<String, Value<'static>> = HashMap::new();
    let empty_attrs: Vec<Value<'static>> = Vec::new();

    let attr_list = Structure::from((
        "IBusAttrList".to_string(),
        empty_attachments.clone(),
        empty_attrs,
    ));

    let text_struct = Structure::from((
        "IBusText".to_string(),
        empty_attachments,
        text.to_string(),
        Value::from(attr_list),
    ));

    Value::from(text_struct)
}

/// Builds an `IBusText` with explicit `IBUS_ATTR_UNDERLINE_NONE` (no underline) for PreeditText.
pub fn make_ibus_preedit_text(text: &str) -> Value<'static> {
    let empty_attachments: HashMap<String, Value<'static>> = HashMap::new();
    let no_underline_attr = Structure::from((
        "IBusAttribute".to_string(),
        empty_attachments.clone(),
        IBUS_ATTR_TYPE_UNDERLINE,
        IBUS_ATTR_UNDERLINE_NONE,
        0u32,                        // start_index
        text.chars().count() as u32, // end_index
    ));

    let attr_list = Structure::from((
        "IBusAttrList".to_string(),
        empty_attachments.clone(),
        vec![Value::from(no_underline_attr)],
    ));

    let text_struct = Structure::from((
        "IBusText".to_string(),
        empty_attachments,
        text.to_string(),
        Value::from(attr_list),
    ));

    Value::from(text_struct)
}

/// Extracts the plain UTF-8 string from an incoming `IBusText` D-Bus `Value`.
pub fn extract_ibus_text(val: &Value<'_>) -> Option<String> {
    match val {
        Value::Structure(s) => {
            let fields = s.fields();
            if fields.len() >= 3 {
                match &fields[2] {
                    Value::Str(text) => Some(text.to_string()),
                    Value::Value(inner) => {
                        if let Value::Str(text) = inner.as_ref() {
                            Some(text.to_string())
                        } else {
                            None
                        }
                    }
                    _ => None,
                }
            } else {
                None
            }
        }
        Value::Value(inner) => extract_ibus_text(inner),
        _ => None,
    }
}

/// Builds an `IBusEngineDesc` D-Bus value.
///
/// Signature: `(sa{sv}ssssssssussssssss)`
pub fn make_engine_desc() -> Value<'static> {
    let empty_attachments: HashMap<String, Value<'static>> = HashMap::new();
    let desc = StructureBuilder::new()
        .append_field(Value::from("IBusEngineDesc".to_string()))
        .append_field(Value::from(empty_attachments))
        .append_field(Value::from(ENGINE_NAME.to_string()))
        .append_field(Value::from("Telex".to_string()))
        .append_field(Value::from(
            "Vietnamese Telex Input Method (Rust)".to_string(),
        ))
        .append_field(Value::from("vi".to_string()))
        .append_field(Value::from("MIT".to_string()))
        .append_field(Value::from("duyphan0503".to_string()))
        .append_field(Value::from("ibus-rs-telex".to_string()))
        .append_field(Value::from("us".to_string()))
        .append_field(Value::from(99u32))
        .append_field(Value::from(String::new()))
        .append_field(Value::from("vi".to_string()))
        .append_field(Value::from(String::new()))
        .append_field(Value::from(String::new()))
        .append_field(Value::from(String::new()))
        .append_field(Value::from("0.1.0".to_string()))
        .append_field(Value::from("rs-telex".to_string()))
        .append_field(Value::from(String::new()))
        .build()
        .expect("IBusEngineDesc structure has 19 fields");
    Value::from(desc)
}

/// Builds an `IBusComponent` D-Bus value for RegisterComponent.
pub fn make_component() -> Value<'static> {
    let empty_attachments: HashMap<String, Value<'static>> = HashMap::new();
    let engine = make_engine_desc();
    let exec_cmd = std::env::current_exe()
        .ok()
        .and_then(|p| p.into_os_string().into_string().ok())
        .filter(|s| s.contains("rs-telex"))
        .map(|s| format!("{} --ibus", s))
        .unwrap_or_else(|| "/usr/libexec/ibus-engine-rs-telex --ibus".to_string());

    let comp = Structure::from((
        "IBusComponent".to_string(),
        empty_attachments,
        COMPONENT_NAME.to_string(),
        "Vietnamese Telex Input Method Component".to_string(),
        "0.1.0".to_string(),
        "MIT".to_string(),
        "duyphan0503".to_string(),
        "https://github.com/duyphan0503/rs-telex".to_string(),
        exec_cmd,
        "rs-telex".to_string(),
        Vec::<Value<'static>>::new(),
        vec![engine],
    ));
    Value::from(comp)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_make_ibus_text_signature() {
        let val = make_ibus_text("test");
        let sig = val.value_signature();
        let sig_str = format!("{}", sig);
        println!("make_ibus_text inner signature: {}", sig_str);
        assert_eq!(sig_str, "(sa{sv}sv)");
        assert_eq!(extract_ibus_text(&val), Some("test".to_string()));
    }
}
