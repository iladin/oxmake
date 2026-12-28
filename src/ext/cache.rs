//! Content-addressed build cache (`.CACHE`, `--cache`).
//!
//! An entry's key covers the target's name, its expanded recipe and the content of every
//! prerequisite make knows about. Headers discovered through `.DEPFILE` are only known after
//! a build, so each stored variant also lists them with their hashes and is used only if they
//! still match.
//!
//! Keys are tied to the paths they name, so an absolute path in a recipe (`$(CURDIR)`, a tool's
//! directory) would make every work directory a separate cache. `.CACHE_ROOTS` lists directories
//! that don't change the outputs: each is replaced by a marker before hashing, and put back when
//! a stored entry is read, so two checkouts at different paths share entries.
use super::hash;
use crate::state::*;
use crate::util::*;
use std::path::PathBuf;

impl Make {
    pub fn cache_dir(&self) -> PathBuf {
        if let Some(d) = self.o.cache.as_ref().filter(|d| !d.is_empty()) {
            return d.into();
        }
        if let Some(d) = std::env::var_os("OXMAKE_CACHE").filter(|d| !d.is_empty()) {
            return d.into();
        }
        let base = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from).or_else(|| {
            std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache"))
        });
        base.unwrap_or_else(|| "/tmp".into()).join("oxmake")
    }
    fn outputs(&self, f: FileId) -> Vec<Str> {
        let mut v = vec![self.files[f].name.clone()];
        v.extend(self.files[f].also_make.iter().map(|p| self.files[*p].name.clone()));
        v
    }
    /// The directories in `.CACHE_ROOTS` with their place in the list, longest first, so a
    /// root inside another is matched before it.
    fn cache_roots(&mut self, f: FileId) -> Vec<(usize, Bytes)> {
        let Some(v) = self.ext_var(f, b".CACHE_ROOTS") else { return vec![] };
        let mut r: Vec<(usize, Bytes)> = v
            .split(|c| c.is_ascii_whitespace())
            .filter(|w| !w.is_empty())
            .map(|w| {
                let mut w = w.to_vec();
                while w.len() > 1 && w.last() == Some(&b'/') {
                    w.pop();
                }
                w
            })
            .enumerate()
            .filter(|(_, w)| w.len() > 1)
            .collect();
        r.sort_by(|a, b| b.1.len().cmp(&a.1.len()));
        r
    }
    fn cache_key(&mut self, f: FileId) -> Option<PathBuf> {
        if self.files[f].cmds.is_none() || self.outputs(f).iter().any(|n| crate::archive::is_member(n)) {
            return None;
        }
        let roots = self.cache_roots(f);
        let mut t = b"oxmake-cache 1\n".to_vec();
        for n in self.outputs(f) {
            t.extend(unroot(&n, &roots));
            t.push(0)
        }
        if roots.is_empty() {
            t.extend(self.hash_recipe(f).into_bytes());
        } else {
            let r = self.recipe_text(f);
            t.extend(hash::hex(&unroot(&r, &roots)).into_bytes());
        }
        if let Some(k) = self.ext_var(f, b".CACHE_KEY") {
            t.extend_from_slice(b"\nkey ");
            t.extend(unroot(&k, &roots))
        }
        for i in 0..self.files[f].deps.len() {
            let d = &self.files[f].deps[i];
            if d.order_only || d.soft {
                continue;
            }
            let x = self.dep_file(f, i);
            if self.files[x].phony {
                return None;
            }
            let n = self.files[x].name.clone();
            t.push(b'\n');
            t.extend(unroot(&n, &roots));
            t.push(0);
            t.extend(self.feat.db.file_hash(&n)?.into_bytes())
        }
        let k = hash::hex(&t);
        Some(self.cache_dir().join(&k[..2]).join(&k[2..]))
    }

    pub fn cache_fetch(&mut self, f: FileId) -> bool {
        let Some(dir) = self.cache_key(f) else { return false };
        let Ok(rd) = std::fs::read_dir(&dir) else { return false };
        let roots = self.cache_roots(f);
        let mut outs = self.outputs(f);
        if let Some(d) = self.depfile_name(f) {
            outs.push(s(&d))
        }
        'variant: for v in rd.flatten() {
            let v = v.path();
            let Ok(meta) = std::fs::read(v.join("inputs")) else { continue };
            for l in meta.split(|c| *c == b'\n').filter(|l| l.len() > 65) {
                let Some(n) = reroot(&l[65..], &roots) else { continue 'variant };
                if self.feat.db.file_hash(&n).map_or(true, |h| h.as_bytes() != &l[..64]) {
                    continue 'variant;
                }
            }
            // copy beside the destination, then rename, so a crash never leaves half a file
            for (i, o) in outs.iter().enumerate() {
                let src = v.join(i.to_string());
                if !src.exists() {
                    if i + 1 == outs.len() && i > 0 {
                        continue;
                    }
                    continue 'variant;
                }
                let tmp = [&o[..], format!(".{}.tmp", std::process::id()).as_bytes()].concat();
                let r = std::fs::copy(&src, path(&tmp))
                    .and_then(|_| {
                        let c = cstr(&tmp);
                        unsafe { libc::utimes(c.as_ptr(), std::ptr::null()) };
                        std::fs::rename(path(&tmp), path(o))
                    });
                if r.is_err() {
                    let _ = std::fs::remove_file(path(&tmp));
                    return false;
                }
            }
            // pruning goes by last use
            if let Ok(h) = std::fs::File::options().append(true).open(v.join("inputs")) {
                let _ = h.set_modified(std::time::SystemTime::now());
            }
            self.rec_cached(f);
            if !self.o.is_silent() {
                let m = [b"cached ", &outs[0][..], b"\n"].concat();
                self.sout(&m)
            }
            return true;
        }
        false
    }

    pub fn cache_store(&mut self, f: FileId) {
        let Some(dir) = self.cache_key(f) else { return };
        let roots = self.cache_roots(f);
        let mut outs = self.outputs(f);
        if outs.iter().any(|o| !path(o).is_file()) {
            return;
        }
        let mut inputs: Vec<Bytes> = Vec::new();
        if let Some(d) = self.depfile_name(f) {
            if let Ok(t) = std::fs::read(path(&d)) {
                for n in super::parse_depfile(&t) {
                    match self.feat.db.file_hash(&n) {
                        Some(h) => inputs.push([h.as_bytes(), b" ", &unroot(&n, &roots)].concat()),
                        None => return,
                    }
                }
                outs.push(s(&d))
            }
        }
        inputs.sort();
        let meta = inputs.join(&b'\n');
        let id = hash::hex(&meta)[..16].to_string();
        let end = dir.join(&id);
        if end.exists() {
            return;
        }
        let tmp = dir.join(format!("{id}.{}", std::process::id()));
        let r = std::fs::create_dir_all(&tmp).and_then(|_| {
            for (i, o) in outs.iter().enumerate() {
                std::fs::copy(path(o), tmp.join(i.to_string()))?;
            }
            std::fs::write(tmp.join("inputs"), &meta)?;
            std::fs::rename(&tmp, &end)
        });
        if r.is_err() {
            for i in 0..outs.len() {
                let _ = std::fs::remove_file(tmp.join(i.to_string()));
            }
            let _ = std::fs::remove_file(tmp.join("inputs"));
            let _ = std::fs::remove_dir(&tmp);
        }
    }
}

