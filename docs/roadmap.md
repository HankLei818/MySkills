# Roadmap

[中文路线图](#中文路线图) · [Try the sample](demo.md) · [Changelog](../CHANGELOG.md)

A report is missing its summary page. Which skill did the agent use? Can a draft fix the omission without breaking an empty report? Could another maintainer check the result?

Starting from **1.0.5**, these 43 proposed releases lead to 11 milestones. Each row describes one change and a way to check it. Finish the earlier checks before testing a whole milestone. Start with 1.0.6 through 1.0.8. Revisit the order after each milestone. Work after 1.3.0 depends on pilot feedback. These are plans, with no fixed release dates.

- **Replay and diagnosis**　[1.0.8 Find the right turn](#108-find-the-right-turn) · [1.1.0 Check skill health](#110-check-skill-health)
- **Tests and sharing**　[1.2.0 Verify a fix](#120-verify-a-fix) · [1.3.0 Share a test report](#130-share-a-test-report)
- **Portability and reruns**　[1.4.0 Move to a second computer](#140-move-to-a-second-computer) · [1.5.0 Compare agents fairly](#150-compare-agents-fairly) · [1.6.0 Repeat a test independently](#160-repeat-a-test-independently)
- **Review pilots**　[1.7.0 Review results independently](#170-review-results-independently) · [1.8.0 Reconcile revisions](#180-reconcile-revisions) · [1.9.0 Reuse a regression set](#190-reuse-a-regression-set) · [2.0.0 Complete a shared review](#200-complete-a-shared-review)

### 1.0.8 Find the right turn

| Version | Problem | Planned change | Acceptance example |
| --- | --- | --- | --- |
| **1.0.6** | Why does an old success survive a log edit? | Recheck cached records, reread one session and link reads separately from loads. | All nine file changes match a rebuild once stable. Turn 3 links to the read and turn 4 to the load. |
| **1.0.7** | Can I try it before granting access? | Put the checkout demo on the welcome screen. Offer one-source setup and defer model configuration. | Offline with no permissions, see three sessions and seven events. Leave the demo and find none in personal history. |
| **1.0.8** | Which session did I mean? | Explain each match, group routine checks and jump to the question, skill events and reply. | Collapse 12 of 20 sessions. Keep eight visible, show two failures in the group and retain human follow-ups. |

**Milestone check**　Give five people 20 similar sessions. At least four should find the right turn and return to their original place within 60 seconds.

The [checkout demo](demo.md) in 1.0.5 uses Python and shows a confirmed load in turn 3. The 1.0.6 test changes that story. After the failure in turn 2, the agent reads `SKILL.md` in turn 3 and loads the skill in turn 4. Neither event establishes that the tests passed.

For the nine scan checks, append a late receipt, finish a partial line and truncate a log. Edit and replace a file, each with the timestamp changed and preserved. Edit just the middle of a long file, then test a replacement during a read. On macOS, an in-place edit and a file replacement both left a stale success when we preserved file size and modification time.

**Separate experiment.** Try looking up a report within a selected project. Test whether the log distinguishes creation, later writes, resends and mentions. Only offer this where the evidence supports it.

### 1.1.0 Check skill health

| Version | Problem | Planned change | Acceptance example |
| --- | --- | --- | --- |
| **1.0.9** | Why is an installed skill missing from replay? | Show installation, client visibility and recorded use separately for each agent. | With only a directory, visibility stays unknown. Removing it preserves historical events. |
| **1.0.10** | Are two copies actually the same? | List file differences and distinguish independent copies from links to one location. | Two links count as one copy. Changing just a script reveals the changed file. |
| **1.0.11** | Do we have 90 days of evidence? | List coverage by agent and explain gaps beside each inactivity suggestion. | Shorten coverage from 90 to 30 days. Withdraw the suggestion and show the gap. |
| **1.0.12** | Did my change resolve the warning? | Keep the original evidence and recheck the affected location after a change. | Repair a link. Mark it resolved only after rescanning. Cancelling leaves it pending. |
| **1.1.0** | What needs attention first? | Group warnings by affected agent and task. Offer the source turn, a remedy or a decision to keep the item. | Reach all four categories from Home. Resolve one and keep the other three visible. |

**Milestone check**　Seed a failed request, a broken link, duplicate copies and same-name variants. Repair the link and rescan. Trace the three remaining categories to their sources.

A warning should lead to the original event or file. A gap in log coverage never justifies automatic deletion.

### 1.2.0 Verify a fix

| Version | Problem | Planned change | Acceptance example |
| --- | --- | --- | --- |
| **1.1.1** | Should I edit the instructions? | Route each case to an installation check, draft edit or tool test based on the evidence. | A load failure leads to installation checks. A file read alone cannot establish an instruction error. |
| **1.1.2** | Could this fix break another task? | Label the target and a separate previously passing case while planning. Flag missing or duplicate cases immediately. | Repeating one test leaves the guard missing. Adding the distinct empty-table case clears the warning. |
| **1.1.3** | How many requests will this take? | At planning time, break down the total by case, version and repeat. Separate this batch from the remainder. | Two cases, two versions and two repeats on one agent total eight. Budget three and leave five. Cancel before sending and send zero. |
| **1.1.4** | What got worse behind an unchanged score? | Link a blocked trial directly to the affected cases, the evidence from both versions and the reason it failed. | One fix, one regression and one missing result stay separate. Verification remains blocked. |
| **1.1.5** | Which installation will change? | Flag shared folders, affected agents and rollback locations together. Check the installed files after a trial. | Trial on A and leave B unchanged. A shared directory blocks a single-agent upgrade until isolated. |
| **1.2.0** | Keep the trial or roll back? | Connect the original failure, comparison, trial version and later tasks in one decision record. | After restart, count only new tasks tied to the trial version. Restore the old files and retain the report. |

**Milestone check**　Restore the missing total without losing column labels on an empty table. Trial on one agent, restart and roll back without changing the other agent.

Use the existing [draft comparison](guide.md#improve-a-skill). A text comparison tests the answer. To check actual tool use, collect a separate execution result.

### 1.3.0 Share a test report

| Version | Problem | Planned change | Acceptance example |
| --- | --- | --- | --- |
| **1.2.1** | How can someone read my test? | Define a versioned fictional pack with cases, rules, paired results and gaps. | Import three cases in order with stable IDs. Reject an unknown format without altering the project. |
| **1.2.2** | What leaves my machine? | Preview the case pack separately from a public summary that includes only approved fields. | Seed paths, email and raw text. None appears in the public summary. Cancelling creates no file. |
| **1.2.3** | Can a script check the report? | Add an offline report checker with distinct statuses for pass, regression, incomplete data and invalid format. | Two clean workspaces agree. Four test inputs yield four distinct statuses and no network calls. |
| **1.2.4** | What should a reviewer check before merging? | Generate a Markdown preview from the checked results with references to approved case IDs. | The desktop, CLI and summary agree on regressed IDs and missing counts for the same pack. |
| **1.3.0** | Can another project adopt this? | Ship a clean repository example and a checking guide. Pilot a read-only Actions example only after demand is confirmed. | A new repository detects a seeded regression, then passes on corrected records without a model key. |

**Milestone check**　A second maintainer must be able to identify the same regression in a clean workspace with no personal logs or model calls. Review every outgoing field first.

Offer a GitHub Actions example only if at least two of three pilot projects reproduce the same calculation and want a pull request check. Otherwise keep the offline checker and example.

### 1.4.0 Move to a second computer

| Version | Problem | Planned change | Acceptance example |
| --- | --- | --- | --- |
| **1.3.1** | What should move with me? | Make separate checklists for a Git skill backup and a private workspace snapshot. | Select a skill, reviews and experiments. Git gets the skill and approved labels only. Private records stay in the snapshot. |
| **1.3.2** | Will the move overwrite my installation? | Check each destination for occupied names, missing scripts and permission differences. | An occupied folder and a missing script produce separate warnings. A draft stays inactive. |
| **1.3.3** | What if both copies changed? | Compare files with a common revision and build a separate draft from selected files. | Keep A’s rule edit and B’s script edit. Require a choice for competing edits to one file. Preserve both originals. |
| **1.4.0** | Did the move finish? | Track retrieval, installation and restore separately. Resume only unfinished work. | On two computers, deploy to B alone. Restart without redeploying. Reverting B leaves A untouched. |

**Milestone check**　Edit a skill independently on two computers. Check, trial and revert one copy on the new computer. Keep the first computer, other targets and private data intact.

### 1.5.0 Compare agents fairly

| Version | Problem | Planned change | Acceptance example |
| --- | --- | --- | --- |
| **1.4.1** | Were these sessions on the same version? | Group historical use by source and version, separating mixed and unknown sessions. | One old, one new, one mixed and one unknown session total four. Current installations never fill history. |
| **1.4.2** | Are both agents testing the same thing? | Compare tasks, criteria, versions, models and tool permissions before running. | Change only B’s permissions. Identify the field before a model call. Label different models explicitly. |
| **1.4.3** | Why did only one pair count? | Show both agents’ results and the exclusion reason beside each task, linked to the run. | Of three pairs, one is missing and one has changed inputs. Count only one and explain both exclusions. |
| **1.5.0** | Did retesting change the conclusion? | Start a retest from an exclusion and compare the two reports and their coverage. | Keep the original 1/3 and the isolated 1/1 separate. Only a new full run may report 2/3. |

**Milestone check**　Compare three tasks on two agents. Explain the two exclusions, correct one condition and run all three again. Preserve both reports.

### 1.6.0 Repeat a test independently

| Version | Problem | Planned change | Acceptance example |
| --- | --- | --- | --- |
| **1.5.1** | What is missing on my machine? | Map the required skill version, fictional inputs and tools to local resources. | Omit a script and see it named as missing. Opening the pack never installs, executes or connects. |
| **1.5.2** | How do I repeat a test myself? | Create a separate plan from approved material and preview text or external tool execution. | B gets a new run ID for the same case. A’s results stay read-only. A text run makes no tool claim. |
| **1.5.3** | Can receipts from different machines get mixed up? | Reconcile late, duplicate and missing receipts by source, run, case and side. | After an interruption on A, reject a matching number from B. A late receipt from A fills only its own side. |
| **1.6.0** | Does the new run agree? | Compare the original with new receipts, separating matching, differing, incompatible and unknown results. | Classify a match, an opposite result and an environment change separately. Link each to its new record. |

**Milestone check**　A second maintainer runs reviewed cases in a separate environment and locates the new receipts. Distinguish calculation checks, simulations and independent runs.

**Three different claims.** A report can be recalculated from recorded outcomes. Comparing agents requires matching conditions. An independent rerun needs fresh evidence from a separate execution.

### 1.7.0 Review results independently

| Version | Problem | Planned change | Acceptance example |
| --- | --- | --- | --- |
| **1.6.1** | Can someone review just these cases? | Create a read-only review copy with selected cases, criteria and approved evidence. Omit the verdict entirely. | Inspect the exported file. No original verdict, unselected cases or private answers are present. The source stays intact. |
| **1.6.2** | What if the evidence is inconclusive? | Allow pass, fail or insufficient evidence. Resume a draft without seeing the author’s decision. | Judge two of three and reopen. One remains unreviewed, distinct from insufficient evidence. |
| **1.7.0** | Which case did we disagree on? | Match returned decisions to the pack revision, case and run. Show both opinions alongside the original. | With one disagreement in three, show two agreements and one open issue. Reimporting still gives three. |

**Milestone check**　Two reviewers work independently, then compare. Locate one disagreement out of three without changing the original report or either decision.

### 1.8.0 Reconcile revisions

| Version | Problem | Planned change | Acceptance example |
| --- | --- | --- | --- |
| **1.7.1** | Which decisions need another look? | Diff tasks, rules and evidence across revisions. Queue only affected cases for review. | Change the rule for case two of three. One needs review. Previous judgments stay with their revision. |
| **1.7.2** | What if both people edited offline? | Merge unrelated notes and preserve competing edits for a person to resolve. | Import A’s and B’s edits in either order. Keep both alternatives, even after a repeated import. |
| **1.8.0** | Did we resolve the disagreement? | Record a decision, rationale and follow-up for each disputed case. Keep requests for evidence open. | Resolve one of two and restart. One remains open. After new evidence, both rounds remain accessible. |

**Milestone check**　After two revisions, one offline conflict and a restart, trace each comment to its version and see how the difference was resolved.

### 1.9.0 Reuse a regression set

| Version | Problem | Planned change | Acceptance example |
| --- | --- | --- | --- |
| **1.8.1** | Must I select the cases again? | Save a versioned set of approved tasks and rules. Copy only the cases and conditions into each plan. | Reuse four tests. The new plan has four tasks and zero prior outcomes. Editing it leaves the old set alone. |
| **1.8.2** | Did a fixed bug come back? | Track each case across runs. Separate regressions from recurrences and flag changes to cases or rules. | With two runs at 3/4, move the failure from A to B. Call B a recurrence only with a recorded fail, pass, fail history. |
| **1.9.0** | What still blocks this candidate? | Summarize required cases, unresolved disagreements and missing results in a reviewable release decision. | A regression, missing required result or open dispute blocks approval. Clear all three before recording a new decision. |

**Milestone check**　Check two candidates against reviewed cases. Spot a recurring failure, explain changes to the sample and deliver conclusions another person can check.

### 2.0.0 Complete a shared review

| Version | Problem | Planned change | Acceptance example |
| --- | --- | --- | --- |
| **1.9.1** | Can I safely open an older workspace? | Rehearse migration on a copy and check reports, cases, reviews, permissions and recovery. | Test copies from 1.0.5 and 1.9.0. Originals stay intact, old reports open and permissions never expand. |
| **1.9.2** | Can another person pick up after an interruption? | Show material revisions, completed steps, open evidence requests and the next action for each person. | Hand off from A to B. Restart offline at the same pending case. Reimport without rerunning or double counting. |
| **2.0.0** | Can we trace a release decision back to the original issue? | Connect local evidence, reviewed cases, two review rounds, the decision and rollback record. | Two teams each complete two rounds, trace a regression and verify rollback. Solo replay still works offline. |

**Milestone check**　Two independent teams each complete two rounds from a real issue to redacted tests, independent reruns, review, revision and rollback. Keep solo use offline and cloud services off.

Expand beyond 1.9 only if the pilot succeeds. Consider a hosted service separately if both teams repeatedly encounter the same obstacle during file exchange.

### Checks for every release

- **Long sessions.** Measure time to open the list, read the first turn and refresh the index separately. Only try parsing appended records if it helps in practice. After a partial write, truncation or replacement, turns, usage and events must still match a fresh scan.
- **Desktop releases.** Record [hands-on checks](release-checks.md) on macOS, Windows, Linux X11 and Wayland separately from builds. Cover installation, file selection, keyboard navigation, display scaling and long labels.
- **Moving between machines.** Edit a fictional skill on both computers. Check that an outdated preview cannot overwrite either copy and that restoring history creates a separate draft. Built-in Git sync currently expects 40-character object IDs.

[Share a small example](https://github.com/HankLei818/MySkills/issues/new/choose) with the app version, agent, OS, expected turn and actual result. Use fictional names and data. Please keep personal logs and skill files private.

## 中文路线图

[使用手册](guide.zh-CN.md) · [会话复盘](replay.md) · [版本记录](../CHANGELOG.md#mac-顶栏和隐私设置)

一份报告漏了汇总页。当时加载了哪份技能？修改后能补齐总计、保住空表的列名吗？另一位维护者能独立核对这个结论吗？

从 **1.0.5** 出发，共规划 43 个候选版本，分 11 个里程碑。每行写明一版要解决的问题、计划交付的功能和验收示例。每个阶段还要把前面几版连起来验收一次。先做 1.0.6 到 1.0.8，每到一个里程碑再复排。1.3.0 之后的方向取决于试用反馈，版本号表示建议顺序，发布日期未定。

- **复盘与诊断**　[1.0.8 找回会话](#108-找回会话) · [1.1.0 技能健康检查](#110-技能健康检查)
- **修改与分享**　[1.2.0 验证一次修改](#120-验证一次修改) · [1.3.0 共享测试报告](#130-共享测试报告)
- **换机与验证**　[1.4.0 换机与恢复](#140-换机与恢复) · [1.5.0 跨 Agent 对比](#150-跨-agent-对比) · [1.6.0 独立重跑](#160-独立重跑)
- **协作试点**　[1.7.0 双人独立复核](#170-双人独立复核) · [1.8.0 修订与复审](#180-修订与复审) · [1.9.0 重复使用回归用例](#190-重复使用回归用例) · [2.0.0 完整的协作复盘](#200-完整的协作复盘)

### 1.0.8 找回会话

| 版本 | 用户问题 | 计划功能 | 验收示例 |
| --- | --- | --- | --- |
| **1.0.6** | 日志改了，为何还是成功？ | 核对缓存，支持单场重读。分别链接到入口读取和明确加载。 | 9 种变化后重扫与重建一致。第 3 轮读取、第 4 轮加载分别可点。 |
| **1.0.7** | 能先试再选个人数据吗？ | 内置商店示例。工作台可接入一个来源，按需配置模型。 | 断网且不授权时可看 3 场、7 条事件。退出后个人列表中无示例。 |
| **1.0.8** | 哪一场才是我要找的？ | 显示命中原因，折叠纯巡检，跳到原始问答并保留返回位置。 | 20 场折叠 12 场后仍见 8 场和 2 场失败提示。人工追问不隐藏。 |

**里程碑验收**　在 20 场相似会话里，5 人中至少 4 人能在 60 秒内选对会话、指出目标轮次并返回原位。

1.0.5 的[商店示例](guide.zh-CN.md#不读取个人目录能先试一次吗)需要 Python，第 3 轮已加载成功。1.0.6 另做一组对照。第 2 轮失败，第 3 轮只读取 `SKILL.md`，第 4 轮才加载。测试是否通过，仍要看测试输出。

九种日志变化包括回执迟到、半行补齐、截断、原位改写和文件替换各自保留或更新修改时间、长文件只改中段、读取时替换。在 macOS 上，两种同长度且保留修改时间的情况重现了旧成功记录残留。

**文件名查找单独试验。** 只在用户选定的项目内查。先核实日志能否区分创建、后续写入、重发和回答里的提及。缺少创建回执时只标出最早能确认的记录。

### 1.1.0 技能健康检查

| 版本 | 用户问题 | 计划功能 | 验收示例 |
| --- | --- | --- | --- |
| **1.0.9** | 装了技能，为什么没见它用？ | 逐端并列安装位置、客户端可见性证据和历史调用。 | 目录存在但无客户端记录时，可见性标未知。移除目录后历史仍在。 |
| **1.0.10** | 同名的两个技能一样吗？ | 列出包内差异，标出副本、不同版本和指向同一位置的链接。 | 两个链接指向同一目录只算一份。只改脚本也能定位到差异。 |
| **1.0.11** | 真有 90 天没用吗？ | 每条闲置建议列出各端覆盖期、缺失时段和补查入口。 | 将覆盖期从 90 天缩至 30 天，撤下闲置建议并指出缺少的时段。 |
| **1.0.12** | 处理后怎么知道修好了？ | 建议保留原位置和证据，处理后可重扫该位置并核对前后状态。 | 修好断链后先显示待复查。重扫后才标已解决，取消时状态不变。 |
| **1.1.0** | 我该先处理哪一项？ | 工作台按受影响的 Agent 和任务整理建议，可查看原轮次、处理或保留。 | 放入 4 类问题，均可从首页找到。只处理其中 1 类，其余 3 类保留。 |

**里程碑验收**　在一个工作区同时造出请求失败、断链、同内容副本和同名异版。修好断链并重扫，仍能追溯另外三类。

每条建议都要能回到原事件或文件。日志覆盖不足时说明缺口，不自动清理。

### 1.2.0 验证一次修改

| 版本 | 用户问题 | 计划功能 | 验收示例 |
| --- | --- | --- | --- |
| **1.1.1** | 失败后要改指令吗？ | 按证据给出检查安装、修改草稿或验证工具三个入口。 | 加载失败先查安装。读到文件但没有执行结果时，不判定指令有错。 |
| **1.1.2** | 修了一个问题，会改坏别的吗？ | 建计划时分列修复题和原本通过的保护题，当场提示重复或缺项。 | 重复同一题两次仍提示缺题。添加独立的空表用例后才满足要求。 |
| **1.1.3** | 这个计划总共要发几次请求？ | 建计划时按题目、版本、重复次数拆分总量，区分本批和剩余请求。 | 单端 2 题 × 2 版 × 2 次共 8 次。限 3 次则余 5 次，发送前取消为 0。 |
| **1.1.4** | 总分没变，哪道题退步了？ | 从改进记录直接定位阻止试用的题，查看两侧证据和未通过的原因。 | 一题修好、一题退步、一题缺测时分别列出，不能标为已验证。 |
| **1.1.5** | 能只在一端试用吗？ | 在确认页标出共用目录、受影响的 Agent 和回退位置。试用后核对文件。 | 只选 A，B 不变。两端共用目录时先提示隔离，不能按单端直接升级。 |
| **1.2.0** | 试用后该保留还是回退？ | 把原始问题、对照报告、试用版本和后续任务放进一份决定记录。 | 重启后只纳入版本明确的新任务。回退恢复原文件，原报告仍可查。 |

**里程碑验收**　总计漏算的题必须修好，空表的列名也要保住。只试一个 Agent，重启后仍能回退，另一端不受影响。

沿用[原版与草稿对照](skill-lifecycle.md#从草稿到升级)。文本对照只能验证回答。要判断是否执行了工具，须另查真实执行结果。

### 1.3.0 共享测试报告

| 版本 | 用户问题 | 计划功能 | 验收示例 |
| --- | --- | --- | --- |
| **1.2.1** | 别人怎么读懂我的测试？ | 提供带格式版本的虚构用例包，列明题目、规则、两侧结果和缺项。 | 导入 3 题后顺序和编号不变。未知格式明确拒绝，原项目零改动。 |
| **1.2.2** | 分享时会带出什么？ | 分开预览用例包和公开摘要。摘要只含允许字段，复制前可取消。 | 在样例里放入路径、邮箱、原文，公开摘要均不含这些内容。取消无文件。 |
| **1.2.3** | 能在命令行核对结果吗？ | 新增离线报告校验，区分通过、退步、记录不全和格式错误。 | 两份空工作区计数一致。四种输入返回四种状态，网络请求为 0。 |
| **1.2.4** | 合并代码前要看哪几题？ | 从校验结果生成可预览的 Markdown 摘要，按编号回到对应测试。 | 同一包用桌面、命令行和摘要核对，退步题编号、缺测数完全一致。 |
| **1.3.0** | 其他项目能直接采用吗？ | 提供干净仓库示例和校验指南。满足试用条件再提供只读 Actions 示例。 | 新仓库能检出示例中的退步，换用修复后记录再校验通过。无需模型密钥。 |

**里程碑验收**　让另一位维护者在空工作区复算，指出同一道退步题。全程不读个人日志、不调用模型，分享前可检查每个字段。

先请 3 个项目试用。至少 2 个能复算出同一结论且希望在 PR 里检查，再提供 GitHub Actions 示例。否则先保留本地校验和示例仓库。

### 1.4.0 换机与恢复

| 版本 | 用户问题 | 计划功能 | 验收示例 |
| --- | --- | --- | --- |
| **1.3.1** | 换电脑要带走哪些东西？ | 按选择分列 Git 技能包和私有工作区快照，预览各自的内容与缺项。 | 同时选技能、复核和实验。Git 只带技能和获准标签，个人记录只进快照。 |
| **1.3.2** | 新电脑会覆盖旧安装吗？ | 按目标列出同名占位、缺失脚本和平台权限差异，先核对再部署。 | 新机已有同名目录且包里缺脚本，分别提示两项。草稿不显示为已启用。 |
| **1.3.3** | 两台电脑都改过，保留哪份？ | 按共同版本逐文件对照，选取两边所需文件生成第三份草稿。 | A 改规则、B 改脚本可同时保留。同一文件双改须手选，双方原件不动。 |
| **1.4.0** | 换机做到哪一步了？ | 逐项核对取回、部署和恢复结果，重启后只继续未完成的步骤。 | 用两台实机只部署到 B。重启不重复部署，B 回退后 A 内容不变。 |

**里程碑验收**　用两台电脑各改一次同名技能。在新机核对并试用其中一份，再回退。旧机、未选目标和私人记录都保持原样。

### 1.5.0 跨 Agent 对比

| 版本 | 用户问题 | 计划功能 | 验收示例 |
| --- | --- | --- | --- |
| **1.4.1** | 同名技能用的是同一版吗？ | 按当时的来源和版本分组，混用与缺少版本的会话单列。 | 旧版、新版、混用、未知各 1 场，总数仍为 4。当前安装不补写历史。 |
| **1.4.2** | 两端运行条件一致吗？ | 运行前并排检查题目、规则、版本、模型和工具权限，指出差异字段。 | 只改 B 的工具权限，启动前能定位字段且未请求模型。不同模型要标明。 |
| **1.4.3** | 为什么三组只算一组？ | 逐题展开两端结果与排除理由，可以跳到具体执行并返回。 | 3 组中 1 组缺测、1 组输入变过，只纳入 1 组。两条排除理由均可追溯。 |
| **1.5.0** | 补测之后能改原结论吗？ | 从排除项新建复测，对照两份报告的条件、题数和可比范围。 | 原 1/3，单题补测单列 1/1。完整重跑得到 2/3 后，旧报告仍是 1/3。 |

**里程碑验收**　给两个 Agent 三组相同任务。能解释哪两组不能比，修正其中一组后完整重跑，旧报告与新报告各自保留。

### 1.6.0 独立重跑

| 版本 | 用户问题 | 计划功能 | 验收示例 |
| --- | --- | --- | --- |
| **1.5.1** | 别人给的测试还缺什么？ | 把用例需要的技能版本、虚构输入和工具逐项映射到本机资源。 | 缺一个脚本时指出缺项。只打开用例包不会安装技能、执行脚本或联网。 |
| **1.5.2** | 怎样独立验证一次结果？ | 从批准过的材料新建隔离计划，选择文本或外部工具实验并预览范围。 | 同一用例在 B 上获得新运行编号，A 的原结果只读。文本实验无工具结论。 |
| **1.5.3** | 两台机器的回执会串在一起吗？ | 按来源、运行、题号和执行侧对账。把迟到、重复和未收到的回执分开。 | A 中断后，B 的同号回执不能填入 A。A 迟到的回执只补对应一侧。 |
| **1.6.0** | 再跑一遍，结论一致吗？ | 对照原报告和新运行，把一致、不同、条件不符和无法判断逐项列出。 | 三题中一题一致、一题结果相反、一题环境变化，分别归类并可查新回执。 |

**里程碑验收**　第二位维护者用获准的材料在新环境独立运行，找到可核对的新回执。复算、模拟与真实执行三种结果分别展示。

**判断依据不同。** 复算只核对旧记录，跨端对比要先匹配条件，独立重跑必须有另一次执行留下的新证据。

### 1.7.0 双人独立复核

| 版本 | 用户问题 | 计划功能 | 验收示例 |
| --- | --- | --- | --- |
| **1.6.1** | 能把题交给别人独立看吗？ | 生成只读盲审副本，只带批准的题目、规则和必要证据，不带原判。 | 检查副本文件，原判、未选题目、私人回答均不存在。原报告保持不变。 |
| **1.6.2** | 证据不足也必须选通过吗？ | 逐题选择通过、未通过或证据不足。可暂存和续审，始终不带作者判断。 | 3 题只判 2 题，重开后仍有 1 题未审，未审与证据不足分开计。 |
| **1.7.0** | 两人究竟在哪一题意见不同？ | 按包版本、题号和执行轮次导回意见，并列双方判断，保留原判。 | 3 题有 1 处分歧时显示 2 一致、1 待讨论。重复导入仍为 3 题。 |

**里程碑验收**　两人先各自判断再对照。三题中意见不同的一题能准确定位，原报告和双方各自的判断均保留。

### 1.8.0 修订与复审

| 版本 | 用户问题 | 计划功能 | 验收示例 |
| --- | --- | --- | --- |
| **1.7.1** | 只改一道题，哪些要重审？ | 比较两版任务、验收规则和证据，只把受影响题目列入复审。 | 3 题只改第 2 题规则，待复审为 1。旧结论仍归原版，不算本次新结果。 |
| **1.7.2** | 双方离线改了同一条意见怎么办？ | 合并互不冲突的批注。同题冲突保留两个版本，交给人选择。 | A、B 各改同一条，导入顺序互换仍保留两份。重导后不增加第三份。 |
| **1.8.0** | 分歧到底解决了吗？ | 为每个分歧记录决定、依据和后续动作，保留待补证和已解决两类。 | 两处分歧解决一处后重启，仍显示 1 个未决。补证后可回看两轮判断。 |

**里程碑验收**　同一批题经历两轮修改、一次离线冲突和一次重启后，能解释每条意见针对哪个版本、最终如何处理。

### 1.9.0 重复使用回归用例

| 版本 | 用户问题 | 计划功能 | 验收示例 |
| --- | --- | --- | --- |
| **1.8.1** | 下个版本还要重新选题吗？ | 把已审阅的用例和规则保存为版本化测试集，复用时只带题目与条件。 | 复用 4 题，新计划有 4 题、0 份旧结果。增删新题不影响旧测试集。 |
| **1.8.2** | 总通过率一样，老问题又来了吗？ | 按题追溯多轮结果，区分新退步和旧问题复发，另列增删题与规则变化。 | 两轮均通过 3/4，失败从甲换成乙。只有乙曾失败、通过、又失败才算复发。 |
| **1.9.0** | 这个候选版还有什么风险？ | 汇总必测题、未决分歧和缺测项，生成可追溯的发布建议，供维护者确认。 | 必测题退步、缺测或未决时说明阻断原因。修复、补测并复核通过才可确认。 |

**里程碑验收**　用同一批获准题目连续检查两个候选版本。能发现旧问题重现、解释样本范围变化，并交付一份能独立核对的结论。

### 2.0.0 完整的协作复盘

| 版本 | 用户问题 | 计划功能 | 验收示例 |
| --- | --- | --- | --- |
| **1.9.1** | 旧工作区升级后还能用吗？ | 提供升级预检和副本演练，核对旧报告、用例、复核、权限及恢复方式。 | 分别用 1.0.5 与 1.9.0 副本升级。原件不变，旧报告可读，授权不扩大。 |
| **1.9.2** | 别人接手，能从中断处继续吗？ | 交接页按角色列明材料版本、已完成的步骤、待补证项和下一步。 | A 交给 B 后断网重启，B 回到同一待审题。重复交接不重跑、不重复计数。 |
| **2.0.0** | 从一次出错到决定发版，能复查全程吗？ | 把原始问题、脱敏测试、两轮复核、发布决定和回退依据串起来。 | 两支团队各做 2 轮，均能追溯一次退步和回退。单人离线复盘仍可用。 |

**里程碑验收**　两支独立团队各完成两轮，从真实问题到脱敏用例、独立重跑、复核、修订和回退。保留个人离线模式，默认不启用云服务。

试点没有通过就继续完善 1.9 系列。只有两支团队在文件交换中反复遇到同一障碍，才单独评估共享服务。

### 每版持续检查

- **长会话**分别测列表可用、首轮问答显示和刷新耗时。发现明显瓶颈后，再考虑只解析新增记录。半行写入、截断和替换后，轮次、用量和事件都要与重建结果一致。
- **桌面体验**按[发布检查](release-checks.md#中文验收说明)区分构建和实机结果，覆盖 macOS、Windows、Linux X11 和 Wayland，检查安装、文件选择、键盘操作、缩放与长文案。
- **跨机恢复**用两台电脑分别修改同一份虚构技能，确认旧预览无法覆盖任一份，历史版本取回后生成独立草稿。内置 Git 同步目前要求 40 位对象 ID。

欢迎用虚构示例[反馈问题](https://github.com/HankLei818/MySkills/issues/new/choose)，注明应用版本、Agent、系统、预期轮次和实际结果。请勿上传个人日志或技能原文。
