//! Running recipes: process control, the jobserver, signals and output capture.
use crate::output::Pipe;
use crate::state::*;
use crate::util::*;
use std::rc::Rc;
use std::sync::atomic::{AtomicI32, Ordering};
use std::time::{Duration, Instant};

static SIGNALLED: AtomicI32 = AtomicI32::new(0);
extern "C" fn on_fatal(sig: i32) {
    // a second signal means "now"
    if SIGNALLED.swap(sig, Ordering::SeqCst) != 0 {
        unsafe {
            libc::signal(sig, libc::SIG_DFL);
            libc::raise(sig);
        }
    }
}
extern "C" fn on_child(_: i32) {}
const FATAL: [i32; 6] = [libc::SIGHUP, libc::SIGINT, libc::SIGQUIT, libc::SIGTERM, libc::SIGXCPU, libc::SIGXFSZ];

pub struct Job {
    pub file: FileId,
    cmds: Rc<Cmds>,
    /// (text, flags, line offset)
    lines: Vec<(Bytes, u8, usize)>,
    idx: usize,
    pid: i32,
    ctx: Option<Pipe>,
    noerror: bool,
    shell: Bytes,
    shflags: Bytes,
    shflags_default: bool,
    env: [Option<Rc<Vec<std::ffi::CString>>>; 2],
    good_stdin: bool,
    pub started: Instant,
    pub lane: usize,
    pub pool: Option<Str>,
    deadline: Option<Instant>,
    timeout: Option<Duration>,
    timed_out: u8,
    retries: u32,
    pgroup: bool,
    pub attempt: u32,
    dontcare: bool,
    logged: bool,
    /// keep the output in `ctx` until the end, whatever -O says
    pub capture: bool,
    pub text: Bytes,
    /// words put in front of each command: the helper that applies .WORKDIR and friends
    wrap: Vec<Bytes>,
    pass_env: Option<Vec<Bytes>>,
}

pub struct JobServer {
    r: i32,
    w: i32,
    master: bool,
    fifo: Option<Bytes>,
}

#[derive(Default)]
pub struct Jobs {
    pub running: Vec<Job>,
    pub slots: u32,
    pub tokens: usize,
    pub js: Option<JobServer>,
    pub dying: bool,
    pub orig_mask: Option<libc::sigset_t>,
    pub waiting_said: bool,
}

const SH_CMDS: &[&[u8]] = &[
    b".", b":", b"alias", b"bg", b"break", b"case", b"cd", b"command", b"continue", b"eval", b"exec", b"exit",
    b"export", b"fc", b"fg", b"for", b"getopts", b"hash", b"if", b"jobs", b"login", b"logout", b"read", b"readonly",
    b"return", b"set", b"shift", b"test", b"times", b"trap", b"type", b"ulimit", b"umask", b"unalias", b"unset",
    b"wait", b"while",
];

/// Split like a shell would for simple words: quotes and backslashes only.
pub fn shell_words(t: &[u8]) -> Vec<Bytes> {
    let mut out = Vec::new();
    let mut cur: Option<Bytes> = None;
    let mut i = 0;
    while i < t.len() {
        let c = t[i];
        match c {
            b'\'' | b'"' => {
                let w = cur.get_or_insert_with(Vec::new);
                i += 1;
                while i < t.len() && t[i] != c {
                    if c == b'"' && t[i] == b'\\' && i + 1 < t.len() && matches!(t[i + 1], b'"' | b'\\' | b'$' | b'`') {
                        i += 1
                    }
                    w.push(t[i]);
                    i += 1
                }
            }
            b'\\' if i + 1 < t.len() => {
                i += 1;
                cur.get_or_insert_with(Vec::new).push(t[i])
            }
            c if space(c) => out.extend(cur.take()),
            c => cur.get_or_insert_with(Vec::new).push(c),
        }
        i += 1
    }
    out.extend(cur);
    out
}

/// Try to run a line without a shell; `None` when it needs one.
fn direct_argv(l: &[u8]) -> Option<Vec<Bytes>> {
    let mut out: Vec<Bytes> = Vec::new();
    let mut cur: Option<Bytes> = None;
    let mut i = 0;
    let mut assign_ok = true;
    while i < l.len() {
        let c = l[i];
        match c {
            b'\'' => {
                let w = cur.get_or_insert_with(Vec::new);
                i += 1;
                loop {
                    match l.get(i) {
                        None => return None,
                        Some(b'\'') => break,
                        // a quoted backslash-newline needs the shell's eyes
                        Some(b'\n') => return None,
                        Some(&x) => w.push(x),
                    }
                    i += 1
                }
            }
            b'\\' => {
                i += 1;
                match l.get(i) {
                    None => return None,
                    // a line continuation vanishes, exactly as it would in the shell
                    Some(b'\n') => {}
                    Some(&x) => cur.get_or_insert_with(Vec::new).push(x),
                }
            }
            b'#' | b';' | b'"' | b'*' | b'?' | b'[' | b']' | b'&' | b'|' | b'<' | b'>' | b'(' | b')' | b'{' | b'}'
            | b'$' | b'`' | b'^' | b'~' | b'!' | b'\n' => return None,
            b'=' if assign_ok && out.is_empty() => return None,
            b' ' | b'\t' => {
                if let Some(w) = cur.take() {
                    if out.is_empty() && SH_CMDS.contains(&&w[..]) {
                        return None;
                    }
                    assign_ok = false;
                    out.push(w)
                }
            }
            _ => cur.get_or_insert_with(Vec::new).push(c),
        }
        i += 1
    }
    if let Some(w) = cur {
        if out.is_empty() && SH_CMDS.contains(&&w[..]) {
            return None;
        }
        out.push(w)
    }
    Some(out)
}

fn is_posix_shell(sh: &[u8]) -> bool {
    matches!(basename(sh), b"sh" | b"bash" | b"dash" | b"ksh" | b"rksh" | b"zsh" | b"ash")
}

