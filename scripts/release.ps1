param(
  [Parameter(Mandatory=$true)][string]$Version,
  [switch]$SkipBuild
)
$ErrorActionPreference = 'Stop'
$Root = Split-Path -Parent $PSScriptRoot
Set-Location -LiteralPath $Root
$Repo = 'QIUZAIYOU/StackDeck'

if ($Version -notmatch '^\d+\.\d+\.\d+$') { throw "Version must be x.y.z" }
$rootCargo = (Select-String -LiteralPath 'Cargo.toml' -Pattern '^version = "([^"]+)"' | Select-Object -First 1).Matches.Groups[1].Value
$appConf = (Get-Content -Raw -Encoding UTF8 'src-tauri/tauri.conf.json' | ConvertFrom-Json).version
$setupCargo = (Select-String -LiteralPath 'installer-ui/Cargo.toml' -Pattern '^version = "([^"]+)"' | Select-Object -First 1).Matches.Groups[1].Value
$setupConf = (Get-Content -Raw -Encoding UTF8 'installer-ui/tauri.conf.json' | ConvertFrom-Json).version
if (@($rootCargo,$appConf,$setupCargo,$setupConf) | Where-Object { $_ -ne $Version }) { throw "Version mismatch: want $Version; Cargo=$rootCargo appConf=$appConf setupCargo=$setupCargo setupConf=$setupConf" }
$notesPath = Join-Path $Root "docs/releases/v$Version.md"
if (-not (Test-Path -LiteralPath $notesPath -PathType Leaf)) { throw "Write release notes first: $notesPath" }

node --check ui/runtime.js
if ($LASTEXITCODE -ne 0) { throw "runtime.js syntax failed" }
node scripts/inline-installer.cjs
node --check installer-ui/ui/app.js
if ($LASTEXITCODE -ne 0) { throw "installer script syntax failed" }
cargo test -p stackcore --lib
if ($LASTEXITCODE -ne 0) { throw "core tests failed" }

if (-not $SkipBuild) {
  if ([string]::IsNullOrWhiteSpace($env:TAURI_SIGNING_PRIVATE_KEY)) { throw "TAURI_SIGNING_PRIVATE_KEY is required to sign the update package" }
  cargo tauri build
  if ($LASTEXITCODE -ne 0) { throw "Tauri release build failed" }
}
$inner = "target/release/bundle/nsis/StackDeck_${Version}_x64-setup.exe"
if (-not (Test-Path -LiteralPath $inner -PathType Leaf)) { throw "Missing inner installer: $inner" }
$sigPath = "$inner.sig"
if (-not (Test-Path -LiteralPath $sigPath -PathType Leaf)) { throw "Missing updater signature: $sigPath" }
if (-not $SkipBuild) { Copy-Item -LiteralPath $inner -Destination 'installer-ui/assets/payload.exe' -Force }

if (-not $SkipBuild) {
  cargo build --release --manifest-path installer-ui/Cargo.toml
  if ($LASTEXITCODE -ne 0) { throw "Branded installer build failed" }
}
$outer = 'installer-ui/target/release/stackdeck-setup.exe'
if (-not (Test-Path -LiteralPath $outer -PathType Leaf)) { throw "Missing branded setup binary" }

$dist = Join-Path $Root 'dist'
New-Item -ItemType Directory -Force -Path $dist | Out-Null
$setupName = "StackDeck_${Version}_x64-setup.exe"
$updateName = "StackDeck_${Version}_x64-update.exe"
$setupOut = Join-Path $dist $setupName
$updateOut = Join-Path $dist $updateName
Copy-Item -LiteralPath $outer -Destination $setupOut -Force
Copy-Item -LiteralPath $inner -Destination $updateOut -Force
$signature = (Get-Content -Raw -Encoding UTF8 $sigPath).Trim()
if ($signature.Length -lt 100) { throw "Updater signature looks empty" }
[IO.File]::WriteAllText("$updateOut.sig", $signature, [Text.UTF8Encoding]::new($false))
$url = "https://github.com/$Repo/releases/download/v$Version/$updateName"
$manifest = [ordered]@{
  version = $Version
  notes = (Get-Content -Raw -Encoding UTF8 $notesPath).Trim()
  pub_date = (Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ')
  platforms = [ordered]@{ 'windows-x86_64' = [ordered]@{ signature = $signature; url = $url } }
}
$latest = Join-Path $dist 'latest.json'
[IO.File]::WriteAllText($latest, ($manifest | ConvertTo-Json -Depth 8), [Text.UTF8Encoding]::new($false))
$check = Get-Content -Raw -Encoding UTF8 $latest | ConvertFrom-Json
if ($check.version -ne $Version -or $check.platforms.'windows-x86_64'.url -ne $url -or -not $check.platforms.'windows-x86_64'.signature) { throw "latest.json failed validation" }

$tag = "v$Version"
$exists = $false
$previous = $ErrorActionPreference
$ErrorActionPreference = 'Continue'
& gh release view $tag --repo $Repo *> $null
if ($LASTEXITCODE -eq 0) { $exists = $true }
$ErrorActionPreference = $previous
if ($exists) {
  & gh release upload $tag $setupOut $updateOut "$updateOut.sig" $latest --repo $Repo --clobber
  if ($LASTEXITCODE -ne 0) { throw "Upload failed" }
  & gh release edit $tag --repo $Repo --notes-file $notesPath --latest
} else {
  & gh release create $tag $setupOut $updateOut "$updateOut.sig" $latest --repo $Repo --title "StackDeck v$Version" --notes-file $notesPath --latest
}
if ($LASTEXITCODE -ne 0) { throw "GitHub release publish failed" }
Write-Host "Published https://github.com/$Repo/releases/tag/$tag"
