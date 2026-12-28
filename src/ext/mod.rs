//! Features beyond GNU make. Everything here is opt-in: a makefile that uses none of the
//! special targets, variables, directives or flags below behaves exactly as under GNU make.
use crate::job::Job;
use crate::state::*;
use crate::util::*;
use std::time::{Duration, Instant};
pub mod analyze;
pub mod cache;
pub mod db;
pub mod diagnose;
pub mod drive;
pub mod emit;
pub mod funcs;
pub mod hash;
pub mod json;
pub mod list;
pub mod mcp;
pub mod modes;
pub mod recipe;
pub mod record;
pub mod report;
pub mod rewind;
pub mod watch;

/// Which targets a special target such as `.CACHE` covers.
#[derive(Default)]
pub enum Cover {
    #[default]
    Off,
    All,
    Some(Vec<Pat>),
}
impl Cover {
    pub fn has(&self, name: &[u8]) -> bool {
        match self {
            Cover::Off => false,
            Cover::All => true,
            Cover::Some(p) => p.iter().any(|p| p.matches(name).is_some()),
        }
    }
}

pub struct Event {
    pub file: FileId,
    pub name: Str,
    pub start: Instant,
    pub end: Instant,
    pub lane: usize,
    pub ok: bool,
    /// stopped because something else failed
    pub killed: bool,
    pub at: Bytes,
    pub output: Bytes,
}

#[derive(Default)]
pub struct Feat {
    // ---- bookkeeping shared with the core ----
    pub main_phase: bool,
    pub had_overrides: bool,
    pub quiet_dirs: bool,
    /// loaded objects taken out for rebuilding: (file, spec, location)
    pub reload: Vec<(FileId, Bytes, Option<Floc>)>,
    pub target_lines: Map<Str, Floc>,
    pub ignore: Set<FileId>,
    pub silent: Set<FileId>,
    pub warned_suffix: Set<FileId>,
    pub global_extra: Vec<Dep>,
    pub flag_patterns: Vec<FileId>,
    pub pattern_peers: Set<(FileId, FileId)>,
    pub pipe_fds: Option<(i32, i32)>,
    pub failures: Vec<(Str, Bytes, String)>,
    // ---- extensions ----
    pub want_docs: bool,
    pub group: Option<Str>,
    /// some makefile set .DEPFILE, .TIMEOUT, .RETRIES or .POOL
    pub vars_used: bool,
    pub pools: Map<Str, usize>,
    pub content: Cover,
    pub track: Cover,
    pub cache: Cover,
    pub mkdirs: Cover,
    pub depfiled: Set<FileId>,
    pub db: db::Db,
    pub recipe_hash: Map<FileId, String>,
    pub recipe_text: Map<FileId, Bytes>,
    pub events: Vec<Event>,
    pub t0: Option<Instant>,
    pub total: Option<usize>,
    pub begun: usize,
    pub explained: usize,
    pub cache_hits: usize,
    pub quiet: Cover,
    pub check: Cover,
    pub deadline: Option<(Instant, Duration)>,
    pub exit: Option<i32>,
    /// --record or --trace-var wants to hear about assignments
    pub spy: bool,
    pub rec: Option<record::Recorder>,
    pub confirmed: Set<Bytes>,
    pub git: Map<Bytes, Bytes>,
    pub suggested: bool,
}

#[derive(Default)]
pub struct Limits {
    pub pool: Option<Str>,
    pub timeout: Option<Duration>,
    pub retries: u32,
}

pub fn fmt_dur(d: Duration) -> String {
    let s = d.as_secs_f64();
    if s < 1.0 {
        format!("{:.0}ms", s * 1000.0)
    } else if s < 60.0 {
        format!("{s:.1}s")
    } else {
        format!("{}m{:02}s", s as u64 / 60, s as u64 % 60)
    }
}
/// `90`, `90s`, `1.5m`, `2h`, `250ms`
pub fn parse_dur(t: &str) -> Option<Duration> {
    let t = t.trim();
    let i = t.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(t.len());
    let n: f64 = t[..i].parse().ok()?;
    let k = match t[i..].trim() {
        "" | "s" => 1.0,
        "ms" => 0.001,
        "m" => 60.0,
        "h" => 3600.0,
        _ => return None,
    };
    (n > 0.0 && n * k < 1e9).then(|| Duration::from_secs_f64(n * k))
}

