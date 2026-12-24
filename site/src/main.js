import { N, GIT, ms, names, index, sources, deps, stale, schedule, depCount } from './build.js';
import demos from './demos.json';

const $ = id => document.getElementById(id);
const calm = matchMedia('(prefers-reduced-motion: reduce)').matches;
const stage = $('stage'), canvas = $('field'), word = $('word'), tag = $('tag'), signTag = $('sign'), form = $('form');
const all = Array.from({ length: N }, (_, i) => i);
const plural = (n, w) => `${n.toLocaleString('en')} ${w}${n === 1 ? '' : 's'}`;
const secs = t => t < 950 ? `${Math.round(t / 10) / 100} s` : `${(t / 1000).toFixed(1)} s`;

let field = null, run = null, COLS = 28, order = all;

// ---- the build ----
function say(a, b) { $('read').textContent = a; if (b !== undefined) $('note').textContent = b; }

function start(todo, lead, delay) {
  const jobs = +form.jobs.value;
  const plan = schedule(todo, jobs, order, COLS);
  const shown = Math.max(2.4, Math.min(15, todo.length * .032 + 1.5));
  run = { plan, jobs, clock: -delay, rate: plan.total / shown, s: 0, f: 0, lead, todo };
  run.ends = [...plan.tasks].sort((a, b) => a.end - b.end);
  field?.setTeam(jobs);
  if (!field || calm) { for (const t of todo) field?.finish(t, true); finish(); }
}
const hint = () => field ? 'Click any patch to edit the file behind it.' : 'Pick another file to compare.';
const oxen = n => n === 1 ? '1 ox' : `${n} oxen`;
function finish() {
  const { plan, todo, jobs, lead } = run, sum = todo.reduce((a, t) => a + ms[t], 0);
  say(`${lead} ${plural(todo.length, 'step')} ${lead.startsWith('Building') ? 'built' : 'rebuilt'} in ${secs(plan.total)} with ${oxen(jobs)}.`,
    jobs > 1 && todo.length > jobs ? `One ox would need ${secs(sum)}. ${hint()}` : hint());
  field?.rest(); run = null;
}
function advance(dt) {
  if (!run) return;
  run.clock += dt;
  if (run.clock < 0) return;
  const now = run.clock * run.rate, { tasks } = run.plan;
  while (run.s < tasks.length && tasks[run.s].start <= now) { const t = tasks[run.s++]; field.send(t.w, t.t); }
  while (run.f < run.ends.length && run.ends[run.f].end <= now) field.finish(run.ends[run.f++].t);
  if (run.f === run.ends.length) return finish();
  $('read').textContent = `${run.lead} ${run.f} of ${plural(run.todo.length, 'step')} done, ${secs(now)}.`;
}
function change(file) {
  const i = index.get(file);
  if (i === undefined || !sources.includes(file)) {
    say(`git has no source file called ${file || 'that'}.`, 'Start typing to pick one from the list, or click a patch in the field.');
    return;
  }
  // whatever the last run left unfinished still needs doing
  const owed = run ? run.todo.filter(t => !run.ends.slice(0, run.f).some(e => e.t === t)) : [];
  const touched = form.how.value === 'touch', hash = form.by.value === 'hash';
  const hit = touched && hash ? [] : stale(file);
  const todo = [...new Set([...owed, ...hit])].sort((a, b) => a - b);
  run = null;
  if (field) { field.sign.visible = true; signTag.textContent = file; signTag.hidden = false; field.rest(); }
  if (!todo.length) {
    say(`You touched ${file}. Its contents are the same, so nothing is rebuilt.`,
      `make would redo ${plural(stale(file).length, 'step')}. In your own makefile, add .CONTENT_HASH: to get this.`);
    return;
  }
  field?.spoil(todo, true);
  const lead = `You ${touched ? 'touched' : 'edited'} ${file}.`;
  say(`${lead} ${plural(todo.length, 'step')} of ${N} ${todo.length === 1 ? 'is' : 'are'} out of date.`,
    touched ? 'Nothing in the file changed, but make only looks at the time. Switch to comparing contents to skip all of this.'
      : hit.length > N / 2 ? 'So many files include this one that most of the field has to be ploughed again.' : 'Everything else stays as it is.');
  start(todo, lead, calm ? 0 : 1.7);
}
form.addEventListener('submit', e => { e.preventDefault(); change($('file').value.trim()); });
form.addEventListener('change', e => { if (e.target.name === 'jobs' && !run) field?.setTeam(+form.jobs.value); });
$('file').addEventListener('focus', e => e.target.select());
$('files').append(...sources.map(s => Object.assign(document.createElement('option'), { value: s })));

