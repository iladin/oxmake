//! Pattern rules: conversion from suffix rules, and implicit rule search.
use crate::state::*;
use crate::util::*;
use std::rc::Rc;

/// A prerequisite proposed by a candidate rule.
struct Cand {
    dep: Dep,
    /// how to build it when it is itself an intermediate file
    via: Option<Found>,
    explicit: bool,
}
/// Outcome of a successful search.
struct Found {
    rule: usize,
    target: usize,
    stem: Bytes,
    /// directory taken from the target and re-applied to `%` prerequisites
    dir: Bytes,
    deps: Vec<Cand>,
}

impl Make {
    #[allow(clippy::too_many_arguments)]
    pub fn add_pattern_rule(
        &mut self,
        targets: Vec<Pat>,
        tnames: Vec<Str>,
        deps: Vec<Dep>,
        cmds: Option<Rc<Cmds>>,
        terminal: bool,
        overrides: bool,
        builtin: bool,
    ) {
        for r in &mut self.rules {
            if !r.removed
                && r.tnames == tnames
                && r.deps.len() == deps.len()
                && r.deps.iter().zip(&deps).all(|(a, b)| a.name == b.name && a.order_only == b.order_only)
            {
                if !overrides {
                    return;
                }
                r.removed = true
            }
        }
        self.rules.push(PatRule { targets, tnames, deps, cmds, terminal, in_use: false, builtin, removed: false });
    }

    /// Turn `.a.b:` targets into `%.b: %.a` rules.
    pub fn convert_suffix_rules(&mut self) {
        let Some(sf) = self.lookup_file(b".SUFFIXES") else { return };
        self.expand_deps(sf);
        let sfx: Vec<Str> = self.files[sf].deps.iter().map(|d| d.name.clone()).collect();
        for d in &sfx {
            self.suffix_rule(d, None, None);
            if let Some((c, b)) = self.suffix_cmds(d) {
                self.suffix_rule(b"", Some(d), Some((c, b)))
            }
            for e in &sfx {
                let n = [&d[..], &e[..]].concat();
                if let Some((c, b)) = self.suffix_cmds(&n) {
                    if &e[..] == b".a" {
                        // `.x.a:` also covers archive members: (%.o): %.x
                        let t = b"(%.o)".to_vec();
                        let dep = [b"%", &d[..]].concat();
                        self.add_pattern_rule(
                            vec![Pat::new(&t)],
                            vec![s(&t)],
                            vec![Dep::new(s(&dep))],
                            Some(c.clone()),
                            false,
                            false,
                            b,
                        );
                    }
                    self.suffix_rule(e, Some(d), Some((c, b)))
                }
            }
        }
    }
    fn suffix_cmds(&mut self, n: &[u8]) -> Option<(Rc<Cmds>, bool)> {
        let f = self.lookup_file(n)?;
        let c = self.files[f].cmds.clone()?;
        if !self.files[f].deps.is_empty() {
            if self.posix {
                return None;
            }
            if self.feat.warned_suffix.insert(f) {
                self.err(c.floc.as_ref(), "warning: ignoring prerequisites on suffix rule definition")
            }
        }
        Some((c, self.files[f].builtin))
    }
    fn suffix_rule(&mut self, target: &[u8], source: Option<&[u8]>, cmds: Option<(Rc<Cmds>, bool)>) {
        let t = [b"%", target].concat();
        let deps = source.map(|x| vec![Dep::new(s(&[b"%", x].concat()))]).unwrap_or_default();
        let (c, b) = match cmds {
            Some((c, b)) => (Some(c), b),
            None => (None, true),
        };
        self.add_pattern_rule(vec![Pat { text: t.clone(), pct: Some(0) }], vec![s(&t)], deps, c, false, false, b);
    }

    pub fn is_suffix_rule_name(&self, _n: &[u8]) -> bool {
        false
    }

    /// Find an implicit rule for `f` and attach its recipe and prerequisites.
    pub fn try_implicit(&mut self, f: FileId) -> bool {
        let name = self.files[f].name.clone();
        let mut hit = self.search(f, &name, false);
        if hit.is_none() && crate::archive::is_member(&name) {
            let o = name.iter().position(|&c| c == b'(').unwrap();
            hit = self.search(f, &name[o..], true)
        }
        match hit {
            None => false,
            Some(h) => {
                self.apply(f, h);
                true
            }
        }
    }

