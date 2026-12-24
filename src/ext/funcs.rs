//! Extra functions: arithmetic, list and text helpers.
use crate::state::*;
use crate::util::*;

const FUNCS: &[(&[u8], usize, usize)] = &[
    (b"hashfile", 1, 1),
    (b"lower", 1, 1),
    (b"math", 1, 1),
    (b"reverse", 1, 1),
    (b"seq", 2, 3),
    (b"sha256", 1, 1),
    (b"uniq", 1, 1),
    (b"upper", 1, 1),
];
pub fn lookup(n: &[u8]) -> Option<(&'static [u8], usize, usize)> {
    FUNCS.binary_search_by(|f| f.0.cmp(n)).ok().map(|i| FUNCS[i])
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Num {
    I(i64),
    F(f64),
}
use Num::*;
impl Num {
    fn f(self) -> f64 {
        match self {
            I(i) => i as f64,
            F(f) => f,
        }
    }
}
/// Precedence-climbing evaluator for `$(math ...)`.
struct Calc<'a> {
    t: &'a [u8],
    p: usize,
}
type R = Result<Num, String>;
impl Calc<'_> {
    fn ws(&mut self) {
        while self.p < self.t.len() && space(self.t[self.p]) {
            self.p += 1
        }
    }
    fn op(&mut self) -> Option<(&'static str, u8)> {
        self.ws();
        const OPS: &[(&str, u8)] = &[
            ("**", 5), ("==", 1), ("!=", 1), ("<=", 2), (">=", 2), ("<", 2), (">", 2), ("+", 3), ("-", 3), ("*", 4),
            ("/", 4), ("%", 4),
        ];
        OPS.iter().find(|o| self.t[self.p..].starts_with(o.0.as_bytes())).copied()
    }
    fn expr(&mut self, min: u8) -> R {
        let mut l = self.atom()?;
        while let Some((o, pr)) = self.op() {
            if pr < min {
                break;
            }
            self.p += o.len();
            // ** binds to the right
            let r = self.expr(if o == "**" { pr } else { pr + 1 })?;
            l = Self::apply(o, l, r)?
        }
        Ok(l)
    }
    fn apply(o: &str, a: Num, b: Num) -> R {
        let of = || format!("integer overflow in '{o}'");
        Ok(match (o, a, b) {
            ("+", I(x), I(y)) => I(x.checked_add(y).ok_or_else(of)?),
            ("-", I(x), I(y)) => I(x.checked_sub(y).ok_or_else(of)?),
            ("*", I(x), I(y)) => I(x.checked_mul(y).ok_or_else(of)?),
            ("/" | "%", _, I(0)) => return Err("division by zero".into()),
            ("/", I(x), I(y)) => I(x.checked_div(y).ok_or_else(of)?),
            ("%", I(x), I(y)) => I(x.checked_rem(y).ok_or_else(of)?),
            ("**", I(x), I(y)) if y >= 0 => {
                I(u32::try_from(y).ok().and_then(|y| x.checked_pow(y)).ok_or_else(of)?)
            }
            ("+", x, y) => F(x.f() + y.f()),
            ("-", x, y) => F(x.f() - y.f()),
            ("*", x, y) => F(x.f() * y.f()),
            ("/", x, y) => F(x.f() / y.f()),
            ("%", x, y) => F(x.f() % y.f()),
            ("**", x, y) => F(x.f().powf(y.f())),
            // comparisons yield 1 or nothing, so they work directly in $(if)
            (c, x, y) => {
                let t = match (x, y) {
                    (I(x), I(y)) => x.cmp(&y),
                    _ => x.f().partial_cmp(&y.f()).ok_or("not comparable")?,
                };
                let b = match c {
                    "==" => t.is_eq(),
                    "!=" => t.is_ne(),
                    "<" => t.is_lt(),
                    "<=" => t.is_le(),
                    ">" => t.is_gt(),
                    _ => t.is_ge(),
                };
                I(b as i64)
            }
        })
    }
    fn atom(&mut self) -> R {
        self.ws();
        match self.t.get(self.p) {
            Some(b'-') => {
                self.p += 1;
                // -2**2 is -(2**2)
                Ok(match self.expr(5)? {
                    I(i) => I(i.checked_neg().ok_or("integer overflow")?),
                    F(f) => F(-f),
                })
            }
            Some(b'(') => {
                self.p += 1;
                let v = self.expr(0)?;
                self.ws();
                if self.t.get(self.p) != Some(&b')') {
                    return Err("missing ')'".into());
                }
                self.p += 1;
                Ok(v)
            }
            Some(c) if c.is_ascii_digit() || *c == b'.' => {
                let b = self.p;
                if self.t[b..].starts_with(b"0x") {
                    self.p += 2;
                    while self.t.get(self.p).is_some_and(|c| c.is_ascii_hexdigit()) {
                        self.p += 1
                    }
                    let h = lossy(&self.t[b + 2..self.p]).into_owned();
                    return i64::from_str_radix(&h, 16).map(I).map_err(|_| format!("bad number '0x{h}'"));
                }
                while self.t.get(self.p).is_some_and(|c| c.is_ascii_digit() || *c == b'.') {
                    self.p += 1
                }
                let n = lossy(&self.t[b..self.p]).into_owned();
                if n.contains('.') {
                    n.parse().map(F).map_err(|_| format!("bad number '{n}'"))
                } else {
                    n.parse().map(I).map_err(|_| format!("bad number '{n}'"))
                }
            }
            Some(_) => Err(format!("unexpected '{}'", lossy(&self.t[self.p..]))),
            None => Err("unexpected end of expression".into()),
        }
    }
}
fn math(t: &[u8]) -> Result<String, String> {
    let mut c = Calc { t, p: 0 };
    let v = c.expr(0)?;
    c.ws();
    if c.p < t.len() {
        return Err(format!("unexpected '{}'", lossy(&t[c.p..])));
    }
    Ok(match v {
        I(i) => i.to_string(),
        F(f) => {
            let r = format!("{f:.6}");
            r.trim_end_matches('0').trim_end_matches('.').to_string()
        }
    })
}

