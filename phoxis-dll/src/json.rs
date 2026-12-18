//! Just enough JSON reading for gateway payloads: top-level fields of an object, without building a tree.
//! Every function takes the text of one object (`{...}`) and only looks at its own top-level keys.

fn skip_ws(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && b[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

/// Index just past the JSON value starting at i.
fn skip_value(b: &[u8], i: usize) -> usize {
    match b.get(i) {
        Some(b'"') => skip_string(b, i),
        Some(b'{') | Some(b'[') => {
            let (mut depth, mut j) = (0usize, i);
            while j < b.len() {
                match b[j] {
                    b'"' => {
                        j = skip_string(b, j);
                        continue;
                    }
                    b'{' | b'[' => depth += 1,
                    b'}' | b']' => {
                        depth -= 1;
                        if depth == 0 {
                            return j + 1;
                        }
                    }
                    _ => {}
                }
                j += 1;
            }
            b.len()
        }
        _ => {
            let mut j = i;
            while j < b.len() && !matches!(b[j], b',' | b'}' | b']') && !b[j].is_ascii_whitespace() {
                j += 1;
            }
            j
        }
    }
}

fn skip_string(b: &[u8], i: usize) -> usize {
    let mut j = i + 1;
    while j < b.len() {
        match b[j] {
            b'\\' => j += 2,
            b'"' => return j + 1,
            _ => j += 1,
        }
    }
    b.len()
}

/// Raw text of the top-level field `key` of the object `obj`.
fn field<'a>(obj: &'a str, key: &str) -> Option<&'a str> {
    field_span(obj, key).map(|(a, b)| &obj[a..b])
}

/// Calls f(raw key, value start, value end) for each top-level field until it returns true.
fn walk(obj: &str, mut f: impl FnMut(&str, usize, usize) -> bool) {
    let b = obj.as_bytes();
    let mut i = skip_ws(b, 0);
    if b.get(i) != Some(&b'{') {
        return;
    }
    i += 1;
    loop {
        i = skip_ws(b, i);
        if b.get(i) != Some(&b'"') {
            return;
        }
        let k_end = skip_string(b, i);
        let k = &obj[i + 1..k_end - 1];
        i = skip_ws(b, k_end);
        if b.get(i) != Some(&b':') {
            return;
        }
        let v = skip_ws(b, i + 1);
        let v_end = skip_value(b, v);
        if f(k, v, v_end) {
            return;
        }
        i = skip_ws(b, v_end);
        if b.get(i) != Some(&b',') {
            return;
        }
        i += 1;
    }
}

/// Byte range of the top-level field `key`'s value inside `obj`.
pub fn field_span(obj: &str, key: &str) -> Option<(usize, usize)> {
    let mut out = None;
    walk(obj, |k, a, b| (k == key).then(|| out = Some((a, b))).is_some());
    out
}

/// Every top-level (key, raw value) of `obj`.
pub fn entries(obj: &str) -> Vec<(String, &str)> {
    let mut out = vec![];
    walk(obj, |k, a, b| {
        out.push((unescape(k), &obj[a..b]));
        false
    });
    out
}

/// The first key of the object `obj`.
pub fn first_key(obj: &str) -> Option<String> {
    let b = obj.as_bytes();
    let i = skip_ws(b, skip_ws(b, 0) + 1);
    (b.get(i) == Some(&b'"')).then(|| unescape(&obj[i + 1..skip_string(b, i) - 1]))
}

/// The strings inside a top-level array field.
pub fn field_array_strings(obj: &str, key: &str) -> Vec<String> {
    let Some(arr) = field(obj, key).filter(|v| v.starts_with('[')) else { return vec![] };
    let b = arr.as_bytes();
    let (mut out, mut i) = (vec![], 1);
    loop {
        i = skip_ws(b, i);
        if i >= b.len() || b[i] == b']' {
            return out;
        }
        let end = skip_value(b, i);
        if b[i] == b'"' {
            out.push(unescape(&arr[i + 1..end - 1]));
        }
        i = skip_ws(b, end);
        if b.get(i) == Some(&b',') {
            i += 1;
        }
    }
}

/// A top-level field's raw text (numbers, true/false/null).
pub fn raw_field(obj: &str, key: &str) -> Option<String> {
    field(obj, key).map(str::to_string)
}

/// A top-level string field, unescaped; None if missing or not a string.
pub fn str_field(obj: &str, key: &str) -> Option<String> {
    let v = field(obj, key)?;
    v.starts_with('"').then(|| unescape(&v[1..v.len() - 1]))
}

/// A top-level object field.
pub fn object<'a>(obj: &'a str, key: &str) -> Option<&'a str> {
    field(obj, key).filter(|v| v.starts_with('{'))
}

/// The objects inside a top-level array field.
pub fn array_objects<'a>(obj: &'a str, key: &str) -> Vec<&'a str> {
    field(obj, key).filter(|v| v.starts_with('[')).map_or(vec![], objects)
}

/// The objects inside the array `arr` (a JSON text starting with '[').
pub fn objects(arr: &str) -> Vec<&str> {
    let arr = arr.trim_start();
    let b = arr.as_bytes();
    let (mut out, mut i) = (vec![], 1);
    loop {
        i = skip_ws(b, i);
        if i >= b.len() || b[i] == b']' {
            return out;
        }
        let end = skip_value(b, i);
        if b[i] == b'{' {
            out.push(&arr[i..end]);
        }
        i = skip_ws(b, end);
        if b.get(i) == Some(&b',') {
            i += 1;
        }
    }
}

/// `s` as a JSON string literal, quotes included.
pub fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// `obj` with the top-level field `key` set to the raw JSON `value` (added if missing).
pub fn with_field(obj: &str, key: &str, value: &str) -> String {
    match field_span(obj, key) {
        Some((a, b)) => format!("{}{}{}", &obj[..a], value, &obj[b..]),
        None => format!("{{{}:{},{}", quote(key), value, &obj.trim_start()[1..]),
    }
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('b') => out.push('\u{8}'),
            Some('f') => out.push('\u{c}'),
            Some('u') => {
                let hex: String = it.by_ref().take(4).collect();
                let mut cp = u32::from_str_radix(&hex, 16).unwrap_or(0xfffd);
                if (0xd800..0xdc00).contains(&cp) {
                    let rest: String = it.clone().take(6).collect();
                    if let Some(lo) = rest.strip_prefix("\\u").and_then(|h| u32::from_str_radix(h, 16).ok()) {
                        it.by_ref().take(6).for_each(drop);
                        cp = 0x10000 + ((cp - 0xd800) << 10) + (lo.wrapping_sub(0xdc00) & 0x3ff);
                    }
                }
                out.push(char::from_u32(cp).unwrap_or('\u{fffd}'));
            }
            Some(c) => out.push(c),
            None => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_are_top_level_only() {
        let j = r#"{"member":{"user":{"id":"2","username":"bär"}},"user_id":"1","channel_id":null,"x":[{"id":"9"},3]}"#;
        assert_eq!(str_field(j, "user_id").as_deref(), Some("1"));
        assert_eq!(str_field(j, "id"), None);
        assert_eq!(str_field(j, "channel_id"), None);
        assert_eq!(raw_field(j, "channel_id").as_deref(), Some("null"));
        let u = object(object(j, "member").unwrap(), "user").unwrap();
        assert_eq!(str_field(u, "username").as_deref(), Some("bär"));
        assert_eq!(array_objects(j, "x"), vec![r#"{"id":"9"}"#]);
        assert_eq!(unescape("\\ud83d\\ude00 \\\"q\\\""), "\u{1f600} \"q\"");
    }
}
