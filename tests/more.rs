//! End-to-end tests of time travel, the AI tools and the second set of extensions.
mod common;
use common::*;
use std::io::Write;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn feed(d: &Dir, a: &[&str], input: &str) -> std::process::Output {
    let mut c = d.cmd(a).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    c.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
    c.wait_with_output().unwrap()
}
fn git(d: &Dir, a: &[&str]) {
    let o = Command::new("git").args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "init.defaultBranch=main"]).args(a).current_dir(&d.0).output().unwrap();
    assert!(o.status.success(), "git {a:?}: {}", err(&o))
}
/// Expand `text` in a makefile and return what it gives.
fn ex(d: &Dir, text: &str) -> String {
    d.ok(&[&format!("--expand={text}")]).trim_end_matches('\n').to_string()
}

// ---- time travel ------------------------------------------------------------------------

#[test]
fn rewind_moves_both_ways() {
    let d = Dir::new("V = one\nV := two\nout: mid ; @echo making; cat mid > $@\nmid: in ; @cat in > $@; echo $(V)\n");
    d.put("in", "first\n");
    d.ok(&["--record"]);
    assert!(!d.has(".oxmake.state"));
    d.put("in", "second\n");
    d.ok(&["--record"]);
    let o = out(&feed(&d, &["--rewind"], "start\nprint V\nlast nothing\nbreak mid\ncontinue\ncontinue\nend\nrcontinue\nprint V\ncat in\ncat mid\ndiff mid\noutput mid\nhistory V\nback 1\nquit\n"));
    for w in ["build 2", "V is not set yet", "breakpoint on mid", "V := two", "\nsecond\n", "-first\n+second", "(rewind) output mid\ntwo\n", "V = one  (Makefile:1)", "nothing about 'nothing'"] {
        assert!(o.contains(w), "missing {w:?} in:\n{o}")
    }
    // the older build still shows its own state
    let o = out(&feed(&d, &["--rewind=1"], "end\ncat mid\ncompare 1\n"));
    assert!(o.contains("(rewind) cat mid\nfirst\n"), "{o}");
    let o = out(&feed(&d, &["--rewind=2"], "compare 1\nrestore old\nrestore old\n"));
    assert!(o.contains("changed file: in") && o.contains("wrote 3 files") && o.contains("already exists"), "{o}");
    assert_eq!(d.get("old/out"), "second\n");
}

#[test]
fn rewind_starts_at_the_failure() {
    let d = Dir::new("all: a b\na: ; echo fine > a\nb: a ; @echo oops; exit 3\n");
    assert_eq!(d.run(&["--record"]).status.code(), Some(2));
    let o = out(&feed(&d, &["--rewind"], "output\ncommand\n"));
    assert!(o.contains("FAIL   b: Error 3") && o.contains("oops") && o.contains("exit 3"), "{o}");
    assert!(err(&Dir::new("a:\n").run(&["--rewind"])).contains("no recorded builds"));
}

#[test]
fn recordings_are_private_ignored_and_pruned() {
    let d = Dir::new("a: ; @:\n");
    for _ in 0..12 {
        d.cmd(&["--record"]).output().unwrap();
    }
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(std::fs::metadata(d.0.join(".oxmake-rec")).unwrap().permissions().mode() & 0o777, 0o700);
    assert_eq!(d.get(".oxmake-rec/.gitignore"), "*\n");
    let n = std::fs::read_dir(d.0.join(".oxmake-rec")).unwrap().flatten().filter(|e| e.file_name().to_str().unwrap().parse::<u32>().is_ok()).count();
    assert_eq!(n, 10);
}

// ---- AI ---------------------------------------------------------------------------------

const META: &str = r#""_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}}"#;
fn mcp(d: &Dir, arg: &str, calls: &[String]) -> Vec<String> {
    let o = feed(d, &[arg], &(calls.join("\n") + "\n"));
    assert!(o.status.success());
    out(&o).lines().map(String::from).collect()
}
fn tool(name: &str, args: &str) -> String {
    format!(r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"{name}","arguments":{args},{META}}}}}"#)
}