/// Variables that configure extensions per target.
pub fn is_ext_var(n: &[u8]) -> bool {
    n.first() == Some(&b'.') && (matches!(
            n,
            b".DEPFILE" | b".TIMEOUT" | b".RETRIES" | b".POOL" | b".CONFIRM" | b".WORKDIR" | b".MEMORY" | b".NICE" | b".LOCK"
                | b".PASS_ENV" | b".ON_FAIL" | b".CACHE_KEY" | b".CACHE_ROOTS"
        ) || n.starts_with(b".POOL."))
}

impl Make {
    pub fn ext_var(&mut self, f: FileId, name: &[u8]) -> Option<Bytes> {
        if !self.feat.vars_used {
            return None;
        }
        let v = self.in_file_scope(Some(f), |m| m.lookup(name).map(|v| m.expand_var(&v)))?;
        let v = trim(&v).to_vec();
        (!v.is_empty()).then_some(v)
    }

    // ---- .TIMEOUT, .RETRIES, .POOL ------------------------------------------------------

    pub fn limits(&mut self, f: FileId) -> Limits {
        let mut l = Limits::default();
        let at = self.files[f].cmds.as_ref().and_then(|c| c.floc.clone());
        let t = self.ext_var(f, b".TIMEOUT").map(|v| lossy(&v).into_owned()).or_else(|| self.o.timeout.clone());
        if let Some(t) = t {
            match parse_dur(&t) {
                Some(d) => l.timeout = Some(d),
                None => self.fatal(at.as_ref(), format!("invalid timeout '{t}' (use forms like 30s, 5m, 250ms)")),
            }
        }
        let r = self.ext_var(f, b".RETRIES").map(|v| lossy(&v).into_owned()).or_else(|| self.o.retries.clone());
        if let Some(r) = r {
            match r.trim().parse() {
                Ok(n) => l.retries = n,
                Err(_) => self.fatal(at.as_ref(), format!("invalid retry count '{r}'")),
            }
        }
        if let Some(p) = self.ext_var(f, b".POOL") {
            if !self.feat.pools.contains_key(&p[..]) {
                self.fatal(at.as_ref(), [b"pool '", &p[..], b"' is not defined (set .POOL.", &p, b" = N)"].concat())
            }
            l.pool = Some(s(&p))
        }
        l
    }

    // ---- special targets ----------------------------------------------------------------

    pub fn snap_ext(&mut self) {
        let q = self.o.on("quiet-ok");
        let on = (self.o.content_hash, self.o.track, self.o.cache.is_some());
        let mut get = |n: &[u8], flag: bool| -> Cover {
            match self.lookup_file(n).filter(|f| self.files[*f].is_target) {
                Some(f) => {
                    self.expand_deps(f);
                    let d: Vec<Pat> = self.files[f].deps.iter().map(|d| Pat::new(&d.name)).collect();
                    if d.is_empty() {
                        Cover::All
                    } else {
                        Cover::Some(d)
                    }
                }
                None if flag => Cover::All,
                None => Cover::Off,
            }
        };
        let content = get(b".CONTENT_HASH", on.0);
        let track = get(b".TRACK_RECIPES", on.1);
        let cache = get(b".CACHE", on.2);
        let mkdirs = get(b".MKDIRS", false);
        let quiet = get(b".QUIET_OK", q);
        let check = get(b".CHECK_OUTPUTS", false);
        self.feat.content = content;
        self.feat.track = track;
        self.feat.cache = cache;
        self.feat.mkdirs = mkdirs;
        self.feat.quiet = quiet;
        self.feat.check = check;
        if self.feat.vars_used {
            let pools: Vec<VarRef> =
                self.global.borrow().iter().filter(|(k, _)| k.starts_with(b".POOL.")).map(|(_, v)| v.clone()).collect();
            for v in pools {
                let n = v.borrow().name[6..].to_vec();
                let t = lossy(&self.expand_var(&v)).trim().to_string();
                match t.parse::<usize>() {
                    Ok(d) if d > 0 => {
                        self.feat.pools.insert(s(&n), d);
                    }
                    _ => {
                        let fl = v.borrow().floc.clone();
                        self.fatal(fl.as_ref(), [b"pool '", &n[..], b"' needs a positive depth"].concat())
                    }
                }
            }
        }
    }

