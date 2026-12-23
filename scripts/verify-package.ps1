param(
    [Parameter(Mandatory)][string]$Version,
    [string]$BaseDir = "dist\release"
)
$ErrorActionPreference = "Stop"
if ($Version -notmatch '^\d+\.\d+\.\d+$') { throw "版本格式错误" }
$Root = Join-Path $PSScriptRoot "..\$BaseDir\$Version"
$Manifest = Get-Content -LiteralPath "$Root\update\manifest.json" -Raw | ConvertFrom-Json
$Exe = Get-Item -LiteralPath "$Root\stage\LumaView.exe"
$Package = Get-Item -LiteralPath "$Root\update\LumaView-$Version.exe.gz"
if ($Manifest.version -ne $Version -or $Exe.VersionInfo.ProductVersion.Trim() -ne $Version -or
    $Package.Length -ne $Manifest.exe_gz_size -or $Manifest.exe_ed25519_sig -notmatch '^[a-fA-F0-9]{128}$') {
    throw "版本、更新包长度或签名格式不符"
}
$InputFile = $Package.OpenRead()
try {
    $Gzip = [IO.Compression.GZipStream]::new($InputFile, [IO.Compression.CompressionMode]::Decompress)
    try { $ContentHash = (Get-FileHash -InputStream $Gzip -Algorithm SHA256).Hash }
    finally { $Gzip.Dispose() }
} finally { $InputFile.Dispose() }
if ($ContentHash -ne $Manifest.exe_sha256 -or (Get-FileHash -LiteralPath $Exe.FullName).Hash -ne $ContentHash) {
    throw "程序、清单和更新包的 SHA-256 不一致"
}
