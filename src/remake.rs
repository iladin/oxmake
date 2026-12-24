//! Deciding what is out of date and driving it to completion.
//!
//! Each file is visited depth-first. A file whose prerequisites are still being built goes to
//! `DepsRunning` and registers itself with them; when the last one finishes it is queued on
//! `ready` and visited again. Nothing is ever re-walked from the goals, so the bookkeeping per
//! finished job is proportional to its dependents rather than to the size of the graph.
use crate::state::*;
use crate::util::*;
use std::cmp::Reverse;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Visit {
    Done(Status),
    /// waiting for this file
    Pending(FileId),
}
use Visit::*;

/// Outcome of looking at one file's prerequisites.
#[derive(Default)]
struct Walk {
    pending: Vec<FileId>,
    failed: Option<Status>,
}
impl Walk {
    fn add(&mut self, v: Visit) -> bool {
        match v {
            Pending(f) => {
                if !self.pending.contains(&f) {
                    self.pending.push(f)
                }
                true
            }
            Done(s) if s > Status::None => {
                self.failed = Some(self.failed.map_or(s, |x| x.max(s)));
                false
            }
            _ => false,
        }
    }
}

impl Make {
    /// Bring every goal up to date.
    pub fn update_goals(&mut self, goals: Vec<Goal>) -> Status {
        self.goals = goals;
        let mut result = Status::None;
        let flags = (self.o.just_print, self.o.question, self.o.touch);
        loop {
            let mut waiting = false;
            let mut progress = false;
            let before = self.finish_count;
            for i in 0..self.goals.len() {
                if self.goals[i].done {
                    continue;
                }
                if self.goals[i].wait && waiting {
                    break;
                }
                self.cur_root = i;
                let f = self.resolve(self.goals[i].file);
                if self.rebuilding_makefiles {
                    // -n, -q and -t don't apply to makefiles unless they are goals themselves
                    let on = self.files[f].cmd_target;
                    (self.o.just_print, self.o.question, self.o.touch) =
                        if on { flags } else { (false, false, false) };
                    self.files[f].dontcare = self.goals[i].makefile.is_some_and(|m| self.makefiles[m].dontcare);
                }
                let v = self.consider(f);
                (self.o.just_print, self.o.question, self.o.touch) = flags;
                match v {
                    Pending(_) => waiting = true,
                    Done(st) => {
                        self.goals[i].done = true;
                        progress = true;
                        if st > Status::None {
                            result = if result > Status::None { result.max(st) } else { st };
                            if st == Status::Failed && self.o.question && !self.o.keep_going() {
                                return result;
                            }
                            if st == Status::Question && !self.o.keep_going() && !self.rebuilding_makefiles {
                                return result;
                            }
                        } else {
                            if self.goals[i].changed && result == Status::None {
                                result = Status::Success
                            }
                            self.report_goal(i)
                        }
                    }
                }
            }
            if self.goals.iter().all(|g| g.done) {
                return result;
            }
            if let Some(Reverse((_, f))) = self.ready.pop() {
                self.visit_ready(f, flags);
                while let Some(Reverse((_, f))) = self.ready.pop() {
                    self.visit_ready(f, flags)
                }
                continue;
            }
            // jobs may have finished while we were starting others
            if progress || self.finish_count != before {
                continue;
            }
            if !self.jobs.running.is_empty() {
                self.wait_children(None);
                continue;
            }
            // nothing is running yet files wait on each other: a cycle that `.WAIT` hid from
            // the first visit. Walk everything once more so it is seen and dropped.
            if self.force_walk {
                self.fatal(None, "internal error: update stalled")
            }
            self.force_walk = true;
            self.walk_epoch += 1;
            for i in 0..self.goals.len() {
                if !self.goals[i].done {
                    let f = self.goals[i].file;
                    self.consider(f);
                }
            }
            self.force_walk = false;
        }
    }

    fn visit_ready(&mut self, f: FileId, flags: (bool, bool, bool)) {
        let f = self.resolve(f);
        if self.files[f].state != CState::DepsRunning {
            return;
        }
        self.cur_root = self.files[f].root;
        if self.rebuilding_makefiles {
            let on = self.goals.get(self.cur_root).is_some_and(|g| self.files[g.file].cmd_target);
            (self.o.just_print, self.o.question, self.o.touch) = if on { flags } else { (false, false, false) }
        }
        self.consider_one(f);
        (self.o.just_print, self.o.question, self.o.touch) = flags;
    }

