//! `--rewind`: a debugger that moves through a recorded build in either direction.
use super::db::dec;
use super::record::{builds, object, DIR};
use crate::state::Make;
use crate::util::*;
use std::fmt::Write as _;
use std::io::{BufRead, IsTerminal, Write};

pub struct Ev {
    pub kind: char,
    pub f: Vec<String>,
}
pub struct Rec {
    pub id: u32,
    pub ev: Vec<Ev>,
}

impl Ev {
    fn a(&self, i: usize) -> &str {
        self.f.get(i).map_or("", |x| x)
    }
    /// The variable, target or file this event is about.
    pub fn subject(&self) -> &str {
        match self.kind {
            'H' | 'X' => "",
            _ => self.a(0),
        }
    }
    fn failed(&self) -> bool {
        self.kind == 'E' && self.a(1) != "ok"
    }
    pub fn text(&self) -> String {
        let one = |t: &str| {
            let l = t.lines().next().unwrap_or("");
            let cut: String = l.chars().take(100).collect();
            if cut.len() < t.trim_end().len() { format!("{cut} ...") } else { cut }
        };
        match self.kind {
            'H' => format!("start  {}", self.a(3)),
            'V' => {
                let s = if self.a(4) == "target" { "  [one target]" } else { "" };
                format!("set    {} {} {}  ({}){s}", self.a(0), self.a(3), one(self.a(1)), self.a(2))
            }
            'U' => format!("fresh  {} is up to date", self.a(0)),
            'D' => format!("stale  {}: {}", self.a(0), self.a(1)),
            'S' => format!("run    {}: {}", self.a(0), one(self.a(2))),
            'C' => format!("cache  {} restored", self.a(0)),
            'E' if self.failed() => format!("FAIL   {}: {} after {}ms", self.a(0), self.a(1), self.a(2)),
            'E' => format!("done   {} in {}ms", self.a(0), self.a(2)),
            'F' if self.a(1) == "-" => format!("file   {} is gone", self.a(0)),
            'F' => format!("file   {} is {} bytes, {}", self.a(0), self.a(2), &self.a(1)[..12.min(self.a(1).len())]),
            'X' => format!("end    exit {} after {}ms", self.a(0), self.a(1)),
            _ => String::new(),
        }
    }
}

pub fn load(id: u32) -> Option<Rec> {
    let t = std::fs::read_to_string(format!("{DIR}/{id}/log")).ok()?;
    let ev = t
        .lines()
        .filter_map(|l| {
            let mut w = l.split(' ');
            let kind = w.next()?.chars().next()?;
            let f = w.map(|x| if x == "%" { String::new() } else { dec(x).map(|b| lossy(&b).into_owned()).unwrap_or_default() }).collect();
            Some(Ev { kind, f })
        })
        .collect();
    Some(Rec { id, ev })
}
pub fn blob(h: &str) -> Option<Vec<u8>> {
    (h.len() == 64 && h.bytes().all(|c| c.is_ascii_hexdigit())).then(|| std::fs::read(object(h)).ok())?
}

impl Rec {
    /// Content hash of a file just after event `p`.
    fn file_at(&self, n: &str, p: usize) -> Option<&str> {
        self.ev[..=p].iter().rev().find(|e| e.kind == 'F' && e.a(0) == n).map(|e| e.a(1))
    }
    pub fn files_at(&self, p: usize) -> std::collections::BTreeMap<String, String> {
        self.ev[..=p].iter().filter(|e| e.kind == 'F').map(|e| (e.a(0).to_string(), e.a(1).to_string())).collect()
    }
    pub fn vars_at(&self, p: usize) -> std::collections::BTreeMap<String, String> {
        let v = self.ev[..=p].iter().filter(|e| e.kind == 'V' && e.a(4) == "global");
        v.map(|e| (e.a(0).to_string(), e.a(1).to_string())).collect()
    }
    pub fn ok(&self) -> bool {
        self.ev.last().is_some_and(|e| e.kind == 'X' && e.a(0) == "0")
    }
    /// First failure as (event index, target, what, output, location, command).
    pub fn failure(&self) -> Option<(usize, String, String, Vec<u8>, String, String)> {
        let (i, e) = self.ev.iter().enumerate().find(|x| x.1.failed())?;
        let run = self.ev[..i].iter().rev().find(|s| s.kind == 'S' && s.a(0) == e.a(0));
        Some((i, e.a(0).into(), e.a(1).into(), blob(e.a(3)).unwrap_or_default(), e.a(4).into(), run.map_or("", |s| s.a(2)).into()))
    }
    /// File contents each prerequisite had when its recipe started: what the build was made from.
    pub fn inputs(&self) -> std::collections::BTreeMap<String, String> {
        let made: std::collections::HashSet<&str> = self.ev.iter().filter(|e| e.kind == 'S' || e.kind == 'C').map(|e| e.a(0)).collect();
        let mut m = std::collections::BTreeMap::new();
        for e in self.ev.iter().filter(|e| e.kind == 'F' && !made.contains(e.a(0))) {
            m.entry(e.a(0).to_string()).or_insert(e.a(1).to_string());
        }
        m
    }
}