    // ---- .DEPFILE -----------------------------------------------------------------------

    pub fn depfile_name(&mut self, f: FileId) -> Option<Bytes> {
        if !self.feat.vars_used || self.files[f].cmds.is_none() || self.files[f].phony {
            return None;
        }
        self.in_file_scope(Some(f), |m| m.set_automatic(f, false));
        self.ext_var(f, b".DEPFILE")
    }
    /// Pull in the prerequisites a compiler wrote down last time.
    pub fn add_depfile(&mut self, f: FileId) {
        if !self.feat.vars_used || !self.feat.depfiled.insert(f) {
            return;
        }
        let Some(d) = self.depfile_name(f) else { return };
        let Ok(t) = std::fs::read(path(&d)) else { return };
        let have: Set<Str> = self.files[f].deps.iter().map(|d| d.name.clone()).collect();
        for n in parse_depfile(&t) {
            if have.contains(&n[..]) || n[..] == self.files[f].name[..] {
                continue;
            }
            let known = self.lookup_file(&n).is_some_and(|x| self.files[x].is_target);
            if !known && !self.exists(&n) {
                // the header is gone; rebuild rather than fail with "no rule"
                self.files[f].must = true;
                continue;
            }
            let mut dep = Dep::new(s(&n));
            dep.hidden = true;
            dep.soft = true;
            dep.file = Some(self.enter(&n));
            self.files[f].deps.push(dep)
        }
    }

    // ---- .CONTENT_HASH and .TRACK_RECIPES -----------------------------------------------

    /// Hash of a target's expanded recipe. `$?` varies from run to run, so `$^` stands in for it.
    pub fn hash_recipe(&mut self, f: FileId) -> String {
        if let Some(h) = self.feat.recipe_hash.get(&f) {
            return h.clone();
        }
        let h = hash::hex(&self.recipe_text(f));
        self.feat.recipe_hash.insert(f, h.clone());
        h
    }
    /// The recipe as it would run: expanded, unless expanding it twice would have side effects.
    pub fn recipe_text(&mut self, f: FileId) -> Bytes {
        if let Some(t) = self.feat.recipe_text.get(&f) {
            return t.clone();
        }
        let c = self.files[f].cmds.clone().unwrap();
        let effects = [&b"$(eval"[..], b"$(file", b"$(info", b"$(warning", b"$(error", b"${eval", b"${file"];
        let text = if effects.iter().any(|e| find(&c.text, e).is_some()) {
            // expanding this twice would have side effects
            c.text.clone()
        } else {
            self.in_file_scope(Some(f), |m| {
                m.set_automatic(f, false);
                let all = m.expand(b"$^");
                let set = m.file_vars(f);
                m.define_in(&set, b"?", &all, Origin::Automatic, false, None);
            });
            let l = self.expand_recipe(f, &c);
            self.in_file_scope(Some(f), |m| m.set_automatic(f, false));
            l.into_iter().map(|x| x.0).collect::<Vec<_>>().join(&b'\n')
        };
        self.feat.recipe_text.insert(f, text.clone());
        text
    }
    /// Content hashes of every real prerequisite; `None` if any can't be hashed.
    pub fn hash_deps(&mut self, f: FileId) -> Option<Vec<(Str, String)>> {
        let mut v = Vec::new();
        for i in 0..self.files[f].deps.len() {
            if self.files[f].deps[i].order_only {
                continue;
            }
            let d = self.dep_file(f, i);
            if self.files[d].phony || self.files[d].mtime == mt::NEW {
                return None;
            }
            let n = self.files[d].name.clone();
            let h = self.feat.db.file_hash(&n)?;
            v.push((n, h))
        }
        v.sort();
        v.dedup();
        Some(v)
    }
    /// Second opinion on staleness, after the timestamps have had their say.
    pub fn refine_staleness(&mut self, f: FileId, must: bool, _newer: &[Str], why: &mut &'static str) -> bool {
        let n = self.files[f].name.clone();
        let (ch, tr) = (self.feat.content.has(&n), self.feat.track.has(&n));
        if !(ch || tr) || self.files[f].phony || self.files[f].cmds.is_none() || crate::archive::is_member(&n) {
            return must;
        }
        if self.files[f].grouped && self.files[f].also_make.clone().iter().any(|p| self.mtime(*p, true) == mt::NONE) {
            return must;
        }
        if must && (!ch || !why.is_empty()) {
            return true;
        }
        let recipe = if tr { self.hash_recipe(f) } else { String::new() };
        let rec = self.feat.db.get(&n).cloned();
        if tr && rec.as_ref().is_some_and(|r| !r.recipe.is_empty() && r.recipe != recipe) {
            *why = "recipe changed";
            return true;
        }
        if must {
            let Some(d) = self.hash_deps(f) else { return true };
            return rec.map_or(true, |r| r.deps != d);
        }
        // up to date by timestamp: remember this state as the baseline
        if rec.is_none() || (tr && rec.is_some_and(|r| r.recipe.is_empty())) {
            self.remember(f, recipe)
        }
        false
    }
    fn remember(&mut self, f: FileId, recipe: String) {
        let mut deps = Vec::new();
        if self.feat.content.has(&self.files[f].name.clone()) {
            deps = self.hash_deps(f).unwrap_or_default();
            // the recipe may just have written a depfile; the next run will compare against it
            if let Some(t) = self.depfile_name(f).and_then(|d| std::fs::read(path(&d)).ok()) {
                for n in parse_depfile(&t) {
                    if let Some(h) = self.feat.db.file_hash(&n) {
                        deps.push((s(&n), h))
                    }
                }
                deps.sort();
                deps.dedup()
            }
        }
        for x in std::iter::once(f).chain(self.files[f].also_make.clone()) {
            let n = self.files[x].name.clone();
            self.feat.db.put(n, db::Rec { recipe: recipe.clone(), deps: deps.clone() })
        }
    }

