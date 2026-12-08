//! Shared zero-dependency JSON parser, serializer, formatter, and field extractor.

use std::collections::HashMap;

/// A JSON value representation.
#[derive(Debug, Clone, PartialEq)]
pub enum JsonValue {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<JsonValue>),
    Object(HashMap<String, JsonValue>),
}

impl JsonValue {
    pub fn get(&self, key: &str) -> Option<&JsonValue> {
        match self {
            Self::Object(map) => map.get(key),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) => Some(s.as_str()),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Number(n) => Some(*n),
            _ => None,
        }
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "drops the fraction; `as` saturates out-of-range numbers"
    )]
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Number(n) => Some(*n as i64),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[JsonValue]> {
        match self {
            Self::Array(arr) => Some(arr.as_slice()),
            _ => None,
        }
    }

    pub fn as_object(&self) -> Option<&HashMap<String, JsonValue>> {
        match self {
            Self::Object(map) => Some(map),
            _ => None,
        }
    }

    pub fn to_json_string(&self) -> String {
        match self {
            Self::Null => "null".to_string(),
            Self::Bool(b) => b.to_string(),
            Self::Number(n) => {
                if !n.is_finite() {
                    "null".to_string()
                } else if n.fract() == 0.0 {
                    format!("{n:.0}")
                } else {
                    format!("{n}")
                }
            }
            Self::String(s) => format!("\"{}\"", escape_str(s)),
            Self::Array(items) => {
                let inner: Vec<String> = items.iter().map(JsonValue::to_json_string).collect();
                format!("[{}]", inner.join(","))
            }
            Self::Object(map) => {
                let mut pairs: Vec<(&String, &JsonValue)> = map.iter().collect();
                pairs.sort_by(|a, b| a.0.cmp(b.0));
                let inner: Vec<String> = pairs
                    .into_iter()
                    .map(|(k, v)| format!("\"{}\":{}", escape_str(k), v.to_json_string()))
                    .collect();
                format!("{{{}}}", inner.join(","))
            }
        }
    }
}

impl From<&str> for JsonValue {
    fn from(s: &str) -> Self {
        Self::String(s.to_string())
    }
}

impl From<String> for JsonValue {
    fn from(s: String) -> Self {
        Self::String(s)
    }
}

impl From<bool> for JsonValue {
    fn from(b: bool) -> Self {
        Self::Bool(b)
    }
}

impl From<f64> for JsonValue {
    fn from(n: f64) -> Self {
        Self::Number(n)
    }
}

impl From<u32> for JsonValue {
    fn from(n: u32) -> Self {
        Self::Number(f64::from(n))
    }
}

impl From<i64> for JsonValue {
    fn from(n: i64) -> Self {
        Self::Number(n as f64)
    }
}

