//! oxmake: GNU make, rewritten in Rust, with extras.
mod archive;
mod defaults;
mod expand;
mod ext;
mod files;
mod job;
mod load;
mod opts;
mod output;
mod parse;
mod remake;
mod rules;
mod state;
mod util;
mod vars;

use opts::{Opts, Src};
use state::*;
use std::rc::Rc;
use util::*;

pub const VERSION: &str = "4.4.90";
const FEATURES: &str = "target-specific order-only second-expansion else-if shortest-stem undefine oneshell nocomment grouped-target extra-prereqs notintermediate shell-export archives jobserver jobserver-fifo output-sync check-symlink load oxmake content-hash track-recipes build-cache dotenv math depfile mkdirs pools timeout retries per-target-env workdir lock time-travel mcp";

static mut ORIG_MASK: Option<libc::sigset_t> = None;

fn main() {
    ext::recipe::exec_helper();
    // deep dependency chains recurse, so give the interpreter a roomy stack (only touched pages count)
    // signals belong to that thread, so this one blocks them all first and passes its mask on
    unsafe {
        let mut all: libc::sigset_t = std::mem::zeroed();
        libc::sigfillset(&mut all);
        let mut old: libc::sigset_t = std::mem::zeroed();
        libc::pthread_sigmask(libc::SIG_SETMASK, &all, &mut old);
        ORIG_MASK = Some(old)
    }
    // one malloc arena, grown in big steps: this program is effectively single-threaded
    unsafe {
        libc::mallopt(libc::M_ARENA_MAX, 1);
        libc::mallopt(libc::M_TOP_PAD, 1 << 20);
        libc::mallopt(libc::M_TRIM_THRESHOLD, 1 << 28);
        libc::mallopt(libc::M_MMAP_THRESHOLD, 1 << 26);
    }
    let r = std::thread::Builder::new().stack_size(1 << 30).spawn(run).expect("cannot start interpreter thread");
    let _ = r.join();
    std::process::exit(2)
}

fn new_make(prog: String) -> Make {
    let global: VarSet = Default::default();
    let scope: Scope = Rc::new(ScopeNode { set: global.clone(), next: None, next_is_parent: false });
    Make {
        prog,
        level: 0,
        restarts: 0,
        o: Opts::default(),
        global,
        scope: scope.clone(),
        global_scope: scope,
        patvars: vec![],
        export_all: false,
        orig_env: vec![],
        env_recursion: 0,
        var_changes: 1,
        vars_cache: 0,
        call_depth: 0,
        reading: None,
        expanding_floc: None,
        var_floc: None,
        finish_count: 0,
        cond: vec![],
        makefiles: vec![],
        eval_depth: 0,
        recipe_prefix: b'\t',
        snapped: false,
        second_expansion: false,
        posix: false,
        one_shell: false,
        include_dirs: vec![],
        files: vec![],
        names: Default::default(),
        rules: vec![],
        vpaths: vec![],
        general_vpath: None,
        gpath: vec![],
        dirs: Default::default(),
        all_secondary: false,
        no_intermediates: false,
        not_parallel: false,
        ignore_all: false,
        silent_all: false,
        delete_on_error: false,
        default_file: None,
        goals: vec![],
        cur_root: 0,
        ready: Default::default(),
        walk_epoch: 0,
        order: 0,
        commands_started: 0,
        cmd_generation: 0,
        rebuilding_makefiles: false,
        force_walk: false,
        clock_skew: false,
        jobs: Default::default(),
        out: Default::default(),
        loaded: vec![],
        ext_funcs: Default::default(),
        feat: Default::default(),
    }
}

/// Decode the environment's options, then the command line's, on top of whatever is set already.
fn decode_options(m: &mut Make, args: &[Bytes]) {
    let env = |m: &Make, n: &[u8]| m.orig_env.iter().find(|e| e.0 == n).map(|e| e.1.clone());
    for n in [&b"GNUMAKEFLAGS"[..], b"MAKEFLAGS"] {
        if n == b"MAKEFLAGS" && args[1..].iter().take_while(|a| *a != b"--").any(|a| a.starts_with(b"MAKEFLAGS=")) {
            // an explicit MAKEFLAGS=... argument replaces the inherited value,
            // though an inherited -s still keeps the directory banners away
            if let Some(v) = env(m, n) {
                let mut old = Opts::default();
                old.decode_env(&v, Src::Env);
                m.feat.quiet_dirs = old.is_silent()
            }
            continue;
        }
        if let Some(v) = env(m, n) {
            // the value travels in expandable form
            let mut t = Vec::new();
            expand::subst(&mut t, &v, b"$$", b"$");
            m.o.decode_env(&t, Src::Env)
        }
    }
    m.o.errors.clear();
    m.o.usage = false;
    let env_evals = std::mem::take(&mut m.o.evals);
    m.o.decode(&args[1..], Src::Command);
    // evals given here run first and also cover the inherited ones when re-invoked
    let mut evals = env_evals;
    for e in std::mem::take(&mut m.o.evals) {
        evals.push(e)
    }
    m.o.evals = evals;
}

