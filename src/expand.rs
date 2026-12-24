//! Variable expansion and the built-in function library.
use crate::state::*;
use crate::util::*;
use crate::vars::*;
use std::rc::Rc;

/// name, min args, max args (0 = unlimited), expand arguments first
const FUNCS: &[(&[u8], usize, usize, bool)] = &[
    (b"abspath", 0, 1, true),
    (b"addprefix", 2, 2, true),
    (b"addsuffix", 2, 2, true),
    (b"and", 1, 0, false),
    (b"basename", 0, 1, true),
    (b"call", 1, 0, true),
    (b"dir", 0, 1, true),
    (b"error", 0, 1, true),
    (b"eval", 0, 1, true),
    (b"file", 1, 2, true),
    (b"filter", 2, 2, true),
    (b"filter-out", 2, 2, true),
    (b"findstring", 2, 2, true),
    (b"firstword", 0, 1, true),
    (b"flavor", 0, 1, true),
    (b"foreach", 3, 3, false),
    (b"if", 2, 3, false),
    (b"info", 0, 1, true),
    (b"intcmp", 2, 5, false),
    (b"join", 2, 2, true),
    (b"lastword", 0, 1, true),
    (b"let", 3, 3, false),
    (b"notdir", 0, 1, true),
    (b"or", 1, 0, false),
    (b"origin", 0, 1, true),
    (b"patsubst", 3, 3, true),
    (b"realpath", 0, 1, true),
    (b"shell", 0, 1, true),
    (b"sort", 0, 1, true),
    (b"strip", 0, 1, true),
    (b"subst", 3, 3, true),
    (b"suffix", 0, 1, true),
    (b"value", 0, 1, true),
    (b"warning", 0, 1, true),
    (b"wildcard", 0, 1, true),
    (b"word", 2, 2, true),
    (b"wordlist", 3, 3, true),
    (b"words", 0, 1, true),
];

fn builtin(name: &[u8]) -> Option<(&'static [u8], usize, usize, bool)> {
    FUNCS.binary_search_by(|f| f.0.cmp(name)).ok().map(|i| FUNCS[i])
}

fn push_word(out: &mut Bytes, start: usize, w: &[u8]) {
    if out.len() > start {
        out.push(b' ')
    }
    out.extend_from_slice(w)
}

pub fn subst(out: &mut Bytes, text: &[u8], from: &[u8], to: &[u8]) {
    if from.is_empty() {
        out.extend_from_slice(text);
        out.extend_from_slice(to);
        return;
    }
    let mut p = 0;
    while let Some(i) = find_from(text, from, p) {
        out.extend_from_slice(&text[p..i]);
        out.extend_from_slice(to);
        p = i + from.len();
    }
    out.extend_from_slice(&text[p..]);
}

pub fn patsubst(out: &mut Bytes, text: &[u8], pat: &Pat, rep: &Pat) {
    let start = out.len();
    let mut any = false;
    for w in words(text) {
        if any {
            out.push(b' ')
        }
        any = true;
        match pat.matches(w) {
            None => out.extend_from_slice(w),
            Some(stem) => match (pat.pct, rep.pct) {
                (Some(_), Some(_)) => out.extend_from_slice(&rep.subst(stem)),
                (None, Some(i)) => {
                    // no `%` in the pattern: the replacement's `%` is literal
                    out.extend_from_slice(&rep.text[..i]);
                    out.push(b'%');
                    out.extend_from_slice(&rep.text[i + 1..]);
                }
                _ => out.extend_from_slice(&rep.text),
            },
        }
    }
    let _ = start;
}

pub fn abspath(w: &[u8]) -> Option<Bytes> {
    if w.is_empty() {
        return None;
    }
    let mut base = if w[0] == b'/' { Vec::new() } else { getcwd()? };
    if base == b"/" {
        base.clear()
    }
    let mut out = base;
    for c in w.split(|c| *c == b'/') {
        match c {
            b"" | b"." => {}
            b".." => {
                if let Some(i) = out.iter().rposition(|&c| c == b'/') {
                    out.truncate(i)
                }
            }
            _ => {
                out.push(b'/');
                out.extend_from_slice(c)
            }
        }
    }
    if out.is_empty() {
        out.push(b'/')
    }
    Some(out)
}