/// Build a JSON object from key/value pairs.
pub fn obj<const N: usize>(pairs: [(&str, JsonValue); N]) -> JsonValue {
    JsonValue::Object(pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

/// Escape a string for inclusion inside JSON quotes.
pub fn escape_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\x08' => out.push_str("\\b"),
            '\x0C' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out
}

fn push_indent(out: &mut String, indent: usize) {
    for _ in 0..indent {
        out.push(' ');
    }
}

/// Prettify a JSON string with 2-space indentation, keeping empty `{}` and `[]` compact.
pub fn prettify(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = String::with_capacity(raw.len() * 2);
    let mut indent: usize = 0;
    let mut i = 0;

    while i < bytes.len() {
        let b = bytes[i];
        i += 1;

        match b {
            b'"' => {
                let start = i - 1;
                while i < bytes.len() {
                    match bytes[i] {
                        b'\\' => i = (i + 2).min(bytes.len()),
                        b'"' => {
                            i += 1;
                            break;
                        }
                        _ => i += 1,
                    }
                }
                out.push_str(&raw[start..i]);
            }
            b'{' | b'[' => {
                let close = if b == b'{' { b'}' } else { b']' };
                let mut peek = i;
                while peek < bytes.len() && matches!(bytes[peek], b' ' | b'\t' | b'\r' | b'\n') {
                    peek += 1;
                }
                if peek < bytes.len() && bytes[peek] == close {
                    out.push(b as char);
                    out.push(close as char);
                    i = peek + 1;
                } else {
                    out.push(b as char);
                    indent += 2;
                    out.push('\n');
                    push_indent(&mut out, indent);
                }
            }
            b'}' | b']' => {
                indent = indent.saturating_sub(2);
                out.push('\n');
                push_indent(&mut out, indent);
                out.push(b as char);
            }
            b',' => {
                out.push(',');
                out.push('\n');
                push_indent(&mut out, indent);
            }
            b':' => {
                out.push_str(": ");
            }
            b' ' | b'\t' | b'\r' | b'\n' => {}
            0x80..=0xFF => {
                let start = i - 1;
                let end = (start + utf8_len(b)).min(bytes.len());
                out.push_str(&raw[start..end]);
                i = end;
            }
            _ => out.push(b as char),
        }
    }

    out
}

/// Extract a top-level key's value from a JSON object.
/// String values are returned unquoted; non-string values are returned as compact JSON.
pub fn extract_field(json: &str, key: &str) -> Option<String> {
    let val = parse(json).ok()?;
    let field = val.get(key)?;
    match field {
        JsonValue::String(s) => Some(s.clone()),
        other => Some(other.to_json_string()),
    }
}

/// Parse a JSON string into a [`JsonValue`].
pub fn parse(input: &str) -> Result<JsonValue, String> {
    let bytes = input.as_bytes();
    let mut idx = 0;
    skip_whitespace(bytes, &mut idx);
    let val = parse_value(bytes, &mut idx)?;
    skip_whitespace(bytes, &mut idx);
    if idx < bytes.len() {
        return Err(format!("trailing data after JSON root at byte index {idx}"));
    }
    Ok(val)
}

/// The character starting at byte offset `idx`, for error messages. Offsets
/// only ever land on char boundaries (tokens are consumed whole), and the
/// input is valid UTF-8, so this is infallible in practice.
fn char_at(bytes: &[u8], idx: usize) -> char {
    std::str::from_utf8(bytes.get(idx..).unwrap_or(&[]))
        .ok()
        .and_then(|s| s.chars().next())
        .unwrap_or('?')
}

/// Length of the UTF-8 sequence led by `lead`. Only called for `lead >= 0x80`
/// inside a `&str`, so the sequence is well-formed and in bounds.
fn utf8_len(lead: u8) -> usize {
    if lead < 0xC0 {
        1
    } else if lead < 0xE0 {
        2
    } else if lead < 0xF0 {
        3
    } else {
        4
    }
}

fn skip_whitespace(bytes: &[u8], idx: &mut usize) {
    while *idx < bytes.len() && matches!(bytes[*idx], b' ' | b'\t' | b'\n' | b'\r') {
        *idx += 1;
    }
}

fn parse_value(bytes: &[u8], idx: &mut usize) -> Result<JsonValue, String> {
    skip_whitespace(bytes, idx);
    if *idx >= bytes.len() {
        return Err("unexpected end of json input".to_string());
    }

    match bytes[*idx] {
        b'n' => parse_null(bytes, idx),
        b't' | b'f' => parse_bool(bytes, idx),
        b'"' => parse_string(bytes, idx).map(JsonValue::String),
        b'[' => parse_array(bytes, idx).map(JsonValue::Array),
        b'{' => parse_object(bytes, idx).map(JsonValue::Object),
        b'-' | b'0'..=b'9' => parse_number(bytes, idx).map(JsonValue::Number),
        _ => Err(format!(
            "unexpected character '{}' at index {idx}",
            char_at(bytes, *idx)
        )),
    }
}

fn parse_null(bytes: &[u8], idx: &mut usize) -> Result<JsonValue, String> {
    if bytes.get(*idx..*idx + 4) == Some(b"null")
        && !bytes.get(*idx + 4).is_some_and(u8::is_ascii_alphanumeric)
    {
        *idx += 4;
        Ok(JsonValue::Null)
    } else {
        Err(format!("invalid null literal at index {idx}"))
    }
}

fn parse_bool(bytes: &[u8], idx: &mut usize) -> Result<JsonValue, String> {
    if bytes.get(*idx..*idx + 4) == Some(b"true")
        && !bytes.get(*idx + 4).is_some_and(u8::is_ascii_alphanumeric)
    {
        *idx += 4;
        Ok(JsonValue::Bool(true))
    } else if bytes.get(*idx..*idx + 5) == Some(b"false")
        && !bytes.get(*idx + 5).is_some_and(u8::is_ascii_alphanumeric)
    {
        *idx += 5;
        Ok(JsonValue::Bool(false))
    } else {
        Err(format!("invalid boolean literal at index {idx}"))
    }
}

fn parse_string(bytes: &[u8], idx: &mut usize) -> Result<String, String> {
    if *idx >= bytes.len() || bytes[*idx] != b'"' {
        return Err(format!("expected '\"' at index {idx}"));
    }
    *idx += 1;

    // Short strings get an exact reserve up to the first quote or escape, so
    // they cost one allocation instead of doubling growth; escapes only make
    // the content shorter, never longer. Long strings skip the scan: for
    // those (base64 payloads) the amortised copies of growth beat both the
    // scan pass and the first-touch of one large fresh allocation.
    let rest = &bytes[*idx..];
    let mut out = if rest.len() <= 512 {
        let scan = rest
            .iter()
            .position(|&b| b == b'"' || b == b'\\')
            .unwrap_or(rest.len());
        String::with_capacity(scan)
    } else {
        String::new()
    };
    while *idx < bytes.len() {
        let byte = bytes[*idx];
        *idx += 1;
        match byte {
            b'"' => return Ok(out),
            b'\\' => {
                if *idx >= bytes.len() {
                    return Err("unterminated escape sequence in string".to_string());
                }
                let esc = bytes[*idx];
                *idx += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\x08'),
                    b'f' => out.push('\x0C'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        if *idx + 4 > bytes.len() {
                            return Err("truncated unicode escape".to_string());
                        }
                        let hex_str = std::str::from_utf8(&bytes[*idx..*idx + 4])
                            .map_err(|e| format!("invalid hex in unicode escape: {e}"))?;
                        *idx += 4;
                        let mut code = u32::from_str_radix(hex_str, 16).map_err(|e| {
                            format!("invalid hex in unicode escape '\\u{hex_str}': {e}")
                        })?;

                        // Non-BMP characters arrive as a UTF-16 surrogate pair
                        // (\uD800..\uDBFF followed by \uDC00..\uDFFF). Peek ahead
                        // without consuming unrelated escapes if unpaired.
                        if (0xD800..0xDC00).contains(&code)
                            && bytes.get(*idx..*idx + 2).is_some_and(|p| p == b"\\u")
                            && *idx + 6 <= bytes.len()
                        {
                            if let Ok(low_hex) = std::str::from_utf8(&bytes[*idx + 2..*idx + 6]) {
                                if let Ok(low) = u32::from_str_radix(low_hex, 16) {
                                    if (0xDC00..0xE000).contains(&low) {
                                        *idx += 6;
                                        code = 0x10000 + ((code - 0xD800) << 10) + (low - 0xDC00);
                                    }
                                }
                            }
                        }

                        out.push(char::from_u32(code).unwrap_or('\u{FFFD}'));
                    }
                    other => out.push(other as char),
                }
            }
            // A byte of a multi-byte UTF-8 character. The input is a `&str`,
            // so the whole sequence is well-formed: copy it verbatim.
            b @ 0x80..=0xFF => {
                let start = *idx - 1;
                let end = (start + utf8_len(b)).min(bytes.len());
                match std::str::from_utf8(&bytes[start..end]) {
                    Ok(s) => {
                        out.push_str(s);
                        *idx = end;
                    }
                    Err(_) => return Err(format!("invalid UTF-8 in string at index {start}")),
                }
            }
            plain => out.push(plain as char),
        }
    }
    Err("unterminated string literal".to_string())
}

