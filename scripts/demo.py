#!/usr/bin/env python3
"""Run MySkills against a disposable, fictional shop. Python 3.8+, standard library only."""

import argparse
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import sys
import tempfile
import time


# Fictional input for the sample. The desktop app never translates a recorded conversation.
SKILLS = [("checkout-audit",), ("cart-tests",), ("cart-tests",), ("cart-tests", "checkout-audit")]
EXAMPLES = {
    "en": (
        "Fix free shipping at $50",
        [
            ("Why was a $50 cart charged $5?", "The rule uses > $50. It excludes exactly $50."),
            ("Test the boundary before changing it.", "I couldn't load cart-tests. No tests ran."),
            ("Retry the test and fix the rule.", "Changed > to >=. The $50 cart now ships free."),
            ("What about $49.99 and $50.01?", "All three pass. Only the $49.99 cart pays $5."),
        ],
    ),
    "zh-CN": (
        "修复满 50 美元免运费的规则",
        [
            ("满 50 美元，为什么还收了 5 美元运费？", "规则写成了 > 50，漏掉了正好 50 的订单。"),
            ("先测一下边界，再改规则。", "没能加载 cart-tests，测试没有运行。"),
            ("重试测试，再修复规则。", "已把 > 改成 >=，满 50 美元就免运费。"),
            ("49.99 和 50.01 美元的订单呢？", "三项都通过了。只有 49.99 美元的订单收 5 美元运费。"),
        ],
    ),
    "pt-BR": (
        "Corrigir o frete grátis a partir de US$ 50",
        [
            ("Por que cobraram US$ 5 numa compra de US$ 50?", "A regra usa > 50 e exclui o valor exato de US$ 50."),
            ("Teste o limite antes de alterar a regra.", "Não consegui carregar cart-tests. Nenhum teste foi executado."),
            ("Tente de novo e ajuste a regra.", "Troquei > por >=. Agora US$ 50 já garante frete grátis."),
            ("E US$ 49,99 e US$ 50,01?", "Os três casos passaram. Só a compra de US$ 49,99 paga US$ 5."),
        ],
    ),
    "fr": (
        "Corriger la livraison offerte dès 50 $",
        [
            ("Pourquoi facturer 5 $ pour un panier de 50 $ ?", "La règle utilise > 50 et exclut le montant exact de 50 $."),
            ("Teste le seuil avant de modifier la règle.", "Impossible de charger cart-tests. Aucun test exécuté."),
            ("Réessaie, puis corrige la règle.", "J’ai remplacé > par >=. La livraison est offerte dès 50 $."),
            ("Et pour 49,99 $ et 50,01 $ ?", "Les trois tests passent. Seul le panier de 49,99 $ paie 5 $."),
        ],
    ),
    "ko": (
        "50달러 이상 무료 배송 오류 수정",
        [
            ("50달러 주문에 배송비 5달러가 붙은 이유는?", "조건이 > 50이라 정확히 50달러인 주문이 빠집니다."),
            ("수정하기 전에 경곗값을 테스트해 줘.", "cart-tests를 불러오지 못해 테스트를 실행하지 못했습니다."),
            ("테스트를 재시도하고 규칙을 수정해 줘.", ">를 >=로 바꿨습니다. 50달러부터 무료 배송입니다."),
            ("49.99달러와 50.01달러는 어때?", "세 건 모두 통과했습니다. 49.99달러만 배송비 5달러가 붙습니다."),
        ],
    ),
    "ja": (
        "50 ドル以上の送料無料ルールを修正",
        [
            ("50 ドルの注文に送料 5 ドルがかかるのはなぜ？", "条件が > 50 のため、ちょうど 50 ドルの注文が対象外です。"),
            ("修正前に境界値をテストして。", "cart-tests を読み込めず、テストを実行できませんでした。"),
            ("再試行してからルールを修正して。", "> を >= に変更しました。50 ドルから送料無料です。"),
            ("49.99 ドルと 50.01 ドルの場合は？", "3 件とも合格です。送料 5 ドルは 49.99 ドルの注文だけです。"),
        ],
    ),
}


