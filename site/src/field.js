import * as THREE from 'three';
import { mergeGeometries, mergeVertices } from 'three/addons/utils/BufferGeometryUtils.js';
import { N, GIT, ms } from './build.js';

export const COLS = 28, ROWS = 16;
const CW = 1.55, RH = 1.6, W = COLS * CW, D = ROWS * RH;
const SKY = '#bfd6e4';

// Plot order follows the plough: left to right, then back again. `git` itself is the barn.
export const order = [];
{ let k = 0; for (let i = 0; i < N; i++) order[i] = i === GIT ? N - 1 : k++; }
const at = i => {
  const o = order[i], r = Math.floor(o / COLS), c = o % COLS;
  return [((r % 2 ? COLS - 1 - c : c) + .5) * CW - W / 2, (r + .5) * RH - D / 2, r];
};
const plotAt = []; for (let i = 0; i < N; i++) plotAt[order[i]] = i;
export const BARN = new THREE.Vector3(W / 2 + 5.2, 0, -D / 2 + 4);
export const SIGN = new THREE.Vector3(-W / 2 + 6.5, 0, D / 2 + 1.6);

let seed = 7;
const rnd = () => ((seed = Math.imul(seed ^ seed >>> 15, 0x2c1b3c6d) + 0x9e3779b9 | 0) >>> 0) / 2 ** 32;

function paint(g, color) {
  g = g.index ? g.toNonIndexed() : g;
  g.deleteAttribute('uv');
  const c = new THREE.Color(color), n = g.attributes.position.count, a = new Float32Array(n * 3);
  for (let i = 0; i < n; i++) c.toArray(a, i * 3);
  g.setAttribute('color', new THREE.BufferAttribute(a, 3));
  return g;
}
const put = (g, x, y, z, rx = 0, ry = 0, rz = 0) => g.applyMatrix4(new THREE.Matrix4().compose(
  new THREE.Vector3(x, y, z), new THREE.Quaternion().setFromEuler(new THREE.Euler(rx, ry, rz)), new THREE.Vector3(1, 1, 1)));
const box = (w, h, d) => new THREE.BoxGeometry(w, h, d);
const blob = (x, y, z, d = 2) => new THREE.IcosahedronGeometry(1, d).scale(x, y, z);
const flat = o => new THREE.MeshLambertMaterial({ vertexColors: true, flatShading: true, ...o });

