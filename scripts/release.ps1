param(
    [Parameter(Position = 0)]
    [string]$Bump = "auto",
    [string]$Notes = "",
    [switch]$DryRun,
    [switch]$SkipPublish,
    [switch]$SkipPush,
    [switch]$PublishGitHub
)

$ErrorActionPreference = "Stop"
$RepoRoot = (Resolve-Path "$PSScriptRoot\..").Path
Set-Location $RepoRoot

function Resolve-GitCliff {
    $cmd = Get-Command git-cliff -ErrorAction SilentlyContinue
    if ($cmd) { return $cmd.Source }
    $candidates = @(
        "$env:LOCALAPPDATA\Microsoft\WinGet\Links\git-cliff.exe",
        "$env:USERPROFILE\.cargo\bin\git-cliff.exe"
    )
    foreach ($p in $candidates) {
        if (Test-Path $p) { return $p }
    }
    $pkgExe = Get-ChildItem "$env:LOCALAPPDATA\Microsoft\WinGet\Packages\orhun.git-cliff*" -Recurse -Filter "git-cliff.exe" -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($pkgExe) { return $pkgExe.FullName }
    throw "未找到 git-cliff，请运行: winget install --id orhun.git-cliff -e --scope user"
}

$GitCliff = Resolve-GitCliff

$CargoPath = Join-Path $RepoRoot "Cargo.toml"
$CargoRaw = Get-Content $CargoPath -Raw -Encoding UTF8
if ($CargoRaw -match '(?m)^version\s*=\s*"(\d+)\.(\d+)\.(\d+)"') {
    $Maj = [int]$Matches[1]
    $Min = [int]$Matches[2]
    $Pat = [int]$Matches[3]
    $CurVer = "$Maj.$Min.$Pat"
} else {
    throw "无法从 Cargo.toml 解析语义化版本号"
}

$Dirty = git status --porcelain
if ($Dirty -and -not $DryRun) {
    throw "工作区有未提交的改动，请先 git commit 后再执行发版（或加 -DryRun 预览）。"
}

switch -Regex ($Bump.ToLowerInvariant()) {
    '^auto$' {
        $Bumped = (& $GitCliff --bumped-version 2>$null).Trim().TrimStart('v')
        if (-not $Bumped -or $Bumped -eq $CurVer) {
            $NextVer = "$Maj.$Min.$($Pat + 1)"
        } else {
            $NextVer = $Bumped
        }
    }
    '^patch$' { $NextVer = "$Maj.$Min.$($Pat + 1)" }
    '^minor$' { $NextVer = "$Maj.$($Min + 1).0" }
    '^major$' { $NextVer = "$($Maj + 1).0.0" }
    '^\d+\.\d+\.\d+$' { $NextVer = $Bump }
    default { throw "无效的版本参数 '$Bump'，支持: auto | patch | minor | major | X.Y.Z" }
}

if ($NextVer -eq $CurVer) {
    throw "目标版本号 ($NextVer) 与当前版本相同，已中止。"
}

$NextTag = "v$NextVer"
$ExistingTag = git tag -l $NextTag
if ($ExistingTag) {
    throw "Git Tag $NextTag 已存在，请检查版本号。"
}

$AutoNotes = (& $GitCliff --unreleased --tag $NextTag --strip all 2>$null | Out-String).Trim()
if (-not $Notes) {
    $SummaryLines = ($AutoNotes -split "`r?`n") | Where-Object { $_ -match '^\s*-\s+' } | Select-Object -First 5
    if ($SummaryLines) {
        $Notes = ($SummaryLines -join "; ") -replace '\s+', ' '
    } else {
        $Notes = "LumaView $NextTag 常规优化与修复"
    }
}

Write-Host "==> 当前版本: v$CurVer -> 目标版本: $NextTag" -ForegroundColor Cyan
Write-Host "==> 更新摘要: $Notes" -ForegroundColor Gray

if ($DryRun) {
    Write-Host "`n--- 预览本次 CHANGELOG 片段 ---" -ForegroundColor Yellow
    Write-Host $AutoNotes
    Write-Host "`n(DryRun 模式未做任何修改)" -ForegroundColor Green
    exit 0
}

