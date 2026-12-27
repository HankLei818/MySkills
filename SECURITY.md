# Security and privacy

## Report a vulnerability privately

Use [GitHub’s private reporting form](https://github.com/HankLei818/MySkills/security/advisories/new) for problems involving permissions, path traversal, unexpected uploads, credentials, unsafe restores or data loss. Include the version, platform, a small invented example, the result you expected and the result you observed. Describe any data that could be affected by category only.

For ordinary bugs, use [a public issue](https://github.com/HankLei818/MySkills/issues/new/choose). Public reports and private advisories can both be read by other people. Never attach your home directory, original session logs, a database, a real skill package, a backup, a private repository URL, credentials or an unreviewed screenshot. Reproduce with [the sample shop](docs/demo.md) whenever possible.

The latest stable release is the maintenance target. This project has no guaranteed response time.

## What the application reads

- You choose the skill and session sources. A scan builds a local index containing paths, client and project information, timestamps, thread identifiers, model and usage records when available, and skill events. Some connectors and managed files may require additional OS permissions.
- Replay reads conversation titles and the requested page of dialogue from the original logs. A conversation can contain instructions, secrets or code. Treat it as untrusted content.
- Notes, drafts, review decisions, retained experiment responses, recovery files and snapshots can contain private material. The [data locations and migration guide](docs/guide.md#data-and-recovery) covers their storage. Deleting an index does not erase the original logs, copies or external backups.

## What can leave the machine

| Action | Boundary to check |
| --- | --- |
| Scan, browse, replay and review | These work offline. Synced or shared directories still follow the policies of the underlying file system. |
| Run an analysis, test a connection or start a real comparison | A configured local agent may use a remote model and consume quota. Inspect the preview, selected client, permissions, tools and input first. Regular FreeHand mode can retain tools and global instructions. |
| Import a community package or use Git sync | Inspect the remote, branch, files, exclusions and visibility. Start with a private destination. Scheduled backups can perform later transfers after you enable them. |
| Export, copy, share or record | Review the final file or clipboard contents, including paths, timestamps, project and model names, text in tooltips and terminal history. |

Automatic masking and file exclusions do not catch every sensitive value. Check the actual material before sending it. Inspect downloaded skills, instructions, symlinks and scripts before installing them. Restore into a draft first and compare the files with a trusted copy.

## Verify the release

Get the download for your platform and `SHA256SUMS` from the [same release](https://github.com/HankLei818/MySkills/releases/latest). The [install guide](docs/guide.md#install-and-verify) includes platform commands and signing limitations. If the file differs, stop. If you cannot verify its origin, build from a reviewed tag with the committed lockfile. Keep OS protections enabled.

## 中文提示

涉及权限绕过、误上传、敏感信息泄露、错误恢复或数据丢失，请使用[私密报告入口](https://github.com/HankLei818/MySkills/security/advisories/new)。仅提供版本、操作系统、虚构复现步骤和影响范围。请勿附真实问答、数据库、技能内容、备份、个人路径或密钥。

扫描和复盘可离线使用。模型分析、连接测试、真实实验、社区导入和 Git 同步可能联网。启用前核对内容、权限、额度和目标仓库。脱敏后仍需人工复查。详见[中文使用手册](docs/guide.zh-CN.md)。