    fn report_goal(&mut self, i: usize) {
        if self.rebuilding_makefiles || self.goals[i].changed || self.o.is_silent() || self.o.question || self.o.explain {
            return;
        }
        let f = self.resolve(self.goals[i].file);
        let x = &self.files[f];
        let n = x.name.clone();
        if x.phony || x.cmds.is_none() {
            self.say([b"Nothing to be done for '", &n[..], b"'."].concat())
        } else {
            self.say([b"'", &n[..], b"' is up to date."].concat())
        }
    }

    /// Visit a target, working through double-colon entries in order.
    pub fn consider(&mut self, f: FileId) -> Visit {
        let f = self.resolve(f);
        if self.files[f].dc.is_empty() {
            return self.consider_one(f);
        }
        let mut st = Status::None;
        for e in self.files[f].dc.clone() {
            if self.files[e].state == CState::NotStarted {
                self.files[e].dontcare = self.files[f].dontcare;
                self.files[e].parent = self.files[f].parent;
                self.files[e].phony |= self.files[f].phony;
            }
            // later entries wait for earlier ones, even under -j
            match self.consider_one(e) {
                Pending(x) => return Pending(x),
                Done(s) => {
                    st = st.max(s);
                    if s > Status::None && !self.o.keep_going() {
                        return Done(s);
                    }
                }
            }
        }
        Done(st)
    }

    fn dbg(&mut self, c: char, m: &[&[u8]]) {
        if self.o.dbg(c) {
            let t = [&m.concat()[..], b"\n"].concat();
            self.sout(&t)
        }
    }

    fn is_updating(&self, f: FileId) -> bool {
        self.files[f].updating || self.files[f].dc.iter().any(|e| self.files[*e].updating)
    }

    /// Remove an edge that closes a cycle; true when it did.
    fn drop_cycle(&mut self, f: FileId, i: usize, d: FileId) -> bool {
        if !self.is_updating(d) {
            return false;
        }
        let m = [b"circular ", &self.files[f].name[..], b" <- ", &self.files[d].name, b" dependency "].concat();
        match self.o.warn_action(W_CIRC) {
            WAct::Ignore => {}
            WAct::Warn => self.err(None, [&m[..], b"dropped"].concat()),
            WAct::Error => self.fatal(None, [&m[..], b"detected"].concat()),
        }
        self.files[f].deps.remove(i);
        true
    }

    pub fn try_implicit_once(&mut self, f: FileId) {
        self.find_recipe(f);
        // the depfile's name may use the stem, so it comes after the rule is known
        self.add_depfile(f)
    }
    fn find_recipe(&mut self, f: FileId) {
        let x = &self.files[f];
        if x.cmds.is_some() || x.phony {
            return;
        }
        if !x.tried_implicit {
            self.files[f].tried_implicit = true;
            let n = self.files[f].name.clone();
            self.dbg('i', &[b" Looking for an implicit rule for '", &n, b"'."]);
            if self.try_implicit(f) {
                self.dbg('i', &[b" Found an implicit rule for '", &n, b"'."])
            } else {
                self.dbg('i', &[b" No implicit rule found for '", &n, b"'."])
            }
        }
        if self.files[f].cmds.is_none() && !self.files[f].is_target {
            if let Some(d) = self.default_file.filter(|d| *d != f) {
                self.files[f].cmds = self.files[d].cmds.clone()
            }
        }
    }

