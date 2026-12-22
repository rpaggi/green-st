# Compila o Green-ST para Windows (x86_64) usando Docker + cargo-xwin.
# Uso: .\build.ps1            (compila o .exe em dist\green-st.exe)
#      .\build.ps1 -RebuildImage  (força rebuild da imagem Docker)
param(
    [switch]$RebuildImage
)

$ErrorActionPreference = "Stop"
$root = $PSScriptRoot
$image = "green-st-win-cross"

Set-Location $root

if ($RebuildImage -or -not (docker image inspect $image 2>$null)) {
    Write-Host "==> Construindo imagem Docker $image ..." -ForegroundColor Cyan
    docker build -t $image -f docker/Dockerfile .
    if ($LASTEXITCODE -ne 0) { throw "Falha ao construir a imagem Docker." }
}

New-Item -ItemType Directory -Force -Path (Join-Path $root "dist") | Out-Null

$buildCmd = @'
cp -r /src/. /build/ && cargo xwin build --release --target x86_64-pc-windows-msvc --manifest-path /build/src-tauri/Cargo.toml && cp /build/src-tauri/target/x86_64-pc-windows-msvc/release/green-st.exe /out/
'@

Write-Host "==> Compilando Green-ST (release, target Windows MSVC) ..." -ForegroundColor Cyan
docker run --rm `
    --mount "type=bind,source=$root,target=/src,readonly" `
    --mount "type=bind,source=$root\dist,target=/out" `
    -v "greenst_target:/build/src-tauri/target" `
    -v "greenst_cargo_registry:/usr/local/cargo/registry" `
    -v "greenst_xwin_cache:/xwin-cache" `
    $image `
    bash -c $buildCmd

if ($LASTEXITCODE -ne 0) { throw "Falha no build." }

$exe = Join-Path $root "dist\green-st.exe"
if (Test-Path $exe) {
    $item = Get-Item $exe
    Write-Host ("==> OK! Executável gerado: {0} ({1:N1} MB)" -f $item.FullName, ($item.Length / 1MB)) -ForegroundColor Green
} else {
    throw "Executável não encontrado em $exe"
}
