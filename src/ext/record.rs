//! `--record`: everything a build decided and did, in order, with the files as they were.
//!
//! `.oxmake-rec/N/log` has one event per line, fields separated by blanks and %-encoded.
//! File contents and recipe output live once each in `.oxmake-rec/objects`, by SHA-256.
use super::db::enc;
use super::hash;
use crate::job::Job;
use crate::state::*;
use crate::util::*;
use std::io::Write;
use std::path::PathBuf;
use std::time::Instant;

pub const DIR: &str = ".oxmake-rec";
const KEEP: usize = 10;
/// contents of larger files are hashed but not kept
const MAX_BLOB: u64 = 32 << 20;

pub struct Recorder {
    pub id: u32,
    log: std::io::BufWriter<std::fs::File>,
    t0: Instant,
    seen: Map<Str, String>,
}

pub fn object(h: &str) -> PathBuf {
    PathBuf::from(DIR).join("objects").join(&h[..2]).join(&h[2..])
}
pub fn builds() -> Vec<u32> {
    let mut v: Vec<u32> = std::fs::read_dir(DIR)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.parse().ok())
        .collect();
    v.sort();
    v
}

impl Recorder {
    fn put(&mut self, kind: char, f: &[&[u8]]) {
        let mut l = kind.to_string();
        for x in f {
            l.push(' ');
            // an empty field still needs a mark
            l.push_str(&if x.is_empty() { "%".to_string() } else { enc(x) })
        }
        l.push('\n');
        let _ = self.log.write_all(l.as_bytes());
    }
    fn blob(&mut self, b: &[u8]) -> String {
        let h = hash::hex(b);
        self.store(&h, |p| std::fs::write(p, b));
        h
    }
    fn store(&self, h: &str, write: impl Fn(&std::path::Path) -> std::io::Result<()>) {
        let p = object(h);
        if p.exists() {
            return;
        }
        let _ = std::fs::create_dir_all(p.parent().unwrap());
        let t = p.with_extension(std::process::id().to_string());
        if write(&t).and_then(|_| std::fs::rename(&t, &p)).is_err() {
            let _ = std::fs::remove_file(&t);
        }
    }
}

impl Make {
    pub fn rec_open(&mut self, args: &[Bytes]) {
        use std::os::unix::fs::DirBuilderExt;
        // makefile values and file contents can be private
        let mk = |p: &str| std::fs::DirBuilder::new().recursive(true).mode(0o700).create(p);
        let id = builds().last().map_or(1, |n| n + 1);
        let r = mk(DIR)
            .and_then(|_| std::fs::write(format!("{DIR}/.gitignore"), "*\n"))
            .and_then(|_| mk(&format!("{DIR}/{id}")))
            .and_then(|_| std::fs::File::create(format!("{DIR}/{id}/log")));
        match r {
            Ok(f) => {
                let mut r = Recorder { id, log: std::io::BufWriter::new(f), t0: Instant::now(), seen: Default::default() };
                let cmd: Vec<Bytes> = args.to_vec();
                let now = now_ns().to_string();
                r.put('H', &[b"1", now.as_bytes(), &getcwd().unwrap_or_default(), &cmd.join(&b' ')]);
                self.feat.rec = Some(r)
            }
            Err(e) => {
                let t = strerror(e.raw_os_error().unwrap_or(0));
                self.fatal(None, format!("--record: {DIR}: {t}"))
            }
        }
    }
    /// The makefiles changed and are about to be read again: start over.
    pub fn rec_abandon(&mut self) {
        if let Some(r) = self.feat.rec.take() {
            let _ = std::fs::remove_dir_all(format!("{DIR}/{}", r.id));
        }
    }
    pub fn rec_close(&mut self) {
        let Some(mut r) = self.feat.rec.take() else { return };
        let ms = r.t0.elapsed().as_millis().to_string();
        r.put('X', &[self.feat.exit.unwrap_or(0).to_string().as_bytes(), ms.as_bytes()]);
        let _ = r.log.flush();
        prune();
    }

    pub fn saw_assignment(&mut self, set: &VarSet, name: &[u8], value: &[u8], origin: Origin, rec: bool, at: Option<&Floc>) {
        if matches!(origin, Origin::Automatic | Origin::Default | Origin::Env | Origin::EnvOverride) || name.starts_with(b"-*-") {
            return;
        }
        let global = std::rc::Rc::ptr_eq(set, &self.global);
        let old = set.borrow().get(name).map(|v| (v.borrow().value.clone(), v.borrow().origin));
        let loses = old.as_ref().is_some_and(|o| o.1 > origin && o.1 != Origin::Automatic);
        let place: Bytes = match at {
            Some(f) => [&f.file[..], format!(":{}", f.line).as_bytes()].concat(),
            None if origin == Origin::Command => b"command line".to_vec(),
            None => b"set by make".to_vec(),
        };
        if self.o.val("trace-var").is_some_and(|t| t.as_bytes() == name) {
            let was = match &old {
                Some((v, _)) => [b"'", &v[..], b"' -> "].concat(),
                None => vec![],
            };
            let tail: &[u8] = match (loses, global) {
                (true, _) => b" (ignored: a stronger setting wins)",
                (_, false) => b" (for one target)",
                _ => b"",
            };
            self.eout(&[&place[..], b": ", name, b": ", &was, b"'", value, b"'", tail, b"\n"].concat())
        }
        if loses || name == b"MAKEFLAGS" || name == b"CURDIR" || name == b".DEFAULT_GOAL" {
            return;
        }
        if let Some(r) = &mut self.feat.rec {
            let scope: &[u8] = if global { b"global" } else { b"target" };
            r.put('V', &[name, value, &place, if rec { b"=" } else { b":=" }, scope])
        }
    }

