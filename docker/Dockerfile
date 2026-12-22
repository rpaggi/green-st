# Imagem para cross-compilar o app Tauri para Windows (x86_64-pc-windows-msvc)
# usando Linux + cargo-xwin, sem precisar de Rust/MSVC instalados no Windows.
#
# Build da imagem:
#   docker build -t green-st-win-cross -f docker/Dockerfile .
#
# Build do app (a partir da raiz do projeto, no PowerShell):
#   New-Item -ItemType Directory -Force dist | Out-Null
#   docker run --rm `
#     --mount "type=bind,source=$PWD,target=/src,readonly" `
#     --mount "type=bind,source=$PWD\dist,target=/out" `
#     -v greenst_target:/build/src-tauri/target `
#     -v greenst_cargo_registry:/usr/local/cargo/registry `
#     -v greenst_xwin_cache:/xwin-cache `
#     green-st-win-cross `
#     bash -c 'cp -r /src/. /build/ && cargo xwin build --release --target x86_64-pc-windows-msvc --manifest-path /build/src-tauri/Cargo.toml && cp /build/src-tauri/target/x86_64-pc-windows-msvc/release/green-st.exe /out/'

FROM rust:bookworm

RUN apt-get update \
    && apt-get install -y --no-install-recommends clang lld llvm ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && for tool in lld-link llvm-rc llvm-lib llvm-ar; do \
         if ! command -v "$tool" >/dev/null 2>&1; then \
           f=$(find /usr/lib/llvm-* -maxdepth 3 -name "$tool*" \( -type f -o -type l \) 2>/dev/null | sort -V | tail -1); \
           if [ -n "$f" ]; then ln -sf "$f" "/usr/local/bin/$tool"; fi; \
         fi; \
       done \
    && ln -sf /usr/bin/clang /usr/local/bin/clang-cl \
    && clang-cl --version
# Nota: o Debian nao empacota o binario clang-cl, mas o clang entra em modo CL
# quando invocado com argv[0] = clang-cl (symlink acima).

RUN rustup target add x86_64-pc-windows-msvc \
    && cargo install cargo-xwin --locked

ENV CC_x86_64_pc_windows_msvc=clang-cl \
    CXX_x86_64_pc_windows_msvc=clang-cl \
    AR_x86_64_pc_windows_msvc=llvm-lib \
    RC_x86_64_pc_windows_msvc=llvm-rc \
    XWIN_CACHE_DIR=/xwin-cache

WORKDIR /build