pub fn run(m: &mut Make, out: &mut Bytes, name: &[u8], a: Vec<Bytes>) {
    match name {
        b"math" => match math(&a[0]) {
            Ok(v) => out.extend_from_slice(v.as_bytes()),
            Err(e) => m.fatal_here([b"math: ", e.as_bytes(), b" in '", trim(&a[0]), b"'"].concat()),
        },
        b"upper" => out.extend(a[0].to_ascii_uppercase()),
        b"lower" => out.extend(a[0].to_ascii_lowercase()),
        b"reverse" => {
            let mut v: Vec<&[u8]> = words(&a[0]).collect();
            v.reverse();
            out.extend(v.join(&b' '))
        }
        b"uniq" => {
            let mut seen: Set<&[u8]> = Default::default();
            let v: Vec<&[u8]> = words(&a[0]).filter(|w| seen.insert(w)).collect();
            out.extend(v.join(&b' '))
        }
        b"seq" => {
            let mut n = Vec::new();
            for x in &a {
                match lossy(trim(x)).parse::<i64>() {
                    Ok(v) => n.push(v),
                    Err(_) => m.fatal_here([b"seq: not an integer: '", trim(x), b"'"].concat()),
                }
            }
            let step = n.get(2).copied().unwrap_or(if n[1] >= n[0] { 1 } else { -1 });
            if step == 0 {
                m.fatal_here("seq: step must not be zero")
            }
            let mut i = n[0];
            let mut v = Vec::new();
            while (step > 0 && i <= n[1]) || (step < 0 && i >= n[1]) {
                v.push(i.to_string());
                match i.checked_add(step) {
                    Some(x) => i = x,
                    None => break,
                }
            }
            out.extend(v.join(" ").into_bytes())
        }
        b"sha256" => out.extend(super::hash::hex(&a[0]).into_bytes()),
        b"hashfile" => {
            let mut v = Vec::new();
            for w in words(&a[0]) {
                match std::fs::read(path(w)) {
                    Ok(d) => v.push(super::hash::hex(&d)),
                    Err(e) => {
                        let t = strerror(e.raw_os_error().unwrap_or(0));
                        m.fatal_here([b"hashfile: ", w, b": ", t.as_bytes()].concat())
                    }
                }
            }
            out.extend(v.join(" ").into_bytes())
        }
        _ => unreachable!(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sorted() {
        assert!(FUNCS.windows(2).all(|w| w[0].0 < w[1].0));
    }
    #[test]
    fn arithmetic() {
        for (e, r) in [
            ("1 + 2 * 3", "7"),
            ("(1+2)*3", "9"),
            ("2 ** 3 ** 2", "512"),
            ("-2 ** 2", "-4"),
            ("7 / 2", "3"),
            ("7 / 2.0", "3.5"),
            ("0x10 % 7", "2"),
            ("3 > 2", "1"),
            ("1 - 2 - 3", "-4"),
            ("2 * -3", "-6"),
        ] {
            assert_eq!(math(e.as_bytes()).unwrap(), r, "{e}")
        }
        assert!(math(b"1 / 0").is_err());
        assert!(math(b"9223372036854775807 + 1").is_err());
        assert!(math(b"1 +").is_err());
        assert!(math(b"1 2").is_err());
    }
}
