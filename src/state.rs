//! Shared data model: the `Make` state plus the small types every module uses.
use crate::util::*;
use std::cell::RefCell;
use std::rc::Rc;

pub type FileId = usize;

#[derive(Clone, Debug, PartialEq)]
pub struct Floc {
    pub file: Str,
    pub line: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Origin {
    Default,
    Env,
    File,
    EnvOverride,
    Command,
    Override,
    Automatic,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Export {
    Default,
    Yes,
    No,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Flavor {
    Recursive,
    Simple,
    /// `:::=` — expand now, then re-escape so the value is still recursive
    Expand,
    Append,
    Shell,
    /// a value appended verbatim (used for pattern-specific `+=`)
    AppendValue,
}
pub struct Var {
    pub name: Str,
    pub value: Str,
    pub floc: Option<Floc>,
    pub origin: Origin,
    pub recursive: bool,
    /// target-specific `+=`: the enclosing scope's value is prepended at expansion time
    pub append: bool,
    pub per_target: bool,
    pub private: bool,
    pub export: Export,
    pub expanding: bool,
    /// how many recursive expansions `$(call)` still permits
    pub exp_count: u32,
}
pub type VarRef = Rc<RefCell<Var>>;
pub type VarSet = Rc<RefCell<Map<Str, VarRef>>>;

/// One link of a variable scope chain, innermost first.
pub struct ScopeNode {
    pub set: VarSet,
    pub next: Option<Scope>,
    /// crossing to `next` enters a parent target's scope, which hides `private` variables
    pub next_is_parent: bool,
}
pub type Scope = Rc<ScopeNode>;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CState {
    NotStarted,
    DepsRunning,
    Running,
    Finished,
}
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Status {
    Success,
    None,
    Question,
    Failed,
}

pub mod mt {
    //! Modification times in ns since the epoch, with sentinels below MIN.
    pub const UNKNOWN: i64 = 0;
    pub const NONE: i64 = 1;
    pub const OLD: i64 = 2;
    pub const NEW: i64 = i64::MAX;
}

#[derive(Clone, Debug)]
pub struct Dep {
    pub name: Str,
    pub file: Option<FileId>,
    pub order_only: bool,
    pub changed: bool,
    pub wait: bool,
    /// from .EXTRA_PREREQS: affects the build but not the automatic variables
    pub hidden: bool,
    /// Some(stem) when `name` is unexpanded text awaiting secondary expansion
    pub second: Option<Option<Str>>,
    /// discovered through a depfile: may silently vanish
    pub soft: bool,
}
impl Dep {
    pub fn new(name: Str) -> Dep {
        Dep { name, file: None, order_only: false, changed: false, wait: false, hidden: false, second: None, soft: false }
    }
}

pub const F_RECURSE: u8 = 1;
pub const F_SILENT: u8 = 2;
pub const F_NOERROR: u8 = 4;

pub struct Cmds {
    pub floc: Option<Floc>,
    pub text: Bytes,
    pub prefix: u8,
    pub lines: RefCell<Option<Rc<Vec<(Bytes, u8)>>>>,
}

#[derive(Default)]
pub struct File {
    pub name: Str,
    /// name after vpath search
    pub hname: Str,
    pub vpath: Option<Str>,
    pub deps: Vec<Dep>,
    pub cmds: Option<Rc<Cmds>>,
    pub stem: Option<Str>,
    pub also_make: Vec<FileId>,
    /// all entries of a double-colon target, in definition order (on the head only)
    pub dc: Vec<FileId>,
    pub dc_head: Option<FileId>,
    pub renamed: Option<FileId>,
    pub vars: Option<VarSet>,
    pub scope: Option<Scope>,
    pub pat_searched: bool,
    pub parent: Option<FileId>,
    pub waiters: Vec<FileId>,
    pub npending: usize,
    pub order: usize,
    pub walk: usize,
    pub root: usize,
    pub mtime: i64,
    pub mtime_before: i64,
    pub state: CState,
    pub status: Status,
    pub is_target: bool,
    pub builtin: bool,
    pub phony: bool,
    pub intermediate: bool,
    pub secondary: bool,
    pub notintermediate: bool,
    pub explicit: bool,
    pub precious: bool,
    pub dontcare: bool,
    pub no_diag: bool,
    pub cmd_target: bool,
    pub grouped: bool,
    pub tried_implicit: bool,
    pub updating: bool,
    pub ignore_vpath: bool,
    pub low_res: bool,
    pub loaded: bool,
    pub snapped: bool,
    pub ran: bool,
    pub started: bool,
    pub touched: bool,
    /// a remake was already decided on an earlier visit
    pub must: bool,
    pub seen: bool,
    pub wait_here: bool,
    pub suffix_builtin: bool,
    pub doc: Option<Str>,
    pub group: Option<Str>,
}
impl Default for CState {
    fn default() -> Self {
        CState::NotStarted
    }
}
impl Default for Status {
    fn default() -> Self {
        Status::None
    }
}

/// Implicit (pattern) rule.
pub struct PatRule {
    pub targets: Vec<Pat>,
    pub tnames: Vec<Str>,
    pub deps: Vec<Dep>,
    pub cmds: Option<Rc<Cmds>>,
    pub terminal: bool,
    pub in_use: bool,
    pub builtin: bool,
    pub removed: bool,
}

pub struct PatVar {
    pub pat: Pat,
    pub name: Str,
    pub value: Str,
    pub floc: Option<Floc>,
    pub origin: Origin,
    pub flavor: Flavor,
    pub conditional: bool,
    pub private: bool,
    pub export: Export,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sync {
    None,
    Line,
    Target,
    Recurse,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WAct {
    Ignore,
    Warn,
    Error,
}
pub const W_CIRC: usize = 0;
pub const W_IREF: usize = 1;
pub const W_IVAR: usize = 2;
pub const W_UNDEF: usize = 3;
pub const WNAMES: [&str; 4] = ["circular-dep", "invalid-ref", "invalid-var", "undefined-var"];

#[derive(Default, Clone)]
pub struct WarnSpec {
    pub global: Option<WAct>,
    pub each: [Option<WAct>; 4],
}

pub struct Goal {
    pub file: FileId,
    pub changed: bool,
    pub done: bool,
    pub wait: bool,
    pub makefile: Option<usize>,
}

/// A makefile that was read (or should have been).
pub struct MkFile {
    pub name: Str,
    pub file: FileId,
    pub mtime: i64,
    pub dontcare: bool,
    pub errno: i32,
    pub floc: Option<Floc>,
}

pub struct Make {
    pub prog: String,
    pub argv0: Bytes,
    pub level: u32,
    pub restarts: u32,
    pub o: crate::opts::Opts,
    // variables
    pub global: VarSet,
    pub scope: Scope,
    pub global_scope: Scope,
    pub patvars: Vec<PatVar>,
    pub export_all: bool,
    pub orig_env: Vec<(Bytes, Bytes)>,
    pub env_recursion: u32,
    pub var_changes: u64,
    pub vars_cache: u64,
    pub call_depth: usize,
    pub reading: Option<Floc>,
    pub expanding_floc: Option<Floc>,
    /// definition site of the variable being expanded, for errors in its text
    pub var_floc: Option<Floc>,
    pub finish_count: u64,
    pub in_ref_warn: bool,
    // reader
    pub cond: Vec<crate::parse::Cond>,
    pub makefiles: Vec<MkFile>,
    pub eval_depth: usize,
    pub recipe_prefix: u8,
    pub snapped: bool,
    pub second_expansion: bool,
    pub posix: bool,
    pub one_shell: bool,
    pub include_dirs: Vec<Bytes>,
    pub default_goal_seen: Option<Str>,
    // graph
    pub files: Vec<File>,
    pub names: Map<Str, FileId>,
    pub rules: Vec<PatRule>,
    pub vpaths: Vec<(Pat, Vec<Str>)>,
    pub general_vpath: Option<Vec<Str>>,
    pub gpath: Vec<Str>,
    pub dirs: crate::files::DirCache,
    pub all_secondary: bool,
    pub no_intermediates: bool,
    pub not_parallel: bool,
    pub ignore_all: bool,
    pub silent_all: bool,
    pub delete_on_error: bool,
    pub default_file: Option<FileId>,
    pub ambiguous_cache: Option<()>,
    // update engine
    pub goals: Vec<Goal>,
    pub cur_root: usize,
    pub ready: std::collections::BinaryHeap<std::cmp::Reverse<(usize, FileId)>>,
    pub walk_epoch: usize,
    pub order: usize,
    pub commands_started: u64,
    pub cmd_generation: u64,
    pub rebuilding_makefiles: bool,
    pub force_walk: bool,
    pub clock_skew: bool,
    pub jobs: crate::job::Jobs,
    pub out: crate::output::Output,
    pub loaded: Vec<crate::load::Loaded>,
    pub ext_funcs: Map<Str, crate::load::ExtFunc>,
    pub shuffle_rng: u64,
    pub feat: crate::ext::Feat,
}

impl Make {
    pub fn prefix(&self, f: Option<&Floc>) -> Bytes {
        match f {
            Some(f) => [&f.file[..], format!(":{}: ", f.line).as_bytes()].concat(),
            None if self.level == 0 => format!("{}: ", self.prog).into_bytes(),
            None => format!("{}[{}]: ", self.prog, self.level).into_bytes(),
        }
    }
    /// Diagnostic on stderr with make's standard prefix.
    pub fn err(&mut self, f: Option<&Floc>, msg: impl AsRef<[u8]>) {
        let m = [&self.prefix(f)[..], msg.as_ref(), b"\n"].concat();
        self.eout(&m)
    }
    /// Message on stdout with make's standard prefix.
    pub fn say(&mut self, msg: impl AsRef<[u8]>) {
        let m = [&self.prefix(None)[..], msg.as_ref(), b"\n"].concat();
        self.sout(&m)
    }
    pub fn fatal(&mut self, f: Option<&Floc>, msg: impl AsRef<[u8]>) -> ! {
        let m = [&self.prefix(f)[..], b"*** ", msg.as_ref(), b".  Stop.\n"].concat();
        self.eout(&m);
        self.die(2)
    }
    /// Location used for errors raised while expanding.
    pub fn here(&self) -> Option<Floc> {
        self.var_floc.clone().or_else(|| self.use_site())
    }
    /// Location of the makefile text that started the expansion.
    pub fn use_site(&self) -> Option<Floc> {
        self.expanding_floc.clone().or_else(|| self.reading.clone())
    }
    pub fn fatal_here(&mut self, msg: impl AsRef<[u8]>) -> ! {
        let f = self.here();
        self.fatal(f.as_ref(), msg)
    }
}
