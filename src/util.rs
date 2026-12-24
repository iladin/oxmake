//! Byte-string helpers, quoting, globbing and small OS wrappers.
use std::ffi::CString;
use std::hash::{BuildHasherDefault, Hasher};
use std::rc::Rc;

pub type Bytes = Vec<u8>;
pub type Str = Rc<[u8]>;

/// FxHash: make's tables are dominated by short names, where SipHash is pure overhead.
#[derive(Default, Clone, Copy)]
pub struct Fx(u64);
impl Hasher for Fx {
    fn write(&mut self, b: &[u8]) {
        let mut chunks = b.chunks_exact(8);
        for c in &mut chunks {
            self.add(u64::from_le_bytes(c.try_into().unwrap()));
        }
        for &x in chunks.remainder() {
            self.add(x as u64);
        }
    }
    fn write_usize(&mut self, i: usize) {
        self.add(i as u64)
    }
    fn write_u32(&mut self, i: u32) {
        self.add(i as u64)
    }
    fn write_u8(&mut self, i: u8) {
        self.add(i as u64)
    }
    fn finish(&self) -> u64 {
        self.0
    }
}
impl Fx {
    #[inline]
    fn add(&mut self, w: u64) {
        self.0 = (self.0.rotate_left(5) ^ w).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}
pub type Map<K, V> = std::collections::HashMap<K, V, BuildHasherDefault<Fx>>;
pub type Set<K> = std::collections::HashSet<K, BuildHasherDefault<Fx>>;

pub fn s(b: &[u8]) -> Str {
    Rc::from(b)
}
pub fn lossy(b: &[u8]) -> std::borrow::Cow<'_, str> {
    String::from_utf8_lossy(b)
}
#[inline]
pub fn blank(c: u8) -> bool {
    c == b' ' || c == b'\t'
}
#[inline]
pub fn space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c)
}
pub fn ltrim(mut b: &[u8]) -> &[u8] {
    while let [c, r @ ..] = b {
        if space(*c) {
            b = r
        } else {
            break;
        }
    }
    b
}
pub fn rtrim(mut b: &[u8]) -> &[u8] {
    while let [r @ .., c] = b {
        if space(*c) {
            b = r
        } else {
            break;
        }
    }
    b
}
pub fn trim(b: &[u8]) -> &[u8] {
    rtrim(ltrim(b))
}
pub fn words(b: &[u8]) -> impl Iterator<Item = &[u8]> {
    b.split(|c| space(*c)).filter(|w| !w.is_empty())
}
pub fn find(h: &[u8], n: &[u8]) -> Option<usize> {
    find_from(h, n, 0)
}
pub fn find_from(h: &[u8], n: &[u8], start: usize) -> Option<usize> {
    if n.is_empty() {
        return Some(start);
    }
    if h.len() < n.len() {
        return None;
    }
    let first = n[0];
    let last = h.len() - n.len();
    let mut i = start;
    while i <= last {
        match h[i..=last].iter().position(|&c| c == first) {
            None => return None,
            Some(p) => {
                i += p;
                if &h[i..i + n.len()] == n {
                    return Some(i);
                }
                i += 1;
            }
        }
    }
    None
}
pub fn contains(h: &[u8], c: u8) -> bool {
    h.contains(&c)
}
pub fn join(items: &[Str], sep: u8) -> Bytes {
    let mut out = Vec::new();
    for (i, it) in items.iter().enumerate() {
        if i > 0 {
            out.push(sep)
        }
        out.extend_from_slice(it)
    }
    out
}
/// Index just past the variable reference beginning at `b[i] == '$'`.
pub fn skip_ref(b: &[u8], i: usize) -> usize {
    let mut p = i + 1;
    if p >= b.len() {
        return p;
    }
    let (o, c) = match b[p] {
        b'(' => (b'(', b')'),
        b'{' => (b'{', b'}'),
        _ => return p + 1,
    };
    let mut depth = 0;
    while p < b.len() {
        if b[p] == o {
            depth += 1
        } else if b[p] == c {
            depth -= 1;
            if depth == 0 {
                return p + 1;
            }
        }
        p += 1
    }
    p
}
/// Find the first char satisfying `stop` that isn't backslash-quoted; removes the quoting
/// backslashes in front of matches (`\#` -> `#`, `\\#` -> `\` + match). Optionally skips `$(...)`.
pub fn find_unquote(b: &mut Bytes, from: usize, skip_vars: bool, stop: impl Fn(u8) -> bool) -> Option<usize> {
    let mut p = from;
    while p < b.len() {
        if skip_vars && b[p] == b'$' {
            p = skip_ref(b, p);
            continue;
        }
        if stop(b[p]) {
            let mut n = 0;
            while p - n > from && b[p - n - 1] == b'\\' {
                n += 1
            }
            if n == 0 {
                return Some(p);
            }
            let keep = n / 2;
            b.drain(p - n + keep..p);
            p = p - n + keep;
            if n % 2 == 0 {
                return Some(p);
            }
            p += 1;
            continue;
        }
        p += 1
    }
    None
}
/// Locate an unquoted `%`, removing quoting backslashes. Returns new text and position.
pub fn find_percent(p: &[u8]) -> (Bytes, Option<usize>) {
    let mut v = p.to_vec();
    let r = find_unquote(&mut v, 0, false, |c| c == b'%');
    (v, r)
}
pub fn percent_pos(p: &[u8]) -> Option<usize> {
    if !p.contains(&b'%') {
        return None;
    }
    find_percent(p).1
}
/// A pattern split at its `%`.
#[derive(Clone, Debug)]
pub struct Pat {
    pub text: Bytes,
    pub pct: Option<usize>,
}
impl Pat {
    pub fn new(p: &[u8]) -> Pat {
        let (text, pct) = find_percent(p);
        Pat { text, pct }
    }
    pub fn matches<'a>(&self, w: &'a [u8]) -> Option<&'a [u8]> {
        match self.pct {
            None => (self.text == w).then_some(&w[..0]),
            Some(i) => {
                let (pre, suf) = (&self.text[..i], &self.text[i + 1..]);
                (w.len() >= pre.len() + suf.len() && w.starts_with(pre) && w.ends_with(suf))
                    .then(|| &w[pre.len()..w.len() - suf.len()])
            }
        }
    }
    pub fn subst(&self, stem: &[u8]) -> Bytes {
        match self.pct {
            None => self.text.clone(),
            Some(i) => [&self.text[..i], stem, &self.text[i + 1..]].concat(),
        }
    }
}
pub fn dirname(p: &[u8]) -> &[u8] {
    match p.iter().rposition(|&c| c == b'/') {
        Some(i) => &p[..i + 1],
        None => b"./",
    }
}
pub fn basename(p: &[u8]) -> &[u8] {
    match p.iter().rposition(|&c| c == b'/') {
        Some(i) => &p[i + 1..],
        None => p,
    }
}
pub fn cstr(b: &[u8]) -> CString {
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    CString::new(&b[..end]).unwrap()
}
pub fn errno() -> i32 {
    std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
}
pub fn strerror(e: i32) -> String {
    unsafe { std::ffi::CStr::from_ptr(libc::strerror(e)).to_string_lossy().into_owned() }
}
pub fn path(b: &[u8]) -> &std::path::Path {
    use std::os::unix::ffi::OsStrExt;
    std::path::Path::new(std::ffi::OsStr::from_bytes(b))
}
pub fn os_bytes(o: &std::ffi::OsStr) -> Bytes {
    use std::os::unix::ffi::OsStrExt;
    o.as_bytes().to_vec()
}
pub fn getcwd() -> Option<Bytes> {
    std::env::current_dir().ok().map(|p| os_bytes(p.as_os_str()))
}
pub fn has_glob(b: &[u8]) -> bool {
    b.iter().any(|c| matches!(c, b'*' | b'?' | b'['))
}
/// Sorted glob; `None` when nothing matched.
pub fn glob(p: &[u8]) -> Option<Vec<Bytes>> {
    let c = cstr(p);
    unsafe {
        let mut g: libc::glob_t = std::mem::zeroed();
        let r = libc::glob(c.as_ptr(), 0, None, &mut g);
        let out = if r == 0 {
            let mut v: Vec<Bytes> = (0..g.gl_pathc as usize)
                .map(|i| std::ffi::CStr::from_ptr(*g.gl_pathv.add(i)).to_bytes().to_vec())
                .collect();
            v.sort();
            (!v.is_empty()).then_some(v)
        } else {
            None
        };
        libc::globfree(&mut g);
        out
    }
}
pub fn fnmatch(pat: &[u8], name: &[u8]) -> bool {
    let (a, b) = (cstr(pat), cstr(name));
    unsafe { libc::fnmatch(a.as_ptr(), b.as_ptr(), 0) == 0 }
}
pub fn tilde(name: &[u8]) -> Bytes {
    if name.first() != Some(&b'~') {
        return name.to_vec();
    }
    let end = name.iter().position(|&c| c == b'/').unwrap_or(name.len());
    let home: Option<Bytes> = if end == 1 {
        std::env::var_os("HOME").map(|h| os_bytes(&h)).or_else(|| unsafe {
            let p = libc::getpwuid(libc::getuid());
            (!p.is_null()).then(|| std::ffi::CStr::from_ptr((*p).pw_dir).to_bytes().to_vec())
        })
    } else {
        let u = cstr(&name[1..end]);
        unsafe {
            let p = libc::getpwnam(u.as_ptr());
            (!p.is_null()).then(|| std::ffi::CStr::from_ptr((*p).pw_dir).to_bytes().to_vec())
        }
    };
    match home {
        Some(mut h) => {
            h.extend_from_slice(&name[end..]);
            h
        }
        None => name.to_vec(),
    }
}
pub fn fmt_time(ns: i64) -> String {
    let (sec, nsec) = (ns.div_euclid(1_000_000_000), ns.rem_euclid(1_000_000_000));
    unsafe {
        let t = sec as libc::time_t;
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:09}",
            tm.tm_year + 1900,
            tm.tm_mon + 1,
            tm.tm_mday,
            tm.tm_hour,
            tm.tm_min,
            tm.tm_sec,
            nsec
        )
    }
}
pub fn now_ns() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as i64).unwrap_or(0)
}
/// Write everything to a raw descriptor, bypassing buffering.
pub fn write_all_fd(fd: i32, mut b: &[u8]) -> bool {
    while !b.is_empty() {
        let n = unsafe { libc::write(fd, b.as_ptr() as *const _, b.len()) };
        if n < 0 {
            let e = errno();
            if e == libc::EINTR {
                continue;
            }
            if e == libc::EAGAIN {
                let mut p = libc::pollfd { fd, events: libc::POLLOUT, revents: 0 };
                unsafe { libc::poll(&mut p, 1, 100) };
                continue;
            }
            return false;
        }
        b = &b[n as usize..];
    }
    true
}
pub fn set_cloexec(fd: i32, on: bool) {
    unsafe {
        let f = libc::fcntl(fd, libc::F_GETFD);
        libc::fcntl(fd, libc::F_SETFD, if on { f | libc::FD_CLOEXEC } else { f & !libc::FD_CLOEXEC });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unquote_percent() {
        let p = Pat::new(b"a\\%b%c");
        assert_eq!(p.text, b"a%b%c");
        assert_eq!(p.pct, Some(3));
        assert_eq!(p.matches(b"a%bXYc"), Some(&b"XY"[..]));
    }
    #[test]
    fn even_backslashes_keep_match() {
        let mut v = b"a\\\\#b".to_vec();
        assert_eq!(find_unquote(&mut v, 0, true, |c| c == b'#'), Some(2));
        assert_eq!(v, b"a\\#b");
    }
    #[test]
    fn skip_nested_refs() {
        assert_eq!(skip_ref(b"$(a $(b) c)d", 0), 11);
        assert_eq!(skip_ref(b"$xd", 0), 2);
    }
    #[test]
    fn substring() {
        assert_eq!(find(b"abcabd", b"abd"), Some(3));
        assert_eq!(find(b"ab", b"abc"), None);
    }
}
