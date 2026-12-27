"""Run the synthetic migration test in a separate process for each restart."""
import argparse
import hashlib
import os
from pathlib import Path
import subprocess

STEPS = {
    "source": ["verify_source"],
    "receiver": [
        "receive_and_deploy",
        "receive_and_deploy",
        "resume_and_revert",
        "verify_reverted",
        "receive_and_deploy",
        "verify_reverted",
    ],
    "verify": ["verify_source"],
}


def run_step(step):
    case = "repository::fixtures::handoff::" + step
    command = [
        "cargo", "+stable", "test", "--release", "--locked", "--lib", case,
        "--", "--exact", "--ignored", "--nocapture",
    ]
    result = subprocess.run(command, capture_output=True)
    if result.returncode or b"test result: ok. 1 passed;" not in result.stdout:
        raise SystemExit(f"Expected one passing test for {case}")
    print(f"Passed {step}", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("stage", choices=STEPS)
    stage = parser.parse_args().stage
    root = Path(os.environ["MYSKILLS_HANDOFF_ROOT"])
    if not root.is_absolute():
        raise SystemExit("Choose an absolute path to a dedicated test directory.")
    exchange = root / "exchange"
    if stage == "source":
        run_step("export_source")
        os.environ["MYSKILLS_HANDOFF_SHA256"] = hashlib.sha256(
            (exchange / "manifest.json").read_bytes()
        ).hexdigest()
    expected = os.environ["MYSKILLS_HANDOFF_SHA256"]
    if hashlib.sha256((exchange / "manifest.json").read_bytes()).hexdigest() != expected:
        raise SystemExit("Manifest differs from the original test package.")
    for step in STEPS[stage]:
        run_step(step)
    names = {p.name for p in exchange.iterdir()}
    if names != {"skills.bundle", "manifest.json"}:
        raise SystemExit("Unexpected test artifact.")
    digest = hashlib.sha256((exchange / "manifest.json").read_bytes()).hexdigest()
    if digest != expected:
        raise SystemExit("The test changed the source manifest.")
    if stage == "source":
        print(f"Manifest SHA-256 {digest}")
        if "GITHUB_OUTPUT" in os.environ:
            with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as out:
                out.write(f"digest={digest}\n")


if __name__ == "__main__":
    main()