    /// Prerequisite visiting order, honouring --shuffle.
    fn dep_order(&mut self, f: FileId) -> Vec<usize> {
        let n = self.files[f].deps.len();
        let mut v: Vec<usize> = (0..n).collect();
        if self.o.shuffle.v.is_none() && self.o.on("slow-first") && !self.not_parallel && !self.files[f].wait_here
            && !self.files[f].deps.iter().any(|d| d.wait)
        {
            let t: Vec<u64> = (0..n).map(|i| self.feat.db.chain_time(&self.files[f].deps[i].name)).collect();
            v.sort_by_key(|i| Reverse(t[*i]));
            return v;
        }
        if self.o.shuffle.v.is_none() || self.not_parallel || self.files[f].wait_here || self.files[f].deps.iter().any(|d| d.wait) {
            return v;
        }
        self.shuffle(&mut v, f as u64);
        v
    }
    pub fn shuffle(&mut self, v: &mut [usize], salt: u64) {
        match self.o.shuffle.v.as_deref() {
            Some("reverse") => v.reverse(),
            Some("none") | Some("identity") | None => {}
            Some(seed) => {
                let mut x = seed.parse::<u64>().unwrap_or(1).wrapping_add(salt.wrapping_mul(0x9e37_79b9_7f4a_7c15)) | 1;
                for i in (1..v.len()).rev() {
                    x ^= x << 13;
                    x ^= x >> 7;
                    x ^= x << 17;
                    v.swap(i, (x % (i as u64 + 1)) as usize)
                }
            }
        }
    }

    pub fn prepare(&mut self, f: FileId) {
        if !self.files[f].snapped {
            self.expand_deps(f);
            self.add_file_extras(f)
        }
    }

    /// Target-specific .EXTRA_PREREQS, plus prerequisites supplied by extensions.
    fn add_file_extras(&mut self, f: FileId) {
        let v = match self.files[f].vars.as_ref().and_then(|v| v.borrow().get(&b".EXTRA_PREREQS"[..]).cloned()) {
            Some(v) => v,
            None => return,
        };
        let mut e = self.in_file_scope(Some(f), |m| m.expand_var(&v));
        if self.second_expansion && e.contains(&b'$') {
            e = self.in_file_scope(Some(f), |m| {
                m.set_automatic(f, true);
                m.expand(&e)
            })
        }
        let own: Vec<Dep> = self.extra_deps(&e).into_iter().filter(|d| d.file != Some(f)).collect();
        self.files[f].deps.extend(own)
    }

