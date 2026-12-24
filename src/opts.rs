//! Command-line options and their round trip through MAKEFLAGS.
use crate::state::*;
use crate::util::*;

/// Where a setting came from; later variants win.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub enum Src {
    #[default]
    Default,
    Makefile,
    Env,
    Command,
}

/// Names that are always considered defined by `--warn=undefined-var`.
pub const DEFINED_AUTO: &[&[u8]] = &[
    b".VARIABLES", b"MAKECMDGOALS", b"MAKE_RESTARTS", b"CURDIR", b"GNUMAKEFLAGS", b"MAKEFLAGS", b"MFLAGS",
    b"MAKE_COMMAND", b"MAKE", b"MAKEFILE_LIST", b"MAKEOVERRIDES", b"-*-command-variables-*-", b".RECIPEPREFIX",
    b".LOADED", b".FEATURES", b"SHELL", b".SHELLFLAGS", b"MAKE_TERMOUT", b"MAKE_TERMERR", b".DEFAULT",
    b".DEFAULT_GOAL", b"-*-eval-flags-*-", b"SUFFIXES", b"VPATH", b"GPATH",
];

#[derive(Clone, Copy, PartialEq, Debug)]
enum Arg {
    No,
    Req,
    /// optional, only when attached (`-Ofoo`, `--x=foo`)
    Opt,
    /// optional number that may also be the next word (`-j 4`)
    OptNum,
}

/// (canonical id, short, long names, argument kind)
const TABLE: &[(&str, u8, &[&str], Arg)] = &[
    ("b", b'b', &[], Arg::No),
    ("m", b'm', &[], Arg::No),
    ("B", b'B', &["always-make"], Arg::No),
    ("C", b'C', &["directory"], Arg::Req),
    ("d", b'd', &[], Arg::No),
    ("debug", 0, &["debug"], Arg::Opt),
    ("e", b'e', &["environment-overrides"], Arg::No),
    ("E", b'E', &["eval"], Arg::Req),
    ("f", b'f', &["file", "makefile"], Arg::Req),
    ("h", b'h', &["help"], Arg::No),
    ("i", b'i', &["ignore-errors"], Arg::No),
    ("I", b'I', &["include-dir"], Arg::Req),
    ("j", b'j', &["jobs"], Arg::OptNum),
    ("jobserver-style", 0, &["jobserver-style"], Arg::Req),
    ("jobserver-auth", 0, &["jobserver-auth", "jobserver-fds"], Arg::Req),
    ("sync-mutex", 0, &["sync-mutex"], Arg::Req),
    ("k", b'k', &["keep-going"], Arg::No),
    ("l", b'l', &["load-average", "max-load"], Arg::OptNum),
    ("L", b'L', &["check-symlink-times"], Arg::No),
    ("n", b'n', &["just-print", "dry-run", "recon"], Arg::No),
    ("o", b'o', &["old-file", "assume-old"], Arg::Req),
    ("O", b'O', &["output-sync"], Arg::Opt),
    ("p", b'p', &["print-data-base"], Arg::No),
    ("print-targets", 0, &["print-targets"], Arg::No),
    ("q", b'q', &["question"], Arg::No),
    ("r", b'r', &["no-builtin-rules"], Arg::No),
    ("R", b'R', &["no-builtin-variables"], Arg::No),
    ("shuffle", 0, &["shuffle"], Arg::Opt),
    ("s", b's', &["silent", "quiet"], Arg::No),
    ("no-silent", 0, &["no-silent"], Arg::No),
    ("S", b'S', &["no-keep-going", "stop"], Arg::No),
    ("t", b't', &["touch"], Arg::No),
    ("temp-stdin", 0, &["temp-stdin"], Arg::Req),
    ("trace", 0, &["trace"], Arg::No),
    ("v", b'v', &["version"], Arg::No),
    ("w", b'w', &["print-directory"], Arg::No),
    ("no-print-directory", 0, &["no-print-directory"], Arg::No),
    ("W", b'W', &["what-if", "new-file", "assume-new"], Arg::Req),
    ("warn", 0, &["warn"], Arg::Opt),
    ("warn-undefined-variables", 0, &["warn-undefined-variables"], Arg::No),
    // extensions
    ("explain", 0, &["explain"], Arg::Opt),
    ("graph", 0, &["graph"], Arg::Opt),
    ("list", 0, &["list"], Arg::No),
    ("profile", 0, &["profile"], Arg::Opt),
    ("progress", 0, &["progress"], Arg::No),
    ("content-hash", 0, &["content-hash"], Arg::No),
    ("track-recipes", 0, &["track-recipes"], Arg::No),
    ("cache", 0, &["cache"], Arg::Opt),
    ("watch", 0, &["watch"], Arg::No),
    ("lint", 0, &["lint"], Arg::No),
    ("timeout", 0, &["timeout"], Arg::Req),
    ("retries", 0, &["retries"], Arg::Req),
    ("compile-commands", 0, &["compile-commands"], Arg::Opt),
    ("log-dir", 0, &["log-dir"], Arg::Req),
    ("affected", 0, &["affected"], Arg::Req),
    ("changed", 0, &["changed"], Arg::Opt),
    ("only", 0, &["only"], Arg::No),
    ("fail-fast", 0, &["fail-fast"], Arg::No),
    ("deadline", 0, &["deadline"], Arg::Req),
    ("slow-first", 0, &["slow-first"], Arg::No),
    ("max-mem", 0, &["max-mem"], Arg::Req),
    ("bench", 0, &["bench"], Arg::Opt),
    ("repro-check", 0, &["repro-check"], Arg::No),
    ("notify", 0, &["notify"], Arg::Opt),
    ("yes", 0, &["yes"], Arg::No),
    ("quiet-ok", 0, &["quiet-ok"], Arg::No),
    ("why", 0, &["why"], Arg::Req),
    ("tree", 0, &["tree"], Arg::Opt),
    ("vars", 0, &["vars"], Arg::Opt),
    ("trace-var", 0, &["trace-var"], Arg::Req),
    ("expand", 0, &["expand"], Arg::Req),
    ("stats", 0, &["stats"], Arg::No),
    ("clean", 0, &["clean"], Arg::No),
    ("prefix-output", 0, &["prefix-output"], Arg::No),
    ("summary", 0, &["summary"], Arg::No),
    ("junit", 0, &["junit"], Arg::Req),
    ("events", 0, &["events"], Arg::Req),
    ("github", 0, &["github"], Arg::No),
    ("html", 0, &["html"], Arg::Opt),
    ("completions", 0, &["completions"], Arg::Req),
    ("init", 0, &["init"], Arg::No),
    ("cache-stats", 0, &["cache-stats"], Arg::No),
    ("cache-prune", 0, &["cache-prune"], Arg::Req),
    ("record", 0, &["record"], Arg::No),
    ("rewind", 0, &["rewind"], Arg::Opt),
    ("mcp", 0, &["mcp"], Arg::Opt),
    ("diagnose", 0, &["diagnose"], Arg::Opt),
];

