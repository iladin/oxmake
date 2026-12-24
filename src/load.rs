//! `load` directive and the C extension API (gmk_*).
use crate::state::*;
use crate::util::*;
use std::ffi::{c_char, c_int, c_uint, c_ulong, c_void, CStr};

pub type CFunc = unsafe extern "C" fn(*const c_char, c_uint, *mut *mut c_char) -> *mut c_char;
pub struct ExtFunc {
    pub func: CFunc,
    pub min: usize,
    pub max: usize,
    pub expand: bool,
    owner: Str,
}
pub struct Loaded {
    pub name: Str,
    handle: *mut c_void,
    unload: Option<unsafe extern "C" fn()>,
    spec: Bytes,
    floc: Option<Floc>,
}
#[repr(C)]
pub struct CFloc {
    file: *const c_char,
    line: c_ulong,
}

static mut MAKE: *mut Make = std::ptr::null_mut();
static mut OWNER: Option<Str> = None;
/// Extension callbacks reach the interpreter through this pointer.
pub fn register(m: &mut Make) {
    unsafe { MAKE = m }
}
fn make() -> &'static mut Make {
    // SAFETY: callbacks only run on the main thread, while `Make` is alive in main().
    unsafe { &mut *MAKE }
}

fn to_c(b: &[u8]) -> *mut c_char {
    unsafe {
        let p = libc::malloc(b.len() + 1) as *mut u8;
        std::ptr::copy_nonoverlapping(b.as_ptr(), p, b.len());
        *p.add(b.len()) = 0;
        p as *mut c_char
    }
}

#[no_mangle]
pub extern "C" fn gmk_alloc(n: c_uint) -> *mut c_char {
    unsafe { libc::malloc(n.max(1) as usize) as *mut c_char }
}
#[no_mangle]
pub extern "C" fn gmk_free(p: *mut c_char) {
    unsafe { libc::free(p as *mut c_void) }
}
/// # Safety
/// `t` must be a valid C string and `f` null or a valid location.
#[no_mangle]
pub unsafe extern "C" fn gmk_eval(t: *const c_char, f: *const CFloc) {
    let floc = f.as_ref().map(|f| Floc { file: s(CStr::from_ptr(f.file).to_bytes()), line: f.line as usize });
    make().eval_text(CStr::from_ptr(t).to_bytes(), floc)
}
/// # Safety
/// `t` must be a valid C string.
#[no_mangle]
pub unsafe extern "C" fn gmk_expand(t: *const c_char) -> *mut c_char {
    to_c(&make().expand(CStr::from_ptr(t).to_bytes()))
}
/// # Safety
/// `name` must be a valid C string.
#[no_mangle]
pub unsafe extern "C" fn gmk_add_function(name: *const c_char, f: CFunc, min: c_uint, max: c_uint, flags: c_uint) {
    let n = CStr::from_ptr(name).to_bytes();
    let m = make();
    if n.is_empty() || n.len() > 255 {
        m.fatal_here([b"Invalid function name: ", n].concat())
    }
    if min > 255 || max > 255 || (max != 0 && max < min) {
        m.fatal_here([b"Invalid minimum or maximum argument count for function ", n].concat())
    }
    let owner = (*std::ptr::addr_of!(OWNER)).clone().unwrap_or_else(|| s(b""));
    m.ext_funcs.insert(s(n), ExtFunc { func: f, min: min as usize, max: max as usize, expand: flags & 1 == 0, owner });
}

/// Keeps the API symbols in the executable.
#[used]
static KEEP: (
    extern "C" fn(c_uint) -> *mut c_char,
    extern "C" fn(*mut c_char),
    unsafe extern "C" fn(*const c_char, *const CFloc),
    unsafe extern "C" fn(*const c_char) -> *mut c_char,
    unsafe extern "C" fn(*const c_char, CFunc, c_uint, c_uint, c_uint),
) = (gmk_alloc, gmk_free, gmk_eval, gmk_expand, gmk_add_function);

impl Make {
    pub fn call_ext(&mut self, out: &mut Bytes, name: &[u8], args: Vec<Bytes>, f: CFunc) {
        register(self);
        let n = cstr(name);
        let c: Vec<_> = args.iter().map(|a| cstr(a)).collect();
        let mut p: Vec<*mut c_char> = c.iter().map(|x| x.as_ptr() as *mut _).collect();
        p.push(std::ptr::null_mut());
        unsafe {
            let r = f(n.as_ptr(), args.len() as c_uint, p.as_mut_ptr());
            if !r.is_null() {
                out.extend_from_slice(CStr::from_ptr(r).to_bytes());
                libc::free(r as *mut c_void)
            }
            libc::fflush(std::ptr::null_mut());
        }
    }

