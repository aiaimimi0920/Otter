//! Mainline-compatible attachment JSON budgets/canonical digests; UTF-16 sorting keeps provenance receipts consistent across frontend/native.
use serde_json::Value;

pub fn bounded(value: &Value, bytes: usize) -> Result<(), ()> {
    fn visit(value: &Value, depth: usize, nodes: &mut usize, max: usize) -> Result<(), ()> {
        *nodes += 1;
        if depth > 32 || *nodes > max {
            return Err(());
        }
        match value {
            Value::Array(items) => {
                for item in items {
                    visit(item, depth + 1, nodes, max)?;
                }
            }
            Value::Object(items) => {
                for item in items.values() {
                    visit(item, depth + 1, nodes, max)?;
                }
            }
            _ => (),
        }
        Ok(())
    }
    visit(value, 0, &mut 0, bytes.div_ceil(2))?;
    if crate::json_utf8::to_vec(value).map_err(|_| ())?.len() > bytes {
        return Err(());
    }
    Ok(())
}

// serde_json shortest IEEE-754 numbers use the same rounding rules; project only ECMAScript's
// decimal/exponent thresholds, positive exponent signs, and -0. Integers also pass through JS Number f64 semantics first.
fn number(value: &serde_json::Number) -> String {
    let value = value.as_f64().expect("finite JSON number");
    if value == 0.0 {
        return "0".into();
    }
    let raw = crate::json_utf8::to_string(&value.abs()).expect("finite JSON number");
    let (mantissa, exponent) = raw.split_once('e').map_or((raw.as_str(), 0), |(m, e)| {
        (m, e.parse::<i32>().expect("serializer exponent"))
    });
    let decimal = mantissa.find('.').unwrap_or(mantissa.len()) as i32 + exponent;
    let mut digits = mantissa.replace('.', "");
    while digits.ends_with('0') {
        digits.pop();
    }
    let mut result = if value < 0.0 {
        "-".to_owned()
    } else {
        String::new()
    };
    if decimal > 0 && decimal <= 21 {
        let split = (decimal as usize).min(digits.len());
        result.push_str(&digits[..split]);
        if split < digits.len() {
            result.push('.');
            result.push_str(&digits[split..]);
        } else {
            result.extend(std::iter::repeat_n('0', decimal as usize - digits.len()));
        }
    } else if decimal <= 0 && decimal > -6 {
        result.push_str("0.");
        result.extend(std::iter::repeat_n('0', (-decimal) as usize));
        result.push_str(&digits);
    } else {
        result.push_str(&digits[..1]);
        if digits.len() > 1 {
            result.push('.');
            result.push_str(&digits[1..]);
        }
        result.push('e');
        if decimal > 0 {
            result.push('+');
        }
        result.push_str(&(decimal - 1).to_string());
    }
    result
}
pub fn canonical(value: &Value) -> Vec<u8> {
    fn write_entry(index: usize, key: &str, val: &Value, out: &mut Vec<u8>) {
        if index != 0 {
            out.push(b',');
        }
        serde_json::to_writer(&mut *out, key).expect("JSON object keys are serializable");
        out.push(b':');
        write(val, out);
    }
    fn write(value: &Value, out: &mut Vec<u8>) {
        match value {
            Value::Array(items) => {
                out.push(b'[');
                for (index, item) in items.iter().enumerate() {
                    if index != 0 {
                        out.push(b',');
                    }
                    write(item, out);
                }
                out.push(b']');
            }
            Value::Object(items) => {
                out.push(b'{');
                // UTF-8 byte order on U+0000..=U+D7FF (all UTF-8 bytes < 0xEE) is isomorphic to UTF-16 code-unit order.
                if items.keys().all(|k| k.as_bytes().iter().all(|&b| b < 0xEE)) {
                    for (index, (key, val)) in items.iter().enumerate() {
                        write_entry(index, key, val, out);
                    }
                } else {
                    let mut entries: Vec<(&String, &Value)> = Vec::with_capacity(items.len());
                    for (key, val) in items {
                        let pos = if entries
                            .last()
                            .is_none_or(|(last, _)| !key.encode_utf16().lt(last.encode_utf16()))
                        {
                            entries.len()
                        } else {
                            entries
                                .partition_point(|(k, _)| k.encode_utf16().lt(key.encode_utf16()))
                        };
                        entries.insert(pos, (key, val));
                    }
                    for (index, (key, val)) in entries.into_iter().enumerate() {
                        write_entry(index, key, val, out);
                    }
                }
                out.push(b'}');
            }
            Value::Number(value) => out.extend_from_slice(number(value).as_bytes()),
            _ => serde_json::to_writer(out, value).expect("validated JSON values are serializable"),
        }
    }
    let mut bytes = Vec::new();
    write(value, &mut bytes);
    bytes
}
pub fn digest(value: &Value) -> String {
    ring::digest::digest(&ring::digest::SHA256, &canonical(value))
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
#[cfg(test)]
#[path = "unit_attachment_json_tests.rs"]
mod tests;