    // ---- around each recipe -------------------------------------------------------------

    /// Runs before a recipe; true means the outputs came from the cache.
    pub fn before_recipe(&mut self, f: FileId) -> bool {
        let n = self.files[f].name.clone();
        if self.files[f].phony {
            return false;
        }
        if self.feat.mkdirs.has(&n) {
            let mut all = vec![n.clone()];
            all.extend(self.files[f].also_make.iter().map(|p| self.files[*p].name.clone()));
            if let Some(d) = self.depfile_name(f) {
                all.push(s(&d))
            }
            for x in all {
                let d = &x[..x.len() - basename(&x).len()];
                if !d.is_empty() && !crate::archive::is_member(&x) {
                    if let Err(e) = std::fs::create_dir_all(path(d)) {
                        let t = strerror(e.raw_os_error().unwrap_or(0));
                        self.err(None, [b"mkdir: ", d, b": ", t.as_bytes()].concat())
                    }
                }
            }
        }
        if self.feat.track.has(&n) {
            self.hash_recipe(f);
        }
        if self.feat.cache.has(&n) && self.cache_fetch(f) {
            self.feat.cache_hits += 1;
            self.commands_started += 1;
            let root = self.files[f].root;
            if let Some(g) = self.goals.get_mut(root) {
                g.changed = true
            }
            self.after_state(f);
            return true;
        }
        false
    }
    pub fn after_recipe(&mut self, f: FileId) {
        let n = self.files[f].name.clone();
        if self.files[f].phony {
            return;
        }
        if self.feat.cache.has(&n) {
            self.cache_store(f)
        }
        self.after_state(f)
    }
    fn after_state(&mut self, f: FileId) {
        let n = self.files[f].name.clone();
        let (ch, tr) = (self.feat.content.has(&n), self.feat.track.has(&n));
        if (ch || tr) && !crate::archive::is_member(&n) {
            let r = if tr { self.hash_recipe(f) } else { String::new() };
            self.remember(f, r)
        }
    }

    // ---- --progress and --profile -------------------------------------------------------

