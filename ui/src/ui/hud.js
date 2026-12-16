import { h, bytes } from '../util/dom.js';
import { makePanel } from './stage.js';

function meter(label) {
  const val = h('span', { class: 'val' }, '—');
  const bar = h('i');
  const el = h('div', { class: 'meter' }, h('div', { class: 'row' }, h('span', { class: 'label' }, label), val), h('div', { class: 'bar' }, bar));
  return {
    el,
    set(text, frac) {
      val.textContent = text;
      bar.style.width = `${Math.max(0, Math.min(1, frac || 0)) * 100}%`;
    },
  };
}

// Live status of the machine: GPU (NVML), CPU, memory, USB space, AI speed.
export class Hud {
  constructor() {
    this.panel = makePanel({ id: 'hud', title: 'PC の状態' });
    this.gpuName = h('div', { class: 'gpu-name' }, 'GPU');
    this.m = {
      gpu: meter('GPU 使用率'),
      vram: meter('ビデオメモリ'),
      temp: meter('GPU 温度・電力'),
      cpu: meter('CPU'),
      ram: meter('メモリ'),
      usb: meter('USB の空き'),
    };
    this.speed = h('div', { class: 'meter' }, h('div', { class: 'row' }, h('span', { class: 'label' }, '直近の生成速度'), h('span', { class: 'val' }, '—')));
    this.panel.body.append(h('div', { class: 'meters' }, this.gpuName, ...Object.values(this.m).map((x) => x.el), this.speed));
  }

  get el() {
    return this.panel.el;
  }

  setSpeed(tps) {
    this.speed.querySelector('.val').textContent = `${tps.toFixed(1)} トークン/秒`;
  }

  update(e) {
    const g = Array.isArray(e.gpu) ? e.gpu[0] : null;
    if (g) {
      this.gpuName.textContent = `${g.name}${g.driver ? `（ドライバ ${g.driver}）` : ''}`;
      this.m.gpu.set(`${g.util}%`, g.util / 100);
      this.m.vram.set(`${bytes(g.mem_used)} / ${bytes(g.mem_total)}`, g.mem_used / g.mem_total);
      this.m.temp.set(`${g.temp_c}℃ ・ ${Math.round(g.power_w)} W`, g.power_limit_w ? g.power_w / g.power_limit_w : g.temp_c / 90);
    } else {
      this.gpuName.textContent = 'GPU（情報なし）';
    }
    const s = e.system || {};
    if (s.cpu) this.m.cpu.set(`${Math.round(s.cpu.usage * 100)}% ・ ${s.cpu.cores} スレッド`, s.cpu.usage);
    if (s.memory) {
      const used = s.memory.total - s.memory.available;
      this.m.ram.set(`${bytes(used)} / ${bytes(s.memory.total)}`, used / s.memory.total);
    }
    if (s.disk) this.m.usb.set(`${bytes(s.disk.free)} / ${bytes(s.disk.total)}`, 1 - s.disk.free / s.disk.total);
  }
}