function wheat(state, per) {
  const stalk = paint(new THREE.CylinderGeometry(.011, .018, .8, 3, 2, true).translate(0, .4, 0), '#e0ab3a');
  const ear = paint(new THREE.CylinderGeometry(.012, .042, .3, 5, 1, true).translate(0, .93, 0), '#ffc53d');
  const leaf = paint(put(new THREE.PlaneGeometry(.035, .42, 1, 1).translate(0, .21, 0), .0, .28, 0, 0, 0, -.7), '#c9a83c');
  const awn = paint(new THREE.ConeGeometry(.05, .3, 3, 1, true).rotateX(Math.PI).translate(0, 1.14, 0), '#ffe08a');
  const base = mergeGeometries([stalk, ear, leaf, awn]);
  const g = new THREE.InstancedBufferGeometry();
  for (const k in base.attributes) g.setAttribute(k, base.attributes[k]);
  const off = [], plot = [];
  // stalk by stalk, so drawing fewer instances thins every patch evenly
  for (let k = 0; k < per; k++) {
    for (let i = 0; i < N; i++) {
      if (i === GIT) continue;
      const [x, z] = at(i);
      const row = k % 3;
      off.push(x + (rnd() - .5) * CW * .96, z + (row - 1) * RH / 3 + (rnd() - .5) * .24, rnd() * 6.283, .8 + rnd() * .4);
      plot.push(i);
    }
  }
  g.setAttribute('aOff', new THREE.InstancedBufferAttribute(new Float32Array(off), 4));
  g.setAttribute('aPlot', new THREE.InstancedBufferAttribute(new Float32Array(plot), 1));
  g.instanceCount = plot.length;
  const time = { value: 0 };
  const patch = s => {
    s.uniforms.uState = { value: state }; s.uniforms.uTime = time;
    s.vertexShader = s.vertexShader.replace('#include <common>', `#include <common>
      attribute vec4 aOff; attribute float aPlot; uniform sampler2D uState; uniform float uTime; varying vec4 vS;`)
      .replace('#include <begin_vertex>', `
      vec4 st = texelFetch(uState, ivec2(int(aPlot), 0), 0); vS = st;
      float ca = cos(aOff.z), sa = sin(aOff.z);
      vec3 transformed = position; transformed.xz = mat2(ca, sa, -sa, ca) * transformed.xz;
      float grow = st.r * aOff.w;
      transformed.y *= grow * st.a; transformed.xz *= .35 + .65 * grow;
      float h = transformed.y;
      float gust = sin(aOff.x * .35 + uTime * 1.3) * .5 + sin(aOff.x * .9 - aOff.y * .5 + uTime * 2.1) * .22;
      transformed.x += (gust * .13 + .05) * h * h + st.g * h * .5; transformed.y *= 1. - st.g * .35;
      transformed.z += sin(aOff.z * 5. + uTime * 1.7) * .035 * h;
      transformed.xz += aOff.xy;`);
    if (s.fragmentShader.includes('#include <color_fragment>'))
      s.fragmentShader = s.fragmentShader.replace('#include <common>', '#include <common>\nvarying vec4 vS;')
        .replace('#include <color_fragment>', `#include <color_fragment>
        diffuseColor.rgb = mix(vec3(.36,.50,.12), diffuseColor.rgb, smoothstep(.25, 1., vS.r));
        diffuseColor.rgb = mix(diffuseColor.rgb, vec3(.33,.26,.24), vS.g);
        diffuseColor.rgb = mix(diffuseColor.rgb, vec3(1.,.95,.75), vS.b * .6);`);
  };
  const m = new THREE.MeshLambertMaterial({ vertexColors: true, side: THREE.DoubleSide });
  m.onBeforeCompile = patch;
  const mesh = new THREE.Mesh(g, m);
  mesh.customDepthMaterial = new THREE.MeshDepthMaterial({ side: THREE.DoubleSide });
  mesh.customDepthMaterial.onBeforeCompile = patch;
  mesh.frustumCulled = false; mesh.castShadow = true; mesh.receiveShadow = true;
  mesh.userData.time = time; mesh.userData.full = plot.length;
  return mesh;
}

function soil(state) {
  const g = new THREE.PlaneGeometry(W + 1.6, D + 1.2, 90, 400).rotateX(-Math.PI / 2), p = g.attributes.position;
  for (let i = 0; i < p.count; i++) {
    const x = p.getX(i), z = p.getZ(i);
    const edge = Math.min(1, (W / 2 + .8 - Math.abs(x)) / .8, (D / 2 + .6 - Math.abs(z)) / .5);
    const ridge = Math.cos((z + D / 2) / RH * 3 * 2 * Math.PI + Math.sin(x * .6) * .25);
    p.setY(i, edge * (.05 + ridge * -.075 + Math.sin(x * 9 + z * 31) * .012 + Math.sin(x * 23 - z * 17) * .01));
  }
  g.computeVertexNormals();
  const m = new THREE.MeshLambertMaterial({ color: '#ffffff' });
  m.onBeforeCompile = s => {
    s.uniforms.uState = { value: state };
    s.uniforms.uOrder = { value: orderTex() };
    s.vertexShader = s.vertexShader.replace('#include <common>', '#include <common>\nvarying vec3 vP;')
      .replace('#include <begin_vertex>', '#include <begin_vertex>\nvP = position;');
    s.fragmentShader = s.fragmentShader.replace('#include <common>', `#include <common>
      varying vec3 vP; uniform sampler2D uState, uOrder;`)
      .replace('#include <color_fragment>', `
      vec2 q = vec2((vP.x + ${(W / 2).toFixed(3)}) / ${CW}, (vP.z + ${(D / 2).toFixed(3)}) / ${RH});
      q = clamp(q, vec2(0.), vec2(${COLS - .01}, ${ROWS - .01}));
      vec4 st = texelFetch(uState, ivec2(int(texelFetch(uOrder, ivec2(q), 0).r + .5), 0), 0);
      vec3 dry = vec3(.36,.20,.15), wet = vec3(.17,.028,.035);
      diffuseColor.rgb = mix(dry, wet, smoothstep(.0, .25, st.r));
      diffuseColor.rgb = mix(diffuseColor.rgb, vec3(.34,.27,.25), st.g);
      diffuseColor.rgb = mix(diffuseColor.rgb, vec3(.8,.5,.2), st.b * .5);
      diffuseColor.rgb *= .82 + .36 * smoothstep(-.05, .12, vP.y);`);
  };
  const mesh = new THREE.Mesh(g, m); mesh.receiveShadow = true;
  return mesh;
}
function orderTex() {
  const a = new Float32Array(COLS * ROWS);
  for (let r = 0; r < ROWS; r++) for (let c = 0; c < COLS; c++)
    a[r * COLS + c] = plotAt[r * COLS + (r % 2 ? COLS - 1 - c : c)];
  const t = new THREE.DataTexture(a, COLS, ROWS, THREE.RedFormat, THREE.FloatType); t.needsUpdate = true;
  return t;
}

