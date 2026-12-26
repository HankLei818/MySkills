<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/MySkills-Wordmark-Dark.svg">
  <img src="assets/MySkills-Wordmark.svg" width="216" alt="MySkills">
</picture>

[English](README.md) · [简体中文](README.zh-CN.md) · [Português do Brasil](docs/i18n/pt-BR.md) · [Français](docs/i18n/fr.md) · [한국어](docs/i18n/ko.md) · [日本語](docs/i18n/ja.md)

# 这次回答，Agent 到底有没有加载你写的 Skill？

MySkills 把每一轮的**提问、技能记录和最终回答**放在一起。点开失败记录，就能跳到同一技能下次成功加载的那一轮，再看最终交付是否符合预期。会话复盘在本机运行，无需注册、服务器或模型密钥。

**[下载 macOS、Windows 或 Linux 版](https://github.com/HankLei818/MySkills/releases/tag/v1.0.3)** · **[看 36 秒中文演示](https://hanklei818.github.io/MySkills/?lang=zh#watch)** · [完整使用手册](docs/guide.zh-CN.md)

[![虚构的商店案例。第 2 轮 cart-tests 请求失败，第 3 轮加载成功。点击体验复盘。](assets/replay-zh.png)](https://hanklei818.github.io/MySkills/?lang=zh)

*截图来自真实应用，商店、会话和技能均为虚构。*

**首次启动默认英文。** 欢迎页右上角可直接选「简体中文」。进入应用后，在 **Settings → Appearance → Language** 切换。应用会记住选择，原始会话保持原文。[六种界面语言与指南](docs/languages.md)

## 不接入个人日志，先试一次复盘

虚构商店 Paper Kite 规定满 50 美元免运费，一笔正好 50 美元的订单却扣了 55 美元。Agent 说已经修好。你想知道它在哪一轮成功加载了测试技能。

1. 下载下方安装包和 [demo.py](https://github.com/HankLei818/MySkills/releases/download/v1.0.3/demo.py)，解压后将脚本与应用放在同一目录。运行 `python3 demo.py --language zh-CN`，Windows 使用 `py demo.py --language zh-CN`。仅这个示例需要 Python 3.8 或更新版本。
2. 点开 **修复满 50 美元免运费的规则**。第 2 轮的 `cart-tests` 请求失败，回答也说明没有运行测试。点「第 3 轮已恢复」，直接查看重试。
3. 第 4 轮的回答称三个边界都已通过。打开「技能总览」能看到加载证据和人工验收是分开记录的。

示例在临时目录生成 3 场会话和 7 条技能记录，正常退出后自动清理。[演示脚本](scripts/demo.py) · [会话复盘详解](docs/replay.md)

## 从一次复盘继续追查

| 想搞清楚的事 | 从哪里看 |
| --- | --- |
| 上千轮对话里，哪几轮用到了技能？ | 「会话复盘」按标题、项目或短编号定位，筛选技能和失败记录，随时看前后文。 |
| 哪个技能只发了请求，哪个有加载证据？ | 「技能总览」分别查看请求、推断读取、入口回执和明确加载。 |
| 同名技能装了几份？ | 「技能库」核对路径、软链接、内容指纹和文件差异，确认后再分发或清理。 |
| 修改技能后真的有改善吗？ | 「对照实验」冻结脱敏用例，对照草稿和原版，记录验收依据，再决定是否部署。 |

内置 **24 条个人技能目录规则**，另有 **8 类会话日志读取器**，覆盖 Codex、Claude Code、GitHub Copilot、Pi、OpenClaw、FreeHand、Hanako 和 DeepSeek Harness。实际可见记录取决于客户端版本、日志内容和授权范围。能扫描到 Cursor 或 Gemini 的技能目录，不能据此判断某场会话用过它。

<details>
<summary>查看同一场会话的技能轨迹</summary>

![四轮对话中两个技能的轨迹，第 2 轮有一次请求失败](assets/trace-zh.png)

点击标记可返回对应轮次核对问答和事件。
</details>

## 下载与使用

| 平台 | 1.0.3 安装包 | 运行方式 |
| --- | --- | --- |
| macOS · Apple Silicon | [ZIP](https://github.com/HankLei818/MySkills/releases/download/v1.0.3/MySkills-macOS.zip) | 解压后打开 MySkills.app。采用本机临时签名，未经 Apple 公证。 |
| Windows · x64 | [EXE](https://github.com/HankLei818/MySkills/releases/download/v1.0.3/MySkills-Windows-x64.exe) | 直接运行。当前没有发布者签名。 |
| Linux · x64 | [tar.gz](https://github.com/HankLei818/MySkills/releases/download/v1.0.3/MySkills-Linux-x64.tar.gz) | 解压后运行 `./myskills`，需要图形桌面、OpenGL 和中文字体。 |

下载后核对 [SHA256SUMS](https://github.com/HankLei818/MySkills/releases/download/v1.0.3/SHA256SUMS)。各平台构建方式与测试范围见[版本说明](https://github.com/HankLei818/MySkills/releases/tag/v1.0.3)。如系统限制打开，请先检查来源，或[从源码构建](docs/guide.zh-CN.md#从源码构建)。

```sh
git clone https://github.com/HankLei818/MySkills.git
cd MySkills
cargo build --release --locked
python3 scripts/demo.py --check
```

运行 `cargo run --release --locked` 打开自己的工作台。想先看示例，运行 `python3 scripts/demo.py --language zh-CN`。

## 数据放在哪里

扫描和复盘可离线使用。索引在本机保存路径、项目、线程与技能事件等信息。打开问答时按页读取原始日志。索引、快照、截图和人工备注都可能包含隐私。

主动使用分析助手时，确认过的内容可能通过本机 CLI 发往模型服务并消耗额度。Git 同步会把选定技能上传到你指定的仓库。**请使用单独的私有仓库备份自己的技能**，不要把个人资料提交到本项目。

## 参与改进

最有帮助的反馈，是用几行虚构日志复现一次漏记或误判，标出预期轮次和实际状态。[反馈问题](https://github.com/HankLei818/MySkills/issues/new/choose) · [贡献指南](CONTRIBUTING.md) · [安全报告](SECURITY.md)

[使用手册](docs/guide.zh-CN.md) · [技能迭代](docs/skill-lifecycle.md) · [产品设计](DESIGN.md) · [技术架构](docs/engineering.md) · [路线图](docs/roadmap.md) · [MIT 许可](LICENSE)
