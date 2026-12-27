// Files as worlds, dependencies as strands of light, and an ox to do the building.
import * as THREE from 'three';
import { OrbitControls } from 'three/addons/controls/OrbitControls.js';
import { ox, flat } from '../ox.js';

const NOISE = `
float hash(vec3 p){ p = fract(p * vec3(.1031,.1030,.0973)); p += dot(p, p.yxz + 33.33); return fract((p.x + p.y) * p.z); }
float noise(vec3 p){ vec3 i = floor(p), f = fract(p); f = f*f*(3.-2.*f);
  return mix(mix(mix(hash(i),hash(i+vec3(1,0,0)),f.x),mix(hash(i+vec3(0,1,0)),hash(i+vec3(1,1,0)),f.x),f.y),
             mix(mix(hash(i+vec3(0,0,1)),hash(i+vec3(1,0,1)),f.x),mix(hash(i+vec3(0,1,1)),hash(i+vec3(1,1,1)),f.x),f.y),f.z); }
float fbm(vec3 p){ float a = .5, s = 0.; for(int i = 0; i < OCT; i++){ s += a * noise(p); p = p * 2.03 + 7.1; a *= .5; } return s; }`;
const ROCK = 0, PLANET = 1, GIANT = 2, STAR = 3;
const SKINS = [['#e2a53a', '#7d3f1c'], ['#a9cbe0', '#3f6d93'], ['#d0603c', '#6d1f1a'], ['#a5b86a', '#4c6a35'], ['#ead2a4', '#a0623c']];
const col = c => new THREE.Color(c);
let seed = 11;
const rnd = () => ((seed = Math.imul(seed ^ seed >>> 15, 0x2c1b3c6d) + 0x9e3779b9 | 0) >>> 0) / 2 ** 32;
const V = (x, y, z) => new THREE.Vector3(x, y, z);

/** Lay a small graph out by step: sources at one end, the finished thing at the other. */
function system(g, tall, turns) {
  const top = Math.max(1, ...g.level), rings = Array.from({ length: top + 1 }, () => []);
  g.level.forEach((l, i) => rings[l].push(i));
  const spread = Math.min(1, 9 / g.n * 1.6), gap = tall ? 4.9 : 5.7, at = [], ang = [];
  for (let l = top; l >= 0; l--) {
    const r = rings[l], pull = i => { const u = g.users[i].filter(x => ang[x] !== undefined); return u.length ? Math.atan2(u.reduce((s, x) => s + Math.sin(ang[x]), 0), u.reduce((s, x) => s + Math.cos(ang[x]), 0)) : 9; };
    r.sort((a, b) => pull(a) - pull(b) || a - b);
    const R = r.length === 1 ? 0 : Math.max(3.5, r.length * (.62 + .36 * spread));
    r.forEach((i, k) => {
      const a = ang[i] = k / r.length * Math.PI * 2 + turns[l], along = (l - top / 2) * gap;
      const u = Math.cos(a) * R, w = Math.sin(a) * R;
      at[i] = tall ? V(u * .92, along, w * .8) : V(along, u * .95, w);
    });
  }
  return at;
}
/** Turn the rings until no two worlds, or their names, sit on top of each other from where we look. */
function clear(g, tall, dir) {
  seed = 11;
  const right = V(0, 1, 0).cross(dir).normalize(), up = dir.clone().cross(right); let best, top = -1;
  for (let k = 0; k < 500; k++) {
    // names are wide and hang below, so sideways room counts for less
    const at = system(g, tall, g.names.map(() => rnd() * 6.283)), q = at.map(p => [p.dot(right) / 2.7, p.dot(up)]); let near = 9;
    for (let i = 0; i < q.length && near > top; i++) for (let j = 0; j < i; j++) near = Math.min(near, Math.hypot(q[i][0] - q[j][0], q[i][1] - q[j][1]));
    if (near > top) { top = near; best = at; }
  }
  return best;
}
/** A big graph is a galaxy: the finished thing in the middle, sources out on the rim. */
function galaxy(g) {
  const top = Math.max(1, ...g.level), at = [];
  for (let l = 0; l <= top; l++) {
    const r = g.names.map((_, i) => i).filter(i => g.level[i] === l);
    r.sort((a, b) => g.names[a].split('/').length - g.names[b].split('/').length || (g.names[a] < g.names[b] ? -1 : 1));
    const few = r.length < 5, base = (top - l) / top * 40;
    r.forEach((i, k) => {
      const t = k / r.length, R = l === top && few ? k * 3 : base + (few ? 0 : (rnd() + rnd()) * 6), arm = Math.floor(t * 3);
      const a = few ? t * Math.PI * 2 + l * 2 : (arm / 3 + (t * 3 - arm) * .27) * Math.PI * 2 - R * .062 + (rnd() - .5) * .16;
      at[i] = V(Math.cos(a) * R, few ? 0 : (rnd() + rnd() + rnd() - 1.5) * (1.5 + (40 - R) * .05), Math.sin(a) * R);
    });
  }
  return at;
}

