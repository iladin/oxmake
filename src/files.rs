//! The file database: lookup, timestamps, vpath and special targets.
use crate::state::*;
use crate::util::*;
use std::rc::Rc;

/// Directory listings, so implicit rule search doesn't stat every candidate.
#[derive(Default)]
pub struct DirCache {
    dirs: Map<Bytes, DirEnt>,
}
struct DirEnt {
    names: Option<Set<Bytes>>,
    mtime: i64,
    /// listing was taken long enough after the last change to trust negative answers
    settled: bool,
    gen: u64,
}

pub fn stat_mtime(p: &[u8]) -> i64 {
    match stat_full(p) {
        Some(st) => (st.st_mtime * 1_000_000_000 + st.st_mtime_nsec).max(mt::OLD + 1),
        None => mt::NONE,
    }
}
fn stat_full(p: &[u8]) -> Option<libc::stat> {
    let c = cstr(p);
    unsafe {
        let mut st: libc::stat = std::mem::zeroed();
        loop {
            if libc::stat(c.as_ptr(), &mut st) == 0 {
                return Some(st);
            }
            if errno() != libc::EINTR {
                return None;
            }
        }
    }
}
/// `-L`: newest timestamp along a symlink chain.
fn link_mtime(p: &[u8], base: i64) -> i64 {
    let mut cur = p.to_vec();
    let mut best = base;
    for _ in 0..40 {
        let c = cstr(&cur);
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        if unsafe { libc::lstat(c.as_ptr(), &mut st) } != 0 || st.st_mode & libc::S_IFMT != libc::S_IFLNK {
            break;
        }
        best = best.max(st.st_mtime * 1_000_000_000 + st.st_mtime_nsec);
        let Ok(t) = std::fs::read_link(path(&cur)) else { break };
        let t = os_bytes(t.as_os_str());
        cur = if t.first() == Some(&b'/') {
            t
        } else {
            let d = cur.len() - basename(&cur).len();
            [&cur[..d], &t].concat()
        };
    }
    best
}

impl Make {
    pub fn lookup_file(&self, name: &[u8]) -> Option<FileId> {
        let mut n = name;
        while n.len() > 2 && n.starts_with(b"./") {
            n = &n[2..];
            while n.first() == Some(&b'/') {
                n = &n[1..]
            }
        }
        self.names.get(n).map(|f| self.resolve(*f))
    }
    pub fn resolve(&self, mut f: FileId) -> FileId {
        while let Some(r) = self.files[f].renamed {
            f = r
        }
        f
    }
    /// With a bare `.SECONDARY:`, files met during the build are secondary too.
    fn new_is_secondary(&self, name: &[u8]) -> bool {
        self.all_secondary && !self.pattern_flag(name, |f| f.notintermediate)
    }
    pub fn enter(&mut self, name: &[u8]) -> FileId {
        if let Some(f) = self.names.get(name) {
            return self.resolve(*f);
        }
        let id = self.files.len();
        let sec = self.new_is_secondary(name);
        let n = s(name);
        self.files.push(File { name: n.clone(), hname: n.clone(), explicit: true, intermediate: sec, secondary: sec, ..Default::default() });
        self.names.insert(n, id);
        id
    }

    /// Like `enter`, sharing the caller's allocation for new names.
    pub fn enter_name(&mut self, n: &Str) -> FileId {
        if let Some(f) = self.names.get(&n[..]) {
            return self.resolve(*f);
        }
        let id = self.files.len();
        let sec = self.new_is_secondary(n);
        self.files.push(File { name: n.clone(), hname: n.clone(), explicit: true, intermediate: sec, secondary: sec, ..Default::default() });
        self.names.insert(n.clone(), id);
        id
    }

