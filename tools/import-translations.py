#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
#
# tools/import-translations.py is part of Brewtarget, and is copyright the following authors 2026:
#   • The Brewtarget contributors
#
# Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
# License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
# version.  See <http://www.gnu.org/licenses/>.
"""Carry the Qt translations across into Fluent catalogues.

``translations/*.ts`` is twenty years of volunteer work against the Qt interface.  The
messages are keyed there by (context, English source); here they are keyed by name.  The
English in ``en.ftl`` is the join: a message whose English matches a translated Qt source
exactly takes that translation.

Only exact matches are taken.  A near match -- different punctuation, a dropped article --
is how a translation ends up subtly wrong, and a brewer cannot tell which ones to distrust.
What does not match is simply left out, and `bt-ui` falls back to English for it.

Usage:
    python3 tools/import-translations.py              # write the catalogues, report coverage
    python3 tools/import-translations.py --dry-run    # report only
"""

from __future__ import annotations

import argparse
import pathlib
import re
import sys
import xml.etree.ElementTree as ET

REPO = pathlib.Path(__file__).resolve().parent.parent
QT = REPO / "translations"
CATALOGUES = REPO / "rust/crates/bt-ui/assets/i18n"

# A Fluent message and its value, including any indented continuation lines.
KEY_RE = re.compile(r"^([a-zA-Z][a-zA-Z0-9_-]*)\s*=\s*(.*)$")
# A message that interpolates or selects cannot be matched against a flat Qt string.
PLACEHOLDER_RE = re.compile(r"[{}]")


def messages_in(catalogue: pathlib.Path) -> dict[str, str]:
    """Each message in one catalogue, as one line of text, in file order."""
    messages: dict[str, list[str]] = {}
    current = None
    for line in catalogue.read_text(encoding="utf-8").splitlines():
        match = KEY_RE.match(line)
        if match:
            current = match.group(1)
            messages[current] = [match.group(2).strip()]
        elif current and line.startswith((" ", "\t")):
            messages[current].append(line.strip())
        else:
            current = None
    return {key: " ".join(part for part in parts if part) for key, parts in messages.items()}


def english_messages() -> dict[str, str]:
    """Each message in `en.ftl`."""
    return messages_in(CATALOGUES / "en.ftl")


def without_accelerators(text: str) -> str:
    """The words, with Qt's keyboard markers taken out.

    Qt marks the letter a menu is opened by with `&` -- `&Print` -- and writes a literal
    ampersand as `&&`.  A browser has no such markers, so `&Drucken` would simply be shown
    with the ampersand in it.  Qt writes a literal percent as `%%` for the same reason.
    """
    text = text.replace("%%", "%").replace("&&", "\x00")
    text = re.sub(r"&(?=\w)", "", text).replace("\x00", "&")
    # A soft hyphen is an invisible hint about where a word may be broken.  Qt's translators
    # left a few in; in a browser they are unsearchable and serve no purpose.
    return text.replace("\u00ad", "")


def normalised(text: str) -> str:
    """What two strings have to share to count as the same message."""
    # Whitespace is flattened because Fluent wraps a long value across lines.
    return re.sub(r"\s+", " ", without_accelerators(text)).strip()


def qt_translations(path: pathlib.Path) -> dict[str, str]:
    """Every finished translation in one `.ts` file, by its English source."""
    out: dict[str, str] = {}
    for message in ET.parse(path).getroot().iter("message"):
        source, translation = message.find("source"), message.find("translation")
        if source is None or not source.text or translation is None:
            continue
        if translation.get("type") in ("unfinished", "obsolete"):
            continue
        if not translation.text or not translation.text.strip():
            continue
        # The first spelling wins: later contexts repeat the same word, and a disagreement
        # between them is not something this can resolve.
        # The source is normalised to match on; the translation is only stripped of the
        # markers, because its spacing and punctuation are the translator's choice.
        out.setdefault(normalised(source.text), as_fluent(without_accelerators(translation.text).strip()))
    return out


