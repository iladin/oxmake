//! Content-addressed build cache (`.CACHE`, `--cache`).
//!
//! An entry's key covers the target's name, its expanded recipe and the content of every
//! prerequisite make knows about. Headers discovered through `.DEPFILE` are only known after
//! a build, so each stored variant also lists them with their hashes and is used only if they
//! still match.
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
    fn cache_key(&mut self, f: FileId) -> Option<PathBuf> {
        if self.files[f].cmds.is_none() || self.outputs(f).iter().any(|n| crate::archive::is_member(n)) {
            return None;
        }
        let mut t = b"oxmake-cache 1\n".to_vec();
        for n in self.outputs(f) {
            t.extend_from_slice(&n);
            t.push(0)
        }
        t.extend(self.hash_recipe(f).into_bytes());
        if let Some(k) = self.ext_var(f, b".CACHE_KEY") {
            t.extend_from_slice(b"\nkey ");
            t.extend_from_slice(&k)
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
            t.extend_from_slice(&n);
            t.push(0);
            t.extend(self.feat.db.file_hash(&n)?.into_bytes())
        }
        let k = hash::hex(&t);
        Some(self.cache_dir().join(&k[..2]).join(&k[2..]))
    }

    pub fn cache_fetch(&mut self, f: FileId) -> bool {
        let Some(dir) = self.cache_key(f) else { return false };
        let Ok(rd) = std::fs::read_dir(&dir) else { return false };
        let mut outs = self.outputs(f);
        if let Some(d) = self.depfile_name(f) {
            outs.push(s(&d))
        }
        'variant: for v in rd.flatten() {
            let v = v.path();
            let Ok(meta) = std::fs::read(v.join("inputs")) else { continue };
            for l in meta.split(|c| *c == b'\n').filter(|l| l.len() > 65) {
                if self.feat.db.file_hash(&l[65..]).map_or(true, |h| h.as_bytes() != &l[..64]) {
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
        let mut outs = self.outputs(f);
        if outs.iter().any(|o| !path(o).is_file()) {
            return;
        }
        let mut inputs: Vec<Bytes> = Vec::new();
        if let Some(d) = self.depfile_name(f) {
            if let Ok(t) = std::fs::read(path(&d)) {
                for n in super::parse_depfile(&t) {
                    match self.feat.db.file_hash(&n) {
                        Some(h) => inputs.push([h.as_bytes(), b" ", &n].concat()),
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
