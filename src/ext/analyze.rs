//! Modes that read the makefile and report on it: --graph, --affected, --compile-commands, --lint.
use super::report::json_str;
use crate::job::shell_words;
use crate::state::*;
use crate::util::*;

const C_EXT: &[&[u8]] = &[b".c", b".cc", b".cpp", b".cxx", b".C", b".m", b".mm", b".S", b".cu"];

impl Make {
    /// Resolve a target's rule and prerequisites without building anything.
    fn settle(&mut self, f: FileId) -> FileId {
        let f = self.resolve(f);
        for e in if self.files[f].dc.is_empty() { vec![f] } else { self.files[f].dc.clone() } {
            let had = self.files[e].tried_implicit;
            self.prepare(e);
            self.try_implicit_once(e);
            if !had && self.files[e].cmds.is_none() {
                // sources generated during the build may make a rule applicable later
                self.files[e].tried_implicit = false
            }
        }
        f
    }
    pub fn edges(&self, f: FileId) -> Vec<(FileId, bool)> {
        let mut v: Vec<(FileId, bool)> = Vec::new();
        for e in if self.files[f].dc.is_empty() { vec![f] } else { self.files[f].dc.clone() } {
            for i in 0..self.files[e].deps.len() {
                let d = self.dep_file(e, i);
                if !v.iter().any(|x| x.0 == d) {
                    v.push((d, self.files[e].deps[i].order_only))
                }
            }
        }
        v
    }
    /// Everything the goals depend on, goals first.
    pub fn reachable(&mut self, goals: &[FileId]) -> Vec<FileId> {
        let mut seen: Set<FileId> = Default::default();
        let mut out = Vec::new();
        let mut stack: Vec<FileId> = goals.iter().rev().copied().collect();
        while let Some(f) = stack.pop() {
            let f = self.settle(f);
            if seen.insert(f) {
                out.push(f);
                stack.extend(self.edges(f).into_iter().rev().map(|e| e.0))
            }
        }
        out
    }
}

// ---- --graph ----------------------------------------------------------------------------

pub fn graph(m: &mut Make, goals: &[FileId]) {
    let all = m.reachable(goals);
    let id: Map<FileId, usize> = all.iter().enumerate().map(|(i, f)| (*f, i)).collect();
    let mut o = String::new();
    let kind = m.o.graph.clone().unwrap();
    let name = |m: &Make, f: FileId| lossy(&m.files[f].name).into_owned();
    match kind.as_str() {
        "dot" => {
            o.push_str("digraph make {\n  rankdir=LR;\n  node [shape=box, fontname=\"monospace\"];\n");
            for f in &all {
                let x = &m.files[*f];
                let style = if x.phony {
                    " [shape=ellipse, style=dashed]"
                } else if x.cmds.is_none() {
                    " [style=filled, fillcolor=gray90]"
                } else {
                    ""
                };
                o.push_str(&format!("  {}{style};\n", dot_str(&name(m, *f))))
            }
            for f in &all {
                for (d, oo) in m.edges(*f) {
                    let st = if oo { " [style=dotted]" } else { "" };
                    o.push_str(&format!("  {} -> {}{st};\n", dot_str(&name(m, *f)), dot_str(&name(m, d))))
                }
            }
            o.push_str("}\n")
        }
        "mermaid" => {
            o.push_str("flowchart LR\n");
            for f in &all {
                let n = name(m, *f).replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;");
                let (a, b) = if m.files[*f].phony { ("([", "])") } else { ("[", "]") };
                o.push_str(&format!("  n{}{a}\"{n}\"{b}\n", id[f]))
            }
            for f in &all {
                for (d, oo) in m.edges(*f) {
                    o.push_str(&format!("  n{} {} n{}\n", id[f], if oo { "-.->" } else { "-->" }, id[&d]))
                }
            }
        }
        "json" => {
            o.push_str("{\"goals\":[");
            o.push_str(&goals.iter().map(|g| json_str(&m.files[*g].name)).collect::<Vec<_>>().join(","));
            o.push_str("],\"targets\":[");
            for (i, f) in all.iter().enumerate() {
                let e = m.edges(*f);
                let l = |oo: bool| {
                    e.iter().filter(|x| x.1 == oo).map(|x| json_str(&m.files[x.0].name)).collect::<Vec<_>>().join(",")
                };
                let x = &m.files[*f];
                o.push_str(&format!(
                    "{}\n{{\"name\":{},\"phony\":{},\"recipe\":{},\"deps\":[{}],\"order_only\":[{}]}}",
                    if i > 0 { "," } else { "" },
                    json_str(&x.name),
                    x.phony,
                    x.cmds.is_some() || x.dc.iter().any(|e| m.files[*e].cmds.is_some()),
                    l(false),
                    l(true)
                ))
            }
            o.push_str("\n]}\n")
        }
        k => m.fatal(None, format!("unknown graph format '{k}' (use dot, mermaid or json)")),
    }
    m.sout(o.as_bytes())
}
fn dot_str(n: &str) -> String {
    format!("\"{}\"", n.replace('\\', "\\\\").replace('"', "\\\""))
}

