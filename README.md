<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/MySkills-Wordmark-Dark.svg">
  <img src="assets/MySkills-Wordmark.svg" width="216" alt="MySkills">
</picture>

[English](README.md) · [简体中文](README.zh-CN.md) · [Português do Brasil](docs/i18n/pt-BR.md) · [Français](docs/i18n/fr.md) · [한국어](docs/i18n/ko.md) · [日本語](docs/i18n/ja.md)

# Did your coding agent actually load that skill?

MySkills puts the **question, skill activity and final answer** together for each turn of a coding session. Find the first failed load, jump to the retry and decide whether the answer holds up. Replay runs on your computer without a server, account or model key.

**[Download for macOS, Windows or Linux](https://github.com/HankLei818/MySkills/releases/tag/v1.0.3)**   ·   **[Watch the 36-second demo](https://hanklei818.github.io/MySkills/#watch)**   ·   [Try it with fictional data](docs/demo.md)

[![The Paper Kite checkout session. cart-tests fails in turn 2 and loads in turn 3. Click for the interactive walkthrough.](assets/replay.png)](https://hanklei818.github.io/MySkills/)

*The four turns above come from a fictional shop running in the real desktop app.*

**[Six languages](docs/languages.md)** · English by default. Switch on the welcome screen or in **Settings → Appearance → Language**. MySkills remembers your choice. The session text stays in its original language.

## Try the checkout example

A $50 order should ship free. The shop charged $55. Your agent says it fixed the boundary. **When did it actually load `cart-tests`?**

1. [Download a build](https://github.com/HankLei818/MySkills/releases/tag/v1.0.3) and [demo.py](https://github.com/HankLei818/MySkills/releases/download/v1.0.3/demo.py). Extract the app, put the script beside it, and run `python3 demo.py` (`py demo.py` on Windows). The script uses Python 3.8+ with no additional packages. You only need Python for this sample.
2. Open **Fix free shipping at $50**. Turn 2 shows a failed request. Use **Recovered in turn 3** to jump to the next confirmed load.
3. Read the reply in turn 4. The agent reports three passing cases. MySkills keeps this claim separate from your own review of the result.

The sample uses a temporary home and database. It runs the same scanner as the app. [How the demo works →](docs/demo.md)

## What you can check

| Question | Where to look |
| --- | --- |
| What happened in a long thread? | **Session replay** · Search by title, project or short ID. Filter by skill or failed request, then open the surrounding turns. |
| Did a file get read, or was a skill explicitly loaded? | **Skill overview** · Inspect individual requests, inferred reads, receipts and later retries. |
| Which agents have copies of my skill? | **Skill library** · Compare locations, links, fingerprints and file differences. Preview a change before applying it. |
| Did my edit help? | **Experiments** · Freeze a redacted case, compare a draft and a baseline, record a verdict and decide whether to deploy. |

**24 skill directory rules. 8 log formats.** Replay readers cover Codex, Claude Code, GitHub Copilot, Pi, OpenClaw, FreeHand, Hanako and DeepSeek Harness. Coverage depends on what each client logs. Finding a Cursor or Gemini skill on disk tells you where it is installed. It cannot establish which session used it. [Compatibility and evidence levels](docs/guide.md#compatibility)

<details>
<summary>See the skill timeline for the same four turns</summary>

![Two skills across four turns. The failed cart-tests request is marked in turn two.](assets/trace.png)

The warning identifies a failed request. Select it to read the corresponding question, skill record and answer.
</details>

## Install

| Platform | v1.0.3 download | Run |
| --- | --- | --- |
| macOS · Apple Silicon | [MySkills-macOS.zip](https://github.com/HankLei818/MySkills/releases/download/v1.0.3/MySkills-macOS.zip) | Extract and open MySkills.app. Ad hoc signed, without Apple notarization. |
| Windows · x64 | [MySkills-Windows-x64.exe](https://github.com/HankLei818/MySkills/releases/download/v1.0.3/MySkills-Windows-x64.exe) | Launch the EXE. The binary has no publisher signature. |
| Linux · x64 | [MySkills-Linux-x64.tar.gz](https://github.com/HankLei818/MySkills/releases/download/v1.0.3/MySkills-Linux-x64.tar.gz) | Extract and run `./myskills`. Use X11 or Wayland and OpenGL. Install Noto Sans CJK for East Asian text. |

Check [SHA256SUMS](https://github.com/HankLei818/MySkills/releases/download/v1.0.3/SHA256SUMS) against your download. See the [release notes](https://github.com/HankLei818/MySkills/releases/tag/v1.0.3) for platform testing and the [build guide](docs/guide.md#build-from-source) for dependencies.

### Build from source

```sh
git clone https://github.com/HankLei818/MySkills.git
cd MySkills
cargo build --release --locked
python3 scripts/demo.py --check
```

Run `cargo run --release --locked` for your own workspace or `python3 scripts/demo.py` for the isolated shop session.

## What leaves your computer?

Scanning and replay work offline. Your index stores metadata such as source paths, project names and skill events. When you open a conversation, MySkills reads the selected page from the original log. **Treat the index, snapshots and screenshots as private.**

Optional model calls can transmit reviewed input through your own agent CLI and use its quota. Optional Git sync sends selected skill packages to the repository you configure. Keep personal skill backups separate from this public source repository. [Privacy and security](SECURITY.md)

## Help improve a reader

If a client records a skill differently, a tiny **invented** example with the expected turn and observed status is especially helpful. [Open an issue](https://github.com/HankLei818/MySkills/issues/new/choose) or [contribute a fixture](CONTRIBUTING.md). Keep real transcripts, keys and private code out of public reports.

[User guide](docs/guide.md) · [Project roadmap](docs/roadmap.md) · [Changelog](CHANGELOG.md) · [MIT license](LICENSE) · [Third-party notices](THIRD-PARTY.md)
