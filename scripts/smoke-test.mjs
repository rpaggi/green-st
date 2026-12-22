// Smoke test E2E via Chrome DevTools Protocol (WebView2 com --remote-debugging-port).
// Uso: node scripts/smoke-test.mjs <webSocketDebuggerUrl>
const wsUrl = process.argv[2];
if (!wsUrl) {
  console.error("uso: node scripts/smoke-test.mjs <webSocketDebuggerUrl>");
  process.exit(2);
}

const ws = new WebSocket(wsUrl);
await new Promise((resolve, reject) => {
  ws.onopen = resolve;
  ws.onerror = (e) => reject(new Error("falha ao conectar no WebSocket: " + (e?.message || "erro")));
});

let seq = 0;
const pending = new Map();
ws.onmessage = (ev) => {
  const msg = JSON.parse(ev.data);
  if (msg.id && pending.has(msg.id)) {
    pending.get(msg.id)(msg);
    pending.delete(msg.id);
  }
};

function send(method, params = {}) {
  return new Promise((resolve) => {
    const id = ++seq;
    pending.set(id, resolve);
    ws.send(JSON.stringify({ id, method, params }));
  });
}

async function evalJs(expression) {
  const r = await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
  if (r.error) throw new Error("CDP: " + JSON.stringify(r.error));
  const ex = r.result?.exceptionDetails;
  if (ex) throw new Error("JS exception: " + (ex.exception?.description || ex.text));
  return r.result?.result?.value;
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function waitFor(label, expression, timeoutMs = 25000) {
  const start = Date.now();
  let last;
  while (Date.now() - start < timeoutMs) {
    try {
      last = await evalJs(expression);
      if (last) return last;
    } catch (e) {
      last = "erro: " + e.message;
    }
    await sleep(300);
  }
  throw new Error(`timeout aguardando ${label} (último valor: ${JSON.stringify(last)})`);
}

const results = {};

// 1. Página carregada e init() concluiu (refreshSettings preencheu os caminhos)
await waitFor("init do frontend", `!!(window.__TAURI__ && document.getElementById('db-path').textContent.includes('green-st.sqlite'))`);
results.dbPath = await evalJs(`document.getElementById('db-path').textContent`);
results.downloadDir = await evalJs(`document.getElementById('download-dir').textContent`);
results.initialBadge = await evalJs(`document.getElementById('key-badge').textContent`);
console.log("PASS init:", results.dbPath, "|", results.downloadDir, "| badge:", results.initialBadge);

// 2. Busca na Steam pelo frontend
await evalJs(`(() => {
  const input = document.getElementById('search-input');
  input.value = 'FEZ';
  document.getElementById('btn-search').click();
  return true;
})()`);
await waitFor("resultados da busca", `document.querySelectorAll('.result-item').length > 0`);
results.resultCount = await evalJs(`document.querySelectorAll('.result-item').length`);
results.resultsStatus = await evalJs(`document.getElementById('search-status').textContent`);
console.log("PASS busca:", results.resultCount, "resultados |", results.resultsStatus);

// 3. Seleciona o resultado "FEZ" (ou o primeiro) e aguarda detalhes
await evalJs(`(() => {
  const items = [...document.querySelectorAll('.result-item')];
  const fez = items.find(i => i.querySelector('.result-name')?.textContent.trim().toUpperCase() === 'FEZ');
  (fez || items[0]).click();
  return true;
})()`);
await waitFor("detalhes do jogo", `(() => {
  const t = document.getElementById('game-type').textContent;
  const d = document.getElementById('game-dev').textContent;
  return t !== '…' && t !== '' && d !== '…' && d !== '';
})()`);
results.game = await evalJs(`(() => ({
  name: document.getElementById('game-name').textContent,
  appid: document.getElementById('game-appid').textContent,
  type: document.getElementById('game-type').textContent,
  release: document.getElementById('game-release').textContent,
  price: document.getElementById('game-price').textContent,
  short: document.getElementById('game-short').textContent.slice(0, 90),
  aboutLen: document.getElementById('game-description').textContent.length,
  developers: document.getElementById('game-dev').textContent,
  genres: document.getElementById('game-genres').textContent,
  platforms: document.getElementById('game-platforms').textContent,
}))()`);
console.log("PASS detalhes:", JSON.stringify(results.game, null, 2));

// 4. Download sem chave deve ser bloqueado com mensagem clara
await evalJs(`document.getElementById('btn-download').click()`);
await waitFor("bloqueio sem chave", `!document.getElementById('toast').classList.contains('hidden') && document.getElementById('toast').textContent.includes('API key')`);
results.noKeyToast = await evalJs(`document.getElementById('toast').textContent`);
console.log("PASS sem chave:", results.noKeyToast);

// 5. Salvar chave dummy pela UI -> SQLite
const dummyKey = "smm_teste_smoke_1234567890abcdef";
await evalJs(`(() => {
  document.getElementById('settings-panel').classList.remove('hidden');
  document.getElementById('api-key').value = ${JSON.stringify(dummyKey)};
  document.getElementById('btn-save-key').click();
  return true;
})()`);
await waitFor("chave salva", `document.getElementById('key-badge').textContent.includes('configurada')`);
results.keyStatusAfterSave = await evalJs(`document.getElementById('key-status').textContent`);
results.keyInputPlaceholder = await evalJs(`document.getElementById('api-key').placeholder`);
console.log("PASS salvar chave (mascarada):", results.keyStatusAfterSave, "| placeholder:", results.keyInputPlaceholder);

// 6. Consultar status no HubCap com chave inválida -> deve mostrar erro HTTP 401/403
await evalJs(`document.getElementById('btn-status').click()`);
await waitFor("resposta de erro do HubCap", `(() => {
  const m = document.getElementById('hubcap-message');
  return !m.classList.contains('hidden') && m.classList.contains('err') && m.textContent.length > 0;
})()`);
results.hubcapInvalidKeyMessage = await evalJs(`document.getElementById('hubcap-message').textContent`);
console.log("PASS HubCap com chave inválida:", results.hubcapInvalidKeyMessage);

// 7. Remover chave -> volta para "sem chave"
await evalJs(`document.getElementById('btn-clear-key').click()`);
await waitFor("chave removida", `document.getElementById('key-badge').textContent.includes('sem chave')`);
results.finalBadge = await evalJs(`document.getElementById('key-badge').textContent`);
console.log("PASS remover chave | badge:", results.finalBadge);

console.log("\nSMOKE TEST OK");
console.log(JSON.stringify(results, null, 2));
ws.close();
process.exit(0);
