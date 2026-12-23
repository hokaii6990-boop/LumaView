# 安全政策（Security Policy）

## 支持版本

| 版本 | 安全修复支持 |
|---|---|
| `0.11.x` | ✅ 支持 |
| `< 0.11.0` | ❌ 请升级到最新版本 |

## 报告安全漏洞

**请勿通过公开 Issue 提交尚未修复的安全漏洞细节。**

请通过 GitHub 仓库的 **Security → Advisories → Report a vulnerability** 提交私密报告，并尽量包含：

- 影响的 LumaView 版本与 Windows 版本
- 问题复现步骤或最小复现样本（例如畸形图片、SVG、更新清单）
- 预期行为与实际行为
- 潜在影响评估

## 安全设计说明

- **低权限安装**：安装包采用用户级安装（`PrivilegesRequired=lowest`），不请求管理员权限，不注册后台常驻服务。
- **公开构建无私有更新密钥**：公开 GitHub Releases 构建默认不内嵌私有网关地址或 `APP_KEY`，仅内置用于验签的 Ed25519 **公钥**，从官方 GitHub Releases HTTPS 域名白名单检查并下载更新包。
- **更新签名校验**：无论使用 GitHub Releases 通道还是自建更新网关（`server/lumaview-update-gateway/`）与 `tools/lumaview-sign`，客户端在应用更新前都会校验防降级、解压体积上限（128 MiB）、Ed25519 签名与解压后程序的 SHA-256 哈希，且仅在替换失败时尝试恢复旧版本备份。
- **图像处理隔离**：临时解码设有内存预算（256 MiB），动图超 8 MiB 自动流式读取，导出操作对输出像素与尺寸设置明确上限，且批量导出永不覆盖原文件。
