//! Per-target recipe settings: where and how a recipe runs, and what happens around it.
use super::Cover;
use crate::job::Job;
use crate::state::*;
use crate::util::*;
use std::io::{BufRead, IsTerminal};

const HELPER: &str = "--x-run";

/// `oxmake --x-run DIR MEM NICE LOCK CMD...`: apply the settings to ourselves, then become CMD.
/// Runs before anything else in `main`, so it costs one exec and nothing more.
pub fn exec_helper() {
    let a: Vec<Bytes> = std::env::args_os().map(|a| os_bytes(&a)).collect();
    if a.len() < 7 || a[1] != HELPER.as_bytes() {
        return;
    }
    let die = |what: &[u8], e: i32| -> ! {
        write_all_fd(2, &[b"oxmake: ", what, b": ", strerror(e).as_bytes(), b"\n"].concat());
        std::process::exit(127)
    };
    let num = |b: &[u8]| lossy(b).parse::<u64>().ok();
    unsafe {
        if !a[5].is_empty() {
            let fd = libc::open(cstr(&a[5]).as_ptr(), libc::O_RDWR | libc::O_CREAT | libc::O_NOFOLLOW, 0o600);
            if fd < 0 {
                die(&a[5], errno())
            }
            // held until the command and everything it leaves running have exited
            while libc::flock(fd, libc::LOCK_EX) != 0 {
                if errno() != libc::EINTR {
                    die(&a[5], errno())
                }
            }
        }
        if !a[2].is_empty() && libc::chdir(cstr(&a[2]).as_ptr()) != 0 {
            die(&a[2], errno())
        }
        if let Some(n) = num(&a[3]) {
            let l = libc::rlimit { rlim_cur: n, rlim_max: n };
            if libc::setrlimit(libc::RLIMIT_AS, &l) != 0 {
                die(b".MEMORY", errno())
            }
        }
        if let Ok(n) = lossy(&a[4]).parse::<i32>() {
            // refusing to run over a priority would be worse than ignoring it
            libc::nice(n);
        }
        let c: Vec<_> = a[6..].iter().map(|x| cstr(x)).collect();
        let mut p: Vec<*const libc::c_char> = c.iter().map(|x| x.as_ptr()).collect();
        p.push(std::ptr::null());
        libc::execvp(p[0], p.as_ptr());
    }
    die(&a[6], errno())
}

/// `512K`, `300M`, `2G` or plain bytes.
pub fn parse_size(t: &str) -> Option<u64> {
    let t = t.trim().trim_end_matches(['B', 'b']).trim_end_matches(['i']);
    let i = t.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(t.len());
    let n: f64 = t[..i].parse().ok()?;
    let k = match t[i..].trim() {
        "" => 1u64,
        "K" | "k" => 1 << 10,
        "M" | "m" => 1 << 20,
        "G" | "g" => 1 << 30,
        "T" | "t" => 1 << 40,
        _ => return None,
    };
    (n > 0.0).then_some((n * k as f64) as u64)
}

pub fn read_fd(fd: i32) -> Bytes {
    let mut v = Vec::new();
    let mut b = [0u8; 65536];
    loop {
        let n = unsafe { libc::pread(fd, b.as_mut_ptr() as *mut _, b.len(), v.len() as i64) };
        if n <= 0 {
            return v;
        }
        v.extend_from_slice(&b[..n as usize])
    }
}

