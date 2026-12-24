import { N, GIT, ms, names, index, sources, deps, stale, schedule, depCount } from './build.js';
import demos from './demos.json';

const $ = id => document.getElementById(id);
const calm = matchMedia('(prefers-reduced-motion: reduce)').matches;
const stage = $('stage'), canvas = $('field'), word = $('word'), tag = $('tag'), signTag = $('sign'), form = $('form');
const all = Array.from({ length: N }, (_, i) => i);
const plural = (n, w) => `${n.toLocaleString('en')} ${w}${n === 1 ? '' : 's'}`;
const secs = t => t < 950 ? `${Math.round(t / 10) / 100} s` : `${(t / 1000).toFixed(1)} s`;

let field = null, COLS = 28, order = all;
// the build on show: like a tape, it can play, stop and be wound to any moment
let tape = null;
const wind = $('wind'), play = $('play');

function say(a, b) { $('read').textContent = a; if (b !== undefined) $('note').textContent = b; }
const oxen = n => n === 1 ? '1 ox' : `${n} oxen`;
const hint = () => field ? 'Drag the slider to rewind it, or click any patch to edit the file behind it.' : 'Pick another file to compare.';

function start(todo, lead, delay, fresh) {
  const jobs = +form.jobs.value, plan = schedule(todo, jobs, order, COLS);
  const shown = Math.max(2.4, Math.min(15, todo.length * .032 + 1.5));
  tape = { plan, jobs, todo, lead, fresh, clock: -delay, rate: plan.total / shown, playing: true, n: 0, done: new Map(todo.map(t => [t, false])) };
  field?.setTeam(jobs);
  wind.disabled = play.disabled = false; wind.max = plan.total;
  if (!field || calm) { tape.clock = shown; seek(plan.total, true); finish(); }
  else show(0);
}
function show(now) { wind.value = now; play.textContent = tape.playing ? 'Pause' : 'Play'; wind.setAttribute('aria-valuetext', `${secs(now)}, ${tape.n} of ${tape.todo.length} steps done`); }
/** Put the field in the state it had `now` milliseconds into the build. */
function seek(now, jump) {
  const at = [];
  for (const { t, w, start: s, end } of tape.plan.tasks) {
    const d = end <= now;
    if (d !== tape.done.get(t)) {
      tape.done.set(t, d); tape.n += d ? 1 : -1;
      if (d) field?.finish(t, jump); else field?.undo(t, !tape.fresh);
    }
    if (s <= now) at[w] = t;
  }
  if (field) { field.rest(); if (now < tape.plan.total) at.forEach((t, w) => field.send(w, t)); }
  show(now);
}
function finish() {
  const { plan, todo, jobs, lead, fresh } = tape, sum = todo.reduce((a, t) => a + ms[t], 0);
  tape.playing = false; show(plan.total); field?.rest();
  say(`${lead} ${plural(todo.length, 'step')} ${fresh ? 'built' : 'rebuilt'} in ${secs(plan.total)} with ${oxen(jobs)}.`,
    jobs > 1 && todo.length > jobs ? `One ox would need ${secs(sum)}. ${hint()}` : hint());
}
function advance(dt) {
  if (!tape?.playing) return;
  tape.clock += dt;
  if (tape.clock < 0) return;
  const now = tape.clock * tape.rate;
  seek(Math.min(now, tape.plan.total));
  if (now >= tape.plan.total) return finish();
  $('read').textContent = `${tape.lead} ${tape.n} of ${plural(tape.todo.length, 'step')} done, ${secs(now)}.`;
}
wind.addEventListener('input', () => {
  if (!tape) return;
  const now = +wind.value, end = now >= tape.plan.total;
  tape.playing = false; tape.clock = now / tape.rate;
  seek(now); if (end) return finish();
  const busy = tape.plan.tasks.filter(x => x.start <= now && x.end > now).map(x => names[x.t]);
  say(`At ${secs(now)}, ${tape.n} of ${plural(tape.todo.length, 'step')} were done.`, busy.length ? `Being built: ${busy.slice(0, 3).join(', ')}${busy.length > 3 ? ` and ${busy.length - 3} more` : ''}. Record your own builds and rewind them with oxmake --rewind.` : undefined);
});
play.addEventListener('click', () => {
  if (!tape) return;
  if (!tape.playing && tape.clock * tape.rate >= tape.plan.total) tape.clock = 0;
  tape.playing = !tape.playing; show(Math.max(0, tape.clock * tape.rate));
});
function change(file) {
  const i = index.get(file);
  if (i === undefined || !sources.includes(file)) {
    say(`git has no source file called ${file || 'that'}.`, 'Start typing to pick one from the list, or click a patch in the field.');
    return;
  }
  // whatever the last build left undone still needs doing
  const owed = tape ? tape.todo.filter(t => !tape.done.get(t)) : [];
  const touched = form.how.value === 'touch', hash = form.by.value === 'hash';
  const hit = touched && hash ? [] : stale(file);
  const todo = [...new Set([...owed, ...hit])].sort((a, b) => a - b);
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
  start(todo, lead, calm ? 0 : 1.7, false);
}
form.addEventListener('submit', e => { e.preventDefault(); change($('file').value.trim()); });
form.addEventListener('change', e => { if (e.target.name === 'jobs' && !tape?.playing) field?.setTeam(+form.jobs.value); });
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
  const point = i => {
    canvas.classList.toggle('hot', i >= 0); field.hover = sel = i; tag.hidden = i < 0;
    if (i >= 0) tag.textContent = `${names[i]}\n${secs(ms[i])}, needs ${plural(depCount(i), 'file')}`;
  };
  canvas.addEventListener('pointerdown', e => { drag = { x: e.clientX, a: field.azGoal, moved: false }; });
  addEventListener('pointerup', () => { drag = null; });
  addEventListener('pointercancel', () => { drag = null; });
  canvas.addEventListener('pointermove', e => {
    if (drag && Math.abs(e.clientX - drag.x) > 5) drag.moved = canvas.moved = true;
    if (drag?.moved) { field.azGoal = Math.max(-.62, Math.min(.62, drag.a - (e.clientX - drag.x) * .003)); point(-1); return; }
    const r = canvas.getBoundingClientRect(); point(field.pick(e.clientX - r.left, e.clientY - r.top));
  });
  canvas.addEventListener('pointerleave', () => point(-1));
  canvas.addEventListener('click', e => {
    if (canvas.moved) { canvas.moved = false; return; }
    const r = canvas.getBoundingClientRect(), i = field.pick(e.clientX - r.left, e.clientY - r.top);
    if (i < 0) return;
    point(i); const f = behind(i);
    if (f) { $('file').value = f; change(f); }
  });

  const frame = dt => { advance(dt); field.step(dt); if (sel >= 0) follow(tag, field.top(sel), 1.15); if (!signTag.hidden) follow(signTag, mod.SIGN.clone().setY(2.1)); field.draw(); };
  start(all, 'Building git from nothing.', .8, true);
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
  tape = null;
});

