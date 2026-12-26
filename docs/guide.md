# MySkills user guide

[Home](../README.md) · [Languages](languages.md) · [Sample session](demo.md) · [Privacy](../SECURITY.md) · [Contributing](../CONTRIBUTING.md)

MySkills is a native Rust desktop app for people who use coding agents and maintain `SKILL.md` packages. It indexes selected local directories and supported session logs. You can review evidence, compare copies, investigate a failure and decide what to change. New workspaces start in English. Switch to Simplified Chinese, Brazilian Portuguese, French, Korean or Japanese on the welcome screen or in **Settings → Appearance → Language**. This changes the controls immediately. The same workspace remembers the language across restarts. File contents, session text and model output stay in their original language.

## Install and verify

Download the file matching your CPU and operating system from [v1.0.3](https://github.com/HankLei818/MySkills/releases/tag/v1.0.3). Download `SHA256SUMS` from the same release. Compare the hash of the file you received with the line bearing its name.

| System | Calculate SHA-256 | Start |
| --- | --- | --- |
| Apple Silicon Mac | `shasum -a 256 MySkills-macOS.zip` | Unzip. Move `MySkills.app` to Applications and open it. |
| Windows x64, PowerShell | `Get-FileHash .\MySkills-Windows-x64.exe -Algorithm SHA256` | Double-click the EXE. |
| Linux x64 | `sha256sum MySkills-Linux-x64.tar.gz` | Run `tar -xzf MySkills-Linux-x64.tar.gz` and then `./myskills`. |

Stop if the file differs. A matching digest checks the downloaded bytes. The macOS bundle uses an ad hoc signature and has no Apple notarization. The Windows executable lacks a publisher signature. If your OS blocks the download, check the provenance or [build the source](#build-from-source). Keep your device protections enabled.

Linux needs X11 or Wayland, working OpenGL, a desktop portal for file dialogs and a font such as Noto Sans CJK. See the [release](https://github.com/HankLei818/MySkills/releases/tag/v1.0.3) for exact build and test coverage.

## Try the sample

To try MySkills without selecting personal files, download [demo.py](https://github.com/HankLei818/MySkills/releases/download/v1.0.3/demo.py) beside the extracted application. Run `python3 demo.py` or `py demo.py` on Windows. This optional sample uses only Python 3.8+ and its standard library. Launching MySkills directly does not require Python.

The example uses a fresh temporary home and data directory. Choose **Fix free shipping at $50**. The first attempt to load `cart-tests` fails. The recovery link takes you to a later receipt. The demo's fourth answer reports three passing cases. The app does not execute the store's code or independently verify those tests. See [the walkthrough](demo.md).

## Choose your own sources

1. Open MySkills directly. On the welcome screen, choose **Get started** to review access. Personal skill directories and session logs have separate switches. The initial log window uses files modified in the last 30 days. Project directories are optional.
2. Enable one client first. Confirm its scope and scan. You can pause a scan or cancel it and keep the previous completed index. To explore without scanning, choose **Explore first**. This decision is remembered.
3. The **AI assistant** page is optional. Leave the assistant disabled to use local replay, organization, review and file operations without a model service.
4. Return to **Settings → Sources & access** to change sources, log windows or project locations. If a permission changes, inspect the affected source before reconfirming a smaller scope. Reopen setup with **Reopen setup**.

### Navigation

| On screen | What it does | Shortcut |
| --- | --- | --- |
| Dashboard | See recent sessions and activity. A session is grouped by latest activity. A skill event belongs to the day it occurred. | |
| Skill library | Find installed skills, compare copies and inspect installation locations. | `/` inside the library |
| Session replay | Replay questions, skill records and answers. | `⌘2` or `Ctrl+2` |
| Compare agents | Compare evidence by client, model or project. | |
| Experiments | Review controlled text comparisons and imported test results. | |
| Search | Find skills or sessions. | `⌘K` or `Ctrl+K` |
| Settings | Review permissions, appearance, assistants, data and privacy. | |

Use `Alt+Left` and `Alt+Right` for back and forward. The compact window is 960 × 660. Use the theme control in the top bar or set it to follow your operating system.

## Replay a conversation

**Find it.** Search by title, project, skill, model or `#` followed by the short identifier. The list initially focuses on threads with skill events. Change to all conversations if needed. Linked parent and child threads retain independent turn numbers. A parent link appears only when the records establish the connection.

**Read it.** Click a title or **Show Q&A** to read the current page. Merely highlighting a result can leave text hidden. **Conversation** places **Question**, **Skill** and **Final answer** together. Up to 12 turns are read per page. Long conversations with evidence start with the relevant turns. Use **All turns** to include follow-ups without a skill.

**Investigate.** Select a failure count or one skill. Select **Turn details** to inspect individual records. **Context** opens the surrounding dialogue. Return to the prior filter when finished. Clicking a recovery link jumps to a later successful read or load of the same skill. Supported Codex checks can be summarized or skipped with **Skip routine checks**. Checks with skill events remain visible.

**Navigate.** Click the turn number, enter the original number and press Enter. Left and right follow the selected range. Space starts or pauses playback. **Skill overview** groups records by skill, while **Timeline** compares activity across turns. Use **Hide Q&A** and **Hide titles** before sharing your screen. Check the remaining labels for private data.

## Compatibility

MySkills has [24 personal skill directory rules](../src/catalog.rs). It can also inspect enabled shared, project and manually selected roots. A directory match establishes the presence of a package. Session evidence requires a compatible [reader](../src/logreaders.rs), a retained log and permission.

| Log reader | Typical source | What to check |
| --- | --- | --- |
| Codex | `.codex/sessions` and `.codex/archived_sessions` | JSONL and supported Zstandard streams, including tool receipts and explicit skill events. |
| Claude Code | `.claude/projects` and supported desktop locations | Match calls and results within their original threads. |
| GitHub Copilot | `.copilot/session-state/*/events.jsonl` | Look for structured session events. |
| DeepSeek Harness | `.dsh/sessions` and profile-specific locations | Supported versioned logs and compressed files. |
| FreeHand | `.freehand/sessions/*/log/journal.jsonl` | A read without a matching receipt can be an inference. |
| Pi, Hanako, OpenClaw | Client-specific session and child-thread directories | Coverage depends on the message format and client version. |

Other clients, including Cursor, Gemini and Windsurf, can appear in the inventory without a session reader. The list of model CLIs available for advice is a separate capability.

### What the evidence means

| Label | Interpretation |
| --- | --- |
| Loaded | A record confirms a skill load or injection. |
| Entry read | A receipt confirms a read of the skill's entry file. |
| Inferred read | A read-like action was seen without a dependable matching success receipt. |
| Requested | A request was observed. Its outcome is unknown. |
| Request failed | A recorded request failed. A later receipt can establish that access recovered. |
| Pending | A person has yet to verify the result. |

A load does not establish that the instructions were followed or caused a correct result. A missing event might reflect missing logs or an unsupported format. Historical records grouped by name may cover different packages. Today's fingerprint cannot establish which version was used in an old session.

## Improve a skill

1. **Identify a copy.** In **Skill library**, compare locations, linked files and package fingerprints. Inspect the actual files before changes. Archiving hides an item in the workspace. Cleanup can move eligible files to the recovery area.
2. **Define the case.** Record the intended task, expected skill and acceptance criteria in your own words. Use a fictional or redacted case. Keep notes free of confidential input.
3. **Stage a change.** Edit an independent draft. Compare text, files and executable attributes with the selected original. Review any upstream code before running it.
4. **Compare.** Check capabilities in **Compare agents**. In **Experiments**, freeze the same case, vary one condition, then assess both outputs. Codex and Pi support tool-disabled text trials. FreeHand keeps its own tools and instructions. Treat it as an ordinary workflow. External tools can be evaluated using reviewed JSON plans and imported results.
5. **Deploy deliberately.** Preview destinations in **Install & deploy**. Install to empty locations or choose the explicit upgrade flow for eligible, unchanged copies. Review the backup and receipt. Inspect **Changes & rollback** for interrupted actions or rollback. A report does not deploy a draft.

### Optional network features

Local replay is independent of these features. Model advice or experiments can transmit input to providers via your signed-in CLI and consume quota. Check the recipient and exact prompt before sending. FreeHand may access tools and keep its own history. Stopping a wait cannot recall an already sent request.

**Backup & sync** can use a separate GitHub or GitLab repository for selected skill packages. Git is required. Account management uses `gh` or `glab` when available. Review the branch, subfolder, visibility, included files and exclusions. Start with a private destination and test a restore into a draft before enabling any recurring backup option. Pull-only mode disables pushes. Conflict handling may leave work for manual review. The current sync, restore and community import paths expect 40-character Git object IDs. Use a SHA-1 format repository for these features.

A Git backup is distinct from a local workspace snapshot. Agent logs, session indexes and credentials do not belong in your skills repository. Scan selected files yourself. Sensitive data detection can miss content.

## Data and recovery

An explicit `--data` value takes precedence over `MYSKILLS_DATA`. An executable inside a detected MySkills source tree defaults to `.myskills/` in that tree, even inside `dist/`. A standalone executable uses the system location.

| System | Standalone data location |
| --- | --- |
| macOS | `~/Library/Application Support/MySkills/` |
| Windows | `%LOCALAPPDATA%\MySkills` with an AppData fallback |
| Linux | `$XDG_DATA_HOME/myskills/` or `~/.local/share/myskills/` |

Check **Settings → Local data** before switching builds. The index retains source paths, project and thread metadata, timestamps, models, available usage and skill events. Titles and the selected page of original dialogue are read on demand. Hiding dialogue, changing pages or leaving replay releases that view's text. Notes, retained experiments, drafts and snapshots can contain sensitive information. See [security and privacy](../SECURITY.md).

**Upgrade.** Finish or review pending changes. Close other windows. Create a snapshot in **Snapshots & restore**, verify it and retain its digest separately. Launch the new build with the correct `--data` and `--no-scan` to check the workspace before refreshing.

**Restore.** Inspect the source and digest, then restore into a fresh directory. Verification rehearses a restore and needs temporary disk space. A restored workspace starts with source scanning and scheduled backups paused. Reconfirm directories and ownership on that device. Do not use a partially written staging directory.

**Remove.** Review pending operations, deployed skills, drafts and recovery files first. Removing the executable leaves your workspace and installed skills in place. **Manage privacy** lets you preview diagnostics and logically clear the session index or recommendation feedback. Original logs and external snapshots remain.

## Command line

Run the executable inside the macOS bundle at `MySkills.app/Contents/MacOS/MySkills`. For a source build on macOS or Linux, use the path below. On Windows the release build uses the GUI subsystem. Redirect standard output to a file or call it through a subprocess if the console is empty.

```sh
./target/release/myskills --version
./target/release/myskills --no-scan --view settings
./target/release/myskills --view replay --compact
./target/release/myskills --status
./target/release/myskills --events --agent Codex --days 7 --skill checkout-audit
```

| Option | Effect |
| --- | --- |
| `--help`, `--version` | Print basic help or the version without opening a workspace. Help defaults to English. Use e.g. `--help ja` for Japanese. |
| `--home DIR --data DIR` | Select the agent home and workspace independently. Set both to isolate a test. |
| `--no-scan` | Skip startup refresh and backup plans. A new data directory may still be initialized. |
| `--scan`, `--status` | Rebuild the configured index or read the saved summary and exit. |
| `--events` | List indexed events. Narrow by `--days`, `--agent` or `--skill`. Keep exports private. |
| `--tasks`, `--health`, `--governance` | Inspect task outcomes, evidence coverage or cleanup and restore metrics. |
| `--capabilities` | Inspect client capabilities and available evidence without sending model requests. |
| `--evaluate FILE.json` | Compare local recommendation rankings on an independent case set. |
| `--diagnostics` | Read a limited diagnostic report. Review the file before sharing. |
| `--snapshot NEW_DIR --data DIR` | Create a workspace snapshot at an unused destination. |
| `--verify-snapshot DIR` | Validate a snapshot and rehearse the restore. |
| `--restore-snapshot DIR --data NEW_DIR` | Restore to an independent, previously unused location. |
| `--view NAME` | Open a screen such as `home`, `library`, `matrix`, `replay`, `tasks`, `compare`, `labs`, `backup`, `settings`, `privacy` or `snapshots`. |

## Build from source

Use stable Rust with edition 2024 support, Cargo, Git and a system C/C++ toolchain. macOS needs Xcode Command Line Tools. Windows needs the MSVC build tools and Windows SDK for native builds. The first Cargo run normally fetches dependencies. Once cached, add `--offline` to use only local crates.

On Ubuntu, follow the packages in the [native build workflow](../.github/workflows/native.yml). Install Noto Sans CJK to render Chinese, Japanese and Korean text.

```sh
git clone https://github.com/HankLei818/MySkills.git
cd MySkills
git checkout v1.0.3
cargo test --release --locked
cargo build --release --locked
python3 scripts/demo.py --check
cargo run --release --locked -- --no-scan --view settings
```

Windows users can run `py scripts/demo.py --check`. The executable is `target/release/myskills` or `target/release/myskills.exe`. On macOS, `bash scripts/package-macos.sh` packages a locally signed app in `dist/MySkills.app`.

## Troubleshooting

- **No sessions.** Check the separate log permission, client type, file modification window and source status. Clear the skill filter and include all conversations. Rescan after the agent writes new data.
- **Missing question or answer.** Select the session or **Show Q&A**. Verify that the original file is still readable and the source remains enabled. A partial log may lack a final response.
- **Missing characters or a blank window.** Install a Chinese font and check desktop OpenGL support. On Linux, note whether X11 or Wayland is in use.
- **Workspace looks empty after moving the app.** Compare the data paths in settings. A build inside the checkout can use a different location than an app in Applications.
- **Need to report a problem.** [File a synthetic reproducer](https://github.com/HankLei818/MySkills/issues/new/choose). For suspected security issues, use [private reporting](../SECURITY.md).