fn path_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-' | b'+' | b'/')
}

/// Can a path start at `i`: at the start, after a byte that can't be in a path, or straight
/// after a one-letter option such as `-I` or `-L`.
fn starts_path(t: &[u8], i: usize) -> bool {
    i == 0
        || !path_byte(t[i - 1])
        || (i >= 2 && t[i - 1].is_ascii_alphabetic() && t[i - 2] == b'-' && (i == 2 || !path_byte(t[i - 3])))
}

/// Replace each root with a marker wherever it starts a path and is followed by `/` or by
/// something that ends the path. `/w` matches in `cd /w/src` and `-I/w` but not in `/x/w`
/// or `/work`.
pub(crate) fn unroot(t: &[u8], roots: &[(usize, Bytes)]) -> Bytes {
    if roots.is_empty() {
        return t.to_vec();
    }
    let mut o = Vec::with_capacity(t.len());
    let mut i = 0;
    'at: while i < t.len() {
        if starts_path(t, i) {
            for (n, r) in roots {
                let e = i + r.len();
                if t[i..].starts_with(r) && (e == t.len() || t[e] == b'/' || !path_byte(t[e])) {
                    o.extend_from_slice(format!("\0root{n}\0").as_bytes());
                    i = e;
                    continue 'at;
                }
            }
        }
        o.push(t[i]);
        i += 1
    }
    o
}

/// Put the roots back; `None` if a marker names a root this makefile doesn't list.
pub(crate) fn reroot(t: &[u8], roots: &[(usize, Bytes)]) -> Option<Bytes> {
    let mut o = Vec::with_capacity(t.len());
    let mut i = 0;
    while i < t.len() {
        if t[i..].starts_with(b"\0root") {
            let at = i + 5;
            let e = at + t[at..].iter().position(|c| *c == 0)?;
            let n: usize = std::str::from_utf8(&t[at..e]).ok()?.parse().ok()?;
            o.extend_from_slice(&roots.iter().find(|r| r.0 == n)?.1);
            i = e + 1;
            continue;
        }
        o.push(t[i]);
        i += 1
    }
    Some(o)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn r(v: &[&str]) -> Vec<(usize, Bytes)> {
        let mut r: Vec<_> = v.iter().enumerate().map(|(i, s)| (i, s.as_bytes().to_vec())).collect();
        r.sort_by(|a, b| b.1.len().cmp(&a.1.len()));
        r
    }
    #[test]
    fn roots_match_whole_paths() {
        let roots = r(&["/w", "/w/tools"]);
        let u = |t: &str| String::from_utf8(unroot(t.as_bytes(), &roots)).unwrap().replace('\0', "|");
        assert_eq!(u("cd /w/src && /w/tools/cc /w"), "cd |root0|/src && |root1|/cc |root0|");
        assert_eq!(u("/work /x/w a/w x-I/w --I/w"), "/work /x/w a/w x-I/w --I/w");
        assert_eq!(u("-I/w -L/w/tools,-rpath,/w '/w' X=/w"), "-I|root0| -L|root1|,-rpath,|root0| '|root0|' X=|root0|");
    }
    #[test]
    fn reroot_undoes_unroot() {
        let a = r(&["/a/one", "/a/two"]);
        let b = r(&["/b/1", "/b/22"]);
        let t = unroot(b"/a/one/x.h /a/two/y.h", &a);
        assert_eq!(reroot(&t, &b).unwrap(), b"/b/1/x.h /b/22/y.h");
        assert!(reroot(&t, &r(&["/only"])).is_none());
    }
}
