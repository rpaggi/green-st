# Green-ST (Rust + Tauri)

App desktop simples em **Rust + Tauri v2** que:

- busca jogos na **Steam** (API pública de busca e detalhes, com preços em BRL);
- exibe informações do jogo (capa, descrição, gêneros, desenvolvedoras, preço, etc.);
- guarda a **API key do HubCap** em **SQLite**;
- consulta o status do manifesto no HubCap (`GET /api/v1/status/{appid}`) com `Authorization: Bearer <token>`;
- baixa o manifesto (`GET /api/v1/manifest/{appid}`) com barra de progresso, salvando em `Downloads/GreenST-Manifests`.

## Estrutura

```
Green-ST/
├─ src/                       # Frontend estático (HTML/CSS/JS, sem bundler)
│  ├─ index.html
│  ├─ styles.css
│  └─ main.js
├─ src-tauri/                 # Backend Rust + config Tauri
│  ├─ Cargo.toml
│  ├─ build.rs
│  ├─ tauri.conf.json
│  ├─ capabilities/default.json
│  ├─ icons/                  # gerados com `tauri icon`
│  └─ src/main.rs             # comandos, SQLite, HTTP, download
├─ docker/Dockerfile          # cross-compile para Windows via cargo-xwin
├─ scripts/smoke-test.mjs     # teste E2E via CDP (WebView2)
├─ build.ps1                  # compila tudo com um comando
├─ dist/                      # saída do build (green-st.exe)
└─ app-icon.png               # ícone fonte
```

## Banco de dados (SQLite)

Arquivo: `%APPDATA%\com.ronaldo.greenst\green-st.sqlite` (resolvido por `app_config_dir()`).

```sql
CREATE TABLE IF NOT EXISTS settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
```

A API key do HubCap fica na linha `key = 'hubcap_api_key'`. A UI nunca reexibe a chave completa: mostra apenas uma prévia mascarada (`smm_80dc…6b84`).

## Comandos Tauri (`invoke`)

| Comando | Parâmetros | O que faz |
|---|---|---|
| `get_settings` | — | Retorna se a chave existe, prévia mascarada, caminho do SQLite e pasta de download |
| `save_hubcap_api_key` | `{ apiKey: string }` | Salva (ou remove, se vazio) a chave no SQLite |
| `search_games` | `{ query: string }` | `GET store.steampowered.com/api/storesearch/?term=…&l=brazilian&cc=br` |
| `get_game_details` | `{ appid: number }` | `GET store.steampowered.com/api/appdetails?appids=…&cc=br&l=brazilian` |
| `hubcap_status` | `{ appid: number }` | `GET hubcapmanifest.com/api/v1/status/{appid}` com Bearer token |
| `download_manifest` | `{ appid: number }` | `GET hubcapmanifest.com/api/v1/manifest/{appid}`; stream para arquivo, emitindo `manifest-progress` |

### Detalhes do download

- Envia `Authorization: Bearer <chave do SQLite>`.
- Nome do arquivo extraído de `Content-Disposition` (fallback: `{appid}_manifest.zip`) e sanitizado.
- Grava primeiro em `.part` e renomeia ao final.
- Emite o evento `manifest-progress` com `{ appid, downloaded, total }` para a barra de progresso.
- Erros HTTP (ex.: `401 Unauthorized` por chave inválida) voltam para a UI como mensagem de erro.

## Build no Windows (com Docker, sem instalar Rust/MSVC)

Requer Docker Desktop (Linux containers). O `cargo-xwin` baixa os headers/libs do MSVC/SDK automaticamente dentro do container.

```powershell
cd C:\Users\Ronaldo\Projects\Green-ST
.\build.ps1
```

O executável final fica em `dist\green-st.exe`. Ele usa o WebView2 já instalado no Windows 10/11.

O `build.ps1` constrói a imagem `green-st-win-cross` na primeira vez (ou com `-RebuildImage`) e depois só recompila o app. Equivalentemente, na mão:

```powershell
docker build -t green-st-win-cross -f docker/Dockerfile .

New-Item -ItemType Directory -Force dist | Out-Null
docker run --rm `
  --mount "type=bind,source=$PWD,target=/src,readonly" `
  --mount "type=bind,source=$PWD\dist,target=/out" `
  -v greenst_target:/build/src-tauri/target `
  -v greenst_cargo_registry:/usr/local/cargo/registry `
  -v greenst_xwin_cache:/xwin-cache `
  green-st-win-cross `
  bash -c 'cp -r /src/. /build/ && cargo xwin build --release --target x86_64-pc-windows-msvc --manifest-path /build/src-tauri/Cargo.toml && cp /build/src-tauri/target/x86_64-pc-windows-msvc/release/green-st.exe /out/'
```

> Observação: `src-tauri/icons` inclui os ícones gerados pelo CLI (`icon.ico`, PNGs, etc.). Eles são necessários para o `tauri-build` embutir o ícone no `.exe`.

## Build local (se instalar Rust + MSVC Build Tools)

```powershell
rustup target add x86_64-pc-windows-msvc
cd src-tauri
cargo build --release
# executável: src-tauri\target\release\green-st.exe
```

## Smoke test E2E

Com o app aberto em modo de depuração remota do WebView2 (`--remote-debugging-port=9222`), rode:

```powershell
node scripts/smoke-test.mjs <webSocketDebuggerUrl>
```

Ele valida: inicialização + SQLite, busca na Steam, detalhes do jogo, bloqueio sem API key, salvar/remover chave no SQLite e erro 401 do HubCap com chave inválida. O teste usa uma chave dummy e limpa o banco ao final.
