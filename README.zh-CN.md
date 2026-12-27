<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/MySkills-Wordmark-Dark.svg">
  <img src="assets/MySkills-Wordmark.svg" width="216" alt="MySkills">
</picture>

[English](README.md) · [简体中文](README.zh-CN.md) · [Português do Brasil](docs/i18n/pt-BR.md) · [Français](docs/i18n/fr.md) · [한국어](docs/i18n/ko.md) · [日本語](docs/i18n/ja.md)

# 这次对话里，Agent 加载了哪些技能？

MySkills 把每轮对话里的技能记录放在你的提问和 Agent 的回答之间。点开一次失败，就能查到同一个技能后来有没有加载成功。复盘在本机完成，无需注册或配置模型密钥。

[下载应用](#下载与使用) · [看 36 秒中文演示](https://hanklei818.github.io/MySkills/?lang=zh#watch) · [在网页上试一次复盘](https://hanklei818.github.io/MySkills/?lang=zh#story)

[![虚构的商店案例。第 2 轮 cart-tests 请求失败，第 3 轮加载成功。](assets/replay-zh.png)](https://hanklei818.github.io/MySkills/?lang=zh#story)

假设你的商店满 50 美元免运费。一笔正好 50 美元的订单，结账时却要付 55 美元。你让 Agent 先测一下，再改规则。

第 2 轮，`cart-tests` 加载失败。点「第 3 轮已加载技能」，就能看到重试成功的记录。第 4 轮，Agent 说三项测试都过了。日志能确认技能加载成功，测试是否通过还得看测试输出。

## 查看自己的会话

想先试试，点「先体验示例」就能打开上面的商店案例。示例在临时目录里运行，不读取个人日志。

1. 点「复盘我的会话」，选一个客户端和时间范围，默认近 30 天。需要一起看安装情况时，再勾选技能目录。
2. 点「确认并扫描」。工作台会列出待核对的失败或最近的任务，点开就能看对应轮次。
3. 另找一场会话时，按 `⌘2` 或 `Ctrl+2`，搜索项目名或标题，点开会话。只看到摘要时，点「显示问答」。

找不到会话时，把左侧筛选改成「全部会话」。如果只少了中间几轮追问，在右侧选「全部轮次」。[会话复盘详解](docs/replay.md)

目前可以读取 Codex、Claude Code、GitHub Copilot、Pi、OpenClaw、FreeHand、Hanako 和 DeepSeek Harness 的会话日志。Cursor、Gemini 等客户端可以查到已安装的技能，暂不支持会话复盘。

## 排查本机的技能问题

在工作台点失败次数，回到当时的问答。点断链数量，查看原位置。发现两份同名技能时，先[比较文件差异](docs/guide.zh-CN.md#同名的两份技能有何不同)，再决定保留哪一份。手动修好后，可以只复查刚才那一处。

准备换电脑时，先[选好要带走的技能](docs/guide.zh-CN.md#换电脑时带走哪些内容)，再到新电脑检查安装位置。两边都改过的文件可以另存为一份新草稿。「换机进度」会列出哪些已经装好，哪些还要核对。

## 怎么读技能记录

「明确加载」表示日志确认技能已加载。「读取入口」表示 Agent 读过这个技能的 `SKILL.md`。如果客户端没有记录某次操作，复盘里也看不到它。

在「技能总览」里点一个技能，可以只看它出现过的轮次。[轨迹图](assets/trace-zh.png)能对比几个技能出现的先后顺序。

如果同一个技能反复加载失败，去「技能库」检查安装位置。技能已经加载，回答却总是漏掉同一步？把任务改写成不含私人信息的例子，再配一道原本能做对的题，[对照原版和草稿](docs/guide.zh-CN.md#安装升级和回退)。先看哪道题修好了、哪道题退步了，再选一个客户端试用。

## 下载与使用

先按系统下载，打开前[计算文件的 SHA-256](docs/guide.zh-CN.md#安装与校验)，与[同一版本的校验清单](https://github.com/HankLei818/MySkills/releases/download/v1.4.0/SHA256SUMS)核对。

| 系统 | 下载 | 运行条件 |
| --- | --- | --- |
| macOS，Apple 芯片 | [DMG](https://github.com/HankLei818/MySkills/releases/download/v1.4.0/MySkills-macOS.dmg) | 打开磁盘映像，将 MySkills.app 拖入「应用程序」，弹出映像后启动。应用采用本机临时签名，未经 Apple 公证。 |
| Windows x64 | [EXE](https://github.com/HankLei818/MySkills/releases/download/v1.4.0/MySkills-Windows-x64.exe) | 直接运行，程序没有发布者签名。若提示缺少 `VCRUNTIME140.dll`，请看[运行库说明](https://github.com/HankLei818/MySkills/releases/tag/v1.4.0)。 |
| Linux x64 | [tar.gz](https://github.com/HankLei818/MySkills/releases/download/v1.4.0/MySkills-Linux-x64.tar.gz) | 需要 glibc 2.39 及以上、OpenGL、X11 或 Wayland，以及中文字体。解压后运行 `./myskills`。较早的发行版可尝试[从源码构建](docs/guide.zh-CN.md#从源码构建)。 |

首次启动可在欢迎页右上角把 English 换成「简体中文」。在 Mac 上，从菜单栏选「MySkills → 关于 MySkills」查看版本号。

## 不接入个人日志，先试一次复盘

在欢迎页或右上角的帮助里点「先体验示例」，直接从第 2 轮失败看起。再点「查看第 3 轮重试」和「查看第 4 轮结果」，对照技能记录和回答。示例不用登录、安装 Python 或授权个人目录。退出后，三场虚构会话会自动清除。

想让同事帮你核对改动，可以先试[两份运费报告](examples/review/README.zh-CN.md)。在「对照实验 → 离线核对」打开 `regression.json`，点 **#2**，就能看到 49.99 美元的订单漏收了运费。换成 `fixed.json` 再看，只有这道题的结果变了。

## 哪些数据会发到外面？

索引在本机保存文件路径、会话信息和技能记录。打开问答时，应用从原始日志读取当前页。分享截图前，也要检查标题和项目名。

使用 AI 分析或运行模型实验时，选中的内容可能会发给模型服务，并消耗账号额度。Git 同步能把选定的技能上传到你的仓库。开启自动备份后，到期时应用也可能上传改动。[隐私与安全](SECURITY.md#中文提示)

如果遇到技能记录错位，请用虚构示例[反馈问题](https://github.com/HankLei818/MySkills/issues/new/choose)，写清应该出现在哪一轮、实际显示在哪一轮。请勿上传真实日志或密钥。

[使用手册](docs/guide.zh-CN.md) · [从源码构建](docs/guide.zh-CN.md#从源码构建) · [贡献指南](CONTRIBUTING.md) · [路线图](docs/roadmap.md#中文路线图) · [版本记录](CHANGELOG.md#mac-顶栏和隐私设置) · [MIT 许可](LICENSE) · [第三方声明](THIRD-PARTY.md)
