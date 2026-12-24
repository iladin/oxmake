#!/usr/bin/env python3
"""Differential fuzzer: random makefiles must behave the same under oxmake and GNU make 4.4.

usage: fuzz.py REFERENCE_MAKE OXMAKE [COUNT] [SEED]
With FUZZ_JOBS=N every build uses -jN and only exit codes and resulting files are compared.
Failing cases are kept in a temporary directory whose path is printed.
"""
import os, random, re, shutil, subprocess, sys, tempfile

ref, ox = (os.path.abspath(p) for p in sys.argv[1:3])
count = int(sys.argv[3]) if len(sys.argv) > 3 else 300
jobs = os.environ.get('FUZZ_JOBS')
seed0 = int(sys.argv[4]) if len(sys.argv) > 4 else 1

WORDS = ["a.c", "b.o", "dir/x.c", "foo", "bar.tar.gz", "x%y", "../up", "a", "zz.c", "dir/sub/"]


def expr(r, d=0):
    """A random expression built from functions and references."""
    w = lambda: " ".join(r.choice(WORDS) for _ in range(r.randint(0, 4)))
    if d > 3 or r.random() < 0.25:
        return r.choice([w(), "$(V%d)" % r.randint(0, 5), "$(V%d:.c=.o)" % r.randint(0, 5), "${V%d:%%.o=%%.x}" % r.randint(0, 5)])
    e = lambda: expr(r, d + 1)
    return r.choice([
        lambda: "$(subst %s,%s,%s)" % (r.choice("abc."), r.choice(["", "Q", "$(V1)"]), e()),
        lambda: "$(patsubst %s,%s,%s)" % (r.choice(["%.c", "%", "a%", "%.o"]), r.choice(["%.o", "x%y", "k", "%"]), e()),
        lambda: "$(filter %s,%s)" % (r.choice(["%.c", "a% foo", "%"]), e()),
        lambda: "$(filter-out %s,%s)" % (r.choice(["%.c", "a% foo", "bar.tar.gz"]), e()),
        lambda: "$(sort %s)" % e(), lambda: "$(strip  %s )" % e(),
        lambda: "$(%s %s)" % (r.choice(["dir", "notdir", "suffix", "basename", "firstword", "lastword", "words"]), e()),
        lambda: "$(word %d,%s)" % (r.randint(1, 4), e()), lambda: "$(wordlist %d,%d,%s)" % (r.randint(1, 3), r.randint(0, 5), e()),
        lambda: "$(addsuffix %s,%s)" % (r.choice([".z", "/"]), e()), lambda: "$(addprefix p/,%s)" % e(),
        lambda: "$(join %s,%s)" % (e(), e()), lambda: "$(if %s,%s,%s)" % (e(), e(), e()),
        lambda: "$(or %s,%s)" % (e(), e()), lambda: "$(and %s,%s)" % (e(), e()),
        lambda: "$(foreach i,%s,<$(i)>)" % e(), lambda: "$(call F%d,%s,%s)" % (r.randint(0, 2), e(), e()),
        lambda: "$(let p q,%s,$(q)-$(p))" % e(), lambda: "$(findstring %s,%s)" % (r.choice(["a", "o x", ".c"]), e()),
        lambda: "$(origin V%d)$(flavor V%d)$(value V%d)" % ((r.randint(0, 7),) * 3),
        lambda: "$(intcmp %d,%d,lt,eq,gt)" % (r.randint(0, 3), r.randint(0, 3)), lambda: "$(abspath /r/%s)" % r.choice(WORDS),
    ])()


def gen_expr(r):
    o = ["F0 = [$1|$2]", "F1 = $(subst a,$2,$1)", "F2 = $(if $1,$(call F0,$2,$1))"]
    for i in range(6):
        ops = [":=", "?=", "+=", "::=", ":::="] + (["="] if i == 0 else [])
        o.append("V%d %s %s" % (i, r.choice(ops), re.sub(r"V(\d)", lambda m: "V%d" % (int(m[1]) % max(i, 1)), expr(r)) if i else w0(r)))
        if r.random() < .3:
            o.append("%s\n$(info c%d)\nelse\n$(info d%d)\nendif" % (r.choice(["ifdef V%d" % i, "ifeq ($(V%d),a)" % i, "ifneq '$(V%d)' ''" % i]), i, i))
    o += ["$(info %d:%s)" % (i, expr(r)) for i in range(6)]
    o.append("all: T := %s\nall: ; @echo '$(T)' '$@'" % expr(r))
    return "\n".join(o) + "\n"


def w0(r):
    return " ".join(r.sample(WORDS, 3))


