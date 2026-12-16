import { h } from '../util/dom.js';

// Modal dialogs: confirmation (from the AI's tools or the UI), the LAN access code,
// short toasts and the power-off screen.
export class Dialogs {
  constructor(root) {
    this.root = root;
    this.remote = new Map(); // confirm id -> close fn
  }

  confirm(title, detail, okLabel = '許可する', cancelLabel = 'やめる') {
    return new Promise((resolve) => {
      const done = (v) => {
        back.remove();
        document.removeEventListener('keydown', onKey, true);
        resolve(v);
      };
      const onKey = (e) => {
        if (e.key === 'Escape') {
          e.stopPropagation();
          done(false);
        }
      };
      const ok = h('button', { class: 'primary', onclick: () => done(true) }, okLabel);
      const back = h(
        'div',
        { class: 'modal-back', role: 'dialog', 'aria-modal': 'true', 'aria-labelledby': 'dlg-title' },
        h('div', { class: 'modal' }, h('h2', { id: 'dlg-title' }, title), h('p', {}, detail), h('div', { class: 'buttons' }, h('button', { onclick: () => done(false) }, cancelLabel), ok)),
      );
      back._close = () => done(false);
      this.root.append(back);
      document.addEventListener('keydown', onKey, true);
      ok.focus();
      this.lastModal = back;
    });
  }

  /** A confirmation requested by the AI (all screens show it; the first answer wins). */
  remoteConfirm(e, answer) {
    this.confirm(e.title, e.detail, '許可する', 'やめる').then((v) => {
      this.remote.delete(e.id);
      answer(e.id, v);
    });
    this.remote.set(e.id, this.lastModal);
  }

  closeRemote(id) {
    const m = this.remote.get(id);
    if (m && m.isConnected) m.remove();
    this.remote.delete(id);
  }

  askCode() {
    return new Promise((resolve) => {
      const input = h('input', { inputmode: 'numeric', maxlength: '6', 'aria-label': 'アクセスコード', autocomplete: 'off' });
      const submit = () => {
        back.remove();
        resolve(input.value.trim());
      };
      input.addEventListener('keydown', (e) => e.key === 'Enter' && submit());
      const back = h(
        'div',
        { class: 'modal-back', role: 'dialog', 'aria-modal': 'true' },
        h('div', { class: 'modal' }, h('h2', {}, 'アクセスコードを入力してください'), h('p', {}, 'Akari の画面の「設定」→「ほかの PC から使う」に表示されている 6 桁の数字です。'), input, h('div', { class: 'buttons' }, h('button', { class: 'primary', onclick: submit }, '開く'))),
      );
      this.root.append(back);
      input.focus();
    });
  }

  toast(text, ms = 4200) {
    const t = h('div', { class: 'toast', role: 'status' }, text);
    this.root.append(t);
    setTimeout(() => t.remove(), ms);
  }

  powerScreen(action) {
    this.root.append(h('div', { class: 'power-screen' }, action === 'reboot' ? '再起動しています…' : '電源を切っています…（画面が消えたら USB を抜いてかまいません）'));
  }
}
