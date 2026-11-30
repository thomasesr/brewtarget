# tools

Extractors and generators. They read the legacy Qt/C++ tree in [`../src/`](../src/) and write
machine-readable data into [`../schema/`](../schema/README.md), from which the Rust in
[`../rust/`](../rust/README.md) is generated.

Python 3, no dependencies beyond the standard library. Run them from the repository root.

## Why these exist

The port's governing rule is that **the legacy tree is the specification**. Where the Rust and
the C++ disagree, the C++ is right.

Most of what a brewing application knows is declarative — thirty-nine tables with their
columns and foreign keys, the spelling of every stored enum, the units and their conversion
factors, the field labels, the mappings for three file formats, twenty-four schema migrations.
Retyping that by hand is thousands of chances to introduce a difference nobody notices until
a database will not open. Extracting it means a mistake is a bug in one script, found once and
fixed once.

`cpputil.py` does the shared work: enough brace and comment awareness to pull declarations out
of C++ without pretending to be a parser.

## The extractors

Each reads `../src/` and writes one JSON file under `../schema/`.

| Script | Writes | Out of |
| --- | --- | --- |
| `extract-schema.py` | `v24.json` | `database/ObjectStoreTyped.cpp` — the tables, columns, keys |
| `extract-migrations.py` | `migrations.json` | `database/DatabaseSchemaHelper.cpp` |
| `extract-enums.py` | `enums.json` | `model/` — the enum-to-string mappings the database stores |
| `extract-labels.py` | `labels.json` | `model/`, `measurement/` — the names shown to people |
| `extract-units.py` | `units.json` | `measurement/` |
| `extract-calc-data.py` | `calculations.json` | `calculations/` — the reference data |
| `extract-formats.py` | `formats.json` | `serialization/` — BeerXML, BeerJSON, `.beer` |
| `extract-editors.py` | `editors.json` | `ui/*Editor.ui` **and** `src/editors/*Editor.cpp` — neither half is any use alone: the `.ui` knows the layout, the `.cpp` knows which property each field is bound to |
| `extract-test-data.py` | test fixtures | `unitTests/` — so the Rust tests assert the same values |

## The generators

| Script | Writes |
| --- | --- |
| `generate-model.py` | `bt-model`, `bt-store` and `bt-api`'s `src/generated/` — row structs, enums, repositories, CRUD routes |
| `import-translations.py` | `bt-ui/assets/i18n/*.ftl` and `bt-ui/src/generated/catalogues.rs` |

```sh
python3 tools/extract-schema.py --out schema/v24.json
python3 tools/generate-model.py
python3 tools/import-translations.py
```

Generated output is committed, so a plain `cargo build` needs no Python. Change an extractor,
re-run its generator, and commit both.

## The checkers

`check-i18n.py` is not a generator. It reads `en.ftl` and the interface that uses it and
reports what disagrees: a key asked for that nothing defines, a message defined that nothing
asks for, a translated catalogue carrying messages English has dropped. It also counts string
literals still written into the markup, which is the remaining work and is meant to stay at
zero.

```sh
python3 tools/check-i18n.py          # exits non-zero if the two have drifted
python3 tools/check-i18n.py --todo   # and lists the literals, if any are left
```

## A note on translations

`import-translations.py` matches on the English text, and takes only exact matches. A near
match — different punctuation, a dropped article — is how a translation ends up subtly wrong,
and a brewer cannot tell which ones to distrust. What does not match is left out and falls
back to English.

It also strips Qt's keyboard accelerators (`&Print`) and its doubled ampersands and percent
signs, none of which mean anything in a browser.

Running it again **fills gaps and leaves existing messages alone**, so a catalogue finished by
hand is not thrown away the next time it runs. Only text coming from a `.ts` file is escaped
for Fluent; a value already in a catalogue is Fluent source already, and escaping it twice
would turn `{ $name }` into literal braces.
