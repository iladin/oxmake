//! Machine-readable and visual reports: events, JUnit, GitHub annotations, HTML, summary, notifications.
use super::report::json_str;
use super::{fmt_dur, Event};
use crate::state::*;
use crate::util::*;
use std::fmt::Write as _;
use std::time::{Duration, Instant};

/// Parse `file:line[:col]: [fatal ]error|warning: message`.
pub fn diagnostic(l: &str) -> Option<(String, usize, usize, bool, String)> {
    let l = l.trim_start();
    for kind in ["error", "warning"] {
        let Some(i) = l.find(&format!("{kind}:")).or_else(|| l.find(&format!("{kind}["))) else { continue };
        let head = l[..i].trim_end().trim_end_matches("fatal").trim_end().trim_end_matches(':');
        let mut p = head.rsplitn(3, ':');
        let (z, y, x) = (p.next()?, p.next(), p.next());
        let msg = l[i..].split_once(':')?.1.trim().to_string();
        let r = match (x, y.and_then(|y| y.parse::<usize>().ok()), z.parse::<usize>().ok()) {
            (Some(f), Some(n), Some(c)) => (f.to_string(), n, c),
            (_, _, Some(n)) => (head.rsplit_once(':')?.0.to_string(), n, 0),
            _ => continue,
        };
        if !r.0.is_empty() && !r.0.contains(' ') {
            return Some((r.0, r.1, r.2, kind == "error", msg));
        }
    }
    None
}
fn gh(t: &str, prop: bool) -> String {
    let t = t.replace('%', "%25").replace('\r', "%0D").replace('\n', "%0A");
    if prop { t.replace(':', "%3A").replace(',', "%2C") } else { t }
}
pub fn annotations(text: &[u8], target: &[u8], at: &[u8], failed: bool) -> Bytes {
    let mut o = String::new();
    for l in lossy(text).lines() {
        if let Some((f, n, c, e, m)) = diagnostic(l) {
            let k = if e { "error" } else { "warning" };
            let c = if c > 0 { format!(",col={c}") } else { String::new() };
            let _ = writeln!(o, "::{k} file={},line={n}{c}::{}", gh(&f, true), gh(&m, false));
        }
    }
    if failed && !o.contains("::error ") {
        let at = lossy(at).into_owned();
        let place = at.rsplit_once(':').map_or(String::new(), |(f, n)| format!(" file={},line={n}", gh(f, true)));
        let _ = writeln!(o, "::error{place}::{}", gh(&format!("recipe for '{}' failed", lossy(target)), false));
    }
    o.into_bytes()
}
fn xml(t: &str) -> String {
    let mut o = String::with_capacity(t.len());
    for c in t.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            // XML 1.0 has no way to write other control characters
            c if (c as u32) < 0x20 && !matches!(c, '\n' | '\t') => o.push('\u{fffd}'),
            c => o.push(c),
        }
    }
    o
}

impl Make {
    fn event_line(&mut self, t: String) {
        use std::io::Write;
        let Some(p) = self.o.val("events").map(String::from) else { return };
        let r = std::fs::OpenOptions::new().create(true).append(true).open(&p).and_then(|mut f| f.write_all(t.as_bytes()));
        if let Err(e) = r {
            self.o.x.remove("events");
            self.err(None, format!("--events: {p}: {}", strerror(e.raw_os_error().unwrap_or(0))))
        }
    }
    pub fn emit_event(&mut self, e: &Event) {
        if self.o.on("events") {
            let t0 = self.feat.t0.unwrap_or(e.start);
            let l = format!(
                "{{\"event\":\"target\",\"name\":{},\"ok\":{},\"start_ms\":{},\"ms\":{},\"at\":{},\"output\":{}}}\n",
                json_str(&e.name),
                e.ok,
                e.start.saturating_duration_since(t0).as_millis(),
                (e.end - e.start).as_millis(),
                json_str(&e.at),
                json_str(&e.output)
            );
            self.event_line(l)
        }
    }
}