fn parse_number(bytes: &[u8], idx: &mut usize) -> Result<f64, String> {
    let start = *idx;
    if bytes[*idx] == b'-' {
        *idx += 1;
    }
    while *idx < bytes.len() && bytes[*idx].is_ascii_digit() {
        *idx += 1;
    }
    if *idx < bytes.len() && bytes[*idx] == b'.' {
        *idx += 1;
        while *idx < bytes.len() && bytes[*idx].is_ascii_digit() {
            *idx += 1;
        }
    }
    if *idx < bytes.len() && (bytes[*idx] == b'e' || bytes[*idx] == b'E') {
        *idx += 1;
        if *idx < bytes.len() && (bytes[*idx] == b'+' || bytes[*idx] == b'-') {
            *idx += 1;
        }
        while *idx < bytes.len() && bytes[*idx].is_ascii_digit() {
            *idx += 1;
        }
    }

    // The span is ASCII by construction, so the slice is always valid UTF-8.
    let num_str = std::str::from_utf8(&bytes[start..*idx]).unwrap_or_default();
    num_str
        .parse::<f64>()
        .map_err(|e| format!("invalid number '{num_str}': {e}"))
}

fn parse_array(bytes: &[u8], idx: &mut usize) -> Result<Vec<JsonValue>, String> {
    if *idx >= bytes.len() || bytes[*idx] != b'[' {
        return Err(format!("expected '[' at index {idx}"));
    }
    *idx += 1;

    let mut items = Vec::new();
    skip_whitespace(bytes, idx);
    if *idx < bytes.len() && bytes[*idx] == b']' {
        *idx += 1;
        return Ok(items);
    }

    loop {
        skip_whitespace(bytes, idx);
        let val = parse_value(bytes, idx)?;
        items.push(val);
        skip_whitespace(bytes, idx);

        if *idx >= bytes.len() {
            return Err("unterminated array".to_string());
        }

        match bytes[*idx] {
            b',' => {
                *idx += 1;
                skip_whitespace(bytes, idx);
                if *idx < bytes.len() && bytes[*idx] == b']' {
                    *idx += 1;
                    return Ok(items);
                }
            }
            b']' => {
                *idx += 1;
                return Ok(items);
            }
            _ => {
                return Err(format!(
                    "expected ',' or ']' in array, found '{}' at index {idx}",
                    char_at(bytes, *idx)
                ))
            }
        }
    }
}