#[test]
fn mcp_serves_modern_clients() {
    let d = Dir::new("CFLAGS = -O2\nall: a.o ## Everything\na.o: a.c ; @echo compiling; cp $< $@\nbad: ; @echo broken; exit 1\n");
    d.put("a.c", "x\n");
    let r = mcp(&d, "--mcp", &[
        format!(r#"{{"jsonrpc":"2.0","id":"d","method":"server/discover","params":{{{META}}}}}"#),
        format!(r#"{{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{{{META}}}}}"#),
        tool("list_targets", "{}"),
        tool("explain", "{}"),
        tool("build", r#"{"goals":["bad"]}"#),
        tool("rewind", r#"{"commands":["output","restore x"]}"#),
        tool("affected", r#"{"files":["a.c"]}"#),
        tool("variables", r#"{"pattern":"C*FLAGS"}"#),
        tool("build", r#"{"goals":["-f/etc/passwd"]}"#),
        tool("build", r#"{"goals":["SHELL=/bin/echo"]}"#),
        tool("explain", r#"{"gaols":[]}"#),
        tool("nope", "{}"),
        r#"{"jsonrpc":"2.0","method":"notifications/cancelled"}"#.into(),
        "not json".into(),
        r#"{"jsonrpc":"2.0","id":9,"method":"tools/list","params":{"_meta":{"io.modelcontextprotocol/protocolVersion":"1900-01-01"}}}"#.into(),
    ]);
    for (i, w) in [
        &[r#""id":"d""#, r#""supportedVersions":["2026-07-28""#, r#""resultType":"complete""#, "serverInfo"][..],
        &[r#""name":"rewind""#, r#""ttlMs""#, r#""readOnlyHint":true"#],
        &["Everything"],
        &[r#"\"target\":\"a.o\""#, "does not exist"],
        &["Build failed with exit status 2", "broken", r#""isError":true"#],
        &["broken", "restore is turned off"],
        &["a.o"],
        &["CFLAGS = -O2  (Makefile:1)"],
        &["No rule to make target '-f/etc/passwd'"],
        &["is not a target", r#""isError":true"#],
        &["no argument 'gaols'"],
        &["-32602", "Unknown tool: nope"],
        &["-32700"],
        &["-32022", r#""requested":"1900-01-01""#],
    ]
    .iter()
    .enumerate()
    {
        for x in *w {
            assert!(r[i].contains(x), "answer {i} lacks {x}: {}", r[i])
        }
    }
    assert_eq!(r.len(), 14, "a notification must not be answered");
}

#[test]
fn mcp_serves_older_clients_and_readonly() {
    let d = Dir::new("a: ; touch a\n");
    let r = mcp(&d, "--mcp=readonly", &[
        r#"{"jsonrpc":"2.0","id":0,"method":"tools/list"}"#.into(),
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"1"}}}"#.into(),
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#.into(),
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#.into(),
        r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"build","arguments":{}}}"#.into(),
    ]);
    assert!(r[0].contains("-32602"), "{}", r[0]);
    assert!(r[1].contains(r#""protocolVersion":"2025-06-18""#), "{}", r[1]);
    assert!(r[2].contains("list_targets") && !r[2].contains(r#""name":"build""#) && !r[2].contains("resultType"), "{}", r[2]);
    assert!(r[3].contains("Unknown tool"), "{}", r[3]);
    assert!(!d.has("a"));
}

#[test]
fn diagnose_writes_a_brief() {
    let d = Dir::new("API_TOKEN = sesame99\nout: in.c\n\t@./compile $(API_TOKEN)\n\t@touch $@\n");
    d.put("compile", "#!/bin/sh\ngrep -q bad in.c && { echo \"in.c:2:1: error: bad thing (token $1)\"; exit 1; }\nexit 0\n");
    Command::new("chmod").args(["+x", "compile"]).current_dir(&d.0).status().unwrap();
    d.put("in.c", "one\ngood\nthree\n");
    d.ok(&["--diagnose"]);
    d.put("in.c", "one\nbad\nthree\n");
    let o = d.run(&["--diagnose=cat > got.md"]);
    assert_eq!(o.status.code(), Some(2));
    let b = d.get("got.md");
    for w in ["target: `out`", "Error 1", "bad thing", "Changed since build 1", "-good\n    +bad", ">     2 | bad", "Makefile, line 3"] {
        assert!(b.contains(w), "missing {w:?}:\n{b}")
    }
    assert!(!b.contains("sesame99") && b.contains("[redacted]"), "{b}");
    // without a command the brief is shown and saved
    d.put("in.c", "bad again\n");
    assert!(out(&d.run(&["--diagnose"])).contains("brief saved to .oxmake-rec/3/brief.md"));
}

// ---- functions --------------------------------------------------------------------------

#[test]
fn n01_rglob() {
    let d = Dir::new("a:\n");
    std::fs::create_dir_all(d.0.join("src/x/y")).unwrap();
    std::fs::create_dir_all(d.0.join("src/.hidden")).unwrap();
    for f in ["src/a.c", "src/x/b.c", "src/x/y/c.c", "src/x/y/c.h", "src/.hidden/d.c"] {
        d.put(f, "")
    }
    assert_eq!(ex(&d, "$(rglob src/**/*.c)"), "src/a.c src/x/b.c src/x/y/c.c");
    assert_eq!(ex(&d, "$(rglob src/*/y/*.h none/**/*.c)"), "src/x/y/c.h");
}
#[test]
fn n02_relpath() {
    let d = Dir::new("a:\n");
    assert_eq!(ex(&d, "$(relpath src/a.c,build/obj)"), "../../src/a.c");
    assert_eq!(ex(&d, "$(relpath $(CURDIR)/x ./y)"), "x y");
}
#[test]
fn n03_json() {
    let d = Dir::new("a:\n");
    d.put("p.json", r#"{"version":"1.2","files":["a","b"],"deps":{"x":1,"y":2}}"#);
    assert_eq!(ex(&d, "$(json p.json,version) $(json p.json,files) $(json p.json,files.1) $(json p.json,deps) [$(json p.json,no.pe)]"), "1.2 a b b x y []");
    d.put("bad.json", "{\n\"a\" 1}");
    assert!(err(&d.run(&["--expand=$(json bad.json,a)"])).contains("bad.json: line 2: expected ':'"));
}
#[test]
fn n04_getenv() {
    let d = Dir::new("HOST = makefile\na: ; @echo $(getenv HOST,none) $(getenv NOPE_X,fallback)\n");
    assert_eq!(out(&d.cmd(&[]).env("HOST", "outside").output().unwrap()), "outside fallback\n");
}
#[test]
fn n05_git_info() {
    let d = Dir::new("a:\n");
    assert_eq!(ex(&d, "[$(git-info sha)]"), "[]");
    git(&d, &["init", "-q"]);
    git(&d, &["add", "Makefile"]);
    git(&d, &["commit", "-qm", "x"]);
    git(&d, &["tag", "v3"]);
    assert_eq!(ex(&d, "$(git-info branch) $(git-info tag) [$(git-info dirty)] $(words $(git-info sha))"), "main v3 [] 1");
    d.put("Makefile", "b:\n");
    assert_eq!(ex(&d, "$(git-info dirty)"), "dirty");
    assert!(err(&d.run(&["--expand=$(git-info nope)"])).contains("unknown item 'nope'"));
}
#[test]
fn n06_semver() {
    let d = Dir::new("a:\n");
    assert_eq!(ex(&d, "[$(semver 1.10 > 1.9)][$(semver 2.0-rc1 >= 2.0)]"), "[1][]");
    assert!(err(&d.run(&["--expand=$(semver 1 2)"])).contains("expected 'VERSION OP VERSION'"));
}
#[test]
fn n07_find_program() {
    let d = Dir::new("a:\n");
    let o = ex(&d, "$(notdir $(find-program no-such-prog-x sh ls))|$(find-program no-such-prog-x)");
    assert_eq!(o, "sh|");
}
#[test]
fn n08_now() {
    let d = Dir::new("a: ; @echo $(now %Y-%m-%dT%H:%M:%SZ)\n");
    assert_eq!(out(&d.cmd(&[]).env("SOURCE_DATE_EPOCH", "86400").output().unwrap()), "1970-01-02T00:00:00Z\n");
}
#[test]
fn n09_shquote() {
    let d = Dir::new("T = it's $$HOME \"x\"\na: ; @echo $(shquote $(T))\n");
    assert_eq!(d.ok(&[]), "it's $HOME \"x\"\n");
}
#[test]
fn n10_splitby_joinwith() {
    let d = Dir::new("a:\n");
    assert_eq!(ex(&d, "$(splitby :,a:b::c) $(joinwith -,x y  z)"), "a b c x-y-z");
}

// ---- per-target settings ----------------------------------------------------------------

#[test]
fn n11_confirm() {
    let d = Dir::new("deploy: .CONFIRM = Deploy now?\ndeploy: ; @echo deployed\n");
    let o = d.run(&["deploy"]);
    assert!(!o.status.success() && err(&o).contains("needs confirmation (Deploy now?)") && !out(&o).contains("deployed"));
    assert_eq!(d.ok(&["deploy", "--yes"]), "deployed\n");
    assert!(d.ok(&["-n", "deploy"]).contains("echo"));
}
#[test]
fn n12_workdir() {
    let d = Dir::new("a: .WORKDIR = sub dir\na:\n\t@pwd\n\t@cat here && test -f here\n");
    std::fs::create_dir(d.0.join("sub dir")).unwrap();
    d.put("sub dir/here", "yes\n");
    let o = d.ok(&[]);
    assert!(o.contains("/sub dir\nyes\n"), "{o}");
    let d = Dir::new("a: .WORKDIR = nope\na: ; ls\n");
    assert!(err(&d.run(&[])).contains("nope: No such file"));
}
#[test]
fn n13_memory() {
    let d = Dir::new("a: .MEMORY = 300M\na: ; @ulimit -v\n");
    assert_eq!(d.ok(&[]), "307200\n");
    let d = Dir::new("a: .MEMORY = plenty\na: ; :x\n");
    assert!(err(&d.run(&[])).contains("Makefile:2: *** invalid memory limit 'plenty'"));
}
#[test]
fn n14_nice() {
    let d = Dir::new("a: .NICE = 7\na: ; @nice\n");
    assert_eq!(d.ok(&[]), "7\n");
}
#[test]
fn n15_lock() {
    // two separate builds sharing a lock take turns
    let name = format!("oxt-lock-{}", std::process::id());
    let d = Dir::new(&format!("a: .LOCK = {name}\na: ; @echo in >> log; sleep 0.3; echo out >> log\n"));
    let mut p: Vec<_> = (0..3).map(|_| d.cmd(&[]).spawn().unwrap()).collect();
    for c in &mut p {
        assert!(c.wait().unwrap().success())
    }
    assert_eq!(d.get("log"), "in\nout\n".repeat(3));
}
#[test]
fn n16_pass_env() {
    let d = Dir::new("export MINE = 1\na: .PASS_ENV = PATH KEEP\na: ; @echo [$$KEEP][$$DROP][$$MINE]\n");
    assert_eq!(out(&d.cmd(&[]).env("KEEP", "k").env("DROP", "d").output().unwrap()), "[k][][1]\n");
}
#[test]
fn n17_on_fail() {
    let d = Dir::new("a: .ON_FAIL = echo collecting $@\na: ; @exit 1\nb: .ON_FAIL = echo never\nb: ; @echo fine\n");
    let o = d.run(&["a"]);
    assert!(out(&o).contains("collecting a") && o.status.code() == Some(2), "{}", out(&o));
    assert_eq!(d.ok(&["b"]), "fine\n");
}
#[test]
fn n18_cache_key() {
    let d = Dir::new(".CACHE: a.o\na.o: .CACHE_KEY = $(CC_VERSION)\na.o: a.c ; cp $< $@\n");
    d.put("a.c", "x");
    let c = format!("--cache={}", d.0.join("c").display());
    d.ok(&[&c, "CC_VERSION=1"]);
    std::fs::remove_file(d.0.join("a.o")).unwrap();
    assert!(d.ok(&[&c, "CC_VERSION=2"]).contains("cp a.c"));
    std::fs::remove_file(d.0.join("a.o")).unwrap();
    assert!(d.ok(&[&c, "CC_VERSION=1"]).contains("cached a.o"));
}
#[test]
fn n19_needs() {
    let d = Dir::new(".NEEDS: sh no-such-tool-x git>=1.0 git>=999\na: ; @echo built\n");
    let o = d.run(&[]);
    let e = err(&o);
    assert!(e.contains("no-such-tool-x is not installed") && e.contains("need 999 or newer") && !e.contains("need 1.0"), "{e}");
    assert!(!out(&o).contains("built"));
    assert_eq!(Dir::new(".NEEDS: sh\na: ; @echo built\n").ok(&[]), "built\n");
}
#[test]
fn n20_check_outputs() {
    let d = Dir::new(".CHECK_OUTPUTS:\nall: a.txt\n.PHONY: all\na.txt: ; @touch a.tx\n");
    let o = d.run(&[]);
    assert_eq!(o.status.code(), Some(2));
    assert!(err(&o).contains("did not create 'a.txt'"), "{}", err(&o));
    assert!(Dir::new(".CHECK_OUTPUTS:\n.PHONY: a\na: ; @:x || true\n").run(&[]).status.success());
}
#[test]
fn n21_quiet_ok() {
    let d = Dir::new(".QUIET_OK: good\ngood: ; echo chatter\nbad: good ; @echo useful; exit 1\n");
    let o = d.run(&["bad"]);
    assert!(!out(&o).contains("chatter") && out(&o).contains("useful"));
    assert_eq!(d.ok(&["--quiet-ok", "good"]), "");
}

// ---- choosing and scheduling ------------------------------------------------------------

#[test]
fn n22_changed() {
    let d = Dir::new("all: a.o b.o\n%.o: %.c ; @echo cc $<\n");
    d.put("a.c", "");
    d.put("b.c", "");
    git(&d, &["init", "-q"]);
    git(&d, &["add", "."]);
    git(&d, &["commit", "-qm", "x"]);
    assert!(d.ok(&["--changed"]).contains("nothing affected"));
    d.put("b.c", "new");
    assert_eq!(d.ok(&["--changed"]), "cc b.c\n");
    git(&d, &["checkout", "-qb", "topic"]);
    git(&d, &["commit", "-qam", "y"]);
    assert_eq!(d.ok(&["--changed=main"]), "cc b.c\n");
    assert!(err(&d.run(&["--changed=nope"])).contains("--changed:"));
}
#[test]
fn n23_only() {
    let d = Dir::new("app: lib ; @echo link\nlib: ; @echo slow\n");
    assert_eq!(d.ok(&["--only", "app"]), "link\n");
}
#[test]
fn n24_fail_fast() {
    let d = Dir::new("all: slow bad\nslow: ; @sleep 20\nbad: ; @sleep 0.2; exit 1\n");
    let t = Instant::now();
    assert_eq!(d.run(&["-j2", "--fail-fast"]).status.code(), Some(2));
    assert!(t.elapsed() < Duration::from_secs(5));
}
#[test]
fn n25_deadline() {
    let d = Dir::new("all: a b\na: ; @sleep 0.1\nb: a ; @sleep 20\n");
    let t = Instant::now();
    let o = d.run(&["--deadline=1s"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(t.elapsed() < Duration::from_secs(5) && err(&o).contains("Timed out"), "{}", err(&o));
}
#[test]
fn n26_slow_first() {
    // the long chain is listed last; after one run it goes first and the build gets shorter
    let d = Dir::new("all: a b c d z\na b c d: ; @sleep 0.2\nz: ; @sleep 0.8\n");
    d.ok(&["-j2", "--slow-first"]);
    assert!(d.ok(&["-j2", "--slow-first", "--trace"]).find("target 'z'").unwrap() < 200);
    let t = Instant::now();
    d.ok(&["-j2", "--slow-first"]);
    assert!(t.elapsed() < Duration::from_millis(1150), "{:?}", t.elapsed());
}
#[test]
fn n27_jobs_auto() {
    let d = Dir::new("a: ; @echo $(filter -j%,$(MAKEFLAGS))\n");
    let n = std::thread::available_parallelism().unwrap();
    assert_eq!(d.ok(&["-jauto"]), format!("-j{n}\n"));
    assert_eq!(d.ok(&["--jobs=auto"]), format!("-j{n}\n"));
}
#[test]
fn n28_max_mem() {
    let mk = "all: a b\na b: ; @echo in >> log; sleep 0.2; echo out >> log\n";
    let d = Dir::new(mk);
    d.ok(&["-j2", "--max-mem=1"]);
    assert_eq!(d.get("log"), "in\nout\nin\nout\n");
    let d = Dir::new(mk);
    d.ok(&["-j2", "--max-mem=100%"]);
    assert_eq!(d.get("log"), "in\nin\nout\nout\n");
}
#[test]
fn n29_bench() {
    let d = Dir::new("a: ; @echo x >> log; sleep 0.05; touch a\n");
    let o = d.ok(&["--bench=3"]);
    assert!(o.contains("run 3:") && o.contains("median"), "{o}");
    assert_eq!(d.get("log"), "x\nx\nx\n");
}
#[test]
fn n30_repro_check() {
    let d = Dir::new("all: same differs\nsame: ; @echo 1 > $@\ndiffers: ; @date +%s%N > $@\n");
    let o = d.run(&["--repro-check"]);
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(out(&o), "1 of 2 outputs differ between two builds:\n  differs\n");
    assert!(d.ok(&["--repro-check", "same"]).contains("reproducible"));
}
#[test]
fn n31_notify() {
    let d = Dir::new("good: ; @:\nbad: ; @exit 1\n");
    d.run(&["--notify=echo $OXMAKE_STATUS $OXMAKE_FAILED >> n", "bad"]);
    d.run(&["--notify=echo $OXMAKE_STATUS $OXMAKE_FAILED >> n", "good"]);
    assert_eq!(d.get("n"), "failed 1\nok 0\n");
}
#[test]
fn n32_rc_file() {
    let d = Dir::new("a: ; @echo $(filter -j%,$(MAKEFLAGS)) $(X)\n");
    d.put(".oxmakerc", "# team defaults\n-j3 --summary\nX=rc\n");
    let o = d.ok(&[]);
    assert!(o.contains("-j3 rc") && o.contains("1 built"), "{o}");
    assert!(d.ok(&["-j5", "X=cli"]).contains("-j5 cli"));
    assert_eq!(out(&d.cmd(&[]).env("OXMAKE_NO_RC", "1").output().unwrap()), "\n");
    d.put(".oxmakerc", "--sumary\n");
    assert!(err(&d.run(&[])).contains(".oxmakerc: unrecognized option '--sumary'"), "{}", err(&d.run(&[])));
}

// ---- looking around ---------------------------------------------------------------------

#[test]
fn n33_why() {
    let d = Dir::new("app: a.o b.o ; :\na.o: x.h ; :\nb.o: gen.h ; :\ngen.h: x.h ; :\n");
    d.put("x.h", "");
    let o = d.ok(&["--why=x.h"]);
    assert_eq!(o, "app  (Makefile:1)\n  needs a.o  (Makefile:2)\n    needs x.h\n2 targets need it directly; this is the shortest path\n");
    assert!(err(&d.run(&["--why=zzz"])).contains("'app' does not need 'zzz'"));
}
#[test]
fn n34_tree() {
    let d = Dir::new("app: a.o b.o ; :\na.o b.o: g ; :\ng: src | dir ; :\nsrc dir: ;\n");
    assert_eq!(
        d.ok(&["--tree"]),
        "app\n├─ a.o\n│  └─ g\n│     ├─ src\n│     └─ dir (order only)\n└─ b.o\n   └─ g (shown above)\n"
    );
    assert_eq!(d.ok(&["--tree=1"]), "app\n├─ a.o ...\n└─ b.o ...\n");
}
#[test]
fn n35_vars() {
    let d = Dir::new("A = $(B) x\nB := 2\na:\n");
    assert_eq!(d.ok(&["--vars", "C=3"]), "A = $(B) x  (Makefile:1)\nB := 2  (Makefile:2)\nC = 3  (command line)\n");
    assert!(d.ok(&["--vars=CC"]).contains("CC = cc  (built in)"));
}
#[test]
fn n36_trace_var() {
    let d = Dir::new("F = 1\nF += 2\na: F = 3\na: ; @:\n");
    let e = err(&d.run(&["--trace-var=F"]));
    assert_eq!(e, "Makefile:1: F: '1'\nMakefile:2: F: '1' -> '1 2'\nMakefile:3: F: '3' (for one target)\n");
    assert!(err(&d.run(&["--trace-var=F", "F=9"])).contains("ignored: a stronger setting wins"));
}
#[test]
fn n37_expand() {
    let d = Dir::new("S = a.c b.c\na:\n");
    assert_eq!(d.ok(&["--expand=$(S:.c=.o)"]), "a.o b.o\n");
}
#[test]
fn n38_stats() {
    let d = Dir::new("app: a.o b.o ; :\n%.o: %.c h ; :\n");
    for f in ["a.c", "b.c", "h"] {
        d.put(f, "")
    }
    let o = d.ok(&["--stats"]);
    for w in ["targets with recipes  3", "source files          3", "dependencies          6", "pattern rules         1", "longest chain         2 steps", "widest level          2 targets", "2  h"] {
        assert!(o.contains(w), "{w}: {o}")
    }
}
#[test]
fn n39_explain_json() {
    let d = Dir::new("a: b ; touch a\nb: ; touch b\n");
    assert_eq!(d.ok(&["--explain=json"]), "[\n{\"target\":\"b\",\"reasons\":[\"does not exist\"]},\n{\"target\":\"a\",\"reasons\":[\"does not exist\"]}\n]\n");
    d.ok(&[]);
    assert_eq!(d.ok(&["--explain=json"]), "[]\n");
}
#[test]
fn n40_clean() {
    let outside = std::env::temp_dir().join(format!("oxt-outside-{}", std::process::id()));
    std::fs::write(&outside, "keep").unwrap();
    let d = Dir::new(&format!("all: app gen.c {0}\napp: gen.c src.c ; touch $@\ngen.c: ; touch $@\n{0}: ; touch $@\n.PRECIOUS: old\nold: ; touch $@\n", outside.display()));
    for f in ["src.c", "app", "gen.c", "old"] {
        d.put(f, "")
    }
    git(&d, &["init", "-q"]);
    git(&d, &["add", "gen.c"]);
    assert!(d.ok(&["--clean", "-n"]).contains("would remove 1 files") && d.has("app"));
    d.ok(&["--clean"]);
    assert!(!d.has("app") && d.has("gen.c") && d.has("src.c") && d.has("old") && outside.exists());
    std::fs::remove_file(outside).unwrap();
}

// ---- output and reports -----------------------------------------------------------------

#[test]
fn n41_prefix_output() {
    let d = Dir::new("all: a b\na b: ; @echo one; printf two\n");
    let o = d.ok(&["-j2", "--prefix-output"]);
    assert!(o.contains("[a] one\n[a] two\n") && o.contains("[b] one\n[b] two\n"), "{o}");
}
#[test]
fn n42_summary() {
    let d = Dir::new("all: a b c\na: ; @touch a\nb: ; @touch b\nc: ; @exit 1\n");
    d.ok(&["a"]);
    let o = out(&d.run(&["-k", "--summary"]));
    assert!(o.contains("failed: 1 built, 1 up to date, 1 failed in"), "{o}");
}
#[test]
fn n43_junit() {
    let d = Dir::new("all: a b\na: ; @:x || true\nb: ; @echo '<bad> & \"x\"'; exit 1\n");
    d.run(&["-k", "--junit=r.xml"]);
    let x = d.get("r.xml");
    assert!(x.contains("tests=\"2\" failures=\"1\"") && x.contains("&lt;bad&gt; &amp;") && x.contains("Makefile:3"), "{x}");
}
#[test]
fn n44_events() {
    let d = Dir::new("a: ; @echo hi\n");
    d.ok(&["--events=e"]);
    let e = d.get("e");
    let l: Vec<&str> = e.lines().collect();
    assert!(l[0].contains("\"name\":\"a\",\"ok\":true") && l[0].contains("\"output\":\"hi\\n\"") && l[1].contains("\"event\":\"end\",\"ok\":true,\"built\":1"), "{e}");
}
#[test]
fn n45_github() {
    let d = Dir::new("a: ; @echo 'x.c:4:2: error: nope'; exit 1\nb: ; @exit 1\n");
    assert!(out(&d.run(&["--github", "a"])).contains("::error file=x.c,line=4,col=2::nope"));
    assert!(out(&d.run(&["--github", "b"])).contains("::error file=Makefile,line=2::recipe for 'b' failed"));
}
#[test]
fn n46_html() {
    let d = Dir::new("all: a b\na: ; @echo '<script>'\nb: a ; @:x || true\n");
    d.ok(&["--html"]);
    let h = d.get("oxmake-build.html");
    assert!(h.contains("2 targets in") && h.contains("&lt;script&gt;") && !h.contains("<script>"), "{h}");
}

// ---- tools ------------------------------------------------------------------------------

#[test]
fn n47_completions() {
    let d = Dir::new("a:\n");
    for s in ["bash", "zsh", "fish"] {
        let o = d.ok(&[&format!("--completions={s}")]);
        assert!(o.contains("--print-targets") && o.contains("rewind"), "{o}")
    }
    d.put("c.sh", &d.ok(&["--completions=bash"]));
    let bin = std::path::Path::new(env!("CARGO_BIN_EXE_oxmake")).parent().unwrap();
    let p = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
    d.put("Makefile", "build:\nbundle:\ntest:\n");
    let t = "source ./c.sh; COMP_WORDS=(oxmake bu); COMP_CWORD=1; _oxmake; echo ${COMPREPLY[@]}";
    if has_program("bash") {
        let o = Command::new("bash").args(["-c", t]).env("PATH", p).current_dir(&d.0).output().unwrap();
        assert_eq!(out(&o), "build bundle\n", "{}", err(&o))
    }
}
#[test]
fn n48_init() {
    let d = Dir::new("");
    std::fs::remove_file(d.0.join("Makefile")).unwrap();
    d.put("main.c", "#include \"m.h\"\nint main(void) { return R; }\n");
    d.put("m.h", "#define R 0\n");
    assert!(d.ok(&["--init"]).contains("wrote a C Makefile"));
    assert!(d.ok(&["--list"]).contains("clean"));
    d.ok(&[]);
    assert!(d.ok(&[]).contains("Nothing to be done"));
    d.put("m.h", "#define R 1\n");
    assert!(d.ok(&[]).contains("main.o"));
    assert!(err(&d.run(&["--init"])).contains("already exists"));
}
#[test]
fn n49_cache_upkeep() {
    let d = Dir::new(".CACHE: a b\nall: a b\na b: ; echo $@ > $@\n");
    let c = format!("--cache={}", d.0.join("c").display());
    d.ok(&[&c]);
    assert!(d.ok(&[&c, "--cache-stats"]).contains("2 entries"));
    assert!(d.ok(&[&c, "--cache-prune=30d"]).contains("removed 0 entries"));
    assert!(d.ok(&[&c, "--cache-prune=3"]).contains("removed 1 entries"));
    assert!(d.ok(&[&c, "--cache-prune=0d"]).contains("removed 1 entries"));
    assert!(err(&d.run(&["--cache-prune=lots"])).contains("invalid limit"));
}
#[test]
fn n50_did_you_mean() {
    let d = Dir::new("build: ; :\ntest: ; :\n");
    let o = d.cmd(&["biuld"]).env("OXMAKE_HINTS", "1").output().unwrap();
    assert!(err(&o).contains("did you mean 'build'?"));
    // scripts see exactly what GNU make prints
    assert!(!err(&d.run(&["biuld"])).contains("did you mean"));
}

#[test]
fn gnu_abbreviations_still_work() {
    let d = Dir::new("a: ; echo x\n");
    assert_eq!(d.ok(&["--dry"]), "echo x\n");
    assert_eq!(d.ok(&["--rec"]), "echo x\n");
    assert!(err(&d.run(&["--summ"])).contains("unrecognized option"));
}
