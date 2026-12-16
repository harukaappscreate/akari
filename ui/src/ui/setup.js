import { h, bytes, duration } from '../util/dom.js';

// First-boot screen. Plain HTML (no WebGL): before the NVIDIA driver is installed
// the screen is drawn without the GPU.
//
// Inputs: status.setup (written by the root setup service) and status.model
// (from akari-core). Shown until the model is ready.
export class Setup {
  constructor({ api, toast }) {
    this.api = api;
    this.toast = toast;
    this.countdown = null;
    this.el = h('div', { class: 'setup', hidden: true });
    this.inner = h('div', { class: 'setup-inner' });
    this.el.append(this.inner);
  }

  static needed(status) {
    if (!status) return true;
    return status.model?.state !== 'ready';
  }

  show(on) {
    this.el.hidden = !on;
    if (!on) this.stopCountdown();
  }

  stopCountdown() {
    if (this.countdown) clearInterval(this.countdown.timer);
    this.countdown = null;
  }

  startCountdown() {
    if (this.countdown) return;
    this.countdown = { left: 15 };
    this.countdown.timer = setInterval(() => {
      this.countdown.left -= 1;
      if (this.countdown.left <= 0) {
        this.stopCountdown();
        this.reboot();
      } else {
        this.render(this.last);
      }
    }, 1000);
  }

  async reboot() {
    try {
      await this.api.post('/api/power', { action: 'reboot' });
    } catch (e) {
      this.toast(e.message);
    }
  }

  async retry() {
    try {
      await this.api.post('/api/model/retry');
    } catch (e) {
      this.toast(e.message);
    }
  }