impl Make {
    pub fn expand(&mut self, t: &[u8]) -> Bytes {
        let mut out = Vec::with_capacity(t.len() + 16);
        self.expand_into(&mut out, t);
        out
    }

    pub fn expand_into(&mut self, out: &mut Bytes, t: &[u8]) {
        let mut i = 0;
        while i < t.len() {
            match t[i..].iter().position(|&c| c == b'$') {
                None => {
                    out.extend_from_slice(&t[i..]);
                    return;
                }
                Some(n) => {
                    out.extend_from_slice(&t[i..i + n]);
                    i += n + 1;
                }
            }
            if i >= t.len() {
                // a trailing lone `$` is dropped
                return;
            }
            match t[i] {
                b'$' => {
                    out.push(b'$');
                    i += 1
                }
                o @ (b'(' | b'{') => {
                    let c = if o == b'(' { b')' } else { b'}' };
                    i = self.expand_paren(out, t, i, o, c);
                }
                c if space(c) => i += 1,
                c => {
                    self.reference(out, &[c]);
                    i += 1
                }
            }
        }
    }

    /// Expand `$(...)` whose opening paren is at `t[i]`; returns the index after the close.
    fn expand_paren(&mut self, out: &mut Bytes, t: &[u8], i: usize, open: u8, close: u8) -> usize {
        if let Some(end) = self.try_function(out, t, i + 1, open, close) {
            return end;
        }
        let beg = i + 1;
        let mut depth = 0i32;
        let mut end = None;
        let mut dollar = false;
        for (k, &c) in t.iter().enumerate().skip(beg) {
            if c == b'$' {
                dollar = true
            } else if c == open {
                depth += 1
            } else if c == close {
                depth -= 1;
                if depth < 0 {
                    end = Some(k);
                    break;
                }
            }
        }
        let end = match end {
            // without nested references the first closer ends the name, balanced or not
            _ if !dollar && t[beg..].contains(&close) => beg + t[beg..].iter().position(|&c| c == close).unwrap(),
            Some(e) => e,
            None => {
                if dollar && t[beg..].contains(&close) {
                    beg + t[beg..].iter().rposition(|&c| c == close).unwrap()
                } else {
                    self.fatal_here("unterminated variable reference")
                }
            }
        };
        let end = if dollar { self.balanced_end(t, beg, open, close).unwrap_or(end) } else { end };
        let name: Bytes = if t[beg..end].contains(&b'$') { self.expand(&t[beg..end]) } else { t[beg..end].to_vec() };
        // substitution reference: $(var:from=to)
        if let Some(c) = name.iter().position(|&c| c == b':') {
            if let Some(e) = name[c + 1..].iter().position(|&x| x == b'=') {
                let (var, from, to) = (&name[..c], &name[c + 1..c + 1 + e], &name[c + 2 + e..]);
                let mut v = Vec::new();
                self.reference(&mut v, var);
                if v.is_empty() {
                    return end + 1;
                }
                let (pat, rep) = if percent_pos(from).is_some() {
                    (Pat::new(from), Pat::new(to))
                } else {
                    let f = Pat::new(from).text;
                    let n = f.len();
                    let _ = n;
                    (
                        Pat { text: [b"%", &f[..]].concat(), pct: Some(0) },
                        Pat { text: [b"%", to].concat(), pct: Some(0) },
                    )
                };
                patsubst(out, &v, &pat, &rep);
                return end + 1;
            }
        }
        self.reference(out, &name);
        end + 1
    }

    fn balanced_end(&self, t: &[u8], beg: usize, open: u8, close: u8) -> Option<usize> {
        let mut d = 0;
        for (k, &c) in t.iter().enumerate().skip(beg) {
            if c == open {
                d += 1
            } else if c == close {
                if d == 0 {
                    return Some(k);
                }
                d -= 1
            }
        }
        None
    }