// ---- --affected -------------------------------------------------------------------------

/// One spelling per file: `refs/../strbuf.h`, `./strbuf.h` and `$PWD/strbuf.h` all become `strbuf.h`.
/// Compilers write the first kind into depfiles, `git diff` prints the last.
fn one_spelling(n: &[u8], cwd: &[u8]) -> Bytes {
    let abs = n.starts_with(b"/");
    let mut parts: Vec<&[u8]> = Vec::new();
    for p in n.split(|c| *c == b'/') {
        match p {
            b"" | b"." => {}
            b".." if parts.last().is_some_and(|l| *l != b"..") => {
                parts.pop();
            }
            b".." if abs => {}
            _ => parts.push(p),
        }
    }
    let j = parts.join(&b'/');
    if !abs {
        return j;
    }
    match j.strip_prefix(cwd.strip_prefix(b"/").unwrap_or(cwd)).and_then(|r| r.strip_prefix(b"/")) {
        Some(r) => r.to_vec(),
        None => [b"/", &j[..]].concat(),
    }
}

/// Everything reachable from `roots` that depends on one of the files `names`, including the files themselves.
fn dependents(m: &mut Make, roots: &[FileId], names: Vec<Bytes>, note: bool) -> Vec<FileId> {
    let all = m.reachable(roots);
    let mut back: Map<FileId, Vec<FileId>> = Default::default();
    for f in &all {
        for (d, oo) in m.edges(*f) {
            // order-only prerequisites never make anything stale
            if !oo {
                back.entry(d).or_default().push(*f)
            }
        }
    }
    let cwd = std::env::current_dir().map(|p| std::os::unix::ffi::OsStringExt::into_vec(p.into_os_string())).unwrap_or_default();
    let mut same: Map<Bytes, Vec<FileId>> = Default::default();
    for f in &all {
        same.entry(one_spelling(&m.files[*f].name, &cwd)).or_default().push(*f)
    }
    let mut hit: Set<FileId> = Default::default();
    let mut stack: Vec<FileId> = Vec::new();
    for n in names {
        match same.get(&one_spelling(&n, &cwd)) {
            Some(f) => stack.extend(f),
            None if m.makefiles.iter().any(|k| k.name[..] == n[..]) => {
                // a makefile change can affect anything
                stack.extend(all.iter().filter(|f| m.files[**f].cmds.is_some()))
            }
            None if !note => {}
            None => m.err(None, [b"note: nothing depends on '", &n[..], b"'"].concat()),
        }
    }
    while let Some(f) = stack.pop() {
        if hit.insert(f) {
            stack.extend(back.get(&f).into_iter().flatten().copied());
            stack.extend(same.get(&one_spelling(&m.files[f].name, &cwd)).into_iter().flatten().copied())
        }
    }
    all.into_iter().filter(|f| hit.contains(f)).collect()
}