def write_rows(path, rows):
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("x", encoding="utf-8") as stream:
        for row in rows:
            stream.write(json.dumps(row) + "\n")


def codex_rows(session, start, turns):
    """Produce inert calls and receipts. Nothing in a log is executed."""
    yield dict(type="session_meta", timestamp=start, payload=dict(id=session, cwd="Paper Kite"))
    for turn, (question, skills, answer) in enumerate(turns, 1):
        stamp = start + (turn - 1) * 60
        yield dict(type="event_msg", timestamp=stamp, payload=dict(type="task_started"))
        yield dict(type="turn_context", payload=dict(model="demo-model"))
        yield dict(type="event_msg", payload=dict(type="user_message", message=question))
        for skill in skills:
            call_id = f"{turn}-{skill}"
            # The shipping check fails once, then succeeds on the next turn.
            code = int(session == "shipping" and turn == 2)
            yield dict(type="response_item", timestamp=stamp + 1, payload=dict(
                type="function_call", name="skill", call_id=call_id, arguments=dict(name=skill)))
            yield dict(type="response_item", timestamp=stamp + 2, payload=dict(
                type="function_call_output", call_id=call_id, output=f"Process exited with code {code}"))
            stamp += 2
        yield dict(type="event_msg", timestamp=stamp + 8, payload=dict(
            type="task_complete", last_agent_message=answer))


def seed(home, now=None, language="en"):
    """Write only to an empty fixture home. Supply a Unix time for repeatable captures."""
    home.mkdir(exist_ok=True)
    if home.is_symlink() or any(home.iterdir()):
        raise ValueError("The demo needs a fresh, empty home.")
    now = int(time.time()) if now is None else now
    for agent, skill, description in [
        ("codex", "checkout-audit", "Trace shipping costs and discounts."),
        ("codex", "cart-tests", "Check totals below, at and above a threshold."),
        ("codex", "receipt-copy", "Review the language on store receipts."),
        ("freehand", "checkout-audit", "Trace shipping costs and discounts."),
    ]:
        folder = home / f".{agent}/skills" / skill
        folder.mkdir(parents=True)
        (folder / "SKILL.md").write_text(
            f"---\nname: {skill}\ndescription: {description}\n---\n{description}\n", encoding="utf-8")

    title, story = EXAMPLES[language]
    shipping = [(q, tools, a) for (q, a), tools in zip(story, SKILLS)]
    codex = home / ".codex"
    write_rows(codex / "session_index.jsonl", [
        dict(id="shipping", thread_name=title),
        dict(id="receipt", thread_name="Explain a gift card refund"),
    ])
    write_rows(codex / "sessions/shipping.jsonl", codex_rows("shipping", now - 240, shipping))
    write_rows(codex / "sessions/receipt.jsonl", codex_rows("receipt", now - 86400, [
        ("Where does the refund go?", ["receipt-copy"], "The $12 goes back to the gift card."),
    ]))

    guest = home / ".freehand/sessions/guest"
    write_rows(guest / "session.json", [
        dict(id="guest", title="Check guest checkout", cwd="Paper Kite"),
    ])
    write_rows(guest / "log/journal.jsonl", [
        dict(kind="user", ts=now - 3600, text="Can a guest use a coupon?"),
        dict(kind="model_call", model="demo-model"),
        dict(kind="tool_call", ts=now - 3590, tool="read",
             args=dict(path="~/.freehand/skills/checkout-audit/SKILL.md")),
        dict(kind="assistant", ts=now - 3580, text="Yes. Only store credit requires an account."),
    ])


