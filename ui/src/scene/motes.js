import * as THREE from 'three';

// Points of light drifting over the water. While the AI thinks they gather
// towards the light; otherwise they wander.
export function createMotes(count = 420) {
  const pos = new Float32Array(count * 3);
  const seed = new Float32Array(count);
  for (let i = 0; i < count; i++) {
    pos[i * 3] = (Math.random() - 0.5) * 46;
    pos[i * 3 + 1] = 0.4 + Math.random() * 9;
    pos[i * 3 + 2] = -6 + (Math.random() - 0.5) * 34;
    seed[i] = Math.random();
  }
  const geo = new THREE.BufferGeometry();
  geo.setAttribute('position', new THREE.BufferAttribute(pos, 3));
  geo.setAttribute('aSeed', new THREE.BufferAttribute(seed, 1));
  const uniforms = {
    uTime: { value: 0 },
    uColor: { value: new THREE.Color('#ffb760') },
    uGather: { value: 0 },
    uCenter: { value: new THREE.Vector3(0, 4.3, -6) },
    uPixel: { value: 1 },
  };
  const points = new THREE.Points(
    geo,
    new THREE.ShaderMaterial({
      uniforms,
      transparent: true,
      depthWrite: false,
      blending: THREE.AdditiveBlending,
      vertexShader: /* glsl */ `
        attribute float aSeed;
        uniform float uTime; uniform float uGather; uniform vec3 uCenter; uniform float uPixel;
        varying float vA;
        void main() {
          vec3 p = position;
          float s = aSeed * 6.2831;
          p.x += sin(uTime * 0.21 + s) * 1.6;
          p.y += sin(uTime * 0.33 + s * 1.7) * 0.6;
          p.z += cos(uTime * 0.17 + s * 0.9) * 1.6;
          // orbit around the light when gathering
          vec3 orbit = uCenter + vec3(cos(uTime * (0.4 + aSeed) + s), sin(uTime * 0.7 + s) * 0.6, sin(uTime * (0.4 + aSeed) + s)) * (1.4 + aSeed * 2.6);
          p = mix(p, orbit, uGather * smoothstep(0.2, 1.0, aSeed + 0.3));
          vec4 mv = modelViewMatrix * vec4(p, 1.0);
          vA = (0.35 + 0.65 * sin(uTime * (0.8 + aSeed * 2.0) + s) * 0.5 + 0.5) * (0.4 + 0.6 * aSeed);
          gl_PointSize = (2.0 + aSeed * 3.5) * uPixel * (14.0 / -mv.z);
          gl_Position = projectionMatrix * mv;
        }`,
      fragmentShader: /* glsl */ `
        uniform vec3 uColor; varying float vA;
        void main() {
          float d = length(gl_PointCoord - 0.5);
          float a = smoothstep(0.5, 0.0, d);
          a = a * a * vA;
          gl_FragColor = vec4(uColor * a, a);
        }`,
    }),
  );
  let gather = 0;
  let gatherTarget = 0;
  return {
    points,
    uniforms,
    setGather(on) {
      gatherTarget = on ? 1 : 0;
    },
    update(time, dt, color) {
      gather += (gatherTarget - gather) * Math.min(1, dt * 0.8);
      uniforms.uGather.value = gather;
      uniforms.uTime.value = time;
      if (color) uniforms.uColor.value.copy(color);
    },
  };
}
