//! Minimal dependency-free JSON parser / serializer for the Aurora browser IPC.

#[derive(Debug, Clone, PartialEq)]
pub enum J {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<J>),
    Obj(Vec<(String, J)>),
}

impl J {
    pub fn get(&self, key: &str) -> Option<&J> {
        match self {
            J::Obj(items) => items.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
    pub fn s(&self, key: &str) -> Option<&str> {
        self.get(key).and_then(|v| match v {
            J::Str(s) => Some(s.as_str()),
            _ => None,
        })
    }
    pub fn f(&self, key: &str) -> Option<f64> {
        self.get(key).and_then(|v| match v {
            J::Num(n) => Some(*n),
            _ => None,
        })
    }
    pub fn i(&self, key: &str) -> Option<i64> {
        self.f(key).map(|n| n as i64)
    }
    pub fn b(&self, key: &str) -> Option<bool> {
        self.get(key).and_then(|v| match v {
            J::Bool(b) => Some(*b),
            J::Num(n) => Some(*n != 0.0),
            _ => None,
        })
    }
    pub fn is_truthy(&self, key: &str) -> bool {
        self.b(key).unwrap_or(false)
    }
}

pub fn parse(input: &str) -> Option<J> {
    let bytes = input.as_bytes();
    let mut pos = 0usize;
    let v = parse_value(bytes, &mut pos)?;
    skip_ws(bytes, &mut pos);
    if pos == bytes.len() {
        Some(v)
    } else {
        None
    }
}

fn skip_ws(b: &[u8], p: &mut usize) {
    while *p < b.len() && matches!(b[*p], b' ' | b'\t' | b'\n' | b'\r') {
        *p += 1;
    }
}

fn parse_value(b: &[u8], p: &mut usize) -> Option<J> {
    skip_ws(b, p);
    match b.get(*p)? {
        b'{' => parse_object(b, p),
        b'[' => parse_array(b, p),
        b'"' => parse_string(b, p).map(J::Str),
        b't' => lit(b, p, "true").map(|_| J::Bool(true)),
        b'f' => lit(b, p, "false").map(|_| J::Bool(false)),
        b'n' => lit(b, p, "null").map(|_| J::Null),
        _ => parse_number(b, p),
    }
}

fn lit(b: &[u8], p: &mut usize, word: &str) -> Option<()> {
    let w = word.as_bytes();
    if b.len() >= *p + w.len() && &b[*p..*p + w.len()] == w {
        *p += w.len();
        Some(())
    } else {
        None
    }
}

fn parse_number(b: &[u8], p: &mut usize) -> Option<J> {
    let start = *p;
    if *p < b.len() && (b[*p] == b'-' || b[*p] == b'+') {
        *p += 1;
    }
    let mut digits = 0;
    while *p < b.len() && (b[*p].is_ascii_digit() || matches!(b[*p], b'.' | b'e' | b'E' | b'-' | b'+')) {
        if b[*p].is_ascii_digit() {
            digits += 1;
        }
        *p += 1;
    }
    if digits == 0 {
        return None;
    }
    std::str::from_utf8(&b[start..*p])
        .ok()
        .and_then(|s| s.parse::<f64>().ok())
        .map(J::Num)
}

fn parse_string(b: &[u8], p: &mut usize) -> Option<String> {
    if b.get(*p) != Some(&b'"') {
        return None;
    }
    *p += 1;
    let mut out = String::new();
    loop {
        let c = *b.get(*p)?;
        *p += 1;
        match c {
            b'"' => return Some(out),
            b'\\' => {
                let e = *b.get(*p)?;
                *p += 1;
                match e {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\u{0008}'),
                    b'f' => out.push('\u{000c}'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let hex = std::str::from_utf8(b.get(*p..*p + 4)?).ok()?;
                        *p += 4;
                        let code = u32::from_str_radix(hex, 16).ok()?;
                        if (0xD800..0xDC00).contains(&code) {
                            // surrogate pair
                            if b.get(*p) == Some(&b'\\') && b.get(*p + 1) == Some(&b'u') {
                                *p += 2;
                                let hex2 = std::str::from_utf8(b.get(*p..*p + 4)?).ok()?;
                                *p += 4;
                                let lo = u32::from_str_radix(hex2, 16).ok()?;
                                let combined = 0x10000 + ((code - 0xD800) << 10) + (lo - 0xDC00);
                                if let Some(ch) = char::from_u32(combined) {
                                    out.push(ch);
                                }
                            } else {
                                out.push('\u{FFFD}');
                            }
                        } else if let Some(ch) = char::from_u32(code) {
                            out.push(ch);
                        } else {
                            out.push('\u{FFFD}');
                        }
                    }
                    _ => return None,
                }
            }
            _ => {
                // copy raw UTF-8 byte sequence
                let start = *p - 1;
                let mut end = *p;
                while end < b.len() && (b[end] & 0xC0) == 0x80 {
                    end += 1;
                }
                *p = end;
                out.push_str(std::str::from_utf8(&b[start..end]).ok()?);
            }
        }
    }
}

fn parse_array(b: &[u8], p: &mut usize) -> Option<J> {
    *p += 1; // [
    let mut items = Vec::new();
    skip_ws(b, p);
    if b.get(*p) == Some(&b']') {
        *p += 1;
        return Some(J::Arr(items));
    }
    loop {
        items.push(parse_value(b, p)?);
        skip_ws(b, p);
        match b.get(*p)? {
            b',' => *p += 1,
            b']' => {
                *p += 1;
                return Some(J::Arr(items));
            }
            _ => return None,
        }
    }
}

fn parse_object(b: &[u8], p: &mut usize) -> Option<J> {
    *p += 1; // {
    let mut items: Vec<(String, J)> = Vec::new();
    skip_ws(b, p);
    if b.get(*p) == Some(&b'}') {
        *p += 1;
        return Some(J::Obj(items));
    }
    loop {
        skip_ws(b, p);
        let key = parse_string(b, p)?;
        skip_ws(b, p);
        if b.get(*p) != Some(&b':') {
            return None;
        }
        *p += 1;
        let val = parse_value(b, p)?;
        items.push((key, val));
        skip_ws(b, p);
        match b.get(*p)? {
            b',' => *p += 1,
            b'}' => {
                *p += 1;
                return Some(J::Obj(items));
            }
            _ => return None,
        }
    }
}

// ---------- serialization ----------

pub fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

pub fn quote(s: &str) -> String {
    format!("\"{}\"", esc(s))
}

pub fn dump(v: &J) -> String {
    match v {
        J::Null => "null".to_string(),
        J::Bool(b) => if *b { "true" } else { "false" }.to_string(),
        J::Num(n) => {
            if n.fract() == 0.0 && n.abs() < 1e15 {
                format!("{}", *n as i64)
            } else {
                format!("{}", n)
            }
        }
        J::Str(s) => quote(s),
        J::Arr(items) => {
            let parts: Vec<String> = items.iter().map(dump).collect();
            format!("[{}]", parts.join(","))
        }
        J::Obj(items) => {
            let parts: Vec<String> = items
                .iter()
                .map(|(k, v)| format!("{}:{}", quote(k), dump(v)))
                .collect();
            format!("{{{}}}", parts.join(","))
        }
    }
}

/// Build an object from (key, value-string) pairs where values are already JSON-encoded.
pub fn obj(pairs: Vec<(&str, String)>) -> String {
    let parts: Vec<String> = pairs
        .iter()
        .map(|(k, v)| format!("{}:{}", quote(k), v))
        .collect();
    format!("{{{}}}", parts.join(","))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_simple() {
        let s = r#"{"a":1,"b":"x","c":true,"d":null,"e":[1,2,3],"f":{"g":"h"}}"#;
        let v = parse(s).unwrap();
        assert_eq!(v.s("b"), Some("x"));
        assert_eq!(v.i("a"), Some(1));
        assert!(v.is_truthy("c"));
        assert_eq!(v.get("f").unwrap().s("g"), Some("h"));
        match v.get("e").unwrap() {
            J::Arr(a) => assert_eq!(a.len(), 3),
            _ => panic!("not array"),
        }
        let out = dump(&v);
        let v2 = parse(&out).unwrap();
        assert_eq!(v, v2);
    }

    #[test]
    fn escapes() {
        let s = r#"{"t":"line1\nline2 \"q\" \\ / \u041f\u0440\u0438\u0432\u0435\u0442 \u00e9"}"#;
        let v = parse(s).unwrap();
        let t = v.s("t").unwrap();
        assert!(t.contains('\n'));
        assert!(t.contains('"'));
        assert!(t.contains("Привет"));
        assert!(t.contains('é'));
        let out = dump(&v);
        let v2 = parse(&out).unwrap();
        assert_eq!(v, v2);
    }

    #[test]
    fn numbers_and_negative() {
        let v = parse(r#"{"p":-3.5,"q":100,"r":0.25}"#).unwrap();
        assert_eq!(v.f("p"), Some(-3.5));
        assert_eq!(v.i("q"), Some(100));
        assert_eq!(v.f("r"), Some(0.25));
    }

    #[test]
    fn rejects_garbage() {
        assert!(parse("").is_none());
        assert!(parse("{").is_none());
        assert!(parse("[1,]").is_none());
        assert!(parse("{\"a\"}").is_none());
        assert!(parse("tru").is_none());
        assert!(parse("{} trailing").is_none());
    }

    #[test]
    fn nested_control_chars() {
        let v = parse(r#"{"k":"a\tb\rc"}"#).unwrap();
        assert_eq!(v.s("k"), Some("a\tb\rc"));
    }
}
