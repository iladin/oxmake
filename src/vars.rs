//! Variables: scopes, definition semantics, target/pattern specifics and exporting.
use crate::state::*;
use crate::util::*;
use std::cell::RefCell;
use std::rc::Rc;

pub fn valid_env_name(n: &[u8]) -> bool {
    !n.is_empty() && !n[0].is_ascii_digit() && n.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'_')
}

impl Var {
    pub fn new(name: Str, value: Str, origin: Origin, recursive: bool) -> Var {
        Var {
            name,
            value,
            floc: None,
            origin,
            recursive,
            append: false,
            per_target: false,
            private: false,
            export: Export::Default,
            expanding: false,
            exp_count: 0,
        }
    }
}

impl Make {
    /// Look a variable up through the current scope chain.
    pub fn lookup(&mut self, name: &[u8]) -> Option<VarRef> {
        if name.first() == Some(&b'.') {
            self.refresh_special(name)
        }
        let sc = self.scope.clone();
        lookup_in(&sc, name)
    }
    pub fn lookup_global(&self, name: &[u8]) -> Option<VarRef> {
        self.global.borrow().get(name).cloned()
    }
    /// `.VARIABLES` and `.TARGETS` are computed on demand.
    fn refresh_special(&mut self, name: &[u8]) {
        if name == b".VARIABLES" && self.vars_cache != self.var_changes {
            let mut out: Vec<Str> = self.global.borrow().keys().cloned().collect();
            out.sort();
            let v = s(&join(&out, b' '));
            self.set_global(b".VARIABLES", &v, Origin::Default, false);
            self.vars_cache = self.var_changes;
        } else if name == b".TARGETS" {
            let mut out: Vec<Str> =
                self.files.iter().filter(|f| f.is_target && f.renamed.is_none()).map(|f| f.name.clone()).collect();
            out.sort();
            out.dedup();
            let v = s(&join(&out, b' '));
            self.set_global(b".TARGETS", &v, Origin::Default, false);
        }
    }
    pub fn set_global(&mut self, name: &[u8], value: &[u8], origin: Origin, recursive: bool) -> VarRef {
        let g = self.global.clone();
        self.define_in(&g, name, value, origin, recursive, None)
    }
    pub fn define_in(
        &mut self,
        set: &VarSet,
        name: &[u8],
        value: &[u8],
        mut origin: Origin,
        recursive: bool,
        floc: Option<Floc>,
    ) -> VarRef {
        if self.o.env_overrides && origin == Origin::Env {
            origin = Origin::EnvOverride
        }
        self.check_var_name(name, origin);
        if crate::ext::is_ext_var(name) {
            self.feat.vars_used = true
        }
        if self.feat.spy {
            self.saw_assignment(set, name, value, origin, recursive, floc.as_ref())
        }
        let mut m = set.borrow_mut();
        if let Some(v) = m.get(name) {
            let mut b = v.borrow_mut();
            if self.o.env_overrides && b.origin == Origin::Env {
                b.origin = Origin::EnvOverride
            }
            if origin >= b.origin {
                b.value = s(value);
                b.floc = floc;
                b.origin = origin;
                b.recursive = recursive;
                b.append = false;
            }
            return v.clone();
        }
        let n = s(name);
        let mut v = Var::new(n.clone(), s(value), origin, recursive);
        v.floc = floc;
        let v = Rc::new(RefCell::new(v));
        m.insert(n, v.clone());
        self.var_changes += 1;
        v
    }
    fn check_var_name(&mut self, name: &[u8], origin: Origin) {
        if matches!(origin, Origin::Env | Origin::EnvOverride | Origin::Automatic) {
            return;
        }
        if name.iter().any(|c| space(*c)) && self.warn_on(W_IVAR) {
            let f = self.here();
            let m = [b"invalid variable name '", name, b"'"].concat();
            self.warn_emit(W_IVAR, f.as_ref(), &m)
        }
    }
    pub fn warn_on(&self, w: usize) -> bool {
        self.o.warn_action(w) != WAct::Ignore
    }
    pub fn warn_emit(&mut self, w: usize, f: Option<&Floc>, m: &[u8]) {
        match self.o.warn_action(w) {
            WAct::Ignore => {}
            WAct::Warn => self.err(f, [b"warning: ", m].concat()),
            WAct::Error => self.fatal(f, m),
        }
    }