const behind = i => { const c = deps[i].map(d => names[d]).filter(n => sources.includes(n)); return c.find(n => /\.c$/.test(n)) ?? c[0]; };

// ---- the scene ----
async function plant() {
  await document.fonts.load('900 96px "Hepta Slab"').catch(() => {});
  const mod = await import('./field.js');
  const low = innerWidth < 720 || matchMedia('(pointer: coarse)').matches;
  COLS = mod.COLS; order = mod.order;
  field = new mod.Field(canvas, { low });
  const follow = (el, v, up = 1) => { const p = field.project(v), w = el.offsetWidth;
    el.style.transform = `translate(${Math.round(Math.max(8, Math.min(stage.clientWidth - w - 8, p.x - w / 2)))}px,${Math.round(p.y - el.offsetHeight * up)}px)`; };
  const size = () => {
    for (let i = 0; i < 25; i++) field.resize();
    // the word stands on the horizon, its feet behind the hills
    const h = stage.clientHeight, w = stage.clientWidth;
    word.style.fontSize = '100px'; word.style.width = 'max-content';
    const clear = document.querySelector('.intro').offsetTop + document.querySelector('.intro p').offsetTop + document.querySelector('.intro p').offsetHeight;
    const fs = Math.min((w * (w < 720 ? .95 : .86)) / word.offsetWidth * 100, h * .4, (h * field.horizon - clear) / .56);
    word.style.fontSize = `${fs}px`;
    word.style.transform = `translate(${(w - word.offsetWidth) / 2}px, ${h * field.horizon - fs * .8}px)`;
  };
  new ResizeObserver(size).observe(stage); size();

  let drag = null, sel = -1;
  const show = i => {
    canvas.classList.toggle('hot', i >= 0); field.hover = sel = i; tag.hidden = i < 0;
    if (i >= 0) tag.textContent = `${names[i]}\n${secs(ms[i])}, needs ${plural(depCount(i), 'file')}`;
  };
  canvas.addEventListener('pointerdown', e => { drag = { x: e.clientX, a: field.azGoal, moved: false }; });
  addEventListener('pointerup', () => { drag = null; });
  addEventListener('pointercancel', () => { drag = null; });
  canvas.addEventListener('pointermove', e => {
    if (drag && Math.abs(e.clientX - drag.x) > 5) drag.moved = canvas.moved = true;
    if (drag?.moved) { field.azGoal = Math.max(-.62, Math.min(.62, drag.a - (e.clientX - drag.x) * .003)); show(-1); return; }
    const r = canvas.getBoundingClientRect(); show(field.pick(e.clientX - r.left, e.clientY - r.top));
  });
  canvas.addEventListener('pointerleave', () => show(-1));
  canvas.addEventListener('click', e => {
    if (canvas.moved) { canvas.moved = false; return; }
    const r = canvas.getBoundingClientRect(), i = field.pick(e.clientX - r.left, e.clientY - r.top);
    if (i < 0) return;
    show(i); const f = behind(i);
    if (f) { $('file').value = f; change(f); }
  });

  const frame = dt => { advance(dt); field.step(dt); if (sel >= 0) follow(tag, field.top(sel), 1.15); if (!signTag.hidden) follow(signTag, mod.SIGN.clone().setY(2.1)); field.draw(); };
  if (calm) for (const i of all) field.finish(i, true);
  else start(all, 'Building git from nothing.', .8);
  if (location.hash === '#still') { window.oxField = { frame, field, change }; frame(0); return; }

  let last = 0, id = 0, seen = true;
  const loop = t => { id = requestAnimationFrame(loop); const d = t - last, dt = Math.min(.05, d / 1000 || 0); last = t; frame(dt); field.pace(d); };
  const gate = () => { cancelAnimationFrame(id); if (seen && !document.hidden) { last = performance.now(); id = requestAnimationFrame(loop); } };
  new IntersectionObserver(([e]) => { seen = e.isIntersecting; gate(); }).observe(stage);
  document.addEventListener('visibilitychange', gate);
}
plant().catch(err => {
  console.error(err); field = null; stage.classList.add('bare');
  say('The 3D field needs WebGL, which this browser has turned off.', 'Pick a file below to see what it rebuilds in git.');
  run = null;
});

