import * as THREE from 'three';

const MAX_RIPPLES = 8;

// A calm, dark water plane. The lamp's reflection is computed in the shader from
// wave normals (no render-to-texture), so it stays cheap on very wide screens.
export function createWater() {
  const ripples = Array.from({ length: MAX_RIPPLES }, () => new THREE.Vector4(0, 0, -100, 0));
  const uniforms = {
    uTime: { value: 0 },
    uLampPos: { value: new THREE.Vector3(0, 4, -6) },
    uLampColor: { value: new THREE.Color('#ffb760') },
    uLampPower: { value: 1.0 },
    uWater: { value: new THREE.Color('#050a16') },
    uSkyTop: { value: new THREE.Color('#040713') },
    uHorizon: { value: new THREE.Color('#1a2445') },
    uRipples: { value: ripples },
  };

  const mesh = new THREE.Mesh(
    new THREE.PlaneGeometry(2000, 2000, 1, 1),
    new THREE.ShaderMaterial({
      uniforms,
      vertexShader: /* glsl */ `
        varying vec3 vWorld;
        void main() {
          vec4 w = modelMatrix * vec4(position, 1.0);
          vWorld = w.xyz;
          gl_Position = projectionMatrix * viewMatrix * w;
        }`,
      fragmentShader: /* glsl */ `
        uniform float uTime;
        uniform vec3 uLampPos; uniform vec3 uLampColor; uniform float uLampPower;
        uniform vec3 uWater; uniform vec3 uSkyTop; uniform vec3 uHorizon;
        uniform vec4 uRipples[${MAX_RIPPLES}];
        varying vec3 vWorld;

        // gentle multi-directional waves
        vec2 waves(vec2 p, float t) {
          vec2 g = vec2(0.0);
          float a = 0.06;
          vec2 d1 = normalize(vec2(1.0, 0.35));
          vec2 d2 = normalize(vec2(-0.6, 1.0));
          vec2 d3 = normalize(vec2(0.2, -1.0));
          g += d1 * cos(dot(p, d1) * 1.1 + t * 0.9) * a;
          g += d2 * cos(dot(p, d2) * 1.9 + t * 1.3) * a * 0.6;
          g += d3 * cos(dot(p, d3) * 3.7 + t * 1.7) * a * 0.35;
          g += vec2(cos(p.x * 6.3 + t * 2.3), sin(p.y * 5.1 - t * 2.0)) * a * 0.18;
          return g;
        }

        void main() {
          vec2 p = vWorld.xz;
          vec2 g = waves(p, uTime);
          // ripples from activity (x, z, start time, strength)
          for (int i = 0; i < ${MAX_RIPPLES}; i++) {
            vec4 r = uRipples[i];
            float age = uTime - r.z;
            if (age < 0.0 || age > 6.0) continue;
            vec2 d = p - r.xy;
            float dist = length(d) + 1e-4;
            float front = age * 2.2;
            float ring = exp(-pow((dist - front) * 2.4, 2.0)) * (1.0 - age / 6.0) * r.w;
            g += (d / dist) * cos((dist - front) * 9.0) * ring * 0.25;
          }
          vec3 n = normalize(vec3(-g.x, 1.0, -g.y));
          vec3 v = normalize(cameraPosition - vWorld);
          float fres = pow(1.0 - max(dot(n, v), 0.0), 4.0);

          // sky reflection
          vec3 r = reflect(-v, n);
          vec3 sky = mix(uHorizon, uSkyTop, pow(clamp(r.y, 0.0, 1.0), 0.55));
          vec3 col = mix(uWater, sky, 0.25 + 0.75 * fres);

          // lamp reflection: the reflected view ray pointing at the lamp; the waves
          // stretch it into the long shimmering column you see on night water
          vec3 toL = normalize(uLampPos - vWorld);
          float c = max(dot(r, toL), 0.0);
          float spec = pow(c, 220.0);
          float glint = pow(c, 2600.0);
          float near = exp(-length(p - uLampPos.xz) * 0.09);
          col += uLampColor * (spec * 2.2 + glint * 6.0) * uLampPower;
          col += uLampColor * near * 0.07 * uLampPower;

          // distance haze to the horizon
          float dist = length(vWorld - cameraPosition);
          col = mix(col, uHorizon, smoothstep(60.0, 520.0, dist) * 0.85);
          gl_FragColor = vec4(col, 1.0);
        }`,
    }),
  );
  mesh.rotation.x = -Math.PI / 2;

  let next = 0;
  return {
    mesh,
    uniforms,
    ripple(time, x = 0, z = -6, strength = 1) {
      ripples[next].set(x, z, time, strength);
      next = (next + 1) % MAX_RIPPLES;
    },
  };
}