fn run() {
    unsafe {
        if let Some(m) = &*std::ptr::addr_of!(ORIG_MASK) {
            libc::pthread_sigmask(libc::SIG_SETMASK, m, std::ptr::null_mut());
        }
    }
    let args: Vec<Bytes> = std::env::args_os().map(|a| os_bytes(&a)).collect();
    let argv0 = args.first().cloned().unwrap_or_else(|| b"oxmake".to_vec());
    let mut boxed = Box::new(new_make(lossy(basename(&argv0)).into_owned()));
    let m = &mut *boxed;
    load::register(m);
    m.init_signals();
    m.orig_env = std::env::vars_os().map(|(k, v)| (os_bytes(&k), os_bytes(&v))).collect();
    let env = |m: &Make, n: &[u8]| m.orig_env.iter().find(|e| e.0 == n).map(|e| e.1.clone());
    m.level = env(m, b"MAKELEVEL").and_then(|v| lossy(&v).trim().parse().ok()).unwrap_or(0);
    if let Some(r) = env(m, b"MAKE_RESTARTS") {
        let r = lossy(&r).into_owned();
        // a leading `-` says the directory banner was already printed
        m.out.entered = r.starts_with('-');
        m.restarts = r.trim_start_matches('-').parse().unwrap_or(0)
    }

    // ---- options: environment first, then the command line ----
    decode_options(m, &args);
    let errs = std::mem::take(&mut m.o.errors);
    let (fatal, plain): (Vec<_>, Vec<_>) = errs.into_iter().partition(|e| e.starts_with('!'));
    if let Some(e) = fatal.first() {
        m.fatal(None, e.trim_start_matches('!'))
    }
    if m.o.usage || m.o.help {
        for e in &plain {
            m.err(None, e)
        }
        let t = format!(
            "Usage: {} [options] [target] ...\n{}\nThis program built for {}\n",
            m.prog,
            opts::USAGE,
            env!("OXMAKE_HOST")
        );
        if m.o.usage {
            m.eout(t.as_bytes());
            m.die(2)
        }
        m.sout(t.as_bytes());
        m.die(0)
    }
    if m.o.debug_all {
        print_version(m, "")
    }
    if m.o.version {
        print_version(m, "");
        m.die(0)
    }
    if m.o.watch {
        ext::watch::supervise(m, &args)
    }
    m.adopt_pipe();
    let start_dir = unsafe { libc::open(c".".as_ptr(), libc::O_RDONLY | libc::O_CLOEXEC | libc::O_DIRECTORY) };
    for d in m.o.dirs.clone() {
        let d = tilde(&d);
        if let Err(e) = std::env::set_current_dir(path(&d)) {
            let t = strerror(e.raw_os_error().unwrap_or(0));
            m.fatal(None, [&d[..], b": ", t.as_bytes()].concat())
        }
    }
    if m.level == 0 && std::env::var_os("OXMAKE_NO_RC").is_none() {
        if let Ok(t) = std::fs::read(".oxmakerc") {
            m.o = Opts::from_rc(&t);
            let bad = std::mem::take(&mut m.o.errors);
            if let Some(e) = bad.first() {
                let e = e.trim_start_matches('!');
                m.fatal(None, if e.starts_with(".oxmakerc") { e.to_string() } else { format!(".oxmakerc: {e}") })
            }
            decode_options(m, &args);
            m.o.errors.clear();
            m.o.usage = false
        }
    }
    ext::early_mode(m, &args);
    if m.o.shuffle.v.is_some() {
        let v = m.o.shuffle.v.clone().unwrap();
        let v = match v.as_str() {
            "random" => (now_ns() as u64 / 1000 % 1_000_000_007).to_string(),
            "identity" | "none" => "none".into(),
            "reverse" => v,
            s if s.parse::<u64>().is_ok() => v,
            _ => m.fatal(None, format!("invalid shuffle mode: '{v}'")),
        };
        m.o.shuffle.v = Some(v)
    }
    m.init_sync();
    if m.out.disabled {
        m.o.sync.v = None
    }

    // ---- variables ----
    m.feat.want_docs = m.o.list;
    set_basic_vars(m, &argv0);
    import_env(m);
    m.set_default_suffixes();
    if !m.o.no_builtin_vars {
        m.define_default_vars()
    }
    for (n, v) in [("D", "dir"), ("F", "")] {
        for c in ["@", "%", "*", "<", "^", "+", "?", "|"] {
            let body = if v == "dir" { format!("$(patsubst %/,%,$(dir ${c}))") } else { format!("$(notdir ${c})") };
            m.set_global(format!("{c}{n}").as_bytes(), body.as_bytes(), Origin::Automatic, true);
        }
    }
    let ov = std::mem::take(&mut m.o.overrides);
    let mut seen: Vec<Bytes> = Vec::new();
    for a in &ov {
        let p = parse::parse_assign(a).unwrap();
        let name = m.expand(p.name);
        let name = trim(&name).to_vec();
        if name.is_empty() {
            m.fatal(None, "empty variable name")
        }
        m.assign(&name, p.value, Origin::Command, p.flavor, p.conditional, None, None);
        seen.push(name)
    }
    // later assignments come first; repeats of one variable collapse
    let mut list: Vec<Bytes> = Vec::new();
    let mut done: Vec<&Bytes> = Vec::new();
    for (i, a) in ov.iter().enumerate().rev() {
        if !done.contains(&&seen[i]) {
            done.push(&seen[i]);
            list.push(opts::quote_env(a, true))
        }
    }
    let list = list.join(&b' ');
    if !m.o.goals.is_empty() {
        let g = m.o.goals.join(&b' ');
        m.set_global(b"MAKECMDGOALS", &g, Origin::Default, false);
    }
    m.set_global(b"-*-command-variables-*-", &list, Origin::Automatic, true);
    if !list.is_empty() {
        m.set_global(b"MAKEOVERRIDES", b"${-*-command-variables-*-}", Origin::Env, true);
        m.set_global(b"MAKEOVERRIDES", b"${-*-command-variables-*-}", Origin::Env, true).borrow_mut().export = Export::No;
    }
    m.after_flags_change(false);

    // ---- read makefiles ----
    if m.sync_mode() != Sync::None {
        m.out.make_ctx = m.new_ctx();
        m.out.cur = m.out.make_ctx;
    }
    m.enter_dir();
    for e in m.o.evals.clone() {
        m.eval_text(&e, None)
    }
    read_all(m);
    m.snapped = true;

    // the flags variable drops an empty override section once parsing is over
    m.after_flags_change(false);
    m.snap_flags();
    m.build_vpaths();
    m.install_suffix_rules();
    m.convert_suffix_rules();
    m.install_pattern_rules();
    if m.o.no_builtin_vars {
        m.undefine_default_vars()
    }
    if m.o.print_targets {
        ext::list::print_targets(m);
        m.die(0)
    }
    m.snap();
    if let Some(c) = m.out.make_ctx.take() {
        m.out.cur = None;
        m.close_ctx(c)
    }
    m.init_jobs();
    let goals = make_goals(m);

    for n in m.o.old.clone() {
        let f = enter_arg(m, &n);
        m.set_mtime(f, mt::OLD);
        m.files[f].status = Status::Success;
        m.files[f].state = CState::Finished
    }
    let set_new = |m: &mut Make| {
        for n in m.o.new.clone() {
            let f = enter_arg(m, &n);
            m.set_mtime(f, mt::NEW)
        }
    };
    if m.restarts == 0 {
        set_new(m)
    }
    remake_makefiles(m, &args, start_dir);
    if m.restarts > 0 {
        set_new(m)
    }
    if let Some(f) = m.o.temp_stdin.take() {
        let _ = std::fs::remove_file(path(&f));
    }

    let mut goals = match goals {
        Some(g) => g,
        None => default_goals(m),
    };
    if ext::run_mode(m, &mut goals) {
        m.die(0)
    }
    if goals.is_empty() {
        if m.makefiles.iter().all(|f| f.mtime == mt::NONE) && m.o.evals.is_empty() {
            m.fatal(None, "No targets specified and no makefile found")
        }
        m.fatal(None, "No targets")
    }
    m.dbg_line('b', "Updating goal targets....");
    m.feat.main_phase = true;
    let r = m.update_goals(goals);
    let code = match r {
        Status::Success | Status::None => 0,
        Status::Question => 1,
        Status::Failed => 2,
    };
    if m.clock_skew {
        m.err(None, "warning:  Clock skew detected.  Your build may be incomplete.")
    }
    m.die(code)
}

