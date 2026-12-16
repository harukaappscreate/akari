import { h } from '../util/dom.js';
import { renderMarkdown } from '../util/markdown.js';
import { makePanel } from './stage.js';

const TOOL_LABELS = {
  list_files: 'ファイル一覧',
  read_file: 'ファイルを読む',
  write_file: 'ファイルを保存',
  delete_file: 'ファイルを削除',
  create_app: 'アプリを作る',
  update_app: 'アプリを直す',
  list_apps: 'アプリ一覧',
  open_app: 'アプリを開く',
  delete_app: 'アプリを削除',
  system_info: 'PC の状態',
  set_scene: '空間を変える',
  web_search: 'Wikipedia を検索',
  fetch_url: 'Web ページを読む',
};

const SUGGESTIONS = [
  'この PC の状態を教えて',
  '25 分のポモドーロタイマーを作って',
  '星空の 3D 見本を作って',
  '空間を明け方の雰囲気にして',
];

// The conversation panel: messages, the AI's thinking, tool use and the input box.
export class Chat {
  constructor({ onSend, onCancel, onNew }) {
    this.onSend = onSend;
    this.onCancel = onCancel;
    this.busy = false;
    this.cur = null; // the reply being streamed

    this.panel = makePanel({
      id: 'chat',
      title: '灯',
      sub: '新しい会話',
      className: 'chat',
      actions: [h('button', { class: 'quiet', onclick: () => onNew() }, '新しい会話')],
    });
    this.log = h('div', { class: 'log', role: 'log', 'aria-live': 'polite' });
    this.panel.body.append(this.log);

    this.input = h('textarea', {
      rows: 1,
      placeholder: '灯に話しかける（Enter で送信・Shift+Enter で改行）',
      'aria-label': 'メッセージ',
    });
    this.input.addEventListener('input', () => this.autosize());
    this.input.addEventListener('keydown', (e) => {
      // never send while the Japanese IME is composing
      if (e.isComposing || e.keyCode === 229) return;
      if (e.key === 'Enter' && !e.shiftKey) {
        e.preventDefault();
        this.submit();
      }
      if (e.key === 'Escape' && this.busy) this.onCancel();
    });
    this.sendBtn = h('button', { class: 'primary', onclick: () => this.submit() }, '送る');
    this.stopBtn = h('button', { onclick: () => this.onCancel(), hidden: true }, '止める');
    this.meta = h('div', { class: 'meta' });
    const composer = h('div', { class: 'composer' }, this.input, h('div', { class: 'actions' }, this.stopBtn, this.sendBtn), this.meta);
    this.panel.el.append(composer);
    this.renderEmpty();
  }

  get el() {
    return this.panel.el;
  }

  autosize() {
    this.input.style.height = 'auto';
    this.input.style.height = `${Math.min(this.input.scrollHeight + 2, 220)}px`;
  }

  submit(text) {
    const t = (text ?? this.input.value).trim();
    if (!t || this.busy) return;
    if (this.onSend(t)) {
      this.input.value = '';
      this.autosize();
    }
  }

  setReady(ready, reason = '') {
    this.input.disabled = !ready;
    this.sendBtn.disabled = !ready;
    this.input.placeholder = ready ? '灯に話しかける（Enter で送信・Shift+Enter で改行）' : reason;
  }

  setBusy(b) {
    this.busy = b;
    this.stopBtn.hidden = !b;
    this.sendBtn.hidden = b;
    if (!b) this.input.focus();
  }

  setMeta(parts) {
    this.meta.replaceChildren(...parts.filter(Boolean).map((p) => h('span', {}, p)));
  }

  setTitle(t) {
    this.panel.setSub(t || '新しい会話');
  }

  renderEmpty() {
    this.log.replaceChildren(
      h(
        'div',
        { class: 'empty' },
        h('p', { class: 'greet' }, '灯です。何をしましょうか。'),
        h('p', { class: 'hint' }, 'この PC の中だけで考えて答えます。ファイルの整理や、小さなアプリ作りもできます。'),
        h('div', { class: 'suggestions' }, SUGGESTIONS.map((s) => h('button', { onclick: () => this.submit(s) }, s))),
      ),
    );
  }

  scroll(force = false) {
    const nearBottom = this.log.scrollHeight - this.log.scrollTop - this.log.clientHeight < 160;
    if (force || nearBottom) this.log.scrollTop = this.log.scrollHeight;
  }

