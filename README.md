<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/MySkills-Wordmark-Dark.svg">
  <img src="assets/MySkills-Wordmark.svg" width="216" alt="MySkills">
</picture>

[English](README.md) · [简体中文](README.zh-CN.md) · [Português do Brasil](docs/i18n/pt-BR.md) · [Français](docs/i18n/fr.md) · [한국어](docs/i18n/ko.md) · [日本語](docs/i18n/ja.md)

# Did your coding agent load the skill?

MySkills replays coding sessions on your desktop. Each turn shows your question, the skill activity recorded by your agent and its final answer. Click a failed request to find the next successful load. Replay works offline without an account or a model key.

[Download MySkills](#install) · [Watch the 36-second demo](https://hanklei818.github.io/MySkills/#watch) · [Open the interactive example](https://hanklei818.github.io/MySkills/#story)

[![A fictional checkout bug in MySkills. The request for cart-tests fails in turn 2 and the skill loads in turn 3.](assets/replay.png)](https://hanklei818.github.io/MySkills/#story)

The shop in this example offers free shipping on orders of $50 or more. Why did a $50 order cost $55? You ask the agent to test the rule before changing it.

In turn 2, `cart-tests` fails to load. Click **Skill loaded in turn 3** to see the successful retry. In turn 4, the agent says all three tests passed. The log confirms the skill loaded. You’ll need the test output to check the rest.

## Replay your first session

1. Open MySkills and choose **Get started**. Click **Select sources** next to **Session logs** and pick your agent. Click **Done**. The initial scan covers files modified in the last 30 days.
2. Click **Next**. For local replay, choose **Keep off for now** on the AI assistant screen, then **Start scan**.
3. Open **Session replay** with `⌘2` or `Ctrl+2`. Search by project or title and click the session. If the text is hidden, click **Show Q&A**.

Can’t find a session? Switch the list to **All sessions**. If a follow-up is missing from a long conversation, select **All turns** inside the session. [More troubleshooting](docs/guide.md#troubleshooting)

MySkills can read logs from Codex, Claude Code, GitHub Copilot, Pi, OpenClaw, FreeHand, Hanako and DeepSeek Harness. The [compatibility guide](docs/guide.md#compatibility) explains what each client records and which clients support skill discovery only.

## What the log can tell you

**Loaded** means the client recorded the skill loading. **Entry read** means the agent read its `SKILL.md` file. A missing event can mean the client never recorded it. [All evidence labels](docs/guide.md#what-the-evidence-means)

Select a skill in **Skill overview** to see its turns. The [timeline](assets/trace.png) shows when several skills appeared together.

If a skill keeps failing to load, check its installation in **Skill library**. If it loads and the agent keeps missing a step, [try the original and a draft on the same task](docs/guide.md#improve-a-skill).

## Install

Choose the build for your machine. Check its SHA-256 against the [v1.0.5 checksums](https://github.com/HankLei818/MySkills/releases/download/v1.0.5/SHA256SUMS) before opening it. The [install guide](docs/guide.md#install-and-verify) has the commands.

| Platform | Download | Before you start |
| --- | --- | --- |
| macOS, Apple Silicon | [DMG](https://github.com/HankLei818/MySkills/releases/download/v1.0.5/MySkills-macOS.dmg) | Open the disk image, drag MySkills.app to Applications and eject the image. The app is ad hoc signed and has no Apple notarization. |
| Windows x64 | [EXE](https://github.com/HankLei818/MySkills/releases/download/v1.0.5/MySkills-Windows-x64.exe) | Run the unsigned executable. If `VCRUNTIME140.dll` is missing, see the [runtime instructions](https://github.com/HankLei818/MySkills/releases/tag/v1.0.5). |
| Linux x64 | [tar.gz](https://github.com/HankLei818/MySkills/releases/download/v1.0.5/MySkills-Linux-x64.tar.gz) | Requires glibc 2.39+, OpenGL and X11 or Wayland. Extract and run `./myskills`. For older distributions, [build from source](#build-from-source). |

Change the interface language in **Settings → Appearance → Language**. On a Mac, choose **MySkills → About MySkills** to check the installed version.

## Try the checkout example

Download [demo.py](https://github.com/HankLei818/MySkills/releases/download/v1.0.5/demo.py). On a Mac, run `python3 demo.py --binary /Applications/MySkills.app`. On Windows or Linux, save the script next to the executable and run `py demo.py` or `python3 demo.py`, respectively. Only the example needs Python 3.8+.

Open **Fix free shipping at $50**. If titles haven’t loaded, search for `#552b04`. The script generates fictional logs and removes them when you close the demo normally. It doesn’t run the shop’s tests. [Walkthrough](docs/demo.md)

## What stays on your computer?

The local index contains paths, session metadata and skill events. MySkills reads the page of dialogue you open from the original log. Check titles and project names before sharing a screenshot.

Optional AI analysis and experiments can send input to your model provider and use your quota. Git sync can upload selected packages to your repository, including later transfers if you enable scheduled backups. [Security and privacy](SECURITY.md)

## Build from source

Install [Rust and the platform build tools](docs/guide.md#build-from-source), then run these commands.

```sh
git clone https://github.com/HankLei818/MySkills.git
cd MySkills
git checkout v1.0.5
cargo run --release --locked
```

If a skill appears on the wrong turn, [file an issue](https://github.com/HankLei818/MySkills/issues/new/choose) with a made-up example, the turn you expected and what you saw. Keep real logs and credentials private.

[User guide](docs/guide.md) · [Contributing](CONTRIBUTING.md) · [Roadmap](docs/roadmap.md) · [Changelog](CHANGELOG.md) · [MIT license](LICENSE) · [Third-party notices](THIRD-PARTY.md)
