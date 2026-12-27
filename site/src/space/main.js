import { farm, seconds, galaxy, MAKEFILE } from './farm.js';
import { read } from './graph.js';

// old links into the first version of this page still work
if (/^#(features|install|compatibility)$/.test(location.hash)) location.replace(`field/${location.hash}`);

const $ = id => document.getElementById(id);
const calm = matchMedia('(prefers-reduced-motion: reduce)').matches;
const canvas = $('space'), labels = $('labels'), stage = $('stage'), out = $('out'), tools = $('tools'), text = $('text');
const el = (tag, props = {}, ...kids) => { const e = Object.assign(document.createElement(tag), props); e.append(...kids); return e; };
const plural = (n, w) => `${n.toLocaleString('en')} ${w}${n === 1 ? '' : 's'}`;
const list = a => a.length < 2 ? a.join('') : `${a.slice(0, -1).join(', ')} and ${a[a.length - 1]}`;
const some = (a, k = 5) => a.length > k ? `${a.slice(0, k - 1).join(', ')} and ${a.length - k + 1} more` : list(a);

let space = null, g = farm, tags = [], timers = [], build = null, lesson = null, hover = -1, marks = new Map();
const id = n => g.index.get(n), nm = i => g.names[i], made = () => g.names.map((_, i) => i).filter(i => g.made[i]);
const cost = i => seconds[nm(i)] ?? 1;

// ---- drawing states: everything the lessons show goes through these ----
const NEAR = '#ffc94d', HOPS = ['#ffc94d', '#f3e3c8', '#a9cfe4', '#6f9cc4', '#5b78b4'], BASE = '#9c7378', RED = '#ff5a44';
const hue = h => HOPS[Math.min(h, HOPS.length) - 1];
const state = [];
function set(i, s, delay = 0) {
  state[i] = { ...state[i], ...s }; space?.node(i, s, delay);
  const t = tags[i]; if (!t) return;
  const put = () => { const v = state[i]; t.className = ['tag', v.built ? '' : 'ghost', v.stale ? 'stale' : '', v.dim ? 'dim' : '', v.hot ? 'hot' : ''].filter(Boolean).join(' '); };
  if (delay && !calm) later(put, delay); else put();
}
function mark(i, t) { const e = tags[i]?.lastChild; if (e) { e.textContent = t ?? ''; e.hidden = !t; } }
// delays run on the scene's clock, so they pause with it
const later = (f, s) => space ? timers.push({ f, s }) : void timers.push({ id: setTimeout(f, s * 1000) });
function show(graph, opt = {}) {
  g = graph; state.length = 0; for (let i = 0; i < g.n; i++) state[i] = { built: true, stale: false, dim: false, hot: false };
  space?.setGraph(g, opt);
  labels.replaceChildren(); marks.clear();
  const small = g.n <= 60; stage.classList.toggle('many', !small);
  tags = g.names.map((n, i) => {
    if (!small) return null;
    const b = el('button', { type: 'button', className: 'tag' }, el('span', { textContent: n }), el('em', { hidden: true }));
    b.addEventListener('click', () => tap(i)); b.addEventListener('pointerenter', () => point(i)); b.addEventListener('pointerleave', () => point(-1)); b.addEventListener('focus', () => point(i)); b.addEventListener('blur', () => point(-1));
    return b;
  });
  if (small) labels.append(...tags.map((t, i) => [g.level[i], t]).sort((a, b) => a[0] - b[0]).map(x => x[1]));
}
function plain(alpha = space?.big ? .05 : .6) {
  for (let i = 0; i < g.n; i++) { set(i, { built: true, stale: false, dim: false, hot: false }); mark(i); }
  g.edges.forEach((_, k) => space?.edge(k, BASE, alpha)); space?.select(-1);
}
/** Light up what `i` needs (or what needs `i`), out to `far` steps. Returns the files found, by step. */
function trace(i, up, far = Infinity, { wave = true, keep = false } = {}) {
  const hop = up ? g.up(i) : g.down(i), by = [];
  for (let j = 0; j < g.n; j++) {
    const h = hop.get(j), on = h !== undefined && h <= far;
    if (on && h) (by[h - 1] ??= []).push(j);
    set(j, { dim: !on, hot: j === i, ...(keep ? {} : { stale: false, built: true }) }, wave && on ? h * .32 : 0);
    mark(j, on && h ? (h === 1 ? 'direct' : `${h} steps`) : '');
  }
  g.edges.forEach(([d, t], k) => {
    const [a, b] = up ? [d, t] : [t, d], h = hop.get(a), h2 = hop.get(b), on = h !== undefined && h2 !== undefined && h < far && h2 <= far;
    space?.edge(k, on ? hue(h + 1) : BASE, on ? (space.big ? (h ? .16 : Math.max(.16, Math.min(.8, 30 / g.edges.length * 60 / Math.max(1, (up ? g.users : g.needs)[i].length) * 4))) : .95) : space.big ? .008 : .07, wave && on ? h * .32 + .1 : 0);
  });
  space?.select(i);
  return by;
}
function stop() { timers.forEach(t => clearTimeout(t.id)); timers = []; build = null; }
function tell(html, code) { out.replaceChildren(el('p', { innerHTML: html })); if (code) out.append(el('pre', { textContent: code })); }
const f = i => `<b>${esc(nm(i))}</b>`, esc = s => s.replace(/[&<>"]/g, c => `&#${c.charCodeAt(0)};`);
const button = (label, run, cls = '') => { const b = el('button', { type: 'button', textContent: label, className: cls }); b.addEventListener('click', run); return b; };
function choose(legend, opts, value, run) {
  const s = el('fieldset', {}, el('legend', { textContent: legend })), box = el('div', { className: 'seg' });
  for (const [v, l] of opts) { const r = el('input', { type: 'radio', name: legend, value: v, checked: v === value }); r.addEventListener('change', () => run(v)); box.append(el('label', {}, r, el('span', { textContent: l }))); }
  s.append(box); return s;
}
function tap(i) { if (i >= 0) lesson.tap?.(i); }
function point(i) { hover = i; }

/** Play a build. `each` hears about every start; `end` gets the plan. */
function play(todo, jobs, { speed = 1.15, graph = g, end, wrong } = {}) {
  const plan = graph.schedule(todo, jobs, cost);
  space?.rest(jobs);
  if (!space || calm) { for (const t of plan.tasks) set(t.t, { built: true, stale: false }); return end?.(plan); }
  build = { plan, clock: -.5, speed, s: 0, done: new Set(), end, wrong };
}
function tick(dt) {
  const due = timers.filter(t => (t.s -= dt) <= 0); if (due.length) { timers = timers.filter(t => t.s > 0); due.forEach(t => t.f()); }
  if (!build) return;
  build.clock += dt; const now = build.clock * build.speed, { tasks, total } = build.plan;
  while (build.s < tasks.length && tasks[build.s].start <= now) { const t = tasks[build.s++]; space.work(t.w, t.t, Math.min(.8, cost(t.t) * .7)); mark(t.t, 'building'); }
  for (const t of tasks) if (t.end <= now && !build.done.has(t)) {
    build.done.add(t); set(t.t, { built: true, stale: false }); mark(t.t, build.wrong?.has(t.t) ? 'wrong' : 'done');
    if (!tasks.some(x => x.w === t.w && x.start >= t.end)) space.team[t.w].busy = false;
  }
  const c = $('clock'); if (c) c.textContent = `${Math.max(0, Math.min(total, now)).toFixed(1)} s`;
  if (now >= total) { const e = build.end, p = build.plan; build = null; e?.(p); }
}

// ---- the lessons ----
let far = 99, up = false, jobs = 1, picked = -1;
const LESSONS = [
  { id: 'start', name: 'Everything needs something first',
    html: `<p>This is a small program called <b>oxcart</b>, drawn as a solar system. The rocks are files a person wrote. The planets are files the build makes. The star is the finished program.</p>
      <p>Light runs from each file to the files that need it. To build the star, the build tool starts at the rocks and follows the light.</p>`,
    enter() { show(farm); plain(); space?.rest(1); tell('Click any world to see what goes into it.'); },
    tap(i) {
      const by = trace(i, false, 1), n = by[0] ?? [];
      tell(n.length ? `${f(i)} is made from ${list(n.map(f))}.` : `${f(i)} needs nothing. Somebody wrote it, so it’s always ready.`);
    } },
  { id: 'transitive', name: 'Direct and transitive dependencies',
    html: `<p>A makefile only lists what each file needs <em>directly</em>. The rule for <b>oxcart</b> names two files. But those need files too, and so do those.</p>
      <p>A file you only reach through another file is a <strong>transitive dependency</strong>. Nobody wrote it next to your name, and you still can’t do without it.</p>`,
    enter() {
      show(farm); space?.rest(1); picked = id('oxcart'); far = 1;
      tools.append(choose('Follow the light back', [[1, '1 step'], [2, '2'], [3, '3'], [99, 'All the way']], far, v => { far = v; this.tap(picked); }));
      this.tap(picked);
    },
    tap(i) {
      picked = i; const by = trace(i, false, far), all = g.down(i).size - 1, direct = g.needs[i].length;
      if (!all) return tell(`${f(i)} needs nothing at all. Try one of the planets.`);
      const seen = by.flat().length;
      tell(seen < all ? `${f(i)} names ${plural(direct, 'file')} directly. You can see ${seen} of the ${all} it depends on. Go back further.`
        : all === direct ? `${f(i)} depends on ${plural(all, 'file')}, all of them direct.`
        : `${f(i)} names ${plural(direct, 'file')} but depends on <strong>${all}</strong>. The other ${all - direct} are transitive.`);
    } },
  { id: 'changes', name: 'Changes travel with the light',
    html: `<p>Now go the other way. When you edit a file, everything it feeds is out of date. So is everything <em>those</em> files feed, however many steps away.</p>
      <p>That’s why one small config file can rebuild half a project, and why a build tool can safely leave the rest alone.</p>`,
    enter() { show(farm); plain(); space?.rest(1); tell('Click a rock to edit that file.'); },
    tap(i) {
      stop(); tools.replaceChildren(); const s = g.stale(i), kept = made().filter(j => !s.includes(j) && j !== i);
      trace(i, true); for (const [j, h] of g.up(i)) if (j !== i) set(j, { stale: true }, h * .32);
      if (!s.length) return tell(`Nothing needs ${f(i)}, so changing it rebuilds nothing.`);
      tell(`You edited ${f(i)}. ${s.length === 1 ? 'One file is' : `${s.length} files are`} out of date: ${list(s.sort((a, b) => g.level[a] - g.level[b]).map(f))}.${kept.length ? ` ${list(kept.map(f))} can stay.` : ''}`);
      const b = button('Rebuild them', () => { b.disabled = true; play(s, 1, { end: p => { b.remove(); tell(`Rebuilt ${plural(p.tasks.length, 'file')} in order: ${p.tasks.map(t => esc(nm(t.t))).join(', ')}.`); } }); }, 'go');
      tools.append(b);
    } },
  { id: 'order', name: 'You drive the ox',
    html: `<p>The ox can only build a file when everything that file needs is ready. Nothing is built yet, so the planets are empty globes.</p>
      <p>Click them in an order that works. There’s more than one.</p>`,
    enter() {
      show(farm); this.done = new Set(g.names.map((_, i) => i).filter(i => !g.made[i])); this.path = []; this.slips = 0;
      plain(); for (const i of made()) set(i, { built: false }); space?.rest(1);
      tools.append(button('Start over', () => go('order', true)));
      tell(`${plural(made().length, 'file')} to build. Which can go first?`);
    },
    tap(i) {
      if (this.done.has(i)) return tell(g.made[i] ? `${f(i)} is already built.` : `${f(i)} is a source file. It’s ready already.`);
      const miss = g.missing(i, this.done);
      g.edges.forEach(([d, t], k) => space?.edge(k, t === i ? (miss.includes(d) ? RED : NEAR) : BASE, t === i ? 1 : .4));
      if (miss.length) { this.slips++; space?.select(i); return tell(`Not yet. ${f(i)} is still waiting for ${list(miss.map(f))}.`); }
      space?.select(-1); this.done.add(i); this.path.push(i); space?.work(0, i, .7); set(i, { built: true }, space ? .7 : 0); mark(i, `${this.path.length}`);
      const left = made().length - this.path.length;
      if (left) return tell(`${f(i)} is built. ${plural(left, 'file')} to go.`);
      later(() => space?.rest(1), 1.6);
      tell(`Done${this.slips ? '' : ' without a wrong turn'}: ${this.path.map(j => esc(nm(j))).join(', ')}. That’s one of <strong>${g.orders(made())}</strong> orders that respect every arrow. An order like that is called a <strong>topological order</strong>, and finding one is the heart of every build tool.`);
    } },
  { id: 'parallel', name: 'What can happen at once',
    html: `<p>If two files don’t need each other, even indirectly, two oxen can build them at the same time. That’s what <code>make -j2</code> means.</p>
      <p>More oxen help until they run out of files that are ready. The longest chain sets the floor, because each link has to wait for the one before. It’s called the <strong>critical path</strong>.</p>`,
    enter() {
      show(farm); jobs = 1; plain();
      const b = button('Build', () => this.run(), 'go');
      tools.append(choose('Oxen', [[1, '1'], [2, '2'], [3, '3']], jobs, v => { jobs = v; space?.rest(jobs); }), b, el('span', { id: 'clock', className: 'clock', textContent: '0.0 s' }));
      this.reset(); tell('Try one ox, then two, then three. The step times here are made up to keep the sums easy.');
    },
    reset() { stop(); plain(); for (const i of made()) { set(i, { built: false }); mark(i, `${cost(i)} s`); } space?.rest(jobs); },
    run() {
      this.reset(); tell(`Building with ${jobs === 1 ? 'one ox' : `${jobs} oxen`}.`);
      play(made(), jobs, { end: p => {
        const c = g.critical(made(), cost), on = new Set(c); $('clock').textContent = `${p.total.toFixed(1)} s`;
        g.edges.forEach(([d, t], k) => space?.edge(k, on.has(d) && on.has(t) ? NEAR : BASE, on.has(d) && on.has(t) ? 1 : .15));
        for (let i = 0; i < g.n; i++) set(i, { dim: !on.has(i) });
        const chain = c.map(f).join(', then '), sum = c.reduce((a, i) => a + cost(i), 0);
        tell(`${jobs === 1 ? 'One ox' : `${['', '', 'Two', 'Three'][jobs]} oxen`}: <strong>${p.total} seconds</strong>. ${jobs === 1 ? 'Every step waits its turn.' : jobs === 2 ? 'That’s already as fast as this project can go.' : 'The third ox changed nothing.'} The critical path is ${chain}: ${sum} seconds, whatever you do.`);
      } });
    } },
  { id: 'loops', name: 'Why there are no loops',
    html: `<p>Suppose <b>config.h</b> also needed <b>oxcart</b>, perhaps because someone runs the program to generate its own settings.</p>
      <p>Then each file in the ring waits for the next, all the way round, and none can be first. No order works. That’s why the arrows must never form a circle, and it’s what the name says: a <strong>directed acyclic graph</strong>, or DAG. Arrows, and no cycles.</p>`,
    enter() {
      this.on = false; this.lay();
      tools.append(choose('config.h also needs oxcart', [[false, 'No'], [true, 'Yes']], false, v => { this.on = v; this.lay(); }), button('Let the ox try', () => this.run(), 'go'));
    },
    lay() {
      stop(); show(this.on ? farm.with({ add: [['config.h', 'oxcart']] }) : farm, { from: !!space?.pos && g.n === farm.n }); plain();
      for (const i of made()) set(i, { built: false }); space?.rest(1);
      if (!this.on) return tell('No loop yet. Switch it on, then let the ox try.');
      const l = new Set(g.looped()); g.edges.forEach(([d, t], k) => l.has(d) && l.has(t) && space?.edge(k, RED, 1));
      tell(`There’s a loop. ${g.loop.map(i => f(i)).join(' needs ')} needs ${f(g.loop[0])}.`);
    },
    run() {
      this.lay(); play(made(), 1, { end: p => {
        if (!p.stuck.length) return tell(`Built all ${p.tasks.length}. Without a loop there’s always a file that can go next.`);
        for (const i of p.stuck) mark(i, 'waiting'); space?.rest(1);
        tell(`The ox built ${list(p.tasks.map(t => f(t.t)))} and stopped. Everything left is waiting for something else that’s left. Real make won’t wait forever. It throws away one arrow and says so, which means your build no longer does what the makefile says:`, 'oxmake: circular config.h <- oxcart dependency dropped');
      } });
    } },
  { id: 'forgotten', name: 'The arrow somebody forgot',
    html: `<p>The graph is only as good as what people wrote down. <b>plough.c</b> includes <b>config.h</b>. Suppose nobody told the makefile.</p>
      <p>The first build may work by luck. The trouble starts when you edit <b>farm.conf</b>.</p>`,
    enter() {
      this.on = true; this.lay();
      tools.append(choose('plough.o needs config.h', [[false, 'Written down'], [true, 'Forgotten']], true, v => { this.on = v; this.lay(); }), button('Edit farm.conf and rebuild', () => this.run(), 'go'));
    },
    lay() {
      stop(); show(this.on ? farm.with({ drop: [['plough.o', 'config.h']] }) : farm, { from: !!space?.pos && g.n === farm.n }); plain(); space?.rest(1);
      tell(this.on ? 'The strand from config.h to plough.o is gone. The program still builds.' : 'Every arrow is there.');
    },
    run() {
      this.lay(); const s = g.stale(id('farm.conf')), hop = g.up(id('farm.conf')); space?.select(id('farm.conf'));
      for (const j of s) set(j, { stale: true }, hop.get(j) * .3); tell('You edited farm.conf. Rebuilding what the graph says is out of date.');
      later(() => play(s, 1, { wrong: this.on ? new Set([id('oxcart')]) : null, end: () => {
        space?.rest(1);
        if (!this.on) return tell('Both halves of the program picked up the new value.', '$ ./oxcart\nmain says 12 furrows, plough says 12');
        set(id('plough.o'), { stale: true, hot: true }); set(id('libfarm.a'), { stale: true }); mark(id('plough.o'), 'old'); mark(id('libfarm.a'), 'old');
        tell(`${f(id('plough.o'))} was left behind, still built from the old value. Nothing failed, and make is satisfied. This is real output:`, '$ ./oxcart\nmain says 12 furrows, plough says 8\n$ oxmake\noxmake: \'oxcart\' is up to date.');
        out.append(el('p', { innerHTML: 'Compilers can write these arrows for you. In oxmake, <code>%.o: .DEPFILE = $*.d</code> reads them.' }));
      } }), calm ? 0 : 1.4);
    } },
  { id: 'git', name: 'A real galaxy', big: true,
    html: `<p>This is git, the version control tool. Every point is one of its files, and the program sits in the middle. It’s the same idea as oxcart, with thousands more arrows.</p>
      <p>Pick a file and follow it. Most of these arrows were written down by the compiler, not by a person.</p>`,
    enter() {
      show(this.graph ??= galaxy()); space?.rest(0); up = true; far = 99;
      const i = el('input', { id: 'find', value: 'strbuf.h', autocomplete: 'off', spellcheck: false }), dl = el('datalist', { id: 'all' }); i.setAttribute('list', 'all');
      dl.append(...[...g.names].sort().map(n => el('option', { value: n })));
      const form = el('form', { className: 'find' }, el('label', { htmlFor: 'find', textContent: 'File' }), el('span', { className: 'combo' }, i, el('button', { textContent: 'Find' })), dl);
      form.addEventListener('submit', e => { e.preventDefault(); const n = id(i.value.trim()); n === undefined ? tell(`git has no file called ${f2(i.value)}. Start typing to pick one.`) : this.tap(n); });
      i.addEventListener('focus', () => i.select());
      tools.append(form, choose('Show', [[true, 'What needs it'], [false, 'What it needs']], up, v => { up = v; this.tap(picked); }), choose('Steps', [[1, '1'], [2, '2'], [99, 'All']], far, v => { far = v; this.tap(picked); }));
      this.tap(id('strbuf.h'));
    },
    tap(i) { picked = i; const b = $('find'); if (b) b.value = nm(i); follow(i); } },
  { id: 'yours', name: 'Draw your own', big: true,
    html: `<p>Write rules as <code>result: things it needs</code>, or paste a makefile. It works for anything with an order: files, deployments, tickets, dinner.</p>
      <p>For an exact picture of a big makefile, run <code>oxmake --graph=json</code> and paste that. Nothing you paste leaves your browser.</p>`,
    enter() {
      const t = el('textarea', { id: 'mk', spellcheck: false, value: this.text ?? 'deploy: image unit-tests\nimage: app.jar Dockerfile\napp.jar: src schema-types\nunit-tests: src schema-types\nschema-types: schema.sql\n' }); t.setAttribute('aria-label', 'Rules');
      up = false; far = 99;
      tools.append(t, el('div', { className: 'row' }, button('Draw it', () => this.draw(t.value), 'go'), button('Use oxcart', () => { t.value = MAKEFILE; this.draw(t.value); })),
        choose('When you click', [[false, 'What it needs'], [true, 'What needs it']], up, v => { up = v; if (picked >= 0) this.tap(picked); }));
      this.draw(t.value);
    },
    draw(v) {
      stop(); this.text = v; picked = -1; let r;
      try { r = read(v); } catch (e) { return tell(e instanceof SyntaxError ? 'That starts like JSON but isn’t valid JSON.' : esc(e.message)); }
      show(r.graph); plain(); space?.rest(0);
      const skip = r.skipped.length ? ` Left out, because this page only reads plain rules: ${esc(some(r.skipped, 4))}.` : '';
      if (g.loop) {
        const l = new Set(g.looped()); g.edges.forEach(([d, t], k) => l.has(d) && l.has(t) && space?.edge(k, RED, 1));
        return tell(`There’s a loop: ${g.loop.slice(0, 8).map(f).join(' needs ')} needs ${f(g.loop[0])}. No order can work until one of those arrows goes.${skip}`);
      }
      const n = g.orders(made()), top = Math.max(...g.level);
      tell(`${plural(g.n, 'thing')}, ${plural(g.edges.length, 'arrow')}, no loops. The longest chain has ${plural(top, 'step')}${n ? `, and there ${n === 1 ? 'is only one order' : `are ${n.toLocaleString('en')} orders`} that work${n === 1 ? 's' : ''}` : ''}. Click anything to follow it.${skip}`);
    },
    tap(i) { picked = i; follow(i); } },
];
const f2 = s => `<b>${esc(s.trim() || 'that')}</b>`;
function follow(i) {
  const by = trace(i, up, far), n = by.flat().length, direct = (up ? g.users : g.needs)[i].length, all = (up ? g.up(i) : g.down(i)).size - 1;
  if (!all) return tell(up ? `Nothing needs ${f(i)}. It’s where the work ends.` : `${f(i)} needs nothing. It’s where the work starts.`);
  const chain = by.length > 1 ? ` The furthest is ${by.length} steps away.` : '';
  tell(up ? `${plural(direct, 'file')} ${direct === 1 ? 'needs' : 'need'} ${f(i)} directly. Counting everything further along, a change here touches <strong>${all.toLocaleString('en')}</strong>.${far < 99 ? ` Showing ${n}.` : chain}`
    : `${f(i)} names ${plural(direct, 'file')}. It depends on <strong>${all.toLocaleString('en')}</strong>, so ${(all - direct).toLocaleString('en')} are transitive.${far < 99 ? ` Showing ${n}.` : chain}`);
}

/** The words of a lesson, which don't have to wait for the 3D code. */
function words(which) {
  const k = Math.max(0, LESSONS.findIndex(l => l.id === which)), l = LESSONS[k];
  $('title').textContent = l.name; text.innerHTML = l.html; $('count').textContent = `${k + 1} of ${LESSONS.length}`;
  $('back').disabled = k === 0; const n = LESSONS[k + 1]; $('next').hidden = !n; if (n) $('next').textContent = `Next: ${n.name}`;
  $('back').onclick = () => { location.hash = LESSONS[k - 1].id; }; $('next').onclick = () => { location.hash = n.id; };
  document.querySelectorAll('#menu a').forEach((a, j) => j === k ? a.setAttribute('aria-current', 'step') : a.removeAttribute('aria-current')); $('lessons').open = false;
  return l;
}
function go(which, again) {
  if (LESSONS[Math.max(0, LESSONS.findIndex(l => l.id === which))] === lesson && !again) return;
  stop(); picked = -1; tools.replaceChildren(); out.replaceChildren();
  const l = lesson = words(which);
  $('panel').scrollTop = 0;
  if (!again) history.replaceState(null, '', `${location.search}#${l.id}`);
  l.enter();
}
$('menu').append(...LESSONS.map(l => { const a = el('a', { href: `#${l.id}`, textContent: l.name }); return el('li', {}, a); }));
words(location.hash.slice(1));
let ready = false;
addEventListener('hashchange', () => ready ? go(location.hash.slice(1)) : words(location.hash.slice(1)));

// ---- the scene ----
async function launch() {
  const { Space } = await import('./scene.js');
  ready = true; space = new Space(canvas, { low: innerWidth < 760 || matchMedia('(pointer: coarse)').matches, calm });
  space.resize();
  const tip = $('tip');
  let down = null;
  const where = e => { const r = canvas.getBoundingClientRect(); return [e.clientX - r.left, e.clientY - r.top]; };
  canvas.addEventListener('pointerdown', e => { down = [e.clientX, e.clientY]; });
  canvas.addEventListener('pointermove', e => { if (e.pointerType === 'mouse' && !e.buttons) { point(space.pick(...where(e))); canvas.classList.toggle('hit', hover >= 0); } });
  canvas.addEventListener('pointerleave', () => point(-1));
  canvas.addEventListener('pointerup', e => { if (down && Math.hypot(e.clientX - down[0], e.clientY - down[1]) < 6) tap(space.pick(...where(e), e.pointerType === 'mouse' ? 9 : 22)); down = null; });
  $('reset').addEventListener('click', () => space.home());
  const frame = dt => {
    tick(dt); space.step(dt); space.draw();
    if (!space.big) tags.forEach((t, i) => { if (!t) return; const p = space.project(i); t.style.transform = `translate(-50%,0) translate(${p.x.toFixed(1)}px,${(p.y + p.r + 5).toFixed(1)}px)`; t.style.zIndex = 1000 - Math.round(p.z); });
    const i = space.big ? (hover >= 0 ? hover : space.sel) : -1; tip.hidden = i < 0;
    if (i >= 0) { const p = space.project(i); tip.hidden = !p.on; tip.textContent = nm(i); const half = tip.offsetWidth / 2 + 6; tip.style.transform = `translate(-50%,0) translate(${Math.max(half, Math.min(stage.clientWidth - half, p.x)).toFixed(1)}px,${(p.y + p.r + 10).toFixed(1)}px)`; }
  };
  new ResizeObserver(() => { if (space.resize() && lesson) go(lesson.id, true); }).observe(stage);
  if (new URLSearchParams(location.search).has('still')) { window.oxSpace = { frame, space, go, tap: n => tap(id(n)), graph: () => g }; go(location.hash.slice(1)); return frame(0); }
  go(location.hash.slice(1));
  let last = 0, raf = 0, seen = true;
  const loop = t => { raf = requestAnimationFrame(loop); const d = t - last; last = t; frame(Math.min(.05, d / 1000 || 0)); space.pace(d); };
  const gate = () => { cancelAnimationFrame(raf); if (seen && !document.hidden) { last = performance.now(); raf = requestAnimationFrame(loop); } };
  new IntersectionObserver(([e]) => { seen = e.isIntersecting; gate(); }).observe(stage); document.addEventListener('visibilitychange', gate);
}
launch().catch(err => {
  console.error(err); ready = true; space = null; stage.classList.add('bare'); $('reset').hidden = true; lesson = null; go(location.hash.slice(1));
});