    pub fn undefine(&mut self, name: &[u8], origin: Origin, set: Option<&VarSet>) {
        let set = set.cloned().unwrap_or_else(|| self.global.clone());
        let mut m = set.borrow_mut();
        let ok = match m.get(name) {
            Some(v) => {
                let o = v.borrow().origin;
                let o = if self.o.env_overrides && o == Origin::Env { Origin::EnvOverride } else { o };
                origin >= o
            }
            None => false,
        };
        if ok {
            m.remove(name);
            self.var_changes += 1
        }
    }

    /// Full assignment semantics. `target` is the set for target/pattern-specific definitions.
    #[allow(clippy::too_many_arguments)]
    pub fn assign(
        &mut self,
        name: &[u8],
        value: &[u8],
        origin: Origin,
        flavor: Flavor,
        conditional: bool,
        target: Option<&VarSet>,
        floc: Option<Floc>,
    ) -> Option<VarRef> {
        if conditional && self.lookup(name).is_some() {
            return None;
        }
        if name == b"MAKEFLAGS" && target.is_none() {
            // options accumulate whatever the operator; the canonical text is then rebuilt
            if !self.o.env_overrides || origin >= Origin::EnvOverride {
                let v = self.expand(value);
                self.o.decode_env(&v, crate::opts::Src::Makefile);
                self.after_flags_change(true)
            }
            return self.lookup_global(name);
        }
        let set = target.cloned().unwrap_or_else(|| self.global.clone());
        let mut append = false;
        let (val, recursive): (Bytes, bool) = match flavor {
            Flavor::Recursive => (value.to_vec(), true),
            Flavor::Simple => (self.expand(value), false),
            Flavor::Expand => {
                let e = self.expand(value);
                let mut q = Vec::with_capacity(e.len());
                for c in e {
                    if c == b'$' {
                        q.push(b'$')
                    }
                    q.push(c)
                }
                (q, true)
            }
            Flavor::Shell => {
                let cmd = self.expand(value);
                (self.shell(&cmd, false), true)
            }
            Flavor::Append => {
                let old = if target.is_some() { set.borrow().get(name).cloned() } else { self.lookup(name) };
                match old {
                    None if target.is_some() => {
                        append = true;
                        let gv = self.lookup(name);
                        if gv.as_ref().is_some_and(|g| g.borrow().origin == Origin::Override) && origin < Origin::Override {
                            return None;
                        }
                        // an override elsewhere still wins; a simple variable stays simple
                        let simple = gv.as_ref().map(|v| !v.borrow().recursive).unwrap_or(false);
                        if simple && flavor == Flavor::Append {
                            (self.expand(value), false)
                        } else {
                            (value.to_vec(), true)
                        }
                    }
                    None => (value.to_vec(), true),
                    Some(v) => {
                        let (ov, orec, oapp, oorg) = {
                            let b = v.borrow();
                            (b.value.clone(), b.recursive, b.append, b.origin)
                        };
                        append = oapp && target.is_some();
                        // appending to a stronger definition is a no-op, so don't expand for nothing
                        let oorg = if self.o.env_overrides && oorg == Origin::Env { Origin::EnvOverride } else { oorg };
                        if origin < oorg {
                            return Some(v);
                        }
                        let add = if orec { value.to_vec() } else { self.expand(value) };
                        if add.is_empty() {
                            return Some(v);
                        }
                        let mut n = ov.to_vec();
                        if !n.is_empty() {
                            n.push(b' ')
                        }
                        n.extend_from_slice(&add);
                        (n, orec)
                    }
                }
            }
        };
        let v = self.define_in(&set, name, &val, origin, recursive, floc);
        {
            let mut b = v.borrow_mut();
            b.append = append;
            if target.is_some() {
                b.per_target = true
            }
        }
        if target.is_none() {
            self.special_assigned(name, &v);
        }
        Some(v)
    }

