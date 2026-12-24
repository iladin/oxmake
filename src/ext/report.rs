//! End-of-build reports: --explain totals, --profile, and a digest of failures.
use super::{fmt_dur, log_name};
use crate::state::*;
use crate::util::*;
use std::time::{Duration, Instant};

pub fn json_str(b: &[u8]) -> String {
    let mut o = String::from("\"");
    for c in lossy(b).chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\t' => o.push_str("\\t"),
            '\r' => o.push_str("\\r"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

pub fn finish(m: &mut Make) {
    if m.o.explain {
        let n = m.feat.explained;
        let t = match n {
            _ if m.o.val("explain").is_some() => if n == 0 { "[]\n".into() } else { "\n]\n".into() },
            0 => "Everything is up to date.\n".to_string(),
            1 => "1 target would be rebuilt.\n".to_string(),
            n => format!("{n} targets would be rebuilt.\n"),
        };
        m.sout(t.as_bytes())
    }
    if (m.o.log_dir.is_some() || m.o.progress) && !m.feat.failures.is_empty() {
        let mut o: Bytes = format!("\n{} failed:\n", m.feat.failures.len()).into_bytes();
        for (n, at, why) in std::mem::take(&mut m.feat.failures) {
            o.extend_from_slice(&[b"  ", &n[..], b"  ", why.as_bytes()].concat());
            if !at.is_empty() {
                o.extend_from_slice(&[b"  (", &at[..], b")"].concat())
            }
            if let (Some(d), false) = (&m.o.log_dir, at.is_empty()) {
                o.extend_from_slice(&[b"  log: ", d.as_bytes(), b"/", &log_name(&n)].concat())
            }
            o.push(b'\n')
        }
        m.eout(&o)
    }
    super::emit::finish(m);
    if let Some(p) = m.o.profile.clone() {
        profile(m, &p)
    }
    super::diagnose::finish(m);
}

fn profile(m: &mut Make, out: &str) {
    let t0 = m.feat.t0.unwrap_or_else(Instant::now);
    let wall = t0.elapsed();
    let ev: Vec<_> = std::mem::take(&mut m.feat.events).into_iter().filter(|e| !e.killed).collect();
    let us = |i: Instant| i.saturating_duration_since(t0).as_micros();
    let mut j = String::from("{\"traceEvents\":[");
    for (i, e) in ev.iter().enumerate() {
        j.push_str(&format!(
            "{}\n{{\"name\":{},\"ph\":\"X\",\"ts\":{},\"dur\":{},\"pid\":1,\"tid\":{},\"args\":{{\"ok\":{}}}}}",
            if i > 0 { "," } else { "" },
            json_str(&e.name),
            us(e.start),
            (e.end - e.start).as_micros(),
            e.lane + 1,
            e.ok
        ))
    }
    j.push_str("\n],\"displayTimeUnit\":\"ms\"}\n");
    if let Err(e) = std::fs::write(out, j) {
        m.err(None, format!("--profile: {out}: {}", strerror(e.raw_os_error().unwrap_or(0))))
    }
    if ev.is_empty() {
        return;
    }
    let busy: Duration = ev.iter().map(|e| e.end - e.start).sum();
    let mut o = format!(
        "\nProfile: {} targets in {} (work {}, average parallelism {:.1})\n",
        ev.len(),
        fmt_dur(wall),
        fmt_dur(busy),
        busy.as_secs_f64() / wall.as_secs_f64().max(1e-9)
    );
    // longest chain of dependent work: no amount of -j gets below this
    let mut dur: Map<FileId, Duration> = Default::default();
    for e in &ev {
        *dur.entry(e.file).or_default() += e.end - e.start
    }
    let mut best: Map<FileId, (Duration, Option<FileId>)> = Default::default();
    let mut top: Option<FileId> = None;
    for e in &ev {
        let d = chain(m, e.file, &dur, &mut best);
        if top.map_or(true, |t| best[&t].0 < d) {
            top = Some(e.file)
        }
    }
    if let Some(t) = top {
        o.push_str(&format!("Critical path: {}\n", fmt_dur(best[&t].0)));
        let mut c = Some(t);
        while let Some(f) = c {
            if let Some(d) = dur.get(&f) {
                o.push_str(&format!("  {:>7}  {}\n", fmt_dur(*d), lossy(&m.files[f].name)))
            }
            c = best[&f].1
        }
    }
    let mut slow: Vec<_> = ev.iter().collect();
    slow.sort_by_key(|e| std::cmp::Reverse(e.end - e.start));
    o.push_str("Slowest:\n");
    for e in slow.iter().take(8) {
        o.push_str(&format!("  {:>7}  {}\n", fmt_dur(e.end - e.start), lossy(&e.name)))
    }
    o.push_str(&format!("Trace written to {out} (open in https://ui.perfetto.dev)\n"));
    m.sout(o.as_bytes())
}
pub fn chain(m: &Make, f: FileId, dur: &Map<FileId, Duration>, best: &mut Map<FileId, (Duration, Option<FileId>)>) -> Duration {
    if let Some(b) = best.get(&f) {
        return b.0;
    }
    // provisional entry: cycles were dropped during the build, but be safe
    best.insert(f, (Duration::ZERO, None));
    let mut b = (Duration::ZERO, None);
    for i in 0..m.files[f].deps.len() {
        let d = m.dep_file(f, i);
        let t = chain(m, d, dur, best);
        if t > b.0 {
            b = (t, Some(d))
        }
    }
    let t = b.0 + dur.get(&f).copied().unwrap_or_default();
    best.insert(f, (t, b.1));
    t
}

impl Make {
    /// Why a target is stale, most telling first.
    pub fn reasons(&mut self, f: FileId, noexist: bool, why: &str, this: i64) -> Vec<String> {
        let mut r: Vec<String> = Vec::new();
        if self.files[f].phony {
            r.push("phony, always runs".into())
        } else if noexist {
            r.push("does not exist".into())
        } else if !why.is_empty() {
            r.push(why.into())
        }
        if !r.is_empty() {
            return r;
        }
        let mut seen: Set<FileId> = Default::default();
        for i in 0..self.files[f].deps.len() {
            let d = self.dep_file(f, i);
            if self.files[f].deps[i].order_only || !seen.insert(d) {
                continue;
            }
            let m = self.mtime(d, true);
            let n = lossy(&self.files[d].name).into_owned();
            if self.files[d].phony {
                r.push(format!("{n} is phony"))
            } else if m == mt::NEW {
                r.push(format!("{n} will be rebuilt"))
            } else if m == mt::NONE {
                r.push(format!("{n} does not exist"))
            } else if m > this {
                r.push(format!("{n} is newer by {}", fmt_dur(Duration::from_nanos((m - this) as u64))))
            }
        }
        if r.is_empty() {
            r.push("another file made by the same recipe is out of date".into())
        }
        r
    }
    /// One line of `--explain`: what is stale and which prerequisite is to blame.
    pub fn explain_rebuild(&mut self, f: FileId, noexist: bool, why: &str, this: i64) {
        let mut r = self.reasons(f, noexist, why, this);
        if self.o.val("explain") == Some("json") {
            let l: Vec<String> = r.iter().map(|x| json_str(x.as_bytes())).collect();
            let sep = if self.feat.explained == 0 { "[\n" } else { ",\n" };
            let t = format!("{sep}{{\"target\":{},\"reasons\":[{}]}}", json_str(&self.files[f].name), l.join(","));
            self.feat.explained += 1;
            return self.sout(t.as_bytes());
        }
        self.feat.explained += 1;
        let extra = if r.len() > 3 { format!(" (and {} more)", r.len() - 3) } else { String::new() };
        r.truncate(3);
        let t = [&self.files[f].name[..], b": ", r.join(", ").as_bytes(), extra.as_bytes(), b"\n"].concat();
        self.sout(&t)
    }
}