fn enter_arg(m: &mut Make, n: &[u8]) -> FileId {
    let t = tilde(n);
    let mut t: &[u8] = &t;
    while t.len() > 2 && t.starts_with(b"./") {
        t = &t[2..];
        while t.first() == Some(&b'/') {
            t = &t[1..]
        }
    }
    m.enter(t)
}

fn print_version(m: &mut Make, pre: &str) {
    let t = format!(
        "{pre}GNU Make {VERSION} compatible: oxmake {}\n{pre}Built for {}\n{pre}Written in Rust; not a GNU program.\n",
        env!("CARGO_PKG_VERSION"),
        env!("OXMAKE_HOST")
    );
    m.sout(t.as_bytes())
}

fn set_basic_vars(m: &mut Make, argv0: &[u8]) {
    let cwd = getcwd().unwrap_or_default();
    m.set_global(b"CURDIR", &cwd, Origin::File, false);
    m.set_global(b"MAKE_VERSION", VERSION.as_bytes(), Origin::Default, false);
    m.set_global(b"MAKE_HOST", env!("OXMAKE_HOST").as_bytes(), Origin::Default, false);
    m.set_global(b".FEATURES", FEATURES.as_bytes(), Origin::Default, false);
    m.set_global(b".SHELLFLAGS", b"-c", Origin::Default, false);
    m.set_global(b".LOADED", b"", Origin::Default, false);
    m.set_global(b".RECIPEPREFIX", b"", Origin::Default, false);
    m.set_global(b".WARNINGS", b"", Origin::Default, false);
    m.set_global(b".VARIABLES", b"", Origin::Default, false);
    m.set_global(b"MAKEFILES", b"", Origin::Default, false);
    m.set_global(b".DEFAULT_GOAL", b"", Origin::File, false);
    // argv[0] with a directory part must survive -C and sub-makes in other directories
    let cmd = if argv0.contains(&b'/') && argv0[0] != b'/' { [&cwd[..], b"/", argv0].concat() } else { argv0.to_vec() };
    m.set_global(b"MAKE_COMMAND", &cmd, Origin::Default, false);
    m.set_global(b"MAKE", b"$(MAKE_COMMAND)", Origin::Default, true);
    m.set_global(b"SHELL", b"/bin/sh", Origin::Default, false);
    if m.restarts > 0 {
        let r = m.restarts.to_string();
        m.set_global(b"MAKE_RESTARTS", r.as_bytes(), Origin::Default, false).borrow_mut().export = Export::No;
    }
    for (fd, n) in [(1, &b"MAKE_TERMOUT"[..]), (2, b"MAKE_TERMERR")] {
        if m.orig_env.iter().any(|e| e.0 == n) {
            continue;
        }
        let mut b = [0 as libc::c_char; 256];
        if unsafe { libc::isatty(fd) == 1 && libc::ttyname_r(fd, b.as_mut_ptr(), b.len()) == 0 } {
            let t = unsafe { std::ffi::CStr::from_ptr(b.as_ptr()) }.to_bytes().to_vec();
            m.set_global(n, &t, Origin::Default, false).borrow_mut().export = Export::Yes;
        }
    }
}

