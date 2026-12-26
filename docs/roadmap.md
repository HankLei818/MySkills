# Roadmap

MySkills starts with a specific question. **What does the local record show about a skill in this conversation?** v1.0.3 is the first public source snapshot. These are priorities for future work, with no promised delivery dates.

| Priority | Why it matters | What would demonstrate progress |
| --- | --- | --- |
| Language coverage | Localized labels, operating system dialogs and client diagnostics can vary in length and terminology. | Improve keyboard access and layout with reports from native speakers across all six languages. Keep session content and user-defined names unchanged. |
| Platform validation | A successful build cannot establish that a file picker or font works on a particular desktop. | Publish reproducible clean-install results for Windows x64, macOS arm64 and Linux X11 and Wayland, including failures and signing status. |
| Better log coverage | Some clients omit a receipt or change their log format. | Add small synthetic examples with expected events, missing receipts, retries and cancellation. Show incomplete coverage explicitly. |
| Safer portability | Moving a skill can change its path and deployment history. | Round-trip a sample across two machines. Check conflict handling, recovery and Git object format compatibility. |
| Quality comparisons | A skill can load and still fail a task. | Compare baseline and draft on a frozen set of redacted cases. Show unknown results and independent verdicts alongside timing. |

## Help choose what comes next

[Describe a workflow](https://github.com/HankLei818/MySkills/issues/new/choose), including your operating system, agent version and the decision you wanted to make. For reader bugs, use a fictional fixture. Please omit private logs, real skill bodies and personal paths.

## 中文路线图

优先根据母语使用者的反馈打磨六种界面的用词、键盘操作和小窗口布局，补充跨平台桌面验收。在日志适配上，优先补充缺回执、重试和取消等易误判的合成案例。迁移与评测分别以跨设备复现、冻结用例和独立验收作为检验依据。以上是候选方向，尚无承诺日期。

[Current release](../CHANGELOG.md) · [How to contribute](../CONTRIBUTING.md)
