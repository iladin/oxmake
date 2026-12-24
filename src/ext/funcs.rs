//! Extra functions: arithmetic, list and text helpers.
use crate::state::*;
use crate::util::*;

// Names avoid common commands: `$(date ...)` is a frequent typo for `$(shell date ...)`.
const FUNCS: &[(&[u8], usize, usize)] = &[
    (b"find-program", 1, 1),
    (b"getenv", 1, 2),
    (b"git-info", 1, 1),
    (b"hashfile", 1, 1),
    (b"joinwith", 2, 2),
    (b"json", 2, 2),
    (b"lower", 1, 1),
    (b"math", 1, 1),
    (b"now", 1, 1),
    (b"relpath", 1, 2),
    (b"reverse", 1, 1),
    (b"rglob", 1, 1),
    (b"semver", 1, 1),
    (b"seq", 2, 3),
    (b"sha256", 1, 1),
    (b"shquote", 1, 1),
    (b"splitby", 2, 2),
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

/// Files matching a pattern in which `**` spans directories. Hidden directories are skipped.
fn rglob(p: &[u8]) -> Vec<Bytes> {
    fn walk(dir: &[u8], rest: &[&[u8]], out: &mut Set<Bytes>) {
        let join = |n: &[u8]| -> Bytes {
            match dir {
                b"" => n.to_vec(),
                b"/" => [b"/", n].concat(),
                _ => [dir, b"/", n].concat(),
            }
        };
        let Some((&part, more)) = rest.split_first() else { return };
        if part != b"**" && !has_glob(part) {
            let n = join(part);
            if more.is_empty() {
                if path(&n).symlink_metadata().is_ok() {
                    out.insert(n);
                }
            } else {
                walk(&n, more, out)
            }
            return;
        }
        if part == b"**" {
            walk(dir, if more.is_empty() { &[b"*"] } else { more }, out)
        }
        let Ok(rd) = std::fs::read_dir(path(if dir.is_empty() { b"." } else { dir })) else { return };
        for e in rd.flatten() {
            let name = os_bytes(&e.file_name());
            let hidden = name[0] == b'.';
            if part == b"**" {
                // symlinked directories could loop
                if !hidden && e.file_type().is_ok_and(|t| t.is_dir()) {
                    walk(&join(&name), rest, out)
                }
            } else if (!hidden || part[0] == b'.') && fnmatch(part, &name) {
                if more.is_empty() {
                    out.insert(join(&name));
                } else if e.path().is_dir() {
                    walk(&join(&name), more, out)
                }
            }
        }
    }
    let mut out = Set::default();
    let (root, p) = if p[0] == b'/' { (&b"/"[..], &p[1..]) } else { (&b""[..], p) };
    let parts: Vec<&[u8]> = p.split(|c| *c == b'/').filter(|x| !x.is_empty()).collect();
    walk(root, &parts, &mut out);
    let mut v: Vec<Bytes> = out.into_iter().collect();
    v.sort();
    v
}
fn relpath(p: &[u8], base: &[u8]) -> Option<Bytes> {
    let (p, b) = (crate::expand::abspath(p)?, crate::expand::abspath(base)?);
    let split = |x: &[u8]| x.split(|c| *c == b'/').filter(|w| !w.is_empty()).map(|w| w.to_vec()).collect::<Vec<_>>();
    let (p, b) = (split(&p), split(&b));
    let n = p.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let mut v = vec![b"..".to_vec(); b.len() - n];
    v.extend_from_slice(&p[n..]);
    Some(if v.is_empty() { b".".to_vec() } else { v.join(&b'/') })
}
/// `strftime` in UTC, using $SOURCE_DATE_EPOCH when set so builds can be reproduced.
fn now(fmt: &[u8]) -> Bytes {
    let t = std::env::var("SOURCE_DATE_EPOCH").ok().and_then(|v| v.trim().parse::<i64>().ok()).unwrap_or(now_ns() / 1_000_000_000);
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        libc::gmtime_r(&t, &mut tm);
        let mut b = vec![0u8; 256 + fmt.len() * 8];
        let n = libc::strftime(b.as_mut_ptr() as *mut _, b.len(), cstr(fmt).as_ptr(), &tm);
        b.truncate(n);
        b
    }
}
pub fn shquote(t: &[u8]) -> Bytes {
    let mut o = vec![b'\''];
    for &c in t {
        if c == b'\'' {
            o.extend_from_slice(b"'\\''")
        } else {
            o.push(c)
        }
    }
    o.push(b'\'');
    o
}
fn git_info(what: &[u8]) -> Option<Bytes> {
    let a: &[&str] = match what {
        b"sha" => &["rev-parse", "HEAD"],
        b"short" => &["rev-parse", "--short", "HEAD"],
        b"branch" => &["rev-parse", "--abbrev-ref", "HEAD"],
        b"tag" => &["describe", "--tags", "--abbrev=0"],
        b"describe" => &["describe", "--tags", "--always", "--dirty"],
        b"root" => &["rev-parse", "--show-toplevel"],
        b"dirty" => &["status", "--porcelain", "--untracked-files=no"],
        _ => return None,
    };
    let o = std::process::Command::new("git").args(a).stdin(std::process::Stdio::null()).output();
    // outside a repository, or before the first tag, there is simply nothing to say
    let t = o.ok().filter(|o| o.status.success()).map(|o| trim(&o.stdout).to_vec()).unwrap_or_default();
    Some(if what == b"dirty" && !t.is_empty() { b"dirty".to_vec() } else { t })
}
fn flat(j: &super::json::J) -> String {
    use super::json::J;
    match j {
        J::Str(s) => s.clone(),
        J::Null => String::new(),
        J::Arr(a) if a.iter().all(|x| !matches!(x, J::Arr(_) | J::Obj(_))) => a.iter().map(flat).collect::<Vec<_>>().join(" "),
        J::Obj(o) => o.iter().map(|x| x.0.clone()).collect::<Vec<_>>().join(" "),
        x => x.write(),
    }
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
        b"rglob" => {
            let v: Vec<Bytes> = words(&a[0]).flat_map(rglob).collect();
            out.extend(v.join(&b' '))
        }
        b"relpath" => {
            let base = a.get(1).map(|b| trim(b)).filter(|b| !b.is_empty()).unwrap_or(b".").to_vec();
            let v: Vec<Bytes> = words(&a[0]).filter_map(|w| relpath(w, &base)).collect();
            out.extend(v.join(&b' '))
        }
        b"json" => {
            let (f, k) = (trim(&a[0]).to_vec(), lossy(trim(&a[1])).into_owned());
            let t = match std::fs::read(path(&f)) {
                Ok(t) => t,
                Err(e) => {
                    let t = strerror(e.raw_os_error().unwrap_or(0));
                    m.fatal_here([b"json: ", &f[..], b": ", t.as_bytes()].concat())
                }
            };
            match super::json::parse(&lossy(&t)) {
                Err(e) => m.fatal_here([b"json: ", &f[..], b": ", e.as_bytes()].concat()),
                Ok(j) => {
                    let mut c = Some(&j);
                    for p in k.split('.').filter(|p| !p.is_empty()) {
                        c = c.and_then(|c| c.get(p))
                    }
                    // a missing key is empty, like an undefined variable
                    out.extend(c.map(flat).unwrap_or_default().into_bytes())
                }
            }
        }
        b"getenv" => {
            let n = trim(&a[0]);
            let v = m.orig_env.iter().find(|e| e.0 == n && !e.1.is_empty()).map(|e| e.1.clone());
            out.extend(v.unwrap_or_else(|| a.get(1).cloned().unwrap_or_default()))
        }
        b"git-info" => {
            let w = trim(&a[0]).to_vec();
            if !m.feat.git.contains_key(&w) {
                match git_info(&w) {
                    Some(v) => m.feat.git.insert(w.clone(), v),
                    None => m.fatal_here([b"git-info: unknown item '", &w[..], b"' (use sha, short, branch, tag, describe, dirty or root)"].concat()),
                };
            }
            out.extend_from_slice(&m.feat.git[&w])
        }
        b"semver" => {
            let t = lossy(&a[0]).into_owned();
            let w: Vec<&str> = t.split_whitespace().collect();
            match w[..] {
                [x, o, y] => match super::recipe::version_test(x, o, y) {
                    Some(true) => out.push(b'1'),
                    Some(false) => {}
                    None => m.fatal_here(format!("semver: unknown operator '{o}'")),
                },
                _ => m.fatal_here(format!("semver: expected 'VERSION OP VERSION', got '{}'", t.trim())),
            }
        }
        b"find-program" => {
            let v = words(&a[0]).find_map(|w| super::recipe::find_program(&lossy(w)));
            out.extend(v.unwrap_or_default().into_bytes())
        }
        b"now" => out.extend(now(trim(&a[0]))),
        b"shquote" => out.extend(shquote(&a[0])),
        b"splitby" => {
            let mut t = Vec::new();
            if a[0].is_empty() {
                m.fatal_here("splitby: empty separator")
            }
            crate::expand::subst(&mut t, &a[1], &a[0], b" ");
            out.extend(words(&t).collect::<Vec<_>>().join(&b' '))
        }
        b"joinwith" => out.extend(words(&a[1]).collect::<Vec<_>>().join(&a[0][..])),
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
    fn relative_paths() {
        let r = |a: &str, b: &str| String::from_utf8(relpath(a.as_bytes(), b.as_bytes()).unwrap()).unwrap();
        assert_eq!(r("/a/b/c", "/a/x"), "../b/c");
        assert_eq!(r("/a", "/a"), ".");
        assert_eq!(r("/a/../b", "/"), "b");
    }
    #[test]
    fn quoting() {
        assert_eq!(shquote(b"it's $x"), b"'it'\\''s $x'");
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
