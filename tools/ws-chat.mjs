// Developer tool: sends one chat message to akari-core over WebSocket and prints the event stream.
// usage: node tools/ws-chat.mjs "message" [port] [--allow]
const [,, text = 'こんにちは', port = '7860', flag] = process.argv;
const ws = new WebSocket(`ws://127.0.0.1:${port}/api/ws`);
let think = 0, content = '';
const t0 = Date.now();
ws.onmessage = (m) => {
  const e = JSON.parse(m.data);
  switch (e.type) {
    case 'hello': ws.send(JSON.stringify({ type: 'chat', text })); break;
    case 'thinking': think += e.text.length; break;
    case 'content': content += e.text; process.stdout.write(e.text); break;
    case 'tool_call': console.log(`\n[tool_call] ${e.name} ${JSON.stringify(e.arguments).slice(0, 300)}`); break;
    case 'tool_result': console.log(`[tool_result] ok=${e.ok} ${e.summary}`); break;
    case 'confirm_request': console.log(`[confirm] ${e.title}`); ws.send(JSON.stringify({ type: 'confirm', id: e.id, allow: flag === '--allow' })); break;
    case 'gen_stats': console.log(`\n[stats] prompt=${e.prompt_tokens} reused=${e.reused_tokens} gen=${e.generated_tokens} ${e.tokens_per_second.toFixed(1)} tok/s stop=${e.stop}`); break;
    case 'notice': console.log(`[notice] ${e.text}`); break;
    case 'ui': console.log(`[ui] ${e.action}`); break;
    case 'error': console.log(`[error] ${e.message}`); ws.close(); break;
    case 'turn_end': console.log(`\n[turn_end] thinking_chars=${think} ${e.error ?? ''} ${((Date.now() - t0) / 1000).toFixed(1)}s`); ws.close(); break;
  }
};
ws.onerror = (e) => { console.error('ws error', e.message); process.exit(1); };