/// First dotted number in some `--version` output.
fn version_in(t: &str) -> Option<String> {
    t.split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .map(|w| w.trim_matches('.'))
        .find(|w| w.contains('.') || (!w.is_empty() && w.len() < 4))
        .map(String::from)
}
pub fn version_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let split = |t: &str| {
        let t = t.trim().trim_start_matches(['v', 'V']).split('+').next().unwrap_or("").to_string();
        let (n, p) = t.split_once('-').map(|(n, p)| (n.to_string(), Some(p.to_string()))).unwrap_or((t, None));
        (n.split('.').map(|x| x.parse::<u64>().unwrap_or(0)).collect::<Vec<_>>(), p)
    };
    let ((mut x, p), (mut y, q)) = (split(a), split(b));
    let n = x.len().max(y.len());
    x.resize(n, 0);
    y.resize(n, 0);
    x.cmp(&y).then_with(|| match (p, q) {
        (None, None) => std::cmp::Ordering::Equal,
        // 1.0-rc1 comes before 1.0
        (None, _) => std::cmp::Ordering::Greater,
        (_, None) => std::cmp::Ordering::Less,
        (Some(p), Some(q)) => {
            let (mut p, mut q) = (p.split('.'), q.split('.'));
            loop {
                let o = match (p.next(), q.next()) {
                    (None, None) => return std::cmp::Ordering::Equal,
                    (None, _) => std::cmp::Ordering::Less,
                    (_, None) => std::cmp::Ordering::Greater,
                    (Some(a), Some(b)) => match (a.parse::<u64>(), b.parse::<u64>()) {
                        (Ok(a), Ok(b)) => a.cmp(&b),
                        (Ok(_), _) => std::cmp::Ordering::Less,
                        (_, Ok(_)) => std::cmp::Ordering::Greater,
                        _ => a.cmp(b),
                    },
                };
                if o.is_ne() {
                    return o;
                }
            }
        }
    })
}
pub fn version_test(a: &str, op: &str, b: &str) -> Option<bool> {
    let c = version_cmp(a, b);
    Some(match op {
        "==" | "=" => c.is_eq(),
        "!=" => c.is_ne(),
        "<" => c.is_lt(),
        "<=" => c.is_le(),
        ">" => c.is_gt(),
        ">=" => c.is_ge(),
        _ => return None,
    })
}
pub fn find_program(n: &str) -> Option<String> {
    let ok = |p: &std::path::Path| p.is_file() && unsafe { libc::access(cstr(&os_bytes(p.as_os_str())).as_ptr(), libc::X_OK) == 0 };
    if n.contains('/') {
        return ok(std::path::Path::new(n)).then(|| n.to_string());
    }
    std::env::split_paths(&std::env::var_os("PATH")?).map(|d| d.join(n)).find(|p| ok(p)).map(|p| p.to_string_lossy().into_owned())
}
pub fn distance(a: &[u8], b: &[u8]) -> usize {
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut diag = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let v = (diag + (x != y) as usize).min(row[j] + 1).min(row[j + 1] + 1);
            diag = std::mem::replace(&mut row[j + 1], v)
        }
    }
    row[b.len()]
}

impl Make {
    /// Does something need this recipe's whole output in one piece?
    pub fn captures(&self, f: FileId) -> bool {
        if self.o.just_print || self.o.question || self.o.touch {
            return false;
        }
        self.o.log_dir.is_some()
            || self.feat.rec.is_some()
            || ["prefix-output", "junit", "github", "html", "events"].iter().any(|x| self.o.on(x))
            || (!matches!(self.feat.quiet, Cover::Off) && self.feat.quiet.has(&self.files[f].name))
    }
    /// Rewrite a finished recipe's captured output before it is shown.
    pub fn reshape(&mut self, j: &Job, fd: i32, st: Status) {
        if !j.capture {
            return;
        }
        let n = self.files[j.file].name.clone();
        let new = if st == Status::Success && self.feat.quiet.has(&n) {
            Vec::new()
        } else if self.o.on("prefix-output") {
            let mut o = Vec::with_capacity(j.text.len() * 2);
            for l in j.text.split_inclusive(|c| *c == b'\n') {
                o.extend_from_slice(&[b"[", &n[..], b"] ", l].concat())
            }
            if o.last().is_some_and(|c| *c != b'\n') {
                o.push(b'\n')
            }
            o
        } else if self.o.on("github") {
            j.text.clone()
        } else {
            return;
        };
        let mut new = new;
        if self.o.on("github") {
            new.extend(super::emit::annotations(&j.text, &n, &j.location(), st == Status::Failed))
        }
        unsafe {
            libc::ftruncate(fd, 0);
            libc::lseek(fd, 0, libc::SEEK_SET);
        }
        write_all_fd(fd, &new);
    }

    // ---- .CONFIRM ------------------------------------------------------------------------

    pub fn confirm(&mut self, f: FileId) {
        let Some(q) = self.ext_var(f, b".CONFIRM") else { return };
        if self.o.on("yes") || self.o.just_print || self.o.question || self.o.touch || !self.feat.confirmed.insert(q.clone()) {
            return;
        }
        let n = self.files[f].name.clone();
        let at = self.files[f].cmds.as_ref().and_then(|c| c.floc.clone());
        if !std::io::stdin().is_terminal() {
            self.fatal(at.as_ref(), [b"'", &n[..], b"' needs confirmation (", &q, b"); run in a terminal or pass --yes"].concat())
        }
        write_all_fd(2, &[&q[..], b" [y/N] "].concat());
        let mut l = String::new();
        let _ = std::io::stdin().lock().read_line(&mut l);
        if !matches!(l.trim(), "y" | "Y" | "yes" | "Yes" | "YES") {
            self.fatal(at.as_ref(), [b"'", &n[..], b"' was not confirmed"].concat())
        }
    }