fn import_env(m: &mut Make) {
    for (k, v) in m.orig_env.clone() {
        if k.is_empty() || k == b"MAKE_RESTARTS" {
            continue;
        }
        if k == b"SHELL" {
            // the user's login shell never becomes the recipe shell
            continue;
        }
        if k == b"MAKEFLAGS" || k == b"MFLAGS" {
            continue;
        }
        if k == b"GNUMAKEFLAGS" {
            // folded into MAKEFLAGS above; sub-makes must not apply it twice
            let v = m.set_global(&k, b"", Origin::Override, false);
            v.borrow_mut().export = Export::Yes;
            continue;
        }
        if k == b"CURDIR" || k == b"MAKE_VERSION" {
            continue;
        }
        let x = m.set_global(&k, &v, Origin::Env, true);
        x.borrow_mut().export = Export::Yes;
        x.borrow_mut().recursive = k != b"MAKELEVEL";
    }
    let l = m.level.to_string();
    m.set_global(b"MAKELEVEL", l.as_bytes(), Origin::Env, false);
}

impl Make {
    pub fn dbg_line(&mut self, c: char, t: &str) {
        if self.o.dbg(c) {
            self.sout(format!("{t}\n").as_bytes())
        }
    }

    /// Re-derive state and MAKEFLAGS after options changed.
    pub fn after_flags_change(&mut self, reading: bool) {
        if !self.o.errors.is_empty() {
            let e = std::mem::take(&mut self.o.errors);
            if let Some(f) = e.iter().find(|x| x.starts_with('!')) {
                let f = f.trim_start_matches('!').to_string();
                self.fatal_here(f)
            }
        }
        // include search path
        let mut dirs: Vec<Bytes> = Vec::new();
        let mut defaults = true;
        for d in &self.o.include {
            if d == b"-" {
                dirs.clear();
                defaults = false;
                continue;
            }
            let mut d = tilde(d);
            while d.len() > 1 && d.last() == Some(&b'/') {
                d.pop();
            }
            dirs.push(d)
        }
        if defaults {
            for d in ["/usr/local/include", "/usr/include"] {
                dirs.push(d.into())
            }
        }
        dirs.retain(|d| path(d).is_dir());
        if dirs != self.include_dirs || self.lookup_global(b".INCLUDE_DIRS").is_none() {
            let v = dirs.join(&b' ');
            self.include_dirs = dirs;
            self.set_global(b".INCLUDE_DIRS", &v, Origin::Default, false);
        }
        let mut t = self.o.flags_text(true);
        let plain = t.clone();
        let has = self.lookup_global(b"MAKEOVERRIDES").map(|v| {
            if reading || !self.snapped {
                !v.borrow().value.is_empty() || self.feat.had_overrides
            } else {
                !v.borrow().value.is_empty()
            }
        });
        if has == Some(true) {
            self.feat.had_overrides = true;
            t.extend_from_slice(b" -- $(MAKEOVERRIDES)")
        }
        let g = self.global.clone();
        let org = if self.o.env_overrides { Origin::EnvOverride } else { Origin::File };
        let v = self.define_in(&g, b"MAKEFLAGS", &t, org, true, None);
        {
            let mut b = v.borrow_mut();
            b.export = Export::Yes;
            b.value = s(&t);
            b.recursive = true;
        }
        let mf = if plain.is_empty() {
            plain
        } else if plain[0] == b' ' {
            plain[1..].to_vec()
        } else {
            [b"-", &plain[..]].concat()
        };
        self.set_global(b"MFLAGS", &mf, Origin::Env, true).borrow_mut().export = Export::Yes;
        if self.o.no_builtin_vars && reading && !self.snapped {
            self.undefine_default_vars()
        }
        if reading {
            self.enter_dir()
        }
    }

