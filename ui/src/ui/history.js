import { h, shortDate } from '../util/dom.js';
import { makePanel } from './stage.js';

// Past conversations, newest first.
export class History {
  constructor({ api, onOpen, onDeleted, confirm }) {
    this.api = api;
    this.onOpen = onOpen;
    this.onDeleted = onDeleted;
    this.confirm = confirm;
    this.current = null;
    this.panel = makePanel({ id: 'history', title: 'これまでの会話' });
    this.list = h('ul', { class: 'list' });
    this.panel.body.append(this.list);
  }

  get el() {
    return this.panel.el;
  }

  setCurrent(id) {
    this.current = id;
    for (const li of this.list.children) li.classList.toggle('current', li.dataset.id === id);
  }

  async refresh() {
    let items = [];
    try {
      items = await this.api.get('/api/conversations');
    } catch {
      return;
    }
    if (!items.length) {
      this.list.replaceChildren(h('li', { class: 'empty-note' }, 'まだ会話はありません。'));
      return;
    }
    this.list.replaceChildren(
      ...items.map((c) =>
        h(
          'li',
          { dataset: { id: c.id }, class: c.id === this.current ? 'current' : '' },
          h('button', { class: 'open', onclick: () => this.onOpen(c.id) }, h('span', { class: 't' }, c.title), h('span', { class: 'd' }, shortDate(c.updated))),
          h(
            'button',
            {
              class: 'quiet',
              'aria-label': `「${c.title}」を削除`,
              onclick: async () => {
                const ok = await this.confirm(`「${c.title}」を削除しますか？`, '会話の記録が消え、元に戻せません。', '削除する');
                if (!ok) return;
                try {
                  await this.api.del(`/api/conversations/${c.id}`);
                  this.onDeleted(c.id);
                  this.refresh();
                } catch (e) {
                  this.onDeleted(null, e.message);
                }
              },
            },
            '削除',
          ),
        ),
      ),
    );
  }
}