    fn consider_one(&mut self, f: FileId) -> Visit {
        match self.files[f].state {
            CState::Finished => {
                let x = &self.files[f];
                if x.status == Status::Failed && x.no_diag && !x.dontcare {
                    self.complain(f)
                }
                let st = self.files[f].status;
                return Done(if st == Status::Success { Status::None } else { st });
            }
            CState::Running => return Pending(f),
            CState::DepsRunning if self.files[f].npending > 0 => {
                if !self.force_walk || self.files[f].walk == self.walk_epoch {
                    return Pending(f);
                }
            }
            _ => {}
        }
        self.files[f].walk = self.walk_epoch;
        if !self.files[f].seen {
            self.files[f].seen = true;
            self.files[f].order = self.order;
            self.order += 1;
            self.files[f].root = self.cur_root;
            let n = self.files[f].name.clone();
            self.dbg('v', &[b"Considering target file '", &n, b"'."]);
        }
        let mut this = self.mtime(f, true);
        let r = self.resolve(f);
        if r != f {
            return self.consider(r);
        }
        self.prepare(f);
        self.files[f].updating = true;
        let noexist = this == mt::NONE;
        if self.files[f].low_res && !noexist && this != mt::NEW {
            // whole-second timestamps get the benefit of the doubt
            this += 999_999_999
        }
        let name = self.files[f].name.clone();
        if noexist && !self.files[f].phony {
            self.dbg('b', &[b"File '", &name, b"' does not exist."])
        }
        let mut must = noexist || self.files[f].must;
        let gone = noexist;
        let mut noexist = noexist;
        if self.files[f].grouped {
            // explicit groups are updated together: the oldest member decides
            for p in self.files[f].also_make.clone() {
                let m = self.mtime(p, true);
                if m == mt::NONE {
                    must = true;
                    noexist = true
                } else {
                    this = this.min(m)
                }
            }
        }
        self.try_implicit_once(f);
        must |= self.files[f].must;
        if self.files[f].state == CState::Finished || self.files[f].state == CState::Running {
            self.files[f].updating = false;
            return self.consider_one(f);
        }

        let mut w = Walk::default();
        self.walk_deps(f, this, &mut must, &mut w, false);
        if w.pending.is_empty() && w.failed.map_or(true, |_| self.o.keep_going()) && (must || self.o.always_make) {
            // the target will be remade, so its intermediate files are really needed
            self.files[f].must = true;
            self.walk_deps(f, this, &mut must, &mut w, true);
        }
        if must && w.pending.is_empty() && w.failed.is_none() && self.files[f].cmds.is_some() {
            // one recipe makes the whole group, so every member's prerequisites come first
            for p in self.files[f].also_make.clone() {
                let p = self.resolve(p);
                if self.files[p].state != CState::NotStarted || p == f {
                    continue;
                }
                self.prepare(p);
                self.files[p].updating = true;
                let mut m = must;
                self.walk_deps(p, this, &mut m, &mut w, false);
                self.files[p].updating = false
            }
        }
        self.files[f].updating = false;
        // while we waited for a job slot, a peer's recipe may have claimed this file
        if matches!(self.files[f].state, CState::Finished | CState::Running) {
            return self.consider_one(f);
        }
        if !w.pending.is_empty() {
            self.files[f].must |= must;
            self.files[f].state = CState::DepsRunning;
            let mut n = 0;
            for p in w.pending {
                let p = self.resolve(p);
                if self.files[p].state == CState::Finished {
                    continue;
                }
                n += 1;
                if !self.files[p].waiters.contains(&f) || !self.force_walk {
                    self.files[p].waiters.push(f)
                }
            }
            self.files[f].npending = n;
            if n == 0 {
                let o = self.files[f].order;
                self.ready.push(Reverse((o, f)))
            }
            return Pending(f);
        }
        if let Some(st) = w.failed {
            self.files[f].status = st;
            self.finished(f);
            let top = self.goals.get(self.cur_root).is_some_and(|g| {
                let g = self.resolve(g.file);
                g == f || self.files[f].dc_head == Some(g)
            });
            if self.files[f].dontcare && self.files[f].deps.iter().any(|d| d.file.is_some_and(|d| self.files[self.resolve(d)].no_diag)) {
                self.files[f].no_diag = true
            }
            if st == Status::Failed && top && !self.rebuilding_makefiles && self.o.keep_going() && !self.o.just_print && !self.o.question && !self.files[f].dontcare {
                self.err(None, [b"Target '", &name[..], b"' not remade because of errors."].concat())
            }
            return Done(st);
        }

        // all prerequisites are settled: compare timestamps
        let mut deps_changed = false;
        let mut newer: Vec<Str> = Vec::new();
        let mut newer_seen: Set<Str> = Default::default();
        for i in 0..self.files[f].deps.len() {
            let d = self.dep_file(f, i);
            let m = self.mtime(d, true);
            let d = self.dep_file(f, i);
            let oo = self.files[f].deps[i].order_only;
            let x = &self.files[d];
            if !oo {
                if m == mt::NONE && !x.intermediate {
                    must = true
                }
                deps_changed |= x.ran || m == mt::NONE;
                if (noexist || m > this || m == mt::NONE && !x.intermediate) && newer_seen.insert(x.name.clone()) {
                    newer.push(x.name.clone())
                }
            }
            // a file that is allowed to be missing isn't news to its dependents
            let missing = m == mt::NONE && !self.files[d].intermediate;
            self.files[f].deps[i].changed = noexist || m > this || missing || self.o.always_make;
        }
        let x = &self.files[f];
        let mut why = "";
        if x.dc_head.is_some() && x.deps.iter().all(|d| d.hidden) && !x.dc_is_empty_rule() {
            must = true;
            why = "target is double-colon and has no prerequisites"
        } else if !noexist && x.is_target && !deps_changed && x.cmds.is_none() && !self.o.always_make {
            must = false
        } else if !must && x.cmds.is_some() && self.o.always_make {
            must = true;
            why = "always-make flag is set"
        }
        if !noexist {
            must = self.refine_staleness(f, must, &newer, &mut why)
        }
        if !must {
            self.dbg('v', &[b"No need to remake target '", &name, b"'."]);
            if self.feat.rec.is_some() {
                self.rec_fresh(f)
            }
            // unmoved targets keep the path vpath found for them
            let h = self.files[f].hname.clone();
            for e in self.files[f].dc_head.map(|h| self.files[h].dc.clone()).unwrap_or(vec![f]) {
                self.files[e].name = h.clone();
                self.files[e].hname = h.clone()
            }
            self.files[f].status = Status::Success;
            self.finished(f);
            return Done(Status::None);
        }
        self.dbg('b', &[b"Must remake target '", &name, b"'."]);
        if self.feat.rec.is_some() && self.files[f].cmds.is_some() {
            let r = self.reasons(f, noexist, why, this).join(", ");
            self.rec_stale(f, &r)
        }
        if self.files[f].hname != self.files[f].name {
            // rebuilt files go to the local directory, not where vpath found the old copy
            for e in self.files[f].dc_head.map(|h| self.files[h].dc.clone()).unwrap_or(vec![f]) {
                self.files[e].hname = self.files[e].name.clone();
                self.files[e].ignore_vpath = true
            }
        }
        if self.o.explain && self.o.just_print && self.files[f].cmds.is_some() {
            if self.chop(&self.files[f].cmds.clone().unwrap()).iter().any(|(l, _)| !trim(l).is_empty()) {
                self.explain_rebuild(f, noexist, why, this)
            }
        } else if self.o.dbg('w') && self.files[f].cmds.is_some() {
            self.explain_line(f, gone, why, &newer)
        }
        self.remake(f);
        match self.files[f].state {
            CState::Finished => {
                let st = self.files[f].status;
                Done(if st == Status::Success { Status::None } else { st })
            }
            _ => Pending(f),
        }
    }

