import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { Graph, read } from '../src/space/graph.js';

const farm = read(`oxcart: main.o libfarm.a
libfarm.a: plough.o cart.o
main.o: main.c yoke.h config.h
plough.o: plough.c yoke.h config.h
cart.o: cart.c yoke.h
config.h: farm.conf`).graph;
const names = (g, l) => [...l].map(i => g.names[i]).sort();
const made = farm.names.map((_, i) => i).filter(i => farm.made[i]);

test('direct and transitive needs', () => {
  const h = farm.down(farm.index.get('oxcart'));
  assert.equal(h.size, 11);
  assert.equal(h.get(farm.index.get('main.o')), 1);
  assert.equal(h.get(farm.index.get('farm.conf')), 3);
});
test('changes match oxmake --affected', () => {
  const s = f => names(farm, farm.stale(farm.index.get(f)));
  assert.deepEqual(s('farm.conf'), ['config.h', 'libfarm.a', 'main.o', 'oxcart', 'plough.o']);
  assert.deepEqual(s('cart.c'), ['cart.o', 'libfarm.a', 'oxcart']);
});
test('counts valid orders the same as trying them all', () => {
  const g = farm; let n = 0;
  const go = done => { if (done.size === g.n) { n++; return; } for (const t of made) if (!done.has(t) && !g.missing(t, done).length) go(new Set(done).add(t)); };
  go(new Set(g.names.map((_, i) => i).filter(i => !g.made[i])));
  assert.equal(g.orders(made), n);
});
test('schedules respect every arrow', () => {
  for (const j of [1, 2, 3]) {
    const p = farm.schedule(made, j, () => 1), end = new Map(p.tasks.map(t => [t.t, t.end]));
    assert.equal(p.tasks.length, made.length);
    for (const t of p.tasks) for (const d of farm.needs[t.t]) assert.ok((end.get(d) ?? 0) <= t.start);
  }
});
test('a loop is found, and what sits behind it is stuck', () => {
  const g = farm.with({ add: [['config.h', 'oxcart']] });
  assert.ok(g.loop.length > 1);
  g.loop.forEach((t, i) => assert.ok(g.needs[t].includes(g.loop[(i + 1) % g.loop.length])));
  assert.deepEqual(names(g, g.schedule(made, 1, () => 1).tasks.map(t => t.t)), ['cart.o']);
  assert.deepEqual(g.names, farm.names);
  assert.equal(farm.loop, null);
});
test('git matches real rebuild counts', () => {
  const d = JSON.parse(readFileSync(new URL('../src/git.json', import.meta.url)));
  const g = new Graph(d.names.map((name, i) => ({ name, made: i < d.n, needs: ((i < d.n ? d.deps[i] : d.src[i]) ?? []).map(x => d.names[x]) })));
  assert.equal(g.stale(g.index.get('strbuf.h')).length, 336);
  assert.equal(g.loop, null);
});
test('reads makefiles', () => {
  const { graph: g, skipped } = read('CC = gcc\nOBJ := a.o b.o\nOBJ += c.o\n.PHONY: all\nall: app # everything\napp: $(OBJ) \\\n  $(OBJ:.o=.d) | out\n\t$(CC) x: y\n%.o: %.c h.h\napp: X = 1\ninclude foo.mk\nz: $(wildcard *.c)\n');
  assert.deepEqual(names(g, g.needs[g.index.get('app')]), ['a.d', 'a.o', 'b.d', 'b.o', 'c.d', 'c.o', 'out']);
  assert.deepEqual(names(g, g.needs[g.index.get('a.o')]), ['a.c', 'h.h']);
  assert.ok(!g.index.has('.PHONY') && !g.index.has('X') && !g.index.has('y'));
  assert.deepEqual(skipped, ['include', '$(wildcard ...)']);
});
test('reads oxmake JSON and rejects nonsense', () => {
  const { graph: g } = read('{"goals":["a"],"targets":[{"name":"a","recipe":true,"deps":["b"],"order_only":["d"]},{"name":"b","recipe":false,"deps":[]}]}');
  assert.equal(g.n, 3); assert.equal(g.made[g.index.get('b')], false);
  assert.throws(() => read('hello'), /No rules/);
  assert.throws(() => read('{"a":1}'), /targets/);
  assert.ok(read('a: a').graph.loop);
});
