// Dependency graphs, with no drawing in sight.

export class Graph {
  /** `rules`: [{ name, needs: [names], made: bool }]. Names that only appear as needs become sources. */
  constructor(rules) {
    this.names = []; this.index = new Map(); this.needs = []; this.users = []; this.made = [];
    const id = n => {
      if (!this.index.has(n)) { this.index.set(n, this.names.length); this.names.push(n); this.needs.push([]); this.users.push([]); this.made.push(false); }
      return this.index.get(n);
    };
    for (const r of rules) {
      const t = id(r.name);
      if (r.made !== false) this.made[t] = true;
      for (const n of r.needs) { const d = id(n); if (!this.needs[t].includes(d)) { this.needs[t].push(d); this.users[d].push(t); } }
    }
    this.n = this.names.length;
    this.loop = this.findLoop();
    this.level = this.levels();
    this.edges = this.needs.flatMap((ds, t) => ds.map(d => [d, t]));
  }
  /** The same graph with some arrows added or removed; numbering stays put. */
  with({ add = [], drop = [] }) {
    const rules = this.names.map((name, i) => ({ name, made: this.made[i], needs: this.needs[i].map(d => this.names[d]) }));
    for (const [t, d] of add) rules[this.index.get(t)].needs.push(d);
    for (const [t, d] of drop) { const r = rules[this.index.get(t)]; r.needs = r.needs.filter(x => x !== d); }
    // name every file first so ids can't move
    const g = new Graph([...this.names.map((name, i) => ({ name, needs: [], made: this.made[i] })), ...rules]);
    return g;
  }
  reach(from, next) {
    const hop = new Map([[from, 0]]), q = [from];
    for (const i of q) for (const j of next[i]) if (!hop.has(j)) { hop.set(j, hop.get(i) + 1); q.push(j); }
    return hop;
  }
  /** Everything `i` depends on, with the fewest steps to get there. */
  down(i) { return this.reach(i, this.needs); }
  /** Everything that depends on `i`. */
  up(i) { return this.reach(i, this.users); }
  /** What must be rebuilt when `i` changes. */
  stale(i) { return [...this.up(i).keys()].filter(j => j !== i && this.made[j]); }

  /** One loop as a list of files, each needing the next, or null. */
  findLoop() {
    const st = new Uint8Array(this.names.length);
    for (let s = 0; s < st.length; s++) {
      if (st[s]) continue;
      const path = [[s, 0]]; st[s] = 1;
      while (path.length) {
        const top = path[path.length - 1], d = this.needs[top[0]][top[1]++];
        if (d === undefined) { st[top[0]] = 2; path.pop(); }
        else if (st[d] === 1) return path.slice(path.findIndex(p => p[0] === d)).map(p => p[0]);
        else if (!st[d]) { st[d] = 1; path.push([d, 0]); }
      }
    }
    return null;
  }
  /** Files that sit on some loop: they need themselves in the end. */
  looped() { return this.names.map((_, i) => i).filter(i => this.needs[i].some(d => this.down(d).has(i))); }
  /** Earliest step each file could be ready: 0 for files nobody makes. */
  levels() {
    const left = this.needs.map(d => d.length), lv = new Array(this.names.length).fill(0), q = [];
    left.forEach((n, i) => { if (!n) q.push(i); });
    const seen = new Set(q);
    for (const i of q) for (const t of this.users[i]) { lv[t] = Math.max(lv[t], lv[i] + 1); if (!--left[t]) { q.push(t); seen.add(t); } }
    const top = Math.max(0, ...lv);
    return lv.map((l, i) => seen.has(i) ? l : Math.max(l, Math.min(top, 1)));
  }
  roots() { return this.names.map((_, i) => i).filter(i => !this.users[i].length); }

  /** Which needs of `t` are not ready yet. */
  missing(t, done) { return this.needs[t].filter(d => !done.has(d)); }

  /** Build `todo` with `jobs` workers. Anything caught in a loop, or behind one, ends up in `stuck`. */
  schedule(todo, jobs, time) {
    const want = new Set(todo), done = new Set(this.names.map((_, i) => i).filter(i => !want.has(i)));
    const tail = this.tails(want, time), left = new Set(todo), tasks = [], busy = new Array(jobs).fill(null);
    let now = 0;
    for (;;) {
      const ready = [...left].filter(t => !this.missing(t, done).length).sort((a, b) => tail.get(b) - tail.get(a) || a - b);
      for (let w = 0; w < jobs && ready.length; w++) if (!busy[w]) {
        const t = ready.shift(); left.delete(t);
        tasks.push(busy[w] = { t, w, start: now, end: now + time(t) });
      }
      const run = busy.filter(Boolean);
      if (!run.length) break;
      now = Math.min(...run.map(x => x.end));
      busy.forEach((x, w) => { if (x && x.end <= now) { done.add(x.t); busy[w] = null; } });
    }
    return { tasks, total: now, stuck: [...left] };
  }
  /** Longest time from the start of each target to the end of the build. */
  tails(want, time) {
    const memo = new Map();
    const f = (t, seen) => {
      if (memo.has(t)) return memo.get(t);
      if (seen.has(t)) return 0;
      seen.add(t);
      const v = time(t) + Math.max(0, ...this.users[t].filter(u => want.has(u)).map(u => f(u, seen)));
      seen.delete(t); memo.set(t, v); return v;
    };
    for (const t of want) f(t, new Set());
    return memo;
  }
  /** The chain that no number of workers can shorten. */
  critical(todo, time) {
    const want = new Set(todo), tail = this.tails(want, time), best = l => l.reduce((a, b) => a === undefined || tail.get(b) > tail.get(a) ? b : a, undefined);
    const path = [];
    for (let t = best(todo.filter(t => !this.needs[t].some(d => want.has(d)))); t !== undefined; t = best(this.users[t].filter(u => want.has(u)))) path.push(t);
    return path;
  }
  /** How many different orders respect every arrow (up to 20 targets). */
  orders(todo) {
    if (todo.length > 20) return null;
    const bit = new Map(todo.map((t, i) => [t, i])), req = todo.map(t => this.needs[t].reduce((m, d) => bit.has(d) ? m | 1 << bit.get(d) : m, 0));
    const ways = new Map([[0, 1]]), full = 2 ** todo.length - 1;
    for (let k = 0; k < todo.length; k++) {
      const next = new Map();
      for (const [m, c] of ways) for (let i = 0; i < todo.length; i++)
        if (!(m & 1 << i) && (m & req[i]) === req[i]) next.set(m | 1 << i, (next.get(m | 1 << i) ?? 0) + c);
      ways.clear(); for (const e of next) ways.set(...e);
    }
    return ways.get(full) ?? 0;
  }
}

