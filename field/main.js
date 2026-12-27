import{a as L,b as j,c as W,d as V,f as B,g as I,h as Y,i as G,j as X}from"../chunk-IRA3GXQH.js";import"../chunk-6IXJXKLS.js";var N=[{id:"rewind",title:"--record and --rewind",group:"Time travel and AI",blurb:"Records a build, then lets you step through it in either direction. Print a variable as it was, read a file before it was overwritten, or jump back to whatever last touched it.",make:`MODE = debug
MODE = release

app: config.txt
	grep -q debug $< && cp $< $@
config.txt:
	echo "mode=$(MODE)" > $@`,runs:[["oxmake --record",`echo "mode=release" > config.txt
grep -q debug config.txt && cp config.txt app
oxmake: *** [Makefile:5: app] Error 1`],["oxmake --rewind",`build 1: 12 events, failed. Type help for commands.
>   10  FAIL   app: Error 1 after 2ms
(rewind) last config.txt
>    7  done   config.txt in 1ms
(rewind) cat config.txt
mode=release
(rewind) print MODE
MODE = release  (Makefile:2)
(rewind) last MODE
>    3  set    MODE = release  (Makefile:2)
(rewind) back
>    2  set    MODE = debug  (Makefile:1)
(rewind) print MODE
MODE = debug  (Makefile:1)`]]},{id:"mcp",title:"--mcp",group:"Time travel and AI",blurb:"Serves the makefile to AI tools over the Model Context Protocol. A model can list targets, ask why something is stale, build, and rewind a failed build. Use --mcp=readonly to leave out building.",make:`test: app ## Run the tests
	./app --test
app: main.c ## Compile
	cc -o $@ $<`,runs:[['tools/call explain {"goals": ["test"]}',`[
{"target":"app","reasons":["does not exist"]},
{"target":"test","reasons":["does not exist"]}
]`]]},{id:"diagnose",title:"--diagnose",group:"Time travel and AI",blurb:"When a build fails, writes up what matters and pipes it to the command you choose, such as a model on your command line: the error, the source lines it names, and what changed since the last build that worked. Secret-looking values are blanked.",make:`main.o: main.c
	@cc -c -o $@ $<`,runs:[["oxmake --diagnose='head -50'",`main.c: In function \u2018main\u2019:
main.c:3:5: error: expected \u2018,\u2019 or \u2018;\u2019 before \u2018return\u2019
    3 |     return code;
      |     ^~~~~~
oxmake: *** [Makefile:2: main.o] Error 1
oxmake: diagnosing with 'head -50'
# A build failed

Find the cause and suggest the smallest fix. Quote the evidence you rely on.

- target: \`main.o\`
- result: Error 1
- recipe: Makefile:2
- tool: oxmake (compatible with GNU make 4.4)

## Command

\`\`\`sh
cc -c -o main.o main.c
\`\`\`

## Output

\`\`\`
main.c: In function \u2018main\u2019:
main.c:3:5: error: expected \u2018,\u2019 or \u2018;\u2019 before \u2018return\u2019
    3 |     return code;
      |     ^~~~~~
oxmake: *** [Makefile:2: main.o] Error 1
\`\`\`

## Changed since build 1, the last that worked

\`\`\`diff
changed file: main.c
     int main(void) {
    -    int code = 0;
    +    int code = 0
         return code;
     }
\`\`\`

## main.c, line 3

\`\`\`
      1 | int main(void) {
      2 |     int code = 0
>     3 |     return code;
      4 | }
\`\`\`

## Makefile, line 2

\`\`\`make
      1 | main.o: main.c
>     2 | 	@cc -c -o $@ $<`]]},{id:"content-hash",title:"Content hashing",group:"Rebuild less",blurb:"A file only counts as changed when its bytes change. Checking out a branch and back rebuilds nothing, and a rebuild that produces the same output stops there.",make:`.CONTENT_HASH:

app: main.o util.o
	cc -o $@ $^
%.o: %.c util.h
	cc -c -o $@ $<`,runs:[["oxmake",`cc -c -o main.o main.c
cc -c -o util.o util.c
cc -o app main.o util.o`],["touch main.c && oxmake","oxmake: 'app' is up to date."],['echo "/* note */" >> main.c && oxmake',"cc -c -o main.o main.c"]]},{id:"track-recipes",title:"Recipe tracking",group:"Rebuild less",blurb:"Make ignores a changed flag until you run make clean. With this on, a target rebuilds when its own command changes.",make:`.TRACK_RECIPES:

app: main.o util.o
	cc -o $@ $^
%.o: %.c
	cc $(CFLAGS) -c -o $@ $<`,runs:[["oxmake",`cc  -c -o main.o main.c
cc  -c -o util.o util.c
cc -o app main.o util.o`],["oxmake","oxmake: 'app' is up to date."],["oxmake CFLAGS=-O2",`cc -O2 -c -o main.o main.c
cc -O2 -c -o util.o util.c
cc -o app main.o util.o`]]},{id:"cache",title:"Build cache",group:"Rebuild less",blurb:"Outputs already built from the same inputs and command come back from disk. The key does not include the compiler version, so clear the cache when you upgrade.",make:`.CACHE: %.o

app: main.o util.o
	cc -o $@ $^
%.o: %.c util.h
	cc -c -o $@ $<
clean:
	rm -f app *.o`,runs:[["oxmake",`cc -c -o main.o main.c
cc -c -o util.o util.c
cc -o app main.o util.o`],["oxmake clean","rm -f app *.o"],["oxmake",`cached main.o
cached util.o
cc -o app main.o util.o`]]},{id:"depfile",title:"Header dependencies",group:"Rebuild less",blurb:"Reads the dependency files your compiler writes. No include line, no sed, and deleting a header causes a rebuild instead of an error.",make:`app: main.o util.o
	cc -o $@ $^

%.o: .DEPFILE = $*.d
%.o: %.c
	cc -MMD -c -o $@ $<`,runs:[["oxmake",`cc -MMD -c -o main.o main.c
cc -MMD -c -o util.o util.c
cc -o app main.o util.o`],['echo "int extra(void);" >> util.h && oxmake',`cc -MMD -c -o main.o main.c
cc -MMD -c -o util.o util.c
cc -o app main.o util.o`]]},{id:"changed",title:"--changed",group:"Rebuild less",blurb:"Asks git what you touched and builds only the targets that depend on it. In CI, compare with the branch you will merge into.",make:`all: api web
api: api.c ; @echo "building api"
web: web.c ; @echo "building web"`,runs:[['echo "// fix" >> web.c',""],["oxmake --changed","building web"]]},{id:"only",title:"--only",group:"Rebuild less",blurb:"Runs one recipe and trusts that everything it needs is already there.",make:`app: main.o util.o
	cc -o $@ $^
%.o: %.c util.h
	cc -c -o $@ $<`,runs:[["oxmake --only app","cc -o app main.o util.o"]]},{id:"cache-key",title:"Cache keys",group:"Rebuild less",blurb:"Adds anything you like to the cache key. Put the compiler version in, and an upgrade never reuses old objects.",make:`.CACHE: %.o
%.o: .CACHE_KEY = $(CC_VERSION)

main.o: main.c util.h
	cc -c -o $@ $<`,runs:[["oxmake CC_VERSION=14","cc -c -o main.o main.c"],["rm main.o; oxmake CC_VERSION=15","cc -c -o main.o main.c"],["rm main.o; oxmake CC_VERSION=14","cached main.o"]]},{id:"cache-upkeep",title:"Cache upkeep",group:"Rebuild less",blurb:"Shows how big the build cache is, and trims what has not been used lately or anything over a size.",make:`.CACHE: %.o
all: main.o util.o
%.o: %.c util.h
	@cc -c -o $@ $<`,runs:[["oxmake --cache-stats",`~/.cache/oxmake: 2 entries, 2.5 KB
least recently used 0 days ago`],["oxmake --cache-prune=30d","removed 0 entries, 0 bytes; 2.5 KB left"]]},{id:"mkdirs",title:"Output directories",group:"Control recipes",blurb:"Creates the directory each target lives in before running its recipe.",make:`.MKDIRS:

build/docs/en/index.txt:
	echo hello > $@`,runs:[["oxmake","echo hello > build/docs/en/index.txt"],["find build",`build
build/docs
build/docs/en
build/docs/en/index.txt`]]},{id:"timeout",title:"Timeouts",group:"Control recipes",blurb:"Stops a stuck recipe, and everything it started, after a time you set.",make:`test: .TIMEOUT = 1s
test:
	sleep 600`,runs:[["oxmake",`sleep 600
oxmake: *** [Makefile:3: test] Timed out after 1.0s`]]},{id:"retries",title:"Retries",group:"Control recipes",blurb:"Runs a flaky line again, waiting a little longer each time.",make:`fetch: .RETRIES = 2
fetch:
	@./flaky-download`,runs:[["oxmake",`connection reset
oxmake: [fetch] './flaky-download' failed; retry 1 of 2
connection reset
oxmake: [fetch] './flaky-download' failed; retry 2 of 2
downloaded`]]},{id:"pool",title:"Job pools",group:"Control recipes",blurb:"Caps how many jobs of one kind run at once, so eight links do not run you out of memory while compiles stay parallel.",make:`.POOL.link = 1

all: app1 app2 app3
app%: .POOL = link
app%:
	@echo "start $@"; sleep 0.1; echo "done  $@"`,runs:[["oxmake -j8",`start app1
done  app1
start app2
done  app2
start app3
done  app3`]]},{id:"confirm",title:"Confirmation",group:"Control recipes",blurb:"Asks before a recipe that is hard to undo. Without a terminal it refuses, unless you pass --yes.",make:`deploy: .CONFIRM = Deploy to production?
deploy:
	@echo "deployed"`,runs:[["oxmake deploy < /dev/null","Makefile:3: *** 'deploy' needs confirmation (Deploy to production?); run in a terminal or pass --yes.  Stop."],["oxmake deploy --yes","deployed"]]},{id:"workdir",title:"Working directory",group:"Control recipes",blurb:"Runs the whole recipe somewhere else, with no cd on every line.",make:`docs: .WORKDIR = manual
docs:
	@pwd
	@ls`,runs:[["oxmake",`/src/manual
intro.md`]]},{id:"memory",title:"Memory limits",group:"Control recipes",blurb:"Caps how much memory each process may use, so a runaway job fails instead of taking the machine down.",make:`link: .MEMORY = 200M
link:
	@head -c 900M /dev/zero | tail -c 800M > big.bin`,runs:[["oxmake",`tail: memory exhausted
head: error writing 'standard output': Broken pipe
oxmake: *** [Makefile:3: link] Error 1`]]},{id:"nice",title:"Priority",group:"Control recipes",blurb:"Runs a heavy recipe at a lower priority, so your machine stays usable.",make:`render: .NICE = 15
render:
	@echo "niceness $$(nice)"`,runs:[["oxmake","niceness 15"]]},{id:"lock",title:"Locks",group:"Control recipes",blurb:"Lets one recipe at a time use something shared, even when two builds run in different terminals.",make:`flash: .LOCK = usb-programmer
flash:
	@echo "start $(N)"; sleep 0.2; echo "done  $(N)"`,runs:[["oxmake N=1 & sleep 0.05; oxmake N=2; wait",`start 1
done  1
start 2
done  2`]]},{id:"pass-env",title:"Clean environment",group:"Control recipes",blurb:"Hides everything the recipe would have inherited from your shell, except what you list.",make:`build: .PASS_ENV = PATH HOME
build:
	@echo "EDITOR is [$$EDITOR]"`,runs:[["EDITOR=vim oxmake","EDITOR is []"]]},{id:"on-fail",title:"Failure hooks",group:"Control recipes",blurb:"Runs a command after a recipe fails, for collecting logs or cleaning up.",make:`test: .ON_FAIL = tail -1 test.log
test:
	@echo "case 7: expected 3, got 4" > test.log; exit 1`,runs:[["oxmake",`oxmake: *** [Makefile:3: test] Error 1
case 7: expected 3, got 4`]]},{id:"check-outputs",title:"Output checks",group:"Control recipes",blurb:"Fails a recipe that says it worked but never made its target.",make:`.CHECK_OUTPUTS:

report.txt:
	@echo "done" > reprot.txt`,runs:[["oxmake","oxmake: *** [Makefile:4: report.txt] The recipe succeeded but did not create 'report.txt'"]]},{id:"quiet-ok",title:"Quiet success",group:"Control recipes",blurb:"Shows what a recipe printed only when it fails.",make:`.QUIET_OK:

all: a b
a:
	@echo "200 lines nobody reads"
b:
	@echo "the line you need"; exit 1`,runs:[["oxmake",`the line you need
oxmake: *** [Makefile:7: b] Error 1`]]},{id:"needs",title:"Tool checks",group:"Control recipes",blurb:"Names every missing or outdated tool before any work starts, not one per attempt.",make:`.NEEDS: sh git>=99 protoc-gen-nothing

all:
	@echo building`,runs:[["oxmake",`oxmake: git is 2.43.0, need 99 or newer
oxmake: protoc-gen-nothing is not installed
oxmake: *** missing tools listed in .NEEDS.  Stop.`]]},{id:"jauto",title:"-jauto",group:"Schedule work",blurb:"Uses one job for each processor you are allowed to use, containers included.",make:`all:
	@echo "$(filter -j%,$(MAKEFLAGS))"`,runs:[["oxmake -jauto","-j2"]]},{id:"slow-first",title:"--slow-first",group:"Schedule work",blurb:"Remembers how long things took and starts the longest chains first, so the slow one is not left until last.",make:`all: a b c d slow
a b c d:
	@sleep 0.2
slow:
	@sleep 0.8`,runs:[["oxmake -j2 --slow-first --summary","oxmake: ok: 5 built in 1.2s"],["oxmake -j2 --slow-first --summary","oxmake: ok: 5 built in 810ms"]]},{id:"fail-fast",title:"--fail-fast",group:"Schedule work",blurb:"Stops everything that is running as soon as one recipe fails.",make:`all: long broken
long:
	@sleep 60
broken:
	@sleep 0.1; exit 1`,runs:[["oxmake -j2 --fail-fast --summary",`oxmake: *** [Makefile:5: broken] Error 1
oxmake: *** Waiting for unfinished jobs....
oxmake: *** [Makefile:3: long] Terminated
oxmake: failed: 0 built, 1 failed in 104ms`]]},{id:"deadline",title:"--deadline",group:"Schedule work",blurb:"Gives the whole build a time limit.",make:`all: one two
one:
	@sleep 0.1
two: one
	@sleep 60`,runs:[["oxmake --deadline=1s","oxmake: *** [Makefile:5: two] Timed out after 1.0s"]]},{id:"max-mem",title:"--max-mem",group:"Schedule work",blurb:"Holds back new jobs while memory is nearly full. The limit here is 1%, to show it working.",make:`all: a b
a b:
	@echo "start $@"; sleep 0.1; echo "done  $@"`,runs:[["oxmake -j2 --max-mem=85",`start a
start b
done  a
done  b`],["oxmake -j2 --max-mem=1",`start a
done  a
start b
done  b`]]},{id:"dotenv",title:".env files",group:"Write makefiles",blurb:"Loads KEY=VALUE lines and exports them to recipes. Variables already in your environment win.",make:`dotenv .env

deploy:
	@echo "deploying to $(HOST):$(PORT)"`,runs:[["cat .env",`HOST=staging.internal
PORT=8080`],["oxmake","deploying to staging.internal:8080"],["PORT=9000 oxmake","deploying to staging.internal:9000"]]},{id:"functions",title:"Functions",group:"Write makefiles",blurb:"Arithmetic, text and hashing without starting a shell: math, upper, lower, reverse, uniq, seq, sha256 and hashfile.",make:`SHARDS := $(seq 1,4)

all:
	@echo "$(math 2**10 + 1)"
	@echo "$(upper release) $(reverse a b c)"
	@echo "$(SHARDS:%=shard-%)"
	@echo "$(sha256 oxmake)"`,runs:[["oxmake",`1025
RELEASE c b a
shard-1 shard-2 shard-3 shard-4
d23af219e72da7013ac02985952f30123a3703abc0162638c0b03741b5bbf94e`]]},{id:"rglob",title:"Recursive wildcard",group:"Write makefiles",blurb:"Finds files at any depth, in a stable order.",make:`SRC := $(rglob src/**/*.c)

all:
	@echo "$(SRC)"`,runs:[["oxmake","src/main.c src/net/tcp.c src/net/udp/send.c"]]},{id:"relpath",title:"Relative paths",group:"Write makefiles",blurb:"Gives one path as seen from another directory.",make:`all:
	@echo "$(relpath src/main.c,build/obj)"`,runs:[["oxmake","../../src/main.c"]]},{id:"json",title:"JSON values",group:"Write makefiles",blurb:"Reads a value out of a JSON file.",make:`VERSION := $(json package.json,version)

all:
	@echo "$(VERSION) needs $(json package.json,dependencies)"`,runs:[["oxmake","2.1.0 needs react vite"]]},{id:"getenv",title:"Environment lookup",group:"Write makefiles",blurb:"Reads the real environment, with a default, whatever the makefile has set.",make:`all:
	@echo "region $(getenv REGION,us-west-2)"`,runs:[["oxmake","region us-west-2"],["REGION=eu-north-1 oxmake","region eu-north-1"]]},{id:"git-info",title:"Git facts",group:"Write makefiles",blurb:"The commit, branch, tag, or whether there are uncommitted changes. Asks git once.",make:`all:
	@echo "$(git-info branch) $(git-info tag) $(or $(git-info dirty),clean)"`,runs:[["oxmake","main v1.4 clean"]]},{id:"semver",title:"Version comparison",group:"Write makefiles",blurb:"Knows that 1.10 is newer than 1.9 and that a release candidate comes before its release.",make:`V = 1.10.0

all:
	@echo "$(if $(semver $(V) >= 1.9),new enough,too old)"`,runs:[["oxmake","new enough"],["oxmake V=1.9.0-rc1","too old"]]},{id:"find-program",title:"Finding tools",group:"Write makefiles",blurb:"Gives the first program on the list that is installed.",make:`CC := $(find-program tcc-nope gcc cc)

all:
	@echo "$(CC)"`,runs:[["oxmake","/usr/bin/gcc"]]},{id:"now",title:"Dates",group:"Write makefiles",blurb:"Formats the time in UTC, and respects SOURCE_DATE_EPOCH so builds can be reproduced.",make:`all:
	@echo "built $(now %Y-%m-%d)"`,runs:[["SOURCE_DATE_EPOCH=1700000000 oxmake","built 2023-11-14"]]},{id:"shquote",title:"Shell quoting",group:"Write makefiles",blurb:"Makes any text safe to pass to a command.",make:`MSG = it's "50%" off

all:
	@echo $(shquote $(MSG))`,runs:[["oxmake",`it's "50%" off`]]},{id:"splitby",title:"Split and join",group:"Write makefiles",blurb:"Splits on any separator, and joins with one.",make:`P = /usr/bin:/bin

all:
	@echo "$(splitby :,$(P))"
	@echo "$(joinwith +,a b c)"`,runs:[["oxmake",`/usr/bin /bin
a+b+c`]]},{id:"rc",title:"Project defaults",group:"Write makefiles",blurb:"Keeps a project's usual options in .oxmakerc. Anything on the command line still wins.",make:`all:
	@echo "running with $(filter -j%,$(MAKEFLAGS))"`,runs:[["cat .oxmakerc","-j8 --summary"],["oxmake",`running with -j8
oxmake: ok: 1 built in 1ms`],["oxmake -j2",`running with -j2
oxmake: ok: 1 built in 1ms`]]},{id:"init",title:"--init",group:"Write makefiles",blurb:"Writes a starter makefile for a C, C++, Rust, Go, Node or Python project.",make:`# There is no makefile yet.
# --init writes one.`,runs:[["oxmake --init","oxmake: wrote a C Makefile; run oxmake --list to see its targets"],["oxmake --list",`Build:
  all    Compile everything

Tidy:
  clean  Remove build products`]]},{id:"explain",title:"--explain",group:"Understand a build",blurb:"Says why each target would be rebuilt, and runs nothing.",make:`app: main.o util.o
	cc -o $@ $^
%.o: %.c util.h
	cc -c -o $@ $<`,runs:[["touch util.c",""],["oxmake --explain",`util.o: util.c is newer by 37ms
app: util.o will be rebuilt
2 targets would be rebuilt.`]]},{id:"graph",title:"--graph",group:"Understand a build",blurb:"Prints the dependency graph as text, DOT, Mermaid or JSON. The field at the top of this page is drawn from the JSON.",make:`app: main.o util.o
	cc -o $@ $^
%.o: %.c util.h
	cc -c -o $@ $<`,runs:[["oxmake --graph",`digraph make {
  rankdir=LR;
  node [shape=box, fontname="monospace"];
  "app";
  "main.o";
  "main.c" [style=filled, fillcolor=gray90];
  "util.h" [style=filled, fillcolor=gray90];
  "util.o";
  "util.c" [style=filled, fillcolor=gray90];
  "app" -> "main.o";
  "app" -> "util.o";
  "main.o" -> "main.c";
  "main.o" -> "util.h";
  "util.o" -> "util.c";
  "util.o" -> "util.h";
}`],["oxmake --graph=mermaid",`flowchart LR
  n0["app"]
  n1["main.o"]
  n2["main.c"]
  n3["util.h"]
  n4["util.o"]
  n5["util.c"]
  n0 --> n1
  n0 --> n4
  n1 --> n2
  n1 --> n3
  n4 --> n5
  n4 --> n3`]]},{id:"list",title:"--list",group:"Understand a build",blurb:"Turns comments in your makefile into a help screen.",make:`##@ Develop
build: ## Compile everything
	@true
test: build ## Run the tests
	@true

##@ Ship
release: test ## Tag and upload
	@true`,runs:[["oxmake --list",`Develop:
  build    Compile everything
  test     Run the tests

Ship:
  release  Tag and upload`]]},{id:"profile",title:"--profile",group:"Understand a build",blurb:"Shows the critical path and the slowest targets, and writes a trace you can open in Perfetto.",make:`app: a.o b.o slow.o
	@sleep 0.05; touch $@
a.o b.o:
	@sleep 0.08; touch $@
slow.o: gen.h
	@sleep 0.3; touch $@
gen.h:
	@sleep 0.1; touch $@`,runs:[["oxmake -j4 --profile",`
Profile: 5 targets in 463ms (work 631ms, average parallelism 1.4)
Critical path: 463ms
     54ms  app
    304ms  slow.o
    104ms  gen.h
Slowest:
    304ms  slow.o
    104ms  gen.h
     84ms  b.o
     84ms  a.o
     54ms  app
Trace written to oxmake-profile.json (open in https://ui.perfetto.dev)`]]},{id:"progress",title:"--progress",group:"Understand a build",blurb:"Counts targets as they build.",make:`app: main.o util.o
	@cc -o $@ $^
%.o: %.c util.h
	@cc -c -o $@ $<`,runs:[["oxmake --progress",`[1/3] main.o
[2/3] util.o
[3/3] app`]]},{id:"log-dir",title:"--log-dir",group:"Understand a build",blurb:"Writes one log per target and lists what failed at the end, so the error is not 4,000 lines up.",make:`all: api web worker
api web:
	@echo "building $@"
worker:
	@echo "building $@"; echo "worker.c:12: undefined symbol"; exit 1`,runs:[["oxmake -k --log-dir=logs",`building api
building web
building worker
worker.c:12: undefined symbol
oxmake: *** [Makefile:5: worker] Error 1
oxmake: Target 'all' not remade because of errors.

1 failed:
  worker  Error 1  (Makefile:5)  log: logs/worker.log`],["ls logs",`api.log
web.log
worker.log`]]},{id:"explain-json",title:"--explain=json",group:"Understand a build",blurb:"The same reasons, for a program to read.",make:`app: main.o util.o
	cc -o $@ $^
%.o: %.c util.h
	cc -c -o $@ $<`,runs:[["oxmake --explain=json",`[
{"target":"main.o","reasons":["does not exist"]},
{"target":"util.o","reasons":["does not exist"]},
{"target":"app","reasons":["does not exist"]}
]`]]},{id:"why",title:"--why",group:"Understand a build",blurb:"Shows how your goal comes to need a file.",make:`app: main.o util.o
	cc -o $@ $^
%.o: %.c util.h
	cc -c -o $@ $<`,runs:[["oxmake --why=util.h",`app  (Makefile:2)
  needs main.o  (Makefile:4)
    needs util.h
2 targets need it directly; this is the shortest path`]]},{id:"tree",title:"--tree",group:"Understand a build",blurb:"Prints what a target needs, as a tree.",make:`app: main.o util.o
	cc -o $@ $^
%.o: %.c util.h
	cc -c -o $@ $<`,runs:[["oxmake --tree",`app
\u251C\u2500 main.o
\u2502  \u251C\u2500 main.c
\u2502  \u2514\u2500 util.h
\u2514\u2500 util.o
   \u251C\u2500 util.c
   \u2514\u2500 util.h`]]},{id:"vars",title:"--vars",group:"Understand a build",blurb:"Lists variables and where each one was set.",make:`CFLAGS = -O2
SRC := main.c util.c
all:`,runs:[["oxmake --vars CFLAGS=-O0",`CFLAGS = -O0  (command line)
SRC := main.c util.c  (Makefile:2)`]]},{id:"trace-var",title:"--trace-var",group:"Understand a build",blurb:"Reports every assignment to a variable, including the ones that lose.",make:`CFLAGS = -O2
CFLAGS += -Wall
test: CFLAGS = -O0
test: ; @:`,runs:[["oxmake --trace-var=CFLAGS",`Makefile:1: CFLAGS: '-O2'
Makefile:2: CFLAGS: '-O2' -> '-O2 -Wall'
Makefile:3: CFLAGS: '-O0' (for one target)`],["oxmake --trace-var=CFLAGS CFLAGS=-g",`command line: CFLAGS: '-g'
Makefile:1: CFLAGS: '-g' -> '-O2' (ignored: a stronger setting wins)
Makefile:3: CFLAGS: '-O0' (for one target)`]]},{id:"expand",title:"--expand",group:"Understand a build",blurb:"Shows what an expression turns into, without adding a debug target.",make:`SRC := main.c util.c
all:`,runs:[["oxmake --expand='$(SRC:%.c=build/%.o)'","build/main.o build/util.o"]]},{id:"stats",title:"--stats",group:"Understand a build",blurb:"Sums up the size and shape of a build.",make:`app: main.o util.o
	cc -o $@ $^
%.o: %.c util.h
	cc -c -o $@ $<`,runs:[["oxmake --stats",`targets with recipes  3
source files          3
dependencies          6
pattern rules         1
longest chain         2 steps
widest level          2 targets
most depended on:
      2  util.h`]]},{id:"html",title:"--html",group:"Understand a build",blurb:"Writes the build as a web page, with a timeline and each target's output.",make:`app: main.o util.o
	cc -o $@ $^
%.o: %.c util.h
	cc -c -o $@ $<`,runs:[["oxmake -j2 --html > /dev/null; ls *.html","oxmake-build.html"]]},{id:"prefix-output",title:"--prefix-output",group:"Understand a build",blurb:"Starts each line of output with the target it came from.",make:`all: api web
api web:
	@echo "compiling"; echo "linking"`,runs:[["oxmake -j2 --prefix-output",`[api] compiling
[api] linking
[web] compiling
[web] linking`]]},{id:"summary",title:"--summary",group:"Understand a build",blurb:"Ends with one line that says how it went.",make:`app: main.o util.o
	cc -o $@ $^
%.o: %.c util.h
	cc -c -o $@ $<`,runs:[["oxmake --summary",`cc -c -o util.o util.c
cc -o app main.o util.o
oxmake: ok: 2 built, 1 up to date in 27ms`]]},{id:"hint",title:"Spelling hints",group:"Understand a build",blurb:"Suggests the closest target when you mistype one in a terminal.",make:`build:
	@true
test:
	@true`,runs:[["oxmake biuld",`oxmake: did you mean 'build'?
oxmake: *** No rule to make target 'biuld'.  Stop.`]]},{id:"compile-commands",title:"--compile-commands",group:"Connect your tools",blurb:"Writes compile_commands.json for clangd and clang-tidy without building.",make:`app: main.o util.o
	cc -o $@ $^
%.o: %.c util.h
	cc -O2 -c -o $@ $<`,runs:[["oxmake --compile-commands","oxmake: wrote 2 compile commands to compile_commands.json"],["head -c 210 compile_commands.json",`[
  {
    "directory": "/src",
    "arguments": ["cc", "-O2", "-c", "-o", "main.o", "main.c"],
    "file": "main.c",
    "output": "main.o"
  },
  {
    "directory": "/src",
    "argum`]]},{id:"affected",title:"--affected",group:"Connect your tools",blurb:"Lists the targets that depend on the files you name. Give it a git diff to build only what a pull request touches.",make:`all: api web
api: api.c common.h ; @touch $@
web: web.c common.h ; @touch $@`,runs:[["oxmake --affected=web.c",`all
web`],["echo common.h | oxmake --affected=-",`all
api
web`]]},{id:"lint",title:"--lint",group:"Connect your tools",blurb:"Finds undefined variables, missing .PHONY lines, dependency cycles and a cd that does not carry over to the next line.",make:`all: clean app
app: main.o
	cc $(LDFLGS) -o $@ $^
clean:
	cd build
	rm -f *.o`,runs:[["oxmake --lint",`Makefile:3: 'LDFLGS' is used but never set [undefined-variable]
Makefile:5: 'clean' never creates a file of that name; declare it .PHONY [missing-phony]
Makefile:5: each recipe line runs in its own shell, so this cd has no effect on the next one [lost-cd]
3 issues found.`]]},{id:"watch",title:"--watch",group:"Connect your tools",blurb:"Stays running and rebuilds when a source file changes.",make:`page.html: page.md
	(echo "<main>"; cat $<) > $@`,runs:[["oxmake --watch",`(echo "<main>"; cat page.md) > page.html
oxmake: watch: build ok; watching 2 files
oxmake: watch: page.md changed
(echo "<main>"; cat page.md) > page.html
oxmake: watch: build ok; watching 2 files`]]},{id:"junit",title:"--junit",group:"Connect your tools",blurb:"Writes JUnit XML, which most CI systems can show.",make:`all: good bad
good:
	@echo fine
bad:
	@echo "app.c:12:5: error: unknown type"; exit 1`,runs:[["oxmake -k --junit=r.xml > /dev/null 2>&1; cat r.xml",`<?xml version="1.0" encoding="UTF-8"?>
<testsuites>
<testsuite name="oxmake" tests="2" failures="1" skipped="0" errors="0" time="0.003">
<testcase classname="oxmake" name="good" time="0.002"/>
<testcase classname="oxmake" name="bad" time="0.001"><failure message="recipe at Makefile:5 failed">app.c:12:5: error: unknown type
oxmake: *** [Makefile:5: bad] Error 1
</failure></testcase>
</testsuite>
</testsuites>`]]},{id:"events",title:"--events",group:"Connect your tools",blurb:"Writes one JSON object as each target finishes, for dashboards and scripts.",make:`all: good bad
good:
	@echo fine
bad:
	@echo "app.c:12:5: error: unknown type"; exit 1`,runs:[["oxmake -k --events=e.log > /dev/null 2>&1; cat e.log",`{"event":"target","name":"good","ok":true,"start_ms":0,"ms":1,"at":"Makefile:3","output":"fine\\n"}
{"event":"target","name":"bad","ok":false,"start_ms":1,"ms":1,"at":"Makefile:5","output":"app.c:12:5: error: unknown type\\noxmake: *** [Makefile:5: bad] Error 1\\n"}
{"event":"end","ok":false,"built":1,"failed":1,"ms":2}`]]},{id:"github",title:"--github",group:"Connect your tools",blurb:"Marks compiler errors on the lines of a GitHub pull request.",make:`all: good bad
good:
	@echo fine
bad:
	@echo "app.c:12:5: error: unknown type"; exit 1`,runs:[["oxmake bad --github",`app.c:12:5: error: unknown type
oxmake: *** [Makefile:5: bad] Error 1
::error file=app.c,line=12,col=5::unknown type`]]},{id:"notify",title:"--notify",group:"Connect your tools",blurb:"Tells you when a long build is done, with a desktop note or a command of yours.",make:`all:
	@sleep 0.2`,runs:[[`oxmake --notify='echo "build $OXMAKE_STATUS after \${OXMAKE_SECONDS}s"'`,"build ok after 0.2s"]]},{id:"completions",title:"--completions",group:"Connect your tools",blurb:"Completes target names and options in bash, zsh and fish.",make:`build:
bundle:
test:`,runs:[["oxmake --completions=fish | head -4",`complete -c oxmake -a '(oxmake --print-targets 2>/dev/null)' -d target
complete -c oxmake -l always-make
complete -c oxmake -l directory -r
complete -c oxmake -l debug`]]},{id:"bench",title:"--bench",group:"Connect your tools",blurb:"Times several full builds and sums them up.",make:`all:
	@sleep 0.1`,runs:[["oxmake --bench=3",`run 1: 104ms
run 2: 104ms
run 3: 104ms
min 104ms, median 104ms, mean 104ms, max 104ms`]]},{id:"repro-check",title:"--repro-check",group:"Connect your tools",blurb:"Builds twice and names every output that came out different.",make:`all: data.txt stamp.txt
data.txt:
	@echo hello > $@
stamp.txt:
	@date +%N > $@`,runs:[["oxmake --repro-check",`1 of 2 outputs differ between two builds:
  stamp.txt`]]},{id:"clean",title:"--clean",group:"Connect your tools",blurb:"Deletes what the makefile makes, with no clean target to maintain. It never touches sources, files git tracks, or anything outside the directory.",make:`app: main.o util.o
	cc -o $@ $^
%.o: %.c util.h
	cc -c -o $@ $<`,runs:[["oxmake --clean -n",`rm app
rm main.o
rm util.o
oxmake: would remove 3 files, 18.0 KB`],["oxmake --clean",`rm app
rm main.o
rm util.o
oxmake: removed 3 files, 18.0 KB`]]}];var d=e=>document.getElementById(e),Q=matchMedia("(prefers-reduced-motion: reduce)").matches,y=d("stage"),h=d("field"),w=d("word"),U=d("tag"),D=d("sign"),S=d("form"),Z=Array.from({length:j},(e,n)=>n),E=(e,n)=>`${e.toLocaleString("en")} ${n}${e===1?"":"s"}`,M=e=>e<950?`${Math.round(e/10)/100} s`:`${(e/1e3).toFixed(1)} s`,l=null,ee=28,te=Z,t=null,O=d("wind"),K=d("play");function C(e,n){d("read").textContent=e,n!==void 0&&(d("note").textContent=n)}var se=e=>e===1?"1 ox":`${e} oxen`,J=()=>l?"Drag the slider to rewind it, or click any patch to edit the file behind it.":"Pick another file to compare.";function ne(e,n,o,a){let s=+S.jobs.value,c=X(e,s,te,ee),u=Math.max(2.4,Math.min(15,e.length*.032+1.5));t={plan:c,jobs:s,todo:e,lead:n,fresh:a,clock:-o,rate:c.total/u,playing:!0,n:0,done:new Map(e.map(r=>[r,!1]))},l?.setTeam(s),O.disabled=K.disabled=!1,O.max=c.total,!l||Q?(t.clock=u,q(c.total,!0),z()):F(0)}function F(e){O.value=e,K.textContent=t.playing?"Pause":"Play",O.setAttribute("aria-valuetext",`${M(e)}, ${t.n} of ${t.todo.length} steps done`)}function q(e,n){let o=[];for(let{t:a,w:s,start:c,end:u}of t.plan.tasks){let r=u<=e;r!==t.done.get(a)&&(t.done.set(a,r),t.n+=r?1:-1,r?l?.finish(a,n):l?.undo(a,!t.fresh)),c<=e&&(o[s]=a)}l&&(l.rest(),e<t.plan.total&&o.forEach((a,s)=>l.send(s,a))),F(e)}function z(){let{plan:e,todo:n,jobs:o,lead:a,fresh:s}=t,c=n.reduce((u,r)=>u+W[r],0);t.playing=!1,F(e.total),l?.rest(),C(`${a} ${E(n.length,"step")} ${s?"built":"rebuilt"} in ${M(e.total)} with ${se(o)}.`,o>1&&n.length>o?`One ox would need ${M(c)}. ${J()}`:J())}function ce(e){if(!t?.playing||(t.clock+=e,t.clock<0))return;let n=t.clock*t.rate;if(q(Math.min(n,t.plan.total)),n>=t.plan.total)return z();d("read").textContent=`${t.lead} ${t.n} of ${E(t.todo.length,"step")} done, ${M(n)}.`}O.addEventListener("input",()=>{if(!t)return;let e=+O.value,n=e>=t.plan.total;if(t.playing=!1,t.clock=e/t.rate,q(e),n)return z();let o=t.plan.tasks.filter(a=>a.start<=e&&a.end>e).map(a=>L[a.t]);C(`At ${M(e)}, ${t.n} of ${E(t.todo.length,"step")} were done.`,o.length?`Being built: ${o.slice(0,3).join(", ")}${o.length>3?` and ${o.length-3} more`:""}. Record your own builds and rewind them with oxmake --rewind.`:void 0)});K.addEventListener("click",()=>{t&&(!t.playing&&t.clock*t.rate>=t.plan.total&&(t.clock=0),t.playing=!t.playing,F(Math.max(0,t.clock*t.rate)))});function H(e){if(B.get(e)===void 0||!I.includes(e)){C(`git has no source file called ${e||"that"}.`,"Start typing to pick one from the list, or click a patch in the field.");return}let o=t?t.todo.filter(g=>!t.done.get(g)):[],a=S.how.value==="touch",s=S.by.value==="hash",c=a&&s?[]:G(e),u=[...new Set([...o,...c])].sort((g,p)=>g-p);if(l&&(l.sign.visible=!0,D.textContent=e,D.hidden=!1,l.rest()),!u.length){C(`You touched ${e}. Its contents are the same, so nothing is rebuilt.`,`make would redo ${E(G(e).length,"step")}. In your own makefile, add .CONTENT_HASH: to get this.`);return}l?.spoil(u,!0);let r=`You ${a?"touched":"edited"} ${e}.`;C(`${r} ${E(u.length,"step")} of ${j} ${u.length===1?"is":"are"} out of date.`,a?"Nothing in the file changed, but make only looks at the time. Switch to comparing contents to skip all of this.":c.length>j/2?"So many files include this one that most of the field has to be ploughed again.":"Everything else stays as it is."),ne(u,r,Q?0:1.7,!1)}S.addEventListener("submit",e=>{e.preventDefault(),H(d("file").value.trim())});S.addEventListener("change",e=>{e.target.name==="jobs"&&!t?.playing&&l?.setTeam(+S.jobs.value)});d("file").addEventListener("focus",e=>e.target.select());d("files").append(...I.map(e=>Object.assign(document.createElement("option"),{value:e})));var ue=e=>{let n=V[e].map(o=>L[o]).filter(o=>I.includes(o));return n.find(o=>/\.c$/.test(o))??n[0]};async function de(){await document.fonts.load('900 96px "Hepta Slab"').catch(()=>{});let e=await import("../field-J5A3DPAC.js"),n=innerWidth<720||matchMedia("(pointer: coarse)").matches;ee=e.COLS,te=e.order,l=new e.Field(h,{low:n});let o=(i,m,b=1)=>{let k=l.project(m),R=i.offsetWidth;i.style.transform=`translate(${Math.round(Math.max(8,Math.min(y.clientWidth-R-8,k.x-R/2)))}px,${Math.round(k.y-i.offsetHeight*b)}px)`},a=()=>{for(let R=0;R<25;R++)l.resize();let i=y.clientHeight,m=y.clientWidth;w.style.fontSize="100px",w.style.width="max-content";let b=document.querySelector(".intro").offsetTop+document.querySelector(".intro p").offsetTop+document.querySelector(".intro p").offsetHeight,k=Math.min(m*(m<720?.95:.86)/w.offsetWidth*100,i*.4,(i*l.horizon-b)/.56);w.style.fontSize=`${k}px`,w.style.transform=`translate(${(m-w.offsetWidth)/2}px, ${i*l.horizon-k*.8}px)`};new ResizeObserver(a).observe(y),a();let s=null,c=-1,u=i=>{h.classList.toggle("hot",i>=0),l.hover=c=i,U.hidden=i<0,i>=0&&(U.textContent=`${L[i]}
${M(W[i])}, needs ${E(Y(i),"file")}`)};h.addEventListener("pointerdown",i=>{s={x:i.clientX,a:l.azGoal,moved:!1}}),addEventListener("pointerup",()=>{s=null}),addEventListener("pointercancel",()=>{s=null}),h.addEventListener("pointermove",i=>{if(s&&Math.abs(i.clientX-s.x)>5&&(s.moved=h.moved=!0),s?.moved){l.azGoal=Math.max(-.62,Math.min(.62,s.a-(i.clientX-s.x)*.003)),u(-1);return}let m=h.getBoundingClientRect();u(l.pick(i.clientX-m.left,i.clientY-m.top))}),h.addEventListener("pointerleave",()=>u(-1)),h.addEventListener("click",i=>{if(h.moved){h.moved=!1;return}let m=h.getBoundingClientRect(),b=l.pick(i.clientX-m.left,i.clientY-m.top);if(b<0)return;u(b);let k=ue(b);k&&(d("file").value=k,H(k))});let r=i=>{ce(i),l.step(i),c>=0&&o(U,l.top(c),1.15),D.hidden||o(D,e.SIGN.clone().setY(2.1)),l.draw()};if(ne(Z,"Building git from nothing.",.8,!0),location.hash==="#still"){window.oxField={frame:r,field:l,change:H},r(0);return}let g=0,p=0,T=!0,A=i=>{p=requestAnimationFrame(A);let m=i-g,b=Math.min(.05,m/1e3||0);g=i,r(b),l.pace(m)},x=()=>{cancelAnimationFrame(p),T&&!document.hidden&&(g=performance.now(),p=requestAnimationFrame(A))};new IntersectionObserver(([i])=>{T=i.isIntersecting,x()}).observe(y),document.addEventListener("visibilitychange",x)}de().catch(e=>{console.error(e),l=null,y.classList.add("bare"),C("The 3D field needs WebGL, which this browser has turned off.","Pick a file below to see what it rebuilds in git."),t=null});var v=e=>e.replace(/[&<>]/g,n=>({"&":"&amp;","<":"&lt;",">":"&gt;"})[n]),me=/^(\.(CONTENT_HASH|TRACK_RECIPES|CACHE|MKDIRS|POOL|NEEDS|CHECK_OUTPUTS|QUIET_OK)\b.*|dotenv .*|.*: \.(DEPFILE|TIMEOUT|RETRIES|POOL|CONFIRM|WORKDIR|MEMORY|NICE|LOCK|PASS_ENV|ON_FAIL|CACHE_KEY) = .*|##@ .*)$/gm,pe=e=>v(e).replace(me,'<span class="on">$&</span>').replace(/\$\((math|upper|reverse|seq|sha256|rglob|relpath|json|getenv|git-info|semver|find-program|now|shquote|splitby|joinwith) (?:[^()]|\([^()]*\))*\)/g,'<span class="on">$&</span>').replace(/(:.*?)(## .*)$/gm,'$1<span class="on">$2</span>'),P=d("list"),_=d("pane"),oe=matchMedia("(max-width: 900px)");function ae(e,n){for(let o of P.querySelectorAll("button"))o.setAttribute("aria-pressed",o===n);_.innerHTML=`<h3>${v(e.title)}</h3><p>${v(e.blurb)}</p><div class="code"><pre tabindex="0" aria-label="Makefile">${pe(e.make)}</pre><pre tabindex="0" aria-label="Output">${e.runs.map(([o,a])=>`<b>$ ${v(o)}</b>${a?`
<span class="o">${v(a)}</span>`:""}`).join(`

`)}</pre></div>`,ie(n)}var ie=e=>oe.matches?e.after(_):P.after(_),f,re;for(let e of N){if(f?.dataset.g!==e.group){f=Object.assign(document.createElement("details"),{name:"group",open:!f}),f.dataset.g=e.group;let o=N.filter(a=>a.group===e.group).length;f.innerHTML=`<summary>${v(e.group)} <span>${o}</span></summary>`,f.addEventListener("toggle",a=>{let s=a.currentTarget;s.open&&!s.querySelector("[aria-pressed=true]")&&s.querySelector("button").click()}),P.append(f)}let n=Object.assign(document.createElement("button"),{type:"button",textContent:e.title});n.addEventListener("click",()=>ae(e,n)),f.append(n),re??=n}ae(N[0],re);oe.addEventListener("change",()=>ie(P.querySelector("[aria-pressed=true]")));var $=d("ears");function he(){let e=$.clientWidth,n=3944,o=Math.min(2,devicePixelRatio),a=Math.max(4.2,Math.sqrt(e*(e<700?300:230)/n/2.1)),s=Math.floor(e/a),c=a*2.1,u=Math.ceil(n/s)*c+10;$.style.height=`${u}px`,$.width=e*o,$.height=u*o;let r=$.getContext("2d");r.scale(o,o),r.lineCap="round";let g=new Set([311,902,1377,1840,2215,2790,3204,3711]);for(let p=0;p<n;p++){let T=(p%s+.5)*a,A=(Math.floor(p/s)+1)*c+3,x=g.has(p),i=Math.sin(p*12.9898)*.12;r.save(),r.translate(T,A),r.rotate(x?1.25:i),r.strokeStyle=x?"#a3121d":"#4a0f17",r.lineWidth=x?1.6:.8,r.beginPath(),r.moveTo(0,0),r.lineTo(0,-c*.5),r.stroke(),r.lineWidth=x?a*.62:a*.4,r.beginPath(),r.moveTo(0,-c*.52),r.lineTo(0,-c*.74),r.stroke(),r.restore()}}new ResizeObserver(he).observe($.parentElement);for(let e of document.querySelectorAll(".cmd button"))e.addEventListener("click",async()=>{let n=e.previousElementSibling;try{await navigator.clipboard.writeText(n.textContent),e.textContent="Copied"}catch{getSelection().selectAllChildren(n),e.textContent="Press Ctrl+C"}setTimeout(()=>{e.textContent="Copy"},1800)});
