//! Modes that run whole builds as children: --bench and --repro-check.
use super::{fmt_dur, hash};
use crate::job::{c_env, spawn, Spawn};
use crate::state::*;
use crate::util::*;
use std::time::{Duration, Instant};

const LIST: &str = "OXMAKE_OUTPUT_LIST";

fn child(m: &mut Make, args: &[Bytes], drop: &[u8], quiet: bool, list: Option<&Bytes>) -> i32 {
    let exe = std::env::current_exe().map(|p| os_bytes(p.as_os_str())).unwrap_or(args[0].clone());
    let mut argv = vec![exe, b"-B".to_vec()];
    // -C has already been applied to this process
    let mut skip = false;
    for a in &args[1..] {
        let take = std::mem::replace(&mut skip, matches!(&a[..], b"-C" | b"--directory"));
        if take || skip || a.starts_with(drop) || a.starts_with(b"-C") || a.starts_with(b"--directory=") {
            continue;
        }
        argv.push(a.clone())
    }
    let mut env = m.orig_env.clone();
    if let Some(l) = list {
        env.push((LIST.into(), l.clone()))
    }
    let env = c_env(env);
    let null = unsafe { libc::open(c"/dev/null".as_ptr(), libc::O_WRONLY | libc::O_CLOEXEC) };
    let out = quiet.then_some(null);
    let pid = match spawn(Spawn { argv: &argv, env: &env, stdin: None, out, err: out, pgroup: false }) {
        Ok(p) => p,
        Err(e) => m.fatal(None, strerror(e)),
    };
    unsafe { libc::close(null) };
    let mut st = 0;
    while unsafe { libc::waitpid(pid, &mut st, 0) } < 0 && errno() == libc::EINTR {
        if Make::signalled() {
            unsafe { libc::kill(pid, libc::SIGTERM) };
        }
    }
    m.check_signal();
    if libc::WIFEXITED(st) { libc::WEXITSTATUS(st) } else { 2 }
}

pub fn bench(m: &mut Make, args: &[Bytes], n: &str) -> ! {
    let n = match n {
        "" => 5,
        n => n.parse().ok().filter(|n| *n > 0).unwrap_or_else(|| m.fatal(None, format!("--bench: invalid count '{n}'"))),
    };
    let mut t: Vec<Duration> = Vec::new();
    let mut bad = 0;
    for i in 0..n {
        let s = Instant::now();
        let c = child(m, args, b"--bench", true, None);
        let d = s.elapsed();
        m.sout(format!("run {}: {}{}\n", i + 1, fmt_dur(d), if c == 0 { "" } else { "  failed" }).as_bytes());
        if c == 0 { t.push(d) } else { bad += 1 }
    }
    if !t.is_empty() {
        t.sort();
        let mean = t.iter().sum::<Duration>() / t.len() as u32;
        m.sout(format!("min {}, median {}, mean {}, max {}\n", fmt_dur(t[0]), fmt_dur(t[t.len() / 2]), fmt_dur(mean), fmt_dur(t[t.len() - 1])).as_bytes())
    }
    if bad > 0 {
        m.sout(format!("{bad} of {n} runs failed\n").as_bytes())
    }
    m.jobs.dying = true;
    std::process::exit(if bad > 0 { 1 } else { 0 })
}

pub fn repro(m: &mut Make, args: &[Bytes]) -> ! {
    let (fd, list) = match crate::output::temp_file("GMl") {
        Ok(x) => x,
        Err(e) => m.fatal(None, strerror(e)),
    };
    unsafe { libc::close(fd) };
    let mut runs: Vec<Vec<(Bytes, String)>> = Vec::new();
    for i in 0..2 {
        if i == 1 {
            // give an embedded timestamp the chance to differ
            std::thread::sleep(Duration::from_millis(1100))
        }
        let c = child(m, args, b"--repro-check", true, Some(&list));
        if c != 0 {
            let _ = std::fs::remove_file(path(&list));
            m.fatal(None, format!("--repro-check: build {} failed with status {c}", i + 1))
        }
        let l = std::fs::read(path(&list)).unwrap_or_default();
        let h = |n: &[u8]| std::fs::read(path(n)).map_or("missing".into(), |b| hash::hex(&b));
        runs.push(l.split(|c| *c == 0).filter(|n| !n.is_empty()).map(|n| (n.to_vec(), h(n))).collect())
    }
    let _ = std::fs::remove_file(path(&list));
    let (a, b) = (&runs[0], &runs[1]);
    let diff: Vec<&Bytes> = a.iter().filter(|x| !b.contains(x)).map(|x| &x.0).collect();
    let n = a.len();
    let mut o = if diff.is_empty() { format!("reproducible: {n} outputs identical in two builds\n") } else { format!("{} of {n} outputs differ between two builds:\n", diff.len()) }.into_bytes();
    for d in &diff {
        o.extend_from_slice(&[b"  ", &d[..], b"\n"].concat())
    }
    m.sout(&o);
    m.jobs.dying = true;
    std::process::exit(if diff.is_empty() { 0 } else { 1 })
}

/// In a child of `repro`: name the files this build made.
pub fn write_outputs(m: &mut Make) {
    let Some(p) = std::env::var_os(LIST).filter(|_| m.level == 0) else { return };
    let mut o: Bytes = Vec::new();
    for f in &m.files {
        if f.ran && !f.phony && f.status == Status::Success && f.cmds.is_some() && path(&f.name).is_file() {
            o.extend_from_slice(&f.name);
            o.push(0)
        }
    }
    let _ = std::fs::write(p, o);
}
