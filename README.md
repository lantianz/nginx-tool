# Nginx Tool

面向 Windows 10 / 11 x64 的原生 Nginx 管理工具。使用 Rust、Win32、GDI 和系统文本控件。无 WebView、浏览器运行时或前端服务。

## 使用

发布后，从 [GitHub Releases](https://github.com/lantianz/nginx-tool/releases) 下载 `nginx-tool.exe` 或 Windows x64 ZIP。用 `Get-FileHash .\nginx-tool.exe -Algorithm SHA256` 与同版 SHA256SUMS.txt 对照。无需安装，另备可信的 Windows 版 Nginx。

1. 在「应用设置」选择 nginx.exe 和 nginx.conf，保存设置。也可手填安装目录。首次运行尝试读取旧版 %APPDATA%\nginx-config-manager\settings.json。
2. 回到「运行与端口」，先校验，再启动。停止使用平滑退出。进程计数按程序路径归组，同一目录建议只运行一个主实例。端口查询列出 TCP / UDP，点「进程详情」时才调用系统 Windows PowerShell 和 CIM。强制结束会影响该进程的所有连接。
3. 「配置管理」支持全文、精确端口、Location、分类和启用状态组合筛选。双击查看，编辑时可修改首行分类，按 Enter 循环定位 Location，Ctrl + S 校验并保存，Esc 返回。点「重新读取」同步外部修改，点「重载配置」通知正在运行的 Nginx。
4. 「操作日志」展示操作结果和文件、Server、Location 范围的差异。状态栏「详情」可查看完整错误。

列表和编辑器仅在内容超出可视区域时显示滚动条。鼠标移到边缘可拖动滑块，点击滑块两侧可翻页。编辑器中按住 Shift 滚动滚轮可横向查看长行。

## 托盘和登录启动

点击「收至托盘」隐藏窗口，左键单击托盘图标恢复。右键可查看 Nginx 运行状态和进程数，启动、停止、重启、重载或校验配置，也可直接进入端口查询、配置管理、操作日志和应用设置。停止和重启需要确认。操作使用已保存的路径和磁盘上的配置，编辑器内未保存的内容不会参与校验或重载。

「登录时启动」默认关闭。可在托盘菜单中直接勾选或取消，也可以在「应用设置」中切换后保存。它通过当前用户的 Windows Run 项在登录后启动 Nginx Tool 并收至托盘，不会自动启动 Nginx。最小化保留任务栏窗口，关闭窗口或选择「退出 Nginx Tool」仅退出管理工具。

只选择可信的程序和配置，校验也会读取引用的配置和模块。当前支持 UTF-8 主文件（最多 8 MiB），不展开 include。保存前调用所选 nginx.exe 校验同目录候选文件，成功后保留上一版 `<配置文件>.nginx-tool.bak`。重载失败时磁盘可能已有新内容，请检查错误后重载或恢复备份。设置及日志位于 `%LOCALAPPDATA%\nginx-tool`，差异可能包含敏感配置，按需清除。请在移除程序前关闭登录自启。

## 开发与发布

需要 Rust stable MSVC 和 Visual Studio C++ 生成工具及 Windows SDK。开发环境使用 `cargo run --locked`。测试用临时文件，避免修改真实实例。

- [产品清单与性能验收](docs/product.md)
- [开发规则](AGENTS.md) 和 [提交、版本与发布](CONTRIBUTING.md)
- [发布技能](.agents/skills/nginx-release/SKILL.md)

合入 main 后，推送与 Cargo.toml 和 CHANGELOG.md 一致的 `vX.Y.Z` 标签，GitHub Actions 将校验版本、测试并构建发布附件。无需手动创建空 Release。
