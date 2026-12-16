import { h, shortDate } from '../util/dom.js';
import { makePanel } from './stage.js';

// Apps the AI made. Each runs in a sandboxed iframe: scripts only, an opaque origin,
// no access to Akari's API, the files or the network beyond /lib (Three.js).
export class Apps {
  constructor({ api, stage, confirm, toast }) {
    this.api = api;
    this.stage = stage;
    this.confirm = confirm;
    this.toast = toast;
    this.windows = new Map(); // app id -> { panel, iframe }

    this.launcher = makePanel({ id: 'launcher', title: 'アプリ' });
    this.list = h('ul', { class: 'list' });
    this.launcher.body.append(this.list);
  }

  get launcherEl() {
    return this.launcher.el;
  }

  async refresh() {
    let apps = [];
    try {
      apps = await this.api.get('/api/apps');
    } catch {
      return;
    }
    if (!apps.length) {
      this.list.replaceChildren(h('li', { class: 'empty-note' }, 'まだアプリはありません。灯に「〜を作って」と頼むと、ここに増えていきます。'));
      return;
    }
    this.list.replaceChildren(
      ...apps.map((a) =>
        h(
          'li',
          {},
          h('button', { class: 'open', onclick: () => this.open(a) }, h('span', { class: 't' }, a.title), h('span', { class: 'd' }, `${a.description || ''} ${shortDate(a.updated)}・版 ${a.version}`)),
        ),
      ),
    );
  }

  async open(meta) {
    let data;
    try {
      data = await this.api.get(`/api/apps/${meta.id}`);
    } catch (e) {
      this.toast(e.message);
      return;
    }
    let w = this.windows.get(meta.id);
    if (!w) {
      const id = `app-${meta.id}`;
      const ver = h('span', { class: 'ver' });
      const iframe = h('iframe', {
        title: meta.title,
        sandbox: 'allow-scripts allow-pointer-lock allow-modals',
        referrerpolicy: 'no-referrer',
      });
      const panel = makePanel({
        id,
        title: meta.title,
        className: 'app-window',
        actions: [
          ver,
          h('button', { class: 'quiet', onclick: () => this.reload(meta.id) }, '再読み込み'),
          h('button', { class: 'quiet', onclick: () => this.remove(meta.id) }, '削除'),
          h('button', { class: 'quiet', 'aria-label': '閉じる', onclick: () => this.close(meta.id) }, '閉じる'),
        ],
      });
      panel.body.append(iframe);
      w = { panel, iframe, ver, id };
      this.windows.set(meta.id, w);
      this.stage.add(id, panel.el, { slot: 'right', h: (H) => Math.min(H * 0.66, 760) });
    }
    w.panel.setTitle(data.meta.title);
    w.panel.setSub(data.meta.description || '');
    w.ver.textContent = `版 ${data.meta.version}`;
    w.iframe.srcdoc = data.html;
    this.stage.show(w.id);
    this.refresh();
  }

  async reload(id) {
    const w = this.windows.get(id);
    if (w) this.open({ id, title: w.panel.el.querySelector('.panel-title').textContent });
  }

  close(id) {
    const w = this.windows.get(id);
    if (!w) return;
    w.iframe.srcdoc = '';
    this.stage.remove(w.id);
    this.windows.delete(id);
  }

  async remove(id) {
    const w = this.windows.get(id);
    const title = w?.panel.el.querySelector('.panel-title').textContent || 'このアプリ';
    const ok = await this.confirm(`「${title}」を削除しますか？`, 'すべての版が消え、元に戻せません。', '削除する');
    if (!ok) return;
    try {
      await this.api.del(`/api/apps/${id}`);
    } catch (e) {
      this.toast(e.message);
    }
    this.close(id);
    this.refresh();
  }
}