const noise = (x, z) => Math.sin(x * .031 + 1) * Math.cos(z * .043) + .5 * Math.sin(x * .083 + z * .061) + .25 * Math.sin(x * .19 - z * .13);
const height = (x, z) => {
  const d = Math.max(Math.abs(x) - W / 2 - 9, Math.abs(z) - D / 2 - 5, 0);
  return -.06 + Math.min(1, d / 45) ** 1.6 * (3.2 + noise(x, z) * 3.4) * (z > 0 ? .25 : 1);
};
function land() {
  const g = new THREE.PlaneGeometry(420, 300, 140, 100).rotateX(-Math.PI / 2).translate(0, 0, -40).toNonIndexed();
  const p = g.attributes.position;
  for (let i = 0; i < p.count; i++) p.setY(i, height(p.getX(i), p.getZ(i)));
  g.deleteAttribute('uv'); g.deleteAttribute('normal');
  const lm = new THREE.MeshLambertMaterial({ color: '#ffffff' });
  lm.onBeforeCompile = s => {
    s.vertexShader = s.vertexShader.replace('#include <common>', '#include <common>\nvarying vec3 vP;').replace('#include <begin_vertex>', '#include <begin_vertex>\nvP = position;');
    s.fragmentShader = s.fragmentShader.replace('#include <common>', '#include <common>\nvarying vec3 vP;').replace('#include <color_fragment>', `
      // neighbouring farms: a few big fields, each with its own crop and direction
      vec2 g = mat2(.94, .34, -.34, .94) * vP.xz + vec2(9., 4.);
      float rowN = floor(g.y / 24.); vec2 id = vec2(floor((g.x + rowN * 17.) / 38.), rowN);
      vec2 f = vec2(fract((g.x + rowN * 17.) / 38.) * 38., fract(g.y / 24.) * 24.);
      float h = fract(sin(dot(id, vec2(12.99, 78.23))) * 43758.5);
      vec3 c = h < .3 ? vec3(.36,.44,.10) : h < .55 ? vec3(.47,.50,.13) : h < .78 ? vec3(.66,.50,.14) : vec3(.27,.38,.10);
      float line = h < .55 ? f.y : f.x;
      c *= .95 + .07 * smoothstep(-.3, .3, sin(line * 3.6));
      float edge = min(min(f.x, 38. - f.x), min(f.y, 24. - f.y));
      c = mix(vec3(.17,.26,.08), c, smoothstep(.25, .6, edge));
      float home = max(abs(vP.x) - ${(W / 2 + 10).toFixed(1)}, abs(vP.z - 3.) - ${(D / 2 + 8).toFixed(1)});
      c = mix(vec3(.40,.47,.12), c, smoothstep(-.2, .3, home));
      diffuseColor.rgb = c;`);
  };
  const mesh = new THREE.Mesh(mergeVertices(g), lm); mesh.geometry.computeVertexNormals(); mesh.receiveShadow = true;
  const parts = [];
  for (let i = 0; i < 150; i++) {
    const x = (rnd() - .5) * 240, z = -D / 2 - 14 - rnd() * 90, s = 1 + rnd() * 1.3, y = height(x, z);
    if (Math.abs(x - BARN.x) < 6 && z > -30) continue;
    parts.push(paint(blob(1.1 * s, 1.5 * s, 1.1 * s, 1).translate(x, y + 1.9 * s, z), ['#59753f', '#6c8544', '#4b6a3e'][i % 3]));
    parts.push(paint(new THREE.CylinderGeometry(.15 * s, .2 * s, 1.2 * s, 5).translate(x, y + .4 * s, z), '#5a3a2a'));
  }
  const trees = new THREE.Mesh(mergeGeometries(parts), flat());
  const grp = new THREE.Group(); grp.add(mesh, trees);
  return grp;
}