export class Space {
  constructor(canvas, { low, calm }) {
    Object.assign(this, { canvas, low, calm, t: 0, graph: null, big: false, sel: -1, slow: 0, tier: 0 });
    const r = this.renderer = new THREE.WebGLRenderer({ canvas, antialias: true, powerPreference: 'high-performance' });
    r.setPixelRatio(Math.min(devicePixelRatio, low ? 1.5 : 2));
    this.scene = new THREE.Scene(); this.world = new THREE.Group(); this.scene.add(this.world);
    this.camera = new THREE.PerspectiveCamera(42, 1, .1, 900);
    const c = this.ctl = new OrbitControls(this.camera, canvas);
    Object.assign(c, { enableDamping: true, dampingFactor: .07, enablePan: false, rotateSpeed: .6, zoomSpeed: .7 });
    c.addEventListener('start', () => { this.touched = true; });
    this.sky(); this.scene.add(new THREE.HemisphereLight('#f3dfc8', '#5a2a35', 1.7));
    this.sun = new THREE.PointLight('#ffd9a0', 260, 0, 1.6); this.scene.add(this.sun);
    this.glow = new THREE.Sprite(new THREE.SpriteMaterial({ map: halo(), blending: THREE.AdditiveBlending, depthWrite: false, transparent: true, color: '#ffb84a' }));
    this.scene.add(this.glow);
    this.pickRing = new THREE.Mesh(new THREE.RingGeometry(1.2, 1.27, 64), new THREE.MeshBasicMaterial({ color: '#f6ebda', side: THREE.DoubleSide, transparent: true, depthTest: false }));
    this.pickRing.visible = false; this.scene.add(this.pickRing);
    this.herd(); this.dust();
  }
  sky() {
    const m = new THREE.ShaderMaterial({ side: THREE.BackSide, depthWrite: false, defines: { OCT: this.low ? 3 : 5 },
      vertexShader: 'varying vec3 d; void main(){ d = position; gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.); }',
      fragmentShader: `varying vec3 d; ${NOISE}
        void main(){ vec3 n = normalize(d); float band = exp(-pow((n.y + n.x * .45 - .1) * 2.4, 2.));
          float a = fbm(n * 3. + 4.), b = fbm(n * 6.5 + a * 2.);
          vec3 c = mix(vec3(.0085,.0016,.0036), vec3(.020,.0035,.0065), a);
          c += band * smoothstep(.36, .85, b) * vec3(.085,.017,.012) + band * smoothstep(.58, .95, a * b * 2.4) * vec3(.10,.052,.014);
          c *= 1. - band * .55 * smoothstep(.52, .75, fbm(n * 9. + 20.));
          gl_FragColor = vec4(c, 1.); #include <colorspace_fragment>
        }`.replace(' #include', '\n#include') });
    const s = this.back = new THREE.Group(); s.add(new THREE.Mesh(new THREE.SphereGeometry(400, 48, 32), m));
    const pos = [], size = [], tint = [], star = (v, z, c) => { pos.push(...v.setLength(380).toArray()); size.push(z); tint.push(...col(c).toArray()); };
    for (let i = 0; i < 2600; i++) {
      const u = rnd() * 2 - 1, a = rnd() * 6.283, q = Math.sqrt(1 - u * u);
      star(V(q * Math.cos(a), u, q * Math.sin(a)), 1.25 + rnd() ** 6 * 3.4, ['#f6ebda', '#ffd9a0', '#bfd6e4', '#e9a07a'][Math.floor(rnd() * 4)]);
    }
    // Taurus, the ox, where it really is: right ascension in hours, declination in degrees
    const T = { aldebaran: [4.599, 16.5, 5.5, '#ff9d5c'], elnath: [5.438, 28.6, 4.4], zeta: [5.627, 21.1, 3.8], ain: [4.477, 19.2, 3.6], delta: [4.382, 17.5, 3.5], gamma: [4.33, 15.6, 3.6], lambda: [4.011, 12.5, 3.6], xi: [3.453, 9.7, 3.4], omicron: [3.413, 9, 3.4], pleiades: [3.791, 24.1, 4.2, '#bfd6e4'] };
    const dir = ([ra, dec]) => { const x = -(ra - 4.5) * 15 * Math.PI / 180 * .72, y = (dec - 18) * Math.PI / 180 * .72;
      return V(Math.sin(x), Math.tan(y), -Math.cos(x)).applyAxisAngle(V(1, 0, 0), -.055).applyAxisAngle(V(0, 1, 0), .13); };
    for (const k in T) star(dir(T[k]), T[k][2], T[k][3] ?? '#f6ebda');
    const g = new THREE.BufferGeometry();
    g.setAttribute('position', new THREE.Float32BufferAttribute(pos, 3)); g.setAttribute('size', new THREE.Float32BufferAttribute(size, 1)); g.setAttribute('tint', new THREE.Float32BufferAttribute(tint, 3));
    s.add(new THREE.Points(g, new THREE.ShaderMaterial({ transparent: true, depthWrite: false, blending: THREE.AdditiveBlending, uniforms: { px: { value: this.renderer.getPixelRatio() } },
      vertexShader: 'uniform float px; attribute float size; attribute vec3 tint; varying vec3 c; void main(){ c = tint; gl_PointSize = size * px * 1.5; gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.); }',
      fragmentShader: 'varying vec3 c; void main(){ float d = length(gl_PointCoord - .5); gl_FragColor = vec4(c, smoothstep(.5, .05, d)); }' })));
    const L = [];
    for (const [a, b] of [['elnath', 'ain'], ['ain', 'delta'], ['delta', 'gamma'], ['gamma', 'aldebaran'], ['aldebaran', 'zeta'], ['gamma', 'lambda'], ['lambda', 'xi'], ['xi', 'omicron']]) L.push(dir(T[a]).setLength(379), dir(T[b]).setLength(379));
    s.add(new THREE.LineSegments(new THREE.BufferGeometry().setFromPoints(L), new THREE.LineBasicMaterial({ color: '#e9b03a', transparent: true, opacity: .5, depthWrite: false })));
    this.scene.add(s);
  }

