import * as THREE from 'three';

// 灯 — the light at the centre of the space. It is not a lamp object but a body of
// light: a bright core, a softly churning shell and a wide halo. Its behaviour tells
// what the AI is doing.
//   idle      slow breathing
//   thinking  deeper, slower pulse; the shell churns faster
//   speaking  flickers with every piece of text that arrives
//   tool      cooler, steady
//   waiting   (a question for the person) slow blink
export function createLantern() {
  const group = new THREE.Group();
  const color = new THREE.Color('#ffb760');

  const coreUniforms = {
    uTime: { value: 0 },
    uColor: { value: color.clone() },
    uEnergy: { value: 1 },
    uChurn: { value: 0.4 },
  };
  const core = new THREE.Mesh(
    new THREE.SphereGeometry(0.62, 64, 32),
    new THREE.ShaderMaterial({
      uniforms: coreUniforms,
      transparent: true,
      depthWrite: false,
      blending: THREE.AdditiveBlending,
      vertexShader: /* glsl */ `
        varying vec3 vN; varying vec3 vP; varying vec3 vView;
        void main() {
          vN = normalize(normalMatrix * normal);
          vP = position;
          vec4 mv = modelViewMatrix * vec4(position, 1.0);
          vView = normalize(-mv.xyz);
          gl_Position = projectionMatrix * mv;
        }`,
      fragmentShader: /* glsl */ `
        uniform float uTime; uniform vec3 uColor; uniform float uEnergy; uniform float uChurn;
        varying vec3 vN; varying vec3 vP; varying vec3 vView;
        float hash(vec3 p) { return fract(sin(dot(p, vec3(127.1, 311.7, 74.7))) * 43758.5453); }
        float noise(vec3 p) {
          vec3 i = floor(p); vec3 f = fract(p); f = f * f * (3.0 - 2.0 * f);
          return mix(mix(mix(hash(i), hash(i + vec3(1,0,0)), f.x), mix(hash(i + vec3(0,1,0)), hash(i + vec3(1,1,0)), f.x), f.y),
                     mix(mix(hash(i + vec3(0,0,1)), hash(i + vec3(1,0,1)), f.x), mix(hash(i + vec3(0,1,1)), hash(i + vec3(1,1,1)), f.x), f.y), f.z);
        }
        void main() {
          float facing = max(dot(vN, vView), 0.0);
          float t = uTime * (0.35 + uChurn);
          float n = noise(vP * 3.2 + vec3(0.0, -t, t * 0.6)) * 0.6 + noise(vP * 7.0 - vec3(t, 0.0, t)) * 0.4;
          float body = pow(facing, 1.6);
          vec3 hot = mix(uColor, vec3(1.0, 0.97, 0.9), pow(facing, 5.0));
          float a = (0.35 + 0.65 * body) * (0.75 + 0.5 * n) * uEnergy;
          gl_FragColor = vec4(hot * a * 1.6, a);
        }`,
    }),
  );
  group.add(core);

  // halo: a camera-facing sprite with a soft radial falloff
  const haloTex = (() => {
    const c = document.createElement('canvas');
    c.width = c.height = 256;
    const g = c.getContext('2d');
    const grd = g.createRadialGradient(128, 128, 0, 128, 128, 128);
    grd.addColorStop(0, 'rgba(255,255,255,0.9)');
    grd.addColorStop(0.18, 'rgba(255,255,255,0.35)');
    grd.addColorStop(0.45, 'rgba(255,255,255,0.08)');
    grd.addColorStop(1, 'rgba(255,255,255,0)');
    g.fillStyle = grd;
    g.fillRect(0, 0, 256, 256);
    const t = new THREE.CanvasTexture(c);
    t.colorSpace = THREE.SRGBColorSpace;
    return t;
  })();
  const haloMat = new THREE.SpriteMaterial({
    map: haloTex,
    color: color.clone(),
    transparent: true,
    depthWrite: false,
    blending: THREE.AdditiveBlending,
    opacity: 0.9,
  });
  const halo = new THREE.Sprite(haloMat);
  halo.scale.setScalar(4.5);
  group.add(halo);

  const state = {
    activity: 'idle',
    energy: 1,
    target: 1,
    flicker: 0,
    churn: 0.4,
    brightness: 1,
    cool: 0,
    coolTarget: 0,
  };

  const baseColor = color.clone();
  const coolColor = new THREE.Color('#a9c7ff');
  const tmp = new THREE.Color();

  return {
    group,
    setColor(hex) {
      baseColor.set(hex);
    },
    setBrightness(b) {
      state.brightness = b;
    },
    setActivity(a) {
      state.activity = a;
      state.coolTarget = a === 'tool' ? 0.45 : 0;
    },
    /** a piece of text arrived */
    pulse(amount = 0.25) {
      state.flicker = Math.min(state.flicker + amount, 0.7);
    },
    color() {
      return tmp;
    },
    power() {
      return state.energy * state.brightness;
    },
    update(time, dt) {
      const a = state.activity;
      let target = 1;
      let churn = 0.4;
      if (a === 'idle') target = 0.92 + 0.08 * Math.sin(time * 0.9);
      if (a === 'thinking') {
        target = 0.85 + 0.3 * (0.5 + 0.5 * Math.sin(time * 1.6));
        churn = 1.6;
      }
      if (a === 'speaking') {
        target = 1.05;
        churn = 0.9;
      }
      if (a === 'tool') {
        target = 1.0;
        churn = 1.1;
      }
      if (a === 'waiting') target = 0.7 + 0.3 * (0.5 + 0.5 * Math.sin(time * 3.0));
      if (a === 'error') target = 0.45;
      state.flicker *= Math.exp(-dt * 7.0);
      state.energy += (target + state.flicker - state.energy) * Math.min(1, dt * 5.0);
      state.churn += (churn - state.churn) * Math.min(1, dt * 2.0);
      state.cool += (state.coolTarget - state.cool) * Math.min(1, dt * 2.5);

      tmp.copy(baseColor).lerp(coolColor, state.cool);
      const e = state.energy * state.brightness;
      coreUniforms.uTime.value = time;
      coreUniforms.uEnergy.value = e;
      coreUniforms.uChurn.value = state.churn;
      coreUniforms.uColor.value.copy(tmp);
      haloMat.color.copy(tmp);
      haloMat.opacity = Math.min(1, 0.45 + 0.35 * e);
      halo.scale.setScalar(3.6 + 1.4 * e);

      // float on the air
      group.position.y = 4.3 + Math.sin(time * 0.55) * 0.12;
      group.rotation.y = time * 0.05;
    },
  };
}