    /// Special targets whose prerequisites may be patterns.
    pub fn snap_flags(&mut self) {
        if let Some(f) = self.names.get(&b".NOTINTERMEDIATE"[..]).copied() {
            self.expand_deps(f);
            self.feat.flag_patterns =
                self.files[f].deps.iter().filter(|d| percent_pos(&d.name).is_some()).filter_map(|d| d.file).collect()
        }
    }

    /// Final clean-up shared by every exit path.
    pub fn cleanup(&mut self, sig: bool) {
        if let Some(c) = self.out.make_ctx.take() {
            self.out.cur = None;
            self.close_ctx(c)
        }
        self.out.cur = None;
        self.remove_intermediates(sig);
        if !sig {
            ext::finish(self)
        }
        if self.o.print_db && !sig {
            print_db(self)
        }
        self.shutdown_jobserver();
        if let Some(f) = self.o.temp_stdin.take() {
            let _ = std::fs::remove_file(path(&f));
        }
        self.unload(None);
        self.leave_dir();
        if let Some(p) = self.out.mutex_owned.take() {
            let _ = std::fs::remove_file(path(&p));
        }
    }

    pub fn die(&mut self, code: i32) -> ! {
        self.feat.exit.get_or_insert(code);
        if self.jobs.dying {
            // already on the way out
            unsafe { libc::_exit(code) }
        }
        self.jobs.dying = true;
        if let Some(c) = self.out.cur.filter(|c| Some(*c) != self.out.make_ctx) {
            // a recipe was being expanded: don't lose its messages
            self.out.cur = None;
            self.dump_ctx(c)
        }
        if code != 0 && !self.jobs.running.is_empty() {
            let saved = self.out.cur.take();
            self.wait_all();
            self.out.cur = saved
        }
        self.cleanup(false);
        if let Some(e) = self.out.stdout_failed {
            self.err(None, format!("write error: stdout: {}", strerror(e)));
            std::process::exit(if code == 0 { 1 } else { code })
        }
        std::process::exit(code)
    }
}

fn read_all(m: &mut Make) {
    // $MAKEFILES never sets the default goal and is never an error
    let v = m.expand(b"$(MAKEFILES)");
    if !trim(&v).is_empty() {
        let goal = m.expand(b"$(.DEFAULT_GOAL)");
        m.set_global(b".DEFAULT_GOAL", b"\0", Origin::File, false);
        for w in words(&v).map(|w| w.to_vec()).collect::<Vec<_>>() {
            m.read_makefile(&w, true, None, true);
        }
        m.set_global(b".DEFAULT_GOAL", &goal, Origin::File, false);
    }
    let mut files = m.o.files.clone();
    if files.is_empty() {
        let names = [&b"GNUmakefile"[..], b"makefile", b"Makefile"];
        if let Some(n) = names.iter().find(|n| path(n).exists()) {
            files.push(n.to_vec())
        } else {
            // remember them in case a rule can create one
            for n in names {
                let f = m.enter(n);
                m.makefiles.push(MkFile { name: s(n), file: f, mtime: mt::NONE, dontcare: true, errno: 0, floc: None })
            }
            return;
        }
    }
    let mut stdin_used = false;
    for f in files {
        let mut name = f.clone();
        if f == b"-" {
            if stdin_used {
                m.fatal(None, "Makefile from standard input specified twice")
            }
            stdin_used = true;
            if let Some(t) = m.o.temp_stdin.clone() {
                name = t
            } else {
                // keep a copy so a re-exec can read it again
                let mut data = Vec::new();
                let _ = std::io::Read::read_to_end(&mut std::io::stdin(), &mut data);
                match output::temp_file("GmXXXX") {
                    Ok((fd, n)) => {
                        write_all_fd(fd, &data);
                        unsafe { libc::close(fd) };
                        name = n
                    }
                    Err(_) => m.fatal(None, "cannot store makefile from stdin to a temporary file"),
                }
                m.o.temp_stdin = Some(name.clone());
            }
        }
        if !m.read_makefile(&name, false, None, true) {
            let last = m.makefiles.last_mut().unwrap();
            last.floc = None;
            let e = std::mem::take(&mut last.errno);
            m.err(None, [&name[..], b": ", strerror(e).as_bytes()].concat())
        }
        if f == b"-" {
            // the temporary copy is never remade
            if let Some(i) = m.makefiles.iter().rposition(|x| x.name[..] == name[..]) {
                m.makefiles.remove(i);
            }
        }
    }
}

