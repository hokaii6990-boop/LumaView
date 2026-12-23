param(
    [string]$Notes = "常规优化与修复",
    [ValidateSet("private", "github", "local")]
    [string]$Channel = "private",
    [string]$GitHubRepo = "hokaii6990-boop/LumaView",
    [switch]$SkipInstaller,
    [switch]$LocalOnly,
    [switch]$RequireUpdate
)

$ErrorActionPreference = "Stop"
$RepoRoot = (Resolve-Path "$PSScriptRoot\..").Path
Set-Location $RepoRoot

if ($LocalOnly) { $Channel = "local" }

# 1. Read version from workspace Cargo.toml
$CargoToml = Get-Content (Join-Path $RepoRoot "Cargo.toml") -Raw -Encoding UTF8
if ($CargoToml -match '(?m)^version\s*=\s*"([^"]+)"') {
    $Version = $Matches[1]
} else {
    throw "无法从 Cargo.toml 解析 version"
}
Write-Host "==> LumaView Build v$Version (channel: $Channel)" -ForegroundColor Cyan

# Clear any ambient update env vars first so channels never bleed into each other.
$env:LUMAVIEW_UPDATE_BASE_URL = $null
$env:LUMAVIEW_UPDATE_APP_KEY = $null
$env:LUMAVIEW_UPDATE_PUBKEY_HEX = $null
$env:LUMAVIEW_UPDATE_PRIVKEY_HEX = $null
$env:LUMAVIEW_UPDATE_GITHUB_REPO = $null

# 2. Load local release config from %USERPROFILE%\.lumaview-release\release.env (never committed)
$SecretsFile = Join-Path $env:USERPROFILE ".lumaview-release\release.env"
$LocalCfg = @{}
if (Test-Path $SecretsFile) {
    Get-Content $SecretsFile -Encoding UTF8 | ForEach-Object {
        if ($_ -match '^\s*([^#=]+?)\s*=\s*(.+?)\s*$') {
            $LocalCfg[$Matches[1]] = $Matches[2]
        }
    }
}

$SignPrivKey = $null
switch ($Channel) {
    "local" {
        if ($RequireUpdate) { throw "本地预览不能用于发布更新" }
    }
    "github" {
        if ($LocalCfg["LUMAVIEW_UPDATE_PUBKEY_HEX"]) {
            $env:LUMAVIEW_UPDATE_PUBKEY_HEX = $LocalCfg["LUMAVIEW_UPDATE_PUBKEY_HEX"]
        }
        if ($LocalCfg["LUMAVIEW_UPDATE_PRIVKEY_HEX"]) {
            $SignPrivKey = $LocalCfg["LUMAVIEW_UPDATE_PRIVKEY_HEX"]
        }
        if ($LocalCfg["LUMAVIEW_UPDATE_GITHUB_REPO"]) {
            $GitHubRepo = $LocalCfg["LUMAVIEW_UPDATE_GITHUB_REPO"]
        }
        $env:LUMAVIEW_UPDATE_GITHUB_REPO = $GitHubRepo
        if ($RequireUpdate -and (-not $env:LUMAVIEW_UPDATE_PUBKEY_HEX -or -not $SignPrivKey)) {
            throw "GitHub 通道缺少签名公/私钥配置，请检查 $SecretsFile"
        }
        Write-Host "==> 已启用 GitHub Releases 更新通道 ($GitHubRepo)，不含私有网关地址或 APP_KEY" -ForegroundColor Green
    }
    "private" {
        if ($LocalCfg.Count -gt 0) {
            foreach ($k in @("LUMAVIEW_UPDATE_BASE_URL", "LUMAVIEW_UPDATE_APP_KEY", "LUMAVIEW_UPDATE_PUBKEY_HEX")) {
                if ($LocalCfg[$k]) {
                    [System.Environment]::SetEnvironmentVariable($k, $LocalCfg[$k], "Process")
                }
            }
            $SignPrivKey = $LocalCfg["LUMAVIEW_UPDATE_PRIVKEY_HEX"]
            Write-Host "==> 已加载私有更新网关配置" -ForegroundColor Green
        } else {
            Write-Warning "未找到 $SecretsFile，将构建无更新源版本。可先运行 lumaview-sign keygen 生成。"
        }
        if ($RequireUpdate -and (-not $SignPrivKey -or -not $env:LUMAVIEW_UPDATE_PUBKEY_HEX -or -not $env:LUMAVIEW_UPDATE_APP_KEY -or -not $env:LUMAVIEW_UPDATE_BASE_URL)) {
            throw "私有更新配置不完整，未生成发布版本"
        }
    }
}