/// `--changed[=REF]`: narrow the goals to what git says was touched. False when nothing was.
pub fn only_changed(m: &mut Make, goals: &mut Vec<Goal>) -> bool {
    let r = m.o.val("changed").unwrap_or("").to_string();
    if r.starts_with('-') {
        m.fatal(None, format!("--changed: invalid revision '{r}'"))
    }
    let git = |a: &[&str]| -> Result<Vec<u8>, String> {
        let o = std::process::Command::new("git").args(a).stdin(std::process::Stdio::null()).output().map_err(|e| e.to_string())?;
        if o.status.success() { Ok(o.stdout) } else { Err(lossy(trim(&o.stderr)).lines().next().unwrap_or("git failed").to_string()) }
    };
    // compare with where this branch left REF, not with REF's newer commits
    let base = if r.is_empty() { Ok("HEAD".to_string()) } else { git(&["merge-base", &r, "HEAD"]).map(|b| lossy(trim(&b)).into_owned()) };
    let list = base.and_then(|b| {
        let mut v = git(&["diff", "--name-only", "--relative", "-z", &b, "--"])?;
        v.extend(git(&["ls-files", "--others", "--exclude-standard", "-z"])?);
        Ok(v)
    });
    let names: Vec<Bytes> = match list {
        Ok(l) => l.split(|c| *c == 0).filter(|n| !n.is_empty()).map(|n| n.to_vec()).collect(),
        Err(e) => m.fatal(None, format!("--changed: {e}")),
    };
    let g: Vec<FileId> = goals.iter().map(|g| m.resolve(g.file)).collect();
    let v: Vec<FileId> = dependents(m, &g, names, false).into_iter().filter(|f| m.files[*f].cmds.is_some()).collect();
    if v.is_empty() {
        m.say("nothing affected by the changes");
        return false;
    }
    *goals = v.into_iter().map(|f| Goal { file: f, changed: false, done: false, wait: false, makefile: None }).collect();
    true
}

pub fn affected(m: &mut Make, goals: &[FileId]) {
    let mut names: Vec<Bytes> = Vec::new();
    for a in m.o.affected.clone() {
        if a == "-" {
            // for `git diff --name-only | oxmake --affected=-`
            let mut t = Vec::new();
            let _ = std::io::Read::read_to_end(&mut std::io::stdin(), &mut t);
            names.extend(t.split(|c| *c == b'\n').map(trim).filter(|l| !l.is_empty()).map(|l| l.to_vec()))
        } else {
            names.push(a.into_bytes())
        }
    }
    let mut roots = super::list::plain_targets(m);
    roots.extend_from_slice(goals);
    let v = dependents(m, &roots, names, true);
    let mut o = Vec::new();
    for f in &v {
        if m.files[*f].cmds.is_some() || m.files[*f].is_target {
            o.extend_from_slice(&m.files[*f].name);
            o.push(b'\n')
        }
    }
    m.sout(&o)
}

// ---- --compile-commands -----------------------------------------------------------------

pub fn compdb(m: &mut Make, goals: &[FileId]) {
    let out = m.o.compdb.clone().unwrap();
    let cwd = getcwd().unwrap_or_default();
    let mut items = Vec::new();
    for f in m.reachable(goals) {
        let Some(c) = m.files[f].cmds.clone() else { continue };
        let srcs: Vec<Bytes> = m
            .edges(f)
            .into_iter()
            .map(|d| m.files[d.0].name.to_vec())
            .filter(|n| C_EXT.iter().any(|e| n.ends_with(e)))
            .collect();
        if srcs.is_empty() {
            continue;
        }
        m.in_file_scope(Some(f), |m| m.set_automatic(f, false));
        for (l, _, _) in m.expand_recipe(f, &c) {
            for seg in segments(&l) {
                let w = shell_words(&seg);
                if !w.iter().any(|x| x == b"-c") {
                    continue;
                }
                for sname in srcs.iter().filter(|n| w.contains(n)) {
                    // leading VAR=value words aren't part of the compiler's argv
                    let skip = w.iter().take_while(|x| x.contains(&b'=') && !x.starts_with(b"-")).count();
                    let args = w[skip..].iter().map(|x| json_str(x)).collect::<Vec<_>>().join(", ");
                    let obj = w.iter().position(|x| x == b"-o").and_then(|i| w.get(i + 1)).map(|x| x.to_vec());
                    items.push(format!(
                        "  {{\n    \"directory\": {},\n    \"arguments\": [{args}],\n    \"file\": {},\n    \"output\": {}\n  }}",
                        json_str(&cwd),
                        json_str(sname),
                        json_str(&obj.unwrap_or(m.files[f].name.to_vec()))
                    ))
                }
            }
        }
    }
    let n = items.len();
    let t = if n == 0 { "[]\n".into() } else { format!("[\n{}\n]\n", items.join(",\n")) };
    if out == "-" {
        return m.sout(t.as_bytes());
    }
    if let Err(e) = std::fs::write(&out, t) {
        m.fatal(None, format!("{out}: {}", strerror(e.raw_os_error().unwrap_or(0))))
    }
    m.say(format!("wrote {n} compile commands to {out}"))
}
/// Split a command line at unquoted `;`, `&` and `|`.
fn segments(l: &[u8]) -> Vec<Bytes> {
    let mut out = vec![Vec::new()];
    let mut q = 0u8;
    let mut i = 0;
    while i < l.len() {
        let c = l[i];
        if c == b'\\' && q != b'\'' && i + 1 < l.len() {
            if l[i + 1] != b'\n' {
                out.last_mut().unwrap().extend_from_slice(&l[i..i + 2])
            }
            i += 2;
            continue;
        }
        if q != 0 {
            if c == q {
                q = 0
            }
        } else if c == b'"' || c == b'\'' {
            q = c
        } else if matches!(c, b';' | b'&' | b'|' | b'\n') {
            out.push(Vec::new());
            i += 1;
            continue;
        }
        out.last_mut().unwrap().push(c);
        i += 1
    }
    out
}