/// Goals named on the command line, if any.
fn make_goals(m: &mut Make) -> Option<Vec<Goal>> {
    let names = m.o.goals.clone();
    let mut goals = Vec::new();
    let mut wait = false;
    let mut listed = Vec::new();
    for n in &names {
        if n == b".WAIT" {
            wait = true;
            continue;
        }
        let f = enter_arg(m, n);
        m.files[f].cmd_target = true;
        listed.push(m.files[f].name.clone());
        goals.push(Goal { file: f, changed: false, done: false, wait: std::mem::take(&mut wait), makefile: None })
    }
    shuffle_goals(m, &mut goals);
    (!goals.is_empty()).then_some(goals)
}
fn shuffle_goals(m: &mut Make, g: &mut Vec<Goal>) {
    if m.o.shuffle.v.is_some() && !m.not_parallel && !g.iter().any(|g| g.wait) {
        let mut idx: Vec<usize> = (0..g.len()).collect();
        m.shuffle(&mut idx, 0);
        let mut old: Vec<Option<Goal>> = std::mem::take(g).into_iter().map(Some).collect();
        g.extend(idx.into_iter().map(|i| old[i].take().unwrap()))
    }
}
fn default_goals(m: &mut Make) -> Vec<Goal> {
    let v = m.expand(b"$(.DEFAULT_GOAL)");
    if let Some(f) = m.lookup_file(&v) {
        // a goal whose name contains blanks
        m.files[f].cmd_target = true;
        return vec![Goal { file: f, changed: false, done: false, wait: false, makefile: None }];
    }
    let w = m.parse_names(&v, true);
    if w.len() > 1 {
        m.fatal(None, ".DEFAULT_GOAL contains more than one target")
    }
    w.iter()
        .map(|n| {
            let f = m.enter(n);
            m.files[f].cmd_target = true;
            Goal { file: f, changed: false, done: false, wait: false, makefile: None }
        })
        .collect()
}

/// Bring the makefiles themselves up to date, restarting when any changed.
fn remake_makefiles(m: &mut Make, args: &[Bytes], start_dir: i32) {
    if m.makefiles.is_empty() {
        return;
    }
    m.dbg_line('b', "Updating makefiles....");
    let mut goals: Vec<Goal> = Vec::new();
    let mut skipped = Vec::new();
    for i in 0..m.makefiles.len() {
        let f = m.resolve(m.makefiles[i].file);
        if !matches!(m.makefiles[i].errno, 0 | libc::ENOENT) {
            // present but unreadable is as good as missing: a rule may be able to replace it
            m.set_mtime(f, mt::NONE)
        }
        m.makefiles[i].mtime = m.mtime(f, false);
        // a file read before it could be stat'ed as itself keeps its search result
        let x = &m.files[f];
        // these would be remade forever
        let endless = x.phony || x.dc.iter().any(|e| m.files[*e].deps.is_empty() && m.files[*e].cmds.is_some());
        if endless {
            skipped.push(i);
            continue;
        }
        if let Some(g) = goals.iter().find(|g| g.file == f) {
            let j = g.makefile.unwrap();
            // an optional include doesn't excuse a mandatory one
            if m.makefiles[j].dontcare && !m.makefiles[i].dontcare {
                let (l, e) = (m.makefiles[i].floc.clone(), m.makefiles[i].errno);
                m.makefiles[j].dontcare = false;
                m.makefiles[j].floc = l;
                m.makefiles[j].errno = e
            }
            continue;
        }
        goals.push(Goal { file: f, changed: false, done: false, wait: false, makefile: Some(i) })
    }
    m.rebuilding_makefiles = true;
    let always = m.o.always_make;
    m.o.always_make &= m.restarts == 0;
    let flags = (m.o.just_print, m.o.question, m.o.touch);
    // -n, -q and -t spare makefiles unless one of them was asked for by name
    if !goals.iter().any(|g| m.files[g.file].cmd_target) {
        (m.o.just_print, m.o.question, m.o.touch) = (false, false, false)
    }
    m.update_goals(goals);
    (m.o.just_print, m.o.question, m.o.touch) = flags;
    m.o.always_make = always;
    m.rebuilding_makefiles = false;
    let mut changed = false;
    let mut failed = false;
    for i in 0..m.makefiles.len() {
        let f = m.resolve(m.makefiles[i].file);
        let (old, care) = (m.makefiles[i].mtime, !m.makefiles[i].dontcare);
        if skipped.contains(&i) {
            if m.makefiles[i].errno != 0 && care {
                let k = &m.makefiles[i];
                let (l, t) = (k.floc.clone(), [&k.name[..], b": ", strerror(k.errno).as_bytes()].concat());
                m.err(l.as_ref(), t);
                failed = true
            }
            continue;
        }
        let x = &m.files[f];
        if x.state != CState::Finished {
            continue;
        }
        if x.status == Status::Success {
            if x.ran {
                let new = files::stat_mtime(&m.files[f].name.clone());
                changed |= new != old && new != mt::NONE
            }
        } else if care {
            let k = &m.makefiles[i];
            let (l, t) = (k.floc.clone(), [b"failed to remake makefile '", &k.name[..], b"'"].concat());
            m.err(l.as_ref(), t);
            failed = true
        }
    }
    if failed {
        m.die(2)
    }
    if changed {
        reexec(m, args, start_dir)
    }
    m.reload_objects();
    // the makefiles' own failures must not leak into the main update
    m.goals.clear();
}

