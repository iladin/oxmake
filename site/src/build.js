// The build being shown: git's real dependency graph and per-target times, both from oxmake.
import data from './git.json';

export const { names, n: N, ms, deps, src } = data;
export const GIT = names.indexOf('git');
export const index = new Map(names.map((x, i) => [x, i]));

const rev = names.map(() => []);
deps.forEach((d, i) => d.forEach(j => rev[j].push(i)));
for (const [i, d] of Object.entries(src)) d.forEach(j => rev[j].push(+i));

export const sources = names.slice(N).filter((_, i) => rev[N + i].length);
export const depCount = i => deps[i].length;

/** Every target that has to be rebuilt when `file` changes. */
export function stale(file) {
  const seen = new Set(), stack = [index.get(file)];
  while (stack.length)
    for (const y of rev[stack.pop()])
      if (!seen.has(y)) { seen.add(y); stack.push(y); }
  return [...seen].filter(i => i < N);
}

/**
 * Run `todo` on `jobs` workers, never starting a target before its prerequisites finish.
 * Among targets that are ready, a worker takes the nearest one in a furrow nobody else is in.
 */
export function schedule(todo, jobs, order, cols) {
  const left = new Map(todo.map(t => [t, deps[t].filter(d => d < N && todo.includes(d)).length]));
  const ready = new Set(todo.filter(t => !left.get(t)));
  const w = Array.from({ length: jobs }, () => ({ at: -1, busy: null, end: 0 }));
  const out = [];
  let now = 0;
  const row = t => Math.floor(order[t] / cols);
  while (out.length < todo.length || w.some(x => x.busy !== null)) {
    for (const [k, x] of w.entries()) {
      if (x.busy !== null || !ready.size) continue;
      const taken = new Set(w.filter((y, j) => j !== k && y.at >= 0).map(y => row(y.at)));
      let best = null, score = Infinity;
      for (const t of ready) {
        const s = (x.at < 0 ? order[t] : Math.abs(order[t] - order[x.at])) + (taken.has(row(t)) ? 1e4 : 0);
        if (s < score) { score = s; best = t; }
      }
      ready.delete(best);
      x.busy = x.at = best;
      x.end = now + ms[best];
      out.push({ t: best, w: k, start: now, end: x.end });
    }
    now = Math.min(...w.filter(x => x.busy !== null).map(x => x.end));
    for (const x of w) if (x.busy !== null && x.end <= now) {
      for (const y of rev[x.busy]) if (left.has(y)) {
        left.set(y, left.get(y) - 1);
        if (!left.get(y)) ready.add(y);
      }
      x.busy = null;
    }
  }
  return { tasks: out, total: now };
}
