use serde::Serialize;
use serde_json::{Value, ser::Formatter};
use std::io::Write;
use std::path::Path;
struct Numbers;
impl Formatter for Numbers {
    fn write_f64<W: Write + ?Sized>(&mut self, w: &mut W, v: f64) -> std::io::Result<()> {
        w.write_all(ryu_js::Buffer::new().format(v).as_bytes())
    }
}
// port of JSON.stringify with the checkpoint's insertion order and V8 number representation.
pub fn js_json(v: &Value, pretty: bool) -> Result<Vec<u8>, String> {
    let mut out = vec![];
    v.serialize(&mut serde_json::Serializer::with_formatter(
        &mut out, Numbers,
    ))
    .map_err(|e| e.to_string())?;
    if !pretty {
        return Ok(out);
    }
    let mut pretty = Vec::with_capacity(out.len() * 2);
    let mut level = 0usize;
    let mut string = false;
    let mut escape = false;
    let newline = |p: &mut Vec<u8>, level: usize| {
        p.push(b'\n');
        p.resize(p.len() + 2 * level, b' ');
    };
    for (i, &byte) in out.iter().enumerate() {
        if string {
            pretty.push(byte);
            if escape {
                escape = false
            } else if byte == b'\\' {
                escape = true
            } else if byte == b'"' {
                string = false
            }
            continue;
        }
        match byte {
            b'"' => {
                string = true;
                pretty.push(byte)
            }
            b'[' | b'{' => {
                pretty.push(byte);
                level += 1;
                if !matches!(out.get(i + 1), Some(b']' | b'}')) {
                    newline(&mut pretty, level)
                }
            }
            b']' | b'}' => {
                level -= 1;
                if !matches!(out.get(i - 1), Some(b'[' | b'{')) {
                    newline(&mut pretty, level)
                }
                pretty.push(byte)
            }
            b',' => {
                pretty.push(byte);
                newline(&mut pretty, level)
            }
            b':' => pretty.extend_from_slice(b": "),
            _ => pretty.push(byte),
        }
    }
    pretty.push(b'\n');
    Ok(pretty)
}
pub fn checkpoint_digest(v: &Value) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    Ok(format!("{:x}", Sha256::digest(js_json(v, false)?)))
}
pub fn write_checkpoint(path: &Path, v: &Value) -> Result<(), String> {
    write_json_file(path, v, true)
}
pub fn write_json_file(path: &Path, v: &Value, pretty: bool) -> Result<(), String> {
    use std::fs::OpenOptions;
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let name = path
        .file_name()
        .ok_or("missing checkpoint filename")?
        .to_string_lossy();
    let temp = path.with_file_name(format!(
        ".{name}.{}.{}.tmp",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let mut f = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&temp)
        .map_err(|e| format!("{}: {e}", temp.display()))?;
    let result = (|| {
        let mut encoded = js_json(v, pretty)?;
        if !pretty {
            encoded.push(10);
        }
        f.write_all(&encoded).map_err(|e| e.to_string())?;
        drop(f);
        std::fs::rename(&temp, path).map_err(|e| e.to_string())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(temp);
    }
    result
}
