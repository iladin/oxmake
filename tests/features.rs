//! End-to-end tests of everything oxmake adds to GNU make.
mod common;
use common::*;
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

#[test]
fn f01_content_hash() {
    let d = Dir::new(".CONTENT_HASH:\nout: mid ; cp $< $@\nmid: in ; head -1 $< > $@\n");
    d.put("in", "one\ntwo\n");
    assert!(d.ok(&[]).contains("head -1"));
    // touched but unchanged: nothing runs
    d.put("in", "one\ntwo\n");
    assert!(d.ok(&[]).contains("up to date"));
    // changed in a way that leaves `mid` identical: the rebuild stops there
    d.put("in", "one\nTHREE\n");
    let o = d.ok(&[]);
    assert!(o.contains("head -1") && !o.contains("cp mid"), "{o}");
    d.put("in", "ONE\n");
    assert!(d.ok(&[]).contains("cp mid out"));
    assert_eq!(d.get("out"), "ONE\n");
    // the flag does the same without the special target
    let d = Dir::new("out: in ; cp $< $@\n");
    d.put("in", "x");
    d.ok(&["--content-hash"]);
    d.put("in", "x");
    assert!(d.ok(&["--content-hash"]).contains("up to date"));
    assert!(d.ok(&[]).contains("cp in out"));
}

#[test]
fn f01_content_hash_with_depfile() {
    // headers become known only once the first build has written the depfile
    let d = Dir::new(".CONTENT_HASH:\nout: .DEPFILE = $@.d\nout: in ; cat in h > $@; echo 'out: in h' > $@.d\n");
    d.put("in", "a");
    d.put("h", "b");
    d.ok(&[]);
    d.put("in", "a");
    assert!(d.ok(&[]).contains("up to date"));
    d.put("h", "b");
    assert!(d.ok(&[]).contains("up to date"));
    d.put("h", "c");
    d.ok(&[]);
    assert_eq!(d.get("out"), "ac");
}

#[test]
fn f02_track_recipes() {
    let d = Dir::new(".TRACK_RECIPES:\nFLAGS = -a\nout: in ; echo $(FLAGS) $? > $@\n");
    d.put("in", "");
    d.ok(&[]);
    assert!(d.ok(&[]).contains("up to date"));
    let o = d.ok(&["FLAGS=-b"]);
    assert!(o.contains("echo -b"), "{o}");
    assert!(d.ok(&["FLAGS=-b"]).contains("up to date"));
    assert!(d.ok(&["FLAGS=-c", "--explain"]).contains("out: recipe changed"));
}

#[test]
fn f03_build_cache() {
    let d = Dir::new(".CACHE: out\nout: in ; cp $< $@; echo ran >> log\nclean: ; rm -f out\n.PHONY: clean\n");
    let cache = d.0.join("store");
    let c = format!("--cache={}", cache.display());
    d.put("in", "v1");
    d.ok(&[&c]);
    d.put("in", "v2");
    d.age("out", 10);
    d.ok(&[&c]);
    assert_eq!(d.get("log"), "ran\nran\n");
    // going back to v1 is served from the cache
    d.put("in", "v1");
    d.age("out", 10);
    let o = d.ok(&[&c]);
    assert!(o.contains("cached out"), "{o}");
    assert_eq!(d.get("out"), "v1");
    d.ok(&["clean"]);
    assert!(d.ok(&[&c]).contains("cached out"));
    assert_eq!(d.get("log"), "ran\nran\n");
    // a different recipe is a different entry
    d.put("Makefile", ".CACHE: out\nout: in ; cat $< > $@; echo ran >> log\n");
    d.age("out", 10);
    d.ok(&[&c]);
    assert_eq!(d.get("log"), "ran\nran\nran\n");
}

#[test]
fn f03_cache_roots_share_entries_across_directories() {
    let mk = |roots: &str| {
        format!(".CACHE: out\n{roots}\nout: in ; cd $(CURDIR) && cp $(CURDIR)/$< $(CURDIR)/$@; echo ran >> log\n")
    };
    let store = Dir::new("");
    let c = format!("--cache={}", store.0.join("store").display());
    // without .CACHE_ROOTS the absolute path makes each directory its own entry
    let (a, b) = (Dir::new(&mk("")), Dir::new(&mk("")));
    for d in [&a, &b] {
        d.put("in", "same");
    }
    a.ok(&[&c]);
    assert!(!b.ok(&[&c]).contains("cached"));
    assert_eq!(b.get("log"), "ran\n");
    let (a, b) = (Dir::new(&mk(".CACHE_ROOTS = $(CURDIR)")), Dir::new(&mk(".CACHE_ROOTS = $(CURDIR)")));
    for d in [&a, &b] {
        d.put("in", "shared");
    }
    a.ok(&[&c]);
    assert!(b.ok(&[&c]).contains("cached out"));
    assert_eq!(b.get("out"), "shared");
    assert!(!b.has("log"));
    // the content still decides
    let d = Dir::new(&mk(".CACHE_ROOTS = $(CURDIR)"));
    d.put("in", "other");
    assert!(!d.ok(&[&c]).contains("cached"));
}