    pub fn progress(&mut self, f: FileId) {
        if !self.o.progress || !self.feat.main_phase || self.o.just_print || self.o.question {
            return;
        }
        if self.feat.total.is_none() {
            let g: Vec<FileId> = self.goals.iter().map(|g| self.resolve(g.file)).collect();
            let n = self.reachable(&g).into_iter().filter(|f| self.files[*f].cmds.is_some()).count();
            self.feat.total = Some(n)
        }
        self.feat.begun = self.files.iter().filter(|x| x.cmds.is_some() && x.state == CState::Finished && !x.builtin).count()
            + self.jobs.running.len()
            + 1;
        let t = self.feat.total.unwrap().max(self.feat.begun);
        let w = t.to_string().len();
        let m = [format!("[{:w$}/{t}] ", self.feat.begun).as_bytes(), &self.files[f].name, b"\n"].concat();
        self.sout(&m)
    }
    pub fn note_done(&mut self, j: &Job, st: Status) {
        if !self.relevant() {
            return;
        }
        self.rec_end(j, st);
        let x = ["summary", "junit", "events", "html", "notify", "slow-first"];
        if self.o.profile.is_some() || x.iter().any(|n| self.o.on(n)) {
            let e = Event {
                file: j.file,
                name: self.files[j.file].name.clone(),
                start: j.started,
                end: Instant::now(),
                lane: j.lane,
                ok: st != Status::Failed,
                killed: self.jobs.dying && st == Status::Failed && self.o.on("fail-fast"),
                at: j.location(),
                output: j.text.clone(),
            };
            self.emit_event(&e);
            self.feat.events.push(e)
        }
    }
    /// Append a job's captured output to its log under --log-dir.
    pub fn log_output(&mut self, f: FileId, fd: i32, first: bool) {
        let Some(dir) = self.o.log_dir.clone() else { return };
        let p = [dir.as_bytes(), b"/", &log_name(&self.files[f].name)].concat();
        let _ = std::fs::create_dir_all(&dir);
        let mut buf = Vec::new();
        let mut b = [0u8; 65536];
        let mut off = 0;
        loop {
            let n = unsafe { libc::pread(fd, b.as_mut_ptr() as *mut _, b.len(), off) };
            if n <= 0 {
                break;
            }
            buf.extend_from_slice(&b[..n as usize]);
            off += n as i64
        }
        use std::io::Write;
        let r = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .append(!first)
            .truncate(first)
            .open(path(&p))
            .and_then(|mut h| h.write_all(&buf));
        if let Err(e) = r {
            let t = strerror(e.raw_os_error().unwrap_or(0));
            self.err(None, [b"log: ", &p[..], b": ", t.as_bytes()].concat())
        }
    }

    // ---- dotenv directive ---------------------------------------------------------------

    /// `dotenv FILE`: exported variables from KEY=VALUE lines; the real environment wins.
    pub fn dotenv(&mut self, name: &[u8], optional: bool) {
        let t = match std::fs::read(path(name)) {
            Ok(t) => t,
            Err(_) if optional => return,
            Err(e) => {
                let t = strerror(e.raw_os_error().unwrap_or(0));
                self.fatal_here([b"dotenv: ", name, b": ", t.as_bytes()].concat())
            }
        };
        let file = s(name);
        for (i, l) in t.split(|c| *c == b'\n').enumerate() {
            let at = Floc { file: file.clone(), line: i + 1 };
            match parse_env_line(l) {
                Ok(None) => {}
                Ok(Some((k, v))) => {
                    if self.lookup_global(&k).is_some_and(|v| v.borrow().origin != Origin::Default) {
                        continue;
                    }
                    let g = self.global.clone();
                    let x = self.define_in(&g, &k, &v, Origin::File, false, Some(at));
                    x.borrow_mut().export = Export::Yes;
                }
                Err(e) => self.fatal(Some(&at), format!("dotenv: {e}")),
            }
        }
    }
}

pub fn log_name(n: &[u8]) -> Bytes {
    let mut v: Bytes = Vec::new();
    for &c in n {
        match c {
            b'/' => v.extend_from_slice(b"__"),
            c if c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-' | b'+') => v.push(c),
            c => v.extend_from_slice(format!("%{c:02X}").as_bytes()),
        }
    }
    v.extend_from_slice(b".log");
    v
}

