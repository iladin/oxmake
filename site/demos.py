# Runs every example on the site for real and records what it printed: python3 demos.py
import subprocess,tempfile,os,json,re
HERE=os.path.dirname(os.path.abspath(__file__));OX=os.path.abspath(HERE+'/../target/release')
D=[]
def demo(id,title,group,blurb,files,steps):
    d=tempfile.mkdtemp(prefix='demo');home=tempfile.mkdtemp()
    for n,c in files.items():
        os.makedirs(os.path.dirname(f'{d}/{n}') or d,exist_ok=True);open(f'{d}/{n}','w').write(c)
    env={**os.environ,'PATH':OX+':'+os.environ['PATH'],'HOME':home,'XDG_CACHE_HOME':home}
    for k in('MAKEFLAGS','MAKELEVEL'):env.pop(k,None)
    out=[]
    for s in steps:
        hide=s.startswith('@');s=s.lstrip('@')
        r=subprocess.run(['bash','-c',s],cwd=d,env=env,stdout=subprocess.PIPE,stderr=subprocess.STDOUT,text=True)
        o=r.stdout.replace(d,'/src').rstrip()
        if not hide: out.append([s,o])
    D.append(dict(id=id,title=title,group=group,blurb=blurb,make=files['Makefile'].rstrip(),runs=out))
C={'main.c':'#include "util.h"\nint main(void){return util();}\n','util.c':'#include "util.h"\nint util(void){return 0;}\n','util.h':'int util(void);\n'}
G=['Rebuild less','Control recipes','Write makefiles','Understand a build','Connect your tools']
TT,SC='Time travel and AI','Schedule work'
demo('content-hash','Content hashing',G[0],'A file only counts as changed when its bytes change. Checking out a branch and back rebuilds nothing, and a rebuild that produces the same output stops there.',
 {**C,'Makefile':'.CONTENT_HASH:\n\napp: main.o util.o\n\tcc -o $@ $^\n%.o: %.c util.h\n\tcc -c -o $@ $<\n'},
 ['oxmake','sleep 0.02; touch main.c && oxmake','echo "/* note */" >> main.c && oxmake'])
D[-1]['runs'][1][0]='touch main.c && oxmake'
demo('track-recipes','Recipe tracking',G[0],'Make ignores a changed flag until you run make clean. With this on, a target rebuilds when its own command changes.',
 {**C,'Makefile':'.TRACK_RECIPES:\n\napp: main.o util.o\n\tcc -o $@ $^\n%.o: %.c\n\tcc $(CFLAGS) -c -o $@ $<\n'},
 ['oxmake','oxmake','oxmake CFLAGS=-O2'])
demo('cache','Build cache',G[0],'Outputs already built from the same inputs and command come back from disk. The key does not include the compiler version, so clear the cache when you upgrade.',
 {**C,'Makefile':'.CACHE: %.o\n\napp: main.o util.o\n\tcc -o $@ $^\n%.o: %.c util.h\n\tcc -c -o $@ $<\nclean:\n\trm -f app *.o\n'},
 ['oxmake','oxmake clean','oxmake'])
demo('depfile','Header dependencies',G[0],'Reads the dependency files your compiler writes. No include line, no sed, and deleting a header causes a rebuild instead of an error.',
 {**C,'Makefile':'app: main.o util.o\n\tcc -o $@ $^\n\n%.o: .DEPFILE = $*.d\n%.o: %.c\n\tcc -MMD -c -o $@ $<\n'},
 ['oxmake','sleep 0.02; echo "int extra(void);" >> util.h && oxmake'])
D[-1]['runs'][1][0]='echo "int extra(void);" >> util.h && oxmake'
demo('mkdirs','Output directories',G[1],'Creates the directory each target lives in before running its recipe.',
 {'Makefile':'.MKDIRS:\n\nbuild/docs/en/index.txt:\n\techo hello > $@\n'},['oxmake','find build'])
demo('timeout','Timeouts',G[1],'Stops a stuck recipe, and everything it started, after a time you set.',
 {'Makefile':'test: .TIMEOUT = 1s\ntest:\n\tsleep 600\n'},['oxmake'])