fn gnu_len() -> usize {
    TABLE.iter().position(|t| t.0 == "explain").unwrap()
}
/// Long options worth offering in shell completion.
pub fn long_options() -> Vec<(&'static str, bool)> {
    let hidden = ["jobserver-auth", "jobserver-fds", "sync-mutex", "temp-stdin"];
    TABLE.iter().flat_map(|t| t.2.iter().map(move |n| (*n, t.3 == Arg::Req))).filter(|x| !hidden.contains(&x.0)).collect()
}

/// A value that remembers how strongly it was set.
#[derive(Clone, Debug, Default)]
pub struct Set1<T> {
    pub v: T,
    pub src: Src,
}
impl<T> Set1<T> {
    fn set(&mut self, v: T, src: Src) {
        if src >= self.src {
            self.v = v;
            self.src = src
        }
    }
}

#[derive(Clone, Default)]
pub struct Opts {
    pub always_make: bool,
    pub debug_all: bool,
    pub debug: Vec<String>,
    pub debug_text: Vec<String>,
    pub env_overrides: bool,
    pub ignore_errors: bool,
    pub keep: Set1<Option<bool>>,
    pub check_symlinks: bool,
    pub just_print: bool,
    pub print_db: bool,
    pub print_targets: bool,
    pub question: bool,
    pub no_builtin_rules: bool,
    pub no_builtin_vars: bool,
    pub silent: Set1<Option<bool>>,
    pub touch: bool,
    pub trace: bool,
    pub printdir: Set1<Option<bool>>,
    /// None = no -j given; Some(0) = unlimited
    pub jobs: Set1<Option<u32>>,
    pub load: Set1<Option<f64>>,
    pub load_seen: bool,
    pub sync: Set1<Option<String>>,
    pub shuffle: Set1<Option<String>>,
    pub include: Vec<Bytes>,
    pub evals: Vec<Bytes>,
    pub warn: Option<WarnSpec>,
    pub warn_var: WarnSpec,
    pub jobserver_auth: Option<String>,
    pub jobserver_style: Option<String>,
    pub sync_mutex: Option<String>,
    pub overrides: Vec<Bytes>,
    // command line only
    pub dirs: Vec<Bytes>,
    pub files: Vec<Bytes>,
    pub old: Vec<Bytes>,
    pub new: Vec<Bytes>,
    pub goals: Vec<Bytes>,
    pub temp_stdin: Option<Bytes>,
    pub help: bool,
    pub version: bool,
    // extensions
    pub explain: bool,
    pub graph: Option<String>,
    pub list: bool,
    pub profile: Option<String>,
    pub progress: bool,
    pub content_hash: bool,
    pub track: bool,
    pub cache: Option<String>,
    pub watch: bool,
    pub lint: bool,
    pub timeout: Option<String>,
    pub retries: Option<String>,
    pub compdb: Option<String>,
    pub log_dir: Option<String>,
    pub affected: Vec<String>,
    /// the remaining extension options, by name
    pub x: Map<&'static str, String>,
    /// problems found while decoding; fatal ones are prefixed with `!`
    pub errors: Vec<String>,
    pub usage: bool,
    /// report unknown options even when they don't come from the command line
    strict: bool,
}

