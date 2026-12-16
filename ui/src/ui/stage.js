import { h } from '../util/dom.js';

// Places the panels in a shallow arc around the light: conversation in the middle,
// history / status / settings on the left, apps on the right. On an ultrawide screen
// the side columns turn slightly towards the viewer; on narrower screens they float
// over the middle instead.
export function makePanel({ id, title, sub = '', className = '', actions = [] }) {
  const subEl = h('div', { class: 'panel-sub' }, sub);
  const header = h('header', {}, h('h2', { class: 'panel-title', id: `${id}-title` }, title), subEl, ...actions);
  const body = h('div', { class: 'panel-body' });
  const el = h('section', { class: `panel ${className}`, id, 'aria-labelledby': `${id}-title`, hidden: true }, header, body);
  return {
    el,
    header,
    body,
    setSub(t) {
      subEl.textContent = t;
    },
    setTitle(t) {
      el.querySelector('.panel-title').textContent = t;
    },
  };
}

export class Stage {
  constructor(root) {
    this.root = root;
    this.items = new Map(); // id -> { el, slot, w, h, open }
    this.z = 10;
    this.onChange = () => {};
    window.addEventListener('resize', () => this.layout());
  }

  add(id, el, opts) {
    const it = { el, open: false, ...opts, manual: loadPlacement(id) };
    this.items.set(id, it);
    this.root.append(el);
    el.addEventListener('pointerdown', () => this.focus(id));
    this.makeMovable(id, it);
  }

  // ---- moving and resizing by hand
  //   drag the header to move, drag the corner to resize,
  //   double-click the header to put the window back in its place

  makeMovable(id, it) {
    const el = it.el;
    const header = el.querySelector(':scope > header');
    const grip = document.createElement('div');
    grip.className = 'grip';
    grip.title = 'ドラッグで大きさを変える';
    el.append(grip);

    const current = () => ({
      x: parseFloat(el.style.left) || 0,
      y: parseFloat(el.style.top) || 0,
      w: parseFloat(el.style.width) || el.offsetWidth,
      h: parseFloat(el.style.height) || el.offsetHeight,
    });

    const drag = (e, mode) => {
      e.preventDefault();
      this.focus(id);
      const start = { px: e.clientX, py: e.clientY, ...current() };
      el.classList.add('dragging');
      document.body.classList.add('dragging-panels');
      const move = (ev) => {
        const dx = ev.clientX - start.px;
        const dy = ev.clientY - start.py;
        const W = window.innerWidth;
        const H = window.innerHeight;
        let m;
        if (mode === 'move') {
          m = {
            x: Math.min(Math.max(start.x + dx, 120 - start.w), W - 120),
            y: Math.min(Math.max(start.y + dy, 0), H - 60),
            w: start.w,
            h: start.h,
          };
        } else {
          m = {
            x: start.x,
            y: start.y,
            w: Math.max(360, Math.min(start.w + dx, W - start.x)),
            h: Math.max(220, Math.min(start.h + dy, H - start.y)),
          };
        }
        it.manual = m;
        this.placeManual(it);
      };
      const up = () => {
        window.removeEventListener('pointermove', move);
        window.removeEventListener('pointerup', up);
        el.classList.remove('dragging');
        document.body.classList.remove('dragging-panels');
        if (it.manual) savePlacement(id, it.manual);
      };
      window.addEventListener('pointermove', move);
      window.addEventListener('pointerup', up);
    };

    const isControl = (t) => t.closest('button, input, select, textarea, a, label');
    if (header) {
      header.addEventListener('pointerdown', (e) => {
        if (e.button !== 0 || isControl(e.target)) return;
        drag(e, 'move');
      });
      header.addEventListener('dblclick', (e) => {
        if (isControl(e.target)) return;
        it.manual = null;
        savePlacement(id, null);
        this.layout();
      });
      header.classList.add('movable');
    }
    grip.addEventListener('pointerdown', (e) => {
      if (e.button !== 0) return;
      drag(e, 'resize');
    });
  }

  placeManual(it) {
    const m = it.manual;
    // keep at least the header reachable when the screen got smaller
    m.x = Math.min(Math.max(m.x, 120 - m.w), window.innerWidth - 120);
    m.y = Math.min(Math.max(m.y, 0), window.innerHeight - 60);
    Object.assign(it.el.style, {
      left: `${m.x}px`,
      top: `${m.y}px`,
      width: `${m.w}px`,
      height: `${m.h}px`,
      transform: 'none',
    });
    it.el.style.setProperty('--lx', '0px');
  }

  remove(id) {
    const it = this.items.get(id);
    if (!it) return;
    it.el.remove();
    this.items.delete(id);
    this.layout();
    this.onChange();
  }

  isOpen(id) {
    return !!this.items.get(id)?.open;
  }