    pub fn load_object(&mut self, spec: &[u8], floc: Option<Floc>, dontcare: bool) {
        let (name, setup) = match spec.iter().position(|&c| c == b'(') {
            Some(i) if spec.last() == Some(&b')') => (&spec[..i], Some(spec[i + 1..spec.len() - 1].to_vec())),
            _ => (spec, None),
        };
        let name = name.strip_prefix(b"./").unwrap_or(name);
        if self.loaded.iter().any(|l| &l.name[..] == name) {
            return;
        }
        let setup = setup.unwrap_or_else(|| {
            let b = basename(name);
            let b = &b[..b.iter().position(|&c| c == b'.').unwrap_or(b.len())];
            let mut v: Bytes = b.iter().map(|&c| if c.is_ascii_alphanumeric() { c } else { b'_' }).collect();
            v.extend_from_slice(b"_gmk_setup");
            v
        });
        let file = self.enter(name);
        let p = if name.contains(&b'/') { name.to_vec() } else { [b"./", name].concat() };
        let c = cstr(&p);
        let h = unsafe { libc::dlopen(c.as_ptr(), libc::RTLD_LAZY | libc::RTLD_GLOBAL) };
        let mut keep = 0;
        if h.is_null() {
            if !dontcare {
                let e = unsafe {
                    let e = libc::dlerror();
                    if e.is_null() { b"unknown error".to_vec() } else { CStr::from_ptr(e).to_bytes().to_vec() }
                };
                let e = e.strip_prefix(b"./").map(|x| x.to_vec()).unwrap_or(e);
                self.err(floc.as_ref(), e);
                self.fatal(floc.as_ref(), [name, b": failed to load"].concat())
            }
        } else {
            let sc = cstr(&setup);
            let sym = unsafe { libc::dlsym(h, sc.as_ptr()) };
            if sym.is_null() {
                let m = [b"Failed to load symbol ", &setup[..], b" from ", name].concat();
                self.fatal(floc.as_ref(), m)
            }
            register(self);
            let fc = cstr(floc.as_ref().map(|f| &f.file[..]).unwrap_or(b""));
            let cf = CFloc { file: fc.as_ptr(), line: floc.as_ref().map_or(0, |f| f.line as c_ulong) };
            let un = cstr(&[&setup[..setup.len().saturating_sub(10)], b"_gmk_unload"].concat());
            let un2 = {
                let b = basename(name);
                let b = &b[..b.iter().position(|&c| c == b'.').unwrap_or(b.len())];
                cstr(&[b, b"_gmk_unload"].concat())
            };
            keep = unsafe {
                std::ptr::addr_of_mut!(OWNER).write(Some(s(name)));
                // SAFETY: the object promises this signature by exporting the setup symbol.
                let f: unsafe extern "C" fn(c_uint, *const CFloc) -> c_int = std::mem::transmute(sym);
                let r = f(1, &cf);
                libc::fflush(std::ptr::null_mut());
                r
            };
            let unload = unsafe {
                let mut u = libc::dlsym(h, un2.as_ptr());
                if u.is_null() {
                    u = libc::dlsym(h, un.as_ptr())
                }
                (!u.is_null()).then(|| std::mem::transmute::<*mut c_void, unsafe extern "C" fn()>(u))
            };
            if keep == 0 {
                if !dontcare {
                    self.fatal(floc.as_ref(), [name, b": failed to load"].concat())
                }
                return;
            }
            self.loaded.push(Loaded { name: s(name), handle: h, unload, spec: spec.to_vec(), floc: floc.clone() });
            let old = self.lookup_global(b".LOADED").map(|v| v.borrow().value.to_vec()).unwrap_or_default();
            let new = if old.is_empty() { name.to_vec() } else { [&old[..], b" ", name].concat() };
            self.set_global(b".LOADED", &new, Origin::Default, false);
        }
        if keep != -1 {
            // rebuilt like an included makefile when it has a rule
            self.files[file].loaded = !h.is_null();
            self.makefiles.push(MkFile { name: s(name), file, mtime: 0, dontcare, errno: 0, floc })
        }
    }

    /// A loaded object is about to be rebuilt: let go of the old one.
    pub fn unload_for_rebuild(&mut self, f: FileId) {
        let n = self.files[f].name.clone();
        if let Some(l) = self.loaded.iter().find(|l| l.name == n) {
            self.feat.reload.push((f, l.spec.clone(), l.floc.clone()));
            self.unload(Some(&n))
        }
    }
    pub fn reload_objects(&mut self) {
        for (f, spec, floc) in std::mem::take(&mut self.feat.reload) {
            if self.files[f].status == Status::Success {
                self.load_object(&spec, floc, false)
            }
        }
    }

    pub fn unload(&mut self, name: Option<&[u8]>) {
        let all = std::mem::take(&mut self.loaded);
        for l in all {
            if name.map_or(true, |n| n == &l.name[..]) {
                self.ext_funcs.retain(|_, f| f.owner != l.name);
                unsafe {
                    if let Some(u) = l.unload {
                        u();
                        libc::fflush(std::ptr::null_mut());
                    }
                    libc::dlclose(l.handle);
                }
            } else {
                self.loaded.push(l)
            }
        }
    }
}