$UpdatedCargo = [regex]::Replace($CargoRaw, '(?m)^version\s*=\s*"\d+\.\d+\.\d+"', "version = `"$NextVer`"", 1)
[System.IO.File]::WriteAllText($CargoPath, $UpdatedCargo, [System.Text.UTF8Encoding]::new($false))

$ReadmePath = Join-Path $RepoRoot "README.md"
if (Test-Path $ReadmePath) {
    $ReadmeRaw = Get-Content $ReadmePath -Raw -Encoding UTF8
    $UpdatedReadme = [regex]::Replace($ReadmeRaw, 'Release-v\d+\.\d+\.\d+-', "Release-v$NextVer-")
    $UpdatedReadme = [regex]::Replace($UpdatedReadme, 'LumaView-Setup-\d+\.\d+\.\d+-x64\.exe', "LumaView-Setup-$NextVer-x64.exe", 1)
    [System.IO.File]::WriteAllText($ReadmePath, $UpdatedReadme, [System.Text.UTF8Encoding]::new($false))
}

cargo check --workspace --quiet
if ($LASTEXITCODE -ne 0) { throw "更新版本号后 cargo check 失败" }

& $GitCliff --tag $NextTag -o (Join-Path $RepoRoot "CHANGELOG.md")
if ($LASTEXITCODE -ne 0) { throw "git-cliff 生成 CHANGELOG.md 失败" }

& "$PSScriptRoot\check.ps1" -Desktop
$BuildArgs = @('-NoProfile', '-File', "$PSScriptRoot\build-release.ps1", '-Channel', 'private', '-Notes', $Notes)
if (-not $SkipPublish) { $BuildArgs += '-RequireUpdate' }
pwsh @BuildArgs
if ($LASTEXITCODE -ne 0) { throw "私有通道打包失败，未创建或推送标签" }

if ($PublishGitHub) {
    pwsh -NoProfile -File "$PSScriptRoot\build-release.ps1" -Channel github -Notes $Notes -RequireUpdate
    if ($LASTEXITCODE -ne 0) { throw "GitHub 公开通道打包失败，未创建或推送标签" }
}

git add Cargo.toml Cargo.lock CHANGELOG.md README.md
if ($LASTEXITCODE -ne 0) { throw "git add 失败" }
git commit -m "chore(release): $NextTag"
if ($LASTEXITCODE -ne 0) { throw "git commit 失败" }
git tag -a $NextTag -m "LumaView $NextTag`n`n$Notes"
if ($LASTEXITCODE -ne 0) { throw "git tag 失败" }

if (-not $SkipPush) {
    git push --atomic origin main "refs/tags/$NextTag"
    if ($LASTEXITCODE -ne 0) { throw "git push 失败" }
}

if (-not $SkipPublish) {
    pwsh -NoProfile -ExecutionPolicy Bypass -File "$PSScriptRoot\publish-update.ps1"
    if ($LASTEXITCODE -ne 0) { throw "publish-update.ps1 失败" }
}

if ($PublishGitHub) {
    pwsh -NoProfile -File "$PSScriptRoot\publish-github-release.ps1" -Version $NextVer
    if ($LASTEXITCODE -ne 0) { throw "publish-github-release.ps1 失败" }
}

Write-Host ""
Write-Host "==> 发版 $NextTag 全流程完成！" -ForegroundColor Green
Write-Host "    私有完整安装包: dist\release\$NextVer\LumaView-Setup-$NextVer-x64.exe" -ForegroundColor Green
if ($PublishGitHub) { Write-Host "    公开完整安装包: dist\github\$NextVer\LumaView-Setup-$NextVer-x64.exe" -ForegroundColor Green }
if (-not $SkipPublish) { Write-Host "已发布私有网关在线更新 $NextTag" -ForegroundColor Green }
if ($PublishGitHub) { Write-Host "已发布 GitHub Release $NextTag" -ForegroundColor Green }