fn act(t: &str) -> Option<WAct> {
    Some(match t {
        "ignore" => WAct::Ignore,
        "warn" => WAct::Warn,
        "error" => WAct::Error,
        _ => return None,
    })
}
pub fn merge_warn(w: &mut WarnSpec, t: &str) -> Result<(), String> {
    for item in t.split(|c: char| c == ',' || c.is_whitespace()).filter(|x| !x.is_empty()) {
        if let Some(a) = act(item) {
            w.global = Some(a);
            continue;
        }
        let (n, a) = item.split_once(':').unwrap_or((item, "warn"));
        let i = WNAMES.iter().position(|x| *x == n).ok_or(format!("unknown warning '{n}'"))?;
        w.each[i] = Some(act(a).ok_or(format!("unknown warning action '{a}'"))?);
    }
    Ok(())
}
fn act_name(a: WAct) -> &'static str {
    match a {
        WAct::Ignore => "ignore",
        WAct::Warn => "warn",
        WAct::Error => "error",
    }
}
fn show_warn(w: &WarnSpec) -> String {
    let mut parts = Vec::new();
    for (i, a) in w.each.iter().enumerate() {
        match a {
            Some(WAct::Warn) => parts.push(WNAMES[i].to_string()),
            Some(a) => parts.push(format!("{}:{}", WNAMES[i], act_name(*a))),
            None => {}
        }
    }
    match w.global {
        Some(WAct::Warn) if parts.is_empty() => return String::new(),
        Some(a) => parts.insert(0, act_name(a).into()),
        None => {}
    }
    format!("={}", parts.join(","))
}

impl Opts {
    pub fn on(&self, n: &str) -> bool {
        self.x.contains_key(n)
    }
    pub fn val(&self, n: &str) -> Option<&str> {
        self.x.get(n).map(|v| v.as_str())
    }
    /// Project defaults from `.oxmakerc`: options only, one or more per line, `#` comments.
    pub fn from_rc(t: &[u8]) -> Opts {
        let mut w = Vec::new();
        for l in t.split(|c| *c == b'\n') {
            if ltrim(l).first() != Some(&b'#') {
                w.extend(crate::job::shell_words(l))
            }
        }
        let mut o = Opts::default();
        for a in w.iter().filter(|a| a.first() != Some(&b'-') && !a.contains(&b'=')) {
            o.err(format!("!.oxmakerc: '{}' is not an option (write --name=value)", lossy(a)))
        }
        // decoded as command-line words so mistakes are reported, but weaker than real ones
        o.strict = true;
        o.decode(&w, Src::Env);
        o.strict = false;
        o.goals.clear();
        o.dirs.clear();
        o
    }
    pub fn warn_action(&self, i: usize) -> WAct {
        let v = &self.warn_var;
        let c = self.warn.as_ref();
        v.each[i]
            .or(v.global)
            .or(c.and_then(|c| c.each[i]))
            .or(c.and_then(|c| c.global))
            .unwrap_or(if i == W_UNDEF { WAct::Ignore } else { WAct::Warn })
    }
    pub fn keep_going(&self) -> bool {
        self.keep.v == Some(true)
    }
    pub fn is_silent(&self) -> bool {
        self.silent.v == Some(true)
    }
    pub fn dbg(&self, c: char) -> bool {
        self.debug_all || self.debug.iter().any(|d| d.contains(c) || d.contains('a')) || (self.trace && (c == 'p' || c == 'w'))
    }