function ox() {
  const coat = '#8f3d22', dark = '#6d2a18', cream = '#e9d9bd', horn = '#f3ead6', wood = '#a87a45', iron = '#3d3f49';
  // Built facing +x. Two in the yoke would hide each other from here, so one ox pulls.
  const body = mergeGeometries([
    paint(put(blob(.72, .39, .34), 0, .92, 0), coat), paint(put(blob(.4, .42, .35), .42, 1.0, 0), coat),
    paint(put(blob(.36, .36, .33), -.48, .95, 0), coat), paint(put(blob(.26, .2, .2), .5, 1.32, 0), dark),
    paint(put(blob(.34, .24, .2), .82, 1.12, 0, 0, 0, -.25), coat), paint(put(blob(.26, .2, .19), 1.08, 1.0, 0, 0, 0, -.5), dark),
    paint(put(blob(.13, .13, .15), 1.27, .86, 0), cream), paint(put(blob(.12, .19, .09), .72, .78, 0), dark),
    paint(put(blob(.05, .09, .15), .98, 1.13, .25, .4), dark), paint(put(blob(.05, .09, .15), .98, 1.13, -.25, -.4), dark),
    ...[1, -1].flatMap(s => [
      paint(put(new THREE.CylinderGeometry(.045, .06, .3, 6), 1.03, 1.24, .24 * s, 1.25 * s), horn),
      paint(put(new THREE.ConeGeometry(.045, .3, 6), 1.09, 1.4, .4 * s, .25 * s, 0, -.25), horn),
      paint(put(blob(.025, .03, .02, 1), 1.17, 1.07, .16 * s), '#1c0a0a')]),
    paint(put(box(.05, .5, .05), -.84, .85, 0, 0, 0, -.12), dark), paint(put(blob(.06, .12, .06, 1), -.87, .56, 0), '#3b150f'),
    paint(put(box(.12, .1, .78), .62, 1.5, 0), wood), paint(put(new THREE.TorusGeometry(.33, .025, 5, 14), .66, 1.17, 0, 0, Math.PI / 2), wood),
    // plough
    paint(put(box(2.05, .06, .06), -.42, 1.02, .38, 0, 0, .33), wood), paint(put(box(2.05, .06, .06), -.42, 1.02, -.38, 0, 0, .33), wood),
    paint(put(box(.08, .08, .84), -1.38, .7, 0), wood), paint(put(box(.9, .1, .1), -1.62, .42, 0, 0, 0, -.35), wood),
    paint(put(new THREE.ConeGeometry(.2, .62, 4), -1.35, .12, 0, 0, 0, -1.9), iron),
    paint(put(box(.75, .05, .05), -2.05, .82, .2, 0, 0, -.7), wood), paint(put(box(.75, .05, .05), -2.05, .82, -.2, 0, 0, -.7), wood),
  ]);
  const leg = mergeGeometries([paint(new THREE.CylinderGeometry(.11, .07, .5, 6).translate(0, -.22, 0), coat),
    paint(new THREE.CylinderGeometry(.06, .06, .3, 6).translate(0, -.55, 0), cream), paint(box(.16, .1, .14).translate(.02, -.72, 0), '#2c1512')]);
  return { body, leg };
}

