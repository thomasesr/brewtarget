#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
#
# tools/generate-model-labels.py is part of Brewtarget, and is copyright the following authors 2026:
#   • The Brewtarget contributors
#
# Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
# License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
# version.  See <http://www.gnu.org/licenses/>.
"""Give the model's own names a message key, so the interface can show them translated.

A field's label ("Yield (DBFG) %") and an enumerated value's display name ("Dry Extract")
live in `bt-model`, which the server shares.  They are **not** translated there: what the
database stores and what the API answers stay exactly as they were.  Only the interface
looks them up, in `bt-ui`'s `format` module, and only to decide what to draw.

This writes two things from `schema/labels.json` and the generated enums:

* a block of English messages in `en.ftl`, between the markers below;
* `bt-ui/src/generated/model_labels.rs`, mapping each English name to its key.

Keying by the English text means a word used in twenty tables is translated once.

Usage:
    python3 tools/generate-model-labels.py
"""

from __future__ import annotations

import json
import pathlib
import re
import sys
import unicodedata

REPO = pathlib.Path(__file__).resolve().parent.parent
LABELS = REPO / "schema/labels.json"
UNITS = REPO / "schema/units.json"
ENUMS = REPO / "rust/crates/bt-model/src/generated/enums.rs"
TABLES = REPO / "rust/crates/bt-model/src/generated/tables.rs"
FTL = REPO / "rust/crates/bt-ui/assets/i18n/en.ftl"
OUT = REPO / "rust/crates/bt-ui/src/generated/model_labels.rs"

BEGIN = "## The model's own names -- generated, do not edit by hand"
END = "## End of the model's own names"

# `Self::Grain => "Grain",` -- what an enumerated value reads as.
ARM_RE = re.compile(r'^\s*Self::\w+\s*=>\s*"([^"\\]+)"\s*,\s*$', re.M)
# The editor dialogs: a tab's title, a field's label, the heading over a group of fields.
# `title: "Main"`, `label: "Name"`, `group: Some("Appearance")`.
FORM_RE = re.compile(r'(?:\btitle|\blabel):\s*"([^"\\]+)"|\bgroup:\s*Some\("([^"\\]+)"\)')

# Names the interface composes itself, which no extractor sees.
OWN = ["Details", "Other"]


def readable(identifier: str) -> str:
    """`UsCustomary` as the Options screen writes it: `Us Customary`.

    Mirrors `options::readable` in `bt-ui`.  The two have to agree, because one builds the
    words and the other looks them up.
    """
    out = []
    for index, character in enumerate(identifier):
        if index > 0 and character.isupper():
            out.append(" ")
        out.append(character.upper() if index == 0 else character)
    return "".join(out)


def slug(text: str) -> str:
    text = unicodedata.normalize("NFKD", text).encode("ascii", "ignore").decode()
    text = re.sub(r"[^A-Za-z0-9]+", "-", text).strip("-").lower()
    return re.sub(r"-+", "-", text) or "name"


def shown_names() -> list[str]:
    """Every English name the interface might draw for a field or an enumerated value."""
    names = set(json.load(LABELS.open(encoding="utf-8"))["labels"].values())
    names.update(OWN)
    # The Options screen lists what each quantity may be shown in.  It builds the words from
    # the identifier -- `UsCustomary` becomes `Us Customary` -- so the words it builds are
    # what have to be translated, not the identifier.
    measure = json.load(UNITS.open(encoding="utf-8"))
    for identifier in measure["physical_quantities"] + measure["systems_of_measurement"]:
        names.add(readable(identifier))
    # The editor forms: their tabs, their fields and the headings between them.  These come
    # from `ui/*Editor.ui` by way of `bt-model`'s generated `FORM` constants.
    for title, group in FORM_RE.findall(TABLES.read_text(encoding="utf-8")):
        names.add(title or group)
    # A unit is written out in full beside a quantity -- "5.443 kilograms" -- so its name is
    # read like any other word.  Its abbreviation is not: `kg` is `kg` everywhere.
    names.update(unit["name"] for unit in json.load(UNITS.open(encoding="utf-8"))["units"])
    for arm in ARM_RE.findall(ENUMS.read_text(encoding="utf-8")):
        # An enum arm is either a display name or the spelling the database stores --
        # `Dry Extract` against `dry extract`, `add_to_boil`, `scaleLarge` -- and only the
        # first of those is ever drawn.  Capitalisation is what tells them apart, as it does
        # in the C++.  `Adjunct<!--Fruit-->` carries a marker keeping two stored spellings
        # distinct, which the interface strips before showing -- see `format::without_marker`.
        value = arm.split("<!--")[0].strip()
        first = next((character for character in value if character.isalpha()), "")
        if first.isupper():
            names.add(value)
    return sorted(n for n in names if n.strip() and re.search(r"[A-Za-z]", n))


def main() -> int:
    names = shown_names()
    keys: dict[str, str] = {}
    taken: set[str] = set()
    for name in names:
        key = f"model-{slug(name)}"
        n = 2
        while key in taken:
            key, n = f"model-{slug(name)}-{n}", n + 1
        taken.add(key)
        keys[name] = key

    # The English block in en.ftl, rewritten between its markers.
    text = FTL.read_text(encoding="utf-8")
    block = [BEGIN, "#",
             "# The names `bt-model` gives its fields and its enumerated values.  Generated by",
             "# tools/generate-model-labels.py; the interface shows these, the database does not.",
             ""]
    for name in names:
        # A brace opens a placeable in Fluent, so a literal one is written as a string.
        value = name.replace("{", '{"{"}').replace("}", '{"}"}')
        block.append(f"{keys[name]} = {value}")
    block.append("")
    block.append(END)
    rendered = "\n".join(block)
    if BEGIN in text:
        start, finish = text.index(BEGIN), text.index(END) + len(END)
        text = text[:start] + rendered + text[finish:]
    else:
        text = text.rstrip("\n") + "\n\n" + rendered + "\n"
    FTL.write_text(text, encoding="utf-8")

    lines = [
        "// SPDX-License-Identifier: GPL-3.0-or-later",
        "//",
        "// Generated by tools/generate-model-labels.py.  Do not edit.",
        "",
        "/// The message naming each of the model's own names, by that name in English.",
        "///",
        "/// Sorted, so a lookup is a binary search.  Only the interface uses this: what the",
        "/// database stores and what the API answers are not translated.",
        "pub const MODEL_LABELS: &[(&str, &str)] = &[",
    ]
    for name in names:
        # `ensure_ascii` off: Python escapes a non-ASCII character as `\uXXXX`, which Rust
        # spells `\u{XXXX}` and will not parse.  The source file is UTF-8; write it plainly.
        literal = json.dumps(name, ensure_ascii=False)
        lines.append(f'    ({literal}, "{keys[name]}"),')
    lines += [
        "];",
        "",
        "/// The message naming one English label, if it is one the model gave.",
        "pub fn key_for(english: &str) -> Option<&'static str> {",
        "    MODEL_LABELS",
        "        .binary_search_by(|(name, _)| (*name).cmp(english))",
        "        .ok()",
        "        .map(|at| MODEL_LABELS[at].1)",
        "}",
    ]
    OUT.write_text("\n".join(lines) + "\n", encoding="utf-8")
    print(f"{len(names)} names -> {FTL.relative_to(REPO)} and {OUT.relative_to(REPO)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
