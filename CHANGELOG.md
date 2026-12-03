# Changelog

## 0.4.0

### Breaking changes

- **Merging an object into an array edits the array by index (PDT-4175).** When the existing
  value under a plain key is an array and the new value is an object, the object's keys are
  zero-based indices: `N` replaces or merges an item, `"N^"` and `"N^^"` insert before it,
  `"N--"` deletes it, `"N/"` truncates after it, and `"-^"` and `"-^^"` append. Before 0.4.0 the
  object replaced the array. Use `"key!"` to keep that behavior. See the README for the full
  rules.
- **Output dicts keep input key order.** Existing keys come first in their original order, then
  new keys in the order given. Before 0.4.0, keys were sorted. Keys in one object are also
  applied in the order given, so `{"x--": None, "x": 1}` now leaves `x` set to `1`, where
  sorting used to apply `x--` last. Dict equality is unaffected.

### Added

- Nested dicts may use `int` keys, which are converted to decimal strings (as in `json.dumps`).
  Top-level dicts passed to `merge()` still require `str` keys.
- `ValueError` for a malformed array index key, a non-list `"N^^"` or `"-^^"` value, or a dict
  that has both an int key and its decimal string, such as `2` and `"2"`.

## 0.3.2

- Upgrade PyO3 from 0.20 to 0.30.1 and raise the abi3 floor to Python 3.9. This fixes a leak of
  one dict per `merge()` call on Python 3.14.
- Test on Python 3.9 to 3.14 in CI and before each release.