    fn err(&mut self, m: String) {
        self.errors.push(m)
    }

    fn apply(&mut self, id: &str, val: Option<&[u8]>, src: Src) {
        let sval = val.map(|v| lossy(v).into_owned());
        let sv = || sval.clone().unwrap_or_default();
        match id {
            "b" | "m" => {}
            "B" => self.always_make = true,
            "C" => self.dirs.push(val.unwrap().to_vec()),
            "d" => self.debug_all = true,
            "debug" => {
                let raw = sval.clone().unwrap_or("basic".into());
                let mut out = String::new();
                for w in raw.split(|c: char| c == ',' || c.is_whitespace()).filter(|w| !w.is_empty()) {
                    match w.chars().next().unwrap() {
                        'a' => out.push('a'),
                        'b' => out.push('b'),
                        'i' => out.push_str("bi"),
                        'j' => out.push('j'),
                        'm' => out.push_str("bm"),
                        'n' => out.clear(),
                        'p' => out.push('p'),
                        'v' => out.push_str("bv"),
                        'w' => out.push('w'),
                        _ => self.err(format!("!unknown debug level specification '{raw}'")),
                    }
                }
                let raw = if val.is_none() { "basic".to_string() } else { raw };
                // keep the spelling for MAKEFLAGS, the decoded letters for queries
                if !self.debug_text.iter().any(|x| *x == raw) {
                    self.debug_text.push(raw);
                    self.debug.push(out)
                }
            }
            "e" => self.env_overrides = true,
            "E" => {
                let v = val.unwrap().to_vec();
                self.evals.push(v)
            }
            "f" => self.files.push(val.unwrap().to_vec()),
            "h" => self.help = true,
            "i" => self.ignore_errors = true,
            "I" => {
                let v = val.unwrap().to_vec();
                if v == b"-" {
                    self.include.clear();
                    self.include.push(v)
                } else if !self.include.contains(&v) {
                    self.include.push(v)
                }
            }
            "j" => {
                let n = match &sval {
                    None => 0,
                    Some(t) if t == "auto" => std::thread::available_parallelism().map_or(1, |n| n.get() as u32),
                    Some(t) => match t.trim().parse::<u32>() {
                        Ok(n) if n > 0 => n,
                        _ => {
                            self.err("the '-j' option requires a positive integer argument".into());
                            self.usage = true;
                            return;
                        }
                    },
                };
                self.jobs.set(Some(n), src)
            }
            "jobserver-style" => self.jobserver_style = Some(sv()),
            "jobserver-auth" => self.jobserver_auth = Some(sv()),
            "sync-mutex" => self.sync_mutex = Some(sv()),
            "k" => self.keep.set(Some(true), src),
            "S" => self.keep.set(Some(false), src),
            "l" => {
                self.load_seen = true;
                let v = sval.as_ref().and_then(|t| t.trim().parse::<f64>().ok());
                if sval.is_some() && v.is_none() {
                    self.err("the '-l' option requires a numeric argument".into());
                    self.usage = true
                }
                self.load.set(v, src)
            }
            "L" => self.check_symlinks = true,
            "n" => self.just_print = true,
            "o" => self.old.push(val.unwrap().to_vec()),
            "O" => {
                let t = sval.clone().unwrap_or("target".into());
                if !matches!(t.as_str(), "none" | "line" | "target" | "recurse") {
                    self.err(format!("!unknown output-sync type '{t}'"))
                }
                let t = if sval.is_none() { String::new() } else { t };
                self.sync.set(Some(t), src)
            }
            "p" => self.print_db = true,
            "print-targets" => self.print_targets = true,
            "q" => self.question = true,
            "r" => self.no_builtin_rules = true,
            "R" => {
                self.no_builtin_rules = true;
                self.no_builtin_vars = true
            }
            "shuffle" => self.shuffle.set(Some(sval.clone().unwrap_or("random".into())), src),
            "s" => self.silent.set(Some(true), src),
            "no-silent" => self.silent.set(Some(false), src),
            "t" => self.touch = true,
            "temp-stdin" => self.temp_stdin = val.map(|v| v.to_vec()),
            "trace" => self.trace = true,
            "v" => self.version = true,
            "w" => self.printdir.set(Some(true), src),
            "no-print-directory" => self.printdir.set(Some(false), src),
            "W" => self.new.push(val.unwrap().to_vec()),
            "warn" => {
                let mut w = self.warn.take().unwrap_or_default();
                match &sval {
                    None => w.global = Some(WAct::Warn),
                    Some(t) => {
                        if let Err(e) = merge_warn(&mut w, t) {
                            self.err(format!("!{e}"))
                        }
                    }
                }
                self.warn = Some(w)
            }
            "warn-undefined-variables" => {
                self.warn.get_or_insert_with(Default::default).each[W_UNDEF] = Some(WAct::Warn)
            }
            "explain" => {
                self.explain = true;
                if let Some(v) = &sval {
                    if v != "json" {
                        self.err(format!("!unknown explain format '{v}' (only json)"))
                    }
                    self.x.insert("explain", v.clone());
                }
            }
            "graph" => self.graph = Some(sval.clone().unwrap_or("dot".into())),
            "list" => self.list = true,
            "profile" => self.profile = Some(sval.clone().unwrap_or("oxmake-profile.json".into())),
            "progress" => self.progress = true,
            "content-hash" => self.content_hash = true,
            "track-recipes" => self.track = true,
            "cache" => self.cache = Some(sval.clone().unwrap_or_default()),
            "watch" => self.watch = true,
            "lint" => self.lint = true,
            "timeout" => self.timeout = Some(sv()),
            "retries" => self.retries = Some(sv()),
            "compile-commands" => self.compdb = Some(sval.clone().unwrap_or("compile_commands.json".into())),
            "log-dir" => self.log_dir = Some(sv()),
            "affected" => self.affected.extend(sv().split(',').filter(|x| !x.is_empty()).map(String::from)),
            _ => match TABLE.iter().skip(gnu_len()).find(|t| t.0 == id) {
                Some(t) => {
                    self.x.insert(t.0, sv());
                }
                None => unreachable!("option {id}"),
            },
        }
    }

