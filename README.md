# JSON Multi Merge

A high-performance JSON merging library powered by Rust, featuring advanced merge rules and key
modifiers.

> **Breaking change in 0.4.0:** when the existing value under a plain key is an array and the
> new value is an object, the object's keys now edit the array, picking items by index or by
> slug (see [Merging an Object into an Array](#merging-an-object-into-an-array)). Before 0.4.0
> the object replaced the array. Use `key!` to keep replacing the array with the object. Output dicts also
> now keep input key order instead of being sorted. See [CHANGELOG.md](CHANGELOG.md).

## Features

- **Recursive Object Merging**: Deep merge nested JSON objects
- **Array Replacement**: Second object's arrays take precedence
- **Array Edits by Index or Slug**: An object merged into an array replaces, merges, inserts,
  deletes, truncates and appends items, picked by index or by matching string value
- **Key Modifiers**:
  - `key!` - Replace value instead of merging
  - `key--` - Remove this key from the result
  - `key-history` - Append list value instead of replacing
- **Type Conflict Resolution**: Last object's type wins, except an object merged into an array
- **Null Handling**: Treat null as a regular value
- **High Performance**: Rust backend for efficient deep merges

## Installation

```bash
pip install json-multi-merge
```

Requires Python 3.9 or newer. Wheels use the stable ABI (`abi3`) and are tested on Python 3.9
through 3.14.

## Development

Building needs Rust 1.85 or newer (required by PyO3 0.30).

```bash
pip install "maturin>=1.9,<2.0" pytest
maturin build --release --out dist && pip install dist/*.whl
cargo test
pytest tests
```

## Usage

## Variadic Input

The `merge` function now accepts any number of dictionary arguments:

```python
# Single dictionary
merge({"a": 1})

# Multiple dictionaries
merge({"a": 1}, {"b": 2}, {"c": 3})

# From a list (using unpacking)
dicts = [{"a": 1}, {"b": 2}]
merge(*dicts)

# Invalid usage (will raise TypeError)
merge({"a": 1}, [1, 2, 3])  # Second item is not a dict
merge("not a list")         # Not a list at all
```
### Basic Merge
```python
from json_multi_merge import merge

a = {"name": "Alice", "age": 30}
b = {"age": 31, "city": "Paris"}
result = merge(a, b)
# {'name': 'Alice', 'age': 31, 'city': 'Paris'}
```

### Nested Object Merging
```python
base = {
    "user": {
        "name": "Alice",
        "contact": {"email": "alice@example.com"}
    }
}
update = {
    "user": {
        "contact": {"phone": "555-1234"},
        "preferences": {"theme": "dark"}
    }
}
result = merge(base, update)
# {
#   "user": {
#     "name": "Alice",
#     "contact": {"email": "alice@example.com", "phone": "555-1234"},
#     "preferences": {"theme": "dark"}
#   }
# }
```

## Merging Multiple Objects

Merge any number of JSON objects sequentially:

```python
result = merge(
    {"base": 1},
    {"base": 2, "new!": "value"},
    {"base--": None, "final": True}
)
# Result: {'new': 'value', 'final': True}
```

### Batch Processing Example
```python
configs = [
    {"defaults": {"timeout": 30}},
    {"defaults": {"retries": 3}},
    {"defaults!": {"cache": "enabled"}},
    {"defaults--": {}, "environment": "prod"}
]

final_config = merge(*configs)
# Result: {'environment': 'prod'}
```

### Array Replacement
```python
base = {"tags": ["old"], "items": [1, 2]}
update = {"tags": ["new"], "items!": [3, 4]}
result = merge(base, update)
# {"tags": ["new"], "items": [3, 4]}
```

### Merging an Object into an Array

When the existing value under a plain key (one without a modifier) is an array and the new value
is an object, the object's keys pick items in the array and say what to do with them. A key picks
an item by **zero-based index** or by **slug** (the first string item equal to the key), and its
suffix selects the operation. Below, `target` is an index or a slug:

| Key | Operation |
| --- | --- |
| `target` | Replace that item. If the item and the value are both mergeable, merge the value into the item instead. |
| `"target^"` | Insert the value before that item. A list value is inserted as a single item. |
| `"target^^"` | Insert each element of the value, which must be a list, before that item. |
| `"target--"` | Delete that item. The value is ignored. |
| `"target/"` | Truncate the array immediately after that item. The value is ignored. |
| `"-^"`, `"-^^"` | Append the value (`-^`) or each element of a list value (`-^^`) to the end of the *resulting* array. Truncation and deletions never affect appends. |

```python
config = {
    "data": {"rating": 3},
    "debug": {"level": 1},
    "plugins": ["basic", "medium", "advanced", "legend", {"custom": 123}, "extra"],
    "temp_data": {"key": "value"}
}

update = {
    "data": {"source": "user"},
    "debug!": {"format": "verbose"},
    "plugins": {
        "1--": None,
        2: "pro",
        8: "watcher",
        "3^": "expert",
        4: {"name": "plug1"},
        "4/": None,
        "-^^": ["supergenius", "deity"]
    },
    "temp_data--": None
}

result = merge(config, update)
# {
#     "data": {"rating": 3, "source": "user"},
#     "debug": {"format": "verbose"},
#     "plugins": [
#         "basic",
#         "pro",
#         "expert",
#         "legend",
#         {"custom": 123, "name": "plug1"},
#         "supergenius",
#         "deity"
#     ]
# }
```

In `plugins`, item 1 (`"medium"`) was deleted, item 2 (`"advanced"`) was replaced with `"pro"`,
`"expert"` was inserted before item 3 (`"legend"`), the object in item 4 was merged with
`{"name": "plug1"}`, the array was truncated after item 4 (dropping `"extra"`), and
`"supergenius"` and `"deity"` were appended. `"watcher"` was ignored because index 8 is out of
bounds for the original indices 0 to 5.

**The same update with slugs**

Slug keys pick string items by value, so this `plugins` update gives the **same** `result`:

```python
update["plugins"] = {
    "medium--": None,
    "advanced": "pro",
    8: "watcher",
    "legend^": "expert",
    4: {"name": "plug1"},
    "4/": None,
    "-^^": ["supergenius", "deity"]
}
```

`"medium--"` deletes the first string item equal to `"medium"` (item 1), `"advanced"` replaces
item 2, and `"legend^"` inserts before item 3. Item 4 is an object, so it can only be picked by
index.

**Keys and targets**

- To parse a key, strip one suffix from its end, checking `^^`, then `^`, then `--`, then `/`.
  What remains is the target. `-` with `^` or `^^` is the append target.
- **Index:** an int key (from a Python dict) or a canonical non-negative decimal string such as
  `"0"`, `"2"` or `"17"`. `2` and `"2"` are the same index, and a dict that has both raises
  `ValueError`.
- **Slug:** any other non-empty string target. It picks the **first** item in the array that is a
  string exactly equal to the slug: case-sensitive, with no trimming or normalization. Objects,
  arrays, numbers, booleans and null never match a slug.
- Targets always resolve against the array as it was before this merge step, and every key is
  resolved before any operation is applied, so earlier operations never shift what a later key
  refers to. With `merge(a, b, c)`, `c`'s targets resolve against the array as `b` left it, not
  against `a`'s original.
- An index outside `0` to `len - 1` (including `"len^"`; use `"-^"` to append) or a slug with no
  matching string item is silently ignored.
- `ValueError` is raised for an empty target (`""`, `"^"`), digits with leading zeros (`"02"`),
  `-` followed by digits (`"-1"`, or the int key `-1`), `-` with no suffix or a suffix other than
  `^` or `^^`, and a non-list value for `^^`.
- **Known limitation:** a string item that is all digits (such as `"12"`), or that ends with `^`,
  `--` or `/`, can't be picked by slug, because its key would parse as an index or as a suffix.
  Use its index instead.

**Interactions**

These apply once keys are resolved to indices, so a slug and an index that pick the same item
behave exactly like two keys on the same index. That is not an error.

- Operations at or before the truncation point apply. Replacing, merging or inserting before an
  index after it is ignored. With several `/` keys, the smallest resolved index wins.
- Inserting before a deleted item still works: the inserted values take its place.
- If one item has both a bare key and `--`, delete wins. For example, `"medium--"` plus
  `1: "x"` deletes `"medium"`.
- If one item has two bare keys (a slug and an index), the later key in the object wins.
- `/` combines with a bare key, `--` or an insert on the same item. For example, `2` plus
  `"2/"` replaces item 2 and then truncates after it.
- Several inserts on one item (`^` and `^^`, by index or slug) appear in the object's key order.
  Appends also follow key order.

**Mergeable types**

- A dict merged into a dict item merges recursively under the usual rules.
- An object merged into an item that is itself an array applies these rules recursively.
- Anything else replaces the item, including a list into a list.
- Inserted and replacing objects have their own key modifiers applied, as with `key!`. List
  values are inserted as given.

**Other modifiers are unchanged**

- `"key!": {...}` still replaces the array with the object.
- `key--` still removes the key.
- `key-history` keeps its behavior; these rules apply only to plain keys.
- Index-like and slug-like keys merged into an object (not an array) are ordinary object keys.

### Key Modifiers
**Replace (!) and Omit (--)**
```python
config = {
    "debug": True,
    "plugins": ["basic"],
    "temp_data": {"key": "value"}
}
update = {
    "debug!": False,
    "plugins--": None,
    "temp_data--": {"key": "value"}
}
result = merge(config, update)
# {"debug": False}
```

### Deeply Nested Modifiers
```python
base = {
    "system": {
        "settings": {
            "logging": {"level": "info"},
            "backups": {"enabled": False}
        }
    }
}
update = {
    "system!": {
        "settings--": {"logging": {"level": "info"}},
        "new_settings": {"cache_size": "256MB"}
    }
}
result = merge(base, update)
# {
#   "system": {
#     "new_settings": {"cache_size": "256MB"}
#   }
# }
```

### Type Conflicts
```python
base = {"data": {"values": [1, 2, 3]}}
update = {"data": "invalid"}
result = merge(base, update)
# {"data": "invalid"}
```

### Null Handling
```python
base = {"user": None}
update = {"user!": {"name": "Bob"}}
result = merge(base, update)
# {"user": {"name": "Bob"}}
```

## API Reference

### `merge(*objs: dict) -> dict`
Merges any number of JSON objects, left to right, according to the rules:
1. Objects are merged recursively
2. Arrays are replaced, except that an object merged into an array edits it by index or slug
   (see [Merging an Object into an Array](#merging-an-object-into-an-array))
3. Key modifiers change merge behavior:
   - `key!`: Replace value completely
   - `key--`: Remove key from result
   - `key-history`: Append a list to an existing list
4. Last object's value type wins in other conflicts
5. Output dicts keep input key order: existing keys first, then new keys in the order given

Raises `TypeError` if an argument is not a dict, a value has an unsupported type, or a key is
not a `str`. Nested dicts may also use `int` keys, which are converted to decimal strings (as in
`json.dumps`) so that they can address array items. Raises `ValueError` for a malformed array
key (empty target, leading zeros, `-` followed by digits, or `-` without `^`/`^^`), a non-list
`^^` value, or a dict that has both an int key and its decimal string.

## Performance

The Rust implementation provides significant performance benefits for:
- Large JSON documents (10k+ elements)
- Deeply nested structures (10+ levels)
- Batch processing operations

```python
# Benchmark example (1k nested objects)
import timeit
setup = '''
import json_multi_merge
base = {"data": {"nested": {"value": 1}}}
update = {"data": {"nested": {"value!": 2}}}
'''
print(timeit.timeit('json_multi_merge.merge(base, update)', setup, number=10000))
# Typical result: ~0.8 seconds (vs ~4.2 seconds for pure Python equivalent)
```

## License

MIT License - See [LICENSE](LICENSE) for details.