    pub fn dep_file(&self, f: FileId, i: usize) -> FileId {
        self.resolve(self.files[f].deps[i].file.unwrap())
    }

    /// Visit prerequisites. With `real`, intermediate files are built rather than looked through.
    fn walk_deps(&mut self, f: FileId, this: i64, must: &mut bool, w: &mut Walk, real: bool) {
        let mut order = self.dep_order(f);
        let mut k = 0;
        while k < order.len() {
            let i = order[k];
            let wait = self.files[f].deps[i].wait || (self.files[f].wait_here && k > 0);
            if wait && !w.pending.is_empty() {
                return;
            }
            let d = self.dep_file(f, i);
            if real && !self.files[d].intermediate {
                k += 1;
                continue;
            }
            if self.drop_cycle(f, i, d) {
                order.remove(k);
                for x in &mut order {
                    if *x > i {
                        *x -= 1
                    }
                }
                continue;
            }
            self.files[d].parent = Some(f);
            let care = self.files[d].dontcare;
            self.files[d].dontcare = self.files[f].dontcare;
            let mut m = *must;
            let v = if real { self.consider(d) } else { self.check_dep(d, this, &mut m) };
            let d = self.resolve(d);
            self.files[d].dontcare = care;
            if !self.files[f].deps[i].order_only {
                *must |= m
            }
            w.add(v);
            if w.failed.is_some() && !self.o.keep_going() {
                return;
            }
            k += 1
        }
    }

    /// Would `d` force its parent (last modified at `this`) to be remade?
    fn check_dep(&mut self, d: FileId, this: i64, must: &mut bool) -> Visit {
        let x = &self.files[d];
        let mut direct = x.phony || !x.intermediate || x.state == CState::Finished;
        if !direct && x.state == CState::NotStarted {
            // an intermediate file that is already there gets no special treatment
            direct = self.mtime(d, true) != mt::NONE
        }
        let d = self.resolve(d);
        if direct {
            let v = self.consider(d);
            if let Done(_) = v {
                let m = self.mtime(d, true);
                if m == mt::NONE || m > this {
                    *must = true
                }
            }
            return v;
        }
        if self.files[d].state != CState::NotStarted {
            return self.consider(d);
        }
        self.try_implicit_once(d);
        let m = self.mtime(d, true);
        let d = self.resolve(d);
        if m != mt::NONE && m > this {
            *must = true;
            return Done(Status::None);
        }
        self.prepare(d);
        self.files[d].updating = true;
        let mut w = Walk::default();
        let mut i = 0;
        while i < self.files[d].deps.len() {
            if self.files[d].deps[i].wait && !w.pending.is_empty() {
                break;
            }
            let e = self.dep_file(d, i);
            if self.drop_cycle(d, i, e) {
                continue;
            }
            self.files[e].parent = Some(d);
            let care = self.files[e].dontcare;
            self.files[e].dontcare = self.files[d].dontcare;
            let mut mm = *must;
            let v = self.check_dep(e, this, &mut mm);
            let e = self.resolve(e);
            self.files[e].dontcare = care;
            if !self.files[d].deps[i].order_only {
                *must |= mm
            }
            w.add(v);
            if w.failed.is_some() && !self.o.keep_going() {
                break;
            }
            i += 1
        }
        self.files[d].updating = false;
        match (w.pending.first(), w.failed) {
            (Some(p), _) => Pending(*p),
            (None, Some(s)) => Done(s),
            _ => Done(Status::None),
        }
    }

