#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
#
# tools/check-i18n.py is part of Brewtarget, and is copyright the following authors 2026:
#   • The Brewtarget contributors
#
# Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
# License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
# version.  See <http://www.gnu.org/licenses/>.
"""Keep the Fluent catalogues and the interface that reads them in step.

``bt-ui`` asks for a message by key.  Nothing in Rust checks that the key exists -- a
missing one is only found by reading the screen and seeing its own key printed back.  This
reads both sides and says what disagrees:

* a key the interface asks for that ``en.ftl`` does not define -- a label that would show
  as ``recipe-tab-water`` to a brewer;
* a message ``en.ftl`` defines that nothing asks for -- a translator's wasted work;
* a translated catalogue with messages English no longer has, or missing ones it does.

It also counts what is left to convert: a literal still sitting in the markup where a
message ought to be.  That number is the remaining work and is meant to fall to zero.

Usage:
    python3 tools/check-i18n.py            # report, exit 1 if anything is wrong
    python3 tools/check-i18n.py --todo     # also list the unconverted literals
"""

from __future__ import annotations

import argparse
import pathlib
import re
import sys

REPO = pathlib.Path(__file__).resolve().parent.parent
SOURCE = REPO / "rust/crates/bt-ui/src"
CATALOGUES = REPO / "rust/crates/bt-ui/assets/i18n"

# `crate::t!("recipe-tab-water")` and `t!("x", count = 2)`, however they are qualified.
ASKED_RE = re.compile(r"\bt!\s*\(\s*\"([^\"]+)\"")
# `message("key")` / `message_with("key", ...)`, for the few places a macro will not do.
CALLED_RE = re.compile(r"\bmessage(?:_with)?\s*\(\s*\"([^\"]+)\"")
# `label: "recipe-style"` -- the live:: fields take the key and look it up where they draw
# it, so the key is named at the call site rather than passed to a macro there.
LABELLED_RE = re.compile(r"\b(?:label|title):\s*\"([a-z][a-z0-9-]*)\"")
# A key handed to a function that looks it up itself, with no named argument to go by.
# Counted only when `en.ftl` actually defines it, so a table name or a class cannot pass.
BARE_RE = re.compile(r"\"([a-z][a-z0-9]*(?:-[a-z0-9]+)+)\"")
# A Fluent message: an identifier at the start of a line, then `=`.
DEFINED_RE = re.compile(r"^([a-zA-Z][a-zA-Z0-9_-]*)\s*=", re.MULTILINE)

# A string literal, however short.  Allowing an empty one matters: `option { value: "",
# "Default" }` has one, and a pattern that insists on content pairs the closing quote of the
# empty string with the opening quote of the next, so the literal after it is never seen.
# A literal may span lines too, so the scan is over the whole file rather than line by line.
LITERAL_RE = re.compile(r'"((?:[^"\\]|\\.)*)"', re.S)
# A CSS media feature, a Rust path and a lower-case identifier are not things anyone reads.
NOT_PROSE_RE = re.compile(
    r"^[a-z0-9_\-/.]+$|^bt-|^/|^#|::|^\([a-z-]+:"
    # A value that is only an interpolation, or is CSS, is not words anyone reads.
    r"|^\{|rgb\(|linear-gradient|^[a-z-]+:\s"
)
# A chemical formula and a unit symbol are written the same in every language.  Translating
# them would be a mistake rather than an improvement, so they are not work.
SYMBOLS = {
    "Ca", "Mg", "Na", "Cl", "K", "Fe", "SO₄", "HCO₃", "CO₃", "NO₃", "NO₂", "pH",
    "L", "mL", "kg", "g", "mg", "L/kg", "g/L", "kg/L", "M/(mL·°P)", "°C", "°F", "°P",
    "%", "SG", "SRM", "EBC", "cm", "mm", "m", "min", "h", "ppm",
    # The file formats are named, not described, and keep their names everywhere.
    "BeerJSON", "BeerXML", "BeerSmith",
}


def keys_asked_for(defined: set[str]) -> dict[str, list[str]]:
    """Every message key the interface reads, and where it reads it."""
    found: dict[str, list[str]] = {}
    for path in sorted(SOURCE.rglob("*.rs")):
        for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
            # A key named in a comment is documentation, not a message anyone reads.
            if line.lstrip().startswith("//"):
                continue
            # Inside a formatted attribute the quotes are escaped -- `aria_label:
            # "{t!(\"brewday-step-name-label\", ...)}"` -- and the patterns below look for
            # a plain one.
            line = line.replace('\\"', '"')
            for pattern in (ASKED_RE, CALLED_RE, LABELLED_RE):
                for match in pattern.finditer(line):
                    found.setdefault(match.group(1), []).append(f"{path.relative_to(REPO)}:{number}")
            for match in BARE_RE.finditer(line):
                if match.group(1) in defined:
                    found.setdefault(match.group(1), []).append(f"{path.relative_to(REPO)}:{number}")
    return found