def gen_graph(r):
    """A random dependency graph with explicit, static, pattern, grouped and double-colon rules."""
    n = r.randint(3, 9)
    names = ["t%d" % i for i in range(n)]
    o, phony = [], []
    if r.random() < .2: o.append(".SECONDEXPANSION:")
    if r.random() < .15: o.append(".SECONDARY:")
    if r.random() < .15: o.append(".DELETE_ON_ERROR:")
    if r.random() < .2: o.append("VPATH = src")
    leaves = ["s%d.in" % i for i in range(4)]
    auto = "'$@ < $< ^ $^ ? $? + $+ | $| * $*'"
    for i, t in enumerate(names):
        pool = names[i + 1:] + leaves + ["g%d.mid" % k for k in range(4)] + ["x.gen"]
        deps = [r.choice(pool) for _ in range(r.randint(0, 4))]
        oo = [r.choice(pool)] if r.random() < .25 else []
        d = " ".join(deps) + (" | " + " ".join(oo) if oo else "")
        body = r.choice(["@echo %s; touch $@" % auto] * 5 + ["@echo %s" % auto, "echo $@ >$@", "@echo $@; exit 1", "-false\n\ttouch $@", ""])
        k = r.random()
        if k < .1:
            phony.append(t)
            o.append("%s: %s\n\t@echo phony %s" % (t, d, auto))
        elif k < .2:
            o.append("%s:: %s\n\t%s\n%s:: %s\n\t@echo second; touch $@" % (t, d, body or "@:", t, r.choice(pool)))
        elif k < .3:
            o.append("%s: %s\n%s: %s\n\t%s" % (t, d, t, r.choice(pool), body or "@:"))
        elif k < .35:
            o.append("%s %s.peer &: %s\n\t@echo %s; touch %s %s.peer" % (t, t, d, auto, t, t))
        elif body:
            o.append("%s: %s\n\t%s" % (t, d, body))
        else:
            o.append("%s: %s" % (t, d))
        if r.random() < .2:
            o.append("%s: X = $@-%d\n%s: private Y = 1" % (t, i, t))
    o.append("%%.mid: %%.src\n\t@echo %s '$(X)$(Y)'; touch $@" % auto)
    o.append("%%.src: %s\n\t@echo %s; touch $@" % (r.choice(["", "s0.in", "| s1.in"]), auto))
    o.append("%.gen:\n\t@echo gen $@; touch $@")
    if phony: o.append(".PHONY: " + " ".join(phony))
    if r.random() < .3: o.append(r.choice([".INTERMEDIATE:", ".PRECIOUS:", ".SECONDARY:", ".NOTINTERMEDIATE:"]) + " g1.mid g2.src")
    return "\n".join(o) + "\n"


def run(make, cwd, args):
    env = {"PATH": os.environ["PATH"], "HOME": "/tmp"}
    p = subprocess.run(["make"] + args, executable=make, cwd=cwd, env=env, capture_output=True, text=True, errors="replace", timeout=30)
    return p


def norm(t):
    # we give the actual reason where GNU make's --trace says it doesn't know
    t = t.replace("due to: target is double-colon and has no prerequisites", "due to: unknown reasons")
    # the order of names in "rm a b" is a hash-table accident in GNU make
    return "\n".join("rm " + " ".join(sorted(l.split()[1:])) if l.startswith("rm ") else l for l in t.split("\n"))


bad = 0
top = tempfile.mkdtemp(prefix="oxfuzz-")
for n in range(count):
    r = random.Random(seed0 * 1000003 + n)
    text = gen_expr(r) if n % 3 == 0 else gen_graph(r)
    steps = []
    dirs = {}
    for k in ("ref", "ox"):
        d = dirs[k] = os.path.join(top, "%d-%s" % (n, k))
        os.makedirs(d + "/src")
        open(d + "/Makefile", "w").write(text)
        for i in range(4):
            p = "%s/%ss%d.in" % (d, "src/" if "VPATH" in text and i == 2 else "", i)
            open(p, "w").close()
            os.utime(p, (1e9 + i, 1e9 + i))
    fail = None
    clock = 1.1e9
    for step in range(4):
        args = r.choice([[], [], [], ["-k"], ["-n"], ["t1", "t2"], ["-B"], ["-q"], ["--trace"], ["-t"], ["-r"], ["-W", "s1.in"], ["-o", "s0.in"], ["-s"]]) if step else []
        res = {k: run(m, dirs[k], args + (['-j' + jobs] if jobs else [])) for k, m in (("ref", ref), ("ox", ox))}
        a, b = res["ref"], res["ox"]
        ls = {k: sorted(os.path.relpath(os.path.join(x, f), dirs[k]) for x, _, fs in os.walk(dirs[k]) for f in fs) for k in dirs}
        steps.append(args)
        if jobs:
            same = (a.returncode, ls['ref'] if not a.returncode else 0) == (b.returncode, ls['ox'] if not b.returncode else 0)
            if a.returncode: break
        else:
            same = (norm(a.stdout), a.stderr, a.returncode, ls['ref']) == (norm(b.stdout), b.stderr, b.returncode, ls['ox'])
        if not same:
            fail = (args, a, b, ls)
            break
        # give both trees the same new timestamps, then disturb something
        touch = r.sample(ls["ref"], min(2, len(ls["ref"])))
        gone = [r.choice(ls["ref"])] if r.random() < .4 else []
        stamps = {f: os.stat(dirs["ref"] + "/" + f).st_mtime_ns for f in ls["ref"]}
        rank = sorted(set(stamps.values()))
        for k in dirs:
            for f in ls["ref"]:
                t = clock + 10 * rank.index(stamps[f])
                os.utime(dirs[k] + "/" + f, (t, t))
            for j, f in enumerate(touch):
                os.utime(dirs[k] + "/" + f, (clock + 1e6 + 10 * j,) * 2)
            for f in gone:
                if f != "Makefile" and os.path.exists(dirs[k] + "/" + f): os.remove(dirs[k] + "/" + f)
        clock += 2e6
    if fail:
        bad += 1
        args, a, b, ls = fail
        if bad <= int(os.environ.get('FUZZ_SHOW', 6)):
            print("=== case %d, steps %s\n%s" % (n, steps, text))
            for nm, p, k in (("ref", a, "ref"), ("ox", b, "ox")):
                print("--- %s rc=%s\n%s%s%s" % (nm, p.returncode, p.stdout, p.stderr, " ".join(ls[k])))
    else:
        for k in dirs: shutil.rmtree(dirs[k])
print("%d cases, %d mismatches%s" % (count, bad, "; kept in " + top if bad else ""))
if not bad: shutil.rmtree(top)
sys.exit(bad > 0)