#[test]
fn f03_cache_roots_map_discovered_headers() {
    if !has_program("cc") {
        return;
    }
    let mk = ".CACHE: %.o\n.CACHE_ROOTS = $(CURDIR)\n%.o: .DEPFILE = $*.d\n%.o: %.c ; cc -I$(CURDIR)/inc -MMD -c -o $@ $(CURDIR)/$<\nall: a.o\n";
    let store = Dir::new("");
    let c = format!("--cache={}", store.0.join("store").display());
    let new = |x: &str| {
        let d = Dir::new(mk);
        std::fs::create_dir(d.0.join("inc")).unwrap();
        d.put("a.c", "#include \"a.h\"\nint x = X;\n");
        d.put("inc/a.h", &format!("#define X {x}\n"));
        d
    };
    let a = new("1");
    a.ok(&[&c, "all"]);
    // the depfile names a.h by its absolute path; another checkout's copy must be the one checked
    assert!(a.get("a.d").contains(&a.0.display().to_string()));
    let b = new("2");
    assert!(!b.ok(&[&c, "all"]).contains("cached"), "served a stale object");
    let c2 = new("1");
    assert!(c2.ok(&[&c, "all"]).contains("cached a.o"));
    assert_eq!(std::fs::read(c2.0.join("a.o")).unwrap(), std::fs::read(a.0.join("a.o")).unwrap());
}

#[test]
fn f03_cache_respects_discovered_headers() {
    if !has_program("cc") {
        return;
    }
    let d = Dir::new(".CACHE: %.o\n%.o: .DEPFILE = $*.d\n%.o: %.c ; cc -MMD -c -o $@ $<\nall: a.o\n");
    let c = format!("--cache={}", d.0.join("store").display());
    d.put("a.c", "#include \"a.h\"\nint x = X;\n");
    d.put("a.h", "#define X 1\n");
    d.ok(&[&c, "all"]);
    let v1 = std::fs::read(d.0.join("a.o")).unwrap();
    // fresh checkout: no depfile yet, and the header differs
    for f in ["a.o", "a.d"] {
        std::fs::remove_file(d.0.join(f)).unwrap()
    }
    d.put("a.h", "#define X 2\n");
    let o = d.ok(&[&c, "all"]);
    assert!(!o.contains("cached"), "served a stale object: {o}");
    assert_ne!(std::fs::read(d.0.join("a.o")).unwrap(), v1);
    for f in ["a.o", "a.d"] {
        std::fs::remove_file(d.0.join(f)).unwrap()
    }
    d.put("a.h", "#define X 1\n");
    assert!(d.ok(&[&c, "all"]).contains("cached a.o"));
    assert_eq!(std::fs::read(d.0.join("a.o")).unwrap(), v1);
    assert!(d.has("a.d"));
}

#[test]
fn f04_depfile() {
    let d = Dir::new("out: .DEPFILE = $@.d\nout: in ; cat in h1 > $@; echo 'out: in h1 \\' > $@.d; echo ' h2' >> $@.d; echo \"deps=$^\"\n");
    for f in ["in", "h1", "h2"] {
        d.put(f, f);
        d.age(f, 100)
    }
    assert!(d.ok(&[]).contains("deps=in\n"));
    assert!(d.ok(&[]).contains("up to date"));
    d.put("h2", "new");
    let o = d.ok(&[]);
    // rebuilt because of a header the makefile never mentions, and $^ stays clean
    assert!(o.contains("deps=in\n"), "{o}");
    // a deleted header means "rebuild", not "no rule to make target"
    std::fs::remove_file(d.0.join("h2")).unwrap();
    assert!(d.ok(&[]).contains("deps=in\n"));
}

#[test]
fn f05_mkdirs() {
    let d = Dir::new(".MKDIRS:\nall: a/b/c.txt x/y.txt\n%.txt: ; echo hi > $@\n");
    d.ok(&["-j2"]);
    assert_eq!(d.get("a/b/c.txt"), "hi\n");
    assert!(d.has("x/y.txt"));
    let d = Dir::new("a/b.txt: ; echo hi > $@\n");
    assert!(!d.run(&[]).status.success());
}