def keys_defined_in(catalogue: pathlib.Path) -> set[str]:
    """Every message one catalogue defines."""
    return set(DEFINED_RE.findall(catalogue.read_text(encoding="utf-8")))


def names_looked_up_by_text() -> set[str]:
    """The English names the interface resolves by their own text.

    A field label, an enumerated value, a unit and an editor's tab are looked up by what they
    say rather than by a key -- see `format::shown` and `generated/model_labels.rs`.  A
    literal that is one of those is already translated, so it is not work left to do.
    """
    table = SOURCE / "generated/model_labels.rs"
    if not table.is_file():
        return set()
    return set(re.findall(r'^\s*\("((?:[^"\\]|\\.)*)",\s*"[a-z0-9-]+"\),$', table.read_text(encoding="utf-8"), re.M))


def literals_left() -> list[tuple[str, str]]:
    """Strings still written into the markup, which a brewer would read untranslated."""
    left: list[tuple[str, str]] = []
    by_text = names_looked_up_by_text()
    for path in sorted(SOURCE.rglob("*.rs")):
        # Generated code is not written by hand and so is not work to do by hand; the model's
        # label table is English on purpose, being the thing the keys are looked up by.
        if path.name == "i18n.rs" or "generated" in path.parts:
            continue
        text = path.read_text(encoding="utf-8")
        # A test's fixtures and expectations are not shown to anyone, so they are not work.
        at_tests = text.find("#[cfg(test)]")
        if at_tests >= 0:
            text = text[:at_tests]
        # Comments are not shown to anyone either.  Emptied rather than removed, so that what
        # is left still falls on the line it came from.
        text = re.sub(r"^[ \t]*(?://|#\[|#!).*$", "", text, flags=re.M)
        # An `expect`/`unwrap_or_else` message explains a panic to whoever reads the log; it
        # is never drawn on a screen.
        text = re.sub(r"\.expect\(\s*\"(?:[^\"\\]|\\.)*\"\s*\)", ".expect()", text)
        for match in LITERAL_RE.finditer(text):
            value = " ".join(match.group(1).split())
            if len(value) < 2 or not re.search(r"[A-Za-z]", value):
                continue
            if value in SYMBOLS or value in by_text:
                continue
            # A leading arrow or bullet is decoration; what follows it is still prose.
            # Requiring a letter first missed every "← Recipes" in the interface.
            stripped_value = value.lstrip("←→↑↓•·-— ")
            if NOT_PROSE_RE.search(stripped_value):
                continue
            # A sentence is prose whatever it starts with: "amount received is not a number"
            # is a message a brewer reads, and insisting on a capital let it through.
            words = len(stripped_value.split())
            if not re.match(r"[A-Z0-9%(]", stripped_value) and words < 4:
                continue
            number = text.count("\n", 0, match.start()) + 1
            left.append((f"{path.relative_to(REPO)}:{number}", value))
    return left


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--todo", action="store_true", help="list the strings still to convert")
    args = parser.parse_args()

    english = CATALOGUES / "en.ftl"
    if not english.is_file():
        print(f"no English catalogue at {english.relative_to(REPO)}", file=sys.stderr)
        return 1

    defined = keys_defined_in(english)
    asked = keys_asked_for(defined)
    problems = 0

    for key in sorted(set(asked) - defined):
        for where in asked[key]:
            print(f"{where}: asks for `{key}`, which en.ftl does not define")
        problems += 1

    for key in sorted(defined - set(asked)):
        print(f"en.ftl: `{key}` is defined but nothing asks for it")
        problems += 1

    # The translated catalogues are measured against English rather than against the source:
    # a translator works from the English message, not from the Rust.
    for catalogue in sorted(CATALOGUES.glob("*.ftl")):
        if catalogue.name == "en.ftl":
            continue
        theirs = keys_defined_in(catalogue)
        for key in sorted(theirs - defined):
            print(f"{catalogue.name}: `{key}` is not an English message any more")
            problems += 1
        missing = len(defined - theirs)
        done = len(defined) - missing
        print(f"{catalogue.stem}: {done}/{len(defined)} messages ({100 * done // max(1, len(defined))}%)")

    left = literals_left()
    print(f"\n{len(asked)} messages in use, {len(defined)} defined, {len(left)} literals still to convert")
    if args.todo:
        for where, value in left:
            print(f"  {where}: {value}")

    if problems:
        print(f"{problems} problems", file=sys.stderr)
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
