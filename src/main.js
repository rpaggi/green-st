/* global: window.__TAURI__ (withGlobalTauri habilitado em tauri.conf.json) */
const invoke = window.__TAURI__.core.invoke;
const listen = window.__TAURI__.event.listen;

const $ = (id) => document.getElementById(id);

let currentGame = null;
let keyConfigured = false;
let busy = false;
let toastTimer = null;

const esc = (s) =>
  String(s ?? "").replace(/[&<>"']/g, (c) => ({
    "&": "&amp;",
    "<": "&lt;",
    ">": "&gt;",
    '"': "&quot;",
    "'": "&#39;",
  }[c]));

function fmtBytes(n) {
  if (n == null) return "—";
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  if (n < 1024 * 1024 * 1024) return `${(n / (1024 * 1024)).toFixed(2)} MB`;
  return `${(n / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}

function fmtMoney(cents, currency) {
  if (cents == null) return "—";
  try {
    return new Intl.NumberFormat("pt-BR", {
      style: "currency",
      currency: currency || "BRL",
    }).format(cents / 100);
  } catch {
    return `${(cents / 100).toFixed(2)} ${currency || ""}`.trim();
  }
}

function toast(message, isError = false) {
  const el = $("toast");
  el.textContent = message;
  el.className = `toast ${isError ? "err" : ""}`;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => el.classList.add("hidden"), 4200);
}

// ---------------------------------------------------------------------------
// Configurações / SQLite
// ---------------------------------------------------------------------------

async function refreshSettings() {
  const s = await invoke("get_settings");
  keyConfigured = s.hubcapKeySet;

  $("db-path").textContent = s.dbPath;
  $("download-dir").textContent = s.downloadDir;

  const badge = $("key-badge");
  badge.textContent = s.hubcapKeySet ? "chave configurada" : "sem chave";
  badge.className = `badge ${s.hubcapKeySet ? "on" : "off"}`;

  $("key-status").textContent = s.hubcapKeySet
    ? `Chave salva no SQLite: ${s.hubcapKeyPreview}`
    : "Nenhuma chave salva. A API do HubCap exige Bearer token.";

  const input = $("api-key");
  input.value = "";
  input.placeholder = s.hubcapKeySet ? s.hubcapKeyPreview : "smm_...";
}

function requireKey() {
  if (keyConfigured) return true;
  toast("Configure sua API key do HubCap nas configurações.", true);
  $("settings-panel").classList.remove("hidden");
  $("api-key").focus();
  return false;
}

// ---------------------------------------------------------------------------
// Busca Steam
// ---------------------------------------------------------------------------

async function doSearch() {
  const query = $("search-input").value.trim();
  if (!query) {
    toast("Digite o nome de um jogo.", true);
    return;
  }
  if (busy) return;
  busy = true;
  $("btn-search").disabled = true;
  $("search-status").textContent = "Buscando na Steam…";
  try {
    const res = await invoke("search_games", { query });
    const items = res.items || [];
    renderResults(items);
    $("results-count").textContent = `(${items.length})`;
    $("search-status").textContent = items.length
      ? `${items.length} resultado(s) para "${query}".`
      : `Nenhum jogo encontrado para "${query}".`;
  } catch (e) {
    $("search-status").textContent = "";
    toast(String(e), true);
  } finally {
    busy = false;
    $("btn-search").disabled = false;
  }
}

function renderResults(items) {
  const el = $("results");
  el.innerHTML = "";
  if (!items.length) {
    el.innerHTML = `<div class="muted small empty-results">Nenhum resultado.</div>`;
    return;
  }
  for (const item of items) {
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = "result-item";
    btn.dataset.appid = String(item.id);
    if (currentGame && currentGame.id === item.id) btn.classList.add("active");

    const img = item.tiny_image
      ? `<img src="${esc(item.tiny_image)}" alt="" loading="lazy" onerror="this.style.visibility='hidden'"/>`
      : `<img alt="" style="visibility:hidden"/>`;
    const price = item.price
      ? `<span class="price-tag">${esc(fmtMoney(item.price.final, item.price.currency))}</span>`
      : "";

    btn.innerHTML = `${img}
      <div class="result-info">
        <div class="result-name">${esc(item.name)}</div>
        <div class="result-sub"><span class="muted">#${item.id}</span>${price}</div>
      </div>`;
    btn.addEventListener("click", () => selectGame(item));
    el.appendChild(btn);
  }
}

async function selectGame(item) {
  currentGame = item;
  document.querySelectorAll(".result-item").forEach((b) => {
    b.classList.toggle("active", b.dataset.appid === String(item.id));
  });

  resetHubcapPanel();
  $("empty-state").classList.add("hidden");
  $("game-detail").classList.remove("hidden");
  $("game-detail").scrollTop = 0;

  // Preenche imediatamente com o que veio da busca
  $("game-name").textContent = item.name;
  $("game-appid").textContent = `AppID ${item.id}`;
  $("game-type").textContent = "…";
  $("game-release").textContent = "carregando…";
  $("game-price").textContent = item.price ? fmtMoney(item.price.final, item.price.currency) : "—";
  $("game-header").src = item.tiny_image || "";
  $("game-short").textContent = "Carregando detalhes…";
  $("game-description").textContent = "";
  $("game-dev").textContent = "…";
  $("game-pub").textContent = "…";
  $("game-genres").textContent = "…";
  $("game-platforms").textContent = "…";

  try {
    const d = await invoke("get_game_details", { appid: item.id });
    if (!currentGame || currentGame.id !== item.id) return; // trocou de jogo no meio
    renderDetails(d);
  } catch (e) {
    if (!currentGame || currentGame.id !== item.id) return;
    $("game-short").textContent = String(e);
    toast(String(e), true);
  }
}

function renderDetails(d) {
  $("game-name").textContent = d.name || `App ${d.appid}`;
  $("game-appid").textContent = `AppID ${d.appid}`;
  $("game-type").textContent = d.appType || "app";
  $("game-release").textContent = d.releaseDate
    ? `Lançamento: ${d.releaseDate}${d.comingSoon ? " (em breve)" : ""}`
    : "Lançamento: —";
  $("game-price").textContent = d.price
    ? `${fmtMoney(d.price.finalPrice, d.price.currency)}${d.price.discountPercent ? ` (-${d.price.discountPercent}%)` : ""}`
    : d.isFree
      ? "Grátis"
      : "Sem preço";

  const header = $("game-header");
  header.src = d.headerImage || d.capsuleImage || (currentGame && currentGame.tiny_image) || "";
  header.onerror = () => {
    if (currentGame && currentGame.tiny_image && header.src !== currentGame.tiny_image) {
      header.src = currentGame.tiny_image;
    }
  };

  $("game-short").textContent = d.shortDescription || "";
  $("game-description").textContent = d.aboutTheGame || "";
  $("game-dev").textContent = (d.developers || []).join(", ") || "—";
  $("game-pub").textContent = (d.publishers || []).join(", ") || "—";
  $("game-genres").textContent = (d.genres || []).join(", ") || "—";
  $("game-platforms").textContent = (d.platforms || []).join(", ") || "—";
}

// ---------------------------------------------------------------------------
// HubCap
// ---------------------------------------------------------------------------

function resetHubcapPanel() {
  $("hubcap-message").classList.add("hidden");
  $("hubcap-output").classList.add("hidden");
  $("hubcap-output").textContent = "";
  $("progress-wrap").classList.add("hidden");
  $("progress-fill").style.width = "0%";
  $("progress-text").textContent = "";
  setHubcapBusy(false);
}

function setHubcapBusy(isBusy) {
  $("btn-status").disabled = isBusy;
  $("btn-download").disabled = isBusy;
}

function showMsg(message, isError) {
  const el = $("hubcap-message");
  el.textContent = message;
  el.className = `message ${isError ? "err" : "ok"}`;
}

function showOutput(obj) {
  const el = $("hubcap-output");
  el.textContent = typeof obj === "string" ? obj : JSON.stringify(obj, null, 2);
  el.classList.remove("hidden");
}

function showProgress(downloaded, total) {
  $("progress-wrap").classList.remove("hidden");
  const pct = total && total > 0 ? Math.min(100, (downloaded / total) * 100) : null;
  $("progress-fill").style.width = pct != null ? `${pct}%` : "100%";
  $("progress-fill").style.opacity = pct != null ? "1" : "0.5";
  $("progress-text").textContent =
    total && total > 0
      ? `${fmtBytes(downloaded)} / ${fmtBytes(total)} (${pct.toFixed(0)}%)`
      : `${fmtBytes(downloaded)} baixados`;
}

async function checkStatus() {
  if (!currentGame || !requireKey()) return;
  setHubcapBusy(true);
  $("hubcap-message").classList.add("hidden");
  $("hubcap-output").classList.add("hidden");
  try {
    const res = await invoke("hubcap_status", { appid: currentGame.id });
    showMsg(`Status consultado com sucesso (HTTP ${res.httpStatus}).`, false);
    showOutput({
      endpoint: `/api/v1/status/${currentGame.id}`,
      httpStatus: res.httpStatus,
      body: res.body,
      headers: res.headers,
    });
  } catch (e) {
    showMsg(String(e), true);
  } finally {
    setHubcapBusy(false);
  }
}

async function downloadManifest() {
  if (!currentGame || !requireKey()) return;
  const appid = currentGame.id;
  setHubcapBusy(true);
  $("hubcap-message").classList.add("hidden");
  $("hubcap-output").classList.add("hidden");
  showProgress(0, null);
  try {
    const res = await invoke("download_manifest", { appid });
    showProgress(res.bytes, res.bytes);
    showMsg(`Manifesto salvo em: ${res.savedPath}`, false);
    showOutput({
      endpoint: `/api/v1/manifest/${appid}`,
      httpStatus: res.httpStatus,
      ...res,
    });
  } catch (e) {
    $("progress-wrap").classList.add("hidden");
    showMsg(String(e), true);
  } finally {
    setHubcapBusy(false);
  }
}

// ---------------------------------------------------------------------------
// Eventos / inicialização
// ---------------------------------------------------------------------------

function bindEvents() {
  $("btn-settings").addEventListener("click", () => {
    $("settings-panel").classList.toggle("hidden");
    if (!$("settings-panel").classList.contains("hidden")) $("api-key").focus();
  });

  $("btn-toggle-key").addEventListener("click", () => {
    const input = $("api-key");
    const show = input.type === "password";
    input.type = show ? "text" : "password";
    $("btn-toggle-key").textContent = show ? "ocultar" : "mostrar";
  });

  $("btn-save-key").addEventListener("click", async () => {
    const key = $("api-key").value.trim();
    if (!key) {
      toast("Cole a API key antes de salvar.", true);
      return;
    }
    try {
      await invoke("save_hubcap_api_key", { apiKey: key });
      await refreshSettings();
      $("api-key").type = "password";
      $("btn-toggle-key").textContent = "mostrar";
      toast("API key salva no SQLite.");
    } catch (e) {
      toast(String(e), true);
    }
  });

  $("btn-clear-key").addEventListener("click", async () => {
    try {
      await invoke("save_hubcap_api_key", { apiKey: "" });
      await refreshSettings();
      toast("API key removida do SQLite.");
    } catch (e) {
      toast(String(e), true);
    }
  });

  $("btn-search").addEventListener("click", doSearch);
  $("search-input").addEventListener("keydown", (e) => {
    if (e.key === "Enter") doSearch();
  });

  $("btn-status").addEventListener("click", checkStatus);
  $("btn-download").addEventListener("click", downloadManifest);
}

async function init() {
  bindEvents();

  await listen("manifest-progress", (event) => {
    const p = event.payload || {};
    if (!currentGame || p.appid !== currentGame.id) return;
    showProgress(p.downloaded, p.total);
  });

  try {
    await refreshSettings();
  } catch (e) {
    toast(`Erro ao carregar configurações: ${e}`, true);
  }

  $("search-input").focus();
}

init();