fn parse_env_line(l: &[u8]) -> Result<Option<(Bytes, Bytes)>, String> {
    let l = trim(l);
    if l.is_empty() || l[0] == b'#' {
        return Ok(None);
    }
    let l = l.strip_prefix(b"export ").map(ltrim).unwrap_or(l);
    let i = l.iter().position(|c| *c == b'=').ok_or("expected KEY=VALUE")?;
    let k = rtrim(&l[..i]);
    if !crate::vars::valid_env_name(k) {
        return Err(format!("invalid name '{}'", lossy(k)));
    }
    let v = ltrim(&l[i + 1..]);
    let mut out = Vec::new();
    match v.first() {
        Some(&q @ (b'"' | b'\'')) => {
            let mut p = 1;
            loop {
                match v.get(p) {
                    None => return Err("unterminated quote".into()),
                    Some(c) if *c == q => break,
                    Some(b'\\') if q == b'"' && p + 1 < v.len() => {
                        p += 1;
                        out.push(match v[p] {
                            b'n' => b'\n',
                            b't' => b'\t',
                            c => c,
                        })
                    }
                    Some(c) => out.push(*c),
                }
                p += 1
            }
            let rest = trim(&v[p + 1..]);
            if !rest.is_empty() && rest[0] != b'#' {
                return Err("text after closing quote".into());
            }
        }
        _ => {
            // unquoted: a ` #` starts a comment
            let e = find(v, b" #").unwrap_or(v.len());
            out.extend_from_slice(rtrim(&v[..e]))
        }
    }
    Ok(Some((k.to_vec(), out)))
}

/// Prerequisites named in a compiler-written dependency file.
pub fn parse_depfile(t: &[u8]) -> Vec<Bytes> {
    let mut joined = Vec::with_capacity(t.len());
    let mut i = 0;
    while i < t.len() {
        if t[i] == b'\\' && (t.get(i + 1) == Some(&b'\n') || t[i + 1..].starts_with(b"\r\n")) {
            joined.push(b' ');
            i += if t[i + 1] == b'\r' { 3 } else { 2 };
            continue;
        }
        joined.push(t[i]);
        i += 1
    }
    let mut out: Vec<Bytes> = Vec::new();
    let mut seen: Set<Bytes> = Default::default();
    for l in joined.split(|c| *c == b'\n') {
        let mut p = 0;
        // the separator is the first colon followed by a blank or the end (not `C:\`)
        while p < l.len() && !(l[p] == b':' && l.get(p + 1).map_or(true, |c| space(*c))) {
            p += if l[p] == b'\\' { 2 } else { 1 }
        }
        if p >= l.len() {
            continue;
        }
        let r = &l[p + 1..];
        let mut cur: Bytes = Vec::new();
        let mut q = 0;
        while q <= r.len() {
            match r.get(q) {
                Some(b'\\') if matches!(r.get(q + 1), Some(b' ' | b'#' | b'\\')) => {
                    cur.push(r[q + 1]);
                    q += 1
                }
                Some(b'$') if r.get(q + 1) == Some(&b'$') => {
                    cur.push(b'$');
                    q += 1
                }
                Some(c) if !space(*c) => cur.push(*c),
                _ => {
                    if !cur.is_empty() {
                        let mut n = std::mem::take(&mut cur);
                        while n.len() > 2 && n.starts_with(b"./") {
                            n.drain(..2);
                        }
                        if seen.insert(n.clone()) {
                            out.push(n)
                        }
                    }
                }
            }
            q += 1
        }
    }
    out
}

