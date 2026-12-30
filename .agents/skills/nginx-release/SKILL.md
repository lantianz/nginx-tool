---
name: nginx-release
description: 在 nginx-tool 仓库准备版本号、变更说明、Windows 发行包或排查标签发布失败时使用。普通应用修改无需调用。
---

先读根目录 CONTRIBUTING.md、CHANGELOG.md、Cargo.toml 和 .github/workflows/release.yml。区分本地准备与远程发布，按当前请求的授权范围操作。

1. 用 git status --short --branch、git tag --sort=-version:refname 和上次发布以来的提交核对范围。首次发布没有前置标签，审核全部拟发布内容。检查暂存区不含分支过程文档或本地数据。
2. 按版本规则修改清单及变更说明。优先用 cargo metadata --offline --format-version 1 同步锁文件，核对 diff 没有无关升级。用 pwsh -File scripts/release-notes.ps1 -Tag vX.Y.Z 预检；用实际版本代替示意值。报告本地验证范围。
3. 仅在已授权发布时核对 origin、远程 main、CI 结果、目标提交和标签唯一性。在目标提交上执行 git tag -a vX.Y.Z -m vX.Y.Z，再执行 git push origin refs/tags/vX.Y.Z。只推送目标标签。
4. 用 gh run list、gh run view、gh release view 核对结果与三个附件。失败先查日志及同名草稿。仅对明确的临时故障重试一次，遇到版本冲突、已有发布或权限问题停止远程写入并报告。禁止移动标签、覆盖附件或自动删除发布。
