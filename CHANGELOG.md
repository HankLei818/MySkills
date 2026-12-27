# Changelog

## [1.4.0](https://github.com/HankLei818/MySkills/releases/tag/v1.4.0) · Move skills to a new computer and pick up where you left off

Your old computer has the right shipping rule. Your new one has a better checkout script. In the sync preview, compare both against their common version and save the files you want as a new draft. The two originals stay in place.

- Open **Backup & sync → Move to another device** to pick skills for Git. Keep reviews, experiments and settings in a separate, private workspace snapshot.
- Check a destination for an existing installation, missing scripts and execute permissions. Retrieving a skill leaves it in drafts until you confirm a destination.
- Open **Migration progress** after a restart. Check unfinished steps, see which copy is installed and preview rollback for that copy. Restored workspaces require a fresh choice of local sources.

[Moving to another computer](https://github.com/HankLei818/MySkills/blob/v1.4.0/docs/guide.md#move-to-another-device)

### 换电脑时，保留两边的改动

旧电脑改了运费规则，新电脑改了结算脚本。在同步预览里对照共同版本，选出需要的文件，另存为新草稿。两份原件都保留。

- 「备份同步 → 换机清单」列出要通过 Git 带走的技能。复核记录、实验和设置另存为私有工作区快照。
- 取回后先核对目标目录、缺失脚本和执行权限。确认部署前，技能保存在草稿区。
- 重启后打开「换机进度」，查看还有哪些步骤没做完，或预览回退某一处安装。恢复快照后，要重新确认这台电脑允许读取的目录。

[换机步骤](https://github.com/HankLei818/MySkills/blob/v1.4.0/docs/guide.zh-CN.md#换电脑时带走哪些内容)

## [1.3.0](https://github.com/HankLei818/MySkills/releases/tag/v1.3.0) · Review a skill change without sharing a session

A $50 order ships free. Should a $49.99 order ship free too? Open the [two checkout reports](https://github.com/HankLei818/MySkills/tree/v1.3.0/examples/review) to see which case regressed and what changed in the fix.

- Choose **Experiments → Offline review** to check both sides of each case. Missing and conflicting results are marked separately.
- Share counts alone or save a case package. Prompts and criteria stay private unless you approve them one case at a time. Preview exactly what will be copied or saved.
- Run `myskills --check-report regression.json --markdown` in the example directory. Omit `--markdown` for JSON. The checker works from a file or standard input without model credentials. It reads recorded outcomes and never runs the skill.

### 同事没有你的工作区，也能核对改动

[两份运费报告](https://github.com/HankLei818/MySkills/blob/v1.3.0/examples/review/README.zh-CN.md)只差一条记录。打开「对照实验 → 离线核对」，点第 2 题，就能看到草稿漏收了 49.99 美元那笔订单的运费。

分享结论可以复制公开摘要。要让同事重新核对，另存为用例包。题面和验收规则默认不附带，勾选前可以逐题查看。

也可以在终端核对。退出码 0 表示没发现新增退步，1 表示退步，2 表示记录不全，3 表示输入有误。两边都失败会单独计数。

## [1.2.0](https://github.com/HankLei818/MySkills/releases/tag/v1.2.0) · Test a skill change before installing it

A report can get its totals back and still lose the column names on an empty table. MySkills shows both outcomes, even when the score stays the same.

- Start from the failed turn. Check the installation or tool first if the record doesn’t show a problem with the instructions.
- Test the fix alongside a case that already works. Review the request count before sending. Jump from a regression or a missing result to the exact case and its evidence.
- Try a draft on one agent. Check which agents share the folder and where the previous version will go. Keep or roll back the change and record why. Tasks with an unknown version are listed separately.

### 先验证，再试用

改好了报表漏算总计的问题，空表却丢了列名。即使总分没变，现在也能直接定位退步的题，核对原版和草稿各自的结果。

从失败的那一轮出发，先查安装位置和工具回执。确实需要改指令时，选一道修复题、一道原本能通过的保护题。发送前可看清本批和剩余请求数。

只想在一端试用，可以先核对共享目录和回退位置。试用后，在「改进跟踪」查看有版本依据的新任务，记录保留或回退的理由。原来的问题和对照报告仍可查。

## [1.1.0](https://github.com/HankLei818/MySkills/releases/tag/v1.1.0) · Trace a failed skill call and check the fix

- Start with a built-in checkout example or connect a single client. Search results explain what matched. Follow a failed request to the exact turn and distinguish a file read from a confirmed load.
- Open a dashboard count to inspect failures, broken links, duplicate groups or different versions with the same name. Keep one item or compare the files before changing anything.
- Mark a manual repair for recheck. MySkills checks the original location and keeps the other suggestions in place. Cleanup explains gaps in the scan history before suggesting that a copy has gone unused.

### 从失败轮次查到安装位置

先试内置商店示例，或只接入一个客户端。搜索结果会提示命中原因。点开一次失败，可以回到原始问答，分清后来只是读取了文件，还是确认加载了技能。

工作台分开列出待核对的失败、断链位置、相同副本和同名异版。你可以保留其中一项，或先看文件差异。修好断链后，点「标记为待复查」，再核对原位置。清理建议会列出扫描历史缺了哪几天。

## [1.0.5](https://github.com/HankLei818/MySkills/releases/tag/v1.0.5) · Mac window controls and navigation

- The red, yellow and green window buttons now share a row with Back and Forward. We removed the duplicate title and MySkills logo.
- The sidebar button sits in the top-right corner of the sidebar. When the sidebar is hidden, the button moves just to the left of **Back**.
- To check your version, choose **MySkills → About MySkills** in the menu bar.
- In privacy settings, the buttons stay in place when a clear-data preview or diagnostic report finishes loading.

### Mac 顶栏和隐私设置

Mac 版去掉了重复的窗口标题和 MySkills 标志。左上角的红、黄、绿三个按钮和导航按钮排在同一行。侧栏开关在侧栏右上角，收起后移到「后退」按钮左边。从菜单栏选「MySkills → 关于 MySkills」即可查看版本号。

在隐私设置里，清除预览或诊断摘要加载完成时，底部按钮不再移位。

## [1.0.4](https://github.com/HankLei818/MySkills/releases/tag/v1.0.4) · Replay and desktop fixes

- Codex replay keeps browser comments and follow-up questions in order. Page state, screenshot labels and attachment paths no longer crowd out the question. Rescanning keeps your place in the session list.
- The dashboard keeps the date and summary above the event list. Longer translations have room beside switches, status icons and review controls.
- On Mac, choose **View → Session replay** or **File → New Skill Draft…** from the system menu bar. **Edit → Find…** focuses the search field in the library and replay.
- On Apple Silicon, open the [DMG](https://github.com/HankLei818/MySkills/releases/download/v1.0.4/MySkills-macOS.dmg), drag MySkills into Applications, then eject the disk image. The app is ad hoc signed and has no Apple notarization.
- The [guide](docs/guide.md) now starts with your first scan, finding a session and following a failed request through its retry.

### 中文更新

会话复盘保留 Codex 网页批注和后续提问，清理自动附带的页面信息。重新扫描后保留原来的会话选择和筛选条件。修复工作台事件标题与统计重叠，以及长文字遮住开关、图标和复核选项的问题。Mac 版改用 DMG 安装。现在可以从系统菜单栏的「视图」进入会话复盘，从「文件」新建技能草稿。[中文手册](docs/guide.zh-CN.md)

## [1.0.3](https://github.com/HankLei818/MySkills/releases/tag/v1.0.3) · First public release

- Follow a conversation turn by turn. Each question, skill record and final answer stays tied to the original turn number.
- Jump from a failed skill request to the next confirmed read or load. Record your own verdict separately.
- Switch between the conversation, skill overview and timeline. In long Codex threads, skip automated checks with no human input or skill evidence.
- Compare skill locations and package differences across agents. Stage edits as drafts, run controlled comparisons and review deployment or recovery actions.
- Explore the app with an [isolated fictional store](docs/demo.md). Read the [English guide](docs/guide.md), [Chinese manual](docs/guide.zh-CN.md) or [localized quick starts](docs/languages.md).

See the [1.0.3 release notes](https://github.com/HankLei818/MySkills/releases/tag/v1.0.3) for system requirements and signing information.

### 中文说明

首次公开源码。会话复盘支持逐轮问答、失败追踪、技能总览和轨迹定位。示例商店可在不接入个人日志的情况下体验。已有本地工作台可先用 `--no-scan` 核对数据位置，迁移与恢复步骤见[使用手册](docs/guide.zh-CN.md#数据与迁移)。
