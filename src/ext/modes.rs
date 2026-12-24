//! Small modes that look at the makefile, the cache or the project and print something.
use super::list::plain_targets;
use crate::state::*;
use crate::util::*;
use std::fmt::Write as _;
use std::time::{Duration, SystemTime};

/// True when one of these modes ran.
pub fn run(m: &mut Make, goals: &[FileId]) -> bool {
    if let Some(t) = m.o.val("why").map(String::from) {
        why(m, goals, &t)
    } else if let Some(d) = m.o.val("tree").map(String::from) {
        tree(m, goals, &d)
    } else if let Some(p) = m.o.val("vars").map(String::from) {
        vars(m, &p)
    } else if let Some(t) = m.o.val("expand").map(String::from) {
        let mut o = m.expand(t.as_bytes());
        o.push(b'\n');
        m.sout(&o)
    } else if m.o.on("stats") {
        stats(m, goals)
    } else if m.o.on("clean") {
        clean(m, goals)
    } else {
        return false;
    }
    true
}

fn why(m: &mut Make, goals: &[FileId], t: &str) {
    let all = m.reachable(goals);
    let want = m.lookup_file(t.as_bytes()).map(|f| m.resolve(f)).filter(|f| all.contains(f));
    let Some(want) = want else {
        let g = goals.first().map(|g| lossy(&m.files[*g].name).into_owned()).unwrap_or_default();
        m.fatal(None, format!("'{g}' does not need '{t}'"))
    };
    let mut from: Map<FileId, Option<FileId>> = goals.iter().map(|g| (*g, None)).collect();
    let mut q: std::collections::VecDeque<FileId> = goals.iter().copied().collect();
    while let Some(f) = q.pop_front() {
        if f == want {
            break;
        }
        for (d, _) in m.edges(f) {
            if !from.contains_key(&d) {
                from.insert(d, Some(f));
                q.push_back(d)
            }
        }
    }
    let mut chain = vec![want];
    while let Some(Some(p)) = from.get(chain.last().unwrap()) {
        chain.push(*p)
    }
    let mut o: Bytes = Vec::new();
    for (i, f) in chain.iter().rev().enumerate() {
        o.extend(std::iter::repeat(b' ').take(i * 2));
        o.extend_from_slice(if i > 0 { b"needs " } else { b"" });
        o.extend_from_slice(&m.files[*f].name);
        if let Some(l) = m.files[*f].cmds.as_ref().and_then(|c| c.floc.as_ref()) {
            o.extend_from_slice(&[b"  (", &l.file[..], format!(":{})", l.line).as_bytes()].concat())
        }
        o.push(b'\n')
    }
    let users = all.iter().filter(|f| m.edges(**f).iter().any(|e| e.0 == want)).count();
    if users > 1 {
        o.extend(format!("{users} targets need it directly; this is the shortest path\n").into_bytes())
    }
    m.sout(&o)
}

fn tree(m: &mut Make, goals: &[FileId], depth: &str) {
    let max = match depth {
        "" => usize::MAX,
        d => d.parse().ok().filter(|d| *d > 0).unwrap_or_else(|| m.fatal(None, format!("--tree: invalid depth '{d}'"))),
    };
    m.reachable(goals);
    let mut o = String::new();
    let mut seen: Set<FileId> = Default::default();
    // (file, prefix for this line, prefix for its children, level)
    let mut st: Vec<(FileId, String, String, usize, bool)> =
        goals.iter().rev().map(|g| (*g, String::new(), String::new(), 0, false)).collect();
    while let Some((f, pre, kids, lv, oo)) = st.pop() {
        let e = m.edges(f);
        let first = seen.insert(f);
        let mark = match (first, e.is_empty(), lv >= max) {
            (_, true, _) => "",
            (false, ..) => " (shown above)",
            (_, _, true) => " ...",
            _ => "",
        };
        let _ = writeln!(o, "{pre}{}{}{mark}", lossy(&m.files[f].name), if oo { " (order only)" } else { "" });
        if !first || lv >= max {
            continue;
        }
        let n = e.len();
        for (i, (d, oo)) in e.into_iter().enumerate().rev() {
            let (a, b) = if i + 1 == n { ("└─ ", "   ") } else { ("├─ ", "│  ") };
            st.push((d, format!("{kids}{a}"), format!("{kids}{b}"), lv + 1, oo))
        }
    }
    m.sout(o.as_bytes())
}