    fn search(&mut self, f: FileId, name: &[u8], archive: bool) -> Option<Found> {
        let mut own: Set<Str> = self.files[f].deps.iter().map(|d| d.name.clone()).collect();
        own.extend(self.files[f].deps.iter().filter_map(|d| d.file).map(|d| self.files[d].name.clone()));
        let mut bad: Set<Bytes> = Default::default();
        let mut mentioned = false;
        let r = self.pattern_search(Some(f), name, archive, 0, false, &own, &mut bad, &mut mentioned);
        if r.is_some() || !mentioned {
            return r;
        }
        // compatibility pass: files merely mentioned elsewhere "ought to exist"
        bad.clear();
        self.pattern_search(Some(f), name, archive, 0, true, &own, &mut bad, &mut mentioned)
    }

    #[allow(clippy::too_many_arguments)]
    fn pattern_search(
        &mut self,
        f: Option<FileId>,
        name: &[u8],
        archive: bool,
        depth: usize,
        compat: bool,
        own: &Set<Str>,
        bad: &mut Set<Bytes>,
        mentioned: &mut bool,
    ) -> Option<Found> {
        let slash = if archive || crate::archive::is_member(name) {
            None
        } else {
            name.iter().rposition(|&c| c == b'/').filter(|i| i + 1 < name.len())
        };
        let mut c: Vec<(usize, usize, usize, usize, bool)> = Vec::new(); // stemlen, rule, target, dirlen, any
        let mut specific = false;
        for (ri, r) in self.rules.iter().enumerate() {
            if r.removed || r.in_use || (!r.deps.is_empty() && r.cmds.is_none()) {
                continue;
            }
            for (ti, t) in r.targets.iter().enumerate() {
                let any = t.text.len() == 1;
                if any && depth > 0 && !r.terminal {
                    continue;
                }
                let dirlen = match slash {
                    Some(i) if !t.text.contains(&b'/') => i + 1,
                    _ => 0,
                };
                let sub = &name[dirlen..];
                let Some(st) = t.matches(sub) else { continue };
                if st.is_empty() {
                    continue;
                }
                specific |= !any;
                // rules with neither prerequisites nor recipe only mark suffixes as known
                c.push((st.len() + dirlen, ri, ti, dirlen, any));
            }
        }
        if specific {
            c.retain(|x| !x.4 || self.rules[x.1].terminal)
        }
        c.retain(|x| self.rules[x.1].cmds.is_some());
        c.sort_by_key(|x| x.0);
        if c.is_empty() {
            return None;
        }
        for intermed in [false, true] {
            for &(_, ri, ti, dirlen, _) in &c {
                if self.rules[ri].in_use || (intermed && self.rules[ri].terminal) {
                    continue;
                }
                let sub = &name[dirlen..];
                let stem = self.rules[ri].targets[ti].matches(sub).unwrap().to_vec();
                let dir = name[..dirlen].to_vec();
                self.rules[ri].in_use = true;
                let r = self.try_rule(f, name, ri, &stem, &dir, intermed, depth, compat, own, bad, mentioned);
                self.rules[ri].in_use = false;
                if let Some(deps) = r {
                    return Some(Found { rule: ri, target: ti, stem, dir, deps });
                }
            }
        }
        None
    }