pub fn finish(m: &mut Make) {
    if !m.relevant() {
        return;
    }
    let ok = m.feat.exit.unwrap_or(0) == 0;
    let wall = m.feat.t0.map_or(Duration::ZERO, |t| t.elapsed());
    let built = m.feat.events.iter().filter(|e| e.ok).count();
    let failed = m.feat.events.iter().filter(|e| !e.ok && !e.killed).count();
    if m.o.on("slow-first") {
        save_times(m)
    }
    if m.o.on("events") {
        m.event_line(format!("{{\"event\":\"end\",\"ok\":{ok},\"built\":{built},\"failed\":{failed},\"ms\":{}}}\n", wall.as_millis()))
    }
    if let Some(p) = m.o.val("junit").map(String::from) {
        let t = junit(&m.feat.events, wall);
        save(m, "junit", &p, &t)
    }
    if let Some(p) = m.o.val("html").map(String::from) {
        let p = if p.is_empty() { "oxmake-build.html".into() } else { p };
        let t = html(m, wall, ok);
        save(m, "html", &p, &t)
    }
    if m.o.on("summary") {
        let fresh = m.files.iter().filter(|f| f.state == CState::Finished && f.cmds.is_some() && !f.ran && f.status != Status::Failed && !f.builtin && f.seen).count();
        let mut t = format!("{}: {built} built", if ok { "ok" } else { "failed" });
        for (n, w) in [(m.feat.cache_hits, "from cache"), (fresh, "up to date"), (failed, "failed")] {
            if n > 0 {
                let _ = write!(t, ", {n} {w}");
            }
        }
        m.say(format!("{t} in {}", fmt_dur(wall)))
    }
    if let Some(c) = m.o.val("notify").map(String::from) {
        notify(m, &c, ok, wall, failed)
    }
}
fn save(m: &mut Make, opt: &str, p: &str, t: &str) {
    if let Err(e) = std::fs::write(p, t) {
        m.err(None, format!("--{opt}: {p}: {}", strerror(e.raw_os_error().unwrap_or(0))))
    }
}

/// Remember how long things took, and the longest chain ending at each, for --slow-first.
fn save_times(m: &mut Make) {
    let mut dur: Map<FileId, Duration> = Default::default();
    let done: Vec<FileId> = m.feat.events.iter().filter(|e| e.ok).map(|e| e.file).collect();
    for e in m.feat.events.iter().filter(|e| e.ok) {
        *dur.entry(e.file).or_default() += e.end - e.start
    }
    // targets that didn't run this time keep what they took before
    for f in 0..m.files.len() {
        if m.files[f].seen && !dur.contains_key(&f) {
            let n = m.files[f].name.clone();
            let t = m.feat.db.run_time(&n);
            if t > 0 {
                dur.insert(f, Duration::from_millis(t));
            }
        }
    }
    let mut best = Default::default();
    for f in done {
        let c = super::report::chain(m, f, &dur, &mut best);
        let n = m.files[f].name.clone();
        m.feat.db.put_time(n, (dur[&f].as_millis() as u64, c.as_millis() as u64))
    }
}

fn junit(ev: &[Event], wall: Duration) -> String {
    let bad = ev.iter().filter(|e| !e.ok && !e.killed).count();
    let skip = ev.iter().filter(|e| e.killed).count();
    let mut o = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<testsuites>\n<testsuite name=\"oxmake\" tests=\"{}\" failures=\"{bad}\" skipped=\"{skip}\" errors=\"0\" time=\"{:.3}\">\n",
        ev.len(),
        wall.as_secs_f64()
    );
    for e in ev {
        let _ = write!(o, "<testcase classname=\"oxmake\" name=\"{}\" time=\"{:.3}\"", xml(&lossy(&e.name)), (e.end - e.start).as_secs_f64());
        if e.killed {
            o.push_str("><skipped message=\"stopped after another failure\"/></testcase>\n")
        } else if !e.ok {
            let _ = write!(o, "><failure message=\"recipe at {} failed\">{}</failure></testcase>\n", xml(&lossy(&e.at)), xml(&lossy(&e.output)));
        } else {
            o.push_str("/>\n")
        }
    }
    o.push_str("</testsuite>\n</testsuites>\n");
    o
}

