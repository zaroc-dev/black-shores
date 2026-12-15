"""Check repository-local Markdown references, JSON examples and ADR registration."""

import json
import re
import shutil
import subprocess
from pathlib import Path
from urllib.parse import unquote, urlsplit

ROOT = Path(__file__).resolve().parents[1]
ADR = ROOT / "docs/adr"
REGISTER = (ADR / "README.md").read_text()
errors = []


def check_page(page):
    body = page.read_text()
    for raw in re.findall(r"\[[^\]]*\]\(([^)]+)\)", body):
        url = urlsplit(raw)
        if url.scheme or url.netloc:
            continue
        target = (page.parent / unquote(url.path)).resolve() if url.path else page
        if not target.is_relative_to(ROOT) or not target.is_file():
            errors.append(f"{page}: broken link {raw}")
        elif url.fragment:
            headings = re.findall(r"^#+ (.+)$", target.read_text(), re.M)
            anchors = {re.sub(r"[^\w -]", "", h.lower()).replace(" ", "-") for h in headings}
            if unquote(url.fragment) not in anchors:
                errors.append(f"{page}: missing heading {raw}")
    for example in re.findall(r"```json\n(.*?)\n```", body, re.S):
        try:
            json.loads(example)
        except json.JSONDecodeError as error:
            errors.append(f"{page}: {error}")


pages = [ROOT / "README.md", ROOT / "AGENTS.md", *sorted((ROOT / "docs").rglob("*.md"))]
vault = ROOT / "examples/vault"
pages.extend(sorted(vault.rglob("*.md")))
for page in pages:
    check_page(page)

seen = set()
for page in sorted(ADR.glob("[0-9]*.md")):
    number = page.name.split("-")[0]
    body = page.read_text()
    status = re.search(r"^Status: (Accepted|Proposed|Superseded)$", body, re.M)
    if number in seen or not body.startswith(f"# ADR-{number} "):
        errors.append(f"{page}: duplicate or mismatched ADR number")
    seen.add(number)
    if not status or f"]({page.name}) | {status[1]} |" not in REGISTER:
        errors.append(f"{page}: missing or inconsistent register entry")
    for section in ("Context", "Decision", "Consequences"):
        if f"\n## {section}\n" not in body:
            errors.append(f"{page}: missing {section}")

if shutil.which("rg"):
    for term, expected in (
        ("green check", ["## What does Accept do?", "The issue stays open."]),
        ("Freigabe", ["keywords: [approval, sign-off, Freigabe]"]),
    ):
        result = subprocess.run(
            ["rg", "--no-config", "-i", "-F", "-B", "1", "-A", "3", "-g", "*.md", "--", term, "."],
            cwd=vault, capture_output=True, text=True,
        )
        if result.returncode or not all(piece in result.stdout for piece in expected):
            errors.append(f"Vault search failed for {term!r}: {result.stderr}")
else:
    print("Skipped vault search examples because ripgrep is unavailable.")

if errors:
    raise SystemExit("\n".join(errors))
print(f"Checked {len(pages)} Markdown files and {len(seen)} ADRs.")