function barn() {
  const red = '#8a1c22', trim = '#f4efe4', roof = '#474c58';
  const s = new THREE.Shape([[-2.4, 0], [2.4, 0], [2.4, 2.6], [1.55, 4], [0, 4.8], [-1.55, 4], [-2.4, 2.6]].map(p => new THREE.Vector2(...p)));
  const slab = (x, y, l, a) => paint(put(box(l, .14, 6.7), x, y, 0, 0, 0, a), roof);
  const g = mergeGeometries([
    paint(new THREE.ExtrudeGeometry(s, { depth: 6, bevelEnabled: false }).translate(0, 0, -3), red),
    slab(2.05, 3.32, 1.85, -1.03), slab(-2.05, 3.32, 1.85, 1.03), slab(.82, 4.48, 1.95, -.48), slab(-.82, 4.48, 1.95, .48),
    paint(put(box(2.3, 2.4, .08), 0, 1.2, 3.03), trim), paint(put(box(2.05, 2.2, .1), 0, 1.12, 3.05), '#6d1219'),
    paint(put(box(.1, 2.2, .12), 0, 1.12, 3.07), trim),
    ...[-1, 1].flatMap(k => [.75, -.75].map(a => paint(put(box(2.3, .1, .12), k * .52, 1.12, 3.07, 0, 0, a > 0 ? 1.12 : -1.12), trim))),
    ...[-2.36, 2.36].map(x => paint(put(box(.16, 2.6, .14), x, 1.3, 3.02), trim)),
  ].map(g => { g.deleteAttribute('uv'); return g; }));
  const m = new THREE.Mesh(g, flat()); m.castShadow = true;
  const cv = document.createElement('canvas'); cv.width = 256; cv.height = 128;
  const x = cv.getContext('2d'); x.fillStyle = '#f4efe4'; x.fillRect(0, 0, 256, 128);
  x.fillStyle = '#4a0f17'; x.font = '900 96px "Hepta Slab", serif'; x.textAlign = 'center'; x.fillText('git', 128, 92);
  const t = new THREE.CanvasTexture(cv); t.colorSpace = THREE.SRGBColorSpace;
  const sign = new THREE.Mesh(new THREE.PlaneGeometry(1.7, .85), new THREE.MeshLambertMaterial({ map: t })); sign.position.set(0, 3.25, 3.06);
  const grp = new THREE.Group(); grp.add(m, sign); grp.position.copy(BARN); grp.rotation.y = -.5;
  return grp;
}