fn html(m: &Make, wall: Duration, ok: bool) -> String {
    let t0 = m.feat.t0.unwrap_or_else(Instant::now);
    let all = wall.as_secs_f64().max(1e-6);
    let lanes = m.feat.events.iter().map(|e| e.lane + 1).max().unwrap_or(0);
    let mut bars = String::new();
    let mut rows = String::new();
    let mut ev: Vec<&Event> = m.feat.events.iter().collect();
    ev.sort_by_key(|e| e.start);
    for (i, e) in ev.iter().enumerate() {
        let (s, d) = (e.start.saturating_duration_since(t0).as_secs_f64(), (e.end - e.start).as_secs_f64());
        let n = xml(&lossy(&e.name));
        let c = if e.ok { "" } else { " class=bad" };
        let _ = writeln!(
            bars,
            "<a href=\"#t{i}\"{c} style=\"left:{:.3}%;width:{:.3}%;top:{}px\" title=\"{n}, {}\">{n}</a>",
            s / all * 100.0,
            (d / all * 100.0).max(0.08),
            e.lane * 26,
            fmt_dur(e.end - e.start)
        );
        let open = if e.ok { "" } else { " open" };
        let _ = writeln!(
            rows,
            "<details id=\"t{i}\"{open}><summary{c}><span>{}</span> {n}</summary><pre>{}</pre></details>",
            fmt_dur(e.end - e.start),
            xml(&lossy(&e.output))
        );
    }
    format!(
        r#"<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width"><title>Build {state}</title>
<style>body{{font:16px/1.5 system-ui,sans-serif;margin:2rem auto;max-width:75rem;padding:0 1rem;color:#25080c;background:#eef3f5}}
h1{{font-size:1.6rem;margin:0}}.lanes{{position:relative;height:{h}px;margin:1.5rem 0;background:#dbe6eb;overflow:hidden}}
.lanes a{{position:absolute;height:24px;background:#e9b03a;color:#25080c;font:12px/24px monospace;overflow:hidden;white-space:nowrap;text-decoration:none;box-shadow:inset 0 0 0 .5px #7a5430}}
.lanes a.bad{{background:#8a1c22;color:#fff}}summary{{cursor:pointer;font-family:monospace}}summary span{{display:inline-block;width:5rem;text-align:right;margin-right:.7rem;color:#6a4a4c}}
summary.bad{{color:#8a1c22;font-weight:bold}}pre{{background:#30080e;color:#f6ebda;padding:1rem;overflow:auto}}details:target{{outline:3px solid #e9b03a}}</style>
<h1>Build {state}</h1><p>{n} targets in {t}. Each row is one job slot, and time runs left to right.</p><div class="lanes">{bars}</div>{rows}</html>
"#,
        state = if ok { "succeeded" } else { "failed" },
        h = lanes * 26,
        n = ev.len(),
        t = fmt_dur(wall)
    )
}

fn notify(m: &mut Make, cmd: &str, ok: bool, wall: Duration, failed: usize) {
    let status = if ok { "ok" } else { "failed" };
    let mut c = if !cmd.is_empty() {
        let mut c = std::process::Command::new("/bin/sh");
        c.args(["-c", cmd]);
        c
    } else if super::recipe::find_program("notify-send").is_some() {
        let mut c = std::process::Command::new("notify-send");
        c.args(["oxmake", &format!("Build {status} after {}", fmt_dur(wall))]);
        c
    } else {
        // the terminal bell reaches people over ssh too
        return m.eout(b"\x07");
    };
    c.env("OXMAKE_STATUS", status).env("OXMAKE_SECONDS", format!("{:.1}", wall.as_secs_f64())).env("OXMAKE_FAILED", failed.to_string());
    if let Err(e) = c.stdin(std::process::Stdio::null()).status() {
        m.err(None, format!("--notify: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn diagnostics() {
        let d = |l: &str| diagnostic(l).map(|(f, n, c, e, m)| format!("{f}|{n}|{c}|{e}|{m}"));
        assert_eq!(d("src/a.c:12:5: error: expected ';'").unwrap(), "src/a.c|12|5|true|expected ';'");
        assert_eq!(d("a.c:3: warning: unused").unwrap(), "a.c|3|0|false|unused");
        assert_eq!(d("a.c:1:10: fatal error: x.h: No such file").unwrap(), "a.c|1|10|true|x.h: No such file");
        assert_eq!(d("error: nothing here"), None);
        assert_eq!(d("make: *** [Makefile:3: x] Error 1"), None);
    }
    #[test]
    fn github_escapes() {
        let a = annotations(b"a.c:1:2: error: 100% bad\n", b"t", b"Makefile:9", true);
        assert_eq!(String::from_utf8(a).unwrap(), "::error file=a.c,line=1,col=2::100%25 bad\n");
        let a = annotations(b"boom\n", b"t", b"Makefile:9", true);
        assert_eq!(String::from_utf8(a).unwrap(), "::error file=Makefile,line=9::recipe for 't' failed\n");
    }
}