// ---- --lint -----------------------------------------------------------------------------

/// Conventionally user-supplied, so an unset one is not a mistake.
const CONVENTIONAL: &[&str] = &[
    "CFLAGS", "CXXFLAGS", "CPPFLAGS", "LDFLAGS", "LDLIBS", "LOADLIBES", "ASFLAGS", "TARGET_ARCH", "TARGET_MACH", "DESTDIR",
    "PREFIX", "V", "Q", "VERBOSE", "DEBUG", "MAKEFLAGS", "MFLAGS", "MAKEOVERRIDES", "MAKECMDGOALS", "MAKE_RESTARTS",
    "MAKE_TERMOUT", "MAKE_TERMERR", "MAKEFILE_LIST", "VPATH", "GPATH", ".SHELLSTATUS", "NO_COLOR", "CI",
];

struct Issue {
    at: Option<Floc>,
    rule: &'static str,
    text: String,
}

/// Plain variable names referenced in unexpanded text. `locals` collects foreach/let names.
fn refs(t: &[u8], out: &mut Vec<Bytes>, locals: &mut Set<Bytes>) {
    let mut i = 0;
    while i < t.len() {
        if t[i] != b'$' {
            i += 1;
            continue;
        }
        if t.get(i + 1) == Some(&b'$') {
            i += 2;
            continue;
        }
        let e = skip_ref(t, i);
        if matches!(t.get(i + 1), Some(b'(' | b'{')) && e > i + 2 {
            let b = &t[i + 2..e - 1];
            let n = b.iter().position(|c| !(c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b'-'))).unwrap_or(b.len());
            if n == b.len() || b[n] == b':' {
                out.push(b[..n].to_vec())
            } else if matches!(&b[..n], b"foreach" | b"let") {
                let a = ltrim(&b[n..]);
                let c = a.iter().position(|c| *c == b',').unwrap_or(0);
                locals.extend(words(&a[..c]).map(|w| w.to_vec()))
            }
            refs(b, out, locals)
        }
        i = e
    }
}