pub fn build_argv(line: &[u8], shell: &[u8], flags: &[u8]) -> Option<Vec<Bytes>> {
    let l = ltrim(line);
    if l.is_empty() {
        return None;
    }
    let simple_flags = matches!(trim(flags), b"-c" | b"-ec");
    if shell == b"/bin/sh" && simple_flags {
        if let Some(v) = direct_argv(l) {
            // nothing but continuations and blanks: no command at all
            return (!v.is_empty()).then_some(v);
        }
    }
    let mut v = shell_words(shell);
    v.extend(shell_words(flags));
    v.push(l.to_vec());
    Some(v)
}

fn take_flags(l: &[u8]) -> (&[u8], u8) {
    let mut f = 0;
    let mut p = l;
    while let [c, r @ ..] = p {
        match c {
            b'@' => f |= F_SILENT,
            b'-' => f |= F_NOERROR,
            b'+' => f |= F_RECURSE,
            c if blank(*c) || *c == 0x0b || *c == 0x0c => {}
            _ => break,
        }
        p = r
    }
    (p, f)
}

/// Prepare recipe text for expansion: drop recipe prefixes after continuations, and join
/// continuations that fall inside a variable reference.
fn prep_line(l: &[u8], prefix: u8) -> Bytes {
    if !l.contains(&b'\n') {
        return l.to_vec();
    }
    let mut o = Vec::with_capacity(l.len());
    let mut i = 0;
    let mut close: Vec<u8> = Vec::new();
    while i < l.len() {
        let c = l[i];
        if c == b'\\' && l.get(i + 1) == Some(&b'\n') && o.iter().rev().take_while(|&&c| c == b'\\').count() % 2 == 0 {
            if close.is_empty() {
                o.extend_from_slice(b"\\\n");
                i += 2;
                if l.get(i) == Some(&prefix) {
                    i += 1
                }
            } else {
                i += 2;
                while i < l.len() && blank(l[i]) {
                    i += 1
                }
                while o.last().is_some_and(|c| blank(*c)) {
                    o.pop();
                }
                o.push(b' ')
            }
            continue;
        }
        if c == b'\n' && l.get(i + 1) == Some(&prefix) && close.is_empty() {
            o.push(c);
            i += 2;
            continue;
        }
        if c == b'$' && i + 1 < l.len() {
            match l[i + 1] {
                b'(' => close.push(b')'),
                b'{' => close.push(b'}'),
                _ => {}
            }
            o.push(c);
            o.push(l[i + 1]);
            i += 2;
            continue;
        }
        if let Some(&x) = close.last() {
            if c == x {
                close.pop();
            } else if (c == b'(' && x == b')') || (c == b'{' && x == b'}') {
                close.push(x)
            }
        }
        o.push(c);
        i += 1
    }
    o
}

/// Split at newlines not escaped by a backslash.
fn split_lines(t: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut b = 0;
    for i in 0..t.len() {
        if t[i] == b'\n' && t[b..i].iter().rev().take_while(|&&c| c == b'\\').count() % 2 == 0 {
            out.push(&t[b..i]);
            b = i + 1
        }
    }
    if b < t.len() {
        out.push(&t[b..])
    }
    out
}

pub fn c_env(e: Vec<(Bytes, Bytes)>) -> Vec<std::ffi::CString> {
    e.into_iter().map(|(k, v)| cstr(&[&k[..], b"=", &v].concat())).collect()
}

fn find_prog(name: &[u8], env: &[std::ffi::CString]) -> Result<Bytes, i32> {
    if name.contains(&b'/') {
        return Ok(name.to_vec());
    }
    let p = env.iter().find_map(|e| e.as_bytes().strip_prefix(b"PATH=")).unwrap_or(b"/bin:/usr/bin");
    let mut err = libc::ENOENT;
    for d in p.split(|&c| c == b':') {
        let f = [if d.is_empty() { b"." } else { d }, b"/", name].concat();
        let c = cstr(&f);
        unsafe {
            let mut st: libc::stat = std::mem::zeroed();
            if libc::stat(c.as_ptr(), &mut st) != 0 {
                continue;
            }
            if st.st_mode & libc::S_IFMT == libc::S_IFDIR || libc::access(c.as_ptr(), libc::X_OK) != 0 {
                err = libc::EACCES;
                continue;
            }
        }
        return Ok(f);
    }
    Err(err)
}

pub struct Spawn<'a> {
    pub argv: &'a [Bytes],
    pub env: &'a [std::ffi::CString],
    pub stdin: Option<i32>,
    pub out: Option<i32>,
    pub err: Option<i32>,
    pub pgroup: bool,
}

pub fn spawn(s: Spawn) -> Result<i32, i32> {
    let prog = find_prog(&s.argv[0], s.env)?;
    let go = |prog: &[u8], argv: &[Bytes]| -> Result<i32, i32> {
        let p = cstr(prog);
        let a: Vec<_> = argv.iter().map(|x| cstr(x)).collect();
        let mut ap: Vec<*mut libc::c_char> = a.iter().map(|x| x.as_ptr() as *mut _).collect();
        ap.push(std::ptr::null_mut());
        let mut ep: Vec<*mut libc::c_char> = s.env.iter().map(|x| x.as_ptr() as *mut _).collect();
        ep.push(std::ptr::null_mut());
        unsafe {
            let mut fa: libc::posix_spawn_file_actions_t = std::mem::zeroed();
            libc::posix_spawn_file_actions_init(&mut fa);
            for (from, to) in [(s.stdin, 0), (s.out, 1), (s.err, 2)] {
                if let Some(f) = from {
                    libc::posix_spawn_file_actions_adddup2(&mut fa, f, to);
                }
            }
            let mut at: libc::posix_spawnattr_t = std::mem::zeroed();
            libc::posix_spawnattr_init(&mut at);
            let mut none: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&mut none);
            libc::posix_spawnattr_setsigmask(&mut at, &none);
            let mut fl = libc::POSIX_SPAWN_SETSIGMASK as i32;
            if s.pgroup {
                fl |= libc::POSIX_SPAWN_SETPGROUP as i32;
                libc::posix_spawnattr_setpgroup(&mut at, 0);
            }
            libc::posix_spawnattr_setflags(&mut at, fl as _);
            let mut pid = 0;
            let r = libc::posix_spawn(&mut pid, p.as_ptr(), &fa, &at, ap.as_ptr(), ep.as_ptr());
            libc::posix_spawn_file_actions_destroy(&mut fa);
            libc::posix_spawnattr_destroy(&mut at);
            if r == 0 {
                Ok(pid)
            } else {
                Err(r)
            }
        }
    };
    match go(&prog, s.argv) {
        Err(libc::ENOEXEC) => {
            // no #! line: treat it as a shell script
            let mut v = vec![b"/bin/sh".to_vec(), prog.clone()];
            v.extend_from_slice(&s.argv[1..]);
            go(b"/bin/sh", &v)
        }
        r => r,
    }
}

