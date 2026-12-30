# Nginx Tool

面向 Windows 10 / 11 x64 的原生 Nginx 管理工具。Rust 与 CPUI 负责界面和动效，Win32 提供窗口、托盘、列表和文本编辑。无需 WebView、浏览器运行时或前端服务。

## 使用

发布后，从 [GitHub Releases](https://github.com/lantianz/nginx-tool/releases) 下载 `nginx-tool.exe` 或 Windows x64 ZIP。用 `Get-FileHash .\nginx-tool.exe -Algorithm SHA256` 与同版 SHA256SUMS.txt 对照。无需安装，另备可信的 Windows 版 Nginx。

1. 在「应用设置」选择 nginx.exe 和 nginx.conf，保存设置。也可手填安装目录。首次运行尝试读取旧版 %APPDATA%\nginx-config-manager\settings.json。
2. 回到「运行与端口」，先校验，再启动。停止使用平滑退出。进程计数按程序路径归组，同一目录建议只运行一个主实例。端口查询列出 TCP / UDP，点「进程详情」时才调用系统 Windows PowerShell 和 CIM。强制结束会影响该进程的所有连接。
3. 「配置管理」支持全文、精确端口、Location、分类和启用状态组合筛选。双击查看，编辑时可修改首行分类，按 Enter 循环定位 Location，Ctrl + S 校验并保存，Esc 返回。点「重新读取」同步外部修改，点「重载配置」通知正在运行的 Nginx。
4. 「操作日志」展示操作结果和文件、Server、Location 范围的差异。状态栏「详情」可查看完整错误。

运行页显示所选程序路径下 Nginx 进程的工作集总和及最近 30 次采样。进程停止或无法完整读取时显示「—」。窗口可见时每 4 秒刷新，最小化或隐藏时暂停定时内存采样，仅检查进程状态。

列表和编辑器仅在内容超出可视区域时显示滚动条。鼠标移到边缘可拖动滑块，点击滑块两侧可翻页。编辑器中按住 Shift 滚动滚轮可横向查看长行。

## 托盘和登录启动

「应用设置」中的以下三个开关立即保存，不会一并保存路径等草稿。

| 开关 | 新安装默认值 | 效果 |
| --- | --- | --- |
| 开机自启 | 关 | 当前用户登录 Windows 后启动管理工具。托盘菜单也可切换。不会自动启动 Nginx |
| 以管理员身份启动 | 开 | 双击或登录自启时自动申请 Windows 管理员权限。取消授权后以普通权限打开。开关在下次启动时生效 |
| 关闭时最小化到托盘 | 开 | 点右上角关闭或按 Alt + F4 隐藏窗口并保留草稿。关闭该选项后，关闭窗口会尝试退出 |

启动时显示主窗口。旧版静默偏好和 `--tray` 参数不再生效，下次保存设置时会更新已开启的自启命令。普通最小化仍保留任务栏窗口。单击托盘图标或再次打开程序可恢复窗口，无需重复授权。右键托盘图标选「退出」可完全退出工具，Nginx 继续运行。

应用图标为黑底白色 N。所选路径下的 Nginx 运行时，托盘图标变绿。已停止、未配置或状态未知时显示黑白图标，悬停可查看具体状态。在其他程序中启停 Nginx 后，通常在 4 秒内更新。

当前权限显示在「运行与端口」左下角。授权后，工具和它启动的 Nginx 将使用管理员权限。需要更换权限时，从托盘完全退出后再打开。若在授权框输入其他管理员账号，请注意设置和登录启动项属于运行程序的账号。

右键托盘图标还能查看运行状态和进程数，启动、停止、重启、重载或校验配置，也可直接进入端口查询、配置管理、操作日志和应用设置。停止和重启需要确认。操作使用已保存的路径和磁盘上的配置，编辑器内未保存的内容不会参与校验或重载。

只选择可信的程序和配置，校验也会读取引用的配置和模块。当前支持 UTF-8 主文件（最多 8 MiB），不展开 include。保存前调用所选 nginx.exe 校验同目录候选文件，成功后保留上一版 `<配置文件>.nginx-tool.bak`。重载失败时磁盘可能已有新内容，请检查错误后重载或恢复备份。设置及日志位于 `%LOCALAPPDATA%\nginx-tool`，差异可能包含敏感配置，按需清除。请在移除程序前关闭登录自启。

## 开发与发布

需要 Rust stable MSVC 和 Visual Studio C++ 生成工具及 Windows SDK。开发环境使用 `cargo run --locked`。测试用临时文件，避免修改真实实例。

- [产品清单与性能验收](docs/product.md)
- CPUI、cpui-render 与 cpui-icons 的[许可](third-party/cpui/LICENSE)和[声明](third-party/cpui/NOTICE)
- [开发规则](AGENTS.md) 和 [提交、版本与发布](CONTRIBUTING.md)
- [发布技能](.agents/skills/nginx-release/SKILL.md)

合入 main 后，推送与 Cargo.toml 和 CHANGELOG.md 一致的 `vX.Y.Z` 标签，GitHub Actions 将校验版本、测试并构建发布附件。无需手动创建空 Release。
