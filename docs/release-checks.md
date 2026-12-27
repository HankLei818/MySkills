# Release checks

Use the tagged [source](../README.md) and [release files](https://github.com/HankLei818/MySkills/releases/latest) together. Record the operating system, CPU, display server, scale factor, build identifier and untested features. A successful cross-build only confirms compilation. Record desktop and hardware checks separately.

1. Compare the **specific file** you downloaded with its line in `SHA256SUMS`. Use `shasum -a 256 MySkills-macOS.dmg`, `Get-FileHash .\MySkills-Windows-x64.exe -Algorithm SHA256` or `sha256sum MySkills-Linux-x64.tar.gz`. Check the signing status in the release notes.
2. Run `cargo test --release --locked` and `python3 scripts/demo.py --binary <path> --check`. The [shop exercise](demo.md) should find three sessions and seven events without accessing your own logs.
3. On a desktop, set `MYSKILLS_TEST_APP` to the installed executable. Run `cargo test --release --locked --test desktop packaged_desktop_smoke -- --exact --ignored --nocapture`. This opens ten native windows with temporary data. Unset the variable when done. Examples for each platform appear below.
4. Open a fresh workspace. Check the English welcome screen and try each [language](languages.md) at 960 × 660 and 1360 × 868. Switch themes, restart and verify your choice. The checkout questions, skill names and answers should stay unchanged when you switch the interface.
5. In the sample, trace the failure in turn 2 and recovery in turn 3. Filter by skill, return to the surrounding conversation and read the final reply. Confirm that loading a skill does not mark the task as accepted.

On Mac, open **View → Session replay**, press `⌘F` and paste a sample title once. Check undo and redo, then open a new draft. Page changes should be unavailable until the draft closes. Switch the interface language and check the menu titles again.

For a repeatable performance profile, use the [isolated benchmark](#4-性能). It generates its own logs. The separate `onboarding_real_local_scan_and_restart` test reads your installed skills and recent logs. Run it only if you intend to grant that access, and keep its output private.

### Check the desktop layout

On Mac, collapse and expand the sidebar at 70% zoom and at actual size. The sidebar button should stay clear of the three window controls. Drag the window by an empty part of the top row. Double-click that space and move the pointer immediately. Check the result against the title bar action in System Settings. Double-clicking a navigation button should leave the window size alone. Enter full screen, exit, then check **MySkills → About MySkills** against the installed version.

On the dashboard, open a day with enough events to scroll. Keep the date, event count and first row on separate lines. Check the ranking, activity, failure and single-skill views as well. In a narrow window, check that the replay grouping control leaves room for the title action. Try the long status labels in Portuguese and the comparison diagram in French.

## 中文验收说明

[版本说明](../CHANGELOG.md)记录公开版本的变更。本页说明如何在每个目标系统上复验同一份程序。每次记录系统、CPU、显示协议、缩放、包的 SHA-256、版本、测试结果和未覆盖项。默认使用独立临时数据，不发模型请求，不向托管平台推送。

## 1. 比对文件和版本

先从可信渠道取得程序和摘要。摘要随包提供时只能检查一致性。分发签名、公证或发布者身份需另外核验。保留旧版程序与原数据。

| 平台 | 文件检查 | 需要单独记录 |
|---|---|---|
| macOS Apple Silicon | 在包目录运行 `shasum -a 256 -c SHA256SUMS`。打开磁盘映像，确认「应用程序」指向 `/Applications`。拖入应用、弹出映像后执行 `codesign --verify --strict --deep /Applications/MySkills.app` | 本机临时签名仅用于本地验收。未做开发者发布签名及 Apple 公证 |
| Windows x64 | `Get-FileHash .\MySkills-Windows-x64.exe -Algorithm SHA256`，与同名记录比对 | Windows 签名、GUI 子系统、系统库、中文字体及长路径 |
| Linux x64 | `sha256sum -c SHA256SUMS`。解包后检查 `test -x ./myskills` | 分别记录 X11 和 Wayland 会话中的窗口、图形驱动、桌面门户和中文字体 |

完整清单命令要求所有列出的文件位于同一目录。只取得一个包时，单独计算该文件摘要并核对相应行。签名或来源不符时停止，不关闭系统保护。

## 2. 对实际程序运行同一套用例

在对应源码目录运行。第一步用临时数据核对诊断、中文目录、快照、误选数据库、缺失配置、损坏记录及回退。第二步需本机图形桌面，会依次启动并关闭 10 个窗口，只读取应用自身的画面。测试使用临时的用户根和索引。检查尺寸、有效像素、深浅主题、不同页面、扫描结果、故障文件及默认目录是否保持原状。运行时保持桌面解锁。

macOS 使用拖入「应用程序」后的可执行文件。Linux 把变量改为解压后 `myskills` 的绝对路径。

```sh
export MYSKILLS_TEST_APP="/Applications/MySkills.app/Contents/MacOS/MySkills"
cargo test --release --locked --test desktop
cargo test --release --locked --test desktop packaged_desktop_smoke -- --exact --ignored --nocapture
unset MYSKILLS_TEST_APP
```

Windows 使用 PowerShell。图形子系统的标准输出由测试进程重定向。

```powershell
$env:MYSKILLS_TEST_APP = (Resolve-Path .\dist\MySkills-Windows-x64.exe).Path
cargo test --release --locked --test desktop
cargo test --release --locked --test desktop packaged_desktop_smoke -- --exact --ignored --nocapture
Remove-Item Env:MYSKILLS_TEST_APP
```

Linux 应在两个真实会话里各运行一次。在 X11 中只保留 `DISPLAY`，在 Wayland 中仅在测试子进程的环境移除 `DISPLAY` 并检查 `WAYLAND_DISPLAY` 有效，避免将 XWayland 误记为 Wayland。离线时需先缓存锁文件中的依赖，再给 Cargo 添加 `--offline`。

## 3. 人工复核和故障演练

1. 使用新建的独立用户根及数据目录，核对未授权时无读取、跳过引导、重启和重新选择。先用小范围数据扫描，暂停、继续、取消和断开访问。核对旧索引仍可用，明确变更后再替换。检查系统文件选择器和应用切回前台时的权限刷新。
2. 检查 960 × 660、1360 × 868、系统跟随、深浅主题、125% 和 150% 缩放。用键盘在任务、详情、筛选和确认窗口间移动。核对长名称、中文与英文混排、滚动后操作入口及返回位置。
   在 Mac 上分别缩小至 70% 和恢复实际大小，收起、展开侧栏，确认开关和三个窗口按钮没有重叠。拖动顶栏空白处，进入并退出全屏，从「MySkills → 关于 MySkills」核对版本。
   从「视图」打开「会话复盘」，按 `⌘F` 粘贴一个样例标题，确认只插入一次。检查撤销、重做。打开草稿后，菜单应暂时禁用页面切换。关闭草稿，切换语言，核对菜单标题。
3. 用两条同项目、同名、同一分钟的会话核对短编号。展开主会话，选择一个子线程，返回主会话。按标题、技能、模型、编号查询，再隐藏标题，确认搜索结果随之更新。禁用日志来源或清除索引后检查迟到的结果没有重新显示。

   在隔离日志中准备三轮问答，只给第一和第三轮加技能事件。自动选中时不显示正文，点会话后核对同一轮的提问、技能和最终回答，核对第二轮没有上一轮的技能证据。测试长会话输入轮次、只记录提问、取消、压缩日志与子线程跳转。故意写入重复的主会话轮次编号，确认不会猜测目标。隐藏问答、换页、换会话或离开页面后确认旧内容消失，索引、诊断及助手预览中均不含测试正文。
   准备超过 100 轮的会话，包含定时检查、人工跟进和失败重试。在只有一次失败的筛选中看前后文、返回筛选、跳至恢复轮并切换到技能总览。输入一个没有技能事件的轮号，确认轨迹高亮、轮号和任务验收位置一致。检查同轮多条事件的失败次数、未恢复状态及「跳过纯巡检」保留有技能的自动轮。

4. 核对待复核任务中的原始事件、期待、首验、终验和未知项。改一份隔离副本，只在测试目录部署。模拟目标端占用和外部修改，保留已成功项，复核重试、重新打开和逐端回退后的内容与执行权限。
5. 在备用目录验证上一版数据、人工记录、实验和回执。创建并核验本机快照，中断一次创建和恢复，确认没有发布半成品。恢复后保持来源停用，旧回执只读。先用升级前原目录的副本验证旧版可读性，再尝试回退。
6. 在隔离数据上分别预览、取消和确认清除会话及推荐反馈。验证原始文件未改、索引计数归零、人工验收与草稿保留。另一个打开的窗口不应重新写回旧数据。检查脱敏诊断导出是否与预览一致。
7. 模型登录、双端受控实验、GitHub 和 GitLab 的真实私库以及异机取回，均分开记录授权范围、实际运行协议和回读结果。目录存在不能证明运行时加载。应核对上传清单与排除项，使用无敏感内容的示例。测试结束后按授权核实清理结果。

在「技能活动」里选择一天，检查日期、统计和首条记录是否分行，滚动时标题和统计是否还在。再从排行点「查看事件」并返回，核对长技能名、复核表单和来源开关。用带浏览器批注和附件的虚构日志检查折叠与展开状态，确保用户的提问留下，浏览器元数据没有混入正文。

## 4. 性能

在 release 下，每组独立进程运行。把规模设为 1000、10000 或 50000，长度设为 short 或 long。避免与编译或其他压力测试并行。测量结果为进程内 egui 交互，包含索引加载和真实输入帧，不包含操作系统拉起或 GPU 提交。首开允许操作系统磁盘缓存。原生启动应结合上面的真实窗口和系统工具另行观察。

```sh
MYSKILLS_PERF_N=10000 MYSKILLS_PERF_SHAPE=long cargo test --release --locked --offline --bin myskills ui::tests::performance::isolated_gui -- --exact --ignored --test-threads=1 --nocapture
```

参考预算为 1 万线程暖开至可交互不超过 1.5 秒，搜索和筛选 P95 不超过 100 毫秒。同步检查进度、暂停、增量缓存、滚动、分类变更、刷新末帧和峰值常驻内存。保留异常值及重测结果。