    /// Decode a list of words as options, goals and variable assignments.
    pub fn decode(&mut self, args: &[Bytes], src: Src) {
        let env = src != Src::Command && !self.strict;
        let mut i = 0;
        let mut only_args = false;
        while i < args.len() {
            let a = &args[i];
            i += 1;
            if only_args || a.first() != Some(&b'-') || a.len() == 1 {
                self.operand(a, src);
                continue;
            }
            if a == b"--" {
                only_args = true;
                continue;
            }
            if let Some(l) = a.strip_prefix(b"--") {
                let (n, mut v) = match l.iter().position(|&c| c == b'=') {
                    Some(p) => (&l[..p], Some(l[p + 1..].to_vec())),
                    None => (l, None),
                };
                let n = lossy(n).into_owned();
                let mut hits: Vec<_> = TABLE.iter().filter(|t| t.2.contains(&n.as_str())).collect();
                if hits.is_empty() {
                    // only GNU make's own options can be shortened, so an extension never makes `--dry` ambiguous
                    hits = TABLE[..gnu_len()].iter().filter(|t| t.2.iter().any(|x| x.starts_with(&n))).collect()
                }
                if hits.len() != 1 {
                    if !env {
                        let k = if hits.is_empty() { "unrecognized option" } else { "ambiguous option" };
                        self.err(if hits.is_empty() { format!("{k} '--{n}'") } else { format!("{k} '--{n}'") });
                        self.usage = true
                    }
                    continue;
                }
                let t = hits[0];
                match t.3 {
                    Arg::No if v.is_some() => {
                        if !env {
                            self.err(format!("option '--{}' doesn't allow an argument", t.2[0]));
                            self.usage = true
                        }
                        continue;
                    }
                    Arg::Req if v.is_none() => {
                        if i < args.len() {
                            v = Some(args[i].clone());
                            i += 1
                        } else {
                            if !env {
                                self.err(format!("option '--{}' requires an argument", t.2[0]));
                                self.usage = true
                            }
                            continue;
                        }
                    }
                    Arg::OptNum if v.is_none() => {
                        if i < args.len() && args[i].first().is_some_and(|c| c.is_ascii_digit()) && numeric(&args[i]) {
                            v = Some(args[i].clone());
                            i += 1
                        }
                    }
                    _ => {}
                }
                self.apply(t.0, v.as_deref(), src);
                continue;
            }
            let mut p = 1;
            while p < a.len() {
                let c = a[p];
                p += 1;
                let Some(t) = TABLE.iter().find(|t| t.1 == c && c != 0) else {
                    if !env {
                        self.err(format!("invalid option -- '{}'", c as char));
                        self.usage = true
                    }
                    continue;
                };
                let rest = (p < a.len()).then(|| a[p..].to_vec());
                match t.3 {
                    Arg::No => {
                        self.apply(t.0, None, src);
                        continue;
                    }
                    Arg::Opt => self.apply(t.0, rest.as_deref(), src),
                    Arg::Req => {
                        let v = match rest {
                            Some(r) => r,
                            None if i < args.len() => {
                                i += 1;
                                args[i - 1].clone()
                            }
                            None => {
                                if !env {
                                    self.err(format!("option requires an argument -- '{}'", c as char));
                                    self.usage = true
                                }
                                break;
                            }
                        };
                        if v.is_empty() && matches!(t.0, "C" | "f" | "I" | "o" | "W") {
                            self.err(format!("the '-{}' option requires a non-empty string argument", c as char));
                            self.usage = true
                        } else {
                            self.apply(t.0, Some(&v), src)
                        }
                    }
                    Arg::OptNum => {
                        let v = match rest {
                            Some(r) => Some(r),
                            None if i < args.len() && args[i].first().is_some_and(|c| c.is_ascii_digit()) && numeric(&args[i]) => {
                                i += 1;
                                Some(args[i - 1].clone())
                            }
                            None => None,
                        };
                        self.apply(t.0, v.as_deref(), src)
                    }
                }
                break;
            }
        }
    }

