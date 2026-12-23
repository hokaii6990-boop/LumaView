param(
    [string]$BrokerScript = $env:LUMAVIEW_BROKER_SCRIPT
)

$ErrorActionPreference = "Stop"
$RepoRoot = (Resolve-Path "$PSScriptRoot\..").Path
$SecretsFile = Join-Path $env:USERPROFILE ".lumaview-release\release.env"
if (-not (Test-Path $SecretsFile)) {
    throw "未找到 $SecretsFile，请先运行 lumaview-sign keygen <https://your-host:port>"
}

$Cfg = @{}
Get-Content $SecretsFile -Encoding UTF8 | ForEach-Object {
    if ($_ -match '^\s*([^#=]+?)\s*=\s*(.+?)\s*$') {
        $Cfg[$Matches[1]] = $Matches[2]
    }
}
if (-not $BrokerScript) { $BrokerScript = $Cfg["LUMAVIEW_BROKER_SCRIPT"] }
if (-not $BrokerScript -or -not (Test-Path $BrokerScript)) {
    throw "请在 release.env 中配置 LUMAVIEW_BROKER_SCRIPT 或通过 -BrokerScript 传入运维脚本路径"
}
$RoutePrefix = $Cfg["LUMAVIEW_UPDATE_ROUTE_PREFIX"]
$AppKey = $Cfg["LUMAVIEW_UPDATE_APP_KEY"]
$BaseUrl = $Cfg["LUMAVIEW_UPDATE_BASE_URL"]
$DeployDir = if ($Cfg["LUMAVIEW_DEPLOY_DIR"]) { $Cfg["LUMAVIEW_DEPLOY_DIR"] } else { "/opt/lumaview-updates" }
$CaddyAnchor = $Cfg["LUMAVIEW_CADDY_ANCHOR"]
if (-not $RoutePrefix -or -not $AppKey -or -not $BaseUrl) {
    throw "release.env 缺少必要配置项"
}
if ($RoutePrefix -notmatch '^/[a-zA-Z0-9._/-]+$') {
    throw "LUMAVIEW_UPDATE_ROUTE_PREFIX 格式不合法"
}
if ($DeployDir -notmatch '^/[a-zA-Z0-9._/-]+$') {
    throw "LUMAVIEW_DEPLOY_DIR 格式不合法"
}
$Origin = ([uri]$BaseUrl).GetLeftPart([System.UriPartial]::Authority)
if ($Origin -notmatch '^https?://[a-zA-Z0-9.\-:]+$') {
    throw "LUMAVIEW_UPDATE_BASE_URL origin 格式不合法"
}

Write-Host "==> 1. 准备部署目录 $DeployDir ..." -ForegroundColor Cyan
& $BrokerScript exec -Command "mkdir -p $DeployDir/releases && chown -R www-data:www-data $DeployDir" | Out-Null

Write-Host "==> 2. 上传 gateway.py 与 systemd 服务单元..." -ForegroundColor Cyan
& $BrokerScript upload -LocalPath "$RepoRoot\server\lumaview-update-gateway\gateway.py" -RemotePath "$DeployDir/gateway.py" | Out-Null
& $BrokerScript upload -LocalPath "$RepoRoot\server\lumaview-update-gateway\lumaview-update.service" -RemotePath "/tmp/lumaview-update.service" | Out-Null
& $BrokerScript exec -Command "mv /tmp/lumaview-update.service /etc/systemd/system/lumaview-update.service && chmod 0644 /etc/systemd/system/lumaview-update.service" | Out-Null

Write-Host "==> 3. 写入 /etc/lumaview-update.env (权限 0640, 不回显密钥)..." -ForegroundColor Cyan
$TmpEnv = Join-Path $env:TEMP "lumaview_update_env_$([guid]::NewGuid().ToString('N')).tmp"
try {
    [System.IO.File]::WriteAllText($TmpEnv, "LUMAVIEW_UPDATE_APP_KEY=$AppKey`n", [System.Text.UTF8Encoding]::new($false))
    & $BrokerScript upload -LocalPath $TmpEnv -RemotePath "/tmp/lumaview-update.env" | Out-Null
} finally {
    Remove-Item $TmpEnv -Force -ErrorAction SilentlyContinue
}
& $BrokerScript exec -Command "install -m 0640 -o root -g www-data /tmp/lumaview-update.env /etc/lumaview-update.env && rm -f /tmp/lumaview-update.env && chmod 0755 '$DeployDir/gateway.py'" | Out-Null

Write-Host "==> 4. 启动 lumaview-update.service ..." -ForegroundColor Cyan
& $BrokerScript exec -Command "systemctl daemon-reload && systemctl enable --now lumaview-update && systemctl restart lumaview-update && sleep 1 && systemctl is-active lumaview-update && curl -fsS http://127.0.0.1:18491/healthz"

Write-Host "==> 5. 配置 Caddyfile 反向代理路由并热重载..." -ForegroundColor Cyan
$PatchPy = @"
import base64, pathlib, re, shutil, sys
prefix = sys.argv[1]
origin = sys.argv[2]
anchor_line = base64.b64decode(sys.argv[3]).decode('utf-8') if len(sys.argv) > 3 and sys.argv[3] else ""
p = pathlib.Path('/etc/caddy/Caddyfile')
txt = p.read_text(encoding='utf-8')
marker = '# lumaview-update-gateway'
block = f'''\t{marker}
\thandle_path {prefix}/* {{
\t\treverse_proxy 127.0.0.1:18491 {{
\t\t\theader_up X-Forwarded-For {{remote_host}}
\t\t}}
\t}}
'''
if marker in txt:
    txt = re.sub(
        r'\t# lumaview-update-gateway\n\thandle_path [^\n]+\{\n\t\treverse_proxy 127\.0\.0\.1:18491(?:\s*\{[\s\S]*?\n\t\t\})?\n\t\}\n',
        block,
        txt,
    )
else:
    anchor = f'{origin} {{\n'
    idx = txt.find(anchor)
    if idx < 0:
        raise SystemExit(f'anchor {origin} not found in Caddyfile')
    if anchor_line:
        insert_at = txt.find(anchor_line, idx)
        if insert_at < 0:
            raise SystemExit(f'insert anchor {anchor_line!r} not found in site block')
    else:
        insert_at = idx + len(anchor)
    txt = txt[:insert_at] + block + txt[insert_at:]
shutil.copy2(p, '/etc/caddy/Caddyfile.bak.lumaview')
p.write_text(txt, encoding='utf-8')
print('CADDYFILE_PATCHED_OK')
"@
$TmpPy = Join-Path $env:TEMP "patch_lv_caddy_$([guid]::NewGuid().ToString('N')).py"
try {
    [System.IO.File]::WriteAllText($TmpPy, $PatchPy, [System.Text.UTF8Encoding]::new($false))
    & $BrokerScript upload -LocalPath $TmpPy -RemotePath "/tmp/patch_lumaview_caddy.py" | Out-Null
} finally {
    Remove-Item $TmpPy -Force -ErrorAction SilentlyContinue
}

$AnchorB64 = if ($CaddyAnchor) { [Convert]::ToBase64String([System.Text.Encoding]::UTF8.GetBytes($CaddyAnchor)) } else { "" }
& $BrokerScript exec -Command "python3 /tmp/patch_lumaview_caddy.py '$RoutePrefix' '$Origin' '$AnchorB64' && rm -f /tmp/patch_lumaview_caddy.py && caddy validate --config /etc/caddy/Caddyfile && systemctl reload caddy && systemctl is-active caddy"
Write-Host "==> 更新网关部署并热重载完成！" -ForegroundColor Green