    #[allow(clippy::too_many_arguments)]
    fn try_rule(
        &mut self,
        f: Option<FileId>,
        target: &[u8],
        ri: usize,
        stem: &[u8],
        dir: &[u8],
        intermed: bool,
        depth: usize,
        compat: bool,
        own: &Set<Str>,
        bad: &mut Set<Bytes>,
        mentioned: &mut bool,
    ) -> Option<Vec<Cand>> {
        let mut out: Vec<Cand> = Vec::new();
        for i in 0..self.rules[ri].deps.len() {
            let d = self.rules[ri].deps[i].clone();
            let mut list: Vec<(Dep, bool)> = Vec::new();
            if d.second.is_none() {
                let mut n = d.clone();
                let p = Pat::new(&d.name);
                let name = if p.pct.is_some() { [dir, &p.subst(stem)].concat() } else { p.text.clone() };
                match has_glob(&name).then(|| glob(&name)).flatten() {
                    Some(g) => {
                        for x in g {
                            let mut e = n.clone();
                            e.name = s(&x);
                            list.push((e, false))
                        }
                    }
                    None => {
                        n.name = s(&name);
                        list.push((n, p.pct.is_none()))
                    }
                }
            } else {
                let mut oo = false;
                let mut wait = false;
                for w in dep_words(&d.name) {
                    if w == b"|" {
                        oo = true;
                        continue;
                    }
                    let (t, pos) = find_percent(w);
                    let t = if pos.is_some() {
                        let mut q = Vec::new();
                        crate::expand::subst(&mut q, stem, b"$", b"$$");
                        crate::parse::subst_stem_words(w, &q)
                    } else {
                        t
                    };
                    let e = if t.contains(&b'$') {
                        match f {
                            Some(f) => {
                                let saved = self.files[f].stem.replace(s(&[dir, stem].concat()));
                                let e = self.in_file_scope(Some(f), |m| {
                                    m.set_automatic(f, true);
                                    m.expand(&t)
                                });
                                self.files[f].stem = saved;
                                e
                            }
                            None => {
                                let full = [dir, stem].concat();
                                self.expand_with_stem(&t, target, &full)
                            }
                        }
                    } else {
                        t
                    };
                    // check as we go: later words must not be expanded for a rule that can't apply
                    for mut n in self.parse_deps(&e) {
                        if pos.is_some() && !dir.is_empty() {
                            n.name = s(&[dir, &n.name].concat())
                        }
                        n.order_only |= oo;
                        n.wait |= std::mem::take(&mut wait);
                        oo |= n.order_only;
                        out.push(self.accept(n, pos.is_none(), intermed, depth, compat, own, bad, mentioned)?)
                    }
                    if e.ends_with(b"|") {
                        oo = true
                    }
                    if trim(&e) == b".WAIT" {
                        wait = true
                    }
                }
            }
            for (n, explicit) in list {
                out.push(self.accept(n, explicit, intermed, depth, compat, own, bad, mentioned)?)
            }
        }
        Some(out)
    }

    /// Decide whether a proposed prerequisite exists, or could be made to.
    #[allow(clippy::too_many_arguments)]
    fn accept(
        &mut self,
        n: Dep,
        explicit: bool,
        intermed: bool,
        depth: usize,
        compat: bool,
        own: &Set<Str>,
        bad: &mut Set<Bytes>,
        mentioned: &mut bool,
    ) -> Option<Cand> {
        let name = n.name.clone();
        if bad.contains(&name[..]) && intermed {
            return None;
        }
        let mut ok = own.contains(&name) || self.exists(&name);
        if !ok {
            if let Some(x) = self.lookup_file(&name) {
                if self.files[x].is_target {
                    ok = true
                } else if self.files[x].explicit && !name.is_empty() {
                    *mentioned = true;
                    ok = compat
                }
            }
        }
        if ok || self.vpath_search(&name, false).is_some() {
            return Some(Cand { dep: n, via: None, explicit });
        }
        if intermed && depth < 64 {
            let known = self.lookup_file(&name);
            if let Some(r) =
                self.pattern_search(known, &name, false, depth + 1, compat, &Default::default(), bad, mentioned)
            {
                return Some(Cand { dep: n, via: Some(r), explicit });
            }
            bad.insert(name.to_vec());
        }
        None
    }

    fn expand_with_stem(&mut self, t: &[u8], target: &[u8], stem: &[u8]) -> Bytes {
        let old = self.scope.clone();
        self.scope = self.global_scope.clone();
        self.push_scope();
        let set = self.scope.set.clone();
        self.define_in(&set, b"*", stem, Origin::Automatic, false, None);
        self.define_in(&set, b"@", target, Origin::Automatic, false, None);
        let e = self.expand(t);
        self.scope = old;
        e
    }

