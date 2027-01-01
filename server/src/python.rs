//! Values written the way Python writes them, for the output that the command-line tools had when
//! they were in Python.

use std::io;
use std::path::Path;

use serde_json::Value;

/// A value from JSON as `str` gives it.
pub fn str(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => repr(other),
    }
}

/// A value from JSON as `repr` gives it.
pub fn repr(value: &Value) -> String {
    match value {
        Value::Null => "None".to_owned(),
        Value::Bool(true) => "True".to_owned(),
        Value::Bool(false) => "False".to_owned(),
        Value::Number(number) => match number.as_f64() {
            Some(float) if number.is_f64() => repr_float(float),
            _ => number.to_string(),
        },
        Value::String(text) => repr_text(text),
        Value::Array(items) => {
            let items: Vec<String> = items.iter().map(repr).collect();
            format!("[{}]", items.join(", "))
        }
        Value::Object(fields) => {
            let field =
                |(name, value): (&String, &Value)| format!("{}: {}", repr_text(name), repr(value));
            let fields: Vec<String> = fields.iter().map(field).collect();
            format!("{{{}}}", fields.join(", "))
        }
    }
}

/// Text in quotes, with what can't be printed escaped.
pub fn repr_text(text: &str) -> String {
    let double = text.contains('\'') && !text.contains('"');
    let quote = if double { '"' } else { '\'' };
    let mut result = String::from(quote);
    for c in text.chars() {
        match c {
            '\\' => result.push_str("\\\\"),
            '\n' => result.push_str("\\n"),
            '\r' => result.push_str("\\r"),
            '\t' => result.push_str("\\t"),
            c if c == quote => result.extend(['\\', c]),
            c if c.is_control() => result.push_str(&escaped(c)),
            c => result.push(c),
        }
    }
    result.push(quote);
    result
}

/// A character as its number: `\xe9`, `\u20ac` or `\U0001f600`.
pub fn escaped(c: char) -> String {
    match u32::from(c) {
        code @ ..=0xff => format!("\\x{code:02x}"),
        code @ ..=0xffff => format!("\\u{code:04x}"),
        code => format!("\\U{code:08x}"),
    }
}

fn repr_float(number: f64) -> String {
    let text = format!("{number:?}");
    // Rust writes 1e-5 and 1e16 where Python writes 1e-05 and 1e+16.
    let Some((digits, exponent)) = text.split_once('e') else {
        return text;
    };
    match exponent.strip_prefix('-') {
        Some(exponent) => format!("{digits}e-{exponent:0>2}"),
        None => format!("{digits}e+{exponent:0>2}"),
    }
}

/// An error from the system as Python writes it, such as `[Errno 111] Connection refused`.
pub fn os_error(error: &io::Error) -> String {
    if error.kind() == io::ErrorKind::TimedOut && error.raw_os_error().is_none() {
        return "timed out".to_owned();
    }
    let text = error.to_string();
    if let Some(number) = error.raw_os_error() {
        let words = text.split(" (os error").next().unwrap_or(&text);
        return format!("[Errno {number}] {words}");
    }
    // Rust gives the words of a failed name lookup without its number.
    match text.strip_prefix("failed to lookup address information: ") {
        Some(words @ "Name or service not known") => format!("[Errno -2] {words}"),
        Some(words @ "Temporary failure in name resolution") => format!("[Errno -3] {words}"),
        Some(words @ "No address associated with hostname") => format!("[Errno -5] {words}"),
        _ => text,
    }
}

/// The same, about a file: `[Errno 2] No such file or directory: 'a.json'`.
pub fn file_error(error: &io::Error, file: &Path) -> String {
    let file = repr_text(&file.to_string_lossy());
    format!("{}: {file}", os_error(error))
}

/// A path as `str(Path(...))` writes it: without `.` parts or a slash at the end.
pub fn path(path: &Path) -> String {
    let parts: std::path::PathBuf = path
        .components()
        .filter(|part| *part != std::path::Component::CurDir)
        .collect();
    if parts.as_os_str().is_empty() {
        return ".".to_owned();
    }
    parts.display().to_string()
}

/// JSON on one line, as `json.dumps` writes it.
pub fn json(value: &Value) -> String {
    let mut text = String::new();
    write_json(value, None, &mut text);
    text
}

/// JSON over several lines, as `json.dumps` with `indent=2` writes it.
pub fn indented_json(value: &Value) -> String {
    let mut text = String::new();
    write_json(value, Some(0), &mut text);
    text
}

/// JSON as `json.dumps(value, sort_keys=True, separators=(",", ":"))` writes it: on one line,
/// with no spaces, and each object's names in order.
pub fn sorted_json(value: &Value) -> String {
    let mut text = String::new();
    write_sorted_json(value, &mut text);
    text
}

fn write_sorted_json(value: &Value, text: &mut String) {
    match value {
        Value::Array(items) => {
            text.push('[');
            for (number, item) in items.iter().enumerate() {
                text.push_str(if number > 0 { "," } else { "" });
                write_sorted_json(item, text);
            }
            text.push(']');
        }
        Value::Object(fields) => {
            let mut fields: Vec<_> = fields.iter().collect();
            fields.sort_by_key(|(name, _)| *name);
            text.push('{');
            for (number, (name, value)) in fields.into_iter().enumerate() {
                text.push_str(if number > 0 { "," } else { "" });
                write_json_text(name, text);
                text.push(':');
                write_sorted_json(value, text);
            }
            text.push('}');
        }
        Value::String(value) => write_json_text(value, text),
        Value::Number(number) if number.is_f64() => text.push_str(&repr(value)),
        other => text.push_str(&other.to_string()),
    }
}