fn reexec(m: &mut Make, args: &[Bytes], start_dir: i32) -> ! {
    m.rec_abandon();
    m.remove_intermediates(false);
    m.unload(None);
    let mut argv: Vec<Bytes> = vec![args[0].clone()];
    if let Some(t) = &m.o.temp_stdin {
        argv.push([b"--temp-stdin=", &t[..]].concat())
    }
    argv.extend(args[1..].iter().filter(|a| !a.starts_with(b"--temp-stdin=")).cloned());
    if m.o.dbg('b') {
        let t = [&b"Re-executing["[..], (m.restarts + 1).to_string().as_bytes(), b"]: ", &argv.join(&b' '), b"\n"].concat();
        m.sout(&t)
    }
    m.shutdown_jobserver();
    let mut env: Vec<(Bytes, Bytes)> = m.orig_env.iter().filter(|e| e.0 != b"MAKE_RESTARTS").cloned().collect();
    let r = format!("{}{}", if m.out.entered { "-" } else { "" }, m.restarts + 1);
    env.push((b"MAKE_RESTARTS".to_vec(), r.into_bytes()));
    if let Some(p) = m.out.mutex_owned.take() {
        let _ = std::fs::remove_file(path(&p));
    }
    unsafe { libc::fchdir(start_dir) };
    let envc = job::c_env(env);
    let prog = args[0].clone();
    let av: Vec<_> = argv.iter().map(|a| cstr(a)).collect();
    let mut ap: Vec<*const libc::c_char> = av.iter().map(|a| a.as_ptr()).collect();
    ap.push(std::ptr::null());
    let mut ep: Vec<*const libc::c_char> = envc.iter().map(|a| a.as_ptr()).collect();
    ep.push(std::ptr::null());
    unsafe {
        let mut none: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut none);
        libc::sigprocmask(libc::SIG_SETMASK, &none, std::ptr::null_mut());
        // invoked through PATH: run this very binary again
        let target = if prog.contains(&b'/') {
            cstr(&prog)
        } else {
            std::env::current_exe().map(|p| cstr(&os_bytes(p.as_os_str()))).unwrap_or(cstr(&prog))
        };
        libc::execve(target.as_ptr(), ap.as_ptr(), ep.as_ptr());
    }
    let e = errno();
    m.err(None, [&prog[..], b": ", strerror(e).as_bytes()].concat());
    if let Some(t) = m.o.temp_stdin.take() {
        let _ = std::fs::remove_file(path(&t));
    }
    std::process::exit(127)
}