fn dev_null() -> i32 {
    use std::sync::OnceLock;
    static F: OnceLock<i32> = OnceLock::new();
    *F.get_or_init(|| unsafe { libc::open(c"/dev/null".as_ptr(), libc::O_RDONLY | libc::O_CLOEXEC) })
}

fn sig_name(s: i32) -> String {
    unsafe { std::ffi::CStr::from_ptr(libc::strsignal(s)).to_string_lossy().into_owned() }
}

impl Job {
    pub fn ctx_pipe(&self) -> Option<Pipe> {
        self.ctx
    }
    pub fn location(&self) -> Bytes {
        let off = self.lines.get(self.idx).map_or(0, |l| l.2);
        self.cmds.floc.as_ref().map(|f| [&f.file[..], format!(":{}", f.line + off).as_bytes()].concat()).unwrap_or(b"built-in rule".to_vec())
    }
}

impl Make {
    // ---- signals ------------------------------------------------------------------------

    pub fn init_signals(&mut self) {
        unsafe {
            let mut set: libc::sigset_t = std::mem::zeroed();
            let mut old: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&mut set);
            libc::sigaddset(&mut set, libc::SIGCHLD);
            libc::sigprocmask(libc::SIG_BLOCK, &set, &mut old);
            libc::sigdelset(&mut old, libc::SIGCHLD);
            self.jobs.orig_mask = Some(old);
            let mut a: libc::sigaction = std::mem::zeroed();
            a.sa_sigaction = on_child as *const () as usize;
            libc::sigaction(libc::SIGCHLD, &a, std::ptr::null_mut());
            for s in FATAL {
                let mut cur: libc::sigaction = std::mem::zeroed();
                libc::sigaction(s, std::ptr::null(), &mut cur);
                if cur.sa_sigaction != libc::SIG_IGN {
                    a.sa_sigaction = on_fatal as *const () as usize;
                    libc::sigaction(s, &a, std::ptr::null_mut());
                }
            }
        }
    }
    pub fn check_signal(&mut self) {
        let s = SIGNALLED.load(Ordering::Relaxed);
        if s != 0 && !self.jobs.dying {
            self.fatal_signal(s)
        }
    }
    pub fn signalled() -> bool {
        SIGNALLED.load(Ordering::Relaxed) != 0
    }
    fn fatal_signal(&mut self, sig: i32) -> ! {
        self.jobs.dying = true;
        for j in &self.jobs.running {
            // terminal signals already reached our process group, but not detached jobs
            if sig == libc::SIGTERM || sig == libc::SIGHUP || j.pgroup {
                unsafe { libc::kill(if j.pgroup { -j.pid } else { j.pid }, sig) };
            }
        }
        while !self.jobs.running.is_empty() {
            self.wait_children(None)
        }
        self.cleanup(true);
        unsafe {
            libc::signal(sig, libc::SIG_DFL);
            let mut none: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&mut none);
            libc::sigprocmask(libc::SIG_SETMASK, &none, std::ptr::null_mut());
            libc::raise(sig);
            libc::_exit(128 + sig)
        }
    }

    // ---- $(shell) -----------------------------------------------------------------------

    pub fn shell_and_flags(&mut self) -> (Bytes, Bytes, bool) {
        let sh = match self.lookup(b"SHELL") {
            Some(v) => self.expand_var(&v),
            None => b"/bin/sh".to_vec(),
        };
        let sh = if trim(&sh).is_empty() { b"/bin/sh".to_vec() } else { trim(&sh).to_vec() };
        match self.lookup(b".SHELLFLAGS") {
            Some(v) => {
                let d = v.borrow().origin == Origin::Default;
                (sh, self.expand_var(&v), d)
            }
            None => (sh, b"-c".to_vec(), true),
        }
    }

    /// Run a command synchronously, returning stdout and its `.SHELLSTATUS`.
    pub fn run_capture(&mut self, cmd: &[u8]) -> (Bytes, i32) {
        let (sh, fl, def) = self.shell_and_flags();
        let fl = if def { b"-c".to_vec() } else { fl };
        let Some(argv) = build_argv(cmd, &sh, &fl) else { return (Vec::new(), 0) };
        let env = c_env(self.shell_environment());
        let mut p = [0i32; 2];
        if unsafe { libc::pipe2(p.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
            let e = errno();
            self.fatal_here(format!("pipe: {}", strerror(e)))
        }
        let err = self.out.cur.map(|c| c.err);
        let r = spawn(Spawn { argv: &argv, env: &env, stdin: None, out: Some(p[1]), err, pgroup: false });
        unsafe { libc::close(p[1]) };
        let pid = match r {
            Ok(pid) => pid,
            Err(e) => {
                unsafe { libc::close(p[0]) };
                self.err(None, [&argv[0][..], b": ", strerror(e).as_bytes()].concat());
                return (Vec::new(), 127);
            }
        };
        let mut out: Bytes = Vec::new();
        let mut buf = [0u8; 16384];
        loop {
            let n = unsafe { libc::read(p[0], buf.as_mut_ptr() as *mut _, buf.len()) };
            if n > 0 {
                out.extend_from_slice(&buf[..n as usize])
            } else if n == 0 {
                break;
            } else if errno() != libc::EINTR {
                break;
            } else if Self::signalled() {
                unsafe { libc::kill(pid, libc::SIGTERM) };
                break;
            }
        }
        unsafe { libc::close(p[0]) };
        let mut st = 0;
        while unsafe { libc::waitpid(pid, &mut st, 0) } < 0 && errno() == libc::EINTR {}
        self.check_signal();
        let code = if libc::WIFSIGNALED(st) { 128 + libc::WTERMSIG(st) } else { libc::WEXITSTATUS(st) };
        (out, code)
    }

    // ---- jobserver ----------------------------------------------------------------------

    /// Decide on job slots, joining or creating a jobserver.
    pub fn init_jobs(&mut self) {
        if let Some(st) = &self.o.jobserver_style {
            if st != "pipe" && st != "fifo" {
                let m = format!("unknown jobserver auth style '{st}'");
                self.fatal(None, m)
            }
        }
        let forced = self.o.jobs.src != Src::Env && self.o.jobs.v.is_some();
        if let Some(a) = self.o.jobserver_auth.clone().filter(|_| self.jobs.js.is_none()) {
            if forced {
                if self.restarts == 0 && self.o.jobs.v != Some(1) {
                    let n = self.o.jobs.v.unwrap();
                    self.err(None, format!("warning: -j{n} forced in submake: resetting jobserver mode"));
                }
                self.o.jobserver_auth = None;
            } else if let Some(js) = self.join(&a) {
                self.jobs.js = Some(js);
            } else {
                self.err(None, "warning: jobserver unavailable: using -j1 (add '+' to parent make rule)");
                self.o.jobserver_auth = None;
                self.o.jobs.v = Some(1);
            }
        }
        self.jobs.slots = match self.o.jobs.v {
            None => 1,
            Some(n) => n,
        };
        if self.jobs.js.is_none() && self.jobs.slots > 1 {
            self.start_jobserver()
        }
        if self.jobs.js.is_some() && self.jobs.slots <= 1 && self.o.jobs.src == Src::Env {
            self.jobs.slots = 2
        }
        self.after_flags_change(false);
    }
    fn join(&mut self, a: &str) -> Option<JobServer> {
        if let Some(p) = a.strip_prefix("fifo:") {
            let c = cstr(p.as_bytes());
            let fd = unsafe { libc::open(c.as_ptr(), libc::O_RDWR | libc::O_NONBLOCK | libc::O_CLOEXEC) };
            if fd < 0 {
                let e = errno();
                self.err(None, format!("cannot open jobserver {p}: {}", strerror(e)));
                return None;
            }
            return Some(JobServer { r: fd, w: fd, master: false, fifo: None });
        }
        let (r, w) = a.split_once(',')?;
        let (r, w): (i32, i32) = (r.parse().ok()?, w.parse().ok()?);
        if r < 0 || unsafe { libc::fcntl(r, libc::F_GETFD) < 0 || libc::fcntl(w, libc::F_GETFD) < 0 } {
            return None;
        }
        // a private description lets us read without blocking the other clients
        let c = cstr(format!("/proc/self/fd/{r}").as_bytes());
        let mine = unsafe { libc::open(c.as_ptr(), libc::O_RDONLY | libc::O_NONBLOCK | libc::O_CLOEXEC) };
        set_cloexec(r, true);
        set_cloexec(w, true);
        self.jobs_pipe_keep(r, w);
        Some(JobServer { r: if mine >= 0 { mine } else { r }, w, master: false, fifo: None })
    }
    /// Take charge of an inherited pipe jobserver before anything is spawned, so only
    /// recursive makes get to see it.
    pub fn adopt_pipe(&mut self) {
        let Some((r, w)) = self.o.jobserver_auth.as_deref().and_then(|a| a.split_once(',')) else { return };
        if let (Ok(r), Ok(w)) = (r.parse::<i32>(), w.parse::<i32>()) {
            if r >= 0 && unsafe { libc::fcntl(r, libc::F_GETFD) >= 0 && libc::fcntl(w, libc::F_GETFD) >= 0 } {
                set_cloexec(r, true);
                set_cloexec(w, true);
                self.jobs_pipe_keep(r, w)
            }
        }
    }
    fn jobs_pipe_keep(&mut self, r: i32, w: i32) {
        self.feat.pipe_fds = Some((r, w))
    }
    fn start_jobserver(&mut self) {
        let n = self.jobs.slots as usize - 1;
        let mut js = None;
        if self.o.jobserver_style.as_deref() != Some("pipe") {
            let p = [&crate::output::tmpdir()[..], format!("/GMfifo{}", std::process::id()).as_bytes()].concat();
            let c = cstr(&p);
            let fd = unsafe {
                if libc::mkfifo(c.as_ptr(), 0o600) == 0 {
                    libc::open(c.as_ptr(), libc::O_RDWR | libc::O_NONBLOCK | libc::O_CLOEXEC)
                } else {
                    -1
                }
            };
            if fd >= 0 {
                self.o.jobserver_auth = Some(format!("fifo:{}", lossy(&p)));
                js = Some(JobServer { r: fd, w: fd, master: true, fifo: Some(p) });
            } else {
                let e = errno();
                self.err(None, [b"jobserver mkfifo: ", &p[..], b": ", strerror(e).as_bytes()].concat());
            }
        }
        if js.is_none() {
            let mut p = [0i32; 2];
            if unsafe { libc::pipe2(p.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
                let e = errno();
                self.fatal(None, format!("creating jobs pipe: {}", strerror(e)))
            }
            let c = cstr(format!("/proc/self/fd/{}", p[0]).as_bytes());
            let mine = unsafe { libc::open(c.as_ptr(), libc::O_RDONLY | libc::O_NONBLOCK | libc::O_CLOEXEC) };
            self.feat.pipe_fds = Some((p[0], p[1]));
            self.o.jobserver_auth = Some(format!("{},{}", p[0], p[1]));
            js = Some(JobServer { r: if mine >= 0 { mine } else { p[0] }, w: p[1], master: true, fifo: None })
        }
        let js = js.unwrap();
        write_all_fd(js.w, &vec![b'+'; n]);
        self.jobs.js = Some(js);
    }
    /// MAKEFLAGS as a particular child should see it.
    pub fn child_makeflags(&mut self, v: Bytes, recursive: bool) -> Bytes {
        if recursive || self.feat.pipe_fds.is_none() {
            return v;
        }
        match (&self.o.jobserver_auth, find(&v, b"--jobserver-auth=")) {
            (Some(a), Some(i)) if !a.starts_with("fifo:") => {
                let e = i + 17 + a.len();
                [&v[..i], b"--jobserver-auth=-2,-2", v.get(e..).unwrap_or(b"")].concat()
            }
            _ => v,
        }
    }
    fn release_tokens(&mut self, live: usize) {
        let need = live.saturating_sub(1);
        if let Some(js) = &self.jobs.js {
            while self.jobs.tokens > need {
                write_all_fd(js.w, b"+");
                self.jobs.tokens -= 1
            }
        }
    }
    pub fn shutdown_jobserver(&mut self) {
        self.release_tokens(0);
        if let Some(js) = self.jobs.js.take() {
            if js.master {
                if let Some(f) = &js.fifo {
                    let _ = std::fs::remove_file(path(f));
                }
            }
            unsafe {
                libc::close(js.r);
                if js.w != js.r && js.master {
                    libc::close(js.w);
                }
            }
        }
    }

    fn load_too_high(&self) -> bool {
        if self.jobs.running.is_empty() {
            return false;
        }
        if self.memory_low() {
            return true;
        }
        let Some(max) = self.o.load.v.filter(|m| *m > 0.0) else { return false };
        let Ok(t) = std::fs::read_to_string("/proc/loadavg") else { return false };
        let mut w = t.split_whitespace();
        let avg: f64 = w.next().and_then(|x| x.parse().ok()).unwrap_or(0.0);
        let run: f64 = w.nth(2).and_then(|x| x.split('/').next()).and_then(|x| x.parse().ok()).unwrap_or(0.0);
        avg.max(run - 1.0) >= max
    }

    /// Block until another recipe may start.
    fn acquire_slot(&mut self, pool: Option<&Str>) {
        loop {
            self.check_signal();
            self.reap();
            if self.feat.deadline.is_some_and(|d| Instant::now() >= d.0) {
                let t = crate::ext::fmt_dur(self.feat.deadline.unwrap().1);
                self.fatal(None, format!("deadline of {t} passed"))
            }
            if let Some(p) = pool {
                let lim = self.feat.pools.get(p).copied().unwrap_or(usize::MAX);
                if self.jobs.running.iter().filter(|j| j.pool.as_ref() == Some(p)).count() >= lim {
                    self.wait_children(None);
                    continue;
                }
            }
            let n = self.jobs.running.len();
            if n == 0 {
                return;
            }
            if self.load_too_high() {
                self.wait_children(Some(Duration::from_millis(500)));
                continue;
            }
            if let Some(js) = &self.jobs.js {
                if n < self.jobs.tokens + 1 {
                    return;
                }
                let mut b = [0u8; 1];
                let r = unsafe { libc::read(js.r, b.as_mut_ptr() as *mut _, 1) };
                if r == 1 {
                    self.jobs.tokens += 1;
                    return;
                }
                self.wait_event(true, None);
                continue;
            }
            if self.jobs.slots == 0 || n < self.jobs.slots as usize {
                return;
            }
            self.wait_children(None)
        }
    }

    // ---- waiting ------------------------------------------------------------------------

    /// Sleep until a child exits, a token appears, a deadline passes or a signal arrives.
    fn wait_event(&mut self, token: bool, max: Option<Duration>) {
        let now = Instant::now();
        let mut left = max;
        if let Some((d, t)) = self.feat.deadline {
            if d <= now {
                for j in self.jobs.running.iter_mut().filter(|j| j.deadline.map_or(true, |x| x > now) && j.timed_out == 0) {
                    j.deadline = Some(now);
                    j.timeout = Some(t);
                    j.retries = 0
                }
            } else {
                left = Some(left.map_or(d - now, |l| l.min(d - now)))
            }
        }
        for j in &mut self.jobs.running {
            if let Some(d) = j.deadline {
                if d <= now {
                    let sig = if j.timed_out == 0 { libc::SIGTERM } else { libc::SIGKILL };
                    unsafe { libc::kill(if j.pgroup { -j.pid } else { j.pid }, sig) };
                    j.timed_out += 1;
                    j.deadline = Some(now + Duration::from_secs(2));
                }
                let d = j.deadline.unwrap().saturating_duration_since(now);
                left = Some(left.map_or(d, |l| l.min(d)))
            }
        }
        unsafe {
            let mut mask = self.jobs.orig_mask.unwrap();
            libc::sigdelset(&mut mask, libc::SIGCHLD);
            // hold fatal signals until we are inside pselect
            let mut hold: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&mut hold);
            for s in FATAL {
                libc::sigaddset(&mut hold, s);
            }
            let mut before: libc::sigset_t = std::mem::zeroed();
            libc::sigprocmask(libc::SIG_BLOCK, &hold, &mut before);
            if !Self::signalled() || self.jobs.dying {
                let mut set: libc::fd_set = std::mem::zeroed();
                libc::FD_ZERO(&mut set);
                let mut n = 0;
                if token {
                    if let Some(js) = &self.jobs.js {
                        libc::FD_SET(js.r, &mut set);
                        n = js.r + 1
                    }
                }
                let ts = left.map(|d| libc::timespec { tv_sec: d.as_secs() as _, tv_nsec: d.subsec_nanos() as _ });
                let tp = ts.as_ref().map_or(std::ptr::null(), |t| t as *const _);
                libc::pselect(n, &mut set, std::ptr::null_mut(), std::ptr::null_mut(), tp, &mask);
            }
            libc::sigprocmask(libc::SIG_SETMASK, &before, std::ptr::null_mut());
        }
        if !self.jobs.dying {
            self.check_signal()
        }
    }
    /// Collect finished children without blocking; true when any finished.
    pub fn reap(&mut self) -> bool {
        let mut any = false;
        loop {
            let mut st = 0;
            let pid = unsafe { libc::waitpid(-1, &mut st, libc::WNOHANG) };
            if pid <= 0 {
                return any;
            }
            if let Some(i) = self.jobs.running.iter().position(|j| j.pid == pid) {
                any = true;
                let j = self.jobs.running.swap_remove(i);
                self.line_done(j, st)
            }
        }
    }
    /// Block until at least one child finishes (or `max` passes).
    pub fn wait_children(&mut self, max: Option<Duration>) {
        while !self.jobs.running.is_empty() {
            if self.reap() {
                return;
            }
            self.wait_event(false, max);
            if max.is_some() {
                self.reap();
                return;
            }
        }
    }

    // ---- running recipes ----------------------------------------------------------------

    /// The recipe split into lines with their prefix flags, computed once.
    pub fn chop(&self, c: &Cmds) -> Rc<Vec<(Bytes, u8)>> {
        if let Some(l) = &*c.lines.borrow() {
            return l.clone();
        }
        let mut v = Vec::new();
        let raw: Vec<&[u8]> = if self.one_shell {
            vec![c.text.strip_suffix(b"\n").unwrap_or(&c.text)]
        } else {
            split_lines(&c.text)
        };
        for l in raw {
            let (_, mut f) = take_flags(l);
            if find(l, b"$(MAKE)").is_some() || find(l, b"${MAKE}").is_some() {
                f |= F_RECURSE
            }
            v.push((prep_line(l, c.prefix), f))
        }
        let r = Rc::new(v);
        *c.lines.borrow_mut() = Some(r.clone());
        r
    }

    /// Expand a target's recipe into runnable lines.
    pub fn expand_recipe(&mut self, f: FileId, c: &Cmds) -> Vec<(Bytes, u8, usize)> {
        let chopped = self.chop(c);
        let saved = self.expanding_floc.take();
        let mut out = Vec::new();
        let mut off = 0;
        let mut plain = false;
        for (l, fl) in chopped.iter() {
            self.expanding_floc = c.floc.as_ref().map(|x| Floc { file: x.file.clone(), line: x.line + off });
            let e = if l.contains(&b'$') { self.in_file_scope(Some(f), |m| m.expand(l)) } else { l.clone() };
            if self.one_shell {
                let (_, f2) = take_flags(&e);
                let sh = self.in_file_scope(Some(f), |m| m.shell_and_flags().0);
                let mut t: Bytes = Vec::new();
                for (i, x) in e.split(|&c| c == b'\n').enumerate() {
                    if i > 0 {
                        t.push(b'\n')
                    }
                    let (r, fx) = take_flags(x);
                    t.extend_from_slice(if fx != 0 && (i == 0 || is_posix_shell(&sh)) { r } else { x })
                }
                plain |= (fl | f2) & F_RECURSE == 0;
                out.push((t, fl | f2, off));
            } else {
                let mut fx = *fl;
                for x in split_lines(&e) {
                    let (r, f2) = take_flags(x);
                    fx |= f2;
                    if !trim(r).is_empty() {
                        out.push((r.to_vec(), fl | f2, off))
                    }
                }
                plain |= fx & F_RECURSE == 0
            }
            off += 1 + l.iter().filter(|&&c| c == b'\n').count();
        }
        self.expanding_floc = saved;
        // under -n a target counts as remade unless its whole recipe is recursive makes
        if plain {
            self.files[f].touched = true
        }
        out
    }

    /// Start a target's recipe. On return the file is Running or Finished.
    pub fn execute(&mut self, f: FileId) {
        let c = self.files[f].cmds.clone().unwrap();
        self.files[f].started = true;
        if self.files[f].loaded {
            self.unload_for_rebuild(f)
        }
        let blank_recipe = self.chop(&c).iter().all(|(l, _)| trim(take_flags(l).0).is_empty());
        if blank_recipe {
            self.files[f].status = Status::Success;
            self.files[f].ran = true;
            self.files[f].touched |= self.chop(&c).iter().any(|l| l.1 & F_RECURSE == 0);
            return self.finished(f);
        }
        self.in_file_scope(Some(f), |m| m.set_automatic(f, false));
        for p in std::iter::once(f).chain(self.files[f].also_make.clone()) {
            self.files[p].state = CState::Running;
            self.files[p].mtime_before = self.files[p].mtime;
        }
        self.files[f].ran = true;
        let capture = self.captures(f);
        let ctx = if capture {
            // one file for both streams keeps the log in order
            let same = std::mem::replace(&mut self.out.same_file, true);
            let c = self.force_ctx();
            self.out.same_file = same;
            c
        } else {
            self.new_ctx()
        };
        let next = ctx.or(self.out.cur);
            let saved = std::mem::replace(&mut self.out.cur, next);
        if !self.o.just_print && !self.o.question && !self.o.touch && self.before_recipe(f) {
            // restored from the build cache
            self.out.cur = saved;
            if let Some(c) = ctx {
                self.close_ctx(c)
            }
            self.files[f].status = Status::Success;
            return self.finished(f);
        }
        let lines = self.expand_recipe(f, &c);
        let (shell, shflags, def) = self.in_file_scope(Some(f), |m| m.shell_and_flags());
        let lim = self.limits(f);
        self.out.cur = saved;
        let runs = !(self.o.just_print || self.o.question || self.o.touch) || lines.iter().any(|l| l.1 & F_RECURSE != 0);
        if runs && !lines.is_empty() {
            self.confirm(f);
            self.acquire_slot(lim.pool.as_ref());
        }
        if runs {
            self.rec_start(f, &lines)
        }
        let lane = (0..).find(|n| !self.jobs.running.iter().any(|j| j.lane == *n)).unwrap();
        let j = Job {
            file: f,
            cmds: c,
            lines,
            idx: 0,
            pid: 0,
            ctx,
            noerror: false,
            shell,
            shflags,
            shflags_default: def,
            env: [None, None],
            good_stdin: false,
            started: Instant::now(),
            lane,
            pool: lim.pool,
            deadline: None,
            timeout: lim.timeout,
            timed_out: 0,
            retries: lim.retries,
            pgroup: lim.timeout.is_some() || self.o.on("fail-fast") || self.o.on("deadline"),
            attempt: 0,
            dontcare: self.files[f].dontcare,
            logged: false,
            capture: capture && ctx.is_some(),
            text: Vec::new(),
            wrap: self.wrapper(f),
            pass_env: self.pass_env(f),
        };
        self.progress(f);
        self.run_lines(j);
        if self.jobs.slots == 1 && self.jobs.js.is_none() || self.not_parallel {
            while self.files[f].state == CState::Running {
                self.wait_children(None)
            }
        }
    }

    /// Advance a job to its next process, or finish it.
    fn run_lines(&mut self, mut j: Job) {
        loop {
            if j.idx >= j.lines.len() {
                return self.finalize(j, Status::Success);
            }
            let (text, flags, _) = j.lines[j.idx].clone();
            let rec = flags & F_RECURSE != 0;
            j.noerror = flags & F_NOERROR != 0;
            if self.o.touch && !rec {
                j.idx += 1;
                continue;
            }
            let fl: &[u8] = if j.shflags_default {
                if self.posix && !j.noerror && !self.o.ignore_errors && !self.ignore_all && !self.feat.ignore.contains(&j.file) {
                    b"-ec"
                } else {
                    b"-c"
                }
            } else {
                &j.shflags
            };
            let Some(argv) = build_argv(&text, &j.shell, fl) else {
                j.idx += 1;
                continue;
            };
            if self.o.question && !rec {
                return self.finalize(j, Status::Question);
            }
            if self.o.explain && self.o.just_print {
                // the reason was already given; run nothing, not even sub-makes
                self.files[j.file].touched = true;
                self.commands_started += 1;
                let root = self.files[j.file].root;
                if let Some(g) = self.goals.get_mut(root) {
                    g.changed = true
                }
                j.idx += 1;
                continue;
            }
            let silent = self.o.is_silent() || self.silent_all || flags & F_SILENT != 0 || self.feat.silent.contains(&j.file);
            // recursive makes keep their own output in order, so don't buffer around them
            let mode = self.sync_mode();
            let sync = j.ctx.is_some() && (mode == Sync::Recurse || !rec || j.capture);
            if let (false, Some(c)) = (sync, j.ctx) {
                self.dump_ctx(c)
            }
            if self.o.just_print || !silent || self.o.dbg('p') {
                let saved = std::mem::replace(&mut self.out.cur, if sync { j.ctx } else { None });
                let m = [&text[..], b"\n"].concat();
                self.sout(&m);
                self.out.cur = saved;
            }
            self.commands_started += 1;
            if !rec {
                self.files[j.file].touched = true
            }
            let root = self.files[j.file].root;
            if let Some(g) = self.goals.get_mut(root) {
                g.changed = true
            }
            let trivial = argv.len() >= 3 && argv[0] == b"/bin/sh" && trim(&argv[argv.len() - 1]) == b":";
            if (self.o.just_print && !rec) || trivial {
                j.idx += 1;
                if mode == Sync::Line && !j.capture {
                    if let Some(c) = j.ctx {
                        self.dump_ctx(c)
                    }
                }
                continue;
            }
            let ei = rec as usize;
            if j.env[ei].is_none() {
                let mut e = self.environment(Some(j.file), rec);
                if let Some(keep) = &j.pass_env {
                    self.strip_env(&mut e, keep)
                }
                j.env[ei] = Some(Rc::new(c_env(e)))
            }
            let env = j.env[ei].clone().unwrap();
            let argv = if j.wrap.is_empty() { argv } else { j.wrap.iter().cloned().chain(argv).collect() };
            let busy = self.jobs.running.iter().any(|x| x.good_stdin);
            j.good_stdin = !busy;
            if rec {
                if let Some((r, w)) = self.feat.pipe_fds {
                    set_cloexec(r, false);
                    set_cloexec(w, false)
                }
            }
            let r = spawn(Spawn {
                argv: &argv,
                env: &env,
                stdin: busy.then(dev_null),
                out: if sync { j.ctx.map(|c| c.out) } else { None },
                err: if sync { j.ctx.map(|c| c.err) } else { None },
                pgroup: j.pgroup,
            });
            if rec {
                if let Some((r, w)) = self.feat.pipe_fds {
                    set_cloexec(r, true);
                    set_cloexec(w, true)
                }
            }
            match r {
                Ok(pid) => {
                    j.pid = pid;
                    j.deadline = j.timeout.map(|t| Instant::now() + t);
                    j.timed_out = 0;
                    if self.o.dbg('j') {
                        let n = self.files[j.file].name.clone();
                        self.sout(&[b"Putting child ", format!("{pid}").as_bytes(), b" (", &n[..], b") on the chain.\n"].concat())
                    }
                    self.jobs.running.push(j);
                    return;
                }
                Err(e) => {
                    let saved = std::mem::replace(&mut self.out.cur, j.ctx.filter(|_| sync));
                    self.err(None, [&argv[0][..], b": ", strerror(e).as_bytes()].concat());
                    self.out.cur = saved;
                    match self.judge(j, 127, 0, false) {
                        Some(n) => j = n,
                        None => return,
                    }
                }
            }
        }
    }

    /// Handle a line's exit status; returns the job when it should continue.
    fn judge(&mut self, mut j: Job, code: i32, sig: i32, core: bool) -> Option<Job> {
        self.cmd_generation += 1;
        if self.sync_mode() == Sync::Line && !j.capture {
            if let Some(c) = j.ctx {
                self.log_output(j.file, c.out, !std::mem::replace(&mut j.logged, true));
                self.dump_ctx(c)
            }
        }
        if code == 0 && sig == 0 {
            j.idx += 1;
            j.attempt = 0;
            return Some(j);
        }
        let ignore = sig == 0 && j.timed_out == 0
            && (j.noerror || self.o.ignore_errors || self.ignore_all || self.feat.ignore.contains(&j.file));
        if !ignore && j.attempt < j.retries && !self.jobs.dying {
            j.attempt += 1;
            let n = self.files[j.file].name.clone();
            let next = j.ctx.or(self.out.cur);
            let saved = std::mem::replace(&mut self.out.cur, next);
            let m = format!("' failed; retry {} of {}", j.attempt, j.retries);
            self.err(None, [b"[", &n[..], b"] '", trim(&j.lines[j.idx].0), m.as_bytes()].concat());
            self.out.cur = saved;
            std::thread::sleep(Duration::from_millis(100 << j.attempt.min(6)));
            return Some(j);
        }
        // `make -q` in a sub-make reports "not up to date" with status 1
        if self.o.question && code == 1 && sig == 0 {
            self.finalize(j, Status::Question);
            return None;
        }
        if !j.dontcare || ignore {
            let next = j.ctx.or(self.out.cur);
            let saved = std::mem::replace(&mut self.out.cur, next);
            self.child_error(&j, code, sig, core, ignore);
            self.out.cur = saved;
        }
        if ignore {
            j.idx += 1;
            return Some(j);
        }
        if sig != 0 || self.delete_on_error || self.jobs.dying || j.timed_out > 0 {
            self.delete_targets(&j, false)
        }
        self.finalize(j, Status::Failed);
        None
    }

    fn line_done(&mut self, mut j: Job, st: i32) {
        let (code, sig) = if libc::WIFSIGNALED(st) { (0, libc::WTERMSIG(st)) } else { (libc::WEXITSTATUS(st), 0) };
        j.pid = 0;
        let core = libc::WIFSIGNALED(st) && libc::WCOREDUMP(st);
        if let Some(n) = self.judge(j, code, sig, core) {
            if self.jobs.dying && Self::signalled() {
                self.delete_targets(&n, true);
                return self.finalize(n, Status::Failed);
            }
            self.run_lines(n)
        }
    }

    fn child_error(&mut self, j: &Job, code: i32, sig: i32, core: bool, ignored: bool) {
        if ignored && self.o.is_silent() {
            return;
        }
        let off = j.lines.get(j.idx).map(|l| l.2).unwrap_or(0);
        let at: Bytes = match &j.cmds.floc {
            Some(f) => [&f.file[..], format!(":{}", f.line + off).as_bytes()].concat(),
            None => b"<builtin>".to_vec(),
        };
        let what = if j.timed_out > 0 {
            format!("Timed out after {}", crate::ext::fmt_dur(j.timeout.unwrap_or_default()))
        } else if sig != 0 {
            format!("{}{}", sig_name(sig), if core { " (core dumped)" } else { "" })
        } else {
            format!("Error {code}{}", if ignored { " (ignored)" } else { "" })
        };
        let n = self.files[j.file].name.clone();
        self.goal_error(j.file);
        let post = match self.o.shuffle.v.as_deref() {
            Some(s) if s != "none" => format!(" shuffle={s}"),
            _ => String::new(),
        };
        self.err(
            None,
            [if ignored { &b"["[..] } else { b"*** [" }, &at, b": ", &n, b"] ", what.as_bytes(), post.as_bytes()].concat(),
        );
        if !ignored {
            self.feat.failures.push((n, at, what))
        }
    }

    /// Remove half-written outputs after an interrupted or failed recipe.
    fn delete_targets(&mut self, j: &Job, _sig: bool) {
        for f in std::iter::once(j.file).chain(self.files[j.file].also_make.clone()) {
            let x = &self.files[f];
            if x.precious || x.phony {
                continue;
            }
            let n = x.name.clone();
            let before = x.mtime_before;
            if crate::archive::is_member(&n) {
                continue;
            }
            let now = crate::files::stat_mtime(&n);
            if now != mt::NONE && now != before && path(&n).is_file() {
                self.err(None, [b"*** deleting file '", &n[..], b"'"].concat());
                let _ = std::fs::remove_file(path(&n));
                self.files[f].mtime = mt::UNKNOWN
            }
        }
    }

    fn finalize(&mut self, mut j: Job, mut st: Status) {
        let (f, dontcare) = (j.file, j.dontcare);
        self.check_outputs(&j, &mut st);
        self.on_fail(&j, st);
        if let Some(c) = j.ctx {
            self.log_output(f, c.out, !j.logged);
            if j.capture {
                j.text = crate::ext::recipe::read_fd(c.out)
            }
        }
        self.note_done(&j, st);
        if let Some(c) = j.ctx {
            self.reshape(&j, c.out, st);
            self.close_ctx(c)
        }
        self.files[f].status = st;
        if st == Status::Success && !self.o.just_print && !self.o.question && !self.o.touch {
            self.after_recipe(f)
        }
        self.release_tokens(self.jobs.running.len());
        self.finished(f);
        if st == Status::Failed && !self.o.keep_going() && !dontcare && !self.jobs.dying {
            if self.o.on("fail-fast") {
                self.kill_running()
            }
            self.die(2)
        }
    }

    fn kill_running(&mut self) {
        for j in self.jobs.running.iter_mut() {
            unsafe { libc::kill(-j.pid, libc::SIGTERM) };
            j.retries = 0
        }
    }

    pub fn wait_all(&mut self) {
        if !self.jobs.running.is_empty() && !self.jobs.waiting_said {
            self.jobs.waiting_said = true;
            self.err(None, "*** Waiting for unfinished jobs....")
        }
        while !self.jobs.running.is_empty() {
            self.wait_children(None)
        }
    }
}
use crate::opts::Src;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn direct_or_shell() {
        assert_eq!(build_argv(b"cc -c 'a b.c'", b"/bin/sh", b"-c").unwrap(), vec![b"cc".to_vec(), b"-c".to_vec(), b"a b.c".to_vec()]);
        assert_eq!(build_argv(b"a | b", b"/bin/sh", b"-c").unwrap().len(), 3);
        assert_eq!(build_argv(b"X=1 b", b"/bin/sh", b"-c").unwrap()[0], b"/bin/sh");
        assert_eq!(build_argv(b"cc -DX=1", b"/bin/sh", b"-c").unwrap()[1], b"-DX=1");
        assert_eq!(build_argv(b"cc a \\\n  b\\\nc", b"/bin/sh", b"-c").unwrap(), vec![b"cc".to_vec(), b"a".to_vec(), b"bc".to_vec()]);
        assert_eq!(build_argv(b"cd x", b"/bin/sh", b"-c").unwrap()[0], b"/bin/sh");
    }
    #[test]
    fn continuation_prefix() {
        assert_eq!(prep_line(b"a \\\n\tb", b'\t'), b"a \\\nb");
        assert_eq!(prep_line(b"$(x \\\n\t  b)", b'\t'), b"$(x b)");
    }
}
