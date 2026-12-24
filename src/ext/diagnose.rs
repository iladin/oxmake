//! `--diagnose[=CMD]`: when a build fails, write down what an engineer (or a model) would ask for first.
//!
//! The brief goes to CMD's stdin, to `$OXMAKE_AI` if that is set, or to stdout. oxmake itself never
//! contacts a service and never edits anything.
use super::record::{builds, DIR};
use super::rewind::{compare, load};
use crate::state::Make;
use crate::util::*;
use std::fmt::Write as _;

const MAX: usize = 32_000;

fn secret_name(n: &str) -> bool {
    let u = n.to_ascii_uppercase();
    ["TOKEN", "SECRET", "PASSWORD", "PASSWD", "API_KEY", "APIKEY", "PRIVATE_KEY", "ACCESS_KEY", "CREDENTIAL", "AUTH"].iter().any(|w| u.contains(w))
}
/// Remove values of secret-looking variables, wherever they appear.
fn redact(t: String, known: &[(String, String)]) -> String {
    let mut t = t;
    for (n, v) in known {
        if secret_name(n) && v.len() >= 4 {
            t = t.replace(v.as_str(), "[redacted]")
        }
    }
    // also NAME=value and NAME: value for names we don't have
    let mut o = String::with_capacity(t.len());
    for l in t.split_inclusive('\n') {
        let mut rest = l;
        while let Some(i) = rest.find(['=', ':']) {
            let name = rest[..i].trim_end().rsplit(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-')).next().unwrap_or("");
            o.push_str(&rest[..=i]);
            rest = &rest[i + 1..];
            if secret_name(name) {
                let gap = rest.len() - rest.trim_start_matches([' ', '=', '"', '\'']).len();
                let end = rest[gap..].find(|c: char| c.is_whitespace() || c == '"' || c == '\'').map_or(rest.len(), |e| e + gap);
                if end > gap {
                    o.push_str(&rest[..gap]);
                    o.push_str("[redacted]");
                    rest = &rest[end..]
                }
            }
        }
        o.push_str(rest)
    }
    o
}

/// `path:LINE` mentions in compiler output, first ones first.
fn mentions(t: &str) -> Vec<(String, usize)> {
    let mut v: Vec<(String, usize)> = Vec::new();
    for l in t.lines() {
        if let Some((f, n, _, _, _)) = super::emit::diagnostic(l) {
            // `at` most a few lines apart is the same place
            if v.iter().any(|x| x.0 == f && x.1.abs_diff(n) < 6) {
                continue;
            }
            let p = std::path::Path::new(&f);
            if p.is_relative() && !f.starts_with("..") && p.is_file() {
                v.push((f, n))
            }
        }
    }
    v.truncate(4);
    v
}
fn excerpt(f: &str, line: usize, around: usize) -> Option<String> {
    let t = std::fs::read(f).ok()?;
    if t.len() > 4 << 20 || t.contains(&0) {
        return None;
    }
    let t = lossy(&t).into_owned();
    let a = line.saturating_sub(around + 1);
    let mut o = String::new();
    for (i, l) in t.lines().enumerate().skip(a).take(line + around - a) {
        let _ = writeln!(o, "{} {:>5} | {}", if i + 1 == line { ">" } else { " " }, i + 1, l.chars().take(200).collect::<String>());
    }
    Some(o)
}
fn tail(t: &str, lines: usize, bytes: usize) -> String {
    let l: Vec<&str> = t.lines().collect();
    let mut k = l[l.len().saturating_sub(lines)..].join("\n");
    if k.len() > bytes {
        let mut i = k.len() - bytes;
        while !k.is_char_boundary(i) {
            i += 1
        }
        k = k[i..].to_string()
    }
    if k.len() < t.trim_end().len() { format!("...\n{k}") } else { k }
}

pub fn brief(id: u32) -> Option<String> {
    let r = load(id)?;
    let (at_event, target, what, output, at, cmd) = r.failure()?;
    let output = lossy(&output).into_owned();
    let mut o = String::from("# A build failed\n\nFind the cause and suggest the smallest fix. Quote the evidence you rely on.\n\n");
    let _ = writeln!(o, "- target: `{target}`\n- result: {what}\n- recipe: {at}\n- tool: oxmake (compatible with GNU make 4.4)\n");
    let _ = writeln!(o, "## Command\n\n```sh\n{}\n```\n", tail(&cmd, 40, 4000));
    let _ = writeln!(o, "## Output\n\n```\n{}\n```\n", tail(&output, 80, 9000));
    let prev = builds().into_iter().rev().filter(|i| *i < id).filter_map(load).find(|r| r.ok());
    if let Some(p) = &prev {
        let _ = writeln!(o, "## Changed since build {}, the last that worked\n\n```diff\n{}\n```\n", p.id, compare(p, &r).chars().take(7000).collect::<String>().trim_end());
    }
    for (f, n) in mentions(&output) {
        if let Some(t) = excerpt(&f, n, 7) {
            let _ = writeln!(o, "## {f}, line {n}\n\n```\n{t}```\n");
        }
    }
    if let Some((f, n)) = at.rsplit_once(':').and_then(|(f, n)| Some((f, n.parse().ok()?))) {
        if let Some(t) = excerpt(f, n, 6) {
            let _ = writeln!(o, "## {f}, line {n}\n\n```make\n{t}```\n");
        }
    }
    let why = r.ev[..at_event].iter().rev().find(|e| e.kind == 'D' && e.subject() == target);
    if let Some(e) = why {
        let _ = writeln!(o, "## Why it was being built\n\n{}\n", e.f.get(1).map_or("", |x| x));
    }
    Some(o)
}

pub fn finish(m: &mut Make) {
    let Some(cmd) = m.o.val("diagnose").map(String::from) else { return };
    let (Some(id), true) = (m.feat.rec.as_ref().map(|r| r.id), m.feat.exit.unwrap_or(0) != 0) else { return };
    m.rec_close();
    let Some(b) = brief(id) else { return };
    let mut known: Vec<(String, String)> =
        m.orig_env.iter().map(|(k, v)| (lossy(k).into_owned(), lossy(v).into_owned())).collect();
    known.extend(m.global.borrow().values().map(|v| {
        let v = v.borrow();
        (lossy(&v.name).into_owned(), lossy(&v.value).into_owned())
    }));
    let mut b = redact(b, &known);
    if b.len() > MAX {
        let mut i = MAX;
        while !b.is_char_boundary(i) {
            i -= 1
        }
        b.truncate(i);
        b.push_str("\n... (cut to fit)\n")
    }
    let file = format!("{DIR}/{id}/brief.md");
    let _ = std::fs::write(&file, &b);
    let cmd = if cmd.is_empty() { std::env::var("OXMAKE_AI").unwrap_or_default() } else { cmd };
    if cmd.trim().is_empty() {
        m.sout(format!("\n{b}\n").as_bytes());
        m.say(format!("brief saved to {file}; set OXMAKE_AI or use --diagnose=CMD to send it to a model"));
        return;
    }
    m.say(format!("diagnosing with '{cmd}'"));
    use std::io::Write;
    let r = std::process::Command::new("/bin/sh").args(["-c", &cmd]).stdin(std::process::Stdio::piped()).spawn().and_then(|mut p| {
        if let Some(mut i) = p.stdin.take() {
            let _ = i.write_all(b.as_bytes());
        }
        p.wait()
    });
    match r {
        Ok(s) if s.success() => {}
        Ok(s) => m.err(None, format!("--diagnose: '{cmd}' failed ({s}); the brief is in {file}")),
        Err(e) => m.err(None, format!("--diagnose: {e}; the brief is in {file}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn redacts() {
        let k = [("GH_TOKEN".to_string(), "abc12345".to_string()), ("HOME".into(), "/root".into())];
        let t = "x abc12345 y\nMY_PASSWORD=hunter2 z\napi_key: 'k99'\nCFLAGS=-O2 /root\nTokens: a\n";
        let r = redact(t.into(), &k);
        assert!(!r.contains("abc12345") && !r.contains("hunter2") && !r.contains("k99"), "{r}");
        assert!(r.contains("CFLAGS=-O2 /root") && r.contains(" z\n"), "{r}");
    }
}
