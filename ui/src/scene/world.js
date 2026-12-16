import * as THREE from 'three';
import { EffectComposer } from 'three/addons/postprocessing/EffectComposer.js';
import { RenderPass } from 'three/addons/postprocessing/RenderPass.js';
import { UnrealBloomPass } from 'three/addons/postprocessing/UnrealBloomPass.js';
import { OutputPass } from 'three/addons/postprocessing/OutputPass.js';

import { createSky } from './sky.js';
import { createWater } from './water.js';
import { createLantern } from './lantern.js';
import { createMotes } from './motes.js';
import { MOODS } from './moods.js';

const LAMP_Z = -6;

// The 3D space behind the panels: night sky, water, and the light (灯).
export class World {
  constructor(canvas) {
    this.canvas = canvas;
    this.renderer = new THREE.WebGLRenderer({ canvas, antialias: true, powerPreference: 'high-performance' });
    this.renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 1.5));
    this.renderer.toneMapping = THREE.ACESFilmicToneMapping;
    this.renderer.toneMappingExposure = 1.0;

    this.scene = new THREE.Scene();
    this.camera = new THREE.PerspectiveCamera(38, 1, 0.1, 2000);
    this.baseCam = new THREE.Vector3(0, 2.4, 12);
    this.camera.position.copy(this.baseCam);
    this.lookAt = new THREE.Vector3(0, 2.2, LAMP_Z);

    this.sky = createSky();
    this.scene.add(this.sky.group);
    this.water = createWater();
    this.scene.add(this.water.mesh);
    this.lantern = createLantern();
    this.lantern.group.position.set(0, 4.3, LAMP_Z);
    this.scene.add(this.lantern.group);
    this.motes = createMotes();
    this.scene.add(this.motes.points);

    this.composer = new EffectComposer(this.renderer);
    this.composer.addPass(new RenderPass(this.scene, this.camera));
    this.bloom = new UnrealBloomPass(new THREE.Vector2(256, 256), 0.6, 0.4, 0.2);
    this.composer.addPass(this.bloom);
    this.composer.addPass(new OutputPass());

    // mood colours ease towards their targets
    this.mood = {
      top: new THREE.Color(MOODS.night.skyTop),
      horizon: new THREE.Color(MOODS.night.skyHorizon),
      water: new THREE.Color(MOODS.night.water),
      hills: new THREE.Color(MOODS.night.hills),
      stars: MOODS.night.stars,
    };
    this.moodTarget = { ...this.mood, top: this.mood.top.clone(), horizon: this.mood.horizon.clone(), water: this.mood.water.clone(), hills: this.mood.hills.clone() };

    this.pointer = new THREE.Vector2();
    this.parallax = new THREE.Vector2();
    window.addEventListener('pointermove', (e) => {
      this.pointer.set(e.clientX / window.innerWidth - 0.5, e.clientY / window.innerHeight - 0.5);
    });

    this.timer = new THREE.Timer();
    this.timer.connect(document);
    this.time = 0;
    this.running = false;
    this.resize();
    window.addEventListener('resize', () => this.resize());
  }

  resize() {
    const w = window.innerWidth;
    const h = window.innerHeight;
    this.renderer.setSize(w, h, false);
    this.composer.setSize(w, h);
    this.camera.aspect = w / h;
    // keep the light in the upper middle on any aspect ratio
    this.camera.fov = w / h > 2 ? 34 : 40;
    this.camera.updateProjectionMatrix();
    this.motes.uniforms.uPixel.value = h / 1000;
  }

  setScene({ mood = 'night', light_color = '#ffb760', brightness = 1 } = {}) {
    const m = MOODS[mood] || MOODS.night;
    this.moodTarget.top.set(m.skyTop);
    this.moodTarget.horizon.set(m.skyHorizon);
    this.moodTarget.water.set(m.water);
    this.moodTarget.hills.set(m.hills);
    this.moodTarget.stars = m.stars;
    this.lantern.setColor(light_color);
    this.lantern.setBrightness(brightness);
    this.renderer.toneMappingExposure = mood === 'day' ? 0.9 : 1.0;
  }

  /** idle | thinking | speaking | tool | waiting | error */
  setActivity(a) {
    if (a === this.activity) return;
    this.activity = a;
    this.lantern.setActivity(a);
    this.motes.setGather(a === 'thinking');
  }

  pulse(amount) {
    this.lantern.pulse(amount);
  }

  ripple(strength = 1) {
    const x = (Math.random() - 0.5) * 3;
    this.water.ripple(this.time, x, LAMP_Z + 2 + Math.random() * 2, strength);
  }

  start() {
    if (this.running) return;
    this.running = true;
    const loop = (ts) => {
      if (!this.running) return;
      requestAnimationFrame(loop);
      this.timer.update(ts);
      this.frame();
    };
    requestAnimationFrame(loop);
  }

  stop() {
    this.running = false;
  }

  frame() {
    const dt = Math.min(this.timer.getDelta(), 0.1);
    this.time += dt;
    const t = this.time;

    const k = Math.min(1, dt * 1.2);
    this.mood.top.lerp(this.moodTarget.top, k);
    this.mood.horizon.lerp(this.moodTarget.horizon, k);
    this.mood.water.lerp(this.moodTarget.water, k);
    this.mood.hills.lerp(this.moodTarget.hills, k);
    this.mood.stars += (this.moodTarget.stars - this.mood.stars) * k;

    this.lantern.update(t, dt);
    const lampColor = this.lantern.color();
    const lampPower = this.lantern.power();
    this.sky.set({ top: this.mood.top, horizon: this.mood.horizon, hills: this.mood.hills, stars: this.mood.stars, glow: lampColor });
    this.sky.update(t);

    const wu = this.water.uniforms;
    wu.uTime.value = t;
    wu.uLampPos.value.copy(this.lantern.group.position);
    wu.uLampColor.value.copy(lampColor);
    wu.uLampPower.value = lampPower;
    wu.uWater.value.copy(this.mood.water);
    wu.uSkyTop.value.copy(this.mood.top);
    wu.uHorizon.value.copy(this.mood.horizon);

    this.motes.update(t, dt, lampColor);

    // slow drift + pointer parallax
    this.parallax.lerp(this.pointer, Math.min(1, dt * 1.5));
    this.camera.position.set(
      this.baseCam.x + this.parallax.x * 0.9 + Math.sin(t * 0.07) * 0.25,
      this.baseCam.y - this.parallax.y * 0.35 + Math.sin(t * 0.11) * 0.06,
      this.baseCam.z,
    );
    this.camera.lookAt(this.lookAt);

    this.bloom.strength = 0.45 + 0.2 * lampPower;
    this.composer.render(dt);
  }

  /** screen position of the light, used to light the panel edges that face it */
  lampScreen() {
    const v = this.lantern.group.position.clone().project(this.camera);
    return { x: (v.x * 0.5 + 0.5) * window.innerWidth, y: (-v.y * 0.5 + 0.5) * window.innerHeight };
  }
}