#[test]
fn f06_timeout() {
    let d = Dir::new("a: .TIMEOUT = 300ms\na: ; @echo start; sleep 20 | cat\nb: ; @echo fine\n");
    let t = Instant::now();
    let o = d.run(&["-k", "a", "b"]);
    assert!(t.elapsed() < Duration::from_secs(8), "took {:?}", t.elapsed());
    assert_eq!(o.status.code(), Some(2));
    assert!(err(&o).contains("[Makefile:2: a] Timed out after 300ms"), "{}", err(&o));
    assert!(out(&o).contains("fine"));
    let o = d.run(&["--timeout=soon", "b"]);
    assert!(err(&o).contains("invalid timeout 'soon'"));
}

#[test]
fn f07_retries() {
    let d = Dir::new("a: .RETRIES = 2\na: ; @echo x >> n; test $$(wc -l < n) -ge 3\nb: ; @echo x >> m; false\n");
    let o = d.run(&["a"]);
    assert!(o.status.success(), "{}", err(&o));
    assert!(err(&o).contains("retry 2 of 2"));
    assert_eq!(d.get("n").lines().count(), 3);
    assert!(!d.run(&["b", "--retries=1"]).status.success());
    assert_eq!(d.get("m").lines().count(), 2);
}

#[test]
fn f08_pools() {
    // each job records how many of its kind overlap
    let d = Dir::new(
        ".POOL.link = 1\nall: a b c d\na b c d: .POOL = link\na b c d: ; @mkdir busy; sleep 0.1; rmdir busy; echo $@\n",
    );
    let o = d.ok(&["-j8"]);
    assert_eq!(o.lines().count(), 4, "{o}");
    let d = Dir::new("all: a b\na b: ; @mkdir busy; sleep 0.2; rmdir busy\n");
    assert!(!d.run(&["-j8"]).status.success(), "control: without a pool these collide");
    let d = Dir::new("a: .POOL = nope\na: ; @:\n");
    assert!(err(&d.run(&[])).contains("pool 'nope' is not defined"));
}

#[test]
fn f09_dotenv() {
    let d = Dir::new("dotenv .env\n-dotenv missing.env\nall: ; @echo \"$(PORT) $$NAME $$KEEP\"\n");
    d.put(".env", "# settings\nPORT=8080\nexport NAME=\"two words\"  # why\nKEEP=file\n");
    let o = d.cmd(&[]).env("KEEP", "env").output().unwrap();
    assert_eq!(out(&o), "8080 two words env\n");
    d.put(".env", "PORT=1\nnot an assignment\n");
    let o = d.run(&[]);
    assert!(err(&o).contains(".env:2: *** dotenv: expected KEY=VALUE"), "{}", err(&o));
    d.put("Makefile", "dotenv nope\n");
    assert!(err(&d.run(&[])).contains("dotenv: nope: No such file"));
    // still usable as a target name
    d.put("Makefile", "dotenv: ; @echo target\n");
    assert_eq!(d.ok(&[]), "target\n");
}

#[test]
fn f10_functions() {
    let d = Dir::new(concat!(
        "$(info $(math 2 ** 10 + 7 % 4) $(math 7 / 2.0) $(if $(math 3 > 2),yes,no))\n",
        "$(info $(upper abc) $(lower ABC) [$(reverse a b c)] [$(uniq b a b c a)] [$(seq 1,4)] [$(seq 10,0,-5)])\n",
        "$(info $(sha256 abc))\n",
        "$(info $(hashfile f))\n",
        "$(info $(call math,1+1))\n",
        "reverse = mine:$1\n$(info $(call reverse,x))\nall: ; @:\n"
    ));
    d.put("f", "abc");
    let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    assert_eq!(
        d.ok(&[]),
        format!("1027 3.5 yes\nABC abc [c b a] [b a c] [1 2 3 4] [10 5 0]\n{abc}\n{abc}\n2\nmine:x\n")
    );
    d.put("Makefile", "x := $(math 1 / 0)\n");
    assert!(err(&d.run(&[])).contains("Makefile:1: *** math: division by zero in '1 / 0'"));
}

