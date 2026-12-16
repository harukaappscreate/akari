import * as THREE from 'three';

// Sky dome with a vertical gradient, twinkling stars and a ring of low hills.
export function createSky() {
  const group = new THREE.Group();

  const uniforms = {
    uTop: { value: new THREE.Color('#040713') },
    uHorizon: { value: new THREE.Color('#1a2445') },
    uGlow: { value: new THREE.Color('#ffb760') },
    uGlowStrength: { value: 0.07 },
  };
  const dome = new THREE.Mesh(
    new THREE.SphereGeometry(900, 48, 24),
    new THREE.ShaderMaterial({
      side: THREE.BackSide,
      depthWrite: false,
      uniforms,
      vertexShader: /* glsl */ `
        varying vec3 vDir;
        void main() {
          vDir = normalize(position);
          gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0);
        }`,
      fragmentShader: /* glsl */ `
        uniform vec3 uTop; uniform vec3 uHorizon; uniform vec3 uGlow; uniform float uGlowStrength;
        varying vec3 vDir;
        void main() {
          float h = clamp(vDir.y, -0.2, 1.0);
          float t = pow(clamp(h, 0.0, 1.0), 0.55);
          vec3 col = mix(uHorizon, uTop, t);
          // warm glow behind the lamp (straight ahead, low)
          float g = exp(-pow(length(vec2(vDir.x * 1.6, (vDir.y - 0.08) * 3.0)), 2.0) * 3.0);
          col += uGlow * g * uGlowStrength;
          gl_FragColor = vec4(col, 1.0);
        }`,
    }),
  );
  dome.renderOrder = -10;
  group.add(dome);

  // stars
  const n = 1400;
  const pos = new Float32Array(n * 3);
  const seed = new Float32Array(n);
  for (let i = 0; i < n; i++) {
    const u = Math.random() * Math.PI * 2;
    const v = 0.04 + Math.pow(Math.random(), 0.7) * 0.96;
    const r = 850;
    const y = v;
    const k = Math.sqrt(1 - y * y);
    pos[i * 3] = Math.cos(u) * k * r;
    pos[i * 3 + 1] = y * r;
    pos[i * 3 + 2] = Math.sin(u) * k * r;
    seed[i] = Math.random();
  }
  const sg = new THREE.BufferGeometry();
  sg.setAttribute('position', new THREE.BufferAttribute(pos, 3));
  sg.setAttribute('aSeed', new THREE.BufferAttribute(seed, 1));
  const starUniforms = { uTime: { value: 0 }, uAmount: { value: 1 } };
  const stars = new THREE.Points(
    sg,
    new THREE.ShaderMaterial({
      transparent: true,
      depthWrite: false,
      blending: THREE.AdditiveBlending,
      uniforms: starUniforms,
      vertexShader: /* glsl */ `
        attribute float aSeed; uniform float uTime; varying float vA;
        void main() {
          vA = (0.35 + 0.65 * aSeed) * (0.65 + 0.35 * sin(uTime * (0.6 + aSeed * 1.8) + aSeed * 40.0));
          gl_PointSize = 1.2 + aSeed * 1.8;
          gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0);
        }`,
      fragmentShader: /* glsl */ `
        uniform float uAmount; varying float vA;
        void main() {
          float d = length(gl_PointCoord - 0.5);
          float a = smoothstep(0.5, 0.0, d) * vA * uAmount;
          gl_FragColor = vec4(vec3(0.85, 0.88, 1.0) * a, a);
        }`,
    }),
  );
  stars.renderOrder = -9;
  group.add(stars);

  // hills: a ring of soft silhouettes on the horizon
  const hillShape = [];
  const segs = 240;
  const hillUniforms = { uColor: { value: new THREE.Color('#0a1024') }, uHaze: { value: new THREE.Color('#1a2445') } };
  const hp = [];
  const idx = [];
  for (let i = 0; i <= segs; i++) {
    const a = (i / segs) * Math.PI * 2;
    const h =
      18 +
      14 * Math.sin(a * 3.0 + 1.3) +
      9 * Math.sin(a * 7.0 + 0.4) +
      4 * Math.sin(a * 17.0 + 2.1) +
      // keep the view straight ahead low and open
      -16 * Math.exp(-Math.pow((a - Math.PI * 1.5) * 1.6, 2));
    const r = 520;
    hp.push(Math.cos(a) * r, -2, Math.sin(a) * r, Math.cos(a) * r, Math.max(4, h), Math.sin(a) * r);
    hillShape.push(h);
    if (i < segs) {
      const b = i * 2;
      idx.push(b, b + 2, b + 1, b + 1, b + 2, b + 3);
    }
  }
  const hg = new THREE.BufferGeometry();
  hg.setAttribute('position', new THREE.Float32BufferAttribute(hp, 3));
  hg.setIndex(idx);
  const hills = new THREE.Mesh(
    hg,
    new THREE.ShaderMaterial({
      side: THREE.DoubleSide,
      uniforms: hillUniforms,
      vertexShader: /* glsl */ `
        varying float vY;
        void main() { vY = position.y; gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0); }`,
      fragmentShader: /* glsl */ `
        uniform vec3 uColor; uniform vec3 uHaze; varying float vY;
        void main() {
          float t = smoothstep(-2.0, 30.0, vY);
          gl_FragColor = vec4(mix(mix(uHaze, uColor, 0.55), uColor, t), 1.0);
        }`,
    }),
  );
  hills.renderOrder = -8;
  group.add(hills);

  return {
    group,
    update(time) {
      starUniforms.uTime.value = time;
    },
    set({ top, horizon, hills: hillColor, stars: starAmount, glow }) {
      uniforms.uTop.value.copy(top);
      uniforms.uHorizon.value.copy(horizon);
      hillUniforms.uColor.value.copy(hillColor);
      hillUniforms.uHaze.value.copy(horizon);
      starUniforms.uAmount.value = starAmount;
      uniforms.uGlow.value.copy(glow);
    },
  };
}
