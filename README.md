# Artifact route

A read-only Rust command that maps artifact types to assembler, observer,
producer and packet-builder families from an index of JSON manifests.

```text
route image/photo --index INDEX.json --json
route image --index INDEX.json --layer artifact_quality --include-reference
```

Select the index explicitly or through `ROUTE_INDEX`. There is no built-in
machine directory. Layers are `artifact_quality`, `alignment` and `exploration`.
Type matching preserves equality, wildcard and slash-prefix matching in both
directions. Family order follows index and manifest order; repeated identifiers
replace their definition without moving their original position. Assembler
hand-offs resolve observers in encounter order, preserving duplicate references
and every non-null hand-off field. Layer filters apply to artifact draws, as in
the reference, and do not filter an assembler's declared observers.

Assemblers lacking declared hand-offs use their definition's Hand-offs Markdown
table. Ranges expand before individual tokens, observer identifiers deduplicate
within each prose row, and the result records that prose supplied the evidence.
Missing manifests or unresolved families appear as limits. Native diagnostics
for malformed JSON, inaccessible files and invalid command arguments differ
from Python exceptions. JSON compares structurally; object-key whitespace and
ordering are not part of the JSON contract. Prose output preserves line order.
Text uses the reference platform's line endings, including CRLF on Windows.
Integer extension fields retain arbitrary precision, including values beyond
unsigned 64-bit and below signed 64-bit ranges.
Manifest decoding uses the session Codec's ordered JSON parser. Numbers retain
their source text, every object key remains data, and object key order survives
projection. No serde_json arbitrary-precision feature or private tagged-number
convention is used. The Codec is pinned to a published revision. A bounded
container adapter preserves the reference's duplicate-key behavior (last value,
first key position) and the former 127-container nesting allowance when the
Codec's stricter container parser refuses those shapes. Scalar decoding still
uses the shared Codec; the adapter never assigns meaning to an object key.

```text
cargo test --locked
cargo build --release --locked
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
```

The executable is `target/release/route` (with `.exe` on Windows). Source behavior
is derived from machine-tools' `route.py` at revision
`29a234c3c5da37341c51cfff030b910055091924`. This repository does not switch or
install an existing launcher.
