# Changelog

## 0.4.0

### Breaking changes

- **Merging an object into an array edits the array (PDT-4175).** When the existing value under
  a plain key is an array and the new value is an object, each key picks an item and its suffix
  says what to do: `target` replaces or merges the item, `"target^"` and `"target^^"` insert
  before it, `"target--"` deletes it, `"target/"` truncates after it, and `"-^"` and `"-^^"`
  append. A target is a zero-based index (an int key or a canonical decimal string such as
  `"2"`) or a slug, which picks the first string item exactly equal to it. Targets resolve
  against the array before the merge step; out-of-range indices and unmatched slugs are
  ignored. Before 0.4.0 the object replaced the array. Use `"key!"` to keep that behavior. See
  the README for the full rules and the known slug limitation.
- **Output dicts keep input key order.** Existing keys come first in their original order, then
  new keys in the order given. Before 0.4.0, keys were sorted. Keys in one object are also
  applied in the order given, so `{"x--": None, "x": 1}` now leaves `x` set to `1`, where
  sorting used to apply `x--` last. Dict equality is unaffected.

### Added

- Nested dicts may use `int` keys, which are converted to decimal strings (as in `json.dumps`).
  Top-level dicts passed to `merge()` still require `str` keys.
- `ValueError` for a malformed array key (an empty target such as `""` or `"^"`, digits with
  leading zeros such as `"02"`, `-` followed by digits such as `"-1"`, or `-` without `^`/`^^`),
  a non-list `"target^^"` or `"-^^"` value, or a dict that has both an int key and its decimal
  string, such as `2` and `"2"`.

## 0.3.2

- Upgrade PyO3 from 0.20 to 0.30.1 and raise the abi3 floor to Python 3.9. This fixes a leak of
  one dict per `merge()` call on Python 3.14.
- Test on Python 3.9 to 3.14 in CI and before each release.