    /// Side effects of assigning to variables make itself watches.
    fn special_assigned(&mut self, name: &[u8], v: &VarRef) {
        match name {
            b".RECIPEPREFIX" => self.recipe_prefix = v.borrow().value.first().copied().unwrap_or(b'\t'),
            b".WARNINGS" => {
                let val = self.expand_var(v);
                let mut w = WarnSpec::default();
                for item in words(&val) {
                    if let Err(e) = crate::opts::merge_warn(&mut w, &lossy(item)) {
                        let f = self.use_site();
                        self.err(f.as_ref(), format!("{e}: ignored"))
                    }
                }
                self.o.warn_var = w
            }
            _ => {}
        }
    }

    // ---- scopes -------------------------------------------------------------------------

    pub fn push_scope(&mut self) -> Scope {
        let old = self.scope.clone();
        self.scope = Rc::new(ScopeNode { set: Default::default(), next: Some(old.clone()), next_is_parent: false });
        old
    }

    /// The set that holds a target's own variables.
    pub fn file_vars(&mut self, f: FileId) -> VarSet {
        self.files[f].vars.get_or_insert_with(Default::default).clone()
    }

    /// Build the scope chain of a target from its own, pattern and parent scopes.
    pub fn init_scope(&mut self, f: FileId, reading: bool) -> Scope {
        if let Some(sc) = &self.files[f].scope {
            return sc.clone();
        }
        let own = self.file_vars(f);
        let parent = if let Some(h) = self.files[f].dc_head.filter(|h| *h != f) {
            // later entries of a double-colon target share the head's variables
            let head = self.init_scope(h, reading);
            Rc::new(ScopeNode { set: own, next: Some(head), next_is_parent: false })
        } else {
            let (next, is_parent) = match self.files[f].parent {
                Some(p) => (self.init_scope(p, reading), true),
                // while reading, enclosing $(foreach)/$(call) variables stay visible
                None if reading => (self.scope.clone(), true),
                None => (self.global_scope.clone(), true),
            };
            // pattern-specific values sit between the target's own variables and its parent's
            let pats = if reading { None } else { self.pattern_vars(f, &next, is_parent) };
            let next = match pats {
                Some(set) => (Rc::new(ScopeNode { set, next: Some(next), next_is_parent: is_parent }), false),
                None => (next, is_parent),
            };
            Rc::new(ScopeNode { set: own, next: Some(next.0), next_is_parent: next.1 })
        };
        if !reading {
            self.files[f].scope = Some(parent.clone());
        }
        parent
    }

    fn pattern_vars(&mut self, f: FileId, next: &Scope, is_parent: bool) -> Option<VarSet> {
        if self.patvars.is_empty() {
            return None;
        }
        let name = self.files[f].name.clone();
        let mut hits: Vec<(usize, usize)> = Vec::new();
        for (i, p) in self.patvars.iter().enumerate() {
            if let Some(st) = p.pat.matches(&name) {
                hits.push((st.len(), i))
            }
        }
        if hits.is_empty() {
            return None;
        }
        // longest stem first, so the most specific pattern is applied last
        hits.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        let set: VarSet = Default::default();
        let saved = std::mem::replace(
            &mut self.scope,
            Rc::new(ScopeNode { set: set.clone(), next: Some(next.clone()), next_is_parent: is_parent }),
        );
        for (_, i) in hits {
            let p = &self.patvars[i];
            let (n, val, org, fl, c, pr, ex, floc) = (
                p.name.clone(),
                p.value.clone(),
                p.origin,
                p.flavor,
                p.conditional,
                p.private,
                p.export,
                p.floc.clone(),
            );
            let v = if fl == Flavor::Simple {
                // already expanded when the makefile was read
                if c && self.lookup(&n).is_some() {
                    None
                } else {
                    Some(self.define_in(&set, &n, &val, org, false, floc))
                }
            } else {
                self.assign(&n, &val, org, fl, c, Some(&set), floc)
            };
            if let Some(v) = v {
                let mut b = v.borrow_mut();
                b.per_target = true;
                b.private = pr;
                if ex != Export::Default {
                    b.export = ex
                }
                drop(b);
                self.yield_to_command_line(&n, &v);
            }
        }
        self.scope = saved;
        Some(set)
    }

