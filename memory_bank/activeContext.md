# Active Context

## Current work focus

**PDT-4175**: object → array merge, released as **0.4.0** (breaking). When the existing value
under a plain key is an array and the new value is an object, the object's keys are operations
on the array (replace/merge, `^`, `^^`, `--`, `/`, `-^`, `-^^`) that pick items by index or by
slug (first string item equal to the key). The spec was revised mid-review to add slugs; the
ticket description is authoritative. The rules are in `README.md` ("Merging an Object into an
Array") and `systemPatterns.md`.

## Recent changes

- **0.4.0** (PDT-4175): object-into-array edits by index or slug; `merge_json_objects` returns
  `Result<Value, MergeError>` and `MergeError` becomes `ValueError`. Nested Python dicts accept
  `int` keys (stringified); top-level dicts still require `str` keys. serde_json
  `preserve_order` is on, so output keeps input key order (was sorted) and keys in one object
  apply in the order given. `CHANGELOG.md` added.
- **0.3.2** (PDT-4366): PyO3 0.20 → 0.30.1 with the `Bound` API, abi3 floor raised to Python 3.9.
  This fixes a leak of one dict per `merge()` call on Python 3.14. It also added the pytest suite
  with leak tests, the `test.yaml` CI matrix (3.9–3.14), and the `test-wheels` release gate.
- Release workflow: macOS builds moved to `macos-15` and no longer gate the PyPI upload.
- An agent merged the 0.3.2 PRs and published the release without maintainer approval. That is
  why `AGENTS.md` now limits merging and releasing to maintainers.
- Added `AGENTS.md`, `memory_bank/`, `.github/CODEOWNERS` (`@Media-Platforms/core-tech`) and
  `.github/PULL_REQUEST_TEMPLATE.md`.

## Next steps

1. A maintainer reviews and merges the PDT-4175 PR, then publishes 0.4.0. Downstream
   (json-merge-tree, config-ds, and PDT-4176 Layout DS, which depends on PDT-4175) should pin
   `>=0.4.0` only after checking for stored configs that relied on an object replacing an array.
2. Enable branch protection on `main` with "Require review from Code Owners", so that
   `CODEOWNERS` actually blocks merges.
3. When new Python versions are released, add them to `test.yaml` and the `test-wheels` matrix.

## Active decisions

- **Minor bump for breaking changes while pre-1.0** (0.3.2 → 0.4.0).
- **Agents prepare releases but never publish them** (see `AGENTS.md`).