demo('retries','Retries',G[1],'Runs a flaky line again, waiting a little longer each time.',
 {'Makefile':'fetch: .RETRIES = 2\nfetch:\n\t@./flaky-download\n','flaky-download':'#!/bin/sh\necho x >> .tries\n[ $(wc -l < .tries) -ge 3 ] && echo "downloaded" || { echo "connection reset"; exit 1; }\n'},['@chmod +x flaky-download','oxmake'])
demo('pool','Job pools',G[1],'Caps how many jobs of one kind run at once, so eight links do not run you out of memory while compiles stay parallel.',
 {'Makefile':'.POOL.link = 1\n\nall: app1 app2 app3\napp%: .POOL = link\napp%:\n\t@echo "start $@"; sleep 0.1; echo "done  $@"\n'},['oxmake -j8'])
demo('dotenv','.env files',G[2],'Loads KEY=VALUE lines and exports them to recipes. Variables already in your environment win.',
 {'Makefile':'dotenv .env\n\ndeploy:\n\t@echo "deploying to $(HOST):$(PORT)"\n','.env':'HOST=staging.internal\nPORT=8080\n'},['cat .env','oxmake','PORT=9000 oxmake'])
demo('functions','Functions',G[2],'Arithmetic, text and hashing without starting a shell: math, upper, lower, reverse, uniq, seq, sha256 and hashfile.',
 {'Makefile':'SHARDS := $(seq 1,4)\n\nall:\n\t@echo "$(math 2**10 + 1)"\n\t@echo "$(upper release) $(reverse a b c)"\n\t@echo "$(SHARDS:%=shard-%)"\n\t@echo "$(sha256 oxmake)"\n'},['oxmake'])
demo('explain','--explain',G[3],'Says why each target would be rebuilt, and runs nothing.',
 {**C,'Makefile':'app: main.o util.o\n\tcc -o $@ $^\n%.o: %.c util.h\n\tcc -c -o $@ $<\n'},['@oxmake; sleep 0.02; touch util.c','touch util.c','oxmake --explain'])
demo('graph','--graph',G[3],'Prints the dependency graph as text, DOT, Mermaid or JSON. The field at the top of this page is drawn from the JSON.',
 {**C,'Makefile':'app: main.o util.o\n\tcc -o $@ $^\n%.o: %.c util.h\n\tcc -c -o $@ $<\n'},['oxmake --graph','oxmake --graph=mermaid'])
demo('list','--list',G[3],'Turns comments in your makefile into a help screen.',
 {'Makefile':'##@ Develop\nbuild: ## Compile everything\n\t@true\ntest: build ## Run the tests\n\t@true\n\n##@ Ship\nrelease: test ## Tag and upload\n\t@true\n'},['oxmake --list'])
demo('profile','--profile',G[3],'Shows the critical path and the slowest targets, and writes a trace you can open in Perfetto.',
 {'Makefile':'app: a.o b.o slow.o\n\t@sleep 0.05; touch $@\na.o b.o:\n\t@sleep 0.08; touch $@\nslow.o: gen.h\n\t@sleep 0.3; touch $@\ngen.h:\n\t@sleep 0.1; touch $@\n'},['oxmake -j4 --profile'])
demo('progress','--progress',G[3],'Counts targets as they build.',
 {**C,'Makefile':'app: main.o util.o\n\t@cc -o $@ $^\n%.o: %.c util.h\n\t@cc -c -o $@ $<\n'},['oxmake --progress'])
demo('log-dir','--log-dir',G[3],'Writes one log per target and lists what failed at the end, so the error is not 4,000 lines up.',
 {'Makefile':'all: api web worker\napi web:\n\t@echo "building $@"\nworker:\n\t@echo "building $@"; echo "worker.c:12: undefined symbol"; exit 1\n'},['oxmake -k --log-dir=logs','ls logs'])
demo('compile-commands','--compile-commands',G[4],'Writes compile_commands.json for clangd and clang-tidy without building.',
 {**C,'Makefile':'app: main.o util.o\n\tcc -o $@ $^\n%.o: %.c util.h\n\tcc -O2 -c -o $@ $<\n'},['oxmake --compile-commands','head -c 210 compile_commands.json'])
