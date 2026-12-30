# 更新日志

## Unreleased

## v0.1.0

首个原生 Windows x64 版本。可直接下载 nginx-tool.exe 或解压 ZIP。请自行提供可信的 Nginx。

- 使用 Rust 与 Win32 实现运行控制、端口查询和配置管理。
- 支持 Server 分类、临时停用、Location 定位、配置校验、备份以及操作日志差异。
- 支持浅色、深色、跟随系统和可选的登录启动。右键托盘图标可查看状态、控制 Nginx、校验配置、切换登录启动并打开常用页面。
- 首次打开读取旧版设置。新数据存放在 %LOCALAPPDATA%\nginx-tool，旧日志不迁移。没有自动提权或静默更新。
- 当前只管理选中的 UTF-8 主配置，限制 8 MiB。建议先在隔离的 Nginx 目录试用。回退前备份配置和数据，可恢复同目录 .nginx-tool.bak。
