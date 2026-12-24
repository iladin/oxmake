//! Makefile reader: logical lines, directives, conditionals, rules.
use crate::state::*;
use crate::util::*;
use std::rc::Rc;

pub struct Cond {
    /// 0 = active branch, 1 = not yet satisfied, 2 = a branch was already taken
    state: u8,
    seen_else: bool,
}

/// Assignment operator found in a line.
pub struct Assign<'a> {
    pub name: &'a [u8],
    pub value: &'a [u8],
    pub flavor: Flavor,
    pub conditional: bool,
}

#[derive(Default)]
struct VarMod<'a> {
    text: &'a [u8],
    define: bool,
    undefine: bool,
    overr: bool,
    private: bool,
    export: Option<bool>,
}

/// Everything known about the rule whose recipe is still being collected.
struct Pending {
    targets: Vec<Bytes>,
    grouped: bool,
    group: Option<Str>,
    double: bool,
    pattern: Option<Pat>,
    deps: Option<Bytes>,
    floc: Floc,
    cmds_floc: Floc,
    cmds: Option<Bytes>,
    prefix: u8,
    doc: Option<Str>,
}

fn first_word(b: &[u8]) -> (&[u8], &[u8]) {
    let e = b.iter().position(|c| space(*c)).unwrap_or(b.len());
    (&b[..e], ltrim(&b[e..]))
}

/// Recognise `NAME op VALUE`.
pub fn parse_assign(p: &[u8]) -> Option<Assign<'_>> {
    let p = ltrim(p);
    let mut i = 0;
    let mut name_end = None;
    while i < p.len() {
        let c = p[i];
        if c == b'#' {
            return None;
        }
        if c == b'$' {
            if name_end.is_some() {
                return None;
            }
            i = skip_ref(p, i);
            continue;
        }
        if space(c) {
            name_end.get_or_insert(i);
            i += 1;
            continue;
        }
        let r = &p[i..];
        let (cond, r2) = if c == b'?' { (true, &r[1..]) } else { (false, r) };
        let op: Option<(Flavor, usize)> = if r2.starts_with(b":::=") {
            Some((Flavor::Expand, 4))
        } else if r2.starts_with(b"::=") {
            Some((Flavor::Simple, 3))
        } else if r2.starts_with(b":=") {
            Some((Flavor::Simple, 2))
        } else if r2.starts_with(b"+=") {
            Some((Flavor::Append, 2))
        } else if r2.starts_with(b"!=") {
            Some((Flavor::Shell, 2))
        } else if r2.starts_with(b"=") {
            Some((Flavor::Recursive, 1))
        } else {
            None
        };
        if let Some((flavor, n)) = op {
            let e = name_end.unwrap_or(i);
            return Some(Assign {
                name: &p[..e],
                value: ltrim(&p[i + cond as usize + n..]),
                flavor,
                conditional: cond,
            });
        }
        if c == b':' || name_end.is_some() {
            return None;
        }
        i += 1
    }
    None
}

fn parse_modifiers(line: &[u8], target: bool) -> Option<VarMod<'_>> {
    let mut m = VarMod::default();
    let mut p = ltrim(line);
    if p.is_empty() {
        return None;
    }
    loop {
        if parse_assign(p).is_some() {
            m.text = p;
            return Some(m);
        }
        let (w, rest) = first_word(p);
        match w {
            b"export" => m.export = Some(true),
            b"unexport" => m.export = Some(false),
            b"override" => m.overr = true,
            b"private" => m.private = true,
            b"define" if !target => {
                m.define = true;
                m.text = rest;
                return Some(m);
            }
            b"undefine" if !target => {
                m.undefine = true;
                m.text = rest;
                return Some(m);
            }
            _ => return None,
        }
        if rest.is_empty() {
            return None;
        }
        p = rest;
    }
}

/// Cut a comment: an unquoted `#` outside any variable reference.
pub fn strip_comment(b: &mut Bytes) {
    if !b.contains(&b'#') {
        return;
    }
    if let Some(i) = find_unquote(b, 0, true, |c| c == b'#') {
        b.truncate(i)
    }
}

/// Splits input into logical lines.
struct Lines<'a> {
    d: &'a [u8],
    p: usize,
    line: usize,
    next: usize,
}
impl<'a> Lines<'a> {
    fn next(&mut self) -> Option<Bytes> {
        if self.p >= self.d.len() {
            return None;
        }
        self.line = self.next;
        let mut out: Bytes = Vec::new();
        loop {
            let nl = self.d[self.p..].iter().position(|&c| c == b'\n').map(|i| self.p + i);
            let end = nl.unwrap_or(self.d.len());
            let mut l = &self.d[self.p..end];
            if nl.is_some() {
                l = l.strip_suffix(b"\r").unwrap_or(l)
            }
            out.extend_from_slice(l);
            self.p = end + 1;
            self.next += 1;
            let bs = l.iter().rev().take_while(|&&c| c == b'\\').count();
            if bs % 2 == 0 {
                return Some(out);
            }
            out.push(b'\n');
            if nl.is_none() || self.p >= self.d.len() {
                return Some(out);
            }
        }
    }
}

