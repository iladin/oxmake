//! Messages, `-O` output synchronisation and directory banners.
use crate::state::*;
use crate::util::*;

#[derive(Default)]
pub struct Output {
    /// where messages go while a synchronised context is active
    pub cur: Option<Pipe>,
    /// output produced while reading makefiles
    pub make_ctx: Option<Pipe>,
    pub mutex: Option<i32>,
    pub mutex_owned: Option<Bytes>,
    pub entered: bool,
    pub stdout_failed: Option<i32>,
    pub same_file: bool,
    pub disabled: bool,
}
/// Temporary files standing in for stdout and stderr.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Pipe {
    pub out: i32,
    pub err: i32,
}

pub fn tmpdir() -> Bytes {
    for v in ["MAKE_TMPDIR", "TMPDIR"] {
        if let Some(d) = std::env::var_os(v).filter(|d| !d.is_empty()) {
            return os_bytes(&d);
        }
    }
    b"/tmp".to_vec()
}

/// Create a unique file; returns its descriptor (close-on-exec) and name.
pub fn temp_file(prefix: &str) -> Result<(i32, Bytes), i32> {
    let mut t = [&tmpdir()[..], b"/", prefix.as_bytes(), b"XXXXXX\0"].concat();
    let fd = unsafe { libc::mkstemp(t.as_mut_ptr() as *mut _) };
    if fd < 0 {
        return Err(errno());
    }
    set_cloexec(fd, true);
    t.pop();
    Ok((fd, t))
}
fn anon() -> Result<i32, i32> {
    let (fd, n) = temp_file("GMo")?;
    let _ = std::fs::remove_file(path(&n));
    unsafe {
        let f = libc::fcntl(fd, libc::F_GETFL);
        libc::fcntl(fd, libc::F_SETFL, f | libc::O_APPEND)
    };
    Ok(fd)
}

impl Make {
    pub fn sout(&mut self, b: &[u8]) {
        let fd = self.out.cur.map(|p| p.out).unwrap_or(1);
        if !write_all_fd(fd, b) && fd == 1 {
            self.out.stdout_failed.get_or_insert(errno());
        }
    }
    pub fn eout(&mut self, b: &[u8]) {
        let fd = self.out.cur.map(|p| p.err).unwrap_or(2);
        write_all_fd(fd, b);
    }

    pub fn sync_mode(&self) -> Sync {
        if self.out.disabled {
            return Sync::None;
        }
        match self.o.sync.v.as_deref() {
            Some("line") => Sync::Line,
            Some("target") | Some("") => Sync::Target,
            Some("recurse") => Sync::Recurse,
            _ => Sync::None,
        }
    }

    /// Prepare the lock shared by every make in the tree.
    pub fn init_sync(&mut self) {
        unsafe {
            let mut a: libc::stat = std::mem::zeroed();
            let mut b: libc::stat = std::mem::zeroed();
            self.out.same_file = libc::fstat(1, &mut a) == 0
                && libc::fstat(2, &mut b) == 0
                && a.st_dev == b.st_dev
                && a.st_ino == b.st_ino;
        }
        if self.sync_mode() == Sync::None || self.out.mutex.is_some() {
            return;
        }
        if let Some(p) = self.o.sync_mutex.clone().and_then(|m| m.strip_prefix("fnm:").map(String::from)) {
            let c = cstr(p.as_bytes());
            let fd = unsafe { libc::open(c.as_ptr(), libc::O_RDWR | libc::O_CLOEXEC) };
            if fd >= 0 {
                self.out.mutex = Some(fd);
                return;
            }
            self.err(None, format!("invalid output sync mutex: {p}"));
        }
        match temp_file("GMx") {
            Ok((fd, n)) => {
                self.out.mutex = Some(fd);
                self.o.sync_mutex = Some(format!("fnm:{}", lossy(&n)));
                self.out.mutex_owned = Some(n)
            }
            Err(e) => {
                self.err(None, format!("cannot open output-sync lock file, suppressing output-sync: {}", strerror(e)));
                self.out.disabled = true
            }
        }
    }

