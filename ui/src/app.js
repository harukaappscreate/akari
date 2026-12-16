import { Api } from './net/api.js';
import { h } from './util/dom.js';
import { Stage } from './ui/stage.js';
import { Chat } from './ui/chat.js';
import { History } from './ui/history.js';
import { Hud } from './ui/hud.js';
import { Settings } from './ui/settings.js';
import { Updater } from './ui/update.js';
import { Apps } from './ui/apps.js';
import { Setup } from './ui/setup.js';
import { Dialogs } from './ui/dialogs.js';

// Wires the pieces together: the core's event stream drives the chat, the light,
// the panels and the setup screen.
export class AkariApp {
  constructor() {
    this.api = new Api();
    this.dialogs = new Dialogs(document.getElementById('overlays'));
    this.stage = new Stage(document.getElementById('stage'));
    this.status = null;
    this.conversationId = null;
    this.world = null;
    this.mode = 'boot';

    const confirm = (t, d, ok) => this.dialogs.confirm(t, d, ok);
    const toast = (t) => this.dialogs.toast(t);

    this.chat = new Chat({
      onSend: (text) => this.send(text),
      onCancel: () => this.api.send({ type: 'cancel' }),
      onNew: () => this.newConversation(),
    });
    this.history = new History({
      api: this.api,
      confirm,
      onOpen: (id) => this.openConversation(id),
      onDeleted: (id, err) => {
        if (err) toast(err);
        if (id && id === this.conversationId) this.newConversation();
      },
    });
    this.hud = new Hud();
    this.updater = new Updater({ api: this.api, confirm });
    this.settings = new Settings({ api: this.api, confirm, toast, updater: this.updater, onScene: (s) => this.world?.setScene(s) });
    this.apps = new Apps({ api: this.api, stage: this.stage, confirm, toast });
    this.setup = new Setup({ api: this.api, toast });
    document.body.append(this.setup.el);

    this.stage.add('chat', this.chat.el, { slot: 'center' });
    this.stage.add('history', this.history.el, { slot: 'left', h: (H) => H * 0.36 });
    this.stage.add('hud', this.hud.el, { slot: 'left', h: () => 430 });
    this.stage.add('settings', this.settings.el, { slot: 'left', h: (H) => H * 0.62 });
    this.stage.add('launcher', this.apps.launcherEl, { slot: 'right', w: 520, h: (H) => H * 0.5 });
    this.stage.onChange = () => this.renderDock();

    this.dock = document.getElementById('dock');
    this.clock = h('span', { class: 'clock', 'aria-live': 'off' });
    setInterval(() => this.tickClock(), 1000);
    this.tickClock();

    this.bind();
    window.addEventListener('keydown', (e) => {
      if (e.key === 'PrintScreen' && this.mode === 'desktop' && this.status?.local !== false) {
        e.preventDefault();
        this.capture();
      }
    });
  }

  tickClock() {
    const d = new Date();
    this.clock.textContent = `${d.getMonth() + 1}月${d.getDate()}日 ${d.getHours()}:${String(d.getMinutes()).padStart(2, '0')}`;
  }

  renderDock() {
    const btn = (id, label, onclick) => h('button', { 'aria-pressed': String(this.stage.isOpen(id)), onclick: onclick || (() => this.togglePanel(id)) }, label);
    this.dock.replaceChildren(
      btn('history', '会話の記録'),
      btn('launcher', 'アプリ'),
      btn('hud', 'PC の状態'),
      btn('settings', '設定'),
      (this.captureBtn = h('button', { onclick: () => this.capture(), title: 'PrintScreen キーでも保存できます' }, '画面を保存')),
      this.clock,
    );
  }

  togglePanel(id) {
    this.stage.toggle(id);
    if (this.stage.isOpen(id)) {
      if (id === 'history') this.history.refresh();
      if (id === 'launcher') this.apps.refresh();
      if (id === 'settings') this.settings.render(this.status);
    }
  }

  async start() {
    this.setup.render(null);
    this.setup.show(true);
    this.api.connect();
    this.updater.resume();
  }

  // ------------------------------------------------------------ events