impl Make {
    /// Join backslash-newlines the way non-recipe text requires.
    pub fn collapse(&self, l: &[u8]) -> Bytes {
        if !l.contains(&b'\n') {
            return l.to_vec();
        }
        let mut out: Bytes = Vec::with_capacity(l.len());
        let mut i = 0;
        while i < l.len() {
            if l[i] != b'\n' {
                out.push(l[i]);
                i += 1;
                continue;
            }
            let n = out.iter().rev().take_while(|&&c| c == b'\\').count();
            out.truncate(out.len() - n);
            out.extend(std::iter::repeat(b'\\').take(n / 2));
            i += 1;
            if n % 2 == 0 {
                out.push(b'\n');
                continue;
            }
            while i < l.len() && blank(l[i]) {
                i += 1
            }
            // `$\<newline>` joins with nothing at all
            let d = out.iter().rev().take_while(|&&c| c == b'$').count();
            if d % 2 == 1 {
                out.pop();
                if !self.posix && d == 1 {
                    while out.last().is_some_and(|c| blank(*c)) {
                        out.pop();
                    }
                }
                continue;
            }
            if !self.posix {
                while out.last().is_some_and(|c| blank(*c)) {
                    out.pop();
                }
            }
            out.push(b' ')
        }
        out
    }

    pub fn eval_text(&mut self, t: &[u8], floc: Option<Floc>) {
        let saved = self.reading.clone();
        let ex = self.expanding_floc.take();
        let vf = self.var_floc.take();
        self.eval(t, floc);
        self.reading = saved;
        self.expanding_floc = ex;
        self.var_floc = vf;
    }

    fn set_line(&mut self, base: &Option<Floc>, line: usize) {
        self.reading = base.as_ref().map(|b| Floc { file: b.file.clone(), line });
    }

    pub fn eval(&mut self, data: &[u8], base: Option<Floc>) {
        let start = base.as_ref().map(|b| b.line).unwrap_or(1);
        let mut ls = Lines { d: data, p: 0, line: start, next: start };
        let saved_cond = std::mem::take(&mut self.cond);
        let mut pend: Option<Pending> = None;
        let mut no_targets = false;
        let mut ignored_define = 0usize;
        let mut doc: Vec<Bytes> = Vec::new();
        let fallback = Floc { file: s(b""), line: 0 };
        while let Some(line) = ls.next() {
            let lno = ls.line;
            self.set_line(&base, lno);
            self.check_signal();
            let recipe = line.first() == Some(&self.recipe_prefix);
            if recipe {
                if no_targets {
                    continue;
                }
                if let Some(p) = &mut pend {
                    if self.ignoring() {
                        continue;
                    }
                    let text = &line[1..];
                    if p.cmds.is_none() {
                        p.cmds_floc = self.reading.clone().unwrap_or(fallback.clone());
                        p.prefix = self.recipe_prefix;
                        p.cmds = Some(Vec::new())
                    }
                    let c = p.cmds.as_mut().unwrap();
                    // keep line numbers of later recipe lines right across blank/comment lines
                    c.extend_from_slice(text);
                    c.push(b'\n');
                    continue;
                }
            }
            if self.feat.want_docs && line.starts_with(b"#") {
                if let Some(g) = line.strip_prefix(b"##@") {
                    self.feat.group = Some(s(trim(g))).filter(|g| !g.is_empty());
                    doc.clear()
                } else if let Some(d) = line.strip_prefix(b"##") {
                    doc.push(trim(d).to_vec())
                }
                continue;
            }
            let mut c = self.collapse(&line);
            let trailing_doc = if self.feat.want_docs { find(&c, b"##").map(|i| s(trim(&c[i + 2..]))) } else { None };
            strip_comment(&mut c);
            let p: Bytes = ltrim(&c).to_vec();
            if p.is_empty() {
                if line.iter().all(|c| space(*c)) {
                    doc.clear()
                }
                continue;
            }
            if ignored_define > 0 {
                let (w, _) = first_word(&p);
                if w == b"define" {
                    ignored_define += 1
                } else if w == b"endef" {
                    ignored_define -= 1
                }
                continue;
            }
            if let Some(m) = parse_modifiers(&p, false) {
                if self.ignoring() {
                    if m.define {
                        ignored_define = 1
                    }
                    continue;
                }
                self.flush(&mut pend);
                no_targets = false;
                doc.clear();
                self.set_line(&base, lno);
                let origin = if m.overr { Origin::Override } else { Origin::File };
                if m.undefine {
                    let name = self.expand(m.text);
                    let name = trim(&name);
                    if name.is_empty() {
                        self.fatal_here("empty variable name")
                    }
                    self.undefine(name, origin, None);
                    continue;
                }
                let floc = self.reading.clone();
                let v = if m.define {
                    let r = self.read_define(m.text, origin, &mut ls);
                    self.set_line(&base, lno);
                    r
                } else {
                    let a = parse_assign(m.text).unwrap();
                    let name = self.expand(a.name);
                    let name = trim(&name).to_vec();
                    if name.is_empty() {
                        self.fatal_here("empty variable name")
                    }
                    self.assign(&name, a.value, origin, a.flavor, a.conditional, None, floc)
                        .or_else(|| self.lookup_global(&name))
                };
                if let Some(v) = v {
                    let mut b = v.borrow_mut();
                    if m.private {
                        b.private = true
                    }
                    if let Some(e) = m.export {
                        b.export = if e { Export::Yes } else { Export::No }
                    }
                }
                continue;
            }
            let (w, rest) = first_word(&p);
            if !recipe && self.conditional(w, rest) {
                continue;
            }
            if self.ignoring() {
                continue;
            }
            match w {
                b"export" | b"unexport" => {
                    // a rule for a target called "export" is not a directive
                    if !rest.starts_with(b":") {
                        self.flush(&mut pend);
                        self.set_line(&base, lno);
                        no_targets = false;
                        let on = w == b"export";
                        if rest.is_empty() {
                            self.export_all = on
                        } else {
                            let names = self.expand(rest);
                            for n in words(&names) {
                                let v = match self.lookup_global(n) {
                                    Some(v) => v,
                                    None => self.set_global(n, b"", Origin::File, false),
                                };
                                v.borrow_mut().export = if on { Export::Yes } else { Export::No };
                            }
                        }
                        continue;
                    }
                }
                b"vpath" if !rest.starts_with(b":") => {
                    self.flush(&mut pend);
                    self.set_line(&base, lno);
                    no_targets = false;
                    let e = self.expand(rest);
                    self.vpath_directive(&e);
                    continue;
                }
                b"include" | b"-include" | b"sinclude" if !rest.starts_with(b":") => {
                    self.flush(&mut pend);
                    self.set_line(&base, lno);
                    no_targets = false;
                    let e = self.expand(rest);
                    let floc = self.reading.clone();
                    let names = self.parse_names(&e, true);
                    for n in names {
                        self.read_makefile(&n, w != b"include", floc.clone(), true);
                        self.set_line(&base, lno);
                    }
                    continue;
                }
                b"load" | b"-load" if !names_a_rule(rest) => {
                    self.flush(&mut pend);
                    self.set_line(&base, lno);
                    no_targets = false;
                    let e = self.expand(rest);
                    let floc = self.reading.clone();
                    let names = self.parse_names(&e, true);
                    for n in names {
                        self.load_object(&n, floc.clone(), w == b"-load");
                    }
                    continue;
                }
                b"dotenv" | b"-dotenv" if !rest.starts_with(b":") && !rest.is_empty() => {
                    self.flush(&mut pend);
                    self.set_line(&base, lno);
                    let e = self.expand(rest);
                    for n in words(&e) {
                        self.dotenv(n, w == b"-dotenv")
                    }
                    continue;
                }
                _ => {}
            }
            if recipe {
                self.fatal_here("recipe commences before first target")
            }
            self.flush(&mut pend);
            self.set_line(&base, lno);
            no_targets = false;
            let d = trailing_doc.or_else(|| (!doc.is_empty()).then(|| s(&doc.join(&b' '))));
            doc.clear();
            match self.rule_line(&line, &c, d) {
                RuleLine::Rule(p) => pend = Some(*p),
                RuleLine::NoTargets => no_targets = true,
                RuleLine::Done => {}
            }
        }
        if !self.cond.is_empty() {
            self.fatal_here("missing 'endif'")
        }
        self.flush(&mut pend);
        self.cond = saved_cond;
    }