fn parse_object(bytes: &[u8], idx: &mut usize) -> Result<HashMap<String, JsonValue>, String> {
    if *idx >= bytes.len() || bytes[*idx] != b'{' {
        return Err(format!("expected '{{' at index {idx}"));
    }
    *idx += 1;

    let mut map = HashMap::new();
    skip_whitespace(bytes, idx);
    if *idx < bytes.len() && bytes[*idx] == b'}' {
        *idx += 1;
        return Ok(map);
    }

    loop {
        skip_whitespace(bytes, idx);
        if *idx >= bytes.len() {
            return Err("unterminated object".to_string());
        }

        let key = parse_string(bytes, idx)?;
        skip_whitespace(bytes, idx);

        if *idx >= bytes.len() || bytes[*idx] != b':' {
            return Err(format!("expected ':' after key in object at index {idx}"));
        }
        *idx += 1;

        let val = parse_value(bytes, idx)?;
        map.insert(key, val);
        skip_whitespace(bytes, idx);

        if *idx >= bytes.len() {
            return Err("unterminated object".to_string());
        }

        match bytes[*idx] {
            b',' => {
                *idx += 1;
                skip_whitespace(bytes, idx);
                if *idx < bytes.len() && bytes[*idx] == b'}' {
                    *idx += 1;
                    return Ok(map);
                }
            }
            b'}' => {
                *idx += 1;
                return Ok(map);
            }
            _ => {
                return Err(format!(
                    "expected ',' or '}}' in object, found '{}' at index {idx}",
                    char_at(bytes, *idx)
                ))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn obj_builds_object_from_pairs() {
        let v = obj([("a", "x".into()), ("b", true.into()), ("c", 2.5.into())]);
        assert_eq!(v.to_json_string(), r#"{"a":"x","b":true,"c":2.5}"#);
    }

    #[test]
    fn parses_literals() {
        assert_eq!(parse("null").unwrap(), JsonValue::Null);
        assert_eq!(parse("true").unwrap(), JsonValue::Bool(true));
        assert_eq!(parse("false").unwrap(), JsonValue::Bool(false));
        assert_eq!(parse("42").unwrap(), JsonValue::Number(42.0));
        assert_eq!(parse("-3.5").unwrap(), JsonValue::Number(-3.5));
        assert_eq!(
            parse("\"hello world\"").unwrap(),
            JsonValue::String("hello world".into())
        );
    }

    #[test]
    fn parses_escaped_strings() {
        let json = r#""line1\nline2\t\"quoted\"\\slash""#;
        assert_eq!(
            parse(json).unwrap(),
            JsonValue::String("line1\nline2\t\"quoted\"\\slash".into())
        );
    }

    #[test]
    fn parses_multibyte_strings() {
        let json = "\"é ⚠ 🦀 x\"";
        assert_eq!(parse(json).unwrap(), JsonValue::String("é ⚠ 🦀 x".into()));
    }

    #[test]
    fn parses_arrays_and_objects() {
        let json = r#"
        {
            "name": "acme",
            "private": true,
            "workspaces": {
                "packages": [
                    "apps/*",
                    "packages/*"
                ]
            },
            "scripts": {
                "lint": "biome check",
                "typecheck": "tsc"
            }
        }
        "#;
        let v = parse(json).unwrap();
        assert_eq!(v.get("name").and_then(|n| n.as_str()), Some("acme"));
        assert_eq!(v.get("private"), Some(&JsonValue::Bool(true)));

        let ws = v.get("workspaces").unwrap();
        let pkgs = ws.get("packages").and_then(|p| p.as_array()).unwrap();
        assert_eq!(pkgs.len(), 2);
        assert_eq!(pkgs[0].as_str(), Some("apps/*"));
        assert_eq!(pkgs[1].as_str(), Some("packages/*"));

        let scripts = v.get("scripts").unwrap();
        assert_eq!(
            scripts.get("lint").and_then(|s| s.as_str()),
            Some("biome check")
        );
    }

    #[test]
    fn parse_surrogate_pairs_and_unpaired_surrogates() {
        let val = parse(r#"{"emoji":"\uD83D\uDCBE ok","bmp":"\u00e9","unpaired":"\uD800\"quote"}"#)
            .expect("parse failed");
        assert_eq!(
            val.get("emoji").and_then(|v| v.as_str()),
            Some("\u{1F4BE} ok")
        );
        assert_eq!(val.get("bmp").and_then(|v| v.as_str()), Some("\u{e9}"));
        assert_eq!(
            val.get("unpaired").and_then(|v| v.as_str()),
            Some("\u{FFFD}\"quote")
        );
    }

    #[test]
    fn extract_field_handles_nested_and_complex_values() {
        let json = r#"{"other":"sub","nested":{"sub":"wrong"},"sub":"real","roles":["admin","user"],"quote":"a \"b\" c"}"#;
        assert_eq!(extract_field(json, "sub"), Some("real".to_string()));
        assert_eq!(
            extract_field(json, "roles"),
            Some(r#"["admin","user"]"#.to_string())
        );
        assert_eq!(extract_field(json, "quote"), Some("a \"b\" c".to_string()));
        assert_eq!(extract_field(json, "missing"), None);
    }

    #[test]
    fn prettify_keeps_empty_containers_compact() {
        assert_eq!(
            prettify(r#"{"a":[],"b":{}}"#),
            "{\n  \"a\": [],\n  \"b\": {}\n}"
        );
    }

    #[test]
    fn prettify_preserves_escaped_and_multibyte_strings() {
        assert_eq!(
            prettify(r#"{"msg":"hi \"é\" 🦀","nested":{"k":[1,2]}}"#),
            "{\n  \"msg\": \"hi \\\"é\\\" 🦀\",\n  \"nested\": {\n    \"k\": [\n      1,\n      2\n    ]\n  }\n}"
        );
    }
}