/// `depth` is how far in this value is, or None to stay on one line.
fn write_json(value: &Value, depth: Option<usize>, text: &mut String) {
    let deeper = depth.map(|depth| depth + 1);
    let between = if depth.is_some() { "," } else { ", " };
    let new_line = |depth: Option<usize>, text: &mut String| {
        if let Some(depth) = depth {
            text.push('\n');
            text.push_str(&"  ".repeat(depth));
        }
    };
    match value {
        Value::Array(items) if !items.is_empty() => {
            text.push('[');
            for (number, item) in items.iter().enumerate() {
                text.push_str(if number > 0 { between } else { "" });
                new_line(deeper, text);
                write_json(item, deeper, text);
            }
            new_line(depth, text);
            text.push(']');
        }
        Value::Object(fields) if !fields.is_empty() => {
            text.push('{');
            for (number, (name, value)) in fields.iter().enumerate() {
                text.push_str(if number > 0 { between } else { "" });
                new_line(deeper, text);
                write_json_text(name, text);
                text.push_str(": ");
                write_json(value, deeper, text);
            }
            new_line(depth, text);
            text.push('}');
        }
        Value::String(value) => write_json_text(value, text),
        Value::Number(number) if number.is_f64() => text.push_str(&repr(value)),
        // null, true, false, whole numbers, [] and {}.
        other => text.push_str(&other.to_string()),
    }
}

/// Only ASCII: everything else is escaped.
fn write_json_text(value: &str, text: &mut String) {
    for c in Value::from(value).to_string().chars() {
        if c.is_ascii() && c != '\x7f' {
            text.push(c);
            continue;
        }
        for unit in c.encode_utf16(&mut [0; 2]) {
            text.push_str(&format!("\\u{unit:04x}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::from_str;

    use super::*;

    const VALUE: &str = r#"{"b": [1, -2.50, 1E16, 0.00001, true, null, [], {}],
        "a": "it's \"é\" 😀\n\u007f\u0001"}"#;

    /// What `str(Path(...))` gave in Python 3.12.
    #[test]
    fn paths_are_written_as_python_writes_them() {
        for (given, written) in [
            ("./backups/", "backups"),
            ("/backups//x/./", "/backups/x"),
            ("a/../b", "a/../b"),
            (".", "."),
            ("", "."),
        ] {
            assert_eq!(path(Path::new(given)), written, "{given}");
        }
    }

    /// What Python 3.12 printed for the same value.
    #[test]
    fn values_are_written_as_python_writes_them() {
        let value: Value = from_str(VALUE).unwrap();

        assert_eq!(
            repr(&value),
            r#"{'b': [1, -2.5, 1e+16, 1e-05, True, None, [], {}], 'a': 'it\'s "é" 😀\n\x7f\x01'}"#
        );
        assert_eq!(repr_text("it's"), r#""it's""#);
        assert_eq!(str(&Value::from("it's")), "it's");
        assert_eq!(str(&from_str("37").unwrap()), "37");
        assert_eq!(
            json(&value),
            r#"{"b": [1, -2.5, 1e+16, 1e-05, true, null, [], {}], "a": "it's \"\u00e9\" \ud83d\ude00\n\u007f\u0001"}"#
        );
        assert_eq!(
            indented_json(&from_str(r#"{"a": [1, {"b": []}], "c": "d"}"#).unwrap()),
            "{\n  \"a\": [\n    1,\n    {\n      \"b\": []\n    }\n  ],\n  \"c\": \"d\"\n}"
        );
    }

    /// What Python 3.12 printed for the same value.
    #[test]
    fn sorted_json_is_written_as_python_writes_it() {
        let value: Value = from_str(VALUE).unwrap();
        assert_eq!(
            sorted_json(&value),
            r#"{"a":"it's \"\u00e9\" \ud83d\ude00\n\u007f\u0001","b":[1,-2.5,1e+16,1e-05,true,null,[],{}]}"#
        );
        let nested = from_str(r#"{"z": {"b": 1, "a": [{"d": 2, "c": 3}]}, "Z": 0, "é": 1}"#);
        assert_eq!(
            sorted_json(&nested.unwrap()),
            r#"{"Z":0,"z":{"a":[{"c":3,"d":2}],"b":1},"\u00e9":1}"#
        );
    }

    #[test]
    fn an_error_from_the_system_has_its_number() {
        let missing = io::Error::from_raw_os_error(2);
        assert_eq!(
            file_error(&missing, Path::new("a.json")),
            "[Errno 2] No such file or directory: 'a.json'"
        );
        let lookup = "failed to lookup address information: Name or service not known";
        assert_eq!(
            os_error(&io::Error::other(lookup)),
            "[Errno -2] Name or service not known"
        );
        assert_eq!(os_error(&io::ErrorKind::TimedOut.into()), "timed out");
        assert_eq!(os_error(&io::Error::other("else")), "else");
    }

    #[test]
    fn a_character_is_escaped_by_its_size() {
        assert_eq!(
            ['é', '€', '😀'].map(escaped),
            ["\\xe9", "\\u20ac", "\\U0001f600"]
        );
    }
}