    pub fn exists(&mut self, name: &[u8]) -> bool {
        if crate::archive::is_member(name) {
            let f = self.enter_quiet(name);
            return self.mtime(f, true) != mt::NONE;
        }
        let base = basename(name);
        let dir: &[u8] = &name[..name.len() - base.len()];
        if base.is_empty() || dir.len() > 1 && dir.ends_with(b"//") {
            return stat_full(name).is_some();
        }
        let gen = self.cmd_generation;
        let key = if dir.is_empty() { &b"."[..] } else { dir };
        let fresh = match self.dirs.dirs.get_mut(key) {
            None => false,
            Some(e) if e.gen == gen => true,
            Some(e) => {
                e.gen = gen;
                e.settled && stat_mtime(key) == e.mtime
            }
        };
        if !fresh {
            let t0 = now_ns();
            let mtime = stat_mtime(key);
            let names = std::fs::read_dir(path(key))
                .ok()
                .map(|rd| rd.filter_map(|e| e.ok()).map(|e| os_bytes(&e.file_name())).collect::<Set<Bytes>>());
            // coarse filesystem clocks can hide a change made right after the listing
            let settled = mtime == mt::NONE || t0 - mtime > 50_000_000;
            self.dirs.dirs.insert(key.to_vec(), DirEnt { names, mtime, settled, gen });
        }
        let e = &self.dirs.dirs[key];
        match &e.names {
            None => false,
            Some(n) => n.contains(base) || base == b"." || base == b"..",
        }
    }
    fn enter_quiet(&mut self, name: &[u8]) -> FileId {
        let known = self.names.contains_key(name);
        let f = self.enter(name);
        if !known {
            self.files[f].explicit = false
        }
        f
    }

    // ---- timestamps ---------------------------------------------------------------------

    pub fn mtime(&mut self, f: FileId, search: bool) -> i64 {
        let f = self.resolve(f);
        let m = self.files[f].mtime;
        if m != mt::UNKNOWN {
            return m;
        }
        self.read_mtime(f, search)
    }

    fn name_mtime(&self, n: &[u8]) -> i64 {
        let m = stat_mtime(n);
        if self.o.check_symlinks {
            // a dangling link still has a timestamp of its own
            let l = link_mtime(n, if m == mt::NONE { 0 } else { m });
            return if l == 0 { mt::NONE } else { l };
        }
        m
    }

    fn read_mtime(&mut self, f: FileId, search: bool) -> i64 {
        let name = self.files[f].hname.clone();
        let mut mtime;
        if let Some((lib, mem)) = crate::archive::split(&name) {
            let lf = self.enter_quiet(lib);
            mtime = self.mtime(lf, search);
            let lf = self.resolve(lf);
            let lname = self.files[lf].hname.clone();
            if search && lname[..] != *lib {
                // the archive was found through vpath: rename the member to match
                let n = [&lname[..], b"(", mem, b")"].concat();
                self.rename(f, &n);
                let f2 = self.resolve(f);
                let nn = self.files[f2].hname.clone();
                self.files[f2].name = nn;
                return self.mtime(f2, search);
            }
            if mtime == mt::NONE {
                self.set_mtime(f, mt::NONE);
                return mt::NONE;
            }
            mtime = match crate::archive::member_date(&lname, mem) {
                Some(d) => (d * 1_000_000_000).max(mt::OLD + 1),
                None => mt::NONE,
            };
            self.files[f].low_res = true;
        } else {
            mtime = self.name_mtime(&name);
            if mtime == mt::NONE && search && !self.files[f].ignore_vpath {
                let mut hit = self.vpath_search(&name, true);
                if hit.is_none() && name.starts_with(b"-l") {
                    hit = self.library_search(&name)
                }
                if let Some((p, known)) = hit {
                    if p[..] != name[..] {
                        let in_gpath = self.gpath_has(&p, &name);
                        self.rename(f, &p);
                        let f2 = self.resolve(f);
                        if in_gpath {
                            let n = self.files[f2].hname.clone();
                            self.files[f2].name = n;
                        }
                        if f2 != f {
                            return self.mtime(f2, search);
                        }
                        self.files[f2].vpath = Some(p.clone());
                    }
                    mtime = if known > mt::NONE && known <= mt::OLD || known == mt::NEW { known } else { self.name_mtime(&p) };
                }
            }
        }
        if mtime > mt::OLD && mtime != mt::NEW && !self.clock_skew {
            let now = now_ns();
            if mtime > now + 1_000_000 {
                // allow for coarse filesystem clocks, then complain once
                let d = (mtime - now) as f64 / 1e9;
                let n = self.files[f].name.clone();
                let ds = if d >= 100.0 { format!("{d:.0}") } else { fmt_g2(d) };
                self.err(None, [b"Warning: File '", &n[..], format!("' has modification time {ds} s in the future").as_bytes()].concat());
                self.clock_skew = true
            }
        }
        if self.files[f].low_res && mtime > mt::OLD && mtime != mt::NEW {
            // sub-second precision isn't trustworthy for this file
            mtime -= mtime % 1_000_000_000;
        }
        self.set_mtime(f, mtime);
        mtime
    }
    pub fn set_mtime(&mut self, f: FileId, m: i64) {
        match self.files[f].dc_head {
            Some(h) => {
                for x in self.files[h].dc.clone() {
                    self.files[x].mtime = m
                }
                self.files[h].mtime = m;
                self.files[f].mtime = m
            }
            None => self.files[f].mtime = m,
        }
    }