fn vars(m: &mut Make, pat: &str) {
    let mut v: Vec<VarRef> = m.global.borrow().values().cloned().collect();
    v.sort_by(|a, b| a.borrow().name.cmp(&b.borrow().name));
    let mut o: Bytes = Vec::new();
    for v in v {
        let b = v.borrow();
        let ours = matches!(b.origin, Origin::File | Origin::Command | Origin::Override | Origin::EnvOverride) && !b.name.starts_with(b"-*-");
        // without a pattern, only what the makefile and command line set
        let internal = b.floc.is_none() && b.origin == Origin::File;
        let show = if pat.is_empty() || pat == "*" { ours && !internal } else { fnmatch(pat.as_bytes(), &b.name) };
        if !show {
            continue;
        }
        let at = match (&b.floc, b.origin) {
            (Some(f), _) => format!("{}:{}", lossy(&f.file), f.line),
            (_, Origin::Command) => "command line".into(),
            (_, Origin::Env | Origin::EnvOverride) => "environment".into(),
            (_, Origin::Default) => "built in".into(),
            _ => "set by make".into(),
        };
        o.extend_from_slice(&[&b.name[..], if b.recursive { b" = " } else { b" := " }, &b.value, format!("  ({at})\n").as_bytes()].concat())
    }
    m.sout(&o)
}

fn stats(m: &mut Make, goals: &[FileId]) {
    let all = m.reachable(goals);
    let mut uses: Map<FileId, usize> = Default::default();
    let mut edges = 0;
    for f in &all {
        for (d, _) in m.edges(*f) {
            edges += 1;
            *uses.entry(d).or_default() += 1
        }
    }
    // longest path in steps, prerequisites first
    let mut level: Map<FileId, usize> = Default::default();
    for g in goals {
        let mut st = vec![(*g, false)];
        while let Some((f, done)) = st.pop() {
            if done {
                let l = m.edges(f).iter().filter_map(|e| level.get(&e.0)).max().copied().unwrap_or(0);
                level.insert(f, l + m.files[f].cmds.is_some() as usize);
            } else if !level.contains_key(&f) {
                level.insert(f, 0);
                st.push((f, true));
                st.extend(m.edges(f).into_iter().filter(|e| !level.contains_key(&e.0)).map(|e| (e.0, false)))
            }
        }
    }
    let made: Vec<FileId> = all.iter().copied().filter(|f| m.files[*f].cmds.is_some()).collect();
    let mut width: Map<usize, usize> = Default::default();
    for f in &made {
        *width.entry(level[f]).or_default() += 1
    }
    let mut top: Vec<(usize, FileId)> = uses.into_iter().map(|(f, n)| (n, f)).collect();
    top.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| m.files[a.1].name.cmp(&m.files[b.1].name)));
    let leaf = all.iter().filter(|f| m.files[**f].cmds.is_none() && !m.files[**f].phony).count();
    let mut o = format!(
        "targets with recipes  {}\nsource files          {leaf}\ndependencies          {edges}\npattern rules         {}\nlongest chain         {} steps\nwidest level          {} targets\n",
        made.len(),
        m.rules.iter().filter(|r| !r.removed && r.cmds.as_ref().is_some_and(|c| c.floc.is_some())).count(),
        level.values().max().unwrap_or(&0),
        width.values().max().unwrap_or(&0),
    );
    if top.first().is_some_and(|t| t.0 > 1) {
        o.push_str("most depended on:\n");
        for (n, f) in top.iter().take(5).filter(|t| t.0 > 1) {
            let _ = writeln!(o, "  {n:>5}  {}", lossy(&m.files[*f].name));
        }
    }
    m.sout(o.as_bytes())
}