    // ---- .WORKDIR, .MEMORY, .NICE, .LOCK -------------------------------------------------

    pub fn wrapper(&mut self, f: FileId) -> Vec<Bytes> {
        if !self.feat.vars_used {
            return vec![];
        }
        let at = self.files[f].cmds.as_ref().and_then(|c| c.floc.clone());
        let dir = self.ext_var(f, b".WORKDIR").unwrap_or_default();
        let mem = match self.ext_var(f, b".MEMORY") {
            None => vec![],
            Some(v) => match parse_size(&lossy(&v)) {
                Some(n) => n.to_string().into_bytes(),
                None => self.fatal(at.as_ref(), [b"invalid memory limit '", &v[..], b"' (use forms like 512M, 2G)"].concat()),
            },
        };
        let nice = self.ext_var(f, b".NICE").unwrap_or_default();
        if !nice.is_empty() && lossy(&nice).parse::<i32>().map_or(true, |n| !(0..=19).contains(&n)) {
            self.fatal(at.as_ref(), [b"invalid niceness '", &nice[..], b"' (use 0 to 19)"].concat())
        }
        let lock = match self.ext_var(f, b".LOCK") {
            None => vec![],
            Some(v) => {
                let d = format!("/tmp/oxmake-{}", unsafe { libc::getuid() }).into_bytes();
                unsafe { libc::mkdir(cstr(&d).as_ptr(), 0o700) };
                [&d[..], b"/", &super::log_name(&v)].concat()
            }
        };
        if dir.is_empty() && mem.is_empty() && nice.is_empty() && lock.is_empty() {
            return vec![];
        }
        let Ok(me) = std::env::current_exe() else { self.fatal(at.as_ref(), "cannot find this program to start the recipe") };
        vec![os_bytes(me.as_os_str()), HELPER.into(), dir, mem, nice, lock]
    }

    // ---- .PASS_ENV -----------------------------------------------------------------------

    pub fn pass_env(&mut self, f: FileId) -> Option<Vec<Bytes>> {
        self.ext_var(f, b".PASS_ENV").map(|v| words(&v).map(|w| w.to_vec()).collect())
    }
    /// Drop everything the recipe merely inherited, apart from `keep`.
    pub fn strip_env(&self, e: &mut Vec<(Bytes, Bytes)>, keep: &[Bytes]) {
        e.retain(|(k, _)| {
            keep.contains(k)
                || matches!(&k[..], b"MAKEFLAGS" | b"MFLAGS" | b"MAKELEVEL")
                || self.lookup_global(k).map_or(!self.orig_env.iter().any(|o| o.0 == *k), |v| {
                    !matches!(v.borrow().origin, Origin::Env | Origin::EnvOverride | Origin::Default)
                })
        })
    }

    // ---- .CHECK_OUTPUTS and .ON_FAIL -----------------------------------------------------

    pub fn check_outputs(&mut self, j: &Job, st: &mut Status) {
        if *st != Status::Success || !self.relevant() || matches!(self.feat.check, Cover::Off) {
            return;
        }
        for f in std::iter::once(j.file).chain(self.files[j.file].also_make.clone()) {
            let n = self.files[f].name.clone();
            if self.files[f].phony || crate::archive::is_member(&n) || !self.feat.check.has(&n) || path(&n).exists() {
                continue;
            }
            let at = j.location();
            let next = j.ctx_pipe().or(self.out.cur);
            let saved = std::mem::replace(&mut self.out.cur, next);
            self.err(None, [b"*** [", &at[..], b": ", &n, b"] The recipe succeeded but did not create '", &n, b"'"].concat());
            self.out.cur = saved;
            self.feat.failures.push((n, at, "Output not created".into()));
            *st = Status::Failed
        }
    }
    pub fn on_fail(&mut self, j: &Job, st: Status) {
        if st != Status::Failed || !self.relevant() || self.jobs.dying || !self.feat.vars_used {
            return;
        }
        if let Some(c) = self.ext_var(j.file, b".ON_FAIL") {
            let next = j.ctx_pipe().or(self.out.cur);
            let saved = std::mem::replace(&mut self.out.cur, next);
            let f = j.file;
            let (o, _) = self.in_file_scope(Some(f), |m| m.run_capture(&c));
            self.sout(&o);
            self.out.cur = saved
        }
    }

