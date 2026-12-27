// The teaching project. It is real: the same makefile was built with oxmake to check every claim on the page.
import { read } from './graph.js';
import git from '../git.json';
import { Graph } from './graph.js';

export const MAKEFILE = `oxcart: main.o libfarm.a
libfarm.a: plough.o cart.o
main.o:   main.c   yoke.h config.h
plough.o: plough.c yoke.h config.h
cart.o:   cart.c   yoke.h
config.h: farm.conf
`;
export const farm = read(MAKEFILE).graph;
/** Made-up seconds per step, so the arithmetic stays easy. */
export const seconds = { 'config.h': 1, 'main.o': 2, 'plough.o': 3, 'cart.o': 2, 'libfarm.a': 1, oxcart: 1 };

export const galaxy = () => new Graph(git.names.map((name, i) => ({ name, made: i < git.n, needs: ((i < git.n ? git.deps[i] : git.src[i]) ?? []).map(d => git.names[d]) })));