    fn operand(&mut self, a: &[u8], src: Src) {
        if let Some(v) = a.strip_prefix(b"MAKEFLAGS=") {
            // a flags assignment on the command line behaves as those flags would
            self.decode_env(v, src);
            return;
        }
        if crate::parse::parse_assign(a).is_some() {
            self.overrides.push(a.to_vec())
        } else if src == Src::Command && !a.is_empty() {
            self.goals.push(a.to_vec())
        }
    }

    /// Decode a MAKEFLAGS-style string.
    pub fn decode_env(&mut self, v: &[u8], src: Src) {
        let mut w: Vec<Bytes> = Vec::new();
        let mut cur: Option<Bytes> = None;
        let mut i = 0;
        while i < v.len() {
            if v[i] == b'\\' && i + 1 < v.len() {
                cur.get_or_insert_with(Vec::new).push(v[i + 1]);
                i += 2;
                continue;
            }
            if blank(v[i]) {
                w.extend(cur.take())
            } else {
                cur.get_or_insert_with(Vec::new).push(v[i])
            }
            i += 1
        }
        w.extend(cur);
        let Some(f) = w.first_mut() else { return };
        if f[0] != b'-' && !f.contains(&b'=') {
            f.insert(0, b'-')
        }
        self.decode(&w, src)
    }

    /// Single-letter flags, then long ones, as MAKEFLAGS spells them.
    pub fn flags_text(&self, for_child: bool) -> Bytes {
        let mut o: Bytes = Vec::new();
        let on = [
            (b'B', self.always_make),
            (b'd', self.debug_all),
            (b'e', self.env_overrides),
            (b'i', self.ignore_errors),
            (b'k', self.keep.v == Some(true)),
            (b'L', self.check_symlinks),
            (b'n', self.just_print),
            (b'p', self.print_db),
            (b'q', self.question),
            (b'r', self.no_builtin_rules),
            (b'R', self.no_builtin_vars),
            (b's', self.silent.v == Some(true)),
            (b'S', self.keep.v == Some(false)),
            (b't', self.touch),
            (b'w', self.printdir.v == Some(true)),
        ];
        o.extend(on.iter().filter(|x| x.1).map(|x| x.0));
        let mut add = |t: &[u8]| {
            o.push(b' ');
            o.extend_from_slice(t)
        };
        for d in &self.include {
            add(&[b"-I", &d[..]].concat())
        }
        match self.jobs.v {
            Some(0) => add(b"-j"),
            Some(n) if n > 1 || self.jobs.src != Src::Default => add(format!("-j{n}").as_bytes()),
            _ => {}
        }
        if self.load_seen {
            match self.load.v {
                Some(l) => add(format!("-l{l}").as_bytes()),
                None => add(b"-l"),
            }
        }
        if let Some(t) = &self.sync.v {
            add(format!("-O{t}").as_bytes())
        }
        for d in &self.debug_text {
            add(format!("--debug={d}").as_bytes())
        }
        if for_child {
            if let Some(a) = &self.jobserver_auth {
                add(format!("--jobserver-auth={a}").as_bytes())
            }
            if let Some(m) = &self.sync_mutex {
                add(format!("--sync-mutex={m}").as_bytes())
            }
        }
        if let Some(a) = &self.jobserver_style {
            add(format!("--jobserver-style={a}").as_bytes())
        }
        if let Some(a) = &self.shuffle.v {
            add(format!("--shuffle={a}").as_bytes())
        }
        if self.trace {
            add(b"--trace")
        }
        if self.printdir.v == Some(false) {
            add(b"--no-print-directory")
        }
        if let Some(w) = &self.warn {
            add(format!("--warn{}", show_warn(w)).as_bytes())
        }
        if self.silent.v == Some(false) {
            add(b"--no-silent")
        }
        for (n, v) in [
            ("cache", &self.cache),
            ("timeout", &self.timeout),
            ("retries", &self.retries),
            ("log-dir", &self.log_dir),
        ] {
            if let Some(v) = v {
                add(if v.is_empty() { format!("--{n}") } else { format!("--{n}={v}") }.as_bytes())
            }
        }
        for n in ["fail-fast", "max-mem", "quiet-ok", "yes"] {
            if let Some(v) = self.x.get(n) {
                add(if v.is_empty() { format!("--{n}") } else { format!("--{n}={v}") }.as_bytes())
            }
        }
        if self.content_hash {
            add(b"--content-hash")
        }
        if self.track {
            add(b"--track-recipes")
        }
        for e in &self.evals {
            let mut t = b"--eval=".to_vec();
            t.extend(quote_env(e, true));
            add(&t)
        }
        o
    }
}