/// `-p`: dump variables, rules and files as a makefile.
fn print_db(m: &mut Make) {
    print_version(m, "# ");
    let mut o = format!("\n# Make data base, printed on {}\n\n# Variables\n\n", fmt_time(now_ns())).into_bytes();
    fn var(o: &mut Bytes, v: &Var, pre: &[u8]) {
        let org = match v.origin {
            Origin::Default => "default",
            Origin::Env => "environment",
            Origin::File => "makefile",
            Origin::EnvOverride => "environment under -e",
            Origin::Command => "command line",
            Origin::Override => "'override' directive",
            Origin::Automatic => "automatic",
        };
        o.extend_from_slice(b"# ");
        o.extend_from_slice(org.as_bytes());
        if let Some(f) = &v.floc {
            o.extend_from_slice(&[b" (from '", &f.file[..], format!("', line {})", f.line).as_bytes()].concat())
        }
        o.push(b'\n');
        o.extend_from_slice(pre);
        if v.recursive && v.value.contains(&b'\n') {
            o.extend_from_slice(&[b"define ", &v.name[..], b"\n", &v.value, b"\nendef\n"].concat());
            return;
        }
        let op: &[u8] = if v.append { b" += " } else if v.recursive { b" = " } else { b" := " };
        o.extend_from_slice(&[&v.name[..], op, &v.value, b"\n"].concat())
    }
    let mut vars: Vec<VarRef> = m.global.borrow().values().cloned().collect();
    vars.sort_by(|a, b| a.borrow().name.cmp(&b.borrow().name));
    for v in vars {
        var(&mut o, &v.borrow(), b"")
    }
    o.extend_from_slice(b"\n# Pattern-specific Variable Values\n\n");
    for p in &m.patvars {
        o.extend_from_slice(&[&p.pat.text[..], b" : ", &p.name, b" = ", &p.value, b"\n"].concat())
    }
    if m.patvars.is_empty() {
        o.extend_from_slice(b"# No pattern-specific variable values.\n")
    }
    let deps = |o: &mut Bytes, d: &[Dep]| {
        let mut bar = false;
        for d in d {
            if d.order_only && !bar {
                bar = true;
                o.extend_from_slice(b" |")
            }
            if d.wait {
                o.extend_from_slice(b" .WAIT")
            }
            o.push(b' ');
            o.extend_from_slice(&d.name)
        }
        o.push(b'\n')
    };
    let cmds = |o: &mut Bytes, c: &Cmds| {
        match &c.floc {
            Some(f) => o.extend_from_slice(&[b"#  recipe to execute (from '", &f.file[..], format!("', line {}):\n", f.line).as_bytes()].concat()),
            None => o.extend_from_slice(b"#  recipe to execute (built-in):\n"),
        }
        for l in c.text.split(|c| *c == b'\n').filter(|l| !l.is_empty()) {
            o.push(b'\t');
            o.extend_from_slice(l);
            o.push(b'\n')
        }
    };
    o.extend_from_slice(b"\n# Implicit Rules\n");
    for r in m.rules.iter().filter(|r| !r.removed) {
        o.push(b'\n');
        o.extend_from_slice(&r.tnames.iter().map(|t| &t[..]).collect::<Vec<_>>().join(&b' '));
        o.extend_from_slice(if r.terminal { b"::" } else { b":" });
        deps(&mut o, &r.deps);
        if let Some(c) = &r.cmds {
            cmds(&mut o, c)
        }
    }
    let n = m.rules.iter().filter(|r| !r.removed).count();
    o.extend_from_slice(format!("\n# {n} implicit rules.\n\n# Files\n").as_bytes());
    for i in 0..m.files.len() {
        let f = &m.files[i];
        if f.renamed.is_some() {
            continue;
        }
        o.push(b'\n');
        if !f.is_target {
            o.extend_from_slice(b"# Not a target:\n")
        }
        o.extend_from_slice(&f.name);
        o.extend_from_slice(if f.dc_head.is_some() { b"::" } else { b":" });
        deps(&mut o, &f.deps);
        if f.builtin {
            o.extend_from_slice(b"#  Builtin rule\n")
        }
        if f.phony {
            o.extend_from_slice(b"#  Phony target (prerequisite of .PHONY).\n")
        }
        if f.intermediate {
            o.extend_from_slice(b"#  File is an intermediate prerequisite.\n")
        }
        if let Some(s) = &f.stem {
            o.extend_from_slice(&[b"#  Implicit/static pattern stem: '", &s[..], b"'\n"].concat())
        }
        o.extend_from_slice(match f.mtime {
            mt::UNKNOWN => b"#  Modification time never checked.\n".to_vec(),
            mt::NONE => b"#  File does not exist.\n".to_vec(),
            mt::OLD => b"#  File is very old.\n".to_vec(),
            mt::NEW => b"#  File is very new.\n".to_vec(),
            t => format!("#  Last modified {}\n", fmt_time(t)).into_bytes(),
        }.as_slice());
        o.extend_from_slice(if f.state == CState::Finished { b"#  File has been updated.\n" } else { b"#  File has not been updated.\n" });
        if let Some(v) = &f.vars {
            for v in v.borrow().values() {
                let b = v.borrow();
                if b.origin != Origin::Automatic {
                    var(&mut o, &b, &[&f.name[..], b": "].concat())
                }
            }
        }
        if let Some(c) = &f.cmds {
            cmds(&mut o, c)
        }
    }
    o.extend_from_slice(format!("\n# Finished Make data base on {}\n\n", fmt_time(now_ns())).as_bytes());
    m.sout(&o)
}
