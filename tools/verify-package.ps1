param([string]$Root = (Split-Path -Parent $PSScriptRoot))
$ErrorActionPreference = "Stop"
$cargo = Get-Content (Join-Path $Root "Cargo.toml") -Raw
$version = [regex]::Match($cargo, '(?m)^version\s*=\s*"([^"]+)"').Groups[1].Value
$exe = Join-Path $Root "publish\release\arronax-colour.exe"
if (-not (Test-Path $exe)) { throw "Нет $exe — сначала выполните cargo build --release и скопируйте EXE в publish\release" }
$info = [System.Diagnostics.FileVersionInfo]::GetVersionInfo($exe)
if ($info.FileVersion.Trim() -ne $version) { throw "Версия EXE $($info.FileVersion) не совпадает с Cargo.toml $version — упаковка остановлена" }
$hash = (Get-FileHash $exe -Algorithm SHA256).Hash
Write-Output "OK: версия $version, SHA-256 $hash, байт $((Get-Item $exe).Length)"