  show(id) {
    const it = this.items.get(id);
    if (!it) return;
    if (!it.open) {
      it.open = true;
      it.el.hidden = false;
      it.el.classList.add('entering');
      requestAnimationFrame(() => requestAnimationFrame(() => it.el.classList.remove('entering')));
    }
    this.focus(id);
    this.layout();
    this.onChange();
  }

  hide(id) {
    const it = this.items.get(id);
    if (!it || !it.open) return;
    it.open = false;
    it.el.hidden = true;
    this.layout();
    this.onChange();
  }

  toggle(id) {
    if (this.isOpen(id)) this.hide(id);
    else this.show(id);
  }

  focus(id) {
    const it = this.items.get(id);
    if (!it) return;
    it.z = ++this.z;
    it.el.style.zIndex = String(it.z);
    if (it.slot === 'right') this.layout();
  }

  layout() {
    const W = window.innerWidth;
    const H = window.innerHeight;
    const wide = W >= 2300 || W / H >= 2.05;
    const dockSpace = 92;
    const gap = Math.round(Math.max(28, W * 0.012));

    const cw = Math.round(Math.min(Math.max(wide ? W * 0.34 : W * 0.56, 640), 1300));
    const ctop = Math.round(H * (wide ? 0.3 : 0.24));
    const ch = H - ctop - dockSpace;
    const cx = wide ? Math.round((W - cw) / 2) : Math.round(Math.max(gap, (W - cw) / 2));

    // windows the person placed by hand keep their place
    for (const [, it] of this.items) {
      if (it.open && it.manual) this.placeManual(it);
    }
    const open = [...this.items.entries()].filter(([, it]) => it.open && !it.manual);
    const place = (it, x, y, w, hgt, rot, origin, lx) => {
      Object.assign(it.el.style, {
        left: `${x}px`,
        top: `${y}px`,
        width: `${w}px`,
        height: `${hgt}px`,
        transformOrigin: origin,
        transform: rot ? `rotateY(${rot}deg)` : 'none',
      });
      it.el.style.setProperty('--lx', `${lx}px`);
    };

    // centre
    for (const [, it] of open.filter(([, it]) => it.slot === 'center')) {
      place(it, cx, ctop, cw, ch, 0, '50% 50%', 0);
    }

    // left column (stacked)
    const leftW = wide ? Math.min(500, cx - gap * 2) : Math.min(460, W - gap * 2);
    let ly = Math.round(H * (wide ? 0.2 : 0.06));
    const leftItems = open.filter(([, it]) => it.slot === 'left');
    const leftBottom = H - dockSpace;
    for (const [, it] of leftItems) {
      const want = typeof it.h === 'function' ? it.h(H) : it.h || 400;
      const hgt = Math.max(180, Math.min(want, leftBottom - ly));
      const x = wide ? cx - gap - leftW : gap;
      place(it, x, ly, leftW, hgt, wide ? 9 : 0, '100% 50%', -1);
      ly += hgt + gap * 0.6;
    }

    // right column: app windows cascade, the focused one in front
    const rx = cx + cw + gap;
    const rightW = wide ? Math.min(1100, W - rx - gap * 3) : Math.min(1040, W - gap * 2);
    const rightItems = open.filter(([, it]) => it.slot === 'right').sort((a, b) => (a[1].z || 0) - (b[1].z || 0));
    const n = rightItems.length;
    rightItems.forEach(([, it], i) => {
      const step = Math.min(42, 160 / Math.max(1, n - 1));
      const offset = (n - 1 - i) * step;
      const want = typeof it.h === 'function' ? it.h(H) : it.h || 720;
      const w = Math.min(it.w || rightW, rightW);
      const hgt = Math.min(want, H - dockSpace - Math.round(H * 0.14));
      const x = wide ? rx + offset : Math.max(gap, W - w - gap - offset);
      const y = Math.round(H * (wide ? 0.2 : 0.08)) + offset;
      place(it, x, y, w, hgt, wide ? -9 : 0, '0% 50%', 1);
    });
  }
}

const PLACE_KEY = 'akari-place-';

function loadPlacement(id) {
  try {
    const v = JSON.parse(localStorage.getItem(PLACE_KEY + id) || 'null');
    if (v && [v.x, v.y, v.w, v.h].every(Number.isFinite)) {
      // keep it on screen if the screen got smaller
      v.x = Math.min(v.x, window.innerWidth - 120);
      v.y = Math.min(v.y, window.innerHeight - 60);
      return v;
    }
  } catch {
    /* storage unavailable */
  }
  return null;
}

function savePlacement(id, v) {
  try {
    if (v) localStorage.setItem(PLACE_KEY + id, JSON.stringify(v));
    else localStorage.removeItem(PLACE_KEY + id);
  } catch {
    /* storage unavailable */
  }
}
