# Local JSON Schema dependencies

These are pinned MIT sources from `jsonschema-rs` revision
`fe0cbd3546801b24ab9dc2ff423cbc8b1f6e8a1e`. The original crates.io archive
SHA-256 values (before replacing their lock entries with paths) are:

- `jsonschema` 0.63.1: `f048e101172edb2c5f0351d7e3bc3796ac89b7f150e64b0cbd20dd82215b2160`
- `referencing` 0.63.1: `f768339da7ef756decd99f3c6ada0c0ffdc0a7522c37032916bed80db94d0b5c`

Each directory keeps the published library, bundled schemas, manifests,
VCS metadata, README and LICENSE. The archive locks, external test and
benchmark trees and their `[[test]]`/`[[bench]]` manifest targets are omitted.
They are dependencies rather than workspace members. Build the enclosing
workspace with `cargo build --release --locked --offline`.

The stock eager registry can fail before returning a resolver. Its error URI
alone cannot distinguish an external reference from a permitted empty
reference under a different base. `referencing/src/registry/build.rs` adds a
borrowed local inspection mode to the same resource crawl. It neither retrieves
resources nor promotes the preparer's document-relative deferred pointers.
`jsonschema/src/compiler/inspection.rs` (exported via `compiler.rs` and `lib.rs`)
uses the compiler's actual resource, dialect, vocabulary and reference
transitions to visit schema objects before strict compilation. Only the core
`tool_schema` module defines the tool reference policy. A successful visit is
not validation: each caller must still build the original schema offline.

`referencing/src/anchor.rs` keeps the resolved resource URI when entering a
dynamic anchor. Applying its relative `$id` again would change the base of
recursive references (for example, `strict/base/` to `strict/base/base/`).

When updating, compare the changed files with the corresponding verified
archives, reassess keyword dispatch and resolver semantics, and run the MCP,
View and plugin `schema_context_contract` tests plus their containing suites.
Remove the two Cargo patches together with the caller of the local inspection
API once equivalent upstream support is available; restore registry checksums
for the selected versions and requalify the lock and binaries.
