"""Checks the Unraid Community Applications files: ca_profile.xml and templates/*.xml.

What the submission site requires, plus links that must point into this repository.
Run from anywhere: python scripts/check_unraid.py
"""

from __future__ import annotations

import sys
import xml.etree.ElementTree as ET
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
RAW = "https://raw.githubusercontent.com/ThyMystifiedSky/NarratorForge/main/"


def text(element: ET.Element, tag: str) -> str:
    found = element.find(tag)
    return (found.text or "").strip() if found is not None else ""


def raw_file(url: str) -> Path | None:
    """The repository file a raw GitHub URL on main names, if it is one."""
    return ROOT / url.removeprefix(RAW) if url.startswith(RAW) else None


def check() -> list[str]:
    problems: list[str] = []
    profile = ET.parse(ROOT / "ca_profile.xml").getroot()
    if profile.tag != "CommunityApplications" or not text(profile, "Profile"):
        problems.append("ca_profile.xml needs a non-empty <Profile> in <CommunityApplications>")
    if not (ROOT / "LICENSE").is_file():
        problems.append("the repository needs a root LICENSE file")
    templates = sorted((ROOT / "templates").glob("*.xml"))
    if not templates:
        problems.append("no templates in templates/")
    for path in [ROOT / "ca_profile.xml", *templates]:
        root = ET.parse(path).getroot()
        for tag in ("Icon", "TemplateURL", "ReadMe"):
            url = text(root, tag)
            target = raw_file(url) if url else None
            if url.startswith("https://raw.githubusercontent.com/") and (
                target is None or not target.is_file()
            ):
                problems.append(f"{path.name}: <{tag}> names no file on main: {url}")
    for path in templates:
        name = path.relative_to(ROOT).as_posix()
        root = ET.parse(path).getroot()
        if root.tag != "Container" or root.get("version") != "2":
            problems.append(f'{name}: the root must be <Container version="2">')
        for tag in ("Name", "Repository", "Overview", "Category", "Icon", "TemplateURL"):
            if not text(root, tag):
                problems.append(f"{name}: <{tag}> is empty")
        if not (text(root, "Support") or text(root, "Project")):
            problems.append(f"{name}: needs <Support> or <Project>")
        if text(root, "TemplateURL") != RAW + name:
            problems.append(f"{name}: <TemplateURL> must be {RAW + name}")
        if text(root, "Repository") != text(root, "Repository").lower():
            problems.append(f"{name}: image names must be lowercase")
        for config in root.findall("Config"):
            if not config.get("Name") or not config.get("Target") or not config.get("Type"):
                problems.append(f"{name}: every <Config> needs Name, Target and Type")
    return problems


def main() -> int:
    problems = check()
    for problem in problems:
        print(problem, file=sys.stderr)
    if not problems:
        print("Unraid templates look complete.")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
