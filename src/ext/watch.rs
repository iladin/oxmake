//! `--watch`: rebuild whenever a source of the last build changes.
//!
//! Each build runs in a fresh child process, which reports the files it depended on.
use crate::job::{c_env, spawn, Spawn};
use crate::state::*;
use crate::util::*;
use std::time::Duration;

const VAR: &str = "OXMAKE_WATCH_LIST";

pub fn supervise(m: &mut Make, args: &[Bytes]) -> ! {
    let exe = std::env::current_exe().map(|p| os_bytes(p.as_os_str())).unwrap_or(args[0].clone());
    let mut argv: Vec<Bytes> = vec![args[0].clone()];
    argv.extend(args[1..].iter().filter(|a| *a != b"--watch").cloned());
    let (fd, list) = match crate::output::temp_file("GMw") {
        Ok(x) => x,
        Err(e) => m.fatal(None, format!("--watch: cannot create temporary file: {}", strerror(e))),
    };
    unsafe { libc::close(fd) };
    let quit = |m: &mut Make| -> ! {
        let _ = std::fs::remove_file(path(&list));
        m.jobs.dying = true;
        std::process::exit(130)
    };
    argv[0] = exe;
    loop {
        let _ = std::fs::write(path(&list), b"");
        let mut env = m.orig_env.clone();
        env.push((VAR.into(), list.clone()));
        let e = c_env(env);
        let pid = match spawn(Spawn { argv: &argv, env: &e, stdin: None, out: None, err: None, pgroup: false }) {
            Ok(p) => p,
            Err(e) => m.fatal(None, format!("--watch: {}", strerror(e))),
        };
        let mut st = 0;
        while unsafe { libc::waitpid(pid, &mut st, 0) } < 0 && errno() == libc::EINTR {
            if Make::signalled() {
                unsafe { libc::kill(pid, libc::SIGTERM) };
            }
        }
        if Make::signalled() {
            quit(m)
        }
        let mut files: Vec<Bytes> = std::fs::read(path(&list))
            .unwrap_or_default()
            .split(|c| *c == 0)
            .filter(|l| !l.is_empty())
            .map(|l| l.to_vec())
            .collect();
        if files.is_empty() {
            files = [&b"GNUmakefile"[..], b"makefile", b"Makefile"].iter().map(|x| x.to_vec()).collect()
        }
        let stamp = |f: &Bytes| crate::files::stat_mtime(f);
        let base: Vec<i64> = files.iter().map(stamp).collect();
        let code = if libc::WIFEXITED(st) { libc::WEXITSTATUS(st) } else { 2 };
        let what = if code == 0 { "ok" } else { "failed" };
        m.say(format!("watch: build {what}; watching {} files", files.len()));
        let changed = loop {
            std::thread::sleep(Duration::from_millis(200));
            if Make::signalled() {
                quit(m)
            }
            if let Some(i) = files.iter().zip(&base).position(|(f, b)| stamp(f) != *b) {
                break files[i].clone();
            }
        };
        // editors and git touch several files at once; let them finish
        std::thread::sleep(Duration::from_millis(80));
        let cwd = getcwd().unwrap_or_default();
        let short = changed.strip_prefix(&cwd[..]).and_then(|x| x.strip_prefix(b"/")).unwrap_or(&changed);
        m.say([b"watch: ", short, b" changed"].concat())
    }
}

/// In a watched build, tell the supervisor what this build read.
pub fn write_list(m: &mut Make) {
    let Some(p) = std::env::var_os(VAR).filter(|_| m.level == 0) else { return };
    let cwd = getcwd().unwrap_or_default();
    let mut o: Bytes = Vec::new();
    for (i, f) in m.files.iter().enumerate() {
        let mk = m.makefiles.iter().any(|k| k.file == i);
        // sources: visited files nothing here knows how to make
        let leaf = f.seen && f.cmds.is_none() && !f.phony && f.renamed.is_none();
        if (mk || leaf) && f.mtime != mt::NONE {
            if f.name.first() != Some(&b'/') {
                o.extend_from_slice(&cwd);
                o.push(b'/')
            }
            o.extend_from_slice(&f.name);
            o.push(0)
        }
    }
    let _ = std::fs::write(p, o);
}