    /// A vpath hit makes `f` known under a new path, merging with any entry already there.
    fn rename(&mut self, f: FileId, to: &[u8]) {
        let f = self.files[f].dc_head.unwrap_or(f);
        match self.names.get(to).map(|x| self.resolve(*x)) {
            None => {
                let n = s(to);
                self.files[f].hname = n.clone();
                for x in self.files[f].dc.clone() {
                    self.files[x].hname = n.clone()
                }
                self.names.insert(n, f);
            }
            Some(t) if t == f => {}
            Some(t) => {
                let (fc, tc) = (self.files[f].cmds.clone(), self.files[t].cmds.clone());
                if let Some(fc) = fc {
                    match tc {
                        None => self.files[t].cmds = Some(fc),
                        Some(tc) if !Rc::ptr_eq(&fc, &tc) => {
                            let from = self.files[f].name.clone();
                            let at = |c: &Cmds| -> Bytes {
                                match &c.floc {
                                    Some(l) => [&l.file[..], format!(":{}", l.line).as_bytes()].concat(),
                                    None => b"<builtin>".to_vec(),
                                }
                            };
                            let l = fc.floc.clone();
                            if fc.floc.is_some() {
                                self.err(
                                    l.as_ref(),
                                    [b"recipe was specified for file '", &from[..], b"' at ", &at(&fc), b","].concat(),
                                )
                            } else {
                                self.err(
                                    l.as_ref(),
                                    [b"recipe for file '", &from[..], b"' was found by implicit rule search,"].concat(),
                                )
                            }
                            self.err(
                                l.as_ref(),
                                [b"but '", &from[..], b"' is now considered the same file as '", to, b"'"].concat(),
                            );
                            self.err(
                                l.as_ref(),
                                [b"recipe for '", &from[..], b"' will be ignored in favor of the one for '", to, b"'"]
                                    .concat(),
                            );
                        }
                        _ => {}
                    }
                }
                if !self.files[f].dc.is_empty() && self.files[t].dc.is_empty() && self.files[t].is_target {
                    let m = [b"can't rename double-colon '", &self.files[f].name[..], b"' to single-colon '", to, b"'"].concat();
                    self.fatal(None, m)
                }
                let deps = std::mem::take(&mut self.files[f].deps);
                self.files[t].deps.extend(deps);
                if let Some(v) = self.files[f].vars.clone() {
                    let tv = self.file_vars(t);
                    for (k, x) in v.borrow().iter() {
                        tv.borrow_mut().entry(k.clone()).or_insert_with(|| x.clone());
                    }
                }
                if self.files[t].scope.is_none() {
                    self.files[t].parent = self.files[f].parent
                }
                macro_rules! or {
                    ($($x:ident),*) => { $( self.files[t].$x |= self.files[f].$x; )* };
                }
                or!(phony, precious, intermediate, secondary, notintermediate, explicit, cmd_target, is_target, no_diag, tried_implicit);
                self.files[t].dontcare &= self.files[f].dontcare;
                let w = std::mem::take(&mut self.files[f].waiters);
                self.files[t].waiters.extend(w);
                if self.files[t].name[..] != *to {
                    // keep the shorter spelling until the target is known to need remaking
                }
                self.files[f].renamed = Some(t);
            }
        }
    }

