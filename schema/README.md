# schema

What the legacy Qt/C++ tree knows, extracted into JSON so the Rust port can be generated from
it rather than transcribed by hand.

**Nothing here is written by hand.** Each file is produced by a script in
[`../tools/`](../tools/README.md), which reads [`../src/`](../src/) and names itself in the
file's `generated_by` field, along with the source files it read.

> Not to be confused with [`../schemas/`](../schemas/) — plural, upstream's — which holds the
> BeerXML XSD and the BeerJSON schema documents. This directory is the fork's own.

| File | What it describes | Written by |
| --- | --- | --- |
| `v24.json` | The 39 tables at schema version 24: columns, types, keys, enum mappings, and the three SQL dialects' native spellings | `extract-schema.py` |
| `migrations.json` | Every migration up to 24. Two of them are data transformations rather than DDL | `extract-migrations.py` |
| `enums.json` | How each enum is spelled in the database, which is not how it is spelled in code | `extract-enums.py` |
| `labels.json` | The name shown to people for each field, keyed `Class::property` | `extract-labels.py` |
| `units.json` | Units, their physical quantities, and the conversions between them | `extract-units.py` |
| `calculations.json` | The reference data the brewing arithmetic needs | `extract-calc-data.py` |
| `formats.json` | Field mappings for BeerXML, BeerJSON and `.beer`, in both directions | `extract-formats.py` |
| `editors.json` | The ingredient editor dialogs: their layout, and the property each field is bound to | `extract-editors.py` |

## Changing any of it

Change the extractor, not the JSON. Then re-run it, re-run `generate-model.py`, and commit
the extractor, the JSON and the generated Rust together — they are one change in three places,
and splitting them leaves the tree in a state where the generated code no longer matches what
produced it.

```sh
python3 tools/extract-schema.py --out schema/v24.json
python3 tools/generate-model.py
cargo test --workspace
```

The schema is the one part of this port that cannot drift quietly: a database written by the
Qt application has to keep opening here, and one written here has to keep opening there.