    fn ignoring(&self) -> bool {
        self.cond.iter().any(|c| c.state != 0)
    }

    // ---- define -------------------------------------------------------------------------

    fn read_define(&mut self, text: &[u8], origin: Origin, ls: &mut Lines) -> Option<VarRef> {
        let start = self.reading.clone();
        let (name, flavor, cond) = match parse_assign(text) {
            Some(a) => {
                if !a.value.is_empty() {
                    let f = self.reading.clone();
                    self.err(f.as_ref(), "extraneous text after 'define' directive")
                }
                (a.name, a.flavor, a.conditional)
            }
            None => (rtrim(text), Flavor::Recursive, false),
        };
        let name = self.expand(name);
        let name = trim(&name).to_vec();
        if name.is_empty() {
            self.fatal_here("empty variable name")
        }
        let mut body: Bytes = Vec::new();
        let mut depth = 1;
        loop {
            let l = match ls.next() {
                Some(l) => l,
                None => self.fatal(start.as_ref(), "missing 'endef', unterminated 'define'"),
            };
            if l.first() != Some(&self.recipe_prefix) {
                let mut c = self.collapse(&l);
                let (w, _) = first_word(ltrim(&c));
                if w == b"define" {
                    depth += 1
                } else if w == b"endef" || w.starts_with(b"endef#") {
                    depth -= 1;
                    if depth == 0 {
                        strip_comment(&mut c);
                        let (_, rest) = first_word(ltrim(&c));
                        if !rest.is_empty() {
                            let f = start.as_ref().map(|f| Floc { file: f.file.clone(), line: ls.line });
                            self.err(f.as_ref(), "extraneous text after 'endef' directive")
                        }
                        break;
                    }
                }
            }
            body.extend_from_slice(&self.collapse(&l));
            body.push(b'\n')
        }
        body.pop();
        if flavor == Flavor::Append {
            // `define X +=` joins with a newline rather than a space
            if let Some(v) = self.lookup_global(&name) {
                if !v.borrow().value.is_empty() && v.borrow().origin <= origin {
                    let add = if v.borrow().recursive { body } else { self.expand(&body) };
                    let mut b = v.borrow_mut();
                    b.value = s(&[&b.value[..], b"\n", &add].concat());
                    drop(b);
                    return Some(v);
                }
            }
        }
        self.assign(&name, &body, origin, flavor, cond, None, start)
    }

    // ---- conditionals -------------------------------------------------------------------

    /// Handles a conditional directive; false when the line isn't one.
    fn conditional(&mut self, w: &[u8], rest: &[u8]) -> bool {
        match w {
            b"endif" => {
                if !rest.is_empty() {
                    self.extraneous("endif")
                }
                if self.cond.pop().is_none() {
                    self.fatal_here("extraneous 'endif'")
                }
                true
            }
            b"else" => {
                let outer = self.cond.len().saturating_sub(1);
                let outer_ign = self.cond[..outer].iter().any(|c| c.state != 0);
                let c = match self.cond.last_mut() {
                    Some(c) => c,
                    None => self.fatal_here("extraneous 'else'"),
                };
                if c.seen_else {
                    self.fatal_here("only one 'else' per conditional")
                }
                c.state = match c.state {
                    0 => 2,
                    1 => 0,
                    x => x,
                };
                if rest.is_empty() {
                    c.seen_else = true;
                    return true;
                }
                let st = c.state;
                let (w2, r2) = first_word(rest);
                if !matches!(w2, b"ifdef" | b"ifndef" | b"ifeq" | b"ifneq") {
                    self.cond.last_mut().unwrap().seen_else = true;
                    self.extraneous("else");
                    return true;
                }
                if st == 0 && !outer_ign {
                    let t = self.test_cond(w2, r2);
                    self.cond.last_mut().unwrap().state = if t { 0 } else { 1 }
                } else if st == 0 {
                    self.cond.last_mut().unwrap().state = 1
                }
                true
            }
            b"ifdef" | b"ifndef" | b"ifeq" | b"ifneq" => {
                let st = if self.ignoring() {
                    1
                } else if self.test_cond(w, rest) {
                    0
                } else {
                    1
                };
                self.cond.push(Cond { state: st, seen_else: false });
                true
            }
            _ => false,
        }
    }