/// Delete what the goals' recipes make. Sources, tracked files and anything outside this directory stay.
fn clean(m: &mut Make, goals: &[FileId]) {
    let mut roots = plain_targets(m);
    if !m.o.goals.is_empty() {
        roots = goals.to_vec()
    }
    let tracked: Set<Bytes> = std::process::Command::new("git")
        .args(["ls-files", "-z"])
        .stderr(std::process::Stdio::null())
        .output()
        .map(|o| o.stdout.split(|c| *c == 0).filter(|n| !n.is_empty()).map(|n| n.to_vec()).collect())
        .unwrap_or_default();
    let (mut n, mut size) = (0, 0);
    for f in m.reachable(&roots) {
        if m.files[f].cmds.is_none() || m.files[f].phony || m.files[f].precious {
            continue;
        }
        let mut names = vec![m.files[f].name.to_vec()];
        names.extend(m.depfile_name(f));
        for name in names {
            let p = path(&name);
            let inside = p.components().all(|c| matches!(c, std::path::Component::Normal(_) | std::path::Component::CurDir));
            let plain: Bytes = os_bytes(p.components().collect::<std::path::PathBuf>().as_os_str());
            let mk = m.makefiles.iter().any(|k| k.name[..] == name[..]);
            let Ok(md) = p.symlink_metadata() else { continue };
            if !inside || md.is_dir() || mk {
                continue;
            }
            if tracked.contains(&plain) {
                m.err(None, [b"keeping '", &name[..], b"': it is tracked by git"].concat());
                continue;
            }
            if !m.o.just_print {
                if let Err(e) = std::fs::remove_file(p) {
                    m.err(None, [&name[..], b": ", strerror(e.raw_os_error().unwrap_or(0)).as_bytes()].concat());
                    continue;
                }
            }
            n += 1;
            size += md.len();
            if !m.o.is_silent() {
                m.sout(&[b"rm ", &name[..], b"\n"].concat())
            }
        }
    }
    let verb = if m.o.just_print { "would remove" } else { "removed" };
    m.say(format!("{verb} {n} files, {}", human(size)))
}
fn human(n: u64) -> String {
    let mut x = n as f64;
    for u in ["bytes", "KB", "MB", "GB"] {
        if x < 1024.0 {
            return if u == "bytes" { format!("{n} bytes") } else { format!("{x:.1} {u}") };
        }
        x /= 1024.0
    }
    format!("{x:.1} TB")
}

/// `--only`: treat everything the goals depend on as done, then run the goals.
pub fn only(m: &mut Make, goals: &[Goal]) {
    let g: Vec<FileId> = goals.iter().map(|g| m.resolve(g.file)).collect();
    for f in m.reachable(&g) {
        if g.contains(&f) || m.files[f].dc_head.is_some_and(|h| g.contains(&h)) {
            m.files[f].must = true
        } else {
            for e in if m.files[f].dc.is_empty() { vec![f] } else { m.files[f].dc.clone() } {
                m.files[e].state = CState::Finished;
                m.files[e].status = Status::Success
            }
        }
    }
}

// ---- cache ------------------------------------------------------------------------------