    // ---- vpath --------------------------------------------------------------------------

    pub fn vpath_directive(&mut self, t: &[u8]) {
        let mut w = words(t);
        let Some(pat) = w.next() else {
            self.vpaths.clear();
            return;
        };
        let rest = ltrim(&ltrim(t)[pat.len()..]);
        let p = Pat::new(pat);
        if rest.is_empty() {
            self.vpaths.retain(|v| !(v.0.text == p.text && v.0.pct == p.pct));
            return;
        }
        let dirs = split_path(rest);
        if !dirs.is_empty() {
            self.vpaths.push((p, dirs))
        }
    }
    /// Read `VPATH` and `GPATH` once the makefiles are in.
    pub fn build_vpaths(&mut self) {
        for (var, g) in [(&b"VPATH"[..], false), (b"GPATH", true)] {
            if self.lookup_global(var).is_none() {
                continue;
            }
            let v = self.lookup_global(var).unwrap();
            let e = self.expand_var(&v);
            let d = split_path(&e);
            if d.is_empty() {
                continue;
            }
            if g {
                self.gpath = d
            } else {
                self.general_vpath = Some(d)
            }
        }
    }
    fn gpath_has(&self, found: &[u8], name: &[u8]) -> bool {
        let l = found.len().saturating_sub(name.len());
        l > 0 && self.gpath.iter().any(|g| g[..] == found[..l - 1])
    }

    /// Returns the path found and any pre-set timestamp (`-o`/`-W`).
    pub fn vpath_search(&mut self, name: &[u8], _for_mtime: bool) -> Option<(Str, i64)> {
        self.vpath_index(name).map(|(p, m, _, _)| (p, m))
    }
    fn vpath_index(&mut self, name: &[u8]) -> Option<(Str, i64, usize, usize)> {
        if name.is_empty() || name[0] == b'/' || (self.vpaths.is_empty() && self.general_vpath.is_none()) {
            return None;
        }
        for i in 0..self.vpaths.len() {
            if self.vpaths[i].0.matches(name).is_some() {
                let dirs = self.vpaths[i].1.clone();
                if let Some((p, m, k)) = self.search_dirs(&dirs, name) {
                    return Some((p, m, i, k));
                }
            }
        }
        if let Some(d) = self.general_vpath.clone() {
            if let Some((p, m, k)) = self.search_dirs(&d, name) {
                return Some((p, m, self.vpaths.len(), k));
            }
        }
        None
    }
    fn search_dirs(&mut self, dirs: &[Str], name: &[u8]) -> Option<(Str, i64, usize)> {
        for (k, d) in dirs.iter().enumerate() {
            let p = [&d[..], if d.ends_with(b"/") { b"" } else { b"/" }, name].concat();
            if let Some(f) = self.lookup_file(&p) {
                let m = self.files[f].mtime;
                let preset = m == mt::OLD || m == mt::NEW;
                // files the makefile knows how to build count as present
                if self.files[f].is_target || preset {
                    return Some((s(&p), if preset { m } else { mt::UNKNOWN }, k));
                }
            }
            if self.exists(&p) && stat_full(&p).is_some() {
                return Some((s(&p), mt::UNKNOWN, k));
            }
        }
        None
    }
    fn library_search(&mut self, name: &[u8]) -> Option<(Str, i64)> {
        let lib = &name[2..];
        let pats = self.expand(b"$(.LIBPATTERNS)");
        let mut best: Option<(usize, usize, Str)> = None;
        for p in words(&pats) {
            let pat = Pat::new(p);
            if pat.pct.is_none() {
                let m = [b".LIBPATTERNS element '", p, b"' is not a pattern"].concat();
                self.err(None, m);
                continue;
            }
            let f = pat.subst(lib);
            if stat_mtime(&f) != mt::NONE {
                return Some((s(&f), mt::UNKNOWN));
            }
            if let Some((path, _, a, b)) = self.vpath_index(&f) {
                if best.as_ref().map_or(true, |x| (a, b) < (x.0, x.1)) {
                    best = Some((a, b, path))
                }
            }
            for (i, d) in ["/lib", "/usr/lib", "/usr/local/lib"].iter().enumerate() {
                let p = [d.as_bytes(), b"/", &f].concat();
                let idx = (usize::MAX, i);
                if best.as_ref().map_or(true, |x| idx < (x.0, x.1)) && stat_mtime(&p) != mt::NONE {
                    best = Some((idx.0, idx.1, s(&p)))
                }
            }
        }
        best.map(|b| (b.2, mt::UNKNOWN))
    }