fn numeric(b: &[u8]) -> bool {
    b.iter().all(|c| c.is_ascii_digit() || *c == b'.')
}

/// Quote for embedding in MAKEFLAGS: blanks and backslashes, and `$` against expansion.
pub fn quote_env(b: &[u8], dollar: bool) -> Bytes {
    let mut o = Vec::with_capacity(b.len());
    for &c in b {
        if c == b'$' && dollar {
            // doubled once for us and once for the make that reads it back
            o.extend_from_slice(b"$$$")
        } else if c == b'\\' || blank(c) {
            o.push(b'\\')
        }
        o.push(c)
    }
    o
}

pub const USAGE: &str = "\
Options:
  -b, -m                      Ignored for compatibility.
  -B, --always-make           Unconditionally make all targets.
  -C DIRECTORY, --directory=DIRECTORY
                              Change to DIRECTORY before doing anything.
  -d                          Print lots of debugging information.
  --debug[=FLAGS]             Print various types of debugging information.
  -e, --environment-overrides
                              Environment variables override makefiles.
  -E STRING, --eval=STRING    Evaluate STRING as a makefile statement.
  -f FILE, --file=FILE, --makefile=FILE
                              Read FILE as a makefile.
  -h, --help                  Print this message and exit.
  -i, --ignore-errors         Ignore errors from recipes.
  -I DIRECTORY, --include-dir=DIRECTORY
                              Search DIRECTORY for included makefiles.
  -j [N], --jobs[=N]          Allow N jobs at once; infinite jobs with no arg.
  --jobserver-style=STYLE     Select the style of jobserver to use.
  -k, --keep-going            Keep going when some targets can't be made.
  -l [N], --load-average[=N], --max-load[=N]
                              Don't start multiple jobs unless load is below N.
  -L, --check-symlink-times   Use the latest mtime between symlinks and target.
  -n, --just-print, --dry-run, --recon
                              Don't actually run any recipe; just print them.
  -o FILE, --old-file=FILE, --assume-old=FILE
                              Consider FILE to be very old and don't remake it.
  -O[TYPE], --output-sync[=TYPE]
                              Synchronize output of parallel jobs by TYPE.
  -p, --print-data-base       Print make's internal database.
  --print-targets             Print every explicit target, then exit.
  -q, --question              Run no recipe; exit status says if up to date.
  -r, --no-builtin-rules      Disable the built-in implicit rules.
  -R, --no-builtin-variables  Disable the built-in variable settings.
  --shuffle[={SEED|random|reverse|none}]
                              Perform shuffle of prerequisites and goals.
  -s, --silent, --quiet       Don't echo recipes.
  --no-silent                 Echo recipes (disable --silent mode).
  -S, --no-keep-going, --stop
                              Turns off -k.
  -t, --touch                 Touch targets instead of remaking them.
  --trace                     Print tracing information.
  -v, --version               Print the version number of make and exit.
  -w, --print-directory       Print the current directory.
  --no-print-directory        Turn off -w, even if it was turned on implicitly.
  -W FILE, --what-if=FILE, --new-file=FILE, --assume-new=FILE
                              Consider FILE to be infinitely new.
  --warn[=CONTROL]            Control warnings for makefile issues.

