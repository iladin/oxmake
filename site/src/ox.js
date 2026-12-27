// The ox, and the small helpers that build low-poly models out of coloured shapes.
import * as THREE from 'three';
import { mergeGeometries } from 'three/addons/utils/BufferGeometryUtils.js';

export function paint(g, color) {
  g = g.index ? g.toNonIndexed() : g;
  g.deleteAttribute('uv');
  const c = new THREE.Color(color), n = g.attributes.position.count, a = new Float32Array(n * 3);
  for (let i = 0; i < n; i++) c.toArray(a, i * 3);
  g.setAttribute('color', new THREE.BufferAttribute(a, 3));
  return g;
}
export const put = (g, x, y, z, rx = 0, ry = 0, rz = 0) => g.applyMatrix4(new THREE.Matrix4().compose(
  new THREE.Vector3(x, y, z), new THREE.Quaternion().setFromEuler(new THREE.Euler(rx, ry, rz)), new THREE.Vector3(1, 1, 1)));
export const box = (w, h, d) => new THREE.BoxGeometry(w, h, d);
export const blob = (x, y, z, d = 2) => new THREE.IcosahedronGeometry(1, d).scale(x, y, z);
export const flat = o => new THREE.MeshLambertMaterial({ vertexColors: true, flatShading: true, ...o });

export function ox() {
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
