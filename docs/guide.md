# MySkills user guide

[Downloads](#install-and-verify) · [First scan](#choose-your-own-sources) · [Session replay](#replay-a-conversation) · [Troubleshooting](#troubleshooting) · [Supported clients](#compatibility) · [Workspace data](#data-and-recovery) · [Command line](#command-line)

Use MySkills to see which skills your coding agent loaded during a conversation. You can [try a fictional checkout bug](demo.md) before giving the app access to any personal logs.

## Install and verify

Download the file matching your CPU and operating system from [v1.4.0](https://github.com/HankLei818/MySkills/releases/tag/v1.4.0). Download `SHA256SUMS` from the same release. Compare the hash of the file you received with the line bearing its name.

| System | Calculate SHA-256 | Start |
| --- | --- | --- |
| Apple Silicon Mac | `shasum -a 256 MySkills-macOS.dmg` | Open the DMG. Drag `MySkills.app` to Applications, eject the disk image and open the app from Applications. |
| Windows x64, PowerShell | `Get-FileHash .\MySkills-Windows-x64.exe -Algorithm SHA256` | Run the EXE. If `VCRUNTIME140.dll` is missing, see the [runtime instructions](https://github.com/HankLei818/MySkills/releases/tag/v1.4.0). |
| Linux x64 | `sha256sum MySkills-Linux-x64.tar.gz` | Run `tar -xzf MySkills-Linux-x64.tar.gz` and then `./myskills`. |

Stop if the file differs. A matching digest checks the downloaded bytes. The macOS bundle uses an ad hoc signature and has no Apple notarization. The Windows executable lacks a publisher signature. If your OS blocks the download, check the provenance or [build the source](#build-from-source). Keep your device protections enabled.

The Linux download needs glibc 2.39 or newer, X11 or Wayland, working OpenGL, a desktop portal for file dialogs and a font such as Noto Sans CJK. See the [release](https://github.com/HankLei818/MySkills/releases/tag/v1.4.0) for exact build and test coverage.

Change the interface language on the welcome screen or under **Settings → Appearance → Language**.

## Choose your own sources

1. Choose **Review my sessions**, then select a client. Pick a time range based on when the files were last modified. Start with the last 30 days if you’re unsure.
2. Leave skill folders unchecked for session replay alone. Click **Confirm and scan**. Click a dashboard entry to open its turn. MySkills saves the session key and turn number so you can resume on your next visit.
3. For multiple clients, shared folders or an assistant, open **Settings**. You can also choose **Advanced setup** on the welcome screen. **Explore first** skips automatic scans.

You can pause, resume or cancel. Cancelling keeps the previous completed index. To change the time window or the list of folders, open **Settings → Sources & access**. If an enabled folder becomes unreadable, check its permissions before accepting a smaller scope.

## Replay a conversation

### How do I find last week’s session?

Press `⌘2` or `Ctrl+2`. Search by title, project, time, skill or model. Each result tells you which field matched. If a project has several similar conversations, check the time and the short ID. To search for a specific ID, include the `#`. Select **All sessions** to include conversations without skill events.

Click a title or **Show Q&A**. Highlighting a search result with the keyboard keeps the text private. Each related thread has its own turn numbers. Use Back after following a link to return to the same turn and scroll position.

Choose **Group routine checks** to collapse sessions that only contain scheduled checks. The summary shows how many had failures. Click it to find the first failure. Threads with human follow-ups stay in the list.

If the log changed, click **Reload** in the session header. It rereads that one session from the enabled source and keeps your reviews. If the file has moved or is no longer readable, check the source and run a scan.

### Which turn shows the retry?

Click the failure count at the top of the session. Read the question and final answer on that turn. Open **Turn details** to inspect each request and its outcome. The links lead to the first confirmed entry file read and the first confirmed skill load after the failure. A file read alone cannot confirm a load. **Context** shows the turns in between.

In **Turn details**, select a request to see what to check next. **Check installation** opens that client’s skill locations. **Check tools** takes you to the request and its result. If the log confirms a load and your review identifies a missed step or output requirement, **Edit a draft** starts from that request. You can defer the decision without changing your review.

Use **Skill overview** to follow one skill or **Timeline** to see several at once. If the agent reports that a test passed, check the test output before recording your verdict.

### Why are some turn numbers missing?

The app shows up to 12 turns per page. Long conversations with skill activity open on the turns that have records. Select **All turns** to include intervening questions. Click the turn number, type an original turn number and press Enter. The left and right arrows follow your current filter. Space starts or pauses playback.

For Codex, **Skip routine checks** keeps checks with skill activity in view. In browser-assisted conversations the replay shows your comments and follow-up request. It leaves out automatically supplied page state and attachment paths.

Before sharing your screen, use **Hide Q&A** and **Hide titles**. Review project names and skill names too.

## Troubleshooting

| What you see | What to check |
| --- | --- |
| A skill appears in the library but there are no sessions | Check the [log reader](#compatibility), access to the log folder and the modification date range. Clear the filters, choose **All sessions** and scan again. |
| A question or answer is missing | Select the conversation and click **Show Q&A**. Check that the original file is still readable. An interrupted turn may have no final answer. |
| The workspace looks empty after you move the app | Compare the [data locations](#data-and-recovery). A build inside a checkout can use a different folder from the app in Applications. |
| A blank window or missing characters | Check OpenGL support and the required system fonts. On Linux, include the display server and distribution in your report. |

### Does each scan read every conversation again?

MySkills rechecks the skill folders and reuses the index for unchanged logs. It reads new files, changed files and files that failed to parse last time. If an agent adds a single turn to a large log, MySkills reads that file from the beginning.

## Try the sample

Choose **Try the demo** on the welcome screen or in Help. At the failed request in turn 2, click **Skill loaded in turn 3** and compare the next two replies. The [walkthrough](demo.md) also covers the optional command-line check.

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
| Request failed | A request failed. Check later receipts for a file read or a confirmed load. |

**Pending** refers to your review of the result. Even after a successful load, you still need to check the work against your requirements. A missing event might reflect missing logs or an unsupported format. Historical records grouped by name may cover different packages. Today's fingerprint cannot establish which version was used in an old session.

### Can this client see the installed skill?

Open **Compare agents → Capabilities by Agent**. Choose a skill, then a client. **Installed at** shows the directory and the exact spelling of its entry file. **Loaded before** means a past session confirmed a load. A folder alone leaves visibility **Unknown**.

If you removed the directory, you can still search the skill name and open the last recorded call in **Call history**. If the logs are off or incomplete, check the source before drawing conclusions about usage.

### Are these two installations the same?

In **Cleanup**, open an identical-copy or version group and choose **Compare versions**. Pick the two locations above the report. If two links lead to one directory, they share one installation. Separate copies can have matching content.

The list includes scripts and executable permissions. A change to `scripts/cart.py` appears even if both `SKILL.md` files match. If a folder moved, a file exceeds the limit or the app can’t read the whole package, fix the source and scan again.

### Has this installation gone unused for 90 days?

Open **Cleanup** and check **Coverage details**. If the last scan covered 30 days, 60 days are missing. Widen the range in source settings and scan again. MySkills also checks when it first saw this installation and whether the logs were readable. Items with incomplete evidence have a separate list with no archive action.

### Which issue should I check first?

The four dashboard counts open separate lists. **Open failures** counts requests that still need review. **Broken links** counts locations. The last two lists group matching copies and same-name packages with different contents. A skill can appear in more than one list.

Search by project, client or skill. Choose **View turn** to check the original exchange. A matching name alone cannot tell you which copy the agent used. **Keep** puts an item aside. You can bring it back under **Kept**.

### Did a fix work?

If you repaired a broken link yourself, choose **Mark for recheck** in **Cleanup**. Select the original location if there are several. Moving a copy to recovery adds a pending check automatically.

Open **Rechecks** and select **Recheck location**. MySkills verifies that one path. A repaired link must lead to a readable package with the expected name in an enabled location. A missing entry counts as removed only when its parent directory still matches. If something else now occupies the path, inspect it and scan again. Canceling before the save leaves the previous result in place.

## Improve a skill

### Start from a failed turn

In **Session replay**, open the failed turn and check what happened. If the agent couldn’t load the skill, check the installation in **Skill library**. If a tool failed, verify the tool and its output. If a step was missing from an otherwise valid result, describe the expected result in a fictional or redacted example. Save edits in a separate draft.

### Check the draft

1. In **Experiments**, choose **Verify a change**. Add a **Fix case** for the failure and a **Regression case** for something that already works. Try “include the total” and “keep the column names on an empty table.” Renaming a case or repeating it won’t count twice. Use **Explore** for a single case.
2. Check **Compare agents**. Codex and Pi support text trials with tools disabled. FreeHand runs its usual workflow with its own tools and instructions. For a test that needs scripts, review the exported JSON plan, run it in an isolated environment and import the results.
3. Check the request count and set the **Batch limit**. Two cases, two versions and two repeats on one agent take eight requests. A limit of three leaves five for later. Cancel before sending to use none. If you stop a running batch, check the receipts before resuming.
4. In **Improvement tracking**, select the reports and the target agent. Open **View evidence** on a blocked pair. If the total is now correct but the empty table lost its headings, both versions scored one out of two. You can see which case regressed. Repeat missing or canceled runs. If the client didn’t return a model name, you can verify only the configuration you chose.

### Try it on one agent

A report never deploys a draft. In **Install & deploy**, install to an empty location or upgrade an unchanged, managed copy. Compare the files and executable permissions. Check the affected agents, the install path and the rollback location. If two agents share a folder, give the trial agent an independent copy first. If a file changes after preview, scan again. After an interruption, check **Changes & rollback** before retrying.

Return to **Improvement tracking**. A task counts if it started after the change and the trial agent confirmed loading that exact version. Reading a file alone doesn’t qualify. Follow-ups in the same task count once. Other agents and unknown versions appear separately.

With no verified results, the status stays pending. Keep the change, roll back or wait for more evidence. A decision saves the counts, report references and an optional note on this device. Later scans leave the decision intact.

## Review someone else’s results

On first launch you can select **Explore first**. In **Experiments**, choose **Offline review**. If you haven’t selected a skill, this view opens directly. Open an order to see its question and criteria, or choose **Try three sample cases** to compare all three. The updated checkout rule fixes free shipping at $50 (#1), drops a required fee at $49.99 (#2) and has no result for the discounted order (#3). In the full list, click a case number to compare its two sides. You can expand the question and criteria there too.

**Save sample package** writes a new JSON file. **Open case package** accepts `myskills.review/v1` files up to 1 MiB. Case numbers keep their original order. Missing results, duplicate positions and results outside the plan are flagged separately. The viewer won’t run a script, contact a model or add anything to your experiments.

### Share a comparison

Open a report in **Experiments**.

- **Preview public summary** for a quick decision. It shows counts, case numbers and issue codes. Prompts, answers, paths and notes stay out.
- **Choose case text** to send results someone else can check. Leave all boxes clear to share results alone. To discuss one case, open it, check the question, any rewrite and the criteria for private details, then tick that case.
- **Raw local JSON** is for troubleshooting. It can contain private records. An exported execution plan includes the full prompts and criteria, so send it only to a trusted tester.

Review the preview, then copy it or save it as a new file. Cancelling before either action writes nothing. Closing the preview leaves earlier copies intact. Each new export starts with no text selected.

For a code review, choose **Preview Markdown**. The first lines list cases that regressed, lack a comparable result or contain invalid records. Click a number in the preview to inspect both sides. Only the summary, result codes and case numbers go into the Markdown. Copy it or save a new `.md` file. Nothing is posted.

### Check a package in a terminal

```sh
./target/release/myskills --check-report review.json
./target/release/myskills --check-report - < review.json
```

Both commands print one JSON summary. Append `--markdown` for an English Markdown report with the same exit code. Use a **case package** as input. A public summary lacks the original pairs needed to repeat the check. The checker runs without an account or a workspace. Run it separately from scan and maintenance commands.

| Exit | Meaning |
|---|---|
| 0 | No new failures. Check `counts.bothFailed` for cases that failed on both sides. |
| 1 | A previously passing case regressed. Open the numbers in `regressions` in the desktop app. |
| 2 | Some comparisons are missing or inconclusive. Check `incomplete` and `issues`. |
| 3 | Check the command, file access or package format. |

The highest code wins. If #2 regressed and #3 is missing, the command returns 2 and lists both. It checks the recorded results without running the skill.

[Try both reports in an empty directory](../examples/review/README.md) to see how one changed result affects the exit code.

### Optional network features

Local replay is independent of these features. Model advice or experiments can transmit input to providers via your signed-in CLI and consume quota. Check the recipient and exact prompt before sending. FreeHand may access tools and keep its own history. Stopping a wait cannot recall an already sent request.

**Backup & sync** can use a separate GitHub or GitLab repository for selected skill packages. Git is required. Account management uses `gh` or `glab` when available. Review the branch, subfolder, visibility, included files and exclusions. Start with a private destination and test a restore into a draft before enabling any recurring backup option. Pull-only mode disables pushes. Conflict handling may leave work for manual review. The current sync, restore and community import paths expect 40-character Git object IDs. Use a SHA-1 format repository for these features.

A Git backup is distinct from a local workspace snapshot. Agent logs, session indexes and credentials do not belong in your skills repository. Scan selected files yourself. Sensitive data detection can miss content.

## Move to another device

On your current device, open **Backup & sync → Move to another device**. Select the items you need and choose **Review transfer**. This first check stays on your device.

- **Skills**. Choose a subset from the connection and preview the Git changes. Rechecking keeps that selection until you clear it or change the connection. Review any exclusions and the destination before confirming. Tags travel only if the connection allows them.
- **Reviews and experiments**. Use a private workspace snapshot. Selecting either category shows what the whole snapshot includes. It can contain paths, settings and other private records. Store it separately from the skills repository. Opening snapshot settings alone creates no files.

You can move workspace records without connecting a Git repository. If you only need skills, you can skip the snapshot.

### Check the new device

After selecting a skill in the retrieval preview, choose a client and **Check destination**. An occupied directory and a missing script can both appear for the same skill. Inspect both. File contents and execute permissions are checked separately. If the platform cannot compare permissions, the result stays unknown.

Retrieval creates a draft. Once the files match, the target is free and no script warnings remain, **Preview deployment here** opens a separate confirmation. Check the client name and path before installing.

### Keep changes from both devices

Suppose the repository has a newer shipping rule and your laptop has a fix to the checkout script. In the sync preview, choose **Review and merge file by file**. With a verified common base, MySkills preselects each one-sided change. If both copies changed the same file differently, choose one version for that file. Check the list of omissions before saving.

The result is a third, local draft. Both sources stay unchanged. If no common base can be verified, you can still inspect the differences. If either source changes or ten minutes pass, open a new preview.

### Resume after a restart

Open **Backup & sync → Migration progress**. Choose **Check local receipts** to read the latest state from this computer. If there are both completed and unfinished items, **Show incomplete only** narrows the list.

- **Draft ready** means the files are on this computer. Use **Resume destination check** to review a client and path before installing.
- **Deployed** identifies the client that received the draft. Use **Preview rollback** to inspect the exact copy. Confirming moves that copy to the recovery area if the installation still matches its receipt.
- **Recheck needed** means the files, permissions or directory identity could not be verified. Inspect the installation before continuing. Restarting never repeats an installation or a push.

After restoring a workspace snapshot, compare the review and experiment counts. Previous receipts are read-only. Select **Go to Read scope** to choose local folders before reading logs again. Reconnect Git separately if needed. Drafts retrieved before 1.4.0 lack a migration receipt and stay available in the library.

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

## Keyboard shortcuts

| On screen | What it does | Shortcut |
| --- | --- | --- |
| Dashboard | See recent sessions and activity. A session is grouped by latest activity. A skill event belongs to the day it occurred. | |
| Skill library | Find installed skills, compare copies and inspect installation locations. | `⌘1` or `Ctrl+1` |
| Session replay | Replay questions, skill records and answers. | `⌘2` or `Ctrl+2` |
| Compare agents | Compare evidence by client, model or project. | |
| Experiments | Review controlled text comparisons and imported test results. | |
| Search | Find skills or sessions. | `⌘K` or `Ctrl+K` |
| Settings | Review permissions, appearance, assistants, data and privacy. | `⌘,` or `Ctrl+,` |

In the library or replay, press `/` to focus the search field. Use `Alt+Left` and `Alt+Right` for back and forward.

On a Mac, the window buttons share a row with **Back** and **Forward**. To hide the sidebar, click the button in its top-right corner. To show it again, click the button to the left of **Back**. Choose **MySkills → About MySkills** to check your version.

Choose **View → Session replay** and press `⌘F` to search within the current filters. **File** lets you start a skill draft (`⌘N`) or rescan (`⌘R`). **Help → Keyboard shortcuts** shows the most common commands.

## Build from source

Use stable Rust with edition 2024 support, Cargo, Git and a system C/C++ toolchain. macOS needs Xcode Command Line Tools. Windows needs the MSVC build tools and Windows SDK for native builds. The first Cargo run normally fetches dependencies. Once cached, add `--offline` to use only local crates.

On Ubuntu, follow the packages in the [native build workflow](../.github/workflows/native.yml). Install Noto Sans CJK to render Chinese, Japanese and Korean text.

```sh
git clone https://github.com/HankLei818/MySkills.git
cd MySkills
git checkout v1.4.0
cargo test --release --locked
cargo build --release --locked
python3 scripts/demo.py --check
cargo run --release --locked
```

Windows users can run `py scripts/demo.py --check`. The executable is `target/release/myskills` or `target/release/myskills.exe`. On macOS, `bash scripts/package-macos.sh` packages a locally signed app in `dist/MySkills.app`. Add `--dmg` to also create `dist/MySkills-macOS.dmg` with a shortcut to Applications.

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
| `--scan`, `--status` | Refresh the configured index or read the last saved summary and exit. |
| `--events` | List indexed events. Narrow by `--days`, `--agent` or `--skill`. Keep exports private. |
| `--tasks`, `--health`, `--governance` | Inspect task outcomes, evidence coverage or cleanup and restore metrics. |
| `--capabilities --skill <name>` | Inspect the installed copies and past calls. Find each local `skillId` under `entryLocations`. |
| `--compare-packages <left-id> <right-id>` | Compare those two indexed copies. The JSON lists relative file names, sizes and permission changes. It omits file contents. |
| `--check-report <path or ->` | [Check an offline case package](#check-a-package-in-a-terminal) and print a JSON summary. Use `-` for standard input. |
| `--check-report <path or -> --markdown` | Print the summary and case results as Markdown. |
| `--evaluate FILE.json` | Compare local recommendation rankings on an independent case set. |
| `--diagnostics` | Read a limited diagnostic report. Review the file before sharing. |
| `--snapshot NEW_DIR --data DIR` | Create a workspace snapshot at an unused destination. |
| `--verify-snapshot DIR` | Validate a snapshot and rehearse the restore. |
| `--restore-snapshot DIR --data NEW_DIR` | Restore to an independent, previously unused location. |
| `--view NAME` | Open a screen such as `home`, `library`, `matrix`, `replay`, `tasks`, `compare`, `labs`, `backup`, `settings`, `privacy` or `snapshots`. |

[Report a problem with fictional data](https://github.com/HankLei818/MySkills/issues/new/choose) · [Report a security issue privately](../SECURITY.md) · [Contributing](../CONTRIBUTING.md)