demo('affected','--affected',G[4],'Lists the targets that depend on the files you name. Give it a git diff to build only what a pull request touches.',
 {'Makefile':'all: api web\napi: api.c common.h ; @touch $@\nweb: web.c common.h ; @touch $@\n','api.c':'','web.c':'','common.h':''},['oxmake --affected=web.c','echo common.h | oxmake --affected=-'])
demo('lint','--lint',G[4],'Finds undefined variables, missing .PHONY lines, dependency cycles and a cd that does not carry over to the next line.',
 {'Makefile':'all: clean app\napp: main.o\n\tcc $(LDFLGS) -o $@ $^\nclean:\n\tcd build\n\trm -f *.o\n','main.c':'int main(void){return 0;}\n'},['oxmake --lint'])
demo('watch','--watch',G[4],'Stays running and rebuilds when a source file changes.',
 {'Makefile':'page.html: page.md\n\t(echo "<main>"; cat $<) > $@\n','page.md':'hello\n'},['timeout 2 oxmake --watch & sleep 0.9; echo "more" >> page.md; wait'])
D[-1]['runs'][0][0]='oxmake --watch'

A={**C,'Makefile':'app: main.o util.o\n\tcc -o $@ $^\n%.o: %.c util.h\n\tcc -c -o $@ $<\n'}
def fn(id,title,blurb,mk,extra={},steps=['oxmake']): demo(id,title,G[2],blurb,{'Makefile':mk,**extra},steps)
demo('rewind','--record and --rewind',TT,'Records a build, then lets you step through it in either direction. Print a variable as it was, read a file before it was overwritten, or jump back to whatever last touched it.',
 {'Makefile':'MODE = debug\nMODE = release\n\napp: config.txt\n\tgrep -q debug $< && cp $< $@\nconfig.txt:\n\techo "mode=$(MODE)" > $@\n'},
 ['oxmake --record',"printf 'last config.txt\\ncat config.txt\\nprint MODE\\nlast MODE\\nback\\nprint MODE\\n' | oxmake --rewind"])
D[-1]['runs'][1][0]='oxmake --rewind'
demo('mcp','--mcp',TT,'Serves the makefile to AI tools over the Model Context Protocol. A model can list targets, ask why something is stale, build, and rewind a failed build. Use --mcp=readonly to leave out building.',
 {'Makefile':'test: app ## Run the tests\n\t./app --test\napp: main.c ## Compile\n\tcc -o $@ $<\n','main.c':''},
 ["""echo '{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"explain","arguments":{"goals":["test"]},"_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28"}}}' | oxmake --mcp | python3 -c 'import json,sys; print(json.load(sys.stdin)["result"]["content"][0]["text"])'"""])
D[-1]['runs'][0][0]='tools/call explain {"goals": ["test"]}'
demo('diagnose','--diagnose',TT,'When a build fails, writes up what matters and pipes it to the command you choose, such as a model on your command line: the error, the source lines it names, and what changed since the last build that worked. Secret-looking values are blanked.',
 {'Makefile':'main.o: main.c\n\t@cc -c -o $@ $<\n','main.c':'int main(void) {\n    int code = 0;\n    return code;\n}\n'},
 ['@oxmake --diagnose; sed -i "s/int code = 0;/int code = 0/" main.c',"oxmake --diagnose='head -50'"])
demo('changed','--changed',G[0],'Asks git what you touched and builds only the targets that depend on it. In CI, compare with the branch you will merge into.',
 {'Makefile':'all: api web\napi: api.c ; @echo "building api"\nweb: web.c ; @echo "building web"\n','api.c':'','web.c':''},
 ['@git init -q; git add .; git -c user.name=x -c user.email=x@x commit -qm x','echo "// fix" >> web.c','oxmake --changed'])