def as_fluent(text: str) -> str:
    """Qt's words, as Fluent source that reads back as those exact words.

    A brace opens a placeable in Fluent, so a literal one has to be written as a string.
    Only ever applied to text coming from a `.ts` file: a value already in a catalogue is
    Fluent source already, and escaping it a second time would turn `{ $name }` into
    literal braces and lose the thing it interpolates.
    """
    return text.replace("{", '{"{"}').replace("}", '{"}"}')


def fluent_value(text: str) -> str:
    """One message, laid out under its key."""
    # A value that would start a new message, or that spans lines, is indented under its key.
    if "\n" in text:
        body = "\n".join("    " + line.strip() for line in text.splitlines() if line.strip())
        return "\n" + body
    return " " + text


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dry-run", action="store_true", help="report without writing")
    args = parser.parse_args()

    english = english_messages()
    # A message with a placeable has no flat Qt equivalent to match against.
    matchable = {key: value for key, value in english.items() if not PLACEHOLDER_RE.search(value)}
    by_english = {}
    for key, value in matchable.items():
        by_english.setdefault(normalised(value), []).append(key)

    print(f"{len(english)} messages, {len(matchable)} of them matchable against flat Qt strings\n")
    rows = []
    for path in sorted(QT.glob("bt_*.ts")):
        code = path.stem[3:]
        if code == "en":
            continue
        qt = qt_translations(path)
        taken = {}
        for source, keys in by_english.items():
            if source in qt:
                for key in keys:
                    taken[key] = qt[source]
        rows.append((code, taken))

    rows.sort(key=lambda row: -len(row[1]))
    written = 0
    for code, taken in rows:
        # A catalogue that is already there wins.  Most of what is in one was carried across
        # from Qt, but anything translated by hand since has no Qt original to come from, and
        # rewriting the file from the `.ts` alone would throw that work away every time this
        # is run.  So this fills the gaps rather than replacing the lot.
        existing = messages_in(CATALOGUES / f"{code}.ftl") if (CATALOGUES / f"{code}.ftl").is_file() else {}
        for key, value in existing.items():
            if key in english:
                taken[key] = value
        share = 100 * len(taken) // len(english)
        print(f"  {code:<7} {len(taken):>4}/{len(english)}  {share:>3}%")
        if args.dry_run or not taken:
            continue
        lines = [
            f"# The interface, in {code}.",
            "#",
            "# Started from translations/bt_" + code + ".ts by tools/import-translations.py, which",
            "# takes only the messages whose English matched a finished Qt translation exactly.",
            "#",
            "# Safe to edit: re-running the importer fills gaps and leaves what is already here",
            "# alone.  Anything missing falls back to the English in en.ftl.",
            "",
        ]
        for key in sorted(taken):
            lines.append(f"{key} ={fluent_value(taken[key])}")
        (CATALOGUES / f"{code}.ftl").write_text("\n".join(lines) + "\n", encoding="utf-8")
        written += 1
    if args.dry_run:
        return 0

    # Every catalogue is compiled into the interface.  All of them together are about twenty
    # kilobytes, so fetching one over HTTP would be more machinery than the bytes are worth.
    generated = REPO / "rust/crates/bt-ui/src/generated/catalogues.rs"
    generated.parent.mkdir(parents=True, exist_ok=True)
    lines = [
        "// SPDX-License-Identifier: GPL-3.0-or-later",
        "//",
        "// Generated by tools/import-translations.py from translations/*.ts.  Do not edit.",
        "",
        "/// Every language the interface can be read in, with the catalogue and how much of",
        "/// English that catalogue covers.",
        "///",
        "/// The share is how many of `en.ftl`'s messages the catalogue answers.  It is shown in",
        "/// the selector, because a brewer choosing a language half the interface does not speak",
        "/// should be told that before they choose it rather than after.",
        "pub const CATALOGUES: &[(&str, &str, u8)] = &[",
    ]
    for code, taken in sorted(rows):
        if not taken:
            continue
        share = 100 * len(taken) // len(english)
        lines.append(f'    ("{code}", include_str!("../../assets/i18n/{code}.ftl"), {share}),')
    lines.append("];")
    generated.write_text("\n".join(lines) + "\n", encoding="utf-8")

    print(f"\nwrote {written} catalogues to {CATALOGUES.relative_to(REPO)}")
    print(f"and {generated.relative_to(REPO)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
