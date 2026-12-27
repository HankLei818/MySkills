# Roadmap

The [changelog](../CHANGELOG.md) covers what has shipped. These are open questions for the next releases. Dates depend on what we can reproduce and test.

## Can replay stay accurate as sessions grow?

MySkills reuses the index for unchanged files. When an agent adds a turn, the scanner still reads the changed file from the start. We want to read just the new records where it’s safe. An interrupted write, a truncated file or a replaced log should yield the same turns, usage totals and skill events as a fresh scan.

Client updates can also change what a log records. We need small, fictional examples of cancelled requests, missing responses and retries. Each example should identify the exact turn and what the reader can confirm.

## How can I tell whether a draft helps?

You can already [compare a draft with its original](guide.md#improve-a-skill). A reusable set of fictional tasks would let contributors repeat the comparison and check it against known outcomes. Cases with missing results should stay visible alongside the passes and failures.

## What happens on a second computer?

- Try a clean install on macOS, Windows, Linux X11 and Linux Wayland. Check file selection, keyboard navigation and long translated labels at different display scales. Keep a record of which desktops were tested.
- Move a sample skill between two machines. Check which copy is active, what happens if both copies changed, and how to restore the original. The built-in sync currently expects 40-character Git object IDs.

## Help choose what comes next

[Share a reproducible example](https://github.com/HankLei818/MySkills/issues/new/choose). Include the agent, app version, operating system and the result you expected. For a display issue, add the interface language and window size. Use fictional names and data.

## 中文路线图

接下来想解决几个常见问题。长会话新增一轮时，能否只读追加的记录，同时处理好文件被改写、截断或只写了一半的情况？用同一组虚构任务比较技能原版和草稿，换个人能否复现结论？换台电脑后，两边都改过的技能能不能安全取回？

桌面测试会继续覆盖文件选择、键盘操作、长文字和不同显示缩放。已发布内容见[版本记录](../CHANGELOG.md#中文更新)。
