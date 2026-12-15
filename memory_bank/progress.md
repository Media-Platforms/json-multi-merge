# Progress

## Current status

| Area | Status |
| --- | --- |
| `merge()` with `--`, `!`, `-history` modifiers | Production / stable |
| Object → array edits by index or slug (PDT-4175) | 0.4.0, awaiting maintainer release |
| Python 3.14 support (no per-call leak) | Fixed in 0.3.2 |
| Rust unit tests + pytest suite | Enforced in CI |
| CI matrix Python 3.9–3.14 | `test.yaml` and release `test-wheels` |
| AGENTS.md + memory bank + CODEOWNERS + PR template | Added (PDT-4366; version stays 0.3.2) |
| Branch protection on `main` | Not enabled (maintainer action) |

## What works

- Variadic deep merge of dicts, with a new dict returned on every call
- Key modifiers, object-into-array edits (index or slug) and type-conflict resolution, documented in
  `README.md`; release notes in `CHANGELOG.md`
- `TypeError` for non-dict arguments, unsupported value types and non-`str` keys (nested dicts
  may also use `int` keys)
- `ValueError` for malformed array keys (empty target, leading zeros, `-` plus digits, `-`
  without `^`/`^^`), non-list `^^` values, and an int key plus its
  decimal string in one dict
- abi3 wheels for Linux, Windows and macOS, plus an sdist, published to PyPI on GitHub release

## What is not in scope

- No hierarchy walking or database access (that is json-merge-tree)
- No support for non-JSON Python types (datetime, Decimal, sets, and so on)
- No free-threaded (`abi3t` / 3.14t) wheels

## Known documentation gaps

- None tracked. (The README API reference now shows the variadic `merge(*objs)` signature.)

## Version history note

The version is declared in **`Cargo.toml`** and **`pyproject.toml`**, which must match.
Publishing a GitHub release runs `release.yaml` and uploads to public PyPI. Only maintainers
publish releases.

| Version | Notes |
| --- | --- |
| 0.3.1 | PyO3 0.20, `cp37-abi3`. Leaks on Python 3.14. |
| 0.3.2 | PyO3 0.30.1, `cp39-abi3`. Leak fixed; CI 3.9–3.14. Docs/guardrails (AGENTS.md, memory bank, CODEOWNERS, PR template) land on this version without a separate release. |
| 0.4.0 | **Breaking** (PDT-4175): an object merged into an array edits it (items picked by index or slug) instead of replacing it; output keeps input key order instead of sorting. See `CHANGELOG.md`. |