export class Field {
  constructor(canvas, { low = false } = {}) {
    this.canvas = canvas;
    const r = this.renderer = new THREE.WebGLRenderer({ canvas, alpha: true, antialias: true, powerPreference: 'high-performance' });
    r.setPixelRatio(Math.min(devicePixelRatio, low ? 1.5 : 2));
    r.shadowMap.enabled = !low; r.shadowMap.type = THREE.PCFShadowMap; r.shadowMap.autoUpdate = false; this.n = 0; this.slow = 0; this.tier = 0;
    const s = this.scene = new THREE.Scene();
    s.fog = new THREE.Fog(SKY, 60, 175);
    s.add(new THREE.HemisphereLight('#dcecf7', '#8d6a4a', 1.9));
    const sun = new THREE.DirectionalLight('#ffe3b0', 3.1); sun.position.set(-26, 21, 12);
    sun.castShadow = true; sun.shadow.mapSize.set(2048, 2048); sun.shadow.normalBias = .04; sun.shadow.bias = -.0006;
    Object.assign(sun.shadow.camera, { left: -32, right: 32, top: 24, bottom: -24, near: 1, far: 80 });
    s.add(sun);
    // per target: r grown, g withered, b highlighted, a height
    this.state = new Float32Array(N * 4);
    for (let i = 0; i < N; i++) this.state[i * 4 + 3] = Math.min(2.1, .5 + Math.sqrt(ms[i] / 1000) * .95);
    this.tex = new THREE.DataTexture(this.state, N, 1, THREE.RGBAFormat, THREE.FloatType);
    this.goal = new Float32Array(N); this.wither = new Float32Array(N);
    s.add(this.wheat = wheat(this.tex, low ? 18 : 46), soil(this.tex), land(), this.barn = barn());
    this.makeOxen(); this.makeSign(); this.makeArcs(); this.makeClods();
    this.camera = new THREE.PerspectiveCamera(42, 1, .5, 400);
    this.az = 0; this.azGoal = 0; this.hover = -1; this.barnUp = 0; this.barnGoal = 0; this.t = 0;
    this.ray = new THREE.Raycaster();
  }
  makeOxen() {
    const { body, leg } = ox();
    this.oxB = new THREE.InstancedMesh(body, flat(), 16); this.oxL = new THREE.InstancedMesh(leg, flat(), 64);
    for (const m of [this.oxB, this.oxL]) { m.castShadow = true; m.frustumCulled = false; this.scene.add(m); }
    this.team = Array.from({ length: 16 }, (_, i) => ({ x: 0, z: 0, tx: 0, tz: 0, a: 0, walk: i, on: 0, want: 0 }));
    this.setTeam(4);
  }
  setTeam(n) {
    this.team.forEach((o, i) => {
      o.want = i < n ? 1 : 0;
      o.hx = -W / 2 - 3.4 - (i % 2) * 2.9 - (i >> 3) * 1.4; o.hz = -D / 2 + 3 + (i % 8 >> 1) * 3.4 + (i >> 3) * 1.6;
      if (!o.on) { o.x = o.hx - 1.5; o.z = o.hz; }
    });
    this.rest();
  }
  rest() { for (const o of this.team) { o.tx = o.hx; o.tz = o.hz; } }
  send(w, i) {
    const o = this.team[w];
    if (i === GIT) { o.tx = BARN.x - 3.4; o.tz = BARN.z + 4.6; } else { const [x, z] = at(i); o.tx = x; o.tz = z; }
  }
  makeSign() {
    const g = paint(box(.16, 1.9, .16).translate(0, .95, 0), '#7a5430');
    this.sign = new THREE.Mesh(g, flat()); this.sign.position.copy(SIGN); this.sign.castShadow = true; this.sign.visible = false;
    this.scene.add(this.sign);
  }
  makeArcs() {
    const S = 20, g = new THREE.BufferGeometry();
    this.arcPos = new Float32Array(N * S * 2 * 3); const u = new Float32Array(N * S * 2);
    for (let i = 0; i < N; i++) for (let k = 0; k < S; k++) { u[(i * S + k) * 2] = k / S; u[(i * S + k) * 2 + 1] = (k + 1) / S; }
    g.setAttribute('position', new THREE.BufferAttribute(this.arcPos, 3)); g.setAttribute('u', new THREE.BufferAttribute(u, 1));
    this.arcU = { t: { value: 9 } };
    this.arcs = new THREE.LineSegments(g, new THREE.ShaderMaterial({
      transparent: true, depthWrite: false, uniforms: this.arcU,
      vertexShader: 'attribute float u; varying float v; void main(){ v = u; gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.); }',
      fragmentShader: `uniform float t; varying float v; void main(){
        float a = step(v, t) * (1. - smoothstep(.9, 1.9, t)) * (.3 + .7 * smoothstep(t - .3, t, v));
        gl_FragColor = vec4(.42, .03, .07, a * .8); }`,
    }));
    this.arcs.frustumCulled = false; this.arcs.visible = false; this.arcN = S * 2; this.scene.add(this.arcs);
  }
  makeClods() {
    this.clods = new THREE.InstancedMesh(new THREE.IcosahedronGeometry(.07, 0), new THREE.MeshLambertMaterial({ color: '#5a1a1c', flatShading: true }), 260);
    this.clods.frustumCulled = false; this.scene.add(this.clods);
    this.cl = Array.from({ length: 260 }, () => ({ l: 0, p: new THREE.Vector3(), v: new THREE.Vector3() })); this.cn = 0;
  }
  /** Wither `list`, with a line from the signpost to each. */
  spoil(list, fromSign) {
    const S = this.arcN / 2; let k = 0;
    const a = SIGN.clone().setY(1.9), b = new THREE.Vector3();
    const pt = (u, o) => { const m = 4 + a.distanceTo(b) * .16, v = 1 - u;
      this.arcPos[o] = v * a.x + u * b.x; this.arcPos[o + 1] = v * v * a.y + 2 * u * v * m + u * u * b.y; this.arcPos[o + 2] = v * a.z + u * b.z; };
    for (const i of list) {
      this.goal[i] = 0; this.wither[i] = 1;
      if (i === GIT) { this.barnGoal = 0; b.copy(BARN).setY(2); } else { const [x, z] = at(i); b.set(x, .2, z); }
      for (let s = 0; s < S; s++) { pt(s / S, k); pt((s + 1) / S, k + 3); k += 6; }
    }
    this.arcs.geometry.setDrawRange(0, k / 3); this.arcs.geometry.attributes.position.needsUpdate = true;
    this.arcs.visible = fromSign && k > 0; this.arcU.t.value = 0;
  }
  finish(i, now) {
    this.goal[i] = 1; this.wither[i] = 0;
    if (i === GIT) this.barnGoal = 1;
    if (now) { this.state[i * 4] = 1; this.state[i * 4 + 1] = 0; if (i === GIT) this.barnUp = 1; }
  }
  undo(i, withered) {
    this.goal[i] = 0; this.wither[i] = withered ? 1 : 0;
    if (i === GIT) this.barnGoal = 0;
  }
  resize() {
    const w = this.canvas.clientWidth, h = this.canvas.clientHeight, c = this.camera;
    if (!w || !h) return;
    this.renderer.setSize(w, h, false);
    const a = w / h; c.aspect = a;
    this.tall = a < 1;
    c.fov = this.tall ? 50 : 38;
    this.base = this.tall ? 1.28 : -.1;
    this.dist = this.tall ? 47 / Math.min(1, a * 1.55) : Math.max(41, 74 / a);
    this.up = this.tall ? 21 : 15.5 * this.dist / 41;
    c.updateProjectionMatrix(); this.place();
  }
  place() {
    const a = this.base + this.az, c = this.camera, half = Math.tan(c.fov * Math.PI / 360);
    c.position.set(Math.sin(a) * this.dist, this.up, Math.cos(a) * this.dist);
    this.horizon = this.tall ? .4 : .37;                                    // share of the canvas above the horizon
    const pitch = Math.atan((1 - 2 * this.horizon) * half);
    c.rotation.set(-pitch, a, 0, 'YXZ');
    // shift the picture so the field sits where the pitch alone would not put it
    const want = this.tall ? -.36 : -.5, y = this.project(new THREE.Vector3(0, 0, 0)).ndc.y;
    this.up *= 1 + Math.max(-.2, Math.min(.2, (y - want) * .9)); c.position.y = this.up;
  }
  project(v) {
    this.camera.updateMatrixWorld(); const p = v.clone().project(this.camera);
    return { ndc: p, x: (p.x + 1) / 2 * this.canvas.clientWidth, y: (1 - p.y) / 2 * this.canvas.clientHeight };
  }
  pick(px, py) {
    const w = this.canvas.clientWidth, h = this.canvas.clientHeight;
    this.ray.setFromCamera(new THREE.Vector2(px / w * 2 - 1, 1 - py / h * 2), this.camera);
    if (this.ray.intersectObject(this.barn).length) return GIT;
    const p = this.ray.ray.intersectPlane(new THREE.Plane(new THREE.Vector3(0, 1, 0), -.45), new THREE.Vector3());
    if (!p) return -1;
    const c = Math.floor((p.x + W / 2) / CW), r = Math.floor((p.z + D / 2) / RH);
    if (c < 0 || c >= COLS || r < 0 || r >= ROWS) return -1;
    const i = plotAt[r * COLS + (r % 2 ? COLS - 1 - c : c)];
    return i === GIT ? -1 : i;
  }
  top(i) { if (i === GIT) return BARN.clone().setY(5); const [x, z] = at(i); return new THREE.Vector3(x, this.state[i * 4 + 3] * 1.2 + .1, z); }
  step(dt) {
    this.t += dt; this.wheat.userData.time.value = this.t;
    const s = this.state, k = 1 - Math.exp(-dt * 5), arrived = this.arcs.visible ? this.arcU.t.value > .85 : true;
    for (let i = 0; i < N; i++) {
      const o = i * 4;
      if (this.goal[i]) { s[o] += (1 - s[o]) * k; s[o + 1] *= 1 - k; }
      else if (arrived) { s[o + 1] += (this.wither[i] - s[o + 1]) * k; s[o] += ((this.wither[i] ? .3 : 0) - s[o]) * k * .5; }
      s[o + 2] += ((i === this.hover ? 1 : 0) - s[o + 2]) * Math.min(1, k * 3);
    }
    this.tex.needsUpdate = true;
    this.arcU.t.value += dt * 1.15; if (this.arcU.t.value > 2) this.arcs.visible = false;
    if (this.barnGoal || arrived) this.barnUp += (this.barnGoal - this.barnUp) * k;
    this.barn.scale.y = .12 + .88 * this.barnUp;
    this.az += (this.azGoal - this.az) * (1 - Math.exp(-dt * 6)); this.place();
    this.walk(dt); this.throwClods(dt);
  }
  walk(dt) {
    const m = new THREE.Matrix4(), l = new THREE.Matrix4(), e = new THREE.Euler(), q = new THREE.Quaternion(), one = new THREE.Vector3();
    this.team.forEach((o, i) => {
      o.on += (o.want - o.on) * (1 - Math.exp(-dt * 8)); if (o.on < .01) o.on = 0;
      const dx = o.tx - o.x, dz = o.tz - o.z, d = Math.hypot(dx, dz);
      const go = d < .02 ? 0 : Math.min(d, Math.max(4, d * 7) * dt), mx = d ? dx / d * go : 0, mz = d ? dz / d * go : 0;
      o.x += mx; o.z += mz; o.walk += go * 2.6;
      if (go > .004) { let a = Math.atan2(-mz, mx) - o.a; a = Math.atan2(Math.sin(a), Math.cos(a)); o.a += a * Math.min(1, dt * 11); }
      else if (d < .02 && o.tx === o.hx) o.a += Math.atan2(Math.sin(-o.a), Math.cos(-o.a)) * Math.min(1, dt * 4);
      const inField = Math.abs(o.x) < W / 2 && Math.abs(o.z) < D / 2;
      if (go > .02 && inField && o.on > .5) this.clod(o);
      const bob = Math.abs(Math.sin(o.walk)) * .05 * Math.min(1, go * 30), sc = o.on * 1.08;
      m.compose(one.set(o.x, .02 + bob, o.z), q.setFromEuler(e.set(0, o.a, Math.sin(o.walk * 2) * .015)), new THREE.Vector3(sc, sc, sc));
      this.oxB.setMatrixAt(i, m);
      [[.42, .2, 0], [.42, -.2, Math.PI], [-.5, .2, Math.PI], [-.5, -.2, 0]].forEach(([x, z, p], j) => {
        l.makeRotationZ(go > .004 ? Math.sin(o.walk + p) * .5 : 0).setPosition(x, .77, z);
        this.oxL.setMatrixAt(i * 4 + j, l.premultiply(m));
      });
    });
    this.oxB.instanceMatrix.needsUpdate = this.oxL.instanceMatrix.needsUpdate = true;
  }
  clod(o) {
    for (let k = 0; k < 2; k++) {
      const c = this.cl[this.cn = (this.cn + 1) % 260]; c.l = .7;
      c.p.set(o.x - Math.cos(o.a) * 1.4, .15, o.z + Math.sin(o.a) * 1.4);
      c.v.set((Math.random() - .5) * 2, 1.4 + Math.random() * 1.6, (Math.random() - .5) * 2);
    }
  }
  throwClods(dt) {
    const m = new THREE.Matrix4();
    this.cl.forEach((c, i) => {
      if (c.l > 0) { c.l -= dt; c.v.y -= 9 * dt; c.p.addScaledVector(c.v, dt); }
      const s = c.l > 0 ? Math.min(1, c.l * 3) : 0;
      m.makeScale(s, s, s).setPosition(c.p); this.clods.setMatrixAt(i, m);
    });
    this.clods.instanceMatrix.needsUpdate = true;
  }
  /** Drop detail in steps when frames run long. */
  pace(ms) {
    this.slow = this.slow * .95 + (ms > 24 ? .05 : 0);
    if (this.slow < .6 || this.tier > 2) return;
    this.slow = 0; this.tier++;
    this.wheat.geometry.instanceCount = Math.round(this.wheat.userData.full * [.7, .45, .3][this.tier - 1]);
    this.renderer.setPixelRatio(Math.min(devicePixelRatio, [1.5, 1.15, 1][this.tier - 1])); this.resize();
  }
  draw() { this.renderer.shadowMap.needsUpdate = this.n++ % (this.tier ? 4 : 2) === 0; this.renderer.render(this.scene, this.camera); }
}
