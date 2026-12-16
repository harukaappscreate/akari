import { h, bytes } from '../util/dom.js';
import { makePanel } from './stage.js';
import { MOODS, LAMP_COLORS } from '../scene/moods.js';

// Settings: thinking, web access, LAN access, the look of the space, power.
export class Settings {
  constructor({ api, onScene, confirm, toast, updater }) {
    this.api = api;
    this.updater = updater;
    this.onScene = onScene;
    this.confirm = confirm;
    this.toast = toast;
    this.status = null;
    this.panel = makePanel({ id: 'settings', title: '設定' });
    this.body = h('div', { class: 'settings-body' });
    this.panel.body.append(this.body);
  }

  get el() {
    return this.panel.el;
  }

  async patch(p) {
    try {
      const r = await this.api.put('/api/settings', p);
      if (r.restart) this.toast('接続の設定を変えたので、灯の中心部を再起動しています…');
    } catch (e) {
      this.toast(e.message);
    }
  }

  toggle(label, desc, checked, onchange) {
    const id = `set-${label}`;
    const input = h('input', { type: 'checkbox', class: 'switch', id, role: 'switch' });
    input.checked = !!checked;
    input.addEventListener('change', () => onchange(input.checked, input));
    return h('div', { class: 'setting' }, h('label', { for: id }, h('div', {}, label), h('div', { class: 'desc' }, desc)), input);
  }

  render(status) {
    this.status = status;
    if (!status) return;
    const s = status.settings || {};
    const scene = s.scene || {};
    const model = status.model || {};
    const info = model.info || {};

    const moods = h(
      'div',
      { class: 'moods' },
      Object.entries(MOODS).map(([key, m]) =>
        h('button', { 'aria-pressed': String(scene.mood === key), onclick: () => this.setScene({ mood: key }) }, m.label),
      ),
    );
    const swatches = h(
      'div',
      { class: 'swatches' },
      LAMP_COLORS.map((c) =>
        h('button', { class: 'swatch', style: { background: c }, 'aria-label': `灯りの色 ${c}`, 'aria-pressed': String(scene.light_color === c), onclick: () => this.setScene({ light_color: c }) }),
      ),
    );
    const bright = h('input', { type: 'range', min: '0.3', max: '1.8', step: '0.05', value: String(scene.brightness ?? 1), 'aria-label': '灯りの明るさ' });
    bright.addEventListener('input', () => this.onScene({ ...scene, brightness: Number(bright.value) }));
    bright.addEventListener('change', () => this.setScene({ brightness: Number(bright.value) }));

    const lan = s.lan_access
      ? h(
          'div',
          { class: 'lan-box' },
          h('div', {}, '同じネットワークの Mac などのブラウザで開けます:'),
          (status.lan_addresses || []).map((a) => h('div', {}, `http://${a}:${status.port}`)),
          s.lan_code ? h('div', {}, 'アクセスコード ', h('b', {}, s.lan_code)) : null,
        )
      : null;

    const modelLine =
      model.state === 'ready'
        ? `${info.name || model.file} ・ ${bytes(info.size_bytes)} ・ 記憶できる長さ ${info.n_ctx?.toLocaleString?.() ?? ''} トークン ・ ${status.backend === 'cuda' ? 'GPU で動作' : 'CPU で動作'}`
        : '準備中';

    const parts = [
      h('section', {}, h('h3', {}, 'AI'), h('div', { class: 'model-line' }, modelLine)),
      this.toggle('考えてから答える', 'じっくり考えてから答えます。考えた過程は会話の中で開いて読めます。', s.thinking, (v) => this.patch({ thinking: v })),
      this.toggle('Web を使う', 'Wikipedia の検索と Web ページの読み込みを AI に許可します。', s.web_access, (v) => this.patch({ web_access: v })),
      this.toggle('ほかの PC から使う', '同じネットワークの Mac などから、アクセスコードで灯を開けるようにします。', s.lan_access, async (v, input) => {
        if (v) {
          const ok = await this.confirm('ほかの PC からの接続を許可しますか？', '同じネットワークにいて、アクセスコードを知っている人は、灯と会話してファイルやアプリを扱えるようになります。', '許可する');
          if (!ok) {
            input.checked = false;
            return;
          }
        }
        this.patch({ lan_access: v });
      }),
      lan,
      h('section', {}, h('h3', {}, '空間'), moods, h('div', { style: { height: '12px' } }), swatches, h('div', { style: { height: '12px' } }), h('label', {}, h('div', { class: 'desc' }, '灯りの明るさ'), bright)),
      this.updater.section(status),
      h(
        'section',
        {},
        h('h3', {}, '電源'),
        h(
          'div',
          { class: 'power-row' },
          h('button', { onclick: () => this.power('reboot') }, '再起動'),
          h('button', { onclick: () => this.power('poweroff') }, '電源を切る'),
        ),
        h('div', { class: 'desc', style: { marginTop: '8px' } }, `Akari ${status.version}${status.build?.build ? ` #${status.build.build}` : ''} ・ llama.cpp ${status.llama_version || '—'}`),
      ),
    ];
    this.body.replaceChildren(...parts.filter(Boolean));
  }

  async setScene(p) {
    const next = { ...(this.status?.settings?.scene || {}), ...p };
    this.onScene(next);
    await this.patch({ scene: p });
  }

  async power(action) {
    const label = action === 'reboot' ? '再起動' : '電源を切る';
    const ok = await this.confirm(`${label}しますか？`, action === 'reboot' ? 'USB から Akari がもう一度起動します。' : 'USB を抜けば、次はいつもの Windows が起動します。', label);
    if (!ok) return;
    try {
      await this.api.post('/api/power', { action });
    } catch (e) {
      this.toast(e.message);
    }
  }
}
