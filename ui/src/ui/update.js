import { h, bytes } from '../util/dom.js';

// Updating Akari in place: ask GitHub for a newer build (only when the button is
// pressed), then let akari-update replace Akari's files and restart. Models, chats
// and files on the USB stay as they are.
const ACTIVE = new Set(['queued', 'checking', 'downloading', 'verifying', 'packages', 'installing', 'done']);

export class Updater {
  constructor({ api, confirm }) {
    this.api = api;
    this.confirm = confirm;
    this.result = null; // last check
    this.checking = false;
    this.screen = null;
    this.timer = 0;
    this.box = h('div', { class: 'update-box' });
  }

  // the "アップデート" part of Settings
  section(status) {
    this.status = status;
    this.renderBox();
    return h('section', {}, h('h3', {}, 'アップデート'), this.box);
  }

  renderBox() {
    const b = this.status?.build || {};
    const current = b.build
      ? `いまの版は #${b.build}（${b.date || ''}・${b.commit || ''}）です。`
      : 'いまの版の番号がわかりません（開発中の環境です）。';
    const r = this.result;
    let line = null;
    let action = null;
    if (this.checking) {
      line = h('div', { class: 'desc' }, 'GitHub で新しい版を確かめています…');
    } else if (r?.error) {
      line = h('div', { class: 'desc warn' }, r.error);
    } else if (r?.available) {
      line = h('div', {}, `新しい版 #${r.latest.build}（${(r.latest.date || '').slice(0, 10)}・ダウンロード ${bytes(r.latest.size)}）があります。`);
      action =
        this.status?.local === false
          ? h('div', { class: 'desc' }, 'アップデートは Akari の PC の画面から行えます。')
          : h('button', { class: 'primary', onclick: () => this.apply(r.latest) }, 'アップデートする');
    } else if (r) {
      line = h('div', { class: 'desc' }, `最新の版です（#${r.current}）。`);
    }
    this.box.replaceChildren(
      h('div', { class: 'desc' }, current),
      line,
      h(
        'div',
        { class: 'power-row' },
        h('button', { onclick: () => this.check(), disabled: this.checking }, '新しい版を確かめる'),
        action,
      ),
      h('div', { class: 'desc' }, 'ボタンを押したときだけインターネットにつなぎます。モデル・会話・ファイルはそのまま残ります。'),
    );
  }

  async check() {
    this.checking = true;
    this.renderBox();
    try {
      this.result = await this.api.post('/api/update/check');
    } catch (e) {
      this.result = { error: e.message };
    }
    this.checking = false;
    this.renderBox();
  }

  async apply(latest) {
    const ok = await this.confirm(
      `#${latest.build} にアップデートしますか？`,
      `GitHub から新しい版（${bytes(latest.size)}）をダウンロードして入れ替え、自動で再起動します。数分かかります。モデル・会話・ファイルはそのまま残ります。終わるまで USB を抜いたり電源を切ったりしないでください。`,
      'アップデートする',
    );
    if (!ok) return;
    this.showScreen({ phase: 'queued', message: 'アップデートを始めます', progress: 0 });
    try {
      await this.api.post('/api/update/apply', { build: latest.build });
    } catch (e) {
      this.showScreen({ phase: 'error', message: e.message });
      return;
    }
    this.follow();
  }

  // on start: an update may be running already (this page was reloaded)
  async resume() {
    try {
      const r = await this.api.get('/api/update');
      if (r.status && ACTIVE.has(r.status.phase) && r.status.build > (r.current?.build ?? 0)) {
        this.showScreen(r.status);
        this.follow();
      }
    } catch {
      /* not important */
    }
  }

  follow() {
    clearInterval(this.timer);
    let lastPhase = '';
    this.timer = setInterval(async () => {
      try {
        const r = await this.api.get('/api/update');
        const st = r.status;
        if (!st) return;
        lastPhase = st.phase;
        this.showScreen(st);
        if (st.phase === 'error') clearInterval(this.timer);
      } catch {
        // akari-core is gone: the PC is restarting
        if (lastPhase === 'done' || lastPhase === 'installing') {
          this.showScreen({ phase: 'done', message: '再起動しています…', progress: 100 });
        }
      }
    }, 1000);
  }

  showScreen(st) {
    if (!this.screen) {
      this.bar = h('div', { class: 'update-bar' }, h('i'));
      this.msg = h('div', { class: 'update-msg' });
      this.note = h('div', { class: 'update-note' });
      this.closeBtn = h('button', { onclick: () => this.hideScreen() }, '閉じる');
      this.screen = h('div', { class: 'power-screen update-screen' }, h('div', { class: 'update-inner' }, this.msg, this.bar, this.note, this.closeBtn));
      document.body.append(this.screen);
    }
    const error = st.phase === 'error';
    this.msg.textContent = st.message || '';
    this.bar.hidden = error;
    this.bar.firstChild.style.width = `${Math.max(0, Math.min(100, st.progress ?? 0))}%`;
    this.bar.classList.toggle('indeterminate', st.phase !== 'downloading' && st.phase !== 'done' && !error);
    this.note.textContent = error ? '' : 'USB を抜いたり電源を切ったりしないでください。';
    this.closeBtn.hidden = !error;
  }

  hideScreen() {
    clearInterval(this.timer);
    this.screen?.remove();
    this.screen = null;
    this.result = null;
    this.renderBox();
  }
}
