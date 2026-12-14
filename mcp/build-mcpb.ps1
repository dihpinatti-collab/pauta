# Gera pauta-mcp.mcpb (zip do manifest.json + server/pauta-mcp.exe) para o Claude Desktop.
# Uso (na raiz do repositório): powershell -File mcp/build-mcpb.ps1
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
cargo build --release --bin pauta-mcp --no-default-features --manifest-path "$root/src-tauri/Cargo.toml"
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
$stage = Join-Path $root "src-tauri/target/mcpb"
if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
New-Item -ItemType Directory -Force (Join-Path $stage "server") | Out-Null
Copy-Item (Join-Path $root "mcp/manifest.json") $stage
Copy-Item (Join-Path $root "src-tauri/target/release/pauta-mcp.exe") (Join-Path $stage "server")
$zip = Join-Path $root "src-tauri/target/release/pauta-mcp.zip"
$out = Join-Path $root "src-tauri/target/release/pauta-mcp.mcpb"
Remove-Item -Force $zip, $out -ErrorAction SilentlyContinue
Compress-Archive -Path (Join-Path $stage "*") -DestinationPath $zip
Move-Item $zip $out
Write-Host "Gerado: $out"
