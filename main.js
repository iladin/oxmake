import{a as H,b as L,c as D,d as G,f as U,g as R,h as _,i as j,j as Y}from"./chunk-MUGNCO3Y.js";var I=[{id:"content-hash",title:"Content hashing",group:"Rebuild less",blurb:"A file only counts as changed when its bytes change. Checking out a branch and back rebuilds nothing, and a rebuild that produces the same output stops there.",make:`.CONTENT_HASH:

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
cc -o app main.o util.o`]]},{id:"mkdirs",title:"Output directories",group:"Control recipes",blurb:"Creates the directory each target lives in before running its recipe.",make:`.MKDIRS:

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
done  app3`]]},{id:"dotenv",title:".env files",group:"Write makefiles",blurb:"Loads KEY=VALUE lines and exports them to recipes. Variables already in your environment win.",make:`dotenv .env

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
d23af219e72da7013ac02985952f30123a3703abc0162638c0b03741b5bbf94e`]]},{id:"explain",title:"--explain",group:"Understand a build",blurb:"Says why each target would be rebuilt, and runs nothing.",make:`app: main.o util.o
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
Critical path: 462ms
     54ms  app
    304ms  slow.o
    105ms  gen.h
Slowest:
    304ms  slow.o
    105ms  gen.h
     85ms  b.o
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
worker.log`]]},{id:"compile-commands",title:"--compile-commands",group:"Connect your tools",blurb:"Writes compile_commands.json for clangd and clang-tidy without building.",make:`app: main.o util.o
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
oxmake: watch: build ok; watching 2 files`]]}];var d=e=>document.getElementById(e),z=matchMedia("(prefers-reduced-motion: reduce)").matches,$=d("stage"),m=d("field"),w=d("word"),W=d("tag"),A=d("sign"),y=d("form"),N=Array.from({length:L},(e,n)=>n),M=(e,n)=>`${e.toLocaleString("en")} ${n}${e===1?"":"s"}`,P=e=>e<950?`${Math.round(e/10)/100} s`:`${(e/1e3).toFixed(1)} s`,i=null,o=null,X=28,J=N;function E(e,n){d("read").textContent=e,n!==void 0&&(d("note").textContent=n)}function V(e,n,a){let s=+y.jobs.value,r=Y(e,s,J,X),u=Math.max(2.4,Math.min(15,e.length*.032+1.5));if(o={plan:r,jobs:s,clock:-a,rate:r.total/u,s:0,f:0,lead:n,todo:e},o.ends=[...r.tasks].sort((c,l)=>c.end-l.end),i?.setTeam(s),!i||z){for(let c of e)i?.finish(c,!0);Q()}}var B=()=>i?"Click any patch to edit the file behind it.":"Pick another file to compare.",oe=e=>e===1?"1 ox":`${e} oxen`;function Q(){let{plan:e,todo:n,jobs:a,lead:s}=o,r=n.reduce((u,c)=>u+D[c],0);E(`${s} ${M(n.length,"step")} ${s.startsWith("Building")?"built":"rebuilt"} in ${P(e.total)} with ${oe(a)}.`,a>1&&n.length>a?`One ox would need ${P(r)}. ${B()}`:B()),i?.rest(),o=null}function ae(e){if(!o||(o.clock+=e,o.clock<0))return;let n=o.clock*o.rate,{tasks:a}=o.plan;for(;o.s<a.length&&a[o.s].start<=n;){let s=a[o.s++];i.send(s.w,s.t)}for(;o.f<o.ends.length&&o.ends[o.f].end<=n;)i.finish(o.ends[o.f++].t);if(o.f===o.ends.length)return Q();d("read").textContent=`${o.lead} ${o.f} of ${M(o.todo.length,"step")} done, ${P(n)}.`}function q(e){if(U.get(e)===void 0||!R.includes(e)){E(`git has no source file called ${e||"that"}.`,"Start typing to pick one from the list, or click a patch in the field.");return}let a=o?o.todo.filter(f=>!o.ends.slice(0,o.f).some(p=>p.t===f)):[],s=y.how.value==="touch",r=y.by.value==="hash",u=s&&r?[]:j(e),c=[...new Set([...a,...u])].sort((f,p)=>f-p);if(o=null,i&&(i.sign.visible=!0,A.textContent=e,A.hidden=!1,i.rest()),!c.length){E(`You touched ${e}. Its contents are the same, so nothing is rebuilt.`,`make would redo ${M(j(e).length,"step")}. In your own makefile, add .CONTENT_HASH: to get this.`);return}i?.spoil(c,!0);let l=`You ${s?"touched":"edited"} ${e}.`;E(`${l} ${M(c.length,"step")} of ${L} ${c.length===1?"is":"are"} out of date.`,s?"Nothing in the file changed, but make only looks at the time. Switch to comparing contents to skip all of this.":u.length>L/2?"So many files include this one that most of the field has to be ploughed again.":"Everything else stays as it is."),V(c,l,z?0:1.7)}y.addEventListener("submit",e=>{e.preventDefault(),q(d("file").value.trim())});y.addEventListener("change",e=>{e.target.name==="jobs"&&!o&&i?.setTeam(+y.jobs.value)});d("file").addEventListener("focus",e=>e.target.select());d("files").append(...R.map(e=>Object.assign(document.createElement("option"),{value:e})));var ie=e=>{let n=G[e].map(a=>H[a]).filter(a=>R.includes(a));return n.find(a=>/\.c$/.test(a))??n[0]};async function le(){await document.fonts.load('900 96px "Hepta Slab"').catch(()=>{});let e=await import("./field-ZL3OOWYN.js"),n=innerWidth<720||matchMedia("(pointer: coarse)").matches;X=e.COLS,J=e.order,i=new e.Field(m,{low:n});let a=(t,h,g=1)=>{let b=i.project(h),C=t.offsetWidth;t.style.transform=`translate(${Math.round(Math.max(8,Math.min($.clientWidth-C-8,b.x-C/2)))}px,${Math.round(b.y-t.offsetHeight*g)}px)`},s=()=>{for(let C=0;C<25;C++)i.resize();let t=$.clientHeight,h=$.clientWidth;w.style.fontSize="100px",w.style.width="max-content";let g=document.querySelector(".intro").offsetTop+document.querySelector(".intro p").offsetTop+document.querySelector(".intro p").offsetHeight,b=Math.min(h*(h<720?.95:.86)/w.offsetWidth*100,t*.4,(t*i.horizon-g)/.56);w.style.fontSize=`${b}px`,w.style.transform=`translate(${(h-w.offsetWidth)/2}px, ${t*i.horizon-b*.8}px)`};new ResizeObserver(s).observe($),s();let r=null,u=-1,c=t=>{m.classList.toggle("hot",t>=0),i.hover=u=t,W.hidden=t<0,t>=0&&(W.textContent=`${H[t]}
${P(D[t])}, needs ${M(_(t),"file")}`)};m.addEventListener("pointerdown",t=>{r={x:t.clientX,a:i.azGoal,moved:!1}}),addEventListener("pointerup",()=>{r=null}),addEventListener("pointercancel",()=>{r=null}),m.addEventListener("pointermove",t=>{if(r&&Math.abs(t.clientX-r.x)>5&&(r.moved=m.moved=!0),r?.moved){i.azGoal=Math.max(-.62,Math.min(.62,r.a-(t.clientX-r.x)*.003)),c(-1);return}let h=m.getBoundingClientRect();c(i.pick(t.clientX-h.left,t.clientY-h.top))}),m.addEventListener("pointerleave",()=>c(-1)),m.addEventListener("click",t=>{if(m.moved){m.moved=!1;return}let h=m.getBoundingClientRect(),g=i.pick(t.clientX-h.left,t.clientY-h.top);if(g<0)return;c(g);let b=ie(g);b&&(d("file").value=b,q(b))});let l=t=>{ae(t),i.step(t),u>=0&&a(W,i.top(u),1.15),A.hidden||a(A,e.SIGN.clone().setY(2.1)),i.draw()};if(z)for(let t of N)i.finish(t,!0);else V(N,"Building git from nothing.",.8);if(location.hash==="#still"){window.oxField={frame:l,field:i,change:q},l(0);return}let f=0,p=0,T=!0,O=t=>{p=requestAnimationFrame(O);let h=t-f,g=Math.min(.05,h/1e3||0);f=t,l(g),i.pace(h)},k=()=>{cancelAnimationFrame(p),T&&!document.hidden&&(f=performance.now(),p=requestAnimationFrame(O))};new IntersectionObserver(([t])=>{T=t.isIntersecting,k()}).observe($),document.addEventListener("visibilitychange",k)}le().catch(e=>{console.error(e),i=null,$.classList.add("bare"),E("The 3D field needs WebGL, which this browser has turned off.","Pick a file below to see what it rebuilds in git."),o=null});var S=e=>e.replace(/[&<>]/g,n=>({"&":"&amp;","<":"&lt;",">":"&gt;"})[n]),se=/^(\.(CONTENT_HASH|TRACK_RECIPES|CACHE|MKDIRS|POOL)\b.*|dotenv .*|.*: \.(DEPFILE|TIMEOUT|RETRIES|POOL) = .*|##@ .*)$/gm,re=e=>S(e).replace(se,'<span class="on">$&</span>').replace(/\$\((math|upper|reverse|seq|sha256) [^)]*\)/g,'<span class="on">$&</span>').replace(/(:.*?)(## .*)$/gm,'$1<span class="on">$2</span>'),v=d("list"),F=d("pane"),Z=matchMedia("(max-width: 900px)");function ee(e,n){for(let a of v.querySelectorAll("button"))a.setAttribute("aria-pressed",a===n);F.innerHTML=`<h3>${S(e.title)}</h3><p>${S(e.blurb)}</p><div class="code"><pre tabindex="0" aria-label="Makefile">${re(e.make)}</pre><pre tabindex="0" aria-label="Output">${e.runs.map(([a,s])=>`<b>$ ${S(a)}</b>${s?`
<span class="o">${S(s)}</span>`:""}`).join(`

`)}</pre></div>`,te(n)}var te=e=>Z.matches?e.after(F):v.after(F),K;for(let e of I){e.group!==K&&v.append(Object.assign(document.createElement("h3"),{textContent:K=e.group}));let n=Object.assign(document.createElement("button"),{type:"button",textContent:e.title});n.addEventListener("click",()=>ee(e,n)),v.append(n)}ee(I[0],v.querySelector("button"));Z.addEventListener("change",()=>te(v.querySelector("[aria-pressed=true]")));var x=d("ears");function ce(){let e=x.clientWidth,n=3944,a=Math.min(2,devicePixelRatio),s=Math.max(4.2,Math.sqrt(e*(e<700?300:230)/n/2.1)),r=Math.floor(e/s),u=s*2.1,c=Math.ceil(n/r)*u+10;x.style.height=`${c}px`,x.width=e*a,x.height=c*a;let l=x.getContext("2d");l.scale(a,a),l.lineCap="round";let f=new Set([311,902,1377,1840,2215,2790,3204,3711]);for(let p=0;p<n;p++){let T=(p%r+.5)*s,O=(Math.floor(p/r)+1)*u+3,k=f.has(p),t=Math.sin(p*12.9898)*.12;l.save(),l.translate(T,O),l.rotate(k?1.25:t),l.strokeStyle=k?"#a3121d":"#4a0f17",l.lineWidth=k?1.6:.8,l.beginPath(),l.moveTo(0,0),l.lineTo(0,-u*.5),l.stroke(),l.lineWidth=k?s*.62:s*.4,l.beginPath(),l.moveTo(0,-u*.52),l.lineTo(0,-u*.74),l.stroke(),l.restore()}}new ResizeObserver(ce).observe(x.parentElement);d("copy").addEventListener("click",async e=>{try{await navigator.clipboard.writeText(d("cmd").textContent),e.target.textContent="Copied"}catch{getSelection().selectAllChildren(d("cmd")),e.target.textContent="Press Ctrl+C"}setTimeout(()=>{e.target.textContent="Copy"},1800)});
