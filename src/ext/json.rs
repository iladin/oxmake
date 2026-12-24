//! A small JSON reader and writer.
use super::report::json_str;

#[derive(Clone, Debug, PartialEq)]
pub enum J {
    Null,
    Bool(bool),
    /// kept as written, so ids and big numbers survive a round trip
    Num(String),
    Str(String),
    Arr(Vec<J>),
    Obj(Vec<(String, J)>),
}

impl J {
    pub fn get(&self, k: &str) -> Option<&J> {
        match self {
            J::Obj(o) => o.iter().rev().find(|x| x.0 == k).map(|x| &x.1),
            J::Arr(a) => a.get(k.parse::<usize>().ok()?),
            _ => None,
        }
    }
    pub fn str(&self) -> Option<&str> {
        match self {
            J::Str(s) => Some(s),
            _ => None,
        }
    }
    #[cfg(test)]
    pub fn arr(&self) -> &[J] {
        match self {
            J::Arr(a) => a,
            _ => &[],
        }
    }
    pub fn write(&self) -> String {
        match self {
            J::Null => "null".into(),
            J::Bool(b) => b.to_string(),
            J::Num(n) => n.clone(),
            J::Str(s) => json_str(s.as_bytes()),
            J::Arr(a) => format!("[{}]", a.iter().map(J::write).collect::<Vec<_>>().join(",")),
            J::Obj(o) => {
                let v: Vec<String> = o.iter().map(|(k, v)| format!("{}:{}", json_str(k.as_bytes()), v.write())).collect();
                format!("{{{}}}", v.join(","))
            }
        }
    }
}

pub fn parse(t: &str) -> Result<J, String> {
    let mut p = P { b: t.as_bytes(), t, i: 0, depth: 0 };
    let v = p.value()?;
    p.ws();
    if p.i < t.len() {
        return Err(p.bad("unexpected text after the value"));
    }
    Ok(v)
}
struct P<'a> {
    b: &'a [u8],
    t: &'a str,
    i: usize,
    depth: usize,
}
impl P<'_> {
    fn bad(&self, m: &str) -> String {
        let line = 1 + self.b[..self.i.min(self.b.len())].iter().filter(|c| **c == b'\n').count();
        format!("line {line}: {m}")
    }
    fn ws(&mut self) {
        while matches!(self.b.get(self.i), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.i += 1
        }
    }
    fn value(&mut self) -> Result<J, String> {
        self.ws();
        match self.b.get(self.i) {
            Some(b'{') => self.seq(b'}'),
            Some(b'[') => self.seq(b']'),
            Some(b'"') => self.string().map(J::Str),
            Some(b'-' | b'0'..=b'9') => {
                let s = self.i;
                while matches!(self.b.get(self.i), Some(b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9')) {
                    self.i += 1
                }
                let n = &self.t[s..self.i];
                n.parse::<f64>().map_err(|_| self.bad("bad number"))?;
                Ok(J::Num(n.into()))
            }
            _ => {
                for (w, v) in [("true", J::Bool(true)), ("false", J::Bool(false)), ("null", J::Null)] {
                    if self.b[self.i..].starts_with(w.as_bytes()) {
                        self.i += w.len();
                        return Ok(v);
                    }
                }
                Err(self.bad("expected a value"))
            }
        }
    }
    fn seq(&mut self, end: u8) -> Result<J, String> {
        self.depth += 1;
        if self.depth > 200 {
            return Err(self.bad("nested too deeply"));
        }
        self.i += 1;
        let (mut a, mut o) = (vec![], vec![]);
        self.ws();
        if self.b.get(self.i) == Some(&end) {
            self.i += 1
        } else {
            loop {
                if end == b'}' {
                    self.ws();
                    if self.b.get(self.i) != Some(&b'"') {
                        return Err(self.bad("expected a key"));
                    }
                    let k = self.string()?;
                    self.ws();
                    if self.b.get(self.i) != Some(&b':') {
                        return Err(self.bad("expected ':'"));
                    }
                    self.i += 1;
                    let v = self.value()?;
                    o.push((k, v))
                } else {
                    let v = self.value()?;
                    a.push(v)
                }
                self.ws();
                let c = self.b.get(self.i).copied();
                self.i += 1;
                match c {
                    Some(b',') => {}
                    Some(c) if c == end => break,
                    _ => {
                        self.i -= 1;
                        return Err(self.bad(&format!("expected ',' or '{}'", end as char)));
                    }
                }
            }
        }
        self.depth -= 1;
        Ok(if end == b'}' { J::Obj(o) } else { J::Arr(a) })
    }
    fn string(&mut self) -> Result<String, String> {
        self.i += 1;
        let mut o = String::new();
        loop {
            let s = self.i;
            while !matches!(self.b.get(self.i), None | Some(b'"' | b'\\')) {
                self.i += 1
            }
            o.push_str(&self.t[s..self.i]);
            match self.b.get(self.i) {
                None => return Err(self.bad("unterminated string")),
                Some(b'"') => {
                    self.i += 1;
                    return Ok(o);
                }
                _ => {
                    self.i += 1;
                    let c = self.b.get(self.i).copied();
                    self.i += 1;
                    o.push(match c {
                        Some(b'n') => '\n',
                        Some(b't') => '\t',
                        Some(b'r') => '\r',
                        Some(b'b') => '\u{8}',
                        Some(b'f') => '\u{c}',
                        Some(b'u') => {
                            let a = self.hex()?;
                            if (0xd800..0xdc00).contains(&a) && self.b[self.i..].starts_with(b"\\u") {
                                self.i += 2;
                                let b = self.hex()?;
                                char::from_u32(0x10000 + ((a - 0xd800) << 10) + (b.wrapping_sub(0xdc00) & 0x3ff)).unwrap_or('\u{fffd}')
                            } else {
                                char::from_u32(a).unwrap_or('\u{fffd}')
                            }
                        }
                        Some(c @ (b'"' | b'\\' | b'/')) => c as char,
                        _ => return Err(self.bad("bad escape")),
                    })
                }
            }
        }
    }
    fn hex(&mut self) -> Result<u32, String> {
        let h = self.t.get(self.i..self.i + 4).and_then(|h| u32::from_str_radix(h, 16).ok()).ok_or(self.bad("bad \\u escape"))?;
        self.i += 4;
        Ok(h)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn round_trip() {
        let t = r#"{"a":[1,2.5e3,"x\n\"é😀"],"b":{"c":null,"d":true},"e":[]}"#;
        let j = parse(t).unwrap();
        assert_eq!(j.write(), t);
        assert_eq!(j.get("a").unwrap().get("0"), Some(&J::Num("1".into())));
        assert_eq!(parse(r#""\ud83d\ude00\u00e9""#).unwrap(), J::Str("😀é".into()));
    }
    #[test]
    fn rejects() {
        for t in ["", "{", "[1,]", "{\"a\" 1}", "\"x", "tru", "1 2", "\"\\q\"", "{a:1}"] {
            assert!(parse(t).is_err(), "{t}")
        }
        assert!(parse(&"[".repeat(100_000)).is_err());
    }
}