  bind() {
    const a = this.api;
    a.on('need_code', async () => {
      if (this.askingCode) return;
      this.askingCode = true;
      const code = await this.dialogs.askCode();
      this.askingCode = false;
      this.api.setCode(code);
      location.reload();
    });
    a.on('connection', ({ connected }) => {
      if (!connected && this.mode === 'desktop') this.chat.setReady(false, '灯の中心部に再接続しています…');
    });
    a.on('hello', (e) => this.applyStatus(e.status));
    a.on('status', (e) => this.applyStatus(e.status));
    a.on('stats', (e) => {
      this.hud.update(e);
      if (this.status && e.setup) {
        this.status.setup = e.setup;
        if (this.mode !== 'desktop') this.setup.render(this.status);
      }
    });
    a.on('error', (e) => this.dialogs.toast(e.message));

    a.on('turn_start', (e) => {
      if (this.conversationId !== e.conversation_id) {
        // a turn started elsewhere (another screen): follow it
        if (!this.pendingSend) this.openConversation(e.conversation_id, true);
      }
      this.pendingSend = false;
      this.conversationId = e.conversation_id;
      this.history.setCurrent(e.conversation_id);
      if (!this.ownTurn) this.chat.userMessage(e.text);
      this.ownTurn = false;
      this.chat.setTitle(e.title);
      this.chat.setBusy(true);
      this.world?.setActivity('thinking');
    });
    a.on('thinking', (e) => {
      if (!this.mine(e)) return;
      this.chat.thinkingText(e.text);
      this.world?.setActivity('thinking');
    });
    a.on('content', (e) => {
      if (!this.mine(e)) return;
      this.chat.contentText(e.text);
      this.world?.setActivity('speaking');
      this.world?.pulse(0.12);
    });
    a.on('tool_call_started', (e) => this.mine(e) && this.world?.setActivity('tool'));
    a.on('tool_call', (e) => {
      if (!this.mine(e)) return;
      this.chat.toolCall(e);
      this.world?.setActivity('tool');
      this.world?.ripple(1.2);
    });
    a.on('tool_result', (e) => {
      if (!this.mine(e)) return;
      this.chat.toolResult(e);
      this.world?.ripple(0.8);
    });
    a.on('gen_stats', (e) => {
      if (!this.mine(e)) return;
      this.chat.stats(e);
      this.hud.setSpeed(e.tokens_per_second);
      this.lastSpeed = e.tokens_per_second;
      this.updateMeta();
    });
    a.on('notice', (e) => this.mine(e) && this.chat.notice(e.text));
    a.on('turn_end', (e) => {
      if (this.mine(e)) this.chat.turnEnd(e);
      this.chat.setBusy(false);
      this.world?.setActivity(e.error ? 'error' : 'idle');
      if (e.error) setTimeout(() => this.world?.setActivity('idle'), 2500);
      if (this.stage.isOpen('history')) this.history.refresh();
    });
    a.on('confirm_request', (e) => {
      this.world?.setActivity('waiting');
      this.dialogs.remoteConfirm(e, (id, allow) => this.api.send({ type: 'confirm', id, allow }));
    });
    a.on('confirm_closed', (e) => {
      this.dialogs.closeRemote(e.id);
      this.world?.setActivity('tool');
    });
    a.on('ui', (e) => {
      if (e.action === 'open_app' && e.app) this.apps.open(e.app);
      if (e.action === 'close_app' && e.app_id) this.apps.close(e.app_id);
      if (e.action === 'scene' && e.scene) {
        const s = { ...(this.status?.settings?.scene || {}), ...e.scene };
        if (this.status?.settings) this.status.settings.scene = s;
        this.world?.setScene(s);
      }
    });
    a.on('power', (e) => this.dialogs.powerScreen(e.action));
  }

  mine(e) {
    return !e.conversation_id || e.conversation_id === this.conversationId;
  }

  updateMeta() {
    const st = this.status;
    if (!st) return;
    const info = st.model?.info || {};
    this.chat.setMeta([
      info.name || st.model?.file,
      st.backend === 'cuda' ? 'GPU' : st.backend === 'cpu' ? 'CPU' : null,
      this.lastSpeed ? `${this.lastSpeed.toFixed(1)} トークン/秒` : null,
      st.settings?.thinking ? '考えてから答える' : 'すぐ答える',
      st.settings?.web_access ? 'Web あり' : 'オフライン',
    ]);
  }

  applyStatus(st) {
    const first = !this.status;
    this.status = st;
    if (this.captureBtn) this.captureBtn.hidden = st.local === false;
    if (Setup.needed(st)) {
      this.mode = 'setup';
      this.setup.render(st);
      this.setup.show(true);
      this.dock.hidden = true;
      this.chat.setReady(false, 'AI の準備をしています…');
      return;
    }
    this.setup.show(false);
    this.dock.hidden = false;
    if (this.mode !== 'desktop') this.enterDesktop();
    this.chat.setReady(true);
    this.chat.setBusy(!!st.busy_conversation);
    if (this.stage.isOpen('settings')) this.settings.render(st);
    this.world?.setScene(st.settings?.scene);
    this.updateMeta();
    if (first && st.busy_conversation) this.openConversation(st.busy_conversation, true);
  }

  async enterDesktop() {
    this.mode = 'desktop';
    if (!this.world) {
      try {
        const { World } = await import('./scene/world.js');
        this.world = new World(document.getElementById('world'));
        this.world.setScene(this.status?.settings?.scene);
        this.world.start();
      } catch (e) {
        console.error('3D space unavailable', e);
      }
    }
    this.stage.show('chat');
    if (window.innerWidth >= 2300) {
      this.stage.show('hud');
    }
    this.renderDock();
    this.chat.input.focus();
  }

  // ------------------------------------------------------------ actions

  async capture() {
    if (this.capturing) return;
    this.capturing = true;
    // keep notices out of the picture
    for (const t of document.querySelectorAll('.toast')) t.remove();
    await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
    try {
      const r = await this.api.post('/api/capture');
      const flash = h('div', { class: 'capture-flash' });
      document.body.append(flash);
      setTimeout(() => flash.remove(), 500);
      this.dialogs.toast(`画面を保存しました: ${r.path}`);
    } catch (e) {
      this.dialogs.toast(e.message);
    } finally {
      this.capturing = false;
    }
  }

  send(text) {
    if (!this.status || this.status.model?.state !== 'ready') return false;
    this.chat.userMessage(text);
    this.ownTurn = true;
    this.pendingSend = true;
    const ok = this.api.send({ type: 'chat', conversation_id: this.conversationId, text });
    if (!ok) {
      this.dialogs.toast('灯の中心部とつながっていません。少し待ってからもう一度送ってください。');
      this.ownTurn = false;
      this.pendingSend = false;
    }
    return ok;
  }

  newConversation() {
    if (this.chat.busy) return;
    this.conversationId = null;
    this.chat.load(null);
    this.history.setCurrent(null);
  }

  async openConversation(id, keepBusy = false) {
    try {
      const conv = await this.api.get(`/api/conversations/${id}`);
      this.conversationId = id;
      this.chat.load(conv);
      this.history.setCurrent(id);
      if (keepBusy && this.status?.busy_conversation === id) {
        this.chat.cur = this.chat.newReply(true);
      }
    } catch (e) {
      this.dialogs.toast(e.message);
    }
  }
}