# 3. Compile release binary (signing private key is NOT passed into app build)
Write-Host "==> 编译 LumaView.exe (release, $Channel)..." -ForegroundColor Cyan
cargo build --locked --release -p lumaview-app
if ($LASTEXITCODE -ne 0) { throw "cargo build --release failed" }

# 4. Stage release binary
$BaseDir = switch ($Channel) {
    "local" { "dist\preview" }
    "github" { "dist\github" }
    "private" { "dist\release" }
}
$ReleaseDir = Join-Path $RepoRoot "$BaseDir\$Version"
$StageDir = Join-Path $ReleaseDir "stage"
New-Item -ItemType Directory -Force $StageDir | Out-Null
New-Item -ItemType Directory -Force $ReleaseDir | Out-Null

$Metadata = cargo metadata --locked --format-version 1 --no-deps | ConvertFrom-Json
if ($LASTEXITCODE -ne 0) { throw "无法定位构建目录" }
$ExeSrc = Join-Path $Metadata.target_directory "release\LumaView.exe"
if ((Get-Item $ExeSrc).VersionInfo.ProductVersion.Trim() -ne $Version) { throw "程序资源版本与项目不一致" }
$StagedExe = Join-Path $StageDir "LumaView.exe"
Copy-Item $ExeSrc $StagedExe -Force

# Leak guard: github/local binaries must never contain private gateway URL or APP_KEY.
if ($Channel -ne "private" -and $LocalCfg.Count -gt 0) {
    $BinBytes = [System.IO.File]::ReadAllBytes($StagedExe)
    $BinLatin1 = [System.Text.Encoding]::GetEncoding("iso-8859-1").GetString($BinBytes)
    foreach ($secretKey in @("LUMAVIEW_UPDATE_BASE_URL", "LUMAVIEW_UPDATE_APP_KEY", "LUMAVIEW_UPDATE_PRIVKEY_HEX", "LUMAVIEW_UPDATE_ROUTE_PREFIX")) {
        $val = $LocalCfg[$secretKey]
        if ($val -and $val.Length -ge 8 -and $BinLatin1.Contains($val)) {
            Remove-Item $StagedExe -Force -ErrorAction SilentlyContinue
            throw "安全拦截：公开构建 ($Channel) 二进制中检测到私有配置字段 $secretKey，已中止！"
        }
    }
}

$SizeMB = [math]::Round((Get-Item $StagedExe).Length / 1MB, 2)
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
if ($SignPrivKey) {
    Write-Host "==> 生成 Ed25519 签名更新包 ($Channel)..." -ForegroundColor Cyan
    $env:LUMAVIEW_UPDATE_PRIVKEY_HEX = $SignPrivKey
    try {
        cargo run --locked --release --manifest-path "$RepoRoot\tools\lumaview-sign\Cargo.toml" -- `
            pack "$StagedExe" "$Version" "$Notes" "$ReleaseDir\update"
        if ($LASTEXITCODE -ne 0) { throw "lumaview-sign pack 失败" }
    } finally {
        $env:LUMAVIEW_UPDATE_PRIVKEY_HEX = $null
    }
    & "$PSScriptRoot\verify-package.ps1" -Version $Version -BaseDir $BaseDir
}
