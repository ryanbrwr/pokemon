//! Match json.dumps defaults used by the original HTTP endpoints, including ASCII escaping.
use serde_json::Value;
use std::fmt::Write;

fn string(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ' '..='~' => out.push(c),
            _ => {
                for unit in c.encode_utf16(&mut [0; 2]) {
                    write!(out, "\\u{unit:04x}").unwrap();
                }
            }
        }
    }
    out.push('"');
}
fn write(out: &mut String, v: &Value) {
    match v {
        Value::Object(o) => {
            out.push('{');
            for (i, (k, v)) in o.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ")
                }
                string(out, k);
                out.push_str(": ");
                write(out, v)
            }
            out.push('}');
        }
        Value::Array(a) => {
            out.push('[');
            for (i, v) in a.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ")
                }
                write(out, v)
            }
            out.push(']');
        }
        Value::String(s) => string(out, s),
        Value::Number(n) if n.is_f64() => {
            let text = format!("{:?}", n.as_f64().unwrap());
            if let Some((base, exp)) = text.split_once('e') {
                write!(out, "{base}e{:+03}", exp.parse::<i32>().unwrap()).unwrap()
            } else {
                out.push_str(&text)
            }
        }
        _ => write!(out, "{v}").unwrap(),
    }
}
pub fn body(v: &Value) -> Vec<u8> {
    let mut s = String::new();
    write(&mut s, v);
    s.into_bytes()
}
