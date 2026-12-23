param(
    [string]$Version = "",
    [string]$Repo = "hokaii6990-boop/LumaView",
    [string]$NotesFile = ""
)

$ErrorActionPreference = "Stop"
$RepoRoot = (Resolve-Path "$PSScriptRoot\..").Path

if (-not $Version) {
    $Cargo = Get-Content -LiteralPath "$RepoRoot\Cargo.toml" -Raw -Encoding UTF8
    if ($Cargo -notmatch '(?m)^version\s*=\s*"(\d+\.\d+\.\d+)"') { throw "无法读取项目版本" }
    $Version = $Matches[1]
}

& "$PSScriptRoot\verify-package.ps1" -Version $Version -BaseDir "dist\github"

$ReleaseDir = Join-Path $RepoRoot "dist\github\$Version"
$SetupExe = Join-Path $ReleaseDir "LumaView-Setup-$Version-x64.exe"
$GzFile = Join-Path $ReleaseDir "update\LumaView-$Version.exe.gz"
$ManifestPath = Join-Path $ReleaseDir "update\manifest.json"
$StagedExe = Join-Path $ReleaseDir "stage\LumaView.exe"

foreach ($f in @($SetupExe, $GzFile, $ManifestPath, $StagedExe)) {
    if (-not (Test-Path $f)) { throw "缺少发布文件: $f" }
}

# Double-check staged binary contains zero private gateway secrets before uploading publicly.
$SecretsFile = Join-Path $env:USERPROFILE ".lumaview-release\release.env"
if (Test-Path $SecretsFile) {
    $BinLatin1 = [System.Text.Encoding]::GetEncoding("iso-8859-1").GetString([System.IO.File]::ReadAllBytes($StagedExe))
    Get-Content $SecretsFile -Encoding UTF8 | ForEach-Object {
        if ($_ -match '^\s*(LUMAVIEW_UPDATE_BASE_URL|LUMAVIEW_UPDATE_APP_KEY|LUMAVIEW_UPDATE_PRIVKEY_HEX|LUMAVIEW_UPDATE_ROUTE_PREFIX)\s*=\s*(.+?)\s*$') {
            $k = $Matches[1]; $v = $Matches[2]
            if ($v.Length -ge 8 -and $BinLatin1.Contains($v)) {
                throw "安全拦截：待上传至 GitHub 的程序包含私有字段 $k！"
            }
        }
    }
}

$SetupHash = (Get-FileHash -LiteralPath $SetupExe -Algorithm SHA256).Hash
$SetupSize = (Get-Item -LiteralPath $SetupExe).Length
$GzHash = (Get-FileHash -LiteralPath $GzFile -Algorithm SHA256).Hash
$GzSize = (Get-Item -LiteralPath $GzFile).Length
$SetupMB = [math]::Round($SetupSize / 1000000, 1)
$GzMB = [math]::Round($GzSize / 1000000, 1)

$TempNotes = $null
if (-not $NotesFile) {
    $TempNotes = Join-Path $env:TEMP "lumaview_gh_notes_$Version.md"
    $Body = @"
# LumaView v$Version

Windows x64 原生单进程多窗口看图与按需 GPU 标注工作室（MIT 开源 · 内置 GitHub Releases + Ed25519 验签自动更新）。

## 下载与校验

| 文件 | 用途 | 大小 | SHA-256 |
|---|---|---:|---|
| ``LumaView-Setup-$Version-x64.exe`` | 完整安装包（免管理员） | ``$SetupMB MB`` (``$SetupSize B``) | ``$SetupHash`` |
| ``LumaView-$Version.exe.gz`` | 客户端在线更新包 | ``$GzMB MB`` (``$GzSize B``) | ``$GzHash`` |
| ``manifest.json`` | Ed25519 签名清单 | — | 见附件 |

````powershell
Get-FileHash .\LumaView-Setup-$Version-x64.exe -Algorithm SHA256
````

> **提示**：公开构建未购买商业代码签名证书，首次运行可能出现 Windows SmartScreen 提示，核对上述 SHA-256 无误后点击「更多信息 → 仍要运行」即可。已安装公开版（``v0.11.0+``）的用户可在「设置 → 关于」中直接检查并验签更新。

完整变更日志见 [CHANGELOG.md](https://github.com/$Repo/blob/main/CHANGELOG.md)。
"@
    [System.IO.File]::WriteAllText($TempNotes, $Body, [System.Text.UTF8Encoding]::new($false))
    $NotesFile = $TempNotes
}

try {
    $Tag = "v$Version"
    $Exists = $false
    gh release view $Tag --repo $Repo *> $null
    if ($LASTEXITCODE -eq 0) { $Exists = $true }

    if ($Exists) {
        Write-Host "==> 更新已有 GitHub Release $Tag 附件与说明..." -ForegroundColor Cyan
        gh release upload $Tag $SetupExe $GzFile $ManifestPath --repo $Repo --clobber
        if ($LASTEXITCODE -ne 0) { throw "gh release upload 失败" }
        gh release edit $Tag --repo $Repo --title "LumaView $Tag" --notes-file $NotesFile --latest
        if ($LASTEXITCODE -ne 0) { throw "gh release edit 失败" }
    } else {
        Write-Host "==> 创建 GitHub Release $Tag 并上传 3 个资产..." -ForegroundColor Cyan
        gh release create $Tag $SetupExe $GzFile $ManifestPath --repo $Repo --title "LumaView $Tag" --notes-file $NotesFile --latest
        if ($LASTEXITCODE -ne 0) { throw "gh release create 失败" }
    }
    Write-Host "==> GitHub Release $Tag 发布完成！" -ForegroundColor Green
} finally {
    if ($TempNotes -and (Test-Path $TempNotes)) {
        Remove-Item $TempNotes -Force -ErrorAction SilentlyContinue
    }
}
