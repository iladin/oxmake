//! A scratch directory with a makefile, and oxmake to run in it.
#![allow(dead_code)]
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

pub struct Dir(pub PathBuf);
static N: AtomicUsize = AtomicUsize::new(0);
impl Dir {
    pub fn new(makefile: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("oxt-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&d).unwrap();
        let d = Dir(d);
        d.put("Makefile", makefile);
        d
    }
    pub fn put(&self, n: &str, t: &str) {
        std::fs::write(self.0.join(n), t).unwrap()
    }
    pub fn get(&self, n: &str) -> String {
        std::fs::read_to_string(self.0.join(n)).unwrap_or_else(|e| panic!("{n}: {e}"))
    }
    pub fn has(&self, n: &str) -> bool {
        self.0.join(n).exists()
    }
    /// Set a file's time to `s` seconds ago.
    pub fn age(&self, n: &str, s: u64) {
        let f = std::fs::File::options().write(true).open(self.0.join(n)).unwrap();
        f.set_modified(std::time::SystemTime::now() - Duration::from_secs(s)).unwrap()
    }
    pub fn cmd(&self, a: &[&str]) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_oxmake"));
        c.args(a).current_dir(&self.0).env_remove("MAKEFLAGS").env_remove("MAKELEVEL");
        c
    }
    pub fn run(&self, a: &[&str]) -> Output {
        let o = self.cmd(a).stdin(Stdio::null()).output().unwrap();
        // step past the filesystem clock's granularity so the next write is visibly newer
        std::thread::sleep(Duration::from_millis(15));
        o
    }
    /// Run successfully and return stdout.
    pub fn ok(&self, a: &[&str]) -> String {
        let o = self.run(a);
        assert!(o.status.success(), "{a:?}: {}{}", out(&o), err(&o));
        out(&o)
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
pub fn out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}
pub fn err(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}
pub fn has_program(p: &str) -> bool {
    Command::new(p).arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok()
}