    /// Append a variable's value.
    pub fn reference(&mut self, out: &mut Bytes, name: &[u8]) {
        match self.lookup(name) {
            None => {
                if self.warn_on(W_IREF) && name.iter().any(|c| space(*c)) {
                    let f = self.here();
                    self.warn_emit(W_IREF, f.as_ref(), &[b"invalid variable reference '", name, b"'"].concat())
                } else {
                    self.warn_undefined(name)
                }
            }
            Some(v) => {
                let (plain, val) = {
                    let b = v.borrow();
                    (!b.recursive && !b.append, b.value.clone())
                };
                if plain || (val.is_empty() && !v.borrow().append) {
                    out.extend_from_slice(&val)
                } else {
                    let e = self.expand_var(&v);
                    out.extend_from_slice(&e)
                }
            }
        }
    }

    pub fn warn_undefined(&mut self, name: &[u8]) {
        if self.warn_on(W_UNDEF) && !crate::opts::DEFINED_AUTO.contains(&name) {
            let f = self.use_site();
            self.warn_emit(W_UNDEF, f.as_ref(), &[b"reference to undefined variable '", name, b"'"].concat())
        }
    }

    /// Fully expanded value of a variable.
    pub fn expand_var(&mut self, v: &VarRef) -> Bytes {
        let (rec, app, val, floc) = {
            let b = v.borrow();
            (b.recursive, b.append, b.value.clone(), b.floc.clone())
        };
        if !rec && !app {
            return val.to_vec();
        }
        if v.borrow().expanding {
            let mut b = v.borrow_mut();
            if b.exp_count == 0 {
                let name = b.name.clone();
                drop(b);
                if self.env_recursion > 0 {
                    // exporting to $(shell): fall back to the inherited value
                    return self.orig_env.iter().find(|(k, _)| k[..] == name[..]).map(|e| e.1.clone()).unwrap_or_default();
                }
                self.fatal_here([b"Recursive variable '", &name[..], b"' references itself (eventually)"].concat())
            }
            b.exp_count -= 1;
        }
        let saved = self.var_floc.clone();
        if floc.is_some() {
            self.var_floc = floc
        }
        let was = std::mem::replace(&mut v.borrow_mut().expanding, true);
        let r = if app { self.expand_append(v) } else { self.expand(&val) };
        v.borrow_mut().expanding = was;
        self.var_floc = saved;
        r
    }

    /// Target-specific `+=`: outer value, a space, then ours.
    fn expand_append(&mut self, v: &VarRef) -> Bytes {
        let name = v.borrow().name.clone();
        let mut node = Some(self.scope.clone());
        let mut parent = false;
        let mut found = false;
        let mut parts: Vec<(Bytes, Origin)> = Vec::new();
        while let Some(n) = node {
            let e = n.set.borrow().get(&name).cloned();
            if let Some(e) = e {
                let skip = parent && e.borrow().private;
                if Rc::ptr_eq(&e, v) {
                    found = true
                }
                if found && !skip {
                    let (rec, app, val, org) = {
                        let b = e.borrow();
                        (b.recursive, b.append, b.value.clone(), b.origin)
                    };
                    if org == Origin::Override {
                        // plain appends can't add to an overridden value
                        parts.retain(|p| p.1 >= org)
                    }
                    parts.push((if rec { self.expand(&val) } else { val.to_vec() }, org));
                    if !app {
                        break;
                    }
                }
            }
            parent |= n.next_is_parent;
            node = n.next.clone();
        }
        let mut out = Vec::new();
        for (p, _) in parts.iter().rev().filter(|p| !p.0.is_empty()) {
            if !out.is_empty() {
                out.push(b' ')
            }
            out.extend_from_slice(p)
        }
        out
    }

    // ---- functions ----------------------------------------------------------------------