    // ---- special targets ----------------------------------------------------------------

    fn special_deps(&mut self, name: &[u8]) -> Option<Vec<FileId>> {
        let f = self.lookup_file(name)?;
        if !self.files[f].is_target {
            return None;
        }
        let all = if self.files[f].dc.is_empty() { vec![f] } else { self.files[f].dc.clone() };
        let mut out = Vec::new();
        for f in all {
            self.expand_deps(f);
            out.extend(self.files[f].deps.iter().filter_map(|d| d.file));
        }
        Some(out)
    }

    /// Act on `.PHONY`, `.PRECIOUS` and friends once all rules are known.
    pub fn snap(&mut self) {
        if let Some(w) = self.lookup_file(b".WAIT") {
            if self.files[w].is_target {
                let fl = self.files[w].cmds.as_ref().and_then(|c| c.floc.clone());
                if !self.files[w].deps.is_empty() {
                    let l = self.feat.target_lines.get(&b".WAIT"[..]).cloned();
                    self.err(l.as_ref(), ".WAIT should not have prerequisites")
                }
                if fl.is_some() {
                    self.err(fl.as_ref(), ".WAIT should not have commands")
                }
            }
        }
        for f in self.special_deps(b".PRECIOUS").unwrap_or_default() {
            self.files[f].precious = true
        }
        for f in self.special_deps(b".LOW_RESOLUTION_TIME").unwrap_or_default() {
            self.files[f].low_res = true
        }
        for f in self.special_deps(b".PHONY").unwrap_or_default() {
            let l = &mut self.files[f];
            l.phony = true;
            l.is_target = true;
            l.mtime = mt::NONE;
            l.mtime_before = mt::NONE;
            for x in l.dc.clone() {
                self.files[x].phony = true;
                self.files[x].mtime = mt::NONE;
            }
        }
        let clash = |m: &mut Make, f: FileId, a: &str, b: &str| {
            let n = m.files[f].name.clone();
            m.fatal(None, [&n[..], format!(" cannot be both {a} and {b}").as_bytes()].concat())
        };
        if let Some(d) = self.special_deps(b".NOTINTERMEDIATE") {
            if d.is_empty() {
                self.no_intermediates = true
            }
            for f in d {
                self.files[f].notintermediate = true
            }
        }
        for f in self.special_deps(b".INTERMEDIATE").unwrap_or_default() {
            if self.files[f].notintermediate {
                clash(self, f, ".NOTINTERMEDIATE", ".INTERMEDIATE")
            }
            self.files[f].intermediate = true
        }
        if let Some(d) = self.special_deps(b".SECONDARY") {
            if d.is_empty() {
                self.all_secondary = true
            }
            for f in d {
                if self.files[f].notintermediate {
                    clash(self, f, ".NOTINTERMEDIATE", ".SECONDARY")
                }
                self.files[f].intermediate = true;
                self.files[f].secondary = true
            }
        }
        if self.no_intermediates && self.all_secondary {
            self.fatal(None, ".NOTINTERMEDIATE and .SECONDARY are mutually exclusive")
        }
        if self.special_deps(b".EXPORT_ALL_VARIABLES").is_some() {
            self.export_all = true
        }
        if let Some(d) = self.special_deps(b".IGNORE") {
            if d.is_empty() {
                self.ignore_all = true
            }
            for f in d {
                self.feat.ignore.insert(f);
            }
        }
        if let Some(d) = self.special_deps(b".SILENT") {
            if d.is_empty() {
                self.silent_all = true
            }
            for f in d {
                self.feat.silent.insert(f);
            }
        }
        if let Some(d) = self.special_deps(b".NOTPARALLEL") {
            if d.is_empty() {
                self.not_parallel = true
            }
            for f in d {
                self.files[f].wait_here = true
            }
        }
        if self.lookup_file(b".DELETE_ON_ERROR").is_some_and(|f| self.files[f].is_target) {
            self.delete_on_error = true
        }
        if let Some(f) = self.lookup_file(b".DEFAULT") {
            if self.files[f].cmds.is_some() {
                self.default_file = Some(f)
            }
        }
        if self.all_secondary {
            for f in &mut self.files {
                if !f.notintermediate {
                    f.secondary = true;
                    f.intermediate = true
                }
            }
        }
        self.snap_ext();
        // a global .EXTRA_PREREQS applies to every target
        if let Some(v) = self.lookup_global(b".EXTRA_PREREQS") {
            let e = self.expand_var(&v);
            let extra = self.extra_deps(&e);
            if !extra.is_empty() {
                let ids: Vec<FileId> = extra.iter().filter_map(|d| d.file).collect();
                for f in 0..self.files.len() {
                    if self.files[f].is_target && !ids.contains(&f) {
                        let mut v: Vec<Dep> = extra.clone();
                        v.append(&mut self.files[f].deps);
                        self.files[f].deps = v
                    }
                }
                self.feat.global_extra = extra;
            }
        }
    }
    pub fn extra_deps(&mut self, text: &[u8]) -> Vec<Dep> {
        let mut deps = self.parse_deps(text);
        for d in &mut deps {
            d.hidden = true;
            d.file = Some(self.enter(&d.name.clone()))
        }
        deps
    }