// ---- features ----
const esc = s => s.replace(/[&<>]/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;' })[c]);
const NEW = /^(\.(CONTENT_HASH|TRACK_RECIPES|CACHE|MKDIRS|POOL|NEEDS|CHECK_OUTPUTS|QUIET_OK)\b.*|dotenv .*|.*: \.(DEPFILE|TIMEOUT|RETRIES|POOL|CONFIRM|WORKDIR|MEMORY|NICE|LOCK|PASS_ENV|ON_FAIL|CACHE_KEY) = .*|##@ .*)$/gm;
const ours = s => esc(s).replace(NEW, '<span class="on">$&</span>').replace(/\$\((math|upper|reverse|seq|sha256|rglob|relpath|json|getenv|git-info|semver|find-program|now|shquote|splitby|joinwith) (?:[^()]|\([^()]*\))*\)/g, '<span class="on">$&</span>').replace(/(:.*?)(## .*)$/gm, '$1<span class="on">$2</span>');
const list = $('list'), pane = $('pane'), narrow = matchMedia('(max-width: 900px)');
function pick(d, b) {
  for (const x of list.querySelectorAll('button')) x.setAttribute('aria-pressed', x === b);
  pane.innerHTML = `<h3>${esc(d.title)}</h3><p>${esc(d.blurb)}</p><div class="code"><pre tabindex="0" aria-label="Makefile">${ours(d.make)}</pre><pre tabindex="0" aria-label="Output">${
    d.runs.map(([c, o]) => `<b>$ ${esc(c)}</b>${o ? `\n<span class="o">${esc(o)}</span>` : ''}`).join('\n\n')}</pre></div>`;
  place(b);
}
const place = b => narrow.matches ? b.after(pane) : list.after(pane);
let box, first;
for (const d of demos) {
  if (box?.dataset.g !== d.group) {
    box = Object.assign(document.createElement('details'), { name: 'group', open: !box });
    box.dataset.g = d.group;
    const n = demos.filter(x => x.group === d.group).length;
    box.innerHTML = `<summary>${esc(d.group)} <span>${n}</span></summary>`;
    // opening a group shows its first feature, so the two sides always match
    box.addEventListener('toggle', e => { const o = e.currentTarget; if (o.open && !o.querySelector('[aria-pressed=true]')) o.querySelector('button').click(); });
    list.append(box);
  }
  const b = Object.assign(document.createElement('button'), { type: 'button', textContent: d.title });
  b.addEventListener('click', () => pick(d, b)); box.append(b); first ??= b;
}
pick(demos[0], first);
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

for (const b of document.querySelectorAll('.cmd button')) b.addEventListener('click', async () => {
  const c = b.previousElementSibling;
  try { await navigator.clipboard.writeText(c.textContent); b.textContent = 'Copied'; }
  catch { getSelection().selectAllChildren(c); b.textContent = 'Press Ctrl+C'; }
  setTimeout(() => { b.textContent = 'Copy'; }, 1800);
});