  // ---- worlds and strands -----------------------------------------------------------------

  setGraph(g, { from, fresh } = {}) {
    const keep = from && this.pos, old = keep ? this.now.slice() : null;
    this.graph = g; this.big = g.n > 60;
    this.world.traverse(o => { o.geometry?.dispose(); }); this.world.clear();
    if (!keep) this.pos = this.big ? galaxy(g) : clear(g, this.tall, this.from());
    const n = g.n, root = keep ? this.star : g.roots().sort((a, b) => g.level[b] - g.level[a])[0] ?? g.level.indexOf(Math.max(...g.level));
    this.star = root; this.kind = []; this.size = [];
    const A = new Float32Array(n * 3), B = new Float32Array(n * 3), K = new Float32Array(n * 4);
    let skin = 0;
    for (let i = 0; i < n; i++) {
      const lib = /\.(a|so|jar|lib)$/.test(g.names[i]);
      const k = this.kind[i] = !g.made[i] ? ROCK : i === root ? STAR : lib ? GIANT : PLANET;
      const links = Math.sqrt(g.users[i].length + (g.made[i] ? 2 : 0));
      this.size[i] = this.big ? [.2 + Math.min(.75, links * .045), .34, .9, 2.6][k] : [.56, .92, 1.25, 1.75][k] * (n > 24 ? .72 : 1);
      const [a, b] = k === ROCK ? ['#b3a49f', '#5f4f52'] : k === STAR ? ['#ffd267', '#e2791f'] : k === GIANT ? ['#e9c48a', '#94492c'] : SKINS[this.big ? Math.abs(hashName(g.names[i])) % 5 : skin++ % 5];
      col(a).toArray(A, i * 3); col(b).toArray(B, i * 3);
      K.set([k, this.size[i], (i * 7.13) % 50, .1 + rnd() * .16], i * 4);
    }
    const geo = new THREE.InstancedBufferGeometry(), base = new THREE.IcosahedronGeometry(1, this.big ? (this.low ? 2 : 3) : 12);
    geo.setAttribute('position', base.attributes.position); geo.instanceCount = n;
    const inst = (k, a, s) => { const b = new THREE.InstancedBufferAttribute(a, s); geo.setAttribute(k, b); return b; };
    inst('iPos', new Float32Array(this.pos.flatMap(p => p.toArray())), 3); inst('iA', A, 3); inst('iB', B, 3); inst('iK', K, 4);
    // built, stale, faded, highlighted
    this.now = old ?? new Float32Array(n * 4); this.goal = old ? old.slice() : new Float32Array(n * 4); this.wait = new Float32Array(n);
    this.stateBuf = inst('iS', this.now, 4); this.stateBuf.setUsage(THREE.DynamicDrawUsage);
    this.u = { t: { value: this.t }, sun: { value: this.pos[root].clone() } };
    const m = new THREE.ShaderMaterial({ uniforms: this.u, defines: { OCT: this.big ? 2 : 4 },
      vertexShader: `${NOISE}
        attribute vec3 iPos, iA, iB; attribute vec4 iK, iS; uniform float t;
        varying vec3 q, w, nrm, cA, cB; varying vec4 st; flat varying vec4 kd;
        void main(){ kd = iK; st = iS; cA = iA; cB = iB; vec3 p = position;
          if (iK.x < .5) p *= .74 + .55 * noise(p * 1.35 + iK.z) + .12 * noise(p * 4. + iK.z);
          q = p; float a = t * iK.w + iK.z, c = cos(a), s = sin(a); mat3 R = mat3(c, 0., -s, 0., 1., 0., s, 0., c);
          nrm = R * position; float grow = iK.y * (1. + st.w * .06);
          w = R * p * grow + iPos; gl_Position = projectionMatrix * viewMatrix * vec4(w, 1.); }`,
      fragmentShader: `${NOISE}
        uniform float t; uniform vec3 sun; varying vec3 q, w, nrm, cA, cB; varying vec4 st; flat varying vec4 kd;
        void main(){ vec3 n = normalize(nrm), v = normalize(cameraPosition - w), l = normalize(sun - w);
          if (kd.x < .5) n = normalize(cross(dFdx(w), dFdy(w)));
          float z = kd.z, f; vec3 c;
          if (kd.x > 2.5) { f = fbm(q * 3.2 + vec3(0., t * .12, z)); c = mix(cB, cA, smoothstep(.25, .62, f)) * 1.12 + .25 * smoothstep(.55, .8, f); }
          else if (kd.x > 1.5) { f = fbm(vec3(q.x * 1.2, q.y * 7. + fbm(q * 2.) * 1.3, z)); c = mix(cB, cA, smoothstep(.25, .7, f)); }
          else if (kd.x > .5) { f = fbm(q * 1.9 + z); c = mix(cB, cA, smoothstep(.40, .56, f)); c = mix(c, vec3(.95,.90,.82), smoothstep(.74, .88, abs(q.y) + f * .18)); }
          else { f = noise(q * 5. + z); c = mix(cB, cA, f); }
          float face = max(dot(n, v), 0.), day = max(dot(n, l), 0.);
          vec3 lit = kd.x > 2.5 ? c * (.72 + .5 * face) : c * (.30 + .28 * face + .95 * day) + cA * pow(1. - face, 3.) * .5;
          // not built yet: a globe of wire
          vec2 g = vec2(atan(q.z, q.x) * 12. / 6.2832, asin(clamp(normalize(q).y, -1., 1.)) * 12. / 3.1416);
          vec2 e = abs(fract(g + .5) - .5) / fwidth(g); float wire = 1. - smoothstep(.6, 1.6, min(e.x, e.y));
          vec3 ghost = mix(vec3(.012,.003,.005), vec3(.42,.27,.21), wire * .8) + pow(1. - face, 2.5) * vec3(.40,.28,.25);
          vec3 o = mix(ghost, lit, st.x);
          // out of date: ash, with cracks
          float cr = 1. - smoothstep(.0, .055, abs(fbm(q * 2.6 + z + 3.) - .47));
          vec3 ash = vec3(dot(lit, vec3(.33))) * vec3(.62,.50,.50) + cr * vec3(1.0,.09,.04);
          o = mix(o, ash, st.y); o += st.w * pow(1. - face, 2.) * vec3(.9,.8,.62);
          o = mix(o, vec3(.020,.005,.008), st.z * .86);
          gl_FragColor = vec4(o, 1.);
          #include <colorspace_fragment>
        }` });
    const mesh = new THREE.Mesh(geo, m); mesh.frustumCulled = false; this.world.add(mesh);
    this.rings = [];
    if (!this.big) for (let i = 0; i < n; i++) if (this.kind[i] === GIANT) {
      const s = this.size[i], r = new THREE.Mesh(new THREE.RingGeometry(s * 1.4, s * 2.05, 90, 1), new THREE.ShaderMaterial({ side: THREE.DoubleSide, transparent: true, depthWrite: false, uniforms: { o: { value: 0 }, s: { value: s } },
        vertexShader: 'varying float r; void main(){ r = length(position.xy); gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.); }',
        fragmentShader: 'uniform float o, s; varying float r; void main(){ float k = r / s; float b = .5 + .5 * sin(k * 46.) * sin(k * 19.); gl_FragColor = vec4(mix(vec3(.62,.30,.18), vec3(.93,.80,.58), b), o * (.35 + .55 * b)); }' }));
      r.position.copy(this.pos[i]); r.rotation.set(1.25, .35, 0); r.userData.i = i; this.rings.push(r); this.world.add(r);
    }
    this.strands(g);
    if (!keep) { this.home(true); this.trail.fill(0); this.team.forEach(o => { o.at = null; }); }
    if (fresh) this.rest();
  }
  strands(g) {
    const E = g.edges, m = E.length, W = 256, H = Math.max(1, Math.ceil(m / W));
    this.eNow = new Float32Array(W * H * 4); this.eGoal = new Float32Array(W * H * 4); this.eWait = new Float32Array(m);
    this.eTex = new THREE.DataTexture(this.eNow, W, H, THREE.RGBAFormat, THREE.FloatType); this.eTex.needsUpdate = true;
    const P = [], Ea = [], U = [], len = [], S = this.big ? 7 : 26, tube = !this.big, mid = new THREE.Vector3();
    const curve = ([a, b]) => {
      const p = this.pos[a], q = this.pos[b], d = p.distanceTo(q), dir = q.clone().sub(p).normalize();
      mid.copy(p).add(q).multiplyScalar(.5);
      const back = !this.big && (this.tall ? p.y > q.y : p.x > q.x);
      const out = this.big ? V(-mid.x, d * .5, -mid.z).multiplyScalar(.22) : mid.clone().sub(dir.clone().multiplyScalar(mid.dot(dir))).setLength(.6 + d * .09);
      // an arrow that runs backwards takes the long way round, so a loop looks like one
      if (back) out.set(0, this.tall ? 0 : -7.5, this.tall ? 7 : 3).add(this.tall ? V(-3, 0, 0) : V(0, 0, 0));
      const c = new THREE.QuadraticBezierCurve3(p, mid.clone().add(out).clone(), q);
      const pad = this.big ? 0 : .16;
      return { c, a: Math.min(.4, (this.size[a] + pad) / d), b: 1 - Math.min(.4, (this.size[b] + pad + (tube ? .3 : 0)) / d), d };
    };
    E.forEach((e, k) => {
      const { c, a, b, d } = curve(e), pts = [];
      for (let i = 0; i <= S; i++) pts.push(c.getPoint(a + (b - a) * i / S));
      if (!tube) { for (let i = 0; i < S; i++) for (const j of [i, i + 1]) { P.push(...pts[j].toArray()); Ea.push(k); U.push(j / S); len.push(d); } return; }
      const add = (geo, u) => { const q = geo.toNonIndexed().attributes; for (let i = 0; i < q.position.count; i++) { P.push(q.position.getX(i), q.position.getY(i), q.position.getZ(i)); Ea.push(k); U.push(u ?? q.uv.getX(i)); len.push(d); } geo.dispose(); };
      add(new THREE.TubeGeometry(new THREE.CatmullRomCurve3(pts), S, .042, 6));
      const cone = new THREE.ConeGeometry(.17, .42, 10), t = pts[S].clone().sub(pts[S - 1]).normalize();
      cone.applyQuaternion(new THREE.Quaternion().setFromUnitVectors(V(0, 1, 0), t)); const h = pts[S].clone().addScaledVector(t, .1); cone.translate(h.x, h.y, h.z); add(cone, 1);
    });
    const geo = new THREE.BufferGeometry();
    geo.setAttribute('position', new THREE.Float32BufferAttribute(P, 3)); geo.setAttribute('e', new THREE.Float32BufferAttribute(Ea, 1)); geo.setAttribute('u', new THREE.Float32BufferAttribute(U, 1)); geo.setAttribute('len', new THREE.Float32BufferAttribute(len, 1));
    const mat = new THREE.ShaderMaterial({ transparent: true, depthWrite: false, blending: this.big ? THREE.AdditiveBlending : THREE.NormalBlending, uniforms: { t: this.u.t, s: { value: this.eTex }, still: { value: this.calm ? 1 : 0 } },
      vertexShader: `attribute float e, u, len; uniform sampler2D s; varying vec4 c; varying float vu; varying float vl;
        void main(){ c = texelFetch(s, ivec2(int(mod(e + .5, ${W}.)), int(e + .5) / ${W}), 0); vu = u; vl = len; gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.); if (c.a < .004) gl_Position = vec4(2., 2., 2., 1.); }`,
      fragmentShader: `uniform float t, still; varying vec4 c; varying float vu, vl;
        void main(){ float p = fract(vu * vl * .22 - t * .42); float pulse = still > .5 ? 0. : smoothstep(.72, .98, p) * (1. - smoothstep(.98, 1., p));
          gl_FragColor = vec4(c.rgb + pulse * vec3(.55,.48,.36) * step(.3, c.a), c.a * (.78 + .22 * pulse));
          #include <colorspace_fragment>
        }` });
    const mesh = tube ? new THREE.Mesh(geo, mat) : new THREE.LineSegments(geo, mat); mesh.frustumCulled = false; mesh.renderOrder = 1; this.world.add(mesh);
  }
  /** Set one world: any of built, stale, dim, hot. `delay` in seconds lets a change travel. */
  node(i, s, delay = 0) {
    ['built', 'stale', 'dim', 'hot'].forEach((k, j) => { if (s[k] !== undefined) this.goal[i * 4 + j] = +s[k]; });
    this.wait[i] = this.calm ? 0 : delay;
  }
  edge(k, color, alpha, delay = 0) { const c = col(color); this.eGoal.set([c.r, c.g, c.b, alpha], k * 4); this.eWait[k] = this.calm ? 0 : delay; this.eBusy = true; }
  select(i) { this.sel = i; this.pickRing.visible = i >= 0; }