    fn extraneous(&mut self, d: &str) {
        let f = self.reading.clone();
        self.err(f.as_ref(), format!("extraneous text after '{d}' directive"))
    }

    fn test_cond(&mut self, w: &[u8], a: &[u8]) -> bool {
        const BAD: &str = "invalid syntax in conditional";
        if w == b"ifdef" || w == b"ifndef" {
            let v = self.expand(a);
            let v = trim(&v);
            if v.is_empty() || v.iter().any(|c| space(*c)) {
                self.fatal_here(BAD)
            }
            let def = self.lookup(v).is_some_and(|v| !v.borrow().value.is_empty());
            return def == (w == b"ifdef");
        }
        let Some(&t) = a.first() else { self.fatal_here(BAD) };
        let (l, r, tail): (&[u8], &[u8], &[u8]);
        if t == b'(' {
            let mut i = 1;
            while i < a.len() && a[i] != b',' {
                i = if a[i] == b'$' { skip_ref(a, i) } else { i + 1 }
            }
            if i >= a.len() {
                self.fatal_here(BAD)
            }
            l = rtrim(&a[1..i]);
            let q = &a[i + 1..];
            let mut d = 0;
            let mut j = 0;
            loop {
                match q.get(j) {
                    None => self.fatal_here(BAD),
                    Some(b'(') => d += 1,
                    Some(b')') if d == 0 => break,
                    Some(b')') => d -= 1,
                    _ => {}
                }
                j += 1
            }
            r = ltrim(&q[..j]);
            tail = &q[j + 1..];
        } else if t == b'"' || t == b'\'' {
            let Some(e) = a[1..].iter().position(|&c| c == t) else { self.fatal_here(BAD) };
            l = &a[1..1 + e];
            let q = ltrim(&a[e + 2..]);
            let Some(&t2) = q.first() else { self.fatal_here(BAD) };
            if t2 != b'"' && t2 != b'\'' {
                self.fatal_here(BAD)
            }
            let Some(e) = q[1..].iter().position(|&c| c == t2) else { self.fatal_here(BAD) };
            r = &q[1..1 + e];
            tail = &q[e + 2..];
        } else {
            self.fatal_here(BAD)
        }
        if !trim(tail).is_empty() {
            self.extraneous(&lossy(w))
        }
        let x = self.expand(l);
        let y = self.expand(r);
        (x == y) == (w == b"ifeq")
    }

    // ---- rules --------------------------------------------------------------------------