    fn try_function(&mut self, out: &mut Bytes, t: &[u8], beg: usize, open: u8, close: u8) -> Option<usize> {
        let rest = &t[beg..];
        let n = rest.iter().position(|c| !(c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.' | b'+')))?;
        let any_name = if self.ext_funcs.is_empty() { n } else { rest.iter().position(|c| space(*c))? };
        let name = &rest[..any_name.max(n)];
        if name.is_empty() || !rest.get(name.len()).is_some_and(|c| space(*c)) {
            return None;
        }
        let (fname, min, max, exp): (Bytes, usize, usize, bool);
        let mut ext = None;
        if let Some(b) = builtin(name) {
            (fname, min, max, exp) = (b.0.to_vec(), b.1, b.2, b.3);
        } else if let Some(e) = self.ext_funcs.get(name) {
            (fname, min, max, exp) = (name.to_vec(), e.min, e.max, e.expand);
            ext = Some(e.func);
        } else if let Some(b) = crate::ext::funcs::lookup(name) {
            (fname, min, max, exp) = (b.0.to_vec(), b.1, b.2, true);
        } else {
            return None;
        }
        let mut p = beg + name.len();
        while p < t.len() && space(t[p]) {
            p += 1
        }
        let start = p;
        let mut depth = 0;
        let mut args: Vec<(usize, usize)> = Vec::new();
        let mut a = start;
        let end = loop {
            if p >= t.len() {
                let m = [&b"unterminated call to function '"[..], &fname, b"': missing '", &[close], b"'"].concat();
                self.fatal_here(m)
            }
            let c = t[p];
            if c == open {
                depth += 1
            } else if c == close {
                if depth == 0 {
                    break p;
                }
                depth -= 1
            } else if c == b',' && depth == 0 && (max == 0 || args.len() + 1 < max) {
                args.push((a, p));
                a = p + 1;
            }
            p += 1;
        };
        args.push((a, end));
        let argv: Vec<Bytes> = args
            .iter()
            .map(|&(x, y)| if exp { self.expand(&t[x..y]) } else { t[x..y].to_vec() })
            .collect();
        let argv = if args.len() == 1 && start == end && min == 0 { vec![Vec::new()] } else { argv };
        self.invoke(out, &fname, min, argv, ext);
        Some(end + 1)
    }

    fn invoke(
        &mut self,
        out: &mut Bytes,
        name: &[u8],
        min: usize,
        args: Vec<Bytes>,
        ext: Option<crate::load::CFunc>,
    ) {
        if args.len() < min {
            self.fatal_here(
                [format!("insufficient number of arguments ({}) to function '", args.len()).as_bytes(), name, b"'"].concat(),
            )
        }
        if let Some(f) = ext {
            return self.call_ext(out, name, args, f);
        }
        self.run_func(out, name, args)
    }

    fn number(&mut self, a: &[u8], msg: &str, func: &str) -> i64 {
        let t = trim(a);
        if t.is_empty() {
            self.fatal_here(format!("{msg} to '{func}' function: empty value"))
        }
        let digits = t.strip_prefix(b"-").or(t.strip_prefix(b"+")).unwrap_or(t);
        if digits.is_empty() || !digits.iter().all(|c| c.is_ascii_digit()) {
            let m = [format!("{msg} to '{func}' function: '").as_bytes(), a, b"'"].concat();
            self.fatal_here(m)
        }
        match std::str::from_utf8(t).unwrap().parse::<i64>() {
            Ok(n) => n,
            Err(_) => {
                let m = [format!("{msg} to '{func}' function: '").as_bytes(), a, b"' out of range"].concat();
                self.fatal_here(m)
            }
        }
    }

    fn run_func(&mut self, out: &mut Bytes, name: &[u8], a: Vec<Bytes>) {
        let st = out.len();
        match name {
            b"subst" => subst(out, &a[2], &a[0], &a[1]),
            b"patsubst" => patsubst(out, &a[2], &Pat::new(&a[0]), &Pat::new(&a[1])),
            b"strip" => words(&a[0]).for_each(|w| push_word(out, st, w)),
            b"findstring" => {
                if find(&a[1], &a[0]).is_some() {
                    out.extend_from_slice(&a[0])
                }
            }
            b"filter" | b"filter-out" => {
                let keep = name == b"filter";
                let mut lit: Set<Bytes> = Default::default();
                let mut pats = Vec::new();
                for p in words(&a[0]) {
                    let p = Pat::new(p);
                    if p.pct.is_some() {
                        pats.push(p)
                    } else {
                        lit.insert(p.text);
                    }
                }
                for w in words(&a[1]) {
                    if (lit.contains(w) || pats.iter().any(|p| p.matches(w).is_some())) == keep {
                        push_word(out, st, w)
                    }
                }
            }
            b"sort" => {
                let mut v: Vec<&[u8]> = words(&a[0]).collect();
                v.sort_unstable();
                v.dedup();
                v.into_iter().for_each(|w| push_word(out, st, w))
            }
            b"word" => {
                let n = self.number(&a[0], "invalid first argument", "word");
                if n <= 0 {
                    self.fatal_here("first argument to 'word' function must be greater than 0")
                }
                if let Some(w) = words(&a[1]).nth(n as usize - 1) {
                    out.extend_from_slice(w)
                }
            }
            b"wordlist" => {
                let i = self.number(&a[0], "invalid first argument", "wordlist");
                if i < 1 {
                    let m = [b"invalid first argument to 'wordlist' function: '", &a[0][..], b"'"].concat();
                    self.fatal_here(m)
                }
                let j = self.number(&a[1], "invalid second argument", "wordlist");
                if j < 0 {
                    let m = [b"invalid second argument to 'wordlist' function: '", &a[1][..], b"'"].concat();
                    self.fatal_here(m)
                }
                if j >= i {
                    // slice the original text so inner whitespace is preserved
                    let t = &a[2];
                    let (mut k, mut from, mut to) = (0i64, None, 0);
                    let mut p = 0;
                    while p < t.len() {
                        while p < t.len() && space(t[p]) {
                            p += 1
                        }
                        if p >= t.len() {
                            break;
                        }
                        let b = p;
                        while p < t.len() && !space(t[p]) {
                            p += 1
                        }
                        k += 1;
                        if k == i {
                            from = Some(b)
                        }
                        if k <= j {
                            to = p
                        } else {
                            break;
                        }
                    }
                    if let Some(f) = from {
                        out.extend_from_slice(&t[f..to])
                    }
                }
            }
            b"words" => out.extend_from_slice(words(&a[0]).count().to_string().as_bytes()),
            b"firstword" => out.extend_from_slice(words(&a[0]).next().unwrap_or(b"")),
            b"lastword" => out.extend_from_slice(words(&a[0]).last().unwrap_or(b"")),
            b"dir" => words(&a[0]).for_each(|w| push_word(out, st, dirname(w))),
            b"notdir" => {
                let mut first = true;
                for w in words(&a[0]) {
                    let b = basename(w);
                    if !b.is_empty() {
                        if !first {
                            out.push(b' ')
                        }
                        first = false;
                        out.extend_from_slice(b)
                    }
                }
            }
            b"suffix" => {
                for w in words(&a[0]) {
                    let b = basename(w);
                    if let Some(i) = b.iter().rposition(|&c| c == b'.') {
                        push_word(out, st, &b[i..])
                    }
                }
            }
            b"basename" => {
                for w in words(&a[0]) {
                    let d = w.len() - basename(w).len();
                    let e = w[d..].iter().rposition(|&c| c == b'.').map(|i| d + i).unwrap_or(w.len());
                    push_word(out, st, &w[..e])
                }
            }
            b"addsuffix" => words(&a[1]).for_each(|w| push_word(out, st, &[w, &a[0]].concat())),
            b"addprefix" => words(&a[1]).for_each(|w| push_word(out, st, &[&a[0], w].concat())),
            b"join" => {
                let (mut x, mut y) = (words(&a[0]), words(&a[1]));
                loop {
                    let (p, q) = (x.next(), y.next());
                    if p.is_none() && q.is_none() {
                        break;
                    }
                    push_word(out, st, &[p.unwrap_or(b""), q.unwrap_or(b"")].concat())
                }
            }
            b"wildcard" => {
                for w in words(&a[0]) {
                    let w = tilde(w);
                    for g in self.wildcard(&w) {
                        push_word(out, st, &g)
                    }
                }
            }
            b"realpath" => {
                for w in words(&a[0]) {
                    if let Ok(p) = std::fs::canonicalize(path(w)) {
                        push_word(out, st, &os_bytes(p.as_os_str()))
                    }
                }
            }
            b"abspath" => {
                for w in words(&a[0]) {
                    if let Some(p) = abspath(w) {
                        push_word(out, st, &p)
                    }
                }
            }
            b"if" => {
                let c = self.expand(trim(&a[0]));
                if !c.is_empty() {
                    self.expand_into(out, &a[1])
                } else if let Some(e) = a.get(2) {
                    self.expand_into(out, e)
                }
            }
            b"or" => {
                for x in &a {
                    let v = self.expand(trim(x));
                    if !v.is_empty() {
                        out.extend_from_slice(&v);
                        return;
                    }
                }
            }
            b"and" => {
                let mut last = Vec::new();
                for x in &a {
                    last = self.expand(trim(x));
                    if last.is_empty() {
                        return;
                    }
                }
                out.extend_from_slice(&last)
            }
            b"intcmp" => self.intcmp(out, &a),
            b"foreach" => {
                let var = self.expand(&a[0]);
                let list = self.expand(&a[1]);
                let var = trim(&var).to_vec();
                let old = self.push_scope();
                let set = self.scope.set.clone();
                let mut first = true;
                for w in words(&list) {
                    self.define_in(&set, &var, w, Origin::Automatic, false, None);
                    if !first {
                        out.push(b' ')
                    }
                    first = false;
                    self.expand_into(out, &a[2]);
                }
                self.scope = old;
            }
            b"let" => {
                let vars = self.expand(&a[0]);
                let list = self.expand(&a[1]);
                let old = self.push_scope();
                let set = self.scope.set.clone();
                let names: Vec<&[u8]> = words(&vars).collect();
                let mut rest: &[u8] = &list;
                for (i, n) in names.iter().enumerate() {
                    rest = ltrim(rest);
                    let val = if i + 1 == names.len() {
                        rest
                    } else {
                        let e = rest.iter().position(|c| space(*c)).unwrap_or(rest.len());
                        let w = &rest[..e];
                        rest = &rest[e..];
                        w
                    };
                    self.define_in(&set, n, val, Origin::Automatic, false, None);
                }
                self.expand_into(out, &a[2]);
                self.scope = old;
            }
            b"call" => self.call(out, a),
            b"value" => {
                if let Some(v) = self.lookup(&a[0]) {
                    out.extend_from_slice(&v.borrow().value)
                }
            }
            b"origin" => out.extend_from_slice(match self.lookup(&a[0]).map(|v| v.borrow().origin) {
                None => b"undefined",
                Some(Origin::Default) => b"default",
                Some(Origin::Env) => b"environment",
                Some(Origin::File) => b"file",
                Some(Origin::EnvOverride) => b"environment override",
                Some(Origin::Command) => b"command line",
                Some(Origin::Override) => b"override",
                Some(Origin::Automatic) => b"automatic",
            }),
            b"flavor" => out.extend_from_slice(match self.lookup(&a[0]).map(|v| v.borrow().recursive) {
                None => b"undefined",
                Some(true) => b"recursive",
                Some(false) => b"simple",
            }),
            b"eval" => {
                let f = self.use_site();
                self.eval_text(&a[0], f);
            }
            b"shell" => {
                let r = self.shell(&a[0], true);
                out.extend_from_slice(&r)
            }
            b"error" => {
                let f = self.use_site();
                self.fatal(f.as_ref(), &a[0])
            }
            b"warning" => {
                let f = self.use_site();
                self.err(f.as_ref(), &a[0])
            }
            b"info" => {
                let m = [&a[0][..], b"\n"].concat();
                self.sout(&m)
            }
            b"file" => self.func_file(out, &a),
            _ => crate::ext::funcs::run(self, out, name, a),
        }
    }

    fn intcmp(&mut self, out: &mut Bytes, a: &[Bytes]) {
        fn parse(b: &[u8]) -> Option<(bool, &[u8])> {
            let (neg, d) = match b.first()? {
                b'-' => (true, &b[1..]),
                b'+' => (false, &b[1..]),
                _ => (false, b),
            };
            if d.is_empty() || !d.iter().all(|c| c.is_ascii_digit()) {
                return None;
            }
            let z = d.iter().position(|&c| c != b'0').unwrap_or(d.len());
            Some((neg && z < d.len(), &d[z..]))
        }
        let l = self.expand(trim(&a[0]));
        let r = self.expand(trim(&a[1]));
        let mut nums = Vec::new();
        for (v, which) in [(&l, "first"), (&r, "second")] {
            match parse(trim(v)) {
                Some(n) => nums.push(n),
                None => {
                    let m = if trim(v).is_empty() {
                        format!("non-numeric {which} argument to 'intcmp' function: empty value").into_bytes()
                    } else {
                        [format!("non-numeric {which} argument to 'intcmp' function: '").as_bytes(), v, b"'"].concat()
                    };
                    self.fatal_here(m)
                }
            }
        }
        use std::cmp::Ordering::*;
        let mag = nums[0].1.len().cmp(&nums[1].1.len()).then(nums[0].1.cmp(nums[1].1));
        let ord = match (nums[0].0, nums[1].0) {
            (false, true) => Greater,
            (true, false) => Less,
            (false, false) => mag,
            (true, true) => mag.reverse(),
        };
        if a.len() == 2 {
            if ord == Equal {
                out.extend_from_slice(nums[0].0.then_some(&b"-"[..]).unwrap_or(b""));
                out.extend_from_slice(if nums[0].1.is_empty() { b"0" } else { nums[0].1 })
            }
            return;
        }
        let pick = match ord {
            Less => 2,
            Equal => 3,
            Greater => 4.min(a.len() - 1).max(3),
        };
        if let Some(x) = a.get(pick) {
            self.expand_into(out, x)
        }
    }

    fn call(&mut self, out: &mut Bytes, a: Vec<Bytes>) {
        let name = trim(&a[0]).to_vec();
        if name.is_empty() {
            return;
        }
        // a user's own `uniq` or `reverse` wins over the extension of the same name
        let ext = if self.lookup(&name).is_some() { None } else { crate::ext::funcs::lookup(&name) };
        let known = builtin(&name).map(|b| (b.1, b.3)).or_else(|| ext.map(|b| (b.1, true)));
        if let Some((min, exp)) = known {
            // arguments were already expanded; functions that expand lazily will do so again
            let args = a[1..].to_vec();
            let max = builtin(&name).map(|b| b.2).or_else(|| crate::ext::funcs::lookup(&name).map(|b| b.2)).unwrap();
            let args = if max > 0 && args.len() > max {
                let mut v = args[..max - 1].to_vec();
                v.push(join(&args[max - 1..].iter().map(|x| s(x)).collect::<Vec<_>>(), b','));
                v
            } else {
                args
            };
            let _ = exp;
            let args = if args.is_empty() && min == 0 { vec![Vec::new()] } else { args };
            return self.invoke(out, &name, min, args, None);
        }
        if let Some(e) = self.ext_funcs.get(&name[..]) {
            let (min, f) = (e.min, e.func);
            return self.invoke(out, &name, min, a[1..].to_vec(), Some(f));
        }
        let v = match self.lookup(&name) {
            Some(v) => v,
            None => {
                self.warn_undefined(&name);
                return;
            }
        };
        if v.borrow().value.is_empty() {
            return;
        }
        let old = self.push_scope();
        let set = self.scope.set.clone();
        let n = a.len();
        for (i, x) in a.iter().enumerate() {
            let x = if i == 0 { &name } else { x };
            self.define_in(&set, i.to_string().as_bytes(), x, Origin::Automatic, false, None);
        }
        // hide the outer call's extra arguments
        for i in n..self.call_depth {
            self.define_in(&set, i.to_string().as_bytes(), b"", Origin::Automatic, false, None);
        }
        let saved = std::mem::replace(&mut self.call_depth, n);
        let prev = std::mem::replace(&mut v.borrow_mut().exp_count, u32::MAX);
        let r = self.expand_var(&v);
        v.borrow_mut().exp_count = prev;
        out.extend_from_slice(&r);
        self.call_depth = saved;
        self.scope = old;
    }

    fn func_file(&mut self, out: &mut Bytes, a: &[Bytes]) {
        let f = trim(&a[0]);
        let (op, rest) = if let Some(r) = f.strip_prefix(b">>") {
            (2, r)
        } else if let Some(r) = f.strip_prefix(b">") {
            (1, r)
        } else if let Some(r) = f.strip_prefix(b"<") {
            (0, r)
        } else {
            self.fatal_here([b"file: invalid file operation: ", f].concat())
        };
        let name = ltrim(rest);
        if name.is_empty() {
            self.fatal_here("file: missing filename")
        }
        use std::io::Write;
        if op == 0 {
            if a.len() > 1 {
                self.fatal_here("file: too many arguments")
            }
            match std::fs::read(path(name)) {
                Ok(b) => {
                    out.extend_from_slice(b.strip_suffix(b"\n").unwrap_or(&b));
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => {
                    let m = [b"open: ", name, b": ", strerror(e.raw_os_error().unwrap_or(0)).as_bytes()].concat();
                    self.fatal_here(m)
                }
            }
            return;
        }
        let mut oo = std::fs::OpenOptions::new();
        oo.create(true).write(true);
        if op == 2 {
            oo.append(true);
        } else {
            oo.truncate(true);
        }
        let r = oo.open(path(name)).and_then(|mut fh| {
            if let Some(t) = a.get(1) {
                fh.write_all(t)?;
                if t.last() != Some(&b'\n') {
                    fh.write_all(b"\n")?
                }
            }
            Ok(())
        });
        self.cmd_generation += 1;
        if let Err(e) = r {
            let m = [b"open: ", name, b": ", strerror(e.raw_os_error().unwrap_or(0)).as_bytes()].concat();
            self.fatal_here(m)
        }
    }

    pub fn wildcard(&mut self, w: &[u8]) -> Vec<Bytes> {
        if !has_glob(w) && !w.contains(&b'\\') {
            let c = cstr(w);
            let ok = unsafe {
                let mut st: libc::stat = std::mem::zeroed();
                libc::lstat(c.as_ptr(), &mut st) == 0
            };
            return if ok { vec![w.to_vec()] } else { vec![] };
        }
        glob(w).unwrap_or_default()
    }

    /// Run a command for `$(shell)` / `!=`, returning its newline-folded output.
    pub fn shell(&mut self, cmd: &[u8], func: bool) -> Bytes {
        let (mut o, status) = self.run_capture(cmd);
        self.set_global(b".SHELLSTATUS", status.to_string().as_bytes(), Origin::Override, false);
        while o.last() == Some(&b'\n') {
            o.pop();
            if o.last() == Some(&b'\r') {
                o.pop();
            }
            // `!=` drops a single newline, $(shell) all of them
            if !func {
                break;
            }
        }
        for c in o.iter_mut() {
            if *c == b'\n' {
                *c = b' '
            }
        }
        self.cmd_generation += 1;
        o
    }
}

#[allow(unused)]
fn _keep(_: fn(&Scope, &[u8]) -> Option<VarRef>) {}
#[allow(unused)]
const _: () = {
    let _ = lookup_in;
};

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn table_is_sorted() {
        assert!(FUNCS.windows(2).all(|w| w[0].0 < w[1].0));
    }
    #[test]
    fn patsubst_basic() {
        let mut o = Vec::new();
        patsubst(&mut o, b"a.c  b.c x.o", &Pat::new(b"%.c"), &Pat::new(b"%.o"));
        assert_eq!(o, b"a.o b.o x.o");
    }
    #[test]
    fn abspath_normalises() {
        assert_eq!(abspath(b"/a/./b//../c").unwrap(), b"/a/c");
        assert_eq!(abspath(b"/..").unwrap(), b"/");
    }
}
