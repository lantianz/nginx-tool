# 协作与版本管理

## 提交和合并

从 main 拉出短分支，如 feat/server-filter、fix/port-owner。一个提交解决一件事。提交和 PR 标题采用 Conventional Commits，形式为 `type(scope): 中文摘要`，scope 可省略。可用 feat、fix、perf、refactor、test、docs、build、ci、chore、style、revert。破坏性变化用 `!` 并在正文写明迁移方法。

- `feat(config): 支持按监听端口精确筛选`
- `fix(runtime): 重载时使用已选择的配置文件`
- `chore(release): v0.1.0`

提交前检查暂存区差异和意外文件。禁止提交分支过程笔记、临时样例中的真实配置、构建目录和凭据。PR 写明行为变化、验证范围和回退方式。CI 校验 PR 标题，合并优先 Squash，沿用标题。保留 Cargo.lock。

## 版本规则

本仓库独立从 0.1.0 起步。Cargo.toml 的 package.version 为唯一版本源，界面从 Cargo 读取。使用 SemVer。修复和兼容性能改进升 patch，兼容新增升 minor，不兼容升级升 major。0.x 阶段破坏性变化升 minor 并记录迁移。稳定版标签严格为 vX.Y.Z，版本号与 Cargo.lock 根包、CHANGELOG.md 的同名版本章节一致。已发布标签和二进制不可覆盖。

## 发布与更新

1. 汇总 Unreleased，写入 `## vX.Y.Z` 独立章节，列出变化、已知限制、升级及回退注意事项。同步版本和锁文件，合并到 main。发布前使用隔离实例执行 [验收清单](docs/product.md)。
2. 从已通过 CI 的 main 提交创建带注释标签，推送该标签。无需预建 Release。标签工作流在 Windows 上核对版本和变更说明，执行测试并构建 x64 MSVC。通过后一次发布 EXE、ZIP 和 SHA256SUMS.txt。只有发布作业有 contents: write。
3. 核对工作流、Release 版本和下载哈希，在干净 Windows 上解压启动。失败时先检查是否已有草稿或正式发布，禁止盲目重跑覆盖。已公开的缺陷用新补丁修复。
4. 更新时退出工具，备份用户数据和配置，校验下载，替换原路径的 exe。移动路径后重新保存自启动。回退使用上一版和相应数据备份，保留当前数据副本。工具不静默联网或执行更新。
