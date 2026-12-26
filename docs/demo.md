# Replay a checkout bug in a minute

A shopper at the fictional Paper Kite store qualified for free shipping. Why did a $50 order still cost $55? Follow four turns to find which skill failed, when it loaded again and what the final answer actually claims.

The app opens in English. Add `--language zh-CN`, `--language pt-BR`, `--language fr`, `--language ko` or `--language ja` to change both the interface and the checkout example for this run. The script generates an original fictional thread in the selected language. Switching languages inside the app leaves all conversation text untouched. It needs Python 3.8 or later and a MySkills executable. No agent installation, account, model key or Python package is required.

## Start the demo

From the root of the [source tree](../README.md), run these commands to build and launch.

```sh
cargo build --release --locked
python3 scripts/demo.py
```

If you already have a [release](https://github.com/HankLei818/MySkills/releases/latest), extract it first and skip the build. Use the matching command below from the source tree, adjusting the path to your copy. The script also works on its own if you download [demo.py](../scripts/demo.py) next to the executable and run `python3 demo.py`. On Windows, use `py -3` in place of `python3`.

| Platform | Example |
| --- | --- |
| macOS | `python3 scripts/demo.py --binary /Applications/MySkills.app` |
| Windows PowerShell | `py -3 scripts/demo.py --binary .\MySkills-Windows-x64.exe` |
| Linux | `python3 scripts/demo.py --binary ./myskills` |

## Find the missed boundary

1. In **Session replay**, click **Fix free shipping at $50**. If you see project names, click **Load titles** or pick the first Codex session, `#552b04`. **Show Q&A** reveals the conversation.
2. Read **Conversation**. The first reply identifies the strict `>` comparison. In turn 2, **Request failed** marks a failed `cart-tests` request. The reply says no tests ran.
3. Click **Recovered in turn 3**. The later receipt confirms `cart-tests` loaded. Only the final reply in turn 4 reports the outcomes for $49.99, $50 and $50.01. These are fictional claims in the transcript. The demo executes no checkout code.
4. Open **Skill overview** to compare `checkout-audit` and `cart-tests`. Use **Timeline** to return to a particular turn.
5. Select **Check guest checkout** under FreeHand. Its journal lacks a matching receipt, so **Inferred read** means an inferred read. Compare this with the confirmed load under Codex.

## Verify without a desktop

```sh
python3 scripts/demo.py --check
```

This runs the actual scanner and checks the event sequence without opening a window. Expect **3 sessions, 7 events**, a failure in turn 2 and a successful load in turn 3. The four-turn shipping session accounts for five of those events. Add the same `--binary` option if needed.

To capture just the app's initial frame on a graphical desktop, run `python3 scripts/demo.py --capture sample.ppm`. This uses the app's own framebuffer and requires a new output file. It does not capture the surrounding desktop.

## What stays on your machine

The script writes three fictional session logs and four skill copies under a fresh temporary home. It passes explicit `--home` and `--data` paths to MySkills. Closing the app normally removes the temporary home and index. An explicitly requested capture remains.

The demo uses the full application. Keep the sample sources selected and leave agent connections, analysis requests, file exports and repository sync untouched for an offline walkthrough. If you launch MySkills directly later, it uses its regular data location.
