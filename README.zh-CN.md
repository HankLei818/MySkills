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

1. 点「开始设置」，在「会话记录」旁点「选择来源」，勾选你使用的 Agent，点「完成」。默认会扫描最近 30 天内修改过的日志文件。
2. 点「下一步」。只想复盘的话，分析助手选「暂不启用」，然后点「开始扫描」。
3. 按 `⌘2` 或 `Ctrl+2` 打开「会话复盘」。用项目名或标题搜索，点开会话。如果只看到摘要，点「显示问答」。

找不到会话时，把左侧筛选改成「全部会话」。如果只少了中间几轮追问，在右侧选「全部轮次」。[会话复盘详解](docs/replay.md)

目前可以读取 Codex、Claude Code、GitHub Copilot、Pi、OpenClaw、FreeHand、Hanako 和 DeepSeek Harness 的会话日志。Cursor、Gemini 等客户端可以查到已安装的技能，暂不支持会话复盘。

## 怎么读技能记录

「明确加载」表示日志确认技能已加载。「读取入口」表示 Agent 读过这个技能的 `SKILL.md`。如果客户端没有记录某次操作，复盘里也看不到它。

在「技能总览」里点一个技能，可以只看它出现过的轮次。[轨迹图](assets/trace-zh.png)能对比几个技能出现的先后顺序。

如果同一个技能反复加载失败，去「技能库」检查安装位置。技能已经加载，回答却总是漏掉同一步？把这个任务改写成不含私人信息的例子，[用同一道题试试原版和草稿](docs/skill-lifecycle.md#从草稿到升级)。

## 下载与使用

先按系统下载，打开前[计算文件的 SHA-256](docs/guide.zh-CN.md#安装与校验)，与[同一版本的校验清单](https://github.com/HankLei818/MySkills/releases/download/v1.0.5/SHA256SUMS)核对。

| 系统 | 下载 | 运行条件 |
| --- | --- | --- |
| macOS，Apple 芯片 | [DMG](https://github.com/HankLei818/MySkills/releases/download/v1.0.5/MySkills-macOS.dmg) | 打开磁盘映像，将 MySkills.app 拖入「应用程序」，弹出映像后启动。应用采用本机临时签名，未经 Apple 公证。 |
| Windows x64 | [EXE](https://github.com/HankLei818/MySkills/releases/download/v1.0.5/MySkills-Windows-x64.exe) | 直接运行，程序没有发布者签名。若提示缺少 `VCRUNTIME140.dll`，请看[运行库说明](https://github.com/HankLei818/MySkills/releases/tag/v1.0.5)。 |
| Linux x64 | [tar.gz](https://github.com/HankLei818/MySkills/releases/download/v1.0.5/MySkills-Linux-x64.tar.gz) | 需要 glibc 2.39 及以上、OpenGL、X11 或 Wayland，以及中文字体。解压后运行 `./myskills`。较早的发行版可尝试[从源码构建](docs/guide.zh-CN.md#从源码构建)。 |

首次启动可在欢迎页右上角把 English 换成「简体中文」。在 Mac 上，从菜单栏选「MySkills → 关于 MySkills」查看版本号。

## 不接入个人日志，先试一次复盘

下载 [demo.py](https://github.com/HankLei818/MySkills/releases/download/v1.0.5/demo.py)。macOS 安装后运行 `python3 demo.py --binary /Applications/MySkills.app --language zh-CN`。Windows 和 Linux 用户把脚本放在可执行文件旁，分别运行 `py demo.py --language zh-CN` 和 `python3 demo.py --language zh-CN`。只有这个示例需要 Python 3.8 或更新版本。

打开「修复满 50 美元免运费的规则」。如果还没看到标题，搜索 `#552b04`。示例只生成虚构日志，不运行商店的测试。正常退出后，脚本会清理临时数据。

## 哪些数据会发到外面？

索引在本机保存文件路径、会话信息和技能记录。打开问答时，应用从原始日志读取当前页。分享截图前，也要检查标题和项目名。

使用 AI 分析或运行模型实验时，选中的内容可能会发给模型服务，并消耗账号额度。Git 同步能把选定的技能上传到你的仓库。开启自动备份后，到期时应用也可能上传改动。[隐私与安全](SECURITY.md#中文提示)

如果遇到技能记录错位，请用虚构示例[反馈问题](https://github.com/HankLei818/MySkills/issues/new/choose)，写清应该出现在哪一轮、实际显示在哪一轮。请勿上传真实日志或密钥。

[使用手册](docs/guide.zh-CN.md) · [从源码构建](docs/guide.zh-CN.md#从源码构建) · [贡献指南](CONTRIBUTING.md) · [路线图](docs/roadmap.md#中文路线图) · [版本记录](CHANGELOG.md#mac-顶栏和隐私设置) · [MIT 许可](LICENSE) · [第三方声明](THIRD-PARTY.md)