fn entries(m: &Make) -> Vec<(std::path::PathBuf, SystemTime, u64)> {
    let mut v = Vec::new();
    let ls = |p: &std::path::Path| std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| e.path()).collect::<Vec<_>>();
    for e in ls(&m.cache_dir()).iter().flat_map(|a| ls(a)).flat_map(|b| ls(&b)) {
        // only directories this cache wrote
        let Ok(t) = std::fs::metadata(e.join("inputs")).and_then(|x| x.modified()) else { continue };
        let size = ls(&e).iter().filter_map(|f| f.metadata().ok()).map(|x| x.len()).sum();
        v.push((e, t, size))
    }
    v
}
pub fn cache_stats(m: &mut Make) -> ! {
    let e = entries(m);
    let size: u64 = e.iter().map(|x| x.2).sum();
    let mut o = format!("{}: {} entries, {}\n", m.cache_dir().display(), e.len(), human(size));
    if let Some(t) = e.iter().map(|x| x.1).min() {
        let d = SystemTime::now().duration_since(t).unwrap_or_default().as_secs() / 86400;
        let _ = writeln!(o, "least recently used {d} days ago");
    }
    m.sout(o.as_bytes());
    m.die(0)
}
pub fn cache_prune(m: &mut Make, lim: &str) -> ! {
    let mut e = entries(m);
    e.sort_by_key(|x| x.1);
    let days = lim.strip_suffix('d').and_then(|d| d.parse::<f64>().ok()).filter(|d| *d >= 0.0);
    let hours = lim.strip_suffix('h').and_then(|d| d.parse::<f64>().ok()).filter(|d| *d >= 0.0);
    let age = days.map(|d| d * 24.0).or(hours).map(|h| Duration::from_secs_f64((h * 3600.0).min(1e10)));
    let max = if age.is_none() { super::recipe::parse_size(lim) } else { None };
    if age.is_none() && max.is_none() {
        m.fatal(None, format!("--cache-prune: invalid limit '{lim}' (use an age like 30d or a size like 5G)"))
    }
    let mut left: u64 = e.iter().map(|x| x.2).sum();
    let (mut n, mut freed) = (0, 0);
    for (p, t, z) in e {
        let old = age.is_some_and(|a| SystemTime::now().duration_since(t).unwrap_or_default() >= a);
        if (old || max.is_some_and(|x| left > x)) && std::fs::remove_dir_all(&p).is_ok() {
            left -= z;
            freed += z;
            n += 1;
            let _ = p.parent().map(std::fs::remove_dir);
        }
    }
    m.sout(format!("removed {n} entries, {}; {} left\n", human(freed), human(left)).as_bytes());
    m.die(0)
}

// ---- completions and --init -------------------------------------------------------------

pub fn completions(m: &mut Make, shell: &str) -> ! {
    let opts = crate::opts::long_options();
    let all = opts.iter().map(|o| format!("--{}", o.0)).collect::<Vec<_>>().join(" ");
    let t = match shell {
        "bash" => format!(
            r#"_oxmake() {{
  local cur=${{COMP_WORDS[COMP_CWORD]}} dir=() i
  for ((i = 1; i < COMP_CWORD; i++)); do [[ ${{COMP_WORDS[i]}} == -C ]] && dir=(-C "${{COMP_WORDS[i+1]}}"); done
  if [[ $cur == -* ]]; then
    COMPREPLY=($(compgen -W "{all}" -- "$cur"))
  else
    COMPREPLY=($(compgen -W "$(oxmake "${{dir[@]}}" --print-targets 2>/dev/null)" -- "$cur") $(compgen -f -- "$cur"))
  fi
}}
complete -F _oxmake oxmake
"#
        ),
        "zsh" => format!(
            "#compdef oxmake\n_oxmake() {{\n  local -a targets\n  targets=(${{(f)\"$(oxmake --print-targets 2>/dev/null)\"}})\n  if [[ $PREFIX == -* ]]; then\n    compadd -- {all}\n  else\n    compadd -a targets\n    _files\n  fi\n}}\ncompdef _oxmake oxmake\n"
        ),
        "fish" => {
            let mut o = String::from("complete -c oxmake -a '(oxmake --print-targets 2>/dev/null)' -d target\n");
            for (n, req) in &opts {
                let _ = writeln!(o, "complete -c oxmake -l {n}{}", if *req { " -r" } else { "" });
            }
            o
        }
        s => m.fatal(None, format!("--completions: unknown shell '{s}' (use bash, zsh or fish)")),
    };
    m.sout(t.as_bytes());
    m.die(0)
}