  // ---- the ox -----------------------------------------------------------------------------

  herd() {
    const { body, leg } = ox(), glass = new THREE.MeshPhongMaterial({ color: '#bfe0ee', transparent: true, opacity: .26, shininess: 120, specular: '#ffffff', depthWrite: false });
    this.team = Array.from({ length: 3 }, () => {
      const g = new THREE.Group(), legs = [[.42, .2, 0], [.42, -.2, Math.PI], [-.5, .2, Math.PI], [-.5, -.2, 0]].map(([x, z, p]) => { const l = new THREE.Mesh(leg, flat()); l.position.set(x, .77, z); l.userData.p = p; return l; });
      const dome = new THREE.Mesh(new THREE.SphereGeometry(.62, 24, 18), glass); dome.position.set(1.1, 1.12, 0);
      const collar = new THREE.Mesh(new THREE.TorusGeometry(.35, .055, 8, 24), new THREE.MeshLambertMaterial({ color: '#f6ebda' })); collar.position.set(.66, .98, 0); collar.rotation.set(0, Math.PI / 2 - .5, 0);
      const tank = new THREE.Mesh(new THREE.CapsuleGeometry(.13, .4, 4, 10), new THREE.MeshLambertMaterial({ color: '#f6ebda' })); tank.rotation.z = Math.PI / 2; tank.position.set(-.18, 1.42, .16);
      const tank2 = tank.clone(); tank2.position.z = -.16;
      g.add(new THREE.Mesh(body, flat()), ...legs, collar, tank, tank2, dome); g.visible = false; this.scene.add(g);
      return { g, legs, p: new THREE.Vector3(), a: 0, at: null, from: V(0, 0, 0), to: V(0, 0, 0), k: 1, dur: 1, busy: false, walk: 0 };
    });
  }
  stand(i) { const p = this.pos[i].clone(); p.y += this.size[i] * .97; return p; }
  /** Show `n` oxen, waiting near the sources. */
  rest(n = 1) {
    const s = this.oxScale = this.big ? 1.6 : .92;
    this.team.forEach((o, k) => {
      o.g.visible = k < n; o.busy = false; o.g.scale.setScalar(s);
      const lo = Math.min(...this.pos.map(p => this.tall ? p.y : p.x));
      const p = this.big ? V(12 + k * 4, 9, 30) : this.tall ? V(-4.6 + (k % 2) * 9.4, lo + 3 + (k >> 1) * 5, 2) : V(lo + 1 + k * 4, -6.6, 4);
      if (!o.at) { o.p.copy(p); o.at = 'rest'; }
      this.fly(k, p, 1);
    });
  }
  fly(k, p, dur) { const o = this.team[k]; o.from.copy(o.p); o.to.copy(p); o.k = 0; o.dur = this.calm ? .01 : dur; o.busy = false; }
  work(k, i, dur = .8) { const o = this.team[k]; o.g.visible = true; this.fly(k, this.stand(i), dur); o.busy = true; }
  dust() {
    const N = this.dn = 500; this.trail = new Float32Array(N); this.dHead = 0;
    const g = new THREE.BufferGeometry(); this.dPos = new Float32Array(N * 3);
    g.setAttribute('position', new THREE.BufferAttribute(this.dPos, 3)); g.setAttribute('life', new THREE.BufferAttribute(this.trail, 1));
    this.dMesh = new THREE.Points(g, new THREE.ShaderMaterial({ transparent: true, depthWrite: false, blending: THREE.AdditiveBlending, uniforms: { px: { value: this.renderer.getPixelRatio() } },
      vertexShader: 'uniform float px; attribute float life; varying float l; void main(){ l = life; vec4 p = modelViewMatrix * vec4(position, 1.); gl_PointSize = px * (1. + l * 2.5) * 34. / -p.z; gl_Position = projectionMatrix * p; if (l <= 0.) gl_Position = vec4(2.); }',
      fragmentShader: 'varying float l; void main(){ float d = length(gl_PointCoord - .5); gl_FragColor = vec4(mix(vec3(.75,.25,.12), vec3(1.,.82,.42), l), l * smoothstep(.5, .1, d)); }' }));
    this.dMesh.frustumCulled = false; this.scene.add(this.dMesh);
  }