    fn remake(&mut self, f: FileId) {
        let x = &self.files[f];
        if x.cmds.is_none() {
            if x.phony || x.is_target {
                self.files[f].status = Status::Success
            } else {
                self.files[f].status = Status::Failed;
                if self.files[f].dontcare {
                    self.files[f].no_diag = true
                } else {
                    self.complain(f)
                }
            }
            return self.finished(f);
        }
        self.execute(f)
    }

    fn explain_line(&mut self, f: FileId, noexist: bool, why: &str, newer: &[Str]) {
        let at: Bytes = match self.files[f].cmds.as_ref().and_then(|c| c.floc.clone()) {
            Some(l) => [&l.file[..], format!(":{}", l.line).as_bytes()].concat(),
            None => b"<builtin>".to_vec(),
        };
        let r: Bytes = if self.files[f].phony {
            b"target is .PHONY".to_vec()
        } else if noexist {
            b"target does not exist".to_vec()
        } else if !why.is_empty() {
            why.as_bytes().to_vec()
        } else if newer.is_empty() {
            b"unknown reasons".to_vec()
        } else {
            join(newer, b' ')
        };
        let mut names = self.files[f].name.to_vec();
        for p in &self.files[f].also_make {
            names.extend_from_slice(b"', '");
            names.extend_from_slice(&self.files[*p].name)
        }
        let m = [&at[..], b": update target '", &names, b"' due to: ", &r, b"\n"].concat();
        self.sout(&m)
    }

    /// Report a missing makefile once, just before the error that explains why.
    pub fn goal_error(&mut self, f: FileId) {
        if !self.rebuilding_makefiles {
            return;
        }
        let Some(i) = self.goals.get(self.files[f].root).and_then(|g| g.makefile) else { return };
        let m = &mut self.makefiles[i];
        if m.errno != 0 && !m.dontcare {
            let (l, t) = (m.floc.clone(), [&m.name[..], b": ", strerror(m.errno).as_bytes()].concat());
            m.errno = 0;
            self.err(l.as_ref(), t)
        }
    }

    fn complain(&mut self, f: FileId) {
        self.files[f].no_diag = false;
        // blame the prerequisite that was silently given up on earlier
        for i in 0..self.files[f].deps.len() {
            let d = self.dep_file(f, i);
            if self.files[d].state == CState::Finished && self.files[d].status == Status::Failed && self.files[d].no_diag {
                self.files[d].parent = Some(f);
                return self.complain(d);
            }
        }
        self.goal_error(f);
        let n = self.files[f].name.clone();
        let mut m = [b"No rule to make target '", &n[..], b"'"].concat();
        if let Some(p) = self.files[f].parent {
            let p = self.files[self.resolve(p)].name.clone();
            m = [&m[..], b", needed by '", &p, b"'"].concat()
        }
        if let Some(s) = self.o.shuffle.v.clone().filter(|s| s != "none") {
            m.extend_from_slice(format!(" shuffle={s}").as_bytes())
        }
        self.suggest(&n);
        if !self.o.keep_going() {
            self.fatal(None, m)
        }
        self.feat.failures.push((n, Vec::new(), "No rule to make target".into()));
        self.err(None, [b"*** ", &m[..], b"."].concat())
    }

