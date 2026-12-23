param(
    [string]$BrokerScript = $env:LUMAVIEW_BROKER_SCRIPT
)

$ErrorActionPreference = "Stop"
$RepoRoot = (Resolve-Path "$PSScriptRoot\..").Path
$SecretsFile = Join-Path $env:USERPROFILE ".lumaview-release\release.env"
if (-not $BrokerScript -and (Test-Path $SecretsFile)) {
    Get-Content $SecretsFile -Encoding UTF8 | ForEach-Object {
        if ($_ -match '^\s*LUMAVIEW_BROKER_SCRIPT\s*=\s*(.+?)\s*$') { $BrokerScript = $Matches[1] }
    }
}
if (-not $BrokerScript -or -not (Test-Path $BrokerScript)) {
    throw "请在 %USERPROFILE%\.lumaview-release\release.env 中配置 LUMAVIEW_BROKER_SCRIPT 或通过 -BrokerScript 指定"
}
$Cargo = Get-Content -LiteralPath "$RepoRoot\Cargo.toml" -Raw
if ($Cargo -notmatch '(?m)^version\s*=\s*"(\d+\.\d+\.\d+)"') { throw "无法读取项目版本" }
$Version = $Matches[1]
& "$PSScriptRoot\verify-package.ps1" -Version $Version
$UpdateDir = Join-Path $RepoRoot "dist\release\$Version\update"
$ManifestPath = Join-Path $UpdateDir "manifest.json"

if (-not (Test-Path $ManifestPath)) {
    throw "未找到 $ManifestPath，请先运行 .\scripts\build-release.ps1"
}

$Manifest = Get-Content $ManifestPath -Raw -Encoding UTF8 | ConvertFrom-Json
$Version = $Manifest.version
$GzFile = Join-Path $UpdateDir "LumaView-$Version.exe.gz"
if (-not (Test-Path $GzFile)) {
    throw "未找到 $GzFile"
}

Write-Host "==> 准备发布 LumaView v$Version 更新包到更新服务器..." -ForegroundColor Cyan

& $BrokerScript status | Out-Null
if (-not $? -or $LASTEXITCODE -ne 0) { throw "更新上传失败" }
& $BrokerScript upload -LocalPath $GzFile -RemotePath "/opt/lumaview-updates/releases/LumaView-$Version.exe.gz"
if (-not $? -or $LASTEXITCODE -ne 0) { throw "更新上传失败" }
& $BrokerScript upload -LocalPath $ManifestPath -RemotePath "/opt/lumaview-updates/releases/manifest.json.new"
if (-not $? -or $LASTEXITCODE -ne 0) { throw "更新上传失败" }

& $BrokerScript exec -Command "mv /opt/lumaview-updates/releases/manifest.json.new /opt/lumaview-updates/releases/manifest.json && chown -R www-data:www-data /opt/lumaview-updates/releases && ls -1t /opt/lumaview-updates/releases/LumaView-*.exe.gz | tail -n +4 | xargs -r rm -f && ls -lh /opt/lumaview-updates/releases/"
if (-not $? -or $LASTEXITCODE -ne 0) { throw "更新上传失败" }

Write-Host "==> 发布完成！客户端现在可以检测到 v$Version 更新。" -ForegroundColor Green