    pub fn new_ctx(&mut self) -> Option<Pipe> {
        if self.sync_mode() == Sync::None {
            return None;
        }
        self.force_ctx()
    }
    pub fn force_ctx(&mut self) -> Option<Pipe> {
        let out = match anon() {
            Ok(f) => f,
            Err(e) => {
                self.err(None, format!("cannot create temporary file, suppressing output-sync: {}", strerror(e)));
                self.out.disabled = true;
                return None;
            }
        };
        if self.out.same_file {
            return Some(Pipe { out, err: out });
        }
        match anon() {
            Ok(err) => Some(Pipe { out, err }),
            Err(_) => Some(Pipe { out, err: out }),
        }
    }

    pub fn close_ctx(&mut self, p: Pipe) {
        self.dump_ctx(p);
        unsafe {
            libc::close(p.out);
            if p.err != p.out {
                libc::close(p.err);
            }
        }
    }

    /// Copy a context's contents to the real descriptors as one uninterrupted block.
    pub fn dump_ctx(&mut self, p: Pipe) {
        let size = |fd| unsafe { libc::lseek(fd, 0, libc::SEEK_END) };
        if size(p.out) <= 0 && (p.err == p.out || size(p.err) <= 0) {
            return;
        }
        let saved = self.out.cur.take();
        let m = self.out.mutex;
        let lock = |t: i32| unsafe {
            if let Some(fd) = m {
                let mut fl: libc::flock = std::mem::zeroed();
                fl.l_type = t as _;
                fl.l_whence = libc::SEEK_SET as _;
                fl.l_len = 1;
                while libc::fcntl(fd, libc::F_SETLKW, &fl) == -1 && errno() == libc::EINTR {}
            }
        };
        lock(libc::F_WRLCK as i32);
        let banner = self.print_dir() && self.sync_mode() != Sync::Recurse && !self.out.entered;
        if banner {
            self.dir_banner(true)
        }
        self.copy_fd(p.out, 1);
        if p.err != p.out {
            self.copy_fd(p.err, 2)
        }
        if banner {
            self.dir_banner(false)
        }
        lock(libc::F_UNLCK as i32);
        self.out.cur = saved;
    }
    fn copy_fd(&mut self, from: i32, to: i32) {
        let mut buf = vec![0u8; 65536];
        unsafe { libc::lseek(from, 0, libc::SEEK_SET) };
        loop {
            let n = unsafe { libc::read(from, buf.as_mut_ptr() as *mut _, buf.len()) };
            if n <= 0 {
                break;
            }
            if to == 1 {
                self.sout(&buf[..n as usize])
            } else {
                self.eout(&buf[..n as usize])
            }
        }
        unsafe {
            libc::ftruncate(from, 0);
            libc::lseek(from, 0, libc::SEEK_SET);
        }
    }

    // ---- "Entering directory" -----------------------------------------------------------

    pub fn print_dir(&self) -> bool {
        match self.o.printdir.v {
            Some(b) => b,
            None => !self.o.is_silent() && !self.o.question && !self.feat.quiet_dirs && (self.level > 0 || !self.o.dirs.is_empty()),
        }
    }
    pub fn dir_banner(&mut self, enter: bool) {
        let w: &[u8] = if enter { b"Entering" } else { b"Leaving" };
        let m = match getcwd() {
            Some(d) => [w, b" directory '", &d, b"'"].concat(),
            None => [w, b" an unknown directory"].concat(),
        };
        self.say(m)
    }
    /// Announce the working directory once, unless `-O` will do it per block.
    pub fn enter_dir(&mut self) {
        if !self.out.entered && self.print_dir() && matches!(self.sync_mode(), Sync::None | Sync::Recurse) {
            self.out.entered = true;
            self.dir_banner(true)
        }
    }
    pub fn leave_dir(&mut self) {
        if self.out.entered {
            self.out.entered = false;
            self.dir_banner(false)
        }
    }
}