    /// Record completion, refresh timestamps and wake whoever was waiting.
    pub fn finished(&mut self, f: FileId) {
        let st = self.files[f].status;
        let ran = self.files[f].ran;
        self.files[f].state = CState::Finished;
        self.finish_count += 1;
        let blank = |m: &Make, f: FileId| {
            m.files[f].cmds.as_ref().map_or(true, |c| m.chop(c).iter().all(|(l, _)| trim(l).is_empty()))
        };
        if ran && self.o.touch && st == Status::Success && !self.files[f].phony && !blank(self, f) {
            self.touch_file(f)
        }
        if ran {
            self.cmd_generation += 1;
            // `(%): % ;` leaves the work to the archive's own rule, which must see a change
            let touched_member = crate::archive::is_member(&self.files[f].name) && blank(self, f);
            // files that were only pretended to be built count as brand new
            let pretend = (self.o.just_print || self.o.question || self.o.touch) && self.files[f].touched || touched_member;
            for x in std::iter::once(f).chain(self.files[f].also_make.clone()) {
                if self.files[x].phony {
                    continue;
                }
                let t = if pretend { mt::NEW } else { mt::UNKNOWN };
                match self.files[x].dc_head {
                    None => self.files[x].mtime = t,
                    // sibling :: rules judge themselves against the file as it was at the start
                    Some(h) => {
                        self.files[x].mtime = t;
                        let all = self.files[h].dc.clone();
                        if all.iter().all(|e| self.files[*e].state == CState::Finished) {
                            let new = all.iter().any(|e| self.files[*e].mtime == mt::NEW);
                            self.set_mtime(h, if new { mt::NEW } else { mt::UNKNOWN })
                        }
                    }
                }
            }
        }
        let mut wake = std::mem::take(&mut self.files[f].waiters);
        if ran {
            for p in self.files[f].also_make.clone() {
                let p = self.resolve(p);
                self.files[p].state = CState::Finished;
                self.files[p].status = st;
                self.files[p].ran = true;
                self.files[p].started |= self.files[f].started;
                wake.append(&mut self.files[p].waiters);
                if st == Status::Success && self.feat.pattern_peers.contains(&(f, p)) && !self.files[p].phony
                    && !(self.o.just_print || self.o.question || self.o.touch) && !blank(self, f)
                    && self.mtime(p, false) == mt::NONE
                    && ![mt::NONE, self.files[f].mtime_before].contains(&self.mtime(f, false))
                {
                    let l = self.files[f].cmds.as_ref().and_then(|c| c.floc.clone());
                    let n = self.files[p].name.clone();
                    self.err(l.as_ref(), [b"warning: pattern recipe did not update peer target '", &n[..], b"'"].concat())
                }
            }
        }
        for w in wake {
            let w = self.resolve(w);
            let x = &mut self.files[w];
            if x.state != CState::DepsRunning {
                continue;
            }
            x.npending = x.npending.saturating_sub(1);
            if x.npending == 0 {
                let o = x.order;
                self.ready.push(Reverse((o, w)))
            }
        }
    }

    fn touch_file(&mut self, f: FileId) {
        self.files[f].touched = true;
        let root = self.files[f].root;
        if let Some(g) = self.goals.get_mut(root) {
            g.changed = true
        }
        let n = self.files[f].name.clone();
        if !self.o.is_silent() {
            self.sout(&[b"touch ", &n[..], b"\n"].concat())
        }
        if self.o.just_print {
            return;
        }
        if let Some((l, m)) = crate::archive::split(&n) {
            if let Err(lib) = crate::archive::touch_member(l, m) {
                let t = if lib {
                    [b"touch: Member '", m, b"' does not exist in '", l, b"'"].concat()
                } else {
                    [b"touch: Archive '", l, b"' does not exist"].concat()
                };
                self.err(None, t);
                self.files[f].status = Status::Failed
            }
            return;
        }
        let c = cstr(&n);
        unsafe {
            let fd = libc::open(c.as_ptr(), libc::O_RDWR | libc::O_CREAT | libc::O_CLOEXEC, 0o666);
            if fd < 0 {
                let e = errno();
                self.err(None, [b"touch: open: ", &n[..], b": ", strerror(e).as_bytes()].concat());
                self.files[f].status = Status::Failed;
                return;
            }
            libc::futimens(fd, std::ptr::null());
            libc::close(fd);
        }
    }

