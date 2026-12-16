// REST + WebSocket client for akari-core. Reconnects on its own; LAN clients
// add the access code shown on the Akari screen.

const CODE_KEY = 'akari-lan-code';

export class Api {
  constructor() {
    this.code = sessionStorage.getItem(CODE_KEY) || '';
    this.handlers = new Map();
    this.ws = null;
    this.connected = false;
    this.retry = 0;
  }

  on(type, fn) {
    if (!this.handlers.has(type)) this.handlers.set(type, []);
    this.handlers.get(type).push(fn);
  }

  emit(type, data) {
    for (const fn of this.handlers.get(type) || []) fn(data);
    for (const fn of this.handlers.get('*') || []) fn(data);
  }

  setCode(code) {
    this.code = code;
    sessionStorage.setItem(CODE_KEY, code);
  }

  async request(method, path, body) {
    const headers = { 'content-type': 'application/json' };
    if (this.code) headers['x-akari-code'] = this.code;
    const res = await fetch(path, { method, headers, body: body ? JSON.stringify(body) : undefined });
    if (res.status === 401) {
      this.emit('need_code', {});
      throw new Error('アクセスコードが必要です');
    }
    const data = await res.json().catch(() => ({}));
    if (!res.ok) throw new Error(data.error || `HTTP ${res.status}`);
    return data;
  }

  get(path) { return this.request('GET', path); }
  put(path, body) { return this.request('PUT', path, body); }
  post(path, body) { return this.request('POST', path, body || {}); }
  del(path) { return this.request('DELETE', path); }

  connect() {
    const proto = location.protocol === 'https:' ? 'wss' : 'ws';
    const q = this.code ? `?code=${encodeURIComponent(this.code)}` : '';
    const ws = new WebSocket(`${proto}://${location.host}/api/ws${q}`);
    this.ws = ws;
    ws.onopen = () => {
      this.connected = true;
      this.retry = 0;
      this.emit('connection', { connected: true });
    };
    ws.onmessage = (m) => {
      let data;
      try {
        data = JSON.parse(m.data);
      } catch {
        return;
      }
      this.emit(data.type, data);
    };
    ws.onclose = () => {
      const was = this.connected;
      this.connected = false;
      if (was) this.emit('connection', { connected: false });
      this.retry = Math.min(this.retry + 1, 10);
      setTimeout(() => this.connect(), 400 * this.retry);
    };
    ws.onerror = () => {
      // a LAN client without a valid code gets refused here; ask for it
      if (!location.hostname.match(/^(127\.0\.0\.1|localhost)$/) && !this.connected) {
        this.get('/api/status').catch(() => {});
      }
    };
  }

  send(obj) {
    if (this.ws && this.ws.readyState === WebSocket.OPEN) {
      this.ws.send(JSON.stringify(obj));
      return true;
    }
    return false;
  }
}