    fn rule_line(&mut self, raw: &[u8], clean: &[u8], doc: Option<Str>) -> RuleLine {
        let floc = self.reading.clone().unwrap_or(Floc { file: s(b""), line: 0 });
        // Split off an inline recipe. Work on the raw line: `#` and continuations inside the
        // recipe belong to the shell.
        let mut head = raw.to_vec();
        let mut cmd: Option<Bytes> = None;
        let split = if raw.contains(&b';') || raw.contains(&b'#') {
            find_unquote(&mut head, 0, true, |c| c == b';' || c == b'#')
        } else {
            None
        };
        if let Some(i) = split {
            if head[i] == b';' {
                cmd = Some(head[i + 1..].to_vec())
            }
            head.truncate(i)
        }
        let head = self.collapse(&head);
        // find the separator, textually first and then in the expansion;
        // an even run of backslashes leaves the colon active
        let raw_colon = |b: &[u8]| -> Option<usize> {
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'$' {
                    i = skip_ref(b, i);
                    continue;
                }
                if b[i] == b':' {
                    let n = b[..i].iter().rev().take_while(|&&c| c == b'\\').count();
                    if n % 2 == 0 {
                        return Some(i);
                    }
                }
                i += 1
            }
            None
        };
        let rc = raw_colon(&head);
        let mut tgt = self.expand(&head[..rc.unwrap_or(head.len())]);
        let mut extra: Bytes = Vec::new();
        let found = find_unquote(&mut tgt, 0, false, |c| c == b':');
        let mut from_expansion = false;
        if let Some(i) = found {
            extra = tgt[i + 1..].to_vec();
            tgt.truncate(i);
            from_expansion = true;
        } else if rc.is_none() {
            if trim(&tgt).is_empty() {
                return RuleLine::Done;
            }
            let l = ltrim(raw);
            let m = if self.recipe_prefix == b'\t' && raw.starts_with(b"        ") {
                "missing separator (did you mean TAB instead of 8 spaces?)"
            } else if l.starts_with(b"ifeq") || l.starts_with(b"ifneq") {
                "missing separator (ifeq/ifneq must be followed by whitespace)"
            } else {
                "missing separator"
            };
            self.fatal_here(m)
        }
        let after = |src: &[u8]| -> Bytes {
            // text following the separator, with already-expanded parts protected
            let tail = match raw_colon(src) {
                Some(i) if from_expansion => &src[i..],
                Some(i) => &src[i + 1..],
                None => &b""[..],
            };
            let mut v: Bytes = Vec::new();
            for &c in &extra {
                if c == b'$' {
                    v.push(b'$')
                }
                v.push(c)
            }
            v.extend_from_slice(tail);
            v
        };
        let mut rest = after(&head);
        let mut full = after(clean);
        let mut grouped = false;
        let t = rtrim(&tgt);
        if t.last() == Some(&b'&') {
            grouped = true;
            tgt = t[..t.len() - 1].to_vec();
        }
        if trim(&tgt).is_empty() {
            return RuleLine::NoTargets;
        }
        let mut double = false;
        if rest.first() == Some(&b':') {
            double = true;
            rest.remove(0);
            if !full.is_empty() {
                full.remove(0);
            }
        }
        let targets = self.parse_names(&tgt, true);
        if targets.is_empty() {
            return RuleLine::NoTargets;
        }
        if let Some(m) = parse_modifiers(&full, true) {
            self.target_var(&targets, m);
            return RuleLine::Done;
        }
        let mut deps = self.expand(&rest);
        if cmd.is_none() && deps.contains(&b';') {
            if let Some(i) = find_unquote(&mut deps, 0, true, |c| c == b';') {
                cmd = Some(deps[i + 1..].to_vec());
                deps.truncate(i);
            }
        }
        let mut pattern = None;
        let colon = if deps.contains(&b':') { find_unquote(&mut deps, 0, self.second_expansion, |c| c == b':') } else { None };
        if let Some(i) = colon {
            let p = deps[..i].to_vec();
            deps = deps[i + 1..].to_vec();
            let ps = self.parse_names(&p, false);
            match ps.len() {
                0 => self.fatal_here("missing target pattern"),
                1 => {}
                _ => self.fatal_here("multiple target patterns"),
            }
            let pat = Pat::new(&ps[0]);
            if pat.pct.is_none() {
                self.fatal_here("target pattern contains no '%'")
            }
            pattern = Some(pat);
        }
        if self.second_expansion && find(&deps, b"\\:").is_some() {
            // quoted colons inside references were skipped above
            let mut t = Vec::new();
            crate::expand::subst(&mut t, &deps, b"\\:", b":");
            deps = t
        }
        // `=` may be quoted in prerequisites to keep them from looking like assignments
        let deps = unquote_eq(deps);
        self.note_special(&targets);
        for t in &targets {
            if pattern.is_some() || Pat::new(t).pct.is_none() {
                let n = Pat::new(t).text;
                self.consider_default_goal(&n)
            }
        }
        let has_deps = !trim(&deps).is_empty();
        let inline = cmd.map(|c| {
            let mut v = ltrim(&c).to_vec();
            v.push(b'\n');
            v
        });
        RuleLine::Rule(Box::new(Pending {
            targets,
            grouped,
            group: self.feat.group.clone(),
            double,
            pattern,
            deps: has_deps.then_some(deps),
            cmds_floc: floc.clone(),
            floc,
            cmds: inline,
            prefix: self.recipe_prefix,
            doc,
        }))
    }

    /// Special targets that change how the following lines are parsed.
    fn note_special(&mut self, targets: &[Bytes]) {
        for t in targets {
            match &t[..] {
                b".POSIX" => {
                    self.posix = true;
                    self.set_global(b".SHELLFLAGS", b"-ec", Origin::Default, false);
                    for (n, v) in [
                        (&b"CC"[..], &b"c99"[..]),
                        (b"CFLAGS", b"-O1"),
                        (b"FC", b"fort77"),
                        (b"FFLAGS", b"-O1"),
                        (b"SCCSGETFLAGS", b"-s"),
                        (b"ARFLAGS", b"-rv"),
                    ] {
                        self.set_global(n, v, Origin::Default, false);
                    }
                }
                b".SECONDEXPANSION" => self.second_expansion = true,
                b".ONESHELL" => self.one_shell = true,
                _ => {}
            }
        }
    }

    fn target_var(&mut self, targets: &[Bytes], m: VarMod) {
        let a = parse_assign(m.text).unwrap();
        let floc = self.reading.clone();
        let origin = if m.overr { Origin::Override } else { Origin::File };
        let export = match m.export {
            Some(true) => Export::Yes,
            Some(false) => Export::No,
            None => Export::Default,
        };
        for t in targets {
            let pat = Pat::new(t);
            if pat.pct.is_some() {
                let name = self.expand(a.name);
                let name = trim(&name).to_vec();
                if name.is_empty() {
                    self.fatal_here("empty variable name")
                }
                let value = if a.flavor == Flavor::Simple { self.expand(a.value) } else { a.value.to_vec() };
                if crate::ext::is_ext_var(&name) {
                    self.feat.vars_used = true
                }
                self.patvars.push(PatVar {
                    pat,
                    name: s(&name),
                    value: s(&value),
                    floc: floc.clone(),
                    origin,
                    flavor: a.flavor,
                    conditional: a.conditional,
                    private: m.private,
                    export,
                });
                continue;
            }
            let f = self.enter(t);
            let f = self.files[f].dc_head.unwrap_or(f);
            let sc = self.init_scope(f, true);
            let set = self.file_vars(f);
            let saved = std::mem::replace(&mut self.scope, sc);
            let name = self.expand(a.name);
            let name = trim(&name).to_vec();
            if name.is_empty() {
                self.fatal_here("empty variable name")
            }
            let v = self.assign(&name, a.value, origin, a.flavor, a.conditional, Some(&set), floc.clone());
            self.scope = saved;
            if let Some(v) = v {
                {
                    let mut b = v.borrow_mut();
                    b.per_target = true;
                    if m.private {
                        b.private = true
                    }
                    if export != Export::Default {
                        b.export = export
                    }
                }
                self.yield_to_command_line(&name, &v);
            }
        }
    }

    /// Command-line (and `-e`) settings beat non-`override` target-specific ones.
    pub fn yield_to_command_line(&mut self, name: &[u8], v: &VarRef) {
        if v.borrow().origin == Origin::Override {
            return;
        }
        if let Some(g) = self.lookup_global(name) {
            let g = g.borrow();
            if matches!(g.origin, Origin::EnvOverride | Origin::Command) {
                let mut b = v.borrow_mut();
                b.value = g.value.clone();
                b.origin = g.origin;
                b.recursive = g.recursive;
                b.append = false;
            }
        }
    }

    fn flush(&mut self, p: &mut Option<Pending>) {
        if let Some(p) = p.take() {
            self.reading = Some(p.floc.clone()).filter(|f| !f.file.is_empty());
            self.record(p)
        }
    }

    fn record(&mut self, p: Pending) {
        if self.snapped && p.deps.is_some() {
            self.fatal_here("prerequisites cannot be defined in recipes")
        }
        let cmds = p.cmds.map(|text| {
            Rc::new(Cmds {
                floc: (!p.cmds_floc.file.is_empty()).then_some(p.cmds_floc.clone()),
                text,
                prefix: p.prefix,
                lines: Default::default(),
            })
        });
        // an entirely blank recipe on a bare rule is "no recipe"; after `;` it is an empty one
        if p.grouped && cmds.is_none() {
            self.fatal_here("grouped targets must provide a recipe")
        }
        let implicit = p.pattern.is_none() && Pat::new(&p.targets[0]).pct.is_some();
        if implicit {
            return self.record_implicit(p.targets, p.double, p.deps, cmds);
        }
        if p.deps.is_some() && p.targets.iter().any(|t| t == b".WAIT") {
            self.feat.target_lines.insert(s(b".WAIT"), p.floc.clone());
        }
        let mut made: Vec<FileId> = Vec::new();
        for t in &p.targets {
            let tp = Pat::new(t);
            if tp.pct.is_some() && p.pattern.is_none() {
                self.fatal_here("mixed implicit and normal rules")
            }
            let name = if p.pattern.is_some() || tp.pct.is_none() { &tp.text } else { t };
            let f;
            if !p.double {
                f = self.enter(name);
                if !self.files[f].dc.is_empty() {
                    self.fatal_here([b"target file '", &name[..], b"' has both : and :: entries"].concat())
                }
                if let (Some(new), Some(old)) = (&cmds, &self.files[f].cmds) {
                    if Rc::ptr_eq(new, old) {
                        let fl = self.reading.clone();
                        self.err(
                            fl.as_ref(),
                            [b"target '", &name[..], b"' given more than once in the same rule"].concat(),
                        )
                    } else if self.files[f].is_target && !self.files[f].builtin {
                        let old = old.floc.clone();
                        let new = new.floc.clone();
                        self.err(new.as_ref(), [b"warning: overriding recipe for target '", &name[..], b"'"].concat());
                        self.err(old.as_ref(), [b"warning: ignoring old recipe for target '", &name[..], b"'"].concat());
                    }
                }
                if &name[..] == b".DEFAULT" && cmds.is_some() {
                    self.files[f].deps.clear()
                }
            } else {
                let head = self.enter(name);
                if self.files[head].is_target && self.files[head].dc.is_empty() {
                    self.fatal_here([b"target file '", &name[..], b"' has both : and :: entries"].concat())
                }
                if self.files[head].dc.is_empty() {
                    f = head;
                    self.files[head].dc_head = Some(head);
                } else {
                    f = self.files.len();
                    let nm = s(name);
                    self.files.push(File { name: nm.clone(), hname: nm, dc_head: Some(head), ..Default::default() });
                }
                self.files[head].dc.push(f);
            }
            made.push(f);
            if p.doc.is_some() {
                self.files[f].doc = p.doc.clone();
                self.files[f].group = p.group.clone()
            }
            self.files[f].is_target = true;
            self.files[f].builtin = false;
            self.files[f].grouped |= p.grouped;
            // stems for static pattern rules
            let mut stem = None;
            if let Some(pat) = &p.pattern {
                match pat.matches(name) {
                    Some(st) => {
                        stem = Some(s(st));
                    }
                    None => {
                        let fl = self.reading.clone();
                        self.err(
                            fl.as_ref(),
                            [b"target '", &name[..], b"' doesn't match the target pattern"].concat(),
                        )
                    }
                }
            }
            let mut deps = Vec::new();
            if let Some(d) = &p.deps {
                if self.second_expansion && d.contains(&b'$') {
                    let text = if stem.is_some() { star_stem(d) } else { d.clone() };
                    let mut dep = Dep::new(s(&text));
                    dep.second = Some(stem.clone());
                    deps.push(dep);
                } else {
                    let d2;
                    let d = match (&stem, &p.pattern) {
                        (Some(st), _) => {
                            d2 = subst_stem_words(d, st);
                            &d2
                        }
                        (None, Some(_)) => {
                            d2 = Vec::new();
                            &d2
                        }
                        _ => d,
                    };
                    deps = self.parse_deps(d);
                }
            }
            for d in &mut deps {
                if d.second.is_none() {
                    d.file = Some(self.enter_name(&d.name));
                }
            }
            let fr = &mut self.files[f];
            if cmds.is_some() {
                // the rule with the recipe contributes `$<`, so its prerequisites come first
                fr.cmds = cmds.clone();
                if let Some(st) = stem {
                    fr.stem = Some(st)
                }
                deps.append(&mut fr.deps);
                fr.deps = deps;
            } else {
                if stem.is_some() {
                    fr.stem = stem
                }
                fr.deps.append(&mut deps);
            }
            if &name[..] == b".SUFFIXES" && p.deps.is_none() {
                self.files[f].deps.clear();
                self.set_global(b"SUFFIXES", b"", Origin::Default, false);
            }
        }
        if p.grouped && made.len() > 1 {
            for (i, &f) in made.iter().enumerate() {
                let others: Vec<FileId> = made.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, x)| *x).collect();
                self.files[f].also_make = others
            }
        }
    }

    /// The first ordinary target becomes the default goal.
    fn consider_default_goal(&mut self, name: &[u8]) {
        let cur = self.lookup_global(b".DEFAULT_GOAL").map(|v| v.borrow().value.is_empty()).unwrap_or(true);
        if !cur {
            return;
        }
        if name.first() == Some(&b'.') && !name.contains(&b'/') {
            return;
        }
        if self.is_suffix_rule_name(name) {
            return;
        }
        self.set_global(b".DEFAULT_GOAL", name, Origin::File, false);
    }

    fn record_implicit(&mut self, targets: Vec<Bytes>, double: bool, deps: Option<Bytes>, cmds: Option<Rc<Cmds>>) {
        let mut pats = Vec::new();
        for t in &targets {
            let p = Pat::new(t);
            if p.pct.is_none() {
                self.fatal_here("mixed implicit and normal rules")
            }
            pats.push(p)
        }
        let deps = match deps {
            None => vec![],
            Some(d) if self.second_expansion && d.contains(&b'$') => {
                let mut dep = Dep::new(s(&d));
                dep.second = Some(None);
                vec![dep]
            }
            Some(d) => self.parse_deps(&d),
        };
        self.add_pattern_rule(pats, targets.iter().map(|t| s(t)).collect(), deps, cmds, double, true);
    }

    // ---- name lists ---------------------------------------------------------------------

    /// Prerequisites, with `|` and `.WAIT` markers applied.
    pub fn parse_deps(&mut self, t: &[u8]) -> Vec<Dep> {
        let mut out = Vec::new();
        let mut it = t.splitn(2, |&c| c == b'|');
        let (a, b) = (it.next().unwrap_or(b""), it.next());
        let mut wait = false;
        for (part, oo) in [(Some(a), false), (b, true)] {
            let Some(part) = part else { continue };
            for n in self.parse_names(part, true) {
                if &n[..] == b".WAIT" {
                    wait = true;
                    continue;
                }
                let mut d = Dep::new(s(&n));
                d.order_only = oo;
                d.wait = std::mem::take(&mut wait);
                out.push(d)
            }
        }
        out
    }

    /// Split a file list: backslash-quoted spaces, `./` stripping, `~`, archives and globs.
    pub fn parse_names(&mut self, t: &[u8], do_glob: bool) -> Vec<Bytes> {
        if !t.iter().any(|c| matches!(c, b'\\' | b'(' | b'~' | b'*' | b'?' | b'[')) {
            // ordinary names, as in long generated dependency lists
            let mut out = Vec::new();
            for mut n in words(t) {
                while n.len() > 2 && n.starts_with(b"./") {
                    n = &n[2..];
                    while n.first() == Some(&b'/') {
                        n = &n[1..]
                    }
                }
                out.push(if n.is_empty() { b"./".to_vec() } else { n.to_vec() })
            }
            return out;
        }
        let mut raw: Vec<Bytes> = Vec::new();
        let mut i = 0;
        while i < t.len() {
            if space(t[i]) {
                i += 1;
                continue;
            }
            let mut w: Bytes = Vec::new();
            while i < t.len() && !space(t[i]) {
                if t[i] == b'\\' {
                    let mut n = 0;
                    while i < t.len() && t[i] == b'\\' {
                        n += 1;
                        i += 1
                    }
                    if i < t.len() && blank(t[i]) {
                        w.extend(std::iter::repeat(b'\\').take(n / 2));
                        if n % 2 == 1 {
                            w.push(t[i]);
                            i += 1
                        } else {
                            break;
                        }
                    } else {
                        w.extend(std::iter::repeat(b'\\').take(n))
                    }
                    continue;
                }
                w.push(t[i]);
                i += 1
            }
            raw.push(w)
        }
        // archive members: lib(a b) spans words
        let mut names: Vec<Bytes> = Vec::new();
        let mut it = raw.into_iter().peekable();
        while let Some(w) = it.next() {
            let open = w.iter().position(|&c| c == b'(');
            match open {
                Some(o) if o > 0 && w.first() != Some(&b'(') && !w.starts_with(b"$") => {
                    let lib = w[..o].to_vec();
                    let mut mem: Vec<Bytes> = Vec::new();
                    let mut cur = w[o + 1..].to_vec();
                    let mut consumed = vec![w.clone()];
                    let mut closed = false;
                    loop {
                        if cur.last() == Some(&b')') {
                            cur.pop();
                            closed = true;
                        }
                        if !cur.is_empty() {
                            mem.push(std::mem::take(&mut cur))
                        }
                        if closed {
                            break;
                        }
                        match it.next() {
                            Some(n) => {
                                consumed.push(n.clone());
                                cur = n
                            }
                            None => break,
                        }
                    }
                    if closed {
                        for m in mem {
                            if has_glob(&m) && do_glob {
                                let found = crate::archive::glob_members(&lib, &m);
                                if !found.is_empty() {
                                    names.extend(found.into_iter().map(|f| [&lib[..], b"(", &f, b")"].concat()));
                                    continue;
                                }
                            }
                            names.push([&lib[..], b"(", &m, b")"].concat())
                        }
                    } else {
                        names.extend(consumed)
                    }
                }
                _ => names.push(w),
            }
        }
        let mut out = Vec::with_capacity(names.len());
        for n in names {
            let mut n: &[u8] = &n;
            // strip leading ./ (and the slashes after it)
            let orig = n;
            while n.len() > 2 && n.starts_with(b"./") {
                n = &n[2..];
                while n.first() == Some(&b'/') {
                    n = &n[1..]
                }
            }
            if n.is_empty() {
                n = b"./"
            }
            let _ = orig;
            let n = tilde(n);
            if do_glob && has_glob(&n) {
                if let Some(g) = glob(&n) {
                    out.extend(g);
                    continue;
                }
            }
            if do_glob && has_glob(&n) && n.contains(&b'\\') {
                // a quoted metacharacter that matched nothing names itself
                let mut u = Vec::new();
                let mut k = 0;
                while k < n.len() {
                    if n[k] == b'\\' && n.get(k + 1).is_some_and(|c| matches!(c, b'*' | b'?' | b'[' | b']')) {
                        k += 1
                    }
                    u.push(n[k]);
                    k += 1
                }
                out.push(u);
                continue;
            }
            out.push(n)
        }
        out
    }

    // ---- reading files ------------------------------------------------------------------

    /// Read one makefile, recording it for later remaking.
    pub fn read_makefile(&mut self, name: &[u8], dontcare: bool, floc: Option<Floc>, search: bool) -> bool {
        let name = tilde(name);
        let mut found = name.clone();
        let mut res = std::fs::read(path(&name));
        if let Err(e) = &res {
            if e.kind() == std::io::ErrorKind::NotFound && search && name.first() != Some(&b'/') {
                for d in self.include_dirs.clone() {
                    let p = [&d[..], b"/", &name].concat();
                    let r = std::fs::read(path(&p));
                    if matches!(&r, Err(e) if e.kind() == std::io::ErrorKind::NotFound) {
                        continue;
                    }
                    if r.is_ok() {
                        found = p;
                        res = r;
                    }
                    break;
                }
            }
        }
        // the file list drives makefile remaking, so failures are recorded rather than reported
        let shown: &[u8] = {
            let mut n: &[u8] = &found;
            while n.len() > 2 && n.starts_with(b"./") {
                n = &n[2..];
                while n.first() == Some(&b'/') {
                    n = &n[1..]
                }
            }
            n
        };
        let shown = shown.to_vec();
        let f = self.enter(&shown);
        let errno = match &res {
            Ok(_) => 0,
            Err(e) => e.raw_os_error().unwrap_or(libc::EIO),
        };
        if matches!(errno, libc::EMFILE | libc::ENFILE | libc::ENOMEM) {
            let m = [&found[..], b": ", strerror(errno).as_bytes()].concat();
            self.fatal(floc.as_ref(), m)
        }
        self.makefiles.push(MkFile { name: s(&shown), file: f, mtime: 0, dontcare, errno, floc: floc.clone() });
        let data = match res {
            Ok(d) => d,
            Err(_) => return false,
        };
        let v = self.lookup_global(b"MAKEFILE_LIST");
        let list = match v {
            Some(v) if !v.borrow().value.is_empty() => [&v.borrow().value[..], b" ", &found].concat(),
            _ => found.clone(),
        };
        self.set_global(b"MAKEFILE_LIST", &list, Origin::File, false);
        self.eval_depth += 1;
        if self.eval_depth > 200 {
            self.fatal(floc.as_ref(), [&found[..], b": include nesting too deep"].concat())
        }
        let saved = self.reading.take();
        let ex = self.expanding_floc.take();
        let vf = self.var_floc.take();
        let data = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&data);
        self.eval(data, Some(Floc { file: s(&name), line: 1 }));
        self.reading = saved;
        self.expanding_floc = ex;
        self.var_floc = vf;
        self.eval_depth -= 1;
        true
    }
}