def executable(binary):
    here = Path(__file__).resolve().parent
    root = here.parent
    names = {
        "darwin": ["MySkills.app", "myskills"],
        "win32": ["MySkills-Windows-x64.exe", "myskills.exe"],
    }.get(sys.platform, ["myskills"])
    if binary:
        choices = [binary]
    elif here.name == "scripts" and (root / "Cargo.toml").is_file():
        choices = [root / folder / name for folder in ("target/release", "dist") for name in names]
    else:
        choices = [here / name for name in names]
        if sys.platform == "darwin":
            choices.insert(0, Path("/Applications/MySkills.app"))
    for path in choices:
        if path.suffix == ".app":
            path = path / "Contents/MacOS/MySkills"
        if path.is_file() and os.access(path, os.X_OK):
            return str(path.resolve())
    raise ValueError("Build with cargo build --release --locked or pass --binary PATH.")


def environment(home, data):
    # Keep graphics/session settings. Do not pass agent paths, tokens or capture hooks.
    keys = ("SYSTEMROOT", "WINDIR", "LANG", "LC_ALL", "DISPLAY", "XAUTHORITY",
            "XDG_RUNTIME_DIR", "XDG_SESSION_TYPE", "WAYLAND_DISPLAY", "DBUS_SESSION_BUS_ADDRESS")
    env = {key: os.environ[key] for key in keys if key in os.environ}
    env.update(HOME=str(home), USERPROFILE=str(home), MYSKILLS_DATA=str(data),
               APPDATA=str(home / "AppData/Roaming"), LOCALAPPDATA=str(home / "AppData/Local"),
               PATH=os.defpath, TMPDIR=str(home.parent), TEMP=str(home.parent), TMP=str(home.parent))
    return env


def run(args, root):
    if args.capture and args.capture.exists():
        raise ValueError("Choose an unused output file for --capture.")
    home, data = root / "home", root / "index"
    cmd = [executable(args.binary), "--home", str(home), "--data", str(data)]
    seed(home, language=args.language or "en")
    env = environment(home, data)

    def report(*flags):
        return json.loads(subprocess.check_output(cmd + list(flags), cwd=root, env=env, timeout=30))

    scan = report("--scan")
    events = report("--events", "--agent", "Codex", "--skill", "cart-tests")["events"]
    steps = [(e["turn"], e["kind"], bool(e["failed"])) for e in events]
    if (scan["agents"] != {"Codex": 2, "FreeHand": 1} or scan["events"] != 7
            or scan["status"]["failures"]
            or steps != [(2, "requested", True), (3, "loaded", False), (4, "loaded", False)]):
        raise ValueError("Unexpected scan results. Check the MySkills version.")
    print("Paper Kite: 3 sessions, 7 events. cart-tests failed on turn 2 and loaded on turn 3.",
          flush=True)
    if args.language:
        # Only the temporary demo index gets this preference.
        db = sqlite3.connect((data / "index.sqlite3").as_uri() + "?mode=rw", uri=True)
        try:
            with db:
                db.execute("INSERT OR REPLACE INTO meta(key,data) VALUES ('appearance',?)",
                           (json.dumps({"language": args.language}),))
        finally:
            db.close()
    if args.check:
        return
    if args.capture:
        env["MYSKILLS_CAPTURE"] = str(root / "frame.ppm")
    else:
        print("Click the first Codex session (#552b04). Close the demo to reset.",
              flush=True)
    # The normal startup refresh populates the display-only session titles.
    subprocess.run(cmd + ["--view", "replay"], cwd=root, env=env,
                   check=True, timeout=45 if args.capture else None)
    if args.capture:
        frame = (root / "frame.ppm").read_bytes()
        if not frame.startswith(b"P6\n"):
            raise ValueError("Missing app capture.")
        with args.capture.open("xb") as output:
            output.write(frame)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, help="MySkills executable or macOS app bundle")
    parser.add_argument("--language", choices=list(EXAMPLES),
                        help="interface and checkout example language for this demo only")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--check", action="store_true", help="verify demo events without a window")
    mode.add_argument("--capture", type=Path, metavar="NEW.ppm", help="save the initial app frame")
    args = parser.parse_args()
    try:
        with tempfile.TemporaryDirectory(prefix="myskills-demo-") as tmp:
            run(args, Path(tmp).resolve())
    except (OSError, ValueError, subprocess.SubprocessError) as exc:
        parser.error(str(exc))


if __name__ == "__main__":
    main()