pub fn lint(m: &mut Make) -> usize {
    let mut found: Vec<Issue> = Vec::new();
    // ---- variables: gather every piece of unexpanded text with its location ----
    let mut texts: Vec<(Option<Floc>, Bytes)> = Vec::new();
    let mut defined: Set<Bytes> = CONVENTIONAL.iter().map(|x| x.as_bytes().to_vec()).collect();
    let mut shelly: Vec<(Bytes, Option<Floc>)> = Vec::new();
    for v in m.global.borrow().values() {
        let v = v.borrow();
        defined.insert(v.name.to_vec());
        if matches!(v.origin, Origin::File | Origin::Override) {
            if v.recursive {
                texts.push((v.floc.clone(), v.value.to_vec()));
                let calls = find(&v.value, b"$(shell ").is_some() || find(&v.value, b"${shell ").is_some();
                // with arguments it is a function, which has to be recursive
                if calls && find(&v.value, b"$(1)").is_none() && find(&v.value, b"$1").is_none() && find(&v.value, b"$@").is_none() {
                    shelly.push((v.name.to_vec(), v.floc.clone()))
                }
            }
        }
    }
    for p in &m.patvars {
        defined.insert(p.name.to_vec());
        texts.push((p.floc.clone(), p.value.to_vec()))
    }
    for f in &m.files {
        if let Some(v) = &f.vars {
            for v in v.borrow().values() {
                let v = v.borrow();
                defined.insert(v.name.to_vec());
                if v.origin == Origin::File {
                    texts.push((v.floc.clone(), v.value.to_vec()))
                }
            }
        }
    }
    let mut seen_cmds: Set<usize> = Default::default();
    let mut recipes: Vec<std::rc::Rc<Cmds>> = Vec::new();
    let all_cmds = m.files.iter().filter_map(|f| f.cmds.clone()).chain(m.rules.iter().filter(|r| !r.removed).filter_map(|r| r.cmds.clone()));
    for c in all_cmds {
        if c.floc.is_some() && seen_cmds.insert(std::rc::Rc::as_ptr(&c) as usize) {
            recipes.push(c)
        }
    }
    for c in &recipes {
        for (i, l) in c.text.split(|x| *x == b'\n').enumerate() {
            let at = c.floc.as_ref().map(|f| Floc { file: f.file.clone(), line: f.line + i });
            texts.push((at, l.to_vec()))
        }
    }
    let mut uses: Map<Bytes, usize> = Default::default();
    let mut locals: Set<Bytes> = Default::default();
    let mut named: Vec<(Option<Floc>, Bytes)> = Vec::new();
    for (at, t) in &texts {
        let mut r = Vec::new();
        refs(t, &mut r, &mut locals);
        for n in r {
            *uses.entry(n.clone()).or_default() += 1;
            named.push((at.clone(), n))
        }
    }
    let mut told: Set<Bytes> = Default::default();
    for (at, n) in named {
        let auto = n.len() == 1 || n.is_empty() || n.iter().all(|c| c.is_ascii_digit());
        if !auto && !defined.contains(&n) && !locals.contains(&n) && told.insert(n.clone()) {
            found.push(Issue { at, rule: "undefined-variable", text: format!("'{}' is used but never set", lossy(&n)) })
        }
    }
    for (n, at) in shelly {
        if uses.get(&n).copied().unwrap_or(0) > 1 {
            found.push(Issue {
                at,
                rule: "repeated-shell",
                text: format!("'{}' runs $(shell) every time it is used; ':=' would run it once", lossy(&n)),
            })
        }
    }
    // ---- targets ----
    let explicit = super::list::plain_targets(m);
    for f in &explicit {
        let x = &m.files[*f];
        let Some(c) = x.cmds.clone().filter(|c| c.floc.is_some()) else { continue };
        if x.phony || x.also_make.iter().any(|p| m.files[*p].phony) || crate::archive::is_member(&x.name) {
            continue;
        }
        let b = basename(&x.name);
        let makes = find(&c.text, b"$@").is_some()
            || find(&c.text, b"$(@").is_some()
            || find(&c.text, b"${@").is_some()
            || find(&c.text, b).is_some()
            || trim(&c.text).is_empty()
            || b.contains(&b'.');
        if !makes && !path(&x.name).exists() {
            found.push(Issue {
                at: c.floc.clone(),
                rule: "missing-phony",
                text: format!("'{}' never creates a file of that name; declare it .PHONY", lossy(&x.name)),
            })
        }
    }
    for f in m.reachable(&explicit) {
        for (d, _) in m.edges(f) {
            let x = &m.files[d];
            if x.cmds.is_none() && !x.is_target && !x.phony && m.default_file.is_none() && m.mtime(d, true) == mt::NONE {
                let at = m.files[f].cmds.as_ref().and_then(|c| c.floc.clone());
                let (a, b) = (m.files[d].name.clone(), m.files[f].name.clone());
                found.push(Issue {
                    at,
                    rule: "no-rule",
                    text: format!("'{}', needed by '{}', does not exist and has no rule", lossy(&a), lossy(&b)),
                })
            }
        }
    }
    cycles(m, &explicit, &mut found);
    // ---- recipes ----
    for c in &recipes {
        let lines: Vec<&[u8]> = c.text.split(|x| *x == b'\n').filter(|l| !trim(l).is_empty()).collect();
        for (i, l) in lines.iter().enumerate() {
            let at = c.floc.as_ref().map(|f| Floc { file: f.file.clone(), line: f.line + i });
            let l = l.iter().position(|c| !matches!(c, b'@' | b'-' | b'+' | b' ' | b'\t')).map_or(&l[..0], |i| &l[i..]);
            for seg in segments(l) {
                if words(&seg).next() == Some(b"make") {
                    found.push(Issue {
                        at: at.clone(),
                        rule: "bare-make",
                        text: "use $(MAKE) so -j, -n and other options reach the sub-make".into(),
                    })
                }
            }
            let cd = words(l).next() == Some(b"cd") && !l.iter().any(|c| matches!(c, b';' | b'&' | b'|' | b'\\'));
            if cd && !m.one_shell && i + 1 < lines.len() {
                found.push(Issue {
                    at,
                    rule: "lost-cd",
                    text: "each recipe line runs in its own shell, so this cd has no effect on the next one".into(),
                })
            }
        }
    }
    found.sort_by(|a, b| {
        let k = |x: &Issue| x.at.as_ref().map(|f| (f.file.clone(), f.line));
        k(a).cmp(&k(b))
    });
    let mut o = String::new();
    for i in &found {
        if let Some(f) = &i.at {
            o.push_str(&format!("{}:{}: ", lossy(&f.file), f.line))
        }
        o.push_str(&format!("{} [{}]\n", i.text, i.rule))
    }
    o.push_str(&match found.len() {
        0 => "No issues found.\n".to_string(),
        1 => "1 issue found.\n".to_string(),
        n => format!("{n} issues found.\n"),
    });
    m.sout(o.as_bytes());
    found.len()
}