    /// Note a file's current content if it differs from what was last noted.
    fn rec_file(&mut self, n: &Str) {
        let h = self.feat.db.file_hash(n).unwrap_or_else(|| "-".into());
        let Some(r) = &mut self.feat.rec else { return };
        let old = r.seen.get(n).map(|x| x.as_str());
        if old == Some(&h[..]) || (old.is_none() && h == "-") {
            return;
        }
        let size = std::fs::metadata(path(n)).map_or(0, |m| m.len());
        if h != "-" && size <= MAX_BLOB {
            r.store(&h, |p| std::fs::copy(path(n), p).map(|_| ()))
        }
        r.put('F', &[n, h.as_bytes(), size.to_string().as_bytes()]);
        r.seen.insert(n.clone(), h);
    }
    pub fn rec_fresh(&mut self, f: FileId) {
        if self.feat.main_phase && self.files[f].cmds.is_some() {
            let n = self.files[f].name.clone();
            if let Some(r) = &mut self.feat.rec {
                r.put('U', &[&n])
            }
        }
    }
    pub fn rec_stale(&mut self, f: FileId, why: &str) {
        if self.feat.main_phase {
            let n = self.files[f].name.clone();
            if let Some(r) = &mut self.feat.rec {
                r.put('D', &[&n, why.as_bytes()])
            }
        }
    }
    fn rec_outputs(&self, f: FileId) -> Vec<Str> {
        std::iter::once(f)
            .chain(self.files[f].also_make.clone())
            .filter(|x| !self.files[*x].phony && !crate::archive::is_member(&self.files[*x].name))
            .map(|x| self.files[x].name.clone())
            .collect()
    }
    pub fn rec_start(&mut self, f: FileId, lines: &[(Bytes, u8, usize)]) {
        if self.feat.rec.is_none() || !self.relevant() {
            return;
        }
        for i in 0..self.files[f].deps.len() {
            let d = self.dep_file(f, i);
            if !self.files[d].phony {
                let n = self.files[d].name.clone();
                self.rec_file(&n)
            }
        }
        for n in self.rec_outputs(f) {
            self.rec_file(&n)
        }
        let n = self.files[f].name.clone();
        let at = self.files[f].cmds.as_ref().and_then(|c| c.floc.clone());
        let at = at.map(|f| [&f.file[..], format!(":{}", f.line).as_bytes()].concat()).unwrap_or(b"built-in rule".to_vec());
        let cmd = lines.iter().map(|l| &l.0[..]).collect::<Vec<_>>().join(&b'\n');
        if let Some(r) = &mut self.feat.rec {
            r.put('S', &[&n, &at, &cmd])
        }
    }
    pub fn rec_end(&mut self, j: &Job, st: Status) {
        if self.feat.rec.is_none() {
            return;
        }
        for n in self.rec_outputs(j.file) {
            self.rec_file(&n)
        }
        let n = self.files[j.file].name.clone();
        let what = if st == Status::Failed {
            self.feat.failures.iter().rev().find(|f| f.0 == n).map_or("Failed".into(), |f| f.2.clone())
        } else {
            "ok".to_string()
        };
        let ms = j.started.elapsed().as_millis().to_string();
        if let Some(r) = &mut self.feat.rec {
            let h = r.blob(&j.text);
            r.put('E', &[&n, what.as_bytes(), ms.as_bytes(), h.as_bytes(), &j.location()]);
            let _ = r.log.flush();
        }
    }
    pub fn rec_cached(&mut self, f: FileId) {
        for n in self.rec_outputs(f) {
            self.rec_file(&n)
        }
        let n = self.files[f].name.clone();
        if let Some(r) = &mut self.feat.rec {
            r.put('C', &[&n])
        }
    }
}

/// Keep the most recent recordings and only the objects they mention.
fn prune() {
    let all = builds();
    if all.len() <= KEEP {
        return;
    }
    for id in &all[..all.len() - KEEP] {
        let _ = std::fs::remove_dir_all(format!("{DIR}/{id}"));
    }
    let mut live: Set<String> = Default::default();
    for id in &all[all.len() - KEEP..] {
        for l in std::fs::read_to_string(format!("{DIR}/{id}/log")).unwrap_or_default().lines() {
            live.extend(l.split(' ').filter(|w| w.len() == 64).map(String::from))
        }
    }
    for d in std::fs::read_dir(format!("{DIR}/objects")).into_iter().flatten().flatten() {
        for o in std::fs::read_dir(d.path()).into_iter().flatten().flatten() {
            let h = format!("{}{}", d.file_name().to_string_lossy(), o.file_name().to_string_lossy());
            if !live.contains(&h) {
                let _ = std::fs::remove_file(o.path());
            }
        }
    }
}