// ---- features ----
const esc = s => s.replace(/[&<>]/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;' })[c]);
const NEW = /^(\.(CONTENT_HASH|TRACK_RECIPES|CACHE|MKDIRS|POOL)\b.*|dotenv .*|.*: \.(DEPFILE|TIMEOUT|RETRIES|POOL) = .*|##@ .*)$/gm;
const ours = s => esc(s).replace(NEW, '<span class="on">$&</span>').replace(/\$\((math|upper|reverse|seq|sha256) [^)]*\)/g, '<span class="on">$&</span>').replace(/(:.*?)(## .*)$/gm, '$1<span class="on">$2</span>');
const list = $('list'), pane = $('pane'), narrow = matchMedia('(max-width: 900px)');
function pick(d, b) {
  for (const x of list.querySelectorAll('button')) x.setAttribute('aria-pressed', x === b);
  pane.innerHTML = `<h3>${esc(d.title)}</h3><p>${esc(d.blurb)}</p><div class="code"><pre tabindex="0" aria-label="Makefile">${ours(d.make)}</pre><pre tabindex="0" aria-label="Output">${
    d.runs.map(([c, o]) => `<b>$ ${esc(c)}</b>${o ? `\n<span class="o">${esc(o)}</span>` : ''}`).join('\n\n')}</pre></div>`;
  place(b);
}
const place = b => narrow.matches ? b.after(pane) : list.after(pane);
let group;
for (const d of demos) {
  if (d.group !== group) list.append(Object.assign(document.createElement('h3'), { textContent: group = d.group }));
  const b = Object.assign(document.createElement('button'), { type: 'button', textContent: d.title });
  b.addEventListener('click', () => pick(d, b)); list.append(b);
}
pick(demos[0], list.querySelector('button'));
narrow.addEventListener('change', () => place(list.querySelector('[aria-pressed=true]')));

// ---- 3,944 ears ----
const ears = $('ears');
function drawEars() {
  const w = ears.clientWidth, n = 3944, dpr = Math.min(2, devicePixelRatio), step = Math.max(4.2, Math.sqrt(w * (w < 700 ? 300 : 230) / n / 2.1)), cols = Math.floor(w / step), rh = step * 2.1;
  const h = Math.ceil(n / cols) * rh + 10; ears.style.height = `${h}px`; ears.width = w * dpr; ears.height = h * dpr;
  const x = ears.getContext('2d'); x.scale(dpr, dpr); x.lineCap = 'round';
  const down = new Set([311, 902, 1377, 1840, 2215, 2790, 3204, 3711]);
  for (let i = 0; i < n; i++) {
    const cx = (i % cols + .5) * step, y = (Math.floor(i / cols) + 1) * rh + 3, f = down.has(i);
    const lean = Math.sin(i * 12.9898) * .12;
    x.save(); x.translate(cx, y); x.rotate(f ? 1.25 : lean);
    x.strokeStyle = f ? '#a3121d' : '#4a0f17'; x.lineWidth = f ? 1.6 : .8;
    x.beginPath(); x.moveTo(0, 0); x.lineTo(0, -rh * .5); x.stroke();
    x.lineWidth = f ? step * .62 : step * .4; x.beginPath(); x.moveTo(0, -rh * .52); x.lineTo(0, -rh * .74); x.stroke(); x.restore();
  }
}
new ResizeObserver(drawEars).observe(ears.parentElement);

$('copy').addEventListener('click', async e => {
  try { await navigator.clipboard.writeText($('cmd').textContent); e.target.textContent = 'Copied'; }
  catch { getSelection().selectAllChildren($('cmd')); e.target.textContent = 'Press Ctrl+C'; }
  setTimeout(() => { e.target.textContent = 'Copy'; }, 1800);
});
