//! Features beyond GNU make. Everything here is opt-in.
use crate::job::Job;
use crate::state::*;
use crate::util::*;
use std::time::Duration;
pub mod funcs;
pub mod hash;
pub mod list;
pub mod watch;

#[derive(Default)]
pub struct Feat {
    pub want_docs: bool,
    pub target_lines: Map<Str, Floc>,
    pub ignore: Set<FileId>,
    pub silent: Set<FileId>,
    pub warned_suffix: Set<FileId>,
    pub global_extra: Vec<Dep>,
    pub flag_patterns: Vec<FileId>,
    pub pattern_peers: Set<(FileId, FileId)>,
    pub pipe_fds: Option<(i32, i32)>,
    pub main_phase: bool,
    pub had_overrides: bool,
    pub quiet_dirs: bool,
    /// loaded objects taken out for rebuilding: (file, spec, location)
    pub reload: Vec<(FileId, Bytes, Option<Floc>)>,
    pub pools: Map<Str, usize>,
    pub failures: Vec<(Str, Bytes, String)>,
}
#[derive(Default)]
pub struct Limits {
    pub pool: Option<Str>,
    pub timeout: Option<Duration>,
    pub retries: u32,
}
pub fn fmt_dur(d: Duration) -> String {
    format!("{:.1}s", d.as_secs_f64())
}
impl Make {
    pub fn limits(&mut self, _f: FileId) -> Limits {
        Limits::default()
    }
    pub fn before_recipe(&mut self, _f: FileId) -> bool {
        false
    }
    pub fn after_recipe(&mut self, _f: FileId) {}
    pub fn progress(&mut self, _f: FileId) {}
    pub fn note_done(&mut self, _j: &Job, _s: Status) {}
    pub fn snap_ext(&mut self) {}
    pub fn add_ext_deps(&mut self, _f: FileId) {}
    pub fn refine_staleness(&mut self, _f: FileId, must: bool, _n: &[Str], _w: &mut &'static str) -> bool {
        must
    }
    pub fn dotenv(&mut self, _n: &[u8], _q: bool) {}
}

pub fn run_mode(_m: &mut Make, _g: &[Goal]) -> bool {
    false
}
pub fn finish(_m: &mut Make) {}