    // ---- --max-mem -----------------------------------------------------------------------

    pub fn memory_low(&self) -> bool {
        let Some(max) = self.o.val("max-mem").and_then(|v| v.trim_end_matches('%').parse::<f64>().ok()) else { return false };
        let Ok(t) = std::fs::read_to_string("/proc/meminfo") else { return false };
        let get = |k: &str| {
            t.lines().find_map(|l| l.strip_prefix(k)?.trim_start_matches(':').split_whitespace().next()?.parse::<f64>().ok())
        };
        match (get("MemTotal"), get("MemAvailable")) {
            (Some(all), Some(free)) if all > 0.0 => (all - free) / all * 100.0 >= max,
            _ => false,
        }
    }

    // ---- .NEEDS --------------------------------------------------------------------------

    /// `.NEEDS: cc python3>=3.8`: name every missing tool before any work starts.
    pub fn check_needs(&mut self) {
        let Some(f) = self.lookup_file(b".NEEDS").filter(|f| self.files[*f].is_target) else { return };
        self.expand_deps(f);
        let need: Vec<String> = self.files[f].deps.iter().map(|d| lossy(&d.name).into_owned()).collect();
        let mut bad = Vec::new();
        for n in need {
            let (prog, want) = match n.split_once(">=") {
                Some((p, v)) => (p.to_string(), Some(v.to_string())),
                None => (n, None),
            };
            let Some(p) = find_program(&prog) else {
                bad.push(format!("{prog} is not installed"));
                continue;
            };
            let Some(want) = want else { continue };
            let o = std::process::Command::new(&p).arg("--version").stdin(std::process::Stdio::null()).output();
            let have = o.ok().and_then(|o| version_in(&lossy(&[o.stdout, o.stderr].concat())));
            match have {
                Some(h) if version_cmp(&h, &want).is_ge() => {}
                Some(h) => bad.push(format!("{prog} is {h}, need {want} or newer")),
                None => bad.push(format!("{prog}: cannot tell its version, need {want} or newer")),
            }
        }
        if !bad.is_empty() {
            for b in &bad {
                self.err(None, b)
            }
            self.fatal(None, "missing tools listed in .NEEDS")
        }
    }

    // ---- "did you mean" ------------------------------------------------------------------

    /// Suggest a close target name for a mistyped goal. Only for people: scripts see GNU's exact text.
    pub fn suggest(&mut self, n: &[u8]) {
        let hints = unsafe { libc::isatty(2) } == 1 || std::env::var_os("OXMAKE_HINTS").is_some();
        if !hints || self.rebuilding_makefiles || self.feat.suggested || !self.lookup_file(n).is_some_and(|f| self.files[f].cmd_target) {
            return;
        }
        self.feat.suggested = true;
        let max = ((n.len() + 1) / 3).clamp(1, 3);
        let best = super::list::plain_targets(self)
            .into_iter()
            .map(|f| (distance(n, &self.files[f].name), f))
            .filter(|x| x.0 > 0 && x.0 <= max)
            .min();
        if let Some((_, f)) = best {
            let t = self.files[f].name.clone();
            self.err(None, [b"did you mean '", &t[..], b"'?"].concat())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn versions() {
        for (a, o, b, r) in [
            ("1.10.0", ">", "1.9", true),
            ("v2.0", "==", "2", true),
            ("1.0-rc1", "<", "1.0", true),
            ("1.0-rc.2", "<", "1.0-rc.10", true),
            ("1.2.3+build", "==", "1.2.3", true),
            ("3.8", ">=", "3.11", false),
        ] {
            assert_eq!(version_test(a, o, b), Some(r), "{a} {o} {b}")
        }
        assert_eq!(version_in("cmake version 3.20.1\n").unwrap(), "3.20.1");
        assert_eq!(version_in("gcc (Debian 14.2.0-19) 14.2.0").unwrap(), "14.2.0");
    }
    #[test]
    fn sizes() {
        assert_eq!(parse_size("2G"), Some(2 << 30));
        assert_eq!(parse_size("1.5KiB"), Some(1536));
        assert_eq!(parse_size("lots"), None);
    }
    #[test]
    fn edit_distance() {
        assert_eq!(distance(b"biuld", b"build"), 2);
        assert_eq!(distance(b"tets", b"test"), 2);
        assert_eq!(distance(b"a", b""), 1);
    }
}
