# Replay a checkout bug

The fictional Paper Kite store offers free shipping on orders of $50 or more. One shopper paid $55 for a $50 order. The agent says it fixed the rule. See when the testing skill failed to load, when it loaded and what the agent said about the tests.

[Walk through the example in a browser](https://hanklei818.github.io/MySkills/#story) · [Watch the 36-second video](https://hanklei818.github.io/MySkills/#watch)

## Start the demo

Click **Try the demo** on the welcome screen or in Help. It opens the second turn in a temporary workspace with three fictional sessions. The app needs no agent, Python installation, account or permission to read your own logs. Click **Exit demo** to return to your workspace.

### Optional command-line demo

If you [installed MySkills](guide.md#install-and-verify), download [demo.py](https://github.com/HankLei818/MySkills/releases/download/v1.4.0/demo.py) and check it against [SHA256SUMS](https://github.com/HankLei818/MySkills/releases/download/v1.4.0/SHA256SUMS). The script needs Python 3.8 or newer. You can run the example without an agent, account or API key.

| System | From the folder containing `demo.py` |
| --- | --- |
| macOS | Drag the app from the DMG into Applications and eject the image. Run `python3 demo.py --binary /Applications/MySkills.app`. |
| Windows | Keep the script next to `MySkills-Windows-x64.exe`. Run `py demo.py`. |
| Linux | Extract the archive. Keep the script next to `myskills` and run `python3 demo.py`. |

If you have the source tree, run `cargo build --release --locked` and then `python3 scripts/demo.py` from the project root. Use `py` on Windows. To try the example in another language, append `--language` with `en`, `zh-CN`, `pt-BR`, `fr`, `ko` or `ja`.

## Find the missed boundary

1. The built-in demo starts at turn 2. If you ran the script, open **Fix free shipping at $50** or search for `#552b04`. Click **Show Q&A** if the conversation is hidden.

2. In turn 1 the agent spots the strict `>` comparison. In turn 2, **Request failed** appears next to `cart-tests`. The reply explains why the tests couldn’t run.
3. Click **Skill loaded in turn 3**. The log confirms the skill loaded. In turn 4, the agent reports that $49.99, $50 and $50.01 all passed. This is a fictional transcript. The demo doesn’t run the store’s code.
4. In **Skill overview**, compare `checkout-audit` and `cart-tests`. In **Timeline**, click an event to return to its turn.
5. Open **Guest checkout** in the demo. The script calls this session **Check guest checkout**. Its journal shows a request to read a skill file and no result for that request. MySkills labels the event **Inferred read**.

## Verify without a desktop

Append `--check` to your launch command. For example, after installing the Mac app, run `python3 demo.py --binary /Applications/MySkills.app --check`. From the source tree, run `python3 scripts/demo.py --check`.

The script runs the scanner, verifies **3 sessions and 7 events** and exits. It checks that `cart-tests` failed on turn 2 and loaded on turns 3 and 4. Omit `--check` to open the window.

To save only the app’s initial frame on a graphical desktop, use `--capture sample.ppm` with a new filename. The surrounding desktop stays out of the capture.

## Check the fix without running a model

Use the [three shipping cases](../examples/review/README.md) to review a proposed change to the same checkout rule. These separate, fictional reports show the original and revised outcomes. The session demo above shows what the client logged while it worked.

## What stays on your machine

The script writes three fictional logs and four skill copies to a temporary folder. It passes separate `--home` and `--data` paths to MySkills. Closing the demo normally removes that folder. A capture you requested stays where you saved it.

This is the full desktop application. To keep the walkthrough offline, stick to the sample sources and leave model requests and repository sync off. Opening MySkills directly uses your normal workspace.