  render(status) {
    this.last = status;
    if (!status) {
      this.inner.replaceChildren(h('div', { class: 'mark' }, '灯'), h('h1', {}, 'Akari を起動しています'), h('p', { class: 'lead' }, '少しお待ちください。'));
      return;
    }
    const setup = status.setup || {};
    const model = status.model || {};
    const phase = setup.phase || 'none';

    const step = (name, state, detail, extra) =>
      h('li', { class: `step ${state}` }, h('span', { class: 'dot', 'aria-hidden': 'true' }), h('div', {}, h('div', { class: 'name' }, name), detail ? h('div', { class: 'detail' }, detail) : null, extra || null));

    // 1. data area
    const dataState = setup.data === 'failed' ? 'error' : setup.data ? 'done' : 'active';
    const dataDetail = setup.data === 'created' ? 'USB の残りの領域を、データ用に用意しました（Mac や Windows からも読めます）。' : setup.data === 'failed' ? 'データ領域を作れませんでした。' : '';

    // 2. network
    const netState = setup.network === 'ok' ? 'done' : setup.network === 'failed' ? 'error' : setup.network ? 'active' : 'pending';
    const netDetail = setup.network === 'failed' ? 'インターネットにつながりません。LAN ケーブルを確認してください。' : setup.network === 'waiting' ? 'LAN の接続を待っています…' : '';

    // 3. GPU driver
    const drv = setup.driver;
    const drvState = drv === 'installed' || drv === 'not_needed' || drv === 'present' ? 'done' : drv === 'failed' ? 'error' : drv === 'installing' ? 'active' : 'pending';
    const drvDetail = {
      installing: 'Ubuntu の公式配布元から NVIDIA ドライバを入れています（数分かかります）。',
      installed: 'NVIDIA ドライバを入れました。再起動すると使えるようになります。',
      present: status.backend === 'cuda' ? 'RTX の GPU で AI を動かしています。' : 'ドライバは入っています。',
      not_needed: 'NVIDIA の GPU が見つからないため、CPU で動かします。',
      failed: 'ドライバを入れられませんでした。下の記録を見てください。',
    }[drv] || '';

    // 4. model
    let mState = 'pending';
    let mDetail = '';
    let mExtra = null;
    const dm = status.default_model || {};
    if (model.state === 'downloading') {
      const p = model.progress || {};
      const frac = p.total ? p.downloaded / p.total : 0;
      const eta = p.bytes_per_sec > 0 ? (p.total - p.downloaded) / p.bytes_per_sec : NaN;
      mState = 'active';
      mDetail = `${dm.name || 'AI モデル'} をダウンロードしています: ${bytes(p.downloaded)} / ${bytes(p.total)}${p.bytes_per_sec ? ` ・ ${bytes(p.bytes_per_sec)}/秒` : ''}${Number.isFinite(eta) ? ` ・ 残り約 ${duration(eta)}` : ''}`;
      mExtra = h('div', {}, h('div', { class: 'progress' }, h('i', { style: { width: `${(frac * 100).toFixed(1)}%` } })), p.message ? h('div', { class: 'detail' }, p.message) : null);
    } else if (model.state === 'waiting_for_setup') {
      mState = 'pending';
      mDetail = 'GPU ドライバの準備が終わってからダウンロードを始めます（USB への書き込みが重ならないように）。';
    } else if (model.state === 'waiting_for_driver') {
      mState = 'done';
      mDetail = 'モデルは USB に入りました。GPU の準備ができると使えます。';
    } else if (model.state === 'loading') {
      mState = 'active';
      mDetail = `${model.file} を GPU に読み込んでいます…`;
      mExtra = h('div', { class: 'progress' }, h('i', { style: { width: `${((model.progress || 0) * 100).toFixed(0)}%` } }));
    } else if (model.state === 'error') {
      mState = 'error';
      mDetail = model.message;
    } else if (model.state === 'missing') {
      mState = 'error';
      mDetail = 'モデルのファイルがありません。USB の models フォルダに GGUF ファイルを置いてください。';
    } else if (model.state === 'ready') {
      mState = 'done';
    } else {
      mState = 'active';
      mDetail = '確認しています…';
    }

    // 5. reboot
    const needReboot = phase === 'reboot';
    const canReboot = needReboot && (model.state === 'waiting_for_driver' || model.state === 'error');
    if (canReboot) this.startCountdown();
    else this.stopCountdown();
    const rebootDetail = needReboot
      ? canReboot
        ? `${this.countdown ? this.countdown.left : 15} 秒後に再起動します。`
        : 'ダウンロードが終わったら、自動で再起動します。'
      : '';

    const stuck = model.state === 'waiting_for_driver' && (phase === 'done' || phase === 'skipped' || phase === 'error');

    let lead = '初めての起動なので、必要なものを準備しています。終わると自動で始まります。';
    if (stuck) lead = 'GPU ドライバの準備ができていないようです。再起動するか、もう一度試してください。';
    if (phase === 'error') lead = setup.message || 'セットアップの途中で問題が起きました。';

    const buttons = [];
    if (canReboot || stuck || phase === 'error' || drv === 'failed') buttons.push(h('button', { class: 'primary', onclick: () => this.reboot() }, '今すぐ再起動'));
    if (model.state === 'error' || model.state === 'missing' || stuck) buttons.push(h('button', { onclick: () => this.retry() }, 'もう一度試す'));

    this.inner.replaceChildren(
      h('div', { class: 'mark', 'aria-hidden': 'true' }, '灯'),
      h('h1', {}, 'Akari を準備しています'),
      h('p', { class: 'lead' }, lead),
      h(
        'ol',
        { class: 'steps' },
        step('データ領域', dataState, dataDetail),
        step('インターネット', netState, netDetail),
        step('GPU ドライバ', drvState, drvDetail),
        step('AI モデル', mState, mDetail, mExtra),
        needReboot ? step('再起動', canReboot ? 'active' : 'pending', rebootDetail) : null,
      ),
      setup.log_tail && (drv === 'installing' || drv === 'failed' || phase === 'error') ? h('div', { class: 'log-tail' }, setup.log_tail) : null,
      buttons.length ? h('div', { class: 'buttons' }, buttons) : null,
      h('p', { class: 'note' }, '記録は USB の logs フォルダに残ります。困ったときは、その USB を Mac に挿して中身を見せてください。'),
    );
  }
}