Extensions:
  --affected=FILE[,FILE...]   List targets that depend on the given files.
  --cache[=DIR]               Reuse outputs of .CACHE targets by content.
  --compile-commands[=FILE]   Write compile_commands.json, then exit.
  --content-hash              Compare prerequisites by content, not just time.
  --explain[=json]            Say why each goal would be rebuilt; run nothing.
  --graph[={dot|mermaid|json}]
                              Print the dependency graph of the goals.
  --lint                      Check the makefile for likely mistakes.
  --list                      List documented targets ('## text' comments).
  --log-dir=DIR               Save each target's output to a file under DIR.
  --profile[=FILE]            Write a Chrome trace and print a timing summary.
  --progress                  Show a [done/total] counter with each target.
  --retries=N                 Run a failing recipe up to N more times.
  --timeout=TIME              Kill recipes that run longer than TIME (30s, 5m).
  --track-recipes             Rebuild when a target's recipe text changes.
  --watch                     Rebuild the goals whenever their sources change.

Time travel and AI:
  --record                    Record the build in .oxmake-rec for --rewind.
  --rewind[=N]                Step backwards and forwards through a recorded build.
  --mcp[=readonly]            Serve the makefile to AI tools over MCP on stdio.
  --diagnose[=CMD]            On failure, write a brief and pipe it to CMD.

Choosing and scheduling work:
  -jauto                      One job per available processor.
  --changed[=REF]             Build only targets affected by git changes since REF.
  --deadline=TIME             Stop the whole build after TIME.
  --fail-fast                 Kill running recipes as soon as one fails.
  --max-mem=PERCENT           Start no new job while memory use is above PERCENT.
  --only                      Run the goals' recipes, ignoring their prerequisites.
  --slow-first                Start the longest chains first, from past timings.
  --yes                       Answer yes to every .CONFIRM.

Looking around:
  --clean                     Delete files the makefile knows how to make.
  --expand=TEXT               Print TEXT after expansion.
  --stats                     Size and shape of the dependency graph.
  --trace-var=NAME            Report every assignment to NAME.
  --tree[=DEPTH]              Print the goals' prerequisites as a tree.
  --vars[=PATTERN]            List variables with where they were set.
  --why=TARGET                Show how the goals lead to TARGET.

Output and reports:
  --events=FILE               Write one JSON object per build event.
  --github                    Emit GitHub Actions annotations for errors.
  --html[=FILE]               Write a build timeline as a web page.
  --junit=FILE                Write results as JUnit XML.
  --notify[=CMD]              Run CMD (or send a desktop note) when done.
  --prefix-output             Start each output line with its target.
  --quiet-ok                  Show a recipe's output only if it fails.
  --summary                   Finish with a one-line summary.

Tools:
  --bench[=N]                 Build the goals N times and report timings.
  --cache-prune=AGE|SIZE      Trim the build cache (30d, 5G), then exit.
  --cache-stats               Show the build cache's size, then exit.
  --completions=SHELL         Print completions for bash, zsh or fish.
  --init                      Write a starter Makefile for this directory.
  --repro-check               Build twice and compare the outputs.
";

#[cfg(test)]
mod tests {
    use super::*;
    fn o(a: &[&str]) -> Opts {
        let mut o = Opts::default();
        o.decode(&a.iter().map(|x| x.as_bytes().to_vec()).collect::<Vec<_>>(), Src::Command);
        o
    }
    #[test]
    fn clusters_and_values() {
        let x = o(&["-kj4", "-C", "sub", "all", "X=1", "--output-sync=line"]);
        assert!(x.keep_going());
        assert_eq!(x.jobs.v, Some(4));
        assert_eq!(x.dirs, vec![b"sub".to_vec()]);
        assert_eq!(x.goals, vec![b"all".to_vec()]);
        assert_eq!(x.overrides, vec![b"X=1".to_vec()]);
        assert_eq!(x.flags_text(false), b"k -j4 -Oline");
    }
    #[test]
    fn precedence() {
        let mut x = o(&["-S"]);
        x.decode_env(b"k", Src::Makefile);
        assert!(!x.keep_going());
    }
    #[test]
    fn warn_round_trip() {
        let x = o(&["--warn=invalid-ref:ignore", "--warn=error", "--warn=invalid-var:warn,,,undefined-var:error,,"]);
        assert_eq!(x.flags_text(false), b" --warn=error,invalid-ref:ignore,invalid-var,undefined-var:error");
    }
}