    // ---- automatic variables ------------------------------------------------------------

    pub fn set_automatic(&mut self, f: FileId, _second: bool) {
        let name = self.files[f].name.clone();
        let (at, member): (Bytes, Bytes) = match crate::archive::split(&name) {
            Some((l, m)) => (l.to_vec(), m.to_vec()),
            None => (name.to_vec(), Vec::new()),
        };
        let star: Bytes = match &self.files[f].stem {
            Some(s) => s.to_vec(),
            None => {
                let base: &[u8] = if member.is_empty() { &name } else { &member };
                let mut r: Bytes = Vec::new();
                if let Some(sf) = self.names.get(&b".SUFFIXES"[..]) {
                    for d in &self.files[*sf].deps {
                        if base.len() > d.name.len() && base.ends_with(&d.name) {
                            r = base[..base.len() - d.name.len()].to_vec();
                            break;
                        }
                    }
                }
                r
            }
        };
        let mut less: Bytes = Vec::new();
        let (mut all, mut plus, mut new, mut bar) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let mut seen: Set<Str> = Default::default();
        let mut names: Vec<(Str, bool, bool)> = Vec::new();
        let mut any = false;
        for d in &self.files[f].deps {
            if d.hidden || d.second.is_some() {
                continue;
            }
            let n = match d.file {
                Some(x) => self.files[self.resolve(x)].name.clone(),
                None => d.name.clone(),
            };
            if !d.order_only {
                if !any {
                    any = true;
                    less = n.to_vec();
                }
                seen.insert(n.clone());
            }
            names.push((n, d.order_only, d.changed))
        }
        let mut got: Set<Str> = Default::default();
        let mut got_new: Set<Str> = Default::default();
        for (n, oo, changed) in names {
            let shown = match crate::archive::split(&n) {
                Some((_, m)) => s(m),
                None => n.clone(),
            };
            if oo {
                if !seen.contains(&n) && got.insert(n.clone()) {
                    bar.push(shown)
                }
                continue;
            }
            plus.push(shown.clone());
            if changed && got_new.insert(n.clone()) {
                new.push(shown.clone())
            }
            if got.insert(n.clone()) {
                all.push(shown)
            }
        }
        let set = self.file_vars(f);
        for (n, v) in [
            (&b"@"[..], at),
            (b"%", member),
            (b"*", star),
            (b"<", less),
            (b"^", join(&all, b' ')),
            (b"+", join(&plus, b' ')),
            (b"?", join(&new, b' ')),
            (b"|", join(&bar, b' ')),
        ] {
            self.define_in(&set, n, &v, Origin::Automatic, false, None);
        }
    }

    // ---- cleanup ------------------------------------------------------------------------

    pub fn remove_intermediates(&mut self, sig: bool) {
        if self.o.question || self.o.touch || self.all_secondary || self.o.explain {
            return;
        }
        let mut first = true;
        for f in 0..self.files.len() {
            let x = &self.files[f];
            // a file that was here before we started isn't ours to delete
            let ours = x.mtime_before == mt::NONE || x.mtime_before == mt::UNKNOWN;
            if !ours || !x.intermediate || x.precious || x.secondary || x.notintermediate || x.cmd_target || !x.ran || x.renamed.is_some() {
                continue;
            }
            if x.status == Status::None && x.state != CState::Running {
                continue;
            }
            let n = x.name.clone();
            if !self.o.just_print && std::fs::remove_file(path(&n)).is_err() {
                continue;
            }
            if self.files[f].dontcare {
                continue;
            }
            if sig {
                self.err(None, [b"*** deleting intermediate file '", &n[..], b"'"].concat())
            } else {
                if !self.o.is_silent() {
                    if first {
                        self.sout(b"rm ")
                    } else {
                        self.sout(b" ")
                    }
                    self.sout(&n);
                    first = false
                }
            }
        }
        if !first {
            self.sout(b"\n")
        }
    }
}

impl File {
    /// Double-colon rules without prerequisites always run; ones without a recipe never do.
    fn dc_is_empty_rule(&self) -> bool {
        self.cmds.is_none()
    }
}