  /** Renders a stored conversation (messages in the API shape). */
  load(conv) {
    this.cur = null;
    this.setTitle(conv?.title);
    const msgs = conv?.messages || [];
    if (!msgs.length) return this.renderEmpty();
    this.log.replaceChildren();
    let reply = null;
    const toolEls = new Map();
    for (const m of msgs) {
      if (m.role === 'user') {
        reply = null;
        this.log.append(h('div', { class: 'msg user' }, m.content));
      } else if (m.role === 'assistant') {
        if (!reply) reply = this.newReply(false);
        if (m.reasoning_content) {
          reply.thought.textContent += (reply.thought.textContent ? '\n\n' : '') + m.reasoning_content;
          reply.thinking.hidden = false;
        }
        if (m.content) {
          reply.text += (reply.text ? '\n\n' : '') + m.content;
          reply.body.innerHTML = renderMarkdown(reply.text);
        }
        for (const c of m.tool_calls || []) {
          const el = this.toolChip(c.function?.name, 'ok', '');
          reply.tools.append(el);
          toolEls.set(c.id, el);
        }
      } else if (m.role === 'tool') {
        const el = toolEls.get(m.tool_call_id);
        if (el) {
          const ok = !String(m.content || '').startsWith('エラー');
          el.className = `tool ${ok ? 'ok' : 'ng'}`;
          el.querySelector('.result').textContent = String(m.content || '').split('\n')[0].slice(0, 120);
        }
      }
    }
    this.scroll(true);
  }

  newReply(streaming = true) {
    if (this.log.querySelector('.empty')) this.log.replaceChildren();
    const thought = h('div', { class: 'thought' });
    const summary = h('summary', {}, '考えています…');
    const thinking = h('details', { class: 'thinking', hidden: true }, summary, thought);
    const tools = h('div', { class: 'tools' });
    const body = h('div', { class: 'md' });
    const notices = h('div');
    const stat = h('div', { class: 'stat-line' });
    const el = h('div', { class: `msg akari${streaming ? ' streaming' : ''}` }, thinking, tools, body, notices, stat);
    this.log.append(el);
    const r = { el, thinking, summary, thought, tools, body, notices, stat, text: '', thinkStart: performance.now(), pending: false, toolEls: new Map() };
    return r;
  }

  userMessage(text) {
    if (this.log.querySelector('.empty')) this.log.replaceChildren();
    this.log.append(h('div', { class: 'msg user' }, text));
    this.cur = this.newReply(true);
    this.scroll(true);
  }

  toolChip(name, state, result) {
    return h(
      'div',
      { class: `tool ${state}` },
      h('span', { class: 'mark' }),
      h('span', { class: 'name' }, TOOL_LABELS[name] || name || '道具'),
      h('span', { class: 'result' }, result),
    );
  }

  // ---- streamed events from the core

  ensureReply() {
    if (!this.cur) this.cur = this.newReply(true);
    return this.cur;
  }

  thinkingText(t) {
    const r = this.ensureReply();
    if (r.thinking.hidden) {
      r.thinking.hidden = false;
      r.thinking.open = true;
      r.thinkStart = performance.now();
    }
    r.thought.textContent += t;
    r.thought.scrollTop = r.thought.scrollHeight;
    this.scroll();
  }

  contentText(t) {
    const r = this.ensureReply();
    if (r.thinking.open && !r.thinking.hidden) {
      r.thinking.open = false;
      const sec = ((performance.now() - r.thinkStart) / 1000).toFixed(0);
      r.summary.textContent = `${sec} 秒考えました`;
    }
    r.text += t;
    if (!r.pending) {
      r.pending = true;
      requestAnimationFrame(() => {
        r.pending = false;
        r.body.innerHTML = renderMarkdown(r.text);
        this.scroll();
      });
    }
  }

  toolCall(e) {
    const r = this.ensureReply();
    if (r.thinking.open) {
      r.thinking.open = false;
      r.summary.textContent = '考えた過程';
    }
    const el = this.toolChip(e.name, 'running', '実行中…');
    r.tools.append(el);
    r.toolEls.set(e.id, el);
    this.scroll();
  }

  toolResult(e) {
    const r = this.ensureReply();
    const el = r.toolEls.get(e.id);
    if (el) {
      el.className = `tool ${e.ok ? 'ok' : 'ng'}`;
      el.querySelector('.result').textContent = e.summary || '';
    }
    // the next round's answer goes below the tools
    if (r.text) {
      r.text += '\n\n';
    }
  }

  notice(text) {
    const r = this.ensureReply();
    r.notices.append(h('div', { class: 'notice' }, text));
    this.scroll();
  }

  stats(e) {
    const r = this.ensureReply();
    r.stat.textContent = `${e.tokens_per_second.toFixed(1)} トークン/秒 ・ ${e.generated_tokens} トークン生成 ・ 入力 ${e.prompt_tokens}（再利用 ${e.reused_tokens}）`;
  }

  turnEnd(e) {
    const r = this.cur;
    if (r) {
      r.el.classList.remove('streaming');
      if (r.thinking.open) {
        r.thinking.open = false;
        r.summary.textContent = '考えた過程';
      }
      if (!r.text && !r.tools.children.length && !e.error) {
        r.body.innerHTML = renderMarkdown(e.summary?.cancelled ? '（止めました）' : '（答えがありませんでした）');
      }
      if (e.error) r.notices.append(h('div', { class: 'notice' }, e.error));
    }
    this.cur = null;
    if (e.title) this.setTitle(e.title);
    this.scroll();
  }
}