const INIT_C: &str = "\
CFLAGS ?= -O2 -Wall -Wextra
SRC := $(wildcard *.@X@ src/*.@X@)
OBJ := $(SRC:%.@X@=build/%.o)

.MKDIRS:
.TRACK_RECIPES:

##@ Build
all: build/@N@ ## Compile everything

build/@N@: $(OBJ)
\t$(@CC@) $(LDFLAGS) -o $@ $^ $(LDLIBS)

build/%.o: .DEPFILE = build/$*.d
build/%.o: %.@X@
\t$(@CC@) $(@F@) -MMD -MF build/$*.d -c -o $@ $<

##@ Tidy
clean: ## Remove build products
\trm -rf build

.PHONY: all clean
";
pub fn init(m: &mut Make) -> ! {
    if let Some(n) = ["GNUmakefile", "makefile", "Makefile"].iter().find(|n| std::path::Path::new(n).exists()) {
        m.fatal(None, format!("--init: {n} already exists"))
    }
    let has = |n: &str| std::path::Path::new(n).exists();
    let ext = |e: &str| [".", "src"].iter().any(|d| std::fs::read_dir(d).into_iter().flatten().flatten().any(|f| f.path().extension().is_some_and(|x| x == e)));
    let name = getcwd().map(|d| lossy(basename(&d)).into_owned()).unwrap_or_default();
    let name: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') { c } else { '_' }).collect();
    let name = if name.is_empty() { "app".to_string() } else { name };
    let simple = |rows: &[(&str, &str, &str)]| {
        let mut o = String::from("##@ Tasks\n");
        for (t, d, c) in rows {
            let _ = write!(o, "{t}: ## {d}\n\t{c}\n\n");
        }
        o + ".PHONY: " + &rows.iter().map(|r| r.0).collect::<Vec<_>>().join(" ") + "\n"
    };
    let (what, t) = if has("Cargo.toml") {
        ("Rust", simple(&[("build", "Compile", "cargo build --release"), ("test", "Run the tests", "cargo test"), ("lint", "Check style", "cargo clippy"), ("clean", "Remove build products", "cargo clean")]))
    } else if has("go.mod") {
        ("Go", simple(&[("build", "Compile", "go build ./..."), ("test", "Run the tests", "go test ./..."), ("lint", "Check for mistakes", "go vet ./..."), ("clean", "Remove build products", "go clean")]))
    } else if has("package.json") {
        ("Node", simple(&[("install", "Install packages", "npm ci"), ("build", "Build", "npm run build"), ("test", "Run the tests", "npm test")]))
    } else if has("pyproject.toml") || has("setup.py") {
        ("Python", simple(&[("install", "Install for development", "python3 -m pip install -e ."), ("test", "Run the tests", "python3 -m pytest")]))
    } else if ext("c") {
        ("C", INIT_C.replace("@X@", "c").replace("@CC@", "CC").replace("@F@", "CFLAGS").replace("@N@", &name))
    } else if ext("cpp") || ext("cc") {
        let x = if ext("cpp") { "cpp" } else { "cc" };
        ("C++", INIT_C.replace("@X@", x).replace("@CC@", "CXX").replace("@F@", "CXXFLAGS").replace("@N@", &name).replace("CFLAGS ?=", "CXXFLAGS ?="))
    } else {
        ("generic", simple(&[("build", "Say what building means here", "@echo 'edit the Makefile'; false")]))
    };
    if let Err(e) = std::fs::write("Makefile", t) {
        m.fatal(None, format!("--init: {}", strerror(e.raw_os_error().unwrap_or(0))))
    }
    m.say(format!("wrote a {what} Makefile; run oxmake --list to see its targets"));
    m.die(0)
}
