//! `.oxmake.state`: what each target was last built from.
use super::hash;
use crate::util::*;

const FILE: &str = ".oxmake.state";
const MAGIC: &str = "oxmake-state 1";

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Rec {
    /// hash of the expanded recipe; empty when recipes aren't tracked
    pub recipe: String,
    pub deps: Vec<(Str, String)>,
}
#[derive(Default)]
pub struct Db {
    loaded: bool,
    recs: Map<Str, Rec>,
    /// name -> (mtime, size, hash), so unchanged files aren't re-read
    files: Map<Str, (i64, u64, String)>,
    /// name -> (last run, longest chain ending here), in ms
    times: Map<Str, (u64, u64)>,
    dirty_times: bool,
    dirty: Set<Str>,
    dirty_files: Set<Str>,
}

pub fn enc(n: &[u8]) -> String {
    let mut o = String::with_capacity(n.len());
    for &c in n {
        if c.is_ascii_graphic() && c != b'%' {
            o.push(c as char)
        } else {
            o.push_str(&format!("%{c:02X}"))
        }
    }
    o
}
pub fn dec(t: &str) -> Option<Bytes> {
    let b = t.as_bytes();
    let mut o = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            o.push(u8::from_str_radix(t.get(i + 1..i + 3)?, 16).ok()?);
            i += 3
        } else {
            o.push(b[i]);
            i += 1
        }
    }
    Some(o)
}

type Tables = (Map<Str, Rec>, Map<Str, (i64, u64, String)>, Map<Str, (u64, u64)>);
fn read() -> Tables {
    let mut t: Tables = Default::default();
    let Ok(d) = std::fs::read_to_string(FILE) else { return t };
    let mut l = d.lines();
    if l.next() != Some(MAGIC) {
        return t;
    }
    for x in l {
        // a damaged line only costs a rebuild
        let _ = (|| {
            let mut w = x.split(' ');
            match w.next()? {
                "F" => {
                    let n = dec(w.next()?)?;
                    let v = (w.next()?.parse().ok()?, w.next()?.parse().ok()?, w.next()?.to_string());
                    t.1.insert(s(&n), v);
                }
                "T" => {
                    let n = dec(w.next()?)?;
                    let r = w.next()?;
                    let mut rec = Rec { recipe: if r == "-" { String::new() } else { r.into() }, deps: vec![] };
                    while let Some(d) = w.next() {
                        rec.deps.push((s(&dec(d)?), w.next()?.to_string()))
                    }
                    t.0.insert(s(&n), rec);
                }
                "D" => {
                    let n = dec(w.next()?)?;
                    t.2.insert(s(&n), (w.next()?.parse().ok()?, w.next()?.parse().ok()?));
                }
                _ => {}
            }
            Some(())
        })();
    }
    t
}

impl Db {
    fn load(&mut self) {
        if !self.loaded {
            self.loaded = true;
            (self.recs, self.files, self.times) = read()
        }
    }
    pub fn get(&mut self, n: &[u8]) -> Option<&Rec> {
        self.load();
        self.recs.get(n)
    }
    pub fn put(&mut self, n: Str, r: Rec) {
        self.load();
        if self.recs.get(&n) != Some(&r) {
            self.dirty.insert(n.clone());
            self.recs.insert(n, r);
        }
    }
    pub fn chain_time(&mut self, n: &[u8]) -> u64 {
        self.load();
        self.times.get(n).map_or(0, |t| t.1)
    }
    pub fn run_time(&mut self, n: &[u8]) -> u64 {
        self.load();
        self.times.get(n).map_or(0, |t| t.0)
    }
    pub fn put_time(&mut self, n: Str, t: (u64, u64)) {
        self.load();
        self.dirty_times = true;
        self.times.insert(n, t);
    }
    /// Content hash of a regular file, cached by timestamp and size.
    pub fn file_hash(&mut self, n: &[u8]) -> Option<String> {
        self.load();
        let md = std::fs::metadata(path(n)).ok()?;
        if !md.is_file() {
            return None;
        }
        use std::os::unix::fs::MetadataExt;
        let (t, z) = (md.mtime() * 1_000_000_000 + md.mtime_nsec(), md.size());
        if let Some((a, b, h)) = self.files.get(n) {
            if *a == t && *b == z {
                return Some(h.clone());
            }
        }
        let h = hash::hex(&std::fs::read(path(n)).ok()?);
        // a file touched within the clock's granularity could change again unnoticed
        if now_ns() - t > 20_000_000 {
            self.files.insert(s(n), (t, z, h.clone()));
            self.dirty_files.insert(s(n));
        }
        Some(h)
    }
    /// Merge our changes into the file on disk, which a sub-make may have updated meanwhile.
    pub fn save(&mut self) {
        if self.dirty.is_empty() && self.dirty_files.is_empty() && !self.dirty_times {
            return;
        }
        let (mut r, mut f, mut d) = read();
        if self.dirty_times {
            d.extend(self.times.drain())
        }
        for n in self.dirty.drain() {
            r.insert(n.clone(), self.recs[&n].clone());
        }
        for n in self.dirty_files.drain() {
            f.insert(n.clone(), self.files[&n].clone());
        }
        let mut o = format!("{MAGIC}\n");
        let mut fk: Vec<_> = f.into_iter().collect();
        fk.sort();
        for (n, (t, z, h)) in fk {
            o.push_str(&format!("F {} {t} {z} {h}\n", enc(&n)))
        }
        let mut rk: Vec<_> = r.into_iter().collect();
        rk.sort_by(|a, b| a.0.cmp(&b.0));
        for (n, r) in rk {
            o.push_str(&format!("T {} {}", enc(&n), if r.recipe.is_empty() { "-" } else { &r.recipe }));
            for (d, h) in r.deps {
                o.push_str(&format!(" {} {h}", enc(&d)))
            }
            o.push('\n')
        }
        let mut dk: Vec<_> = d.into_iter().collect();
        dk.sort();
        for (n, (a, b)) in dk {
            o.push_str(&format!("D {} {a} {b}\n", enc(&n)))
        }
        let tmp = format!("{FILE}.{}", std::process::id());
        if std::fs::write(&tmp, o).and_then(|_| std::fs::rename(&tmp, FILE)).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_round_trip() {
        for n in [&b"a b%c"[..], b"\xff\n\t", b"plain/x.o"] {
            assert_eq!(dec(&enc(n)).unwrap(), n)
        }
        assert_eq!(dec("%4"), None);
    }
}