fn cycles(m: &mut Make, roots: &[FileId], found: &mut Vec<Issue>) {
    // iterative depth-first search; 1 = on the current path, 2 = finished
    let mut color: Map<FileId, u8> = Default::default();
    for r in roots {
        let mut path: Vec<(FileId, usize)> = vec![(m.resolve(*r), 0)];
        while let Some(&(f, i)) = path.last() {
            if i == 0 {
                if color.contains_key(&f) {
                    path.pop();
                    continue;
                }
                color.insert(f, 1);
            }
            let e = m.edges(f);
            if i >= e.len() {
                color.insert(f, 2);
                path.pop();
                continue;
            }
            path.last_mut().unwrap().1 += 1;
            let d = e[i].0;
            if color.get(&d) == Some(&1) {
                let at = path.iter().position(|p| p.0 == d).unwrap_or(0);
                let mut n: Vec<String> = path[at..].iter().map(|p| lossy(&m.files[p.0].name).into_owned()).collect();
                n.push(lossy(&m.files[d].name).into_owned());
                let fl = m.files[f].cmds.as_ref().and_then(|c| c.floc.clone());
                found.push(Issue { at: fl, rule: "cycle", text: format!("circular dependency: {}", n.join(" -> ")) })
            } else if !color.contains_key(&d) {
                path.push((d, 0))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn spellings() {
        for (a, b) in [("refs/../s.h", "s.h"), ("./s.h", "s.h"), ("/w/a//s.h", "a/s.h"), ("/wx/s.h", "/wx/s.h"), ("../s.h", "../s.h"), ("a/../../s.h", "../s.h")] {
            assert_eq!(one_spelling(a.as_bytes(), b"/w"), b.as_bytes(), "{a}")
        }
    }
    #[test]
    fn finds_refs() {
        let (mut r, mut l) = (Vec::new(), Default::default());
        refs(b"$(A) ${B:.c=.o} $$(C) $(foreach d,$(D),$(d)) $@ $(shell x $(E))", &mut r, &mut l);
        assert_eq!(r, [&b"A"[..], b"B", b"D", b"d", b"E"]);
        assert!(l.contains(&b"d"[..]));
    }
    #[test]
    fn splits_commands() {
        assert_eq!(segments(b"a 'b;c' && d"), vec![b"a 'b;c' ".to_vec(), b"".to_vec(), b" d".to_vec()]);
    }
}