  // ---- camera, picking, frame -------------------------------------------------------------

  resize() {
    const w = this.canvas.clientWidth, h = this.canvas.clientHeight; if (!w || !h) return false;
    const tall = w / h < .95, turned = this.tall !== undefined && tall !== this.tall; this.tall = tall;
    this.renderer.setSize(w, h, false); this.camera.aspect = w / h; this.camera.updateProjectionMatrix();
    if (this.graph && !this.touched) this.home(true);
    return turned;
  }
  from() { return (this.big ? V(.35, .85, 1) : this.tall ? V(.42, .1, 1) : V(.36, .30, 1)).normalize(); }
  /** Frame the whole graph. */
  home(jump) {
    if (!this.pos) return;
    this.touched = false;
    const dir = this.from();
    const c = new THREE.Vector3(), box = new THREE.Box3().setFromPoints(this.pos); box.getCenter(c); if (this.big) c.set(0, 0, 0); else if (!this.tall) c.y -= .8;
    const right = V(0, 1, 0).cross(dir).normalize(), up = dir.clone().cross(right), th = Math.tan(this.camera.fov * Math.PI / 360), pad = this.big ? 1 : 1.9;
    let d = 0;
    this.pos.forEach((p, i) => { const v = p.clone().sub(c), z = v.dot(dir), r = this.size[i] + pad;
      d = Math.max(d, z + (Math.abs(v.dot(right)) + r) / (th * this.camera.aspect), z + (Math.abs(v.dot(up)) + r) / th); });
    if (this.big) d *= this.tall ? 1 : .97;
    this.ctl.minDistance = 4; this.ctl.maxDistance = d * 2.2;
    this.view = { p: c.clone().addScaledVector(dir, d), c };
    if (jump || this.calm) { this.camera.position.copy(this.view.p); this.ctl.target.copy(c); this.view = null; this.ctl.update(); }
  }
  project(i, lift = 0) {
    const p = this.pos[i].clone(); p.y += lift; const v = p.clone().applyMatrix4(this.camera.matrixWorldInverse), s = this.size[i] * this.canvas.clientHeight / (2 * Math.tan(this.camera.fov * Math.PI / 360) * -v.z);
    p.project(this.camera);
    return { x: (p.x + 1) / 2 * this.canvas.clientWidth, y: (1 - p.y) / 2 * this.canvas.clientHeight, r: s, z: -v.z, on: v.z < 0 };
  }
  pick(x, y, reach = 10) {
    let best = -1, z = Infinity;
    for (let i = 0; i < this.graph.n; i++) {
      const p = this.project(i); if (!p.on) continue;
      const d = Math.hypot(p.x - x, p.y - y);
      if (d <= Math.max(p.r, reach) && p.z - (d < p.r ? 100 : 0) < z) { z = p.z - (d < p.r ? 100 : 0); best = i; }
    }
    return best;
  }
  step(dt) {
    this.t += dt; const k = 1 - Math.exp(-dt * (this.calm ? 60 : 5));
    this.u.t.value = this.calm ? 0 : this.t;
    for (let i = 0; i < this.graph.n; i++) {
      if (this.wait[i] > 0) { this.wait[i] -= dt; continue; }
      for (let j = i * 4; j < i * 4 + 4; j++) this.now[j] += (this.goal[j] - this.now[j]) * k;
    }
    this.stateBuf.needsUpdate = true;
    if (this.eBusy) {
      let left = 0;
      for (let e = 0; e < this.eWait.length; e++) {
        if (this.eWait[e] > 0) { this.eWait[e] -= dt; left = 1; continue; }
        for (let j = e * 4; j < e * 4 + 4; j++) { const d = this.eGoal[j] - this.eNow[j]; if (Math.abs(d) > .002) { this.eNow[j] += d * k; left = 1; } else this.eNow[j] = this.eGoal[j]; }
      }
      this.eTex.needsUpdate = true; this.eBusy = !!left;
    }
    const built = this.now[this.star * 4] * (1 - this.now[this.star * 4 + 2] * .8) * (1 - this.now[this.star * 4 + 1]), s = this.size[this.star];
    this.sun.position.copy(this.pos[this.star]); this.sun.intensity = (this.big ? 2600 : 260) * (.25 + .75 * built);
    this.glow.position.copy(this.pos[this.star]); this.glow.scale.setScalar(s * 6.2); this.glow.material.opacity = built * .75;
    for (const r of this.rings) { const j = r.userData.i * 4; r.material.uniforms.o.value = (.12 + .88 * this.now[j]) * (1 - this.now[j + 2] * .85) * (1 - this.now[j + 1] * .55); }
    if (this.view) { const q = 1 - Math.exp(-dt * 3); this.camera.position.lerp(this.view.p, q); this.ctl.target.lerp(this.view.c, q); if (this.camera.position.distanceTo(this.view.p) < .05 || this.touched) this.view = null; }
    this.ctl.update(); this.back.position.copy(this.camera.position); this.camera.updateMatrixWorld();
    if (this.sel >= 0) { const r = this.pickRing; r.position.copy(this.pos[this.sel]); r.quaternion.copy(this.camera.quaternion); r.scale.setScalar(this.size[this.sel] * (this.big ? 1.5 : 1.12)); }
    this.team.forEach((o, i) => this.move(o, i, dt));
    for (let i = 0; i < this.dn; i++) if (this.trail[i] > 0) this.trail[i] -= dt * .42;
    this.dMesh.geometry.attributes.life.needsUpdate = this.dMesh.geometry.attributes.position.needsUpdate = true;
  }
  move(o, n, dt) {
    if (!o.g.visible) return;
    const old = o.p.clone(), idle = this.calm ? 0 : Math.sin(this.t * 1.1 + n * 2);
    if (o.k < 1) {
      o.k = Math.min(1, o.k + dt / o.dur); const e = o.k * o.k * (3 - 2 * o.k), d = o.from.distanceTo(o.to);
      o.p.lerpVectors(o.from, o.to, e); o.p.y += Math.sin(e * Math.PI) * Math.min(3, d * .22);
    }
    const v = o.p.clone().sub(old), going = v.length() > .004;
    let a = going ? Math.atan2(-v.z, v.x) : o.busy ? o.a + dt * 1.1 : o.a;
    a = Math.atan2(Math.sin(a - o.a), Math.cos(a - o.a)); o.a += a * Math.min(1, dt * (going ? 9 : 60));
    o.walk += dt * (o.busy ? 9 : 2.5);
    o.g.position.copy(o.p); if (!o.busy) o.g.position.y += idle * .22;
    o.g.rotation.set(o.busy ? 0 : idle * .06, o.a, going ? Math.max(-.5, Math.min(.5, v.y / (v.length() + .001) * .5)) : 0);
    for (const l of o.legs) l.rotation.z = Math.sin(o.walk + l.userData.p) * (o.busy && !going ? .5 : .22);
    if ((going || o.busy) && !this.calm) for (let i = 0; i < 2; i++) {
      const j = this.dHead = (this.dHead + 1) % this.dn, s = this.oxScale;
      this.dPos.set([o.g.position.x - Math.cos(o.a) * 1.4 * s + (Math.random() - .5) * .3, o.g.position.y + .12 + (Math.random() - .5) * .2, o.g.position.z + Math.sin(o.a) * 1.4 * s + (Math.random() - .5) * .3], j * 3); this.trail[j] = 1;
    }
  }
  pace(ms) {
    this.slow = this.slow * .95 + (ms > 24 ? .05 : 0); if (this.slow < .6 || this.tier > 1) return;
    this.slow = 0; this.renderer.setPixelRatio(Math.min(devicePixelRatio, [1.25, .85][this.tier++])); this.renderer.setSize(this.canvas.clientWidth, this.canvas.clientHeight, false);
  }
  draw() { this.renderer.render(this.scene, this.camera); }
}
const hashName = s => { let h = 7; for (const c of s) h = Math.imul(h, 31) + c.charCodeAt(0) | 0; return h; };
function halo() {
  const c = document.createElement('canvas'); c.width = c.height = 256; const x = c.getContext('2d'), g = x.createRadialGradient(128, 128, 20, 128, 128, 128);
  g.addColorStop(0, 'rgba(255,215,140,.95)'); g.addColorStop(.3, 'rgba(255,170,70,.42)'); g.addColorStop(.6, 'rgba(220,90,40,.12)'); g.addColorStop(1, 'rgba(120,20,20,0)');
  x.fillStyle = g; x.fillRect(0, 0, 256, 256); const t = new THREE.CanvasTexture(c); t.colorSpace = THREE.SRGBColorSpace; return t;
}