#[test]
fn f11_explain() {
    let d = Dir::new("app: a.o b.o ; touch $@\n%.o: %.c ; touch $@\nsub: ; $(MAKE) -C nowhere\n");
    d.put("a.c", "");
    d.put("b.c", "");
    d.age("a.c", 100);
    d.age("b.c", 100);
    let o = d.ok(&["--explain"]);
    assert!(o.contains("a.o: does not exist") && o.contains("app: does not exist"), "{o}");
    assert!(!d.has("app"), "--explain must not build");
    d.ok(&[]);
    assert_eq!(d.ok(&["--explain"]), "Everything is up to date.\n");
    d.age("a.o", 50);
    d.put("a.c", "x");
    let o = d.ok(&["--explain"]);
    assert!(o.contains("a.o: a.c is newer by 50"), "{o}");
    assert!(o.contains("app: a.o will be rebuilt") && o.ends_with("2 targets would be rebuilt.\n"), "{o}");
    // recursive makes are skipped too
    assert!(d.ok(&["--explain", "sub"]).contains("sub: does not exist"));
}

#[test]
fn f12_graph() {
    let d = Dir::new(".PHONY: all\nall: app\napp: a.o | out ; :\n%.o: %.c ; :\nout: ; mkdir $@\n");
    d.put("a.c", "");
    let o = d.ok(&["--graph"]);
    for l in ["\"all\" [shape=ellipse", "\"app\" -> \"a.o\";", "\"app\" -> \"out\" [style=dotted];", "\"a.o\" -> \"a.c\";"] {
        assert!(o.contains(l), "{l} not in {o}")
    }
    let o = d.ok(&["--graph=mermaid"]);
    assert!(o.starts_with("flowchart LR\n") && o.contains("-.->"), "{o}");
    let o = d.ok(&["--graph=json"]);
    assert!(o.contains(r#"{"name":"app","phony":false,"recipe":true,"deps":["a.o"],"order_only":["out"]}"#), "{o}");
    assert!(err(&d.run(&["--graph=png"])).contains("unknown graph format 'png'"));
}

#[test]
fn f13_list() {
    let d = Dir::new(concat!(
        "##@ Build\n## Compile everything\nall: app\napp: ; :\n\n##@ Quality\ntest: ; : ## Run the tests\n",
        "lint: app ## Check style\n\t:\n# ordinary comment\nhidden: ; :\n"
    ));
    assert_eq!(
        d.ok(&["--list"]),
        "Build:\n  all   Compile everything\n\nQuality:\n  test  Run the tests\n  lint  Check style\n"
    );
    // a heading right after a rule belongs to the next rule, not the one still open
    let d = Dir::new("##@ A\nx: ; : ## one\n##@ B\ny: ; : ## two\n");
    assert_eq!(d.ok(&["--list"]), "A:\n  x  one\n\nB:\n  y  two\n");
    let d = Dir::new("a: b ; :\nb: ; :\n");
    assert_eq!(d.ok(&["--list"]), "  a\n  b\n");
}

#[test]
fn f14_profile() {
    let d = Dir::new("all: a b ; @:\na: c ; @sleep 0.1\nb: ; @sleep 0.02\nc: ; @sleep 0.1\n");
    let o = d.ok(&["-j4", "--profile=p.json"]);
    let path = o.split("Critical path:").nth(1).unwrap().split("Slowest:").next().unwrap();
    assert!(path.contains(" a\n") && path.contains(" c\n") && !path.contains(" b\n"), "{o}");
    let j = d.get("p.json");
    assert!(j.starts_with("{\"traceEvents\":[") && j.contains("\"name\":\"c\",\"ph\":\"X\""), "{j}");
}

#[test]
fn f15_progress() {
    let d = Dir::new("all: a b ; @:\na b: ; @touch $@\n");
    let o = d.ok(&["--progress"]);
    assert_eq!(o, "[1/3] a\n[2/3] b\n[3/3] all\n");
}

#[test]
fn f16_log_dir() {
    let d = Dir::new("all: x/a b\nx/a: ; @echo out-a; echo err-a >&2\nb: ; @echo bad; exit 3\n");
    let o = d.run(&["-k", "--log-dir=logs"]);
    assert_eq!(o.status.code(), Some(2));
    assert_eq!(d.get("logs/x__a.log"), "out-a\nerr-a\n");
    assert!(d.get("logs/b.log").starts_with("bad\n"));
    let e = err(&o);
    assert!(e.contains("1 failed:\n  b  Error 3  (Makefile:3)  log: logs/b.log"), "{e}");
}

#[test]
fn f17_compile_commands() {
    let d = Dir::new("CFLAGS = -DX='\"q\"'\napp: a.o b.o ; cc -o $@ $^\n%.o: %.c ; @echo hi && $(CC) $(CFLAGS) -c -o $@ $<\n");
    d.put("a.c", "");
    d.put("b.c", "");
    d.ok(&["--compile-commands"]);
    let j = d.get("compile_commands.json");
    assert_eq!(j.matches("\"file\"").count(), 2, "{j}");
    assert!(j.contains(r#""arguments": ["cc", "-DX=\"q\"", "-c", "-o", "a.o", "a.c"]"#), "{j}");
    assert!(!d.has("a.o"));
}

#[test]
fn f18_affected() {
    let d = Dir::new("all: app lib\napp: a.o common.o ; :\nlib: b.o common.o | a.o ; :\n%.o: %.c ; :\n");
    for f in ["a.c", "b.c", "common.c"] {
        d.put(f, "")
    }
    let l = |o: String| o.lines().map(String::from).collect::<Vec<_>>();
    assert_eq!(l(d.ok(&["--affected=a.c"])), ["all", "app", "a.o"]);
    assert_eq!(l(d.ok(&["--affected=b.c,a.c"])).len(), 5);
    // paths from `git diff --name-only`
    use std::io::Write;
    let mut c = d.cmd(&["--affected=-"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    c.stdin.take().unwrap().write_all(b"common.c\nREADME\n").unwrap();
    let o = c.wait_with_output().unwrap();
    assert_eq!(l(out(&o)), ["all", "app", "common.o", "lib"]);
    assert!(err(&o).contains("nothing depends on 'README'"));
}

#[test]
fn f18_affected_sees_every_spelling_of_a_path() {
    // compilers write "refs/../s.h" into depfiles; git calls the same file "s.h"
    let d = Dir::new("app: refs/a.o b.o ; :\nrefs/a.o: refs/../s.h ; :\nb.o: ./s.h ; :\ns.h: s.in ; :\n");
    d.put("s.in", "");
    for f in ["s.h", "s.in", "./s.h", "refs/../s.in"] {
        let o = d.ok(&[&format!("--affected={f}")]);
        for t in ["app", "refs/a.o", "b.o"] {
            assert!(o.lines().any(|l| l == t), "{f}: {o}")
        }
    }
}

#[test]
fn f19_lint() {
    let d = Dir::new(concat!(
        "SRC = $(shell ls)\nall: clean $(SRC) x.o\n\techo $(SRC) $(SRC) $(TYPO)\n",
        "clean:\n\tcd build\n\trm -f *.o\n\tmake -C sub\nx.o: x.c ; cc -c $<\nloop: loop2 ; touch $@\nloop2: loop ; touch $@\n"
    ));
    let o = d.run(&["--lint"]);
    assert_eq!(o.status.code(), Some(1));
    let o = out(&o);
    for l in [
        "Makefile:1: 'SRC' runs $(shell)",
        "Makefile:3: 'TYPO' is used but never set [undefined-variable]",
        "[missing-phony]",
        "Makefile:5: each recipe line runs in its own shell",
        "Makefile:7: use $(MAKE)",
        "'x.c', needed by 'x.o', does not exist and has no rule [no-rule]",
        "circular dependency: loop -> loop2 -> loop [cycle]",
    ] {
        assert!(o.contains(l), "{l:?} not in\n{o}")
    }
    let d = Dir::new(".PHONY: all\nall: out\nout: in ; $(foreach f,$^,cp $(f) $@;)\n");
    d.put("in", "");
    assert_eq!(d.ok(&["--lint"]), "No issues found.\n");
}

fn wait_for(p: &Path, want: &str) {
    let t = Instant::now();
    while std::fs::read_to_string(p).unwrap_or_default() != want {
        assert!(t.elapsed() < Duration::from_secs(10), "timed out waiting for {want:?}");
        std::thread::sleep(Duration::from_millis(30))
    }
}
#[test]
fn f20_watch() {
    let d = Dir::new("out: in ; cp $< $@\n");
    d.put("in", "one");
    let log = std::fs::File::create(d.0.join("log")).unwrap();
    let mut c = d.cmd(&["--watch"]).stdout(log).spawn().unwrap();
    wait_for(&d.0.join("out"), "one");
    let t = Instant::now();
    while !d.get("log").contains("watching") && t.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(30))
    }
    std::thread::sleep(Duration::from_millis(300));
    d.put("in", "two");
    wait_for(&d.0.join("out"), "two");
    unsafe { libc::kill(c.id() as i32, libc::SIGTERM) };
    c.wait().unwrap();
    assert!(d.get("log").contains("watch: in changed"), "{}", d.get("log"));
}

#[test]
fn extension_flags_reach_sub_makes() {
    let d = Dir::new("all: ; @$(MAKE) --no-print-directory inner\ninner: out\nout: in ; cp $< $@\n");
    d.put("in", "x");
    d.ok(&["--content-hash"]);
    d.put("in", "x");
    assert!(!d.ok(&["--content-hash"]).contains("cp in"));
}