/// Line diff with three lines of context.
pub fn diff(a: &[u8], b: &[u8]) -> String {
    if a.contains(&0) || b.contains(&0) {
        return format!("binary contents differ ({} and {} bytes)\n", a.len(), b.len());
    }
    let (a, b) = (lossy(a).into_owned(), lossy(b).into_owned());
    let (x, y): (Vec<&str>, Vec<&str>) = (a.lines().collect(), b.lines().collect());
    let pre = x.iter().zip(&y).take_while(|(p, q)| p == q).count();
    let suf = x[pre..].iter().rev().zip(y[pre..].iter().rev()).take_while(|(p, q)| p == q).count();
    let (mx, my) = (&x[pre..x.len() - suf], &y[pre..y.len() - suf]);
    let mut ops: Vec<(char, &str)> = x[..pre].iter().map(|l| (' ', *l)).collect();
    if mx.len() * my.len() > 4_000_000 {
        ops.extend(mx.iter().map(|l| ('-', *l)));
        ops.extend(my.iter().map(|l| ('+', *l)))
    } else {
        let w = my.len() + 1;
        let mut t = vec![0u32; (mx.len() + 1) * w];
        for i in (0..mx.len()).rev() {
            for j in (0..my.len()).rev() {
                t[i * w + j] = if mx[i] == my[j] { t[(i + 1) * w + j + 1] + 1 } else { t[(i + 1) * w + j].max(t[i * w + j + 1]) }
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < mx.len() || j < my.len() {
            if i < mx.len() && j < my.len() && mx[i] == my[j] {
                ops.push((' ', mx[i]));
                i += 1;
                j += 1
            } else if j == my.len() || (i < mx.len() && t[(i + 1) * w + j] >= t[i * w + j + 1]) {
                ops.push(('-', mx[i]));
                i += 1
            } else {
                ops.push(('+', my[j]));
                j += 1
            }
        }
    }
    ops.extend(x[x.len() - suf..].iter().map(|l| (' ', *l)));
    let mut o = String::new();
    let mut last = 0;
    for (i, (c, l)) in ops.iter().enumerate() {
        let near = ops[i.saturating_sub(3)..(i + 4).min(ops.len())].iter().any(|p| p.0 != ' ');
        if near {
            if i > last {
                o.push_str("...\n")
            }
            let _ = writeln!(o, "{c}{l}");
            last = i + 1
        }
    }
    if o.is_empty() { "no difference in text\n".into() } else { o }
}

/// What changed between two builds: inputs, variables and commands.
pub fn compare(old: &Rec, new: &Rec) -> String {
    let mut o = String::new();
    let (a, b) = (old.inputs(), new.inputs());
    for (n, h) in &b {
        match a.get(n) {
            Some(x) if x != h => {
                let _ = writeln!(o, "changed file: {n}");
                if let (Some(p), Some(q)) = (blob(x), blob(h)) {
                    for l in diff(&p, &q).lines().take(40) {
                        let _ = writeln!(o, "    {l}");
                    }
                }
            }
            _ => {}
        }
    }
    let (a, b) = (old.vars_at(old.ev.len() - 1), new.vars_at(new.ev.len() - 1));
    for n in a.keys().chain(b.keys()).collect::<std::collections::BTreeSet<_>>() {
        if a.get(n) != b.get(n) {
            let s = |v: Option<&String>| v.map_or("(unset)".to_string(), |v| format!("'{v}'"));
            let _ = writeln!(o, "variable {n}: {} -> {}", s(a.get(n)), s(b.get(n)));
        }
    }
    let cmds = |r: &Rec| -> std::collections::BTreeMap<String, String> {
        r.ev.iter().filter(|e| e.kind == 'S').map(|e| (e.a(0).to_string(), e.a(2).to_string())).collect()
    };
    let (a, b) = (cmds(old), cmds(new));
    for (n, c) in &b {
        if a.get(n).is_some_and(|x| x != c) {
            let _ = writeln!(o, "command for {n}:\n    -{}\n    +{}", a[n].replace('\n', "\n     "), c.replace('\n', "\n     "));
        }
    }
    if o.is_empty() { "no recorded difference in inputs, variables or commands\n".into() } else { o }
}

const HELP: &str = "\
Moving
  next [N], back [N]        one event (or N) forwards or backwards
  goto N, start, end        jump
  continue, rcontinue       run to the next or previous breakpoint, or to the end or start
  break NAME, delete NAME   stop at events about a variable, target or file
  fail                      jump to the first failure
  last NAME                 jump back to the most recent event about NAME
Looking (always as of this moment)
  where, list [N]           this event, and the ones around it
  print VAR, vars [PART]    a variable's value, or all of them
  history NAME              every event about NAME
  output [TARGET]           what a recipe printed
  command [TARGET]          the commands a recipe ran
  files                     files seen so far
  cat FILE, diff FILE       a file's content, or its latest change
Beyond
  builds, compare N         list recordings, or show what changed since build N
  restore DIR               write every file, as of this moment, into a new directory
  help, quit
";

pub struct Session {
    r: Rec,
    p: usize,
    breaks: Vec<String>,
    readonly: bool,
}

impl Session {
    fn show(&self, i: usize) -> String {
        format!("{} {:>4}  {}\n", if i == self.p { ">" } else { " " }, i, self.r.ev[i].text())
    }
    fn hits(&self, i: usize) -> bool {
        self.breaks.iter().any(|b| b == self.r.ev[i].subject())
    }
    fn go(&mut self, to: usize) -> String {
        self.p = to.min(self.r.ev.len() - 1);
        self.show(self.p)
    }
    /// The recipe of a target nearest to now, looking back first.
    fn recipe(&self, kind: char, t: &str) -> Option<&Ev> {
        let e = &self.r.ev;
        let t = if t.is_empty() { e[self.p].subject() } else { t };
        e[..=self.p].iter().rev().find(|x| x.kind == kind && (t.is_empty() || x.a(0) == t))
    }
    /// Run one command. `None` means quit.
    pub fn exec(&mut self, line: &str) -> Option<String> {
        let (c, arg) = line.trim().split_once(char::is_whitespace).map(|(a, b)| (a, b.trim())).unwrap_or((line.trim(), ""));
        let n: Option<usize> = arg.parse().ok();
        let last = self.r.ev.len() - 1;
        Some(match c {
            "" => String::new(),
            "q" | "quit" | "exit" => return None,
            "h" | "help" | "?" => HELP.into(),
            "n" | "next" | "s" | "step" => {
                if self.p == last {
                    "at the end\n".into()
                } else {
                    self.go(self.p.saturating_add(n.unwrap_or(1)))
                }
            }
            "b" | "back" | "prev" => {
                if self.p == 0 {
                    "at the start\n".into()
                } else {
                    self.go(self.p.saturating_sub(n.unwrap_or(1)))
                }
            }
            "goto" | "g" => match n {
                Some(n) => self.go(n),
                None => "goto needs an event number\n".into(),
            },
            "start" => self.go(0),
            "end" => self.go(last),
            "c" | "continue" => {
                let to = (self.p + 1..=last).find(|i| self.hits(*i)).unwrap_or(last);
                self.go(to)
            }
            "rc" | "rcontinue" => {
                let to = (0..self.p).rev().find(|i| self.hits(*i)).unwrap_or(0);
                self.go(to)
            }
            "break" => {
                if arg.is_empty() {
                    if self.breaks.is_empty() { "no breakpoints\n".into() } else { format!("{}\n", self.breaks.join("\n")) }
                } else {
                    let k = self.r.ev.iter().filter(|e| e.subject() == arg).count();
                    self.breaks.push(arg.into());
                    format!("breakpoint on {arg} ({k} events)\n")
                }
            }
            "delete" => {
                self.breaks.retain(|b| b != arg);
                String::new()
            }
            "fail" | "failure" => match self.r.ev.iter().position(|e| e.failed()) {
                Some(i) => self.go(i),
                None => "no recipe failed in this build\n".into(),
            },
            "last" => match self.r.ev[..self.p].iter().rposition(|e| e.subject() == arg) {
                Some(i) => self.go(i),
                None => format!("nothing about '{arg}' before this\n"),
            },
            "where" | "w" => self.show(self.p),
            "list" | "l" => {
                let k = n.unwrap_or(5);
                (self.p.saturating_sub(k)..=(self.p + k).min(last)).map(|i| self.show(i)).collect()
            }
            "print" | "p" => match self.r.vars_at(self.p).get(arg) {
                Some(v) => {
                    let e = self.r.ev[..=self.p].iter().rev().find(|e| e.kind == 'V' && e.a(0) == arg && e.a(4) == "global").unwrap();
                    format!("{arg} {} {v}  ({})\n", e.a(3), e.a(2))
                }
                None => {
                    let later = self.r.ev[self.p..].iter().any(|e| e.kind == 'V' && e.a(0) == arg);
                    format!("{arg} is not set {}\n", if later { "yet" } else { "by the makefile" })
                }
            },
            "vars" => {
                let v = self.r.vars_at(self.p);
                v.iter().filter(|x| x.0.contains(arg)).map(|(k, v)| format!("{k} = {}\n", v.replace('\n', "\\n"))).collect()
            }
            "history" => {
                let v: String = (0..=last).filter(|i| self.r.ev[*i].subject() == arg).map(|i| self.show(i)).collect();
                if v.is_empty() { format!("no events about '{arg}'\n") } else { v }
            }
            "output" | "out" | "o" => match self.recipe('E', arg) {
                Some(e) => match blob(e.a(3)) {
                    Some(b) if b.is_empty() => format!("{} printed nothing\n", e.a(0)),
                    Some(b) => lossy(&b).into_owned(),
                    None => "that output is no longer stored\n".into(),
                },
                None => "no recipe has finished yet\n".into(),
            },
            "command" | "cmd" => match self.recipe('S', arg) {
                Some(e) => format!("# {}\n{}\n", e.a(1), e.a(2)),
                None => "no recipe has started yet\n".into(),
            },
            "files" => {
                let v = self.r.files_at(self.p);
                v.iter().map(|(n, h)| format!("{}  {n}\n", if h == "-" { "(gone)      " } else { &h[..12] })).collect()
            }
            "cat" => match self.r.file_at(arg, self.p) {
                Some("-") => format!("{arg} does not exist at this point\n"),
                Some(h) => match blob(h) {
                    Some(b) if b.contains(&0) => format!("{arg} is binary, {} bytes\n", b.len()),
                    Some(b) => lossy(&b).into_owned(),
                    None => format!("{arg} was too big to keep\n"),
                },
                None => format!("{arg} has not been seen yet\n"),
            },
            "diff" => {
                let v: Vec<&str> = self.r.ev[..=self.p].iter().filter(|e| e.kind == 'F' && e.a(0) == arg).map(|e| e.a(1)).collect();
                match v[..] {
                    [] => format!("{arg} has not been seen yet\n"),
                    [_] => format!("{arg} has not changed since it was first seen\n"),
                    [.., a, b] => diff(&blob(a).unwrap_or_default(), &blob(b).unwrap_or_default()),
                }
            }
            "builds" => builds().iter().filter_map(|i| load(*i)).map(|r| {
                let s = if r.ok() { "ok" } else { "failed" };
                format!("{} {:>4}  {s:6}  {}\n", if r.id == self.r.id { ">" } else { " " }, r.id, r.ev.first().map_or("", |e| e.a(3)))
            }).collect(),
            "compare" => match n.and_then(|n| load(n as u32)).filter(|r| !r.ev.is_empty()) {
                Some(o) => compare(&o, &self.r),
                None => "compare needs the number of a recorded build (see builds)\n".into(),
            },
            "restore" if self.readonly => "restore is turned off here\n".into(),
            "restore" => self.restore(arg),
            _ => format!("unknown command '{c}'; try help\n"),
        })
    }
    fn restore(&self, dir: &str) -> String {
        let d = std::path::Path::new(dir);
        if dir.is_empty() {
            return "restore needs a directory to create\n".into();
        }
        if d.exists() {
            return format!("{dir} already exists; name a new directory\n");
        }
        let (mut n, mut skipped) = (0, vec![]);
        for (f, h) in self.r.files_at(self.p) {
            let p = std::path::Path::new(&f);
            // never step outside the new directory
            let inside = p.components().all(|c| matches!(c, std::path::Component::Normal(_) | std::path::Component::CurDir));
            match (inside, blob(&h)) {
                _ if h == "-" => {}
                (true, Some(b)) => {
                    let t = d.join(p);
                    let r = std::fs::create_dir_all(t.parent().unwrap()).and_then(|_| std::fs::write(&t, b));
                    match r {
                        Ok(_) => n += 1,
                        Err(e) => return format!("{}: {e}\n", t.display()),
                    }
                }
                _ => skipped.push(f),
            }
        }
        let mut o = format!("wrote {n} files to {dir}\n");
        if !skipped.is_empty() {
            let _ = writeln!(o, "left out (outside this directory or too big): {}", skipped.join(", "));
        }
        o
    }
}

pub fn main(m: &mut Make, v: &str) -> ! {
    let id = match v {
        "" => builds().last().copied(),
        v => v.parse().ok(),
    };
    let Some(r) = id.and_then(load).filter(|r| !r.ev.is_empty()) else {
        let t = if v.is_empty() { "no recorded builds here; run one with --record".into() } else { format!("no recorded build '{v}'") };
        m.fatal(None, format!("--rewind: {t}"))
    };
    // Ctrl-C should leave the debugger, not wait for a recipe
    unsafe {
        libc::signal(libc::SIGINT, libc::SIG_DFL);
        libc::signal(libc::SIGTERM, libc::SIG_DFL);
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
    let last = r.ev.len() - 1;
    let start = r.ev.iter().position(|e| e.failed()).unwrap_or(last);
    let readonly = std::env::var_os("OXMAKE_REWIND_READONLY").is_some();
    let mut s = Session { r, p: start, breaks: vec![], readonly };
    let tty = std::io::stdin().is_terminal();
    println!("build {}: {} events, {}. Type help for commands.", s.r.id, last + 1, if s.r.ok() { "succeeded" } else { "failed" });
    print!("{}", s.show(s.p));
    let mut again = String::new();
    loop {
        if tty {
            print!("(rewind) ");
            let _ = std::io::stdout().flush();
        }
        let mut l = String::new();
        if std::io::stdin().lock().read_line(&mut l).unwrap_or(0) == 0 {
            break;
        }
        // in a terminal, Enter repeats the last command, as in gdb
        let l = if tty && l.trim().is_empty() { again.clone() } else { l.trim().to_string() };
        if !tty && !l.is_empty() {
            println!("(rewind) {l}")
        }
        match s.exec(&l) {
            Some(t) => print!("{t}"),
            None => break,
        }
        again = l
    }
    std::process::exit(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn diffs() {
        assert_eq!(diff(b"a\nb\nc\n", b"a\nX\nc\n"), " a\n-b\n+X\n c\n");
        assert!(diff(b"a\n", b"a\n").contains("no difference"));
        assert!(diff(b"\0", b"a").contains("binary"));
        let long: String = (0..50).map(|i| format!("{i}\n")).collect();
        assert_eq!(diff(long.as_bytes(), long.replace("25\n", "x\n").as_bytes()), "...\n 22\n 23\n 24\n-25\n+x\n 26\n 27\n 28\n");
    }
}
