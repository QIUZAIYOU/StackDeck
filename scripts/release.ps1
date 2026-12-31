param(
  [Parameter(Mandatory=$true)][string]$Version,
  [switch]$SkipBuild
)
$ErrorActionPreference = 'Stop'
$Root = Split-Path -Parent $PSScriptRoot
Set-Location -LiteralPath $Root
$Repo = 'QIUZAIYOU/StackDeck'

if ($Version -notmatch '^\d+\.\d+\.\d+$') { throw 'Version must be x.y.z' }
$rootCargo = (Select-String -LiteralPath 'Cargo.toml' -Pattern '^version = "([^"]+)"' | Select-Object -First 1).Matches.Groups[1].Value
if ($rootCargo -ne $Version) { throw "Version mismatch: Cargo.toml=$rootCargo want $Version" }
$notesPath = Join-Path $Root "docs/releases/v$Version.md"
if (-not (Test-Path -LiteralPath $notesPath -PathType Leaf)) { throw "Write release notes first: $notesPath" }
$notesText = Get-Content -Raw -Encoding UTF8 -LiteralPath $notesPath
if ($notesText -match '(?i)minisign|SIGNING_PRIVATE_KEY|SIGNING_KEY|TAURI_SIGNING|私钥|公钥|密钥|pubkey|-----BEGIN|[0-9A-Fa-f]{16}') { throw 'Release notes contain sensitive/internal signing details (forbidden) - keep them simple and user-facing' }

node scripts/check-no-flash.mjs
if ($LASTEXITCODE -ne 0) { throw 'bare Command::new without CREATE_NO_WINDOW found' }
cargo test -p stackcore --lib
if ($LASTEXITCODE -ne 0) { throw 'core tests failed' }
cargo test -p stackdeck --bin stackdeck
if ($LASTEXITCODE -ne 0) { throw 'stackdeck tests failed' }

$key = if (-not [string]::IsNullOrWhiteSpace($env:STACKDECK_SIGNING_PRIVATE_KEY)) { $env:STACKDECK_SIGNING_PRIVATE_KEY } else { $env:TAURI_SIGNING_PRIVATE_KEY }
if ([string]::IsNullOrWhiteSpace($key)) { throw 'STACKDECK_SIGNING_PRIVATE_KEY (or TAURI_SIGNING_PRIVATE_KEY) is required to sign the installer' }

if (-not $SkipBuild) {
  cargo build --release -p stackdeck
  if ($LASTEXITCODE -ne 0) { throw 'StackDeck CPUI release build failed' }
  Copy-Item -LiteralPath 'target/release/stackdeck.exe' -Destination 'installer-ui/assets/payload.exe' -Force
  cargo build --release -p stackdeck-setup
  if ($LASTEXITCODE -ne 0) { throw 'StackDeck CPUI installer build failed' }
}
$setup = 'target/release/stackdeck-setup.exe'
if (-not (Test-Path -LiteralPath $setup -PathType Leaf)) { throw "Missing setup binary: $setup" }
$dist = Join-Path $Root 'dist'
New-Item -ItemType Directory -Force -Path $dist | Out-Null
$setupName = "StackDeck_${Version}_x64-setup.exe"
$setupOut = Join-Path $dist $setupName
Copy-Item -LiteralPath $setup -Destination $setupOut -Force
$setupSig = "$setupOut.sig"
if (Test-Path -LiteralPath $setupSig) { Remove-Item -LiteralPath $setupSig -Force }
cargo run --release -p stackdeck-sign -- $setupOut $Version
if ($LASTEXITCODE -ne 0) { throw 'Installer signing failed' }
if (-not (Test-Path -LiteralPath $setupSig -PathType Leaf)) { throw 'Missing installer signature' }
$signature = (Get-Content -Raw -Encoding UTF8 $setupSig).Trim()
if ($signature.Length -lt 100) { throw 'Installer signature looks empty' }

$url = "https://github.com/$Repo/releases/download/v$Version/$setupName"
$manifest = [ordered]@{
  version = $Version
  notes = (Get-Content -Raw -Encoding UTF8 $notesPath).Trim()
  pub_date = (Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ')
  platforms = [ordered]@{ 'windows-x86_64' = [ordered]@{ signature = $signature; url = $url } }
}
$latest = Join-Path $dist 'latest.json'
[IO.File]::WriteAllText($latest, ($manifest | ConvertTo-Json -Depth 8), [Text.UTF8Encoding]::new($false))
$check = Get-Content -Raw -Encoding UTF8 $latest | ConvertFrom-Json
if ($check.version -ne $Version -or $check.platforms.'windows-x86_64'.url -ne $url -or $check.platforms.'windows-x86_64'.signature -ne $signature) { throw 'latest.json failed validation' }

$tag = "v$Version"
$exists = $false
$previous = $ErrorActionPreference
$ErrorActionPreference = 'Continue'
& gh release view $tag --repo $Repo *> $null
if ($LASTEXITCODE -eq 0) { $exists = $true }
$ErrorActionPreference = $previous
if ($exists) {
  & gh release upload $tag $setupOut $setupSig $latest --repo $Repo --clobber
  if ($LASTEXITCODE -ne 0) { throw 'Upload failed' }
  & gh release edit $tag --repo $Repo --notes-file $notesPath --latest
} else {
  & gh release create $tag $setupOut $setupSig $latest --repo $Repo --title "StackDeck v$Version" --notes-file $notesPath --latest
}
if ($LASTEXITCODE -ne 0) { throw 'GitHub release publish failed' }
Write-Host "Published StackDeck installer: https://github.com/$Repo/releases/tag/$tag"