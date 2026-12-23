param([switch]$Desktop)
$ErrorActionPreference = 'Stop'
Push-Location (Join-Path $PSScriptRoot '..')
try {
    $Signer = 'tools/lumaview-sign/Cargo.toml'
    cargo fmt --all -- --check
    if ($LASTEXITCODE) { throw '工作区格式检查失败' }
    cargo fmt --manifest-path $Signer -- --check
    if ($LASTEXITCODE) { throw '签名工具格式检查失败' }
    cargo clippy --workspace --locked --all-targets -- -D warnings
    if ($LASTEXITCODE) { throw '工作区 Clippy 检查失败' }
    cargo clippy --manifest-path $Signer --locked --all-targets -- -D warnings
    if ($LASTEXITCODE) { throw '签名工具 Clippy 检查失败' }
    $TestArgs = @('--workspace', '--locked')
    if ($Desktop) { $TestArgs += @('--','--include-ignored','--test-threads=1') }
    cargo test @TestArgs
    if ($LASTEXITCODE) { throw '应用测试失败' }
    cargo test --locked --manifest-path $Signer
    if ($LASTEXITCODE) { throw '签名工具测试失败' }
    python -B -m unittest discover -s server/lumaview-update-gateway
    if ($LASTEXITCODE) { throw '更新网关测试失败' }
} finally { Pop-Location }
