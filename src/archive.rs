//! `lib(member)` support: reading ar indexes and touching members.
use crate::util::*;

pub fn split(name: &[u8]) -> Option<(&[u8], &[u8])> {
    let o = name.iter().position(|&c| c == b'(')?;
    (o > 0 && name.last() == Some(&b')') && name.len() > o + 2).then(|| (&name[..o], &name[o + 1..name.len() - 1]))
}
pub fn is_member(name: &[u8]) -> bool {
    split(name).is_some()
}

/// (name, was truncated, date, header offset)
fn members(lib: &[u8]) -> Vec<(Bytes, bool, i64, usize)> {
    let mut out = Vec::new();
    let Ok(d) = std::fs::read(path(lib)) else { return out };
    let thin = d.starts_with(b"!<thin>\n");
    if !d.starts_with(b"!<arch>\n") && !thin {
        return out;
    }
    let mut p = 8;
    let mut names: Bytes = Vec::new();
    let num = |b: &[u8]| -> usize { std::str::from_utf8(trim(b)).ok().and_then(|s| s.parse().ok()).unwrap_or(0) };
    while p + 60 <= d.len() {
        let h = &d[p..p + 60];
        let raw = rtrim(&h[..16]);
        let date = num(&h[16..28]) as i64;
        let size = num(&h[48..58]);
        let body = p + 60;
        let mut in_body = size;
        if raw == b"//" {
            names = d.get(body..body + size).unwrap_or(b"").to_vec();
        } else if raw != b"/" && raw != b"/SYM64/" && !raw.starts_with(b"__.SYMDEF") {
            let mut trunc = false;
            let name = if raw.len() > 1 && raw[0] == b'/' && raw[1].is_ascii_digit() {
                let o = num(&raw[1..]).min(names.len());
                let e = names[o..].iter().position(|&c| c == b'\n').map(|e| o + e).unwrap_or(names.len());
                names[o..e].strip_suffix(b"/").unwrap_or(&names[o..e]).to_vec()
            } else if let Some(n) = raw.strip_prefix(b"#1/") {
                let n = num(n);
                let b = d.get(body..body + n).unwrap_or(b"");
                b[..b.iter().position(|&c| c == 0).unwrap_or(b.len())].to_vec()
            } else {
                trunc = raw.len() >= 15 && raw.last() != Some(&b'/') || raw.len() == 16;
                raw.strip_suffix(b"/").unwrap_or(raw).to_vec()
            };
            if thin {
                in_body = 0
            }
            out.push((name, trunc, date, p));
        }
        p = body + in_body + (in_body & 1);
    }
    out
}

fn same(member: &[u8], entry: &(Bytes, bool, i64, usize)) -> bool {
    let m = basename(member);
    m == &entry.0[..] || (entry.1 && m.len() > entry.0.len() && m.starts_with(&entry.0))
}

pub fn member_date(lib: &[u8], member: &[u8]) -> Option<i64> {
    members(lib).iter().find(|e| same(member, e)).map(|e| e.2)
}
pub fn glob_members(lib: &[u8], pat: &[u8]) -> Vec<Bytes> {
    let mut v: Vec<Bytes> = members(lib).into_iter().map(|e| e.0).filter(|n| fnmatch(pat, n)).collect();
    v.sort();
    v.dedup();
    v
}
/// Set a member's date to now (`make -t`). Err(true) means the member is missing.
pub fn touch_member(lib: &[u8], member: &[u8]) -> Result<(), bool> {
    use std::io::{Seek, SeekFrom, Write};
    let e = members(lib).into_iter().find(|e| same(member, e)).ok_or(path(lib).exists())?;
    let mut f = std::fs::OpenOptions::new().write(true).open(path(lib)).map_err(|_| false)?;
    f.seek(SeekFrom::Start(e.3 as u64 + 16)).map_err(|_| false)?;
    write!(f, "{:<12}", now_ns() / 1_000_000_000).map_err(|_| false)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn splits() {
        assert_eq!(split(b"lib.a(x.o)"), Some((&b"lib.a"[..], &b"x.o"[..])));
        assert_eq!(split(b"(x.o)"), None);
        assert_eq!(split(b"foo(bar).baz"), None);
    }
}
