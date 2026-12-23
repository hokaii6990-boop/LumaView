# 参与贡献（Contributing Guide）

感谢关注 **LumaView**！欢迎提交 Bug 报告、功能建议与 Pull Request。

## 开发环境

- Windows 10 / 11 x64
- Rust stable MSVC 工具链
- Visual Studio C++ Build Tools 与 Windows SDK（需包含 `rc.exe`）
- PowerShell 7（`pwsh`）
- Python 3.10+（用于更新网关测试与图标生成脚本）
- Inno Setup 6（仅在构建安装包时需要）

## 工作流与提交规范

1. 从 `main` 创建功能或修复分支。
2. 遵循 [Conventional Commits](https://www.conventionalcommits.org/) 规范提交信息，例如：
   - `feat(editor): ...`
   - `fix(viewer): ...`
   - `perf(image): ...`
   - `docs(readme): ...`
3. 保持改动聚焦，避免无关重构或格式化无关文件。
4. 涉及界面布局、主题或交互改动时，请在 PR 中附带浅色/深色主题截图或说明验证分辨率。
5. **切勿提交任何密钥、私有更新源地址、内网 IP 或个人本地路径。**

## 提交前验证

```powershell
# 常规检查（CI 同款：格式、严格 Clippy、Rust 测试、Python 网关测试）
pwsh -NoProfile -File scripts/check.ps1

# 如修改了 UI / Direct2D / 渲染逻辑，请同时运行桌面测试
pwsh -NoProfile -File scripts/check.ps1 -Desktop
```

如需构建不含私有更新源的本地预览安装包：

```powershell
pwsh -NoProfile -File scripts/build-release.ps1 -LocalOnly
```