/// Modes that need no makefile, or that run this program again as a child.
pub fn early_mode(m: &mut Make, args: &[Bytes]) {
    if let Some(v) = m.o.val("mcp").map(String::from) {
        mcp::serve(m, &v)
    }
    if let Some(v) = m.o.val("rewind").map(String::from) {
        rewind::main(m, &v)
    }
    if m.o.on("repro-check") {
        drive::repro(m, args)
    }
    if let Some(v) = m.o.val("bench").map(String::from) {
        drive::bench(m, args, &v)
    }
    if let Some(v) = m.o.val("completions").map(String::from) {
        modes::completions(m, &v)
    }
    if m.o.on("init") {
        modes::init(m)
    }
    if m.o.on("cache-stats") {
        modes::cache_stats(m)
    }
    if let Some(v) = m.o.val("cache-prune").map(String::from) {
        modes::cache_prune(m, &v)
    }
    if let Some(v) = m.o.val("deadline").map(String::from) {
        match parse_dur(&v) {
            Some(d) => m.feat.deadline = Some((Instant::now() + d, d)),
            None => m.fatal(None, format!("invalid deadline '{v}' (use forms like 30s, 5m, 1h)")),
        }
    }
    if let Some(v) = m.o.val("max-mem").map(String::from) {
        if !v.trim_end_matches('%').parse::<f64>().is_ok_and(|p| p > 0.0 && p <= 100.0) {
            m.fatal(None, format!("invalid memory limit '{v}' (use a percentage, like 85)"))
        }
    }
    if (m.o.on("record") || m.o.on("diagnose")) && !(m.o.just_print || m.o.question || m.o.touch) {
        m.rec_open(args)
    }
    m.feat.spy = m.feat.rec.is_some() || m.o.on("trace-var")
}

/// Modes that inspect the makefile instead of building. True when one ran.
pub fn run_mode(m: &mut Make, goals: &mut Vec<Goal>) -> bool {
    let g: Vec<FileId> = goals.iter().map(|g| m.resolve(g.file)).collect();
    if m.o.list {
        list::list(m)
    } else if m.o.lint {
        let n = analyze::lint(m);
        if n > 0 {
            m.die(1)
        }
    } else if !m.o.affected.is_empty() {
        analyze::affected(m, &g)
    } else if m.o.graph.is_some() {
        analyze::graph(m, &g)
    } else if m.o.compdb.is_some() {
        analyze::compdb(m, &g)
    } else if modes::run(m, &g) {
    } else {
        if m.o.explain {
            m.o.just_print = true;
            m.o.sync.v = None
        }
        m.check_needs();
        if m.o.on("changed") && !analyze::only_changed(m, goals) {
            return true;
        }
        if m.o.on("only") {
            modes::only(m, goals)
        }
        m.feat.t0 = Some(Instant::now());
        return false;
    }
    true
}

/// End-of-run reports and state files.
pub fn finish(m: &mut Make) {
    if m.feat.main_phase {
        report::finish(m)
    }
    m.rec_close();
    // hashing files for a recording is no reason to leave a state file behind
    let used = [&m.feat.content, &m.feat.track, &m.feat.cache].iter().any(|c| !matches!(c, Cover::Off));
    if used || m.o.on("slow-first") {
        m.feat.db.save()
    }
    watch::write_list(m);
    drive::write_outputs(m);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn durations() {
        assert_eq!(parse_dur("90"), Some(Duration::from_secs(90)));
        assert_eq!(parse_dur("1.5m"), Some(Duration::from_secs(90)));
        assert_eq!(parse_dur("250ms"), Some(Duration::from_millis(250)));
        assert_eq!(parse_dur("5 parsecs"), None);
        assert_eq!(parse_dur("0"), None);
    }
    #[test]
    fn env_lines() {
        let p = |t: &str| parse_env_line(t.as_bytes());
        assert_eq!(p("A=b c # x").unwrap().unwrap(), (b"A".to_vec(), b"b c".to_vec()));
        assert_eq!(p("export A='x # y'").unwrap().unwrap().1, b"x # y");
        assert_eq!(p(r#"A="a\nb\"c""#).unwrap().unwrap().1, b"a\nb\"c");
        assert!(p("# hi").unwrap().is_none());
        assert!(p("A=\"x").is_err());
        assert!(p("1A=x").is_err());
    }
    #[test]
    fn depfiles() {
        let t = b"a.o: a.c a.h \\\n  my\\ dir/b.h ./c.h\n\na.h:\nc.h:\n";
        assert_eq!(parse_depfile(t), vec![b"a.c".to_vec(), b"a.h".to_vec(), b"my dir/b.h".to_vec(), b"c.h".to_vec()]);
    }
    #[test]
    fn log_names_are_flat_and_distinct() {
        assert_eq!(log_name(b"out/a.o"), b"out__a.o.log");
        assert_eq!(log_name(b"a b"), b"a%20b.log");
    }
}
