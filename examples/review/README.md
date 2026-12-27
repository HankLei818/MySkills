# Review a skill change in another project

[简体中文](README.zh-CN.md)

A checkout rule offers free shipping on orders of $50 or more. The draft fixes the $50 boundary but also waives the fee on a $49.99 order. These files capture the results for three fictional orders. No skill installation, model key or session log is needed.

## Try it

Copy [regression.json](regression.json) and [fixed.json](fixed.json) into an empty directory. Use a [downloaded executable](../../README.md#install) or a local release build. Run each command separately so the first nonzero exit does not stop the example.

```sh
myskills --check-report regression.json --markdown
myskills --check-report fixed.json --markdown
```

Replace `myskills` with the path to the executable. On macOS, the installed binary is `/Applications/MySkills.app/Contents/MacOS/MySkills`. On Windows the executable is a GUI app. To see both the output and exit code, redirect the output to a new file in PowerShell.

```powershell
$p = Start-Process -FilePath .\MySkills-Windows-x64.exe -ArgumentList '--check-report','regression.json','--markdown' -NoNewWindow -Wait -PassThru -RedirectStandardOutput review.md
Get-Content review.md
$p.ExitCode
```

| Case | Baseline | First draft | Fixed draft |
|---|---|---|---|
| #1 · $50 order | Fail | Pass | Pass |
| #2 · $49.99 order | Pass | Fail | Pass |
| #3 · $55 order with a $10 coupon | Pass | Pass | Pass |

The first command returns `1` and names `#2`. The second returns `0`. The input files differ in one outcome. Both runs retain the fix for the $50 order.

On first launch, choose **Explore first** to skip connecting your logs. In **Experiments → Offline review**, open either package and select **#2**. The baseline and draft results appear together. The built-in sample is a separate example of incomplete data. Its third case is missing the draft result, so the exit code is `2`.

## Use your own records

In the experiment report, select **Choose case text** and leave all boxes clear. Save the preview as a new JSON file. Confirm which cases and results you can share before sending the file. The recipient can check it even after you remove all case text.

The checker compares recorded outcomes. It cannot tell whether a model actually ran or whether a reviewer applied the rule correctly. Omit `--markdown` for machine-readable [counts and exit codes](../../docs/guide.md#check-a-package-in-a-terminal). A zero exit means no observed regression. Both sides can still fail.

## File format

A package is a UTF-8 JSON object, at most 1 MiB. The reader rejects extra fields, duplicate keys, duplicate result positions and unknown versions. Keep the input order of cases. Result order has no effect.

| Field | Meaning |
|---|---|
| `format` | `myskills.review/v1` |
| `comparison` | `version` compares an original skill to a draft, `prompt` compares prompts, `switch` compares off to on |
| `clients`, `repeats` | Client count from 1 to 2 and repetitions per case from 1 to 5 |
| `cases` | 1 to 40 entries, each with a unique integer `number` from 1 to 9999 |
| `cases[].body` | Optional. Include `task` (up to 2,000 characters) and `rule` (up to 1,000). A `prompt` comparison also requires `candidateTask` (up to 2,000) when sharing the body. |
| `results` | At most 800 records. Each identifies `number`, `client`, `repeat` and `side` (`baseline` or `candidate`). Client and repeat numbers start at 1. |
| `results[].outcome` | `pass`, `fail`, `timeout`, `unknown` or `invalid`. Omit the record if one side is missing. |

A pass followed by a failure or timeout is a regression. A missing result, unknown outcome or invalid execution condition makes the pair incomplete. A duplicate position is a format error. A public summary is an output and cannot replace the original package.