const MAX = 3000;
/**
 * Read the rules out of a makefile, or the output of `oxmake --graph=json`.
 * This knows rules, simple variables and pattern rules, and lists what it skipped.
 */
export function read(text) {
  if (/^\s*\{/.test(text)) {
    const j = JSON.parse(text);
    if (!Array.isArray(j.targets)) throw new Error('This JSON has no "targets" list. Use the output of oxmake --graph=json.');
    const rules = j.targets.map(t => ({ name: String(t.name), needs: [...(t.deps ?? []), ...(t.order_only ?? [])].map(String), made: !!(t.recipe || t.phony || t.deps?.length) }));
    return check(rules, []);
  }
  const vars = new Map([['MAKE', 'make']]), rules = [], pats = [], skipped = new Set();
  const expand = (s, depth = 0) => depth > 20 ? '' : s.replace(/\$\$/g, '\0').replace(/\$[({]([^(){}$:]+)(?::([^=(){}]*)=([^(){}]*))?[)}]/g, (_, n, a, b) => {
    if (/\s/.test(n.trim())) { skipped.add(`$(${n.trim().split(/\s/)[0]} ...)`); return ''; }
    let v = expand(vars.get(n.trim()) ?? '', depth + 1);
    if (a !== undefined) {
      const [p, q] = a.includes('%') ? [a, b] : ['%' + a, '%' + b];
      v = words(v).map(w => { const m = stem(p, w); return m === null ? w : q.replace('%', m); }).join(' ');
    }
    return v;
  }).replace(/\$[({][^(){}]*[)}]/g, m => { skipped.add(m.length > 24 ? m.slice(0, 22) + '...' : m); return ''; });
  for (const raw of text.replace(/\r/g, '').replace(/\\\n\s*/g, ' ').split('\n')) {
    if (/^\t/.test(raw)) continue;
    const line = raw.replace(/(^|[^\\])#.*/, '$1').trim();
    if (!line) continue;
    const set = line.match(/^(?:export\s+|override\s+)?([\w.-]+)\s*(\+|:|::|\?)?=\s*(.*)$/);
    if (set) {
      const [, n, op, v] = set;
      if (op === '+') vars.set(n, `${vars.get(n) ?? ''} ${v}`); else if (op !== '?' || !vars.has(n)) vars.set(n, op?.startsWith(':') ? expand(v) : v);
      continue;
    }
    if (/^-?(include|sinclude|if|ifeq|ifneq|ifdef|ifndef|else|endif|define|endef|vpath|unexport|export)\b/.test(line)) { skipped.add(line.split(/\s/)[0]); continue; }
    const m = expand(line).match(/^([^:=]+?)\s*&?::?(?!=)\s*([^;]*)/);
    if (!m) { skipped.add(line.length > 24 ? line.slice(0, 22) + '...' : line); continue; }
    if (/^[\w.%\/ -]+\s*:?=/.test(m[2])) continue;                 // a variable for one target
    const needs = words(m[2].replace(/\|/g, ' '));
    for (const t of words(m[1])) {
      if (/^\.[A-Z_]+$/.test(t)) continue;
      if (t.includes('%')) pats.push([t, needs]); else rules.push({ name: t, needs });
    }
  }
  // pattern rules apply to any file that is mentioned
  const seen = new Set(), todo = rules.flatMap(r => [r.name, ...r.needs]);
  for (const f of todo) {
    if (seen.has(f)) continue;
    seen.add(f);
    if (todo.length > MAX * 4) break;
    for (const [p, needs] of pats) {
      const s = stem(p, f);
      if (!s) continue;
      const n = needs.map(x => x.replace('%', s));
      if (n.some(x => x === f)) continue;
      rules.push({ name: f, needs: n }); todo.push(...n); break;
    }
  }
  return check(rules, [...skipped]);
}
const words = s => s.split(/\s+/).filter(Boolean);
const stem = (p, w) => { const i = p.indexOf('%'), a = p.slice(0, i), b = p.slice(i + 1); return i >= 0 && w.length >= a.length + b.length && w.startsWith(a) && w.endsWith(b) ? w.slice(a.length, w.length - b.length) : null; };
function check(rules, skipped) {
  if (!rules.length) throw new Error('No rules found. A rule looks like "app: main.o util.o".');
  const graph = new Graph(rules);
  if (graph.n > MAX) throw new Error(`That has ${graph.n.toLocaleString('en')} files. This page draws up to ${MAX.toLocaleString('en')}.`);
  return { graph, skipped };
}