    fn apply(&mut self, f: FileId, h: Found) {
        let rule = &self.rules[h.rule];
        let (cmds, terminal) = (rule.cmds.clone(), rule.terminal);
        let pats = rule.targets.clone();
        let tnames = rule.tnames.clone();
        let mut deps: Vec<Dep> = Vec::new();
        for c in h.deps {
            let mut d = c.dep;
            let known = self.names.contains_key(&d.name[..]);
            let id = self.enter(&d.name.clone());
            d.file = Some(id);
            if !known {
                self.files[id].explicit = false
            }
            if c.explicit {
                self.files[id].explicit = true
            }
            if !self.files[id].explicit && self.files[id].is_target && !self.files[id].notintermediate {
                // produced alongside another pattern target, and only wanted here
                self.files[id].intermediate = true
            }
            if terminal {
                // nothing else may be chained through a terminal rule
                self.files[id].tried_implicit = true
            }
            if let Some(v) = c.via {
                if self.files[id].cmds.is_none() {
                    self.apply(id, v)
                }
                self.files[id].tried_implicit = true;
                let nm = self.files[id].name.clone();
                if self.pattern_flag(&nm, |f| f.notintermediate) && !self.files[id].intermediate {
                    self.files[id].notintermediate = true
                }
                let x = &mut self.files[id];
                if !x.explicit && !x.notintermediate && !self.no_intermediates {
                    x.intermediate = true
                }
                if self.all_secondary && !self.files[id].notintermediate {
                    self.files[id].secondary = true
                }
            }
            deps.push(d);
        }
        let full = [&h.dir[..], &h.stem].concat();
        // the rule's prerequisites precede the ones written out for the target
        self.files[f].deps.splice(0..0, deps);
        if !self.files[f].is_target && !self.feat.global_extra.iter().any(|d| d.file == Some(f)) {
            let extra: Vec<Dep> = self.feat.global_extra.iter().filter(|d| !d.name.contains(&b'$')).cloned().collect();
            self.files[f].deps.splice(0..0, extra);
        }
        self.files[f].cmds = cmds;
        self.files[f].stem = Some(s(&full));
        self.files[f].is_target = true;
        self.files[f].tried_implicit = true;
        if self.lookup_file(&tnames[h.target]).is_some_and(|x| self.files[x].precious) {
            self.files[f].precious = true
        }
        if pats.len() > 1 {
            let mut peers = Vec::new();
            for (i, p) in pats.iter().enumerate() {
                if i == h.target {
                    continue;
                }
                let n = [&h.dir[..], &p.subst(&h.stem)].concat();
                let known = self.names.contains_key(&n[..]);
                let id = self.enter(&n);
                if !known {
                    self.files[id].explicit = false
                }
                if self.lookup_file(&tnames[i]).is_some_and(|x| self.files[x].precious) {
                    self.files[id].precious = true
                }
                self.files[id].is_target = true;
                self.feat.pattern_peers.insert((f, id));
                peers.push(id)
            }
            self.files[f].also_make = peers
        }
    }

    /// Does any `%` target carrying `flag` match this name?
    fn pattern_flag(&self, name: &[u8], flag: impl Fn(&File) -> bool) -> bool {
        self.feat.flag_patterns.iter().any(|&f| flag(&self.files[f]) && Pat::new(&self.files[f].name).matches(name).is_some())
    }
}

/// Split prerequisite text on blanks and `|`, keeping `$(...)` references whole.
fn dep_words(t: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < t.len() {
        if space(t[i]) {
            i += 1;
            continue;
        }
        if t[i] == b'|' {
            out.push(&t[i..i + 1]);
            i += 1;
            continue;
        }
        let b = i;
        while i < t.len() && !space(t[i]) && t[i] != b'|' {
            i = if t[i] == b'$' {
                skip_ref(t, i)
            } else if t[i] == b'\\' {
                (i + 2).min(t.len())
            } else {
                i + 1
            }
        }
        out.push(&t[b..i])
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn words_keep_refs() {
        assert_eq!(dep_words(b"a|$(x b|c) d"), vec![&b"a"[..], b"|", b"$(x b|c)", b"d"]);
    }
}