demo('only','--only',G[0],'Runs one recipe and trusts that everything it needs is already there.',A,['@oxmake; touch util.h','oxmake --only app'])
demo('cache-key','Cache keys',G[0],'Adds anything you like to the cache key. Put the compiler version in, and an upgrade never reuses old objects.',
 {**C,'Makefile':'.CACHE: %.o\n%.o: .CACHE_KEY = $(CC_VERSION)\n\nmain.o: main.c util.h\n\tcc -c -o $@ $<\n'},['oxmake CC_VERSION=14','rm main.o; oxmake CC_VERSION=15','rm main.o; oxmake CC_VERSION=14'])
demo('cache-upkeep','Cache upkeep',G[0],'Shows how big the build cache is, and trims what has not been used lately or anything over a size.',
 {**C,'Makefile':'.CACHE: %.o\nall: main.o util.o\n%.o: %.c util.h\n\t@cc -c -o $@ $<\n'},['@oxmake','oxmake --cache-stats | sed "s,^/[^:]*,~/.cache/oxmake,"','oxmake --cache-prune=30d'])
D[-1]['runs'][0][0]='oxmake --cache-stats'
R=lambda id,t,b,mk,steps=['oxmake'],extra={}:demo(id,t,G[1],b,{'Makefile':mk,**extra},steps)
R('confirm','Confirmation','Asks before a recipe that is hard to undo. Without a terminal it refuses, unless you pass --yes.','deploy: .CONFIRM = Deploy to production?\ndeploy:\n\t@echo "deployed"\n',['oxmake deploy < /dev/null','oxmake deploy --yes'])
R('workdir','Working directory','Runs the whole recipe somewhere else, with no cd on every line.','docs: .WORKDIR = manual\ndocs:\n\t@pwd\n\t@ls\n',extra={'manual/intro.md':''})
R('memory','Memory limits','Caps how much memory each process may use, so a runaway job fails instead of taking the machine down.','link: .MEMORY = 200M\nlink:\n\t@head -c 900M /dev/zero | tail -c 800M > big.bin\n')
R('nice','Priority','Runs a heavy recipe at a lower priority, so your machine stays usable.','render: .NICE = 15\nrender:\n\t@echo "niceness $$(nice)"\n')
R('lock','Locks','Lets one recipe at a time use something shared, even when two builds run in different terminals.','flash: .LOCK = usb-programmer\nflash:\n\t@echo "start $(N)"; sleep 0.2; echo "done  $(N)"\n',['oxmake N=1 & sleep 0.05; oxmake N=2; wait'])
R('pass-env','Clean environment','Hides everything the recipe would have inherited from your shell, except what you list.','build: .PASS_ENV = PATH HOME\nbuild:\n\t@echo "EDITOR is [$$EDITOR]"\n',['EDITOR=vim oxmake'])
R('on-fail','Failure hooks','Runs a command after a recipe fails, for collecting logs or cleaning up.','test: .ON_FAIL = tail -1 test.log\ntest:\n\t@echo "case 7: expected 3, got 4" > test.log; exit 1\n')
R('check-outputs','Output checks','Fails a recipe that says it worked but never made its target.','.CHECK_OUTPUTS:\n\nreport.txt:\n\t@echo "done" > reprot.txt\n')
R('quiet-ok','Quiet success','Shows what a recipe printed only when it fails.','.QUIET_OK:\n\nall: a b\na:\n\t@echo "200 lines nobody reads"\nb:\n\t@echo "the line you need"; exit 1\n')
R('needs','Tool checks','Names every missing or outdated tool before any work starts, not one per attempt.','.NEEDS: sh git>=99 protoc-gen-nothing\n\nall:\n\t@echo building\n')
fn('rglob','Recursive wildcard','Finds files at any depth, in a stable order.','SRC := $(rglob src/**/*.c)\n\nall:\n\t@echo "$(SRC)"\n',{'src/main.c':'','src/net/tcp.c':'','src/net/udp/send.c':''})
fn('relpath','Relative paths','Gives one path as seen from another directory.','all:\n\t@echo "$(relpath src/main.c,build/obj)"\n')
fn('json','JSON values','Reads a value out of a JSON file.','VERSION := $(json package.json,version)\n\nall:\n\t@echo "$(VERSION) needs $(json package.json,dependencies)"\n',{'package.json':'{"version": "2.1.0", "dependencies": {"react": "19", "vite": "7"}}\n'})
fn('getenv','Environment lookup','Reads the real environment, with a default, whatever the makefile has set.','all:\n\t@echo "region $(getenv REGION,us-west-2)"\n',steps=['oxmake','REGION=eu-north-1 oxmake'])
fn('git-info','Git facts','The commit, branch, tag, or whether there are uncommitted changes. Asks git once.','all:\n\t@echo "$(git-info branch) $(git-info tag) $(or $(git-info dirty),clean)"\n',steps=['@git init -qb main; git add .; git -c user.name=x -c user.email=x@x commit -qm x; git tag v1.4','oxmake'])
fn('semver','Version comparison','Knows that 1.10 is newer than 1.9 and that a release candidate comes before its release.','V = 1.10.0\n\nall:\n\t@echo "$(if $(semver $(V) >= 1.9),new enough,too old)"\n',steps=['oxmake','oxmake V=1.9.0-rc1'])
fn('find-program','Finding tools','Gives the first program on the list that is installed.','CC := $(find-program tcc-nope gcc cc)\n\nall:\n\t@echo "$(CC)"\n')
fn('now','Dates','Formats the time in UTC, and respects SOURCE_DATE_EPOCH so builds can be reproduced.','all:\n\t@echo "built $(now %Y-%m-%d)"\n',steps=['SOURCE_DATE_EPOCH=1700000000 oxmake'])
fn('shquote','Shell quoting','Makes any text safe to pass to a command.','MSG = it\'s "50%" off\n\nall:\n\t@echo $(shquote $(MSG))\n')
fn('splitby','Split and join','Splits on any separator, and joins with one.','P = /usr/bin:/bin\n\nall:\n\t@echo "$(splitby :,$(P))"\n\t@echo "$(joinwith +,a b c)"\n')
fn('rc','Project defaults','Keeps a project\'s usual options in .oxmakerc. Anything on the command line still wins.','all:\n\t@echo "running with $(filter -j%,$(MAKEFLAGS))"\n',{'.oxmakerc':'-j8 --summary\n'},['cat .oxmakerc','oxmake','oxmake -j2'])
demo('init','--init',G[2],'Writes a starter makefile for a C, C++, Rust, Go, Node or Python project.',{'main.c':'int main(void){return 0;}\n','Makefile':''},['@rm Makefile','oxmake --init','oxmake --list'])
D[-1]['make']='# There is no makefile yet.\n# --init writes one.'
S=lambda id,t,b,mk,steps:demo(id,t,SC,b,{'Makefile':mk},steps)
S('jauto','-jauto','Uses one job for each processor you are allowed to use, containers included.','all:\n\t@echo "$(filter -j%,$(MAKEFLAGS))"\n',['oxmake -jauto'])
S('slow-first','--slow-first','Remembers how long things took and starts the longest chains first, so the slow one is not left until last.','all: a b c d slow\na b c d:\n\t@sleep 0.2\nslow:\n\t@sleep 0.8\n',['oxmake -j2 --slow-first --summary','oxmake -j2 --slow-first --summary'])
S('fail-fast','--fail-fast','Stops everything that is running as soon as one recipe fails.','all: long broken\nlong:\n\t@sleep 60\nbroken:\n\t@sleep 0.1; exit 1\n',['oxmake -j2 --fail-fast --summary'])
S('deadline','--deadline','Gives the whole build a time limit.','all: one two\none:\n\t@sleep 0.1\ntwo: one\n\t@sleep 60\n',['oxmake --deadline=1s'])
S('max-mem','--max-mem','Holds back new jobs while memory is nearly full. The limit here is 1%, to show it working.','all: a b\na b:\n\t@echo "start $@"; sleep 0.1; echo "done  $@"\n',['oxmake -j2 --max-mem=85','oxmake -j2 --max-mem=1'])
def look(id,t,b,files,steps): demo(id,t,G[3],b,files,steps)
look('explain-json','--explain=json','The same reasons, for a program to read.',A,['oxmake --explain=json'])
look('why','--why','Shows how your goal comes to need a file.',A,['oxmake --why=util.h'])
look('tree','--tree','Prints what a target needs, as a tree.',A,['oxmake --tree'])
look('vars','--vars','Lists variables and where each one was set.',{'Makefile':'CFLAGS = -O2\nSRC := main.c util.c\nall:\n'},['oxmake --vars CFLAGS=-O0'])
look('trace-var','--trace-var','Reports every assignment to a variable, including the ones that lose.',{'Makefile':'CFLAGS = -O2\nCFLAGS += -Wall\ntest: CFLAGS = -O0\ntest: ; @:\n'},['oxmake --trace-var=CFLAGS','oxmake --trace-var=CFLAGS CFLAGS=-g'])
look('expand','--expand','Shows what an expression turns into, without adding a debug target.',{'Makefile':'SRC := main.c util.c\nall:\n'},["oxmake --expand='$(SRC:%.c=build/%.o)'"])
look('stats','--stats','Sums up the size and shape of a build.',A,['oxmake --stats'])
look('html','--html','Writes the build as a web page, with a timeline and each target\'s output.',A,['oxmake -j2 --html > /dev/null; ls *.html'])
look('prefix-output','--prefix-output','Starts each line of output with the target it came from.',{'Makefile':'all: api web\napi web:\n\t@echo "compiling"; echo "linking"\n'},['oxmake -j2 --prefix-output'])
look('summary','--summary','Ends with one line that says how it went.',A,['@oxmake; touch util.c','oxmake --summary'])
look('hint','Spelling hints','Suggests the closest target when you mistype one in a terminal.',{'Makefile':'build:\n\t@true\ntest:\n\t@true\n'},['OXMAKE_HINTS=1 oxmake biuld'])
D[-1]['runs'][0][0]='oxmake biuld'
def tool(id,t,b,files,steps): demo(id,t,G[4],b,files,steps)
BAD={'Makefile':'all: good bad\ngood:\n\t@echo fine\nbad:\n\t@echo "app.c:12:5: error: unknown type"; exit 1\n'}
tool('junit','--junit','Writes JUnit XML, which most CI systems can show.',BAD,['oxmake -k --junit=r.xml > /dev/null 2>&1; cat r.xml'])
tool('events','--events','Writes one JSON object as each target finishes, for dashboards and scripts.',BAD,['oxmake -k --events=e.log > /dev/null 2>&1; cat e.log'])
tool('github','--github','Marks compiler errors on the lines of a GitHub pull request.',BAD,['oxmake bad --github'])
tool('notify','--notify','Tells you when a long build is done, with a desktop note or a command of yours.',{'Makefile':'all:\n\t@sleep 0.2\n'},["oxmake --notify='echo \"build $OXMAKE_STATUS after ${OXMAKE_SECONDS}s\"'"])
tool('completions','--completions','Completes target names and options in bash, zsh and fish.',{'Makefile':'build:\nbundle:\ntest:\n'},['oxmake --completions=fish | head -4'])
tool('bench','--bench','Times several full builds and sums them up.',{'Makefile':'all:\n\t@sleep 0.1\n'},['oxmake --bench=3'])
tool('repro-check','--repro-check','Builds twice and names every output that came out different.',{'Makefile':'all: data.txt stamp.txt\ndata.txt:\n\t@echo hello > $@\nstamp.txt:\n\t@date +%N > $@\n'},['oxmake --repro-check'])
tool('clean','--clean','Deletes what the makefile makes, with no clean target to maintain. It never touches sources, files git tracks, or anything outside the directory.',A,['@oxmake','oxmake --clean -n','oxmake --clean'])
order=[TT,G[0],G[1],SC,G[2],G[3],G[4]]
D.sort(key=lambda d:order.index(d['group']))
json.dump(D,open(HERE+'/src/demos.json','w'),indent=1,ensure_ascii=False)
import sys
for x in D:
    if '-v' in sys.argv or x['id'] in sys.argv:
        print('#####',x['title'])
        for c,o in x['runs']:print('$',c);print(o[:1500])
print(len(D),'demos')
