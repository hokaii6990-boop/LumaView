param(
    [string]$Notes = "常规优化与修复",
    [switch]$SkipInstaller,
    [switch]$LocalOnly,
    [switch]$RequireUpdate
)

$ErrorActionPreference = "Stop"
$RepoRoot = (Resolve-Path "$PSScriptRoot\..").Path
Set-Location $RepoRoot

# 1. Read version from workspace Cargo.toml
$CargoToml = Get-Content (Join-Path $RepoRoot "Cargo.toml") -Raw -Encoding UTF8
if ($CargoToml -match '(?m)^version\s*=\s*"([^"]+)"') {
    $Version = $Matches[1]
} else {
    throw "无法从 Cargo.toml 解析 version"
}
Write-Host "==> LumaView Release Build v$Version" -ForegroundColor Cyan

# 2. Load local release secrets from %USERPROFILE%\.lumaview-release\release.env (never committed to git)
$SecretsFile = Join-Path $env:USERPROFILE ".lumaview-release\release.env"
if ($LocalOnly) {
    if ($RequireUpdate) { throw "本地预览不能用于发布更新" }
    $env:LUMAVIEW_UPDATE_BASE_URL = $null
    $env:LUMAVIEW_UPDATE_APP_KEY = $null
    $env:LUMAVIEW_UPDATE_PUBKEY_HEX = $null
    $env:LUMAVIEW_UPDATE_PRIVKEY_HEX = $null
} elseif (Test-Path $SecretsFile) {
    Get-Content $SecretsFile -Encoding UTF8 | ForEach-Object {
        if ($_ -match '^\s*([^#=]+?)\s*=\s*(.+?)\s*$') {
            [System.Environment]::SetEnvironmentVariable($Matches[1], $Matches[2], "Process")
        }
    }
    Write-Host "==> 已加载本地发布签名与更新源配置" -ForegroundColor Green
} else {
    Write-Warning "未找到 $SecretsFile，将构建无更新源版本。可先运行 lumaview-sign keygen 生成。"
}

# 3. Compile release binary
Write-Host "==> 编译 LumaView.exe (release)..." -ForegroundColor Cyan
if ($RequireUpdate -and (-not $env:LUMAVIEW_UPDATE_PRIVKEY_HEX -or -not $env:LUMAVIEW_UPDATE_PUBKEY_HEX -or -not $env:LUMAVIEW_UPDATE_APP_KEY -or -not $env:LUMAVIEW_UPDATE_BASE_URL)) {
    throw "更新配置不完整，未生成发布版本"
}
cargo build --locked --release -p lumaview-app
if ($LASTEXITCODE -ne 0) { throw "cargo build --release failed" }

# 4. Stage release binary
$BaseDir = if ($LocalOnly) { "dist\preview" } else { "dist\release" }
$ReleaseDir = Join-Path $RepoRoot "$BaseDir\$Version"
$StageDir = Join-Path $ReleaseDir "stage"
New-Item -ItemType Directory -Force $StageDir | Out-Null
New-Item -ItemType Directory -Force $ReleaseDir | Out-Null

$Metadata = cargo metadata --locked --format-version 1 --no-deps | ConvertFrom-Json
if ($LASTEXITCODE -ne 0) { throw "无法定位构建目录" }
$ExeSrc = Join-Path $Metadata.target_directory "release\LumaView.exe"
if ((Get-Item $ExeSrc).VersionInfo.ProductVersion.Trim() -ne $Version) { throw "程序资源版本与项目不一致" }
Copy-Item $ExeSrc (Join-Path $StageDir "LumaView.exe") -Force
$SizeMB = [math]::Round((Get-Item $ExeSrc).Length / 1MB, 2)
Write-Host "==> Staged LumaView.exe ($SizeMB MB)" -ForegroundColor Green

# 5. Build Inno Setup 6 single-file Per-User installer
if (-not $SkipInstaller) {
    $Iscc = @(
        "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe",
        "C:\Program Files (x86)\Inno Setup 6\ISCC.exe",
        "C:\Program Files\Inno Setup 6\ISCC.exe"
    ) | Where-Object { Test-Path $_ } | Select-Object -First 1

    if (-not $Iscc) {
        throw "未找到 Inno Setup 6 (ISCC.exe)"
    }

    Write-Host "==> Packaging installer with Inno Setup..." -ForegroundColor Cyan
    & $Iscc "/DAppVersion=$Version" "/DStageDir=$StageDir" "/DOutputDir=$ReleaseDir" (Join-Path $RepoRoot "installer\LumaView.iss")
    if ($LASTEXITCODE -ne 0) { throw "ISCC failed" }

    $SetupExe = Join-Path $ReleaseDir "LumaView-Setup-$Version-x64.exe"
    $SetupSizeMB = [math]::Round((Get-Item $SetupExe).Length / 1MB, 2)
    Write-Host "==> Installer ready: $SetupExe ($SetupSizeMB MB)" -ForegroundColor Green
}

# 6. Compress & Ed25519-sign incremental self-update payload (`LumaView-<ver>.exe.gz` + `manifest.json`)
if ($env:LUMAVIEW_UPDATE_PRIVKEY_HEX) {
    Write-Host "==> 生成 Ed25519 签名更新包..." -ForegroundColor Cyan
    cargo run --locked --release --manifest-path "$RepoRoot\tools\lumaview-sign\Cargo.toml" -- `
        pack "$StageDir\LumaView.exe" "$Version" "$Notes" "$ReleaseDir\update"
    if ($LASTEXITCODE -ne 0) { throw "lumaview-sign pack 失败" }
    & "$PSScriptRoot\verify-package.ps1" -Version $Version

}