    /// Run `body` with a target's variables in scope.
    pub fn in_file_scope<T>(&mut self, f: Option<FileId>, body: impl FnOnce(&mut Make) -> T) -> T {
        let sc = match f {
            Some(f) => self.init_scope(f, false),
            None => self.global_scope.clone(),
        };
        let saved = std::mem::replace(&mut self.scope, sc);
        let r = body(self);
        self.scope = saved;
        r
    }

    // ---- environment --------------------------------------------------------------------

    /// Environment for a child, with exported make variables applied.
    pub fn environment(&mut self, f: Option<FileId>, recursive: bool) -> Vec<(Bytes, Bytes)> {
        self.in_file_scope(f, |m| {
            let mut seen: Map<Str, (VarRef, Export)> = Default::default();
            let mut node = Some(m.scope.clone());
            let mut hide_private = false;
            while let Some(n) = node {
                for (k, v) in n.set.borrow().iter() {
                    let b = v.borrow();
                    if hide_private && b.private {
                        continue;
                    }
                    match seen.get_mut(k) {
                        Some(e) => {
                            if e.1 == Export::Default {
                                e.1 = b.export
                            }
                        }
                        None => {
                            seen.insert(k.clone(), (v.clone(), b.export));
                        }
                    }
                }
                hide_private |= n.next_is_parent;
                node = n.next.clone();
            }
            let mut out: Vec<(Bytes, Bytes)> = Vec::with_capacity(seen.len());
            for (k, (v, ex)) in seen {
                let (origin, recursive_var, val, app) = {
                    let b = v.borrow();
                    (b.origin, b.recursive, b.value.clone(), b.append)
                };
                let yes = match ex {
                    Export::Yes => true,
                    Export::No => false,
                    Export::Default => match origin {
                        Origin::Default | Origin::Automatic => false,
                        Origin::Command | Origin::Env | Origin::EnvOverride => valid_env_name(&k),
                        _ => m.export_all && valid_env_name(&k),
                    },
                };
                if &k[..] == b"SHELL" && ex != Export::Yes {
                    if let Some((_, e)) = m.orig_env.iter().find(|(n, _)| n == b"SHELL") {
                        out.push((b"SHELL".to_vec(), e.clone()))
                    }
                    continue;
                }
                if !yes || &k[..] == b"MAKELEVEL" {
                    continue;
                }
                let flags = matches!(&k[..], b"MAKEFLAGS" | b"MFLAGS");
                let val = if app || flags || (recursive_var && !matches!(origin, Origin::Env | Origin::EnvOverride)) {
                    m.expand_var(&v)
                } else {
                    val.to_vec()
                };
                let val = if &k[..] == b"MAKEFLAGS" { m.child_makeflags(val, recursive) } else { val };
                out.push((k.to_vec(), val));
            }
            out.push((b"MAKELEVEL".to_vec(), (m.level + 1).to_string().into_bytes()));
            out
        })
    }

    pub fn shell_environment(&mut self) -> Vec<(Bytes, Bytes)> {
        self.env_recursion += 1;
        let sc = self.scope.clone();
        let e = {
            // $(shell) sees the variables of whatever scope it is expanded in
            let saved = std::mem::replace(&mut self.global_scope, sc);
            let e = self.environment(None, false);
            self.global_scope = saved;
            e
        };
        self.env_recursion -= 1;
        e
    }
}

pub fn lookup_in(sc: &Scope, name: &[u8]) -> Option<VarRef> {
    let mut node = Some(sc);
    let mut parent = false;
    while let Some(n) = node {
        if let Some(v) = n.set.borrow().get(name) {
            if !(parent && v.borrow().private) {
                return Some(v.clone());
            }
        }
        parent |= n.next_is_parent;
        node = n.next.as_ref();
    }
    None
}