/// `load: x` and `load &: x` define rules rather than loading anything.
fn names_a_rule(rest: &[u8]) -> bool {
    let (w, _) = first_word(rest);
    w.starts_with(b":") || w.starts_with(b"&:") || w.starts_with(b"|:")
}

enum RuleLine {
    Rule(Box<Pending>),
    NoTargets,
    Done,
}

fn unquote_eq(d: Bytes) -> Bytes {
    if !d.contains(&b'=') {
        return d;
    }
    let mut v = d;
    let mut p = 0;
    while let Some(i) = v[p..].iter().position(|&c| c == b'=').map(|i| i + p) {
        if i > 0 && v[i - 1] == b'\\' {
            v.remove(i - 1);
            p = i
        } else {
            p = i + 1
        }
    }
    v
}

/// Replace the first `%` of every word with the stem.
pub fn subst_stem_words(t: &[u8], stem: &[u8]) -> Bytes {
    let mut out = Vec::with_capacity(t.len());
    for part in t.split_inclusive(|c| space(*c) || *c == b'|') {
        let (w, tail) = match part.last() {
            Some(c) if space(*c) || *c == b'|' => (&part[..part.len() - 1], &part[part.len() - 1..]),
            _ => (part, &b""[..]),
        };
        let (txt, pos) = find_percent(w);
        match pos {
            Some(i) => {
                out.extend_from_slice(&txt[..i]);
                out.extend_from_slice(stem);
                out.extend_from_slice(&txt[i + 1..])
            }
            None => out.extend_from_slice(&txt),
        }
        out.extend_from_slice(tail)
    }
    out
}

/// For secondary expansion the first `%` of each word becomes `$*`.
pub fn star_stem(t: &[u8]) -> Bytes {
    subst_stem_words(t, b"$*")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn assignments() {
        let a = parse_assign(b"FOO ?:= bar baz").unwrap();
        assert_eq!((a.name, a.value, a.conditional), (&b"FOO"[..], &b"bar baz"[..], true));
        assert!(parse_assign(b"x y = z").is_none());
        assert!(parse_assign(b"a: b = c").is_none());
        assert_eq!(parse_assign(b"$(x y)=1").unwrap().name, b"$(x y)");
        assert_eq!(parse_assign(b"a+b+=1").unwrap().name, b"a+b");
    }
    #[test]
    fn stems() {
        assert_eq!(subst_stem_words(b"%1%2% x%|%", b"S"), b"S1%2% xS|S");
    }
}