    /// Resolve secondary expansion for one file's prerequisites.
    pub fn expand_deps(&mut self, f: FileId) {
        if self.files[f].snapped {
            return;
        }
        self.files[f].snapped = true;
        if !self.files[f].deps.iter().any(|d| d.second.is_some()) {
            return;
        }
        let old = std::mem::take(&mut self.files[f].deps);
        let floc = self.files[f].cmds.as_ref().and_then(|c| c.floc.clone());
        // plain prerequisites are visible to `$$^` and friends wherever they were written
        self.files[f].deps = old;
        let mut i = 0;
        while i < self.files[f].deps.len() {
            let d = self.files[f].deps[i].clone();
            let Some(stem) = d.second.clone() else {
                i += 1;
                continue;
            };
            let saved_stem = self.files[f].stem.clone();
            if stem.is_some() {
                self.files[f].stem = stem
            }
            let saved = std::mem::replace(&mut self.expanding_floc, floc.clone());
            let text = self.in_file_scope(Some(f), |m| {
                m.set_automatic(f, true);
                m.expand(&d.name)
            });
            self.expanding_floc = saved;
            self.files[f].stem = saved_stem;
            let mut new = self.parse_deps(&text);
            for n in &mut new {
                n.hidden = d.hidden;
                n.file = Some(self.enter(&n.name.clone()));
            }
            let k = new.len();
            self.files[f].deps.splice(i..i + 1, new);
            i += k
        }
    }
}

fn fmt_g2(d: f64) -> String {
    // two significant digits, like C's %.2g
    let r = format!("{:.*}", if d >= 10.0 { 0 } else if d >= 1.0 { 1 } else { 2 }, d);
    if r.contains('.') {
        r.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        r
    }
}

fn split_path(t: &[u8]) -> Vec<Str> {
    t.split(|&c| c == b':' || space(c))
        .filter(|d| !d.is_empty())
        .map(|d| {
            let mut d = d;
            while d.len() > 1 && d.last() == Some(&b'/') {
                d = &d[..d.len() - 1]
            }
            d
        })
        .filter(|d| *d != b".")
        .map(s)
        .collect()
}
