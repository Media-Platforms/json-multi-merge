import gc
import sys

import pytest

from json_multi_merge import merge

LEAK_ITERATIONS = 1000


def test_no_arguments():
    assert merge() == {}


def test_single_argument():
    assert merge({"a": 1}) == {"a": 1}


def test_basic_merge():
    assert merge({"a": 1, "b": 2}, {"b": 3, "c": 4}) == {"a": 1, "b": 3, "c": 4}


def test_variadic_merge():
    assert merge({"a": 1}, {"b": 2}, {"c": 3}) == {"a": 1, "b": 2, "c": 3}


def test_nested_merge():
    base = {"user": {"name": "Alice", "contact": {"email": "alice@example.com"}}}
    update = {"user": {"contact": {"phone": "555-1234"}, "preferences": {"theme": "dark"}}}
    assert merge(base, update) == {
        "user": {
            "name": "Alice",
            "contact": {"email": "alice@example.com", "phone": "555-1234"},
            "preferences": {"theme": "dark"},
        }
    }


def test_lists_are_replaced():
    assert merge({"tags": ["old"], "items": [1, 2]}, {"tags": ["new"], "items!": [3, 4]}) == {
        "tags": ["new"],
        "items": [3, 4],
    }


def test_omit_modifier():
    assert merge({"keep": 1, "remove_me": 2}, {"remove_me--": 3, "new_key": 4}) == {
        "keep": 1,
        "new_key": 4,
    }


def test_replace_modifier():
    base = {"config": {"debug": False, "plugins": ["basic"]}}
    update = {"config!": {"production": True, "plugins": ["advanced"]}}
    assert merge(base, update) == {"config": {"production": True, "plugins": ["advanced"]}}


def test_nested_modifiers():
    base = {"system": {"settings": {"logging": {"level": "info"}}}}
    update = {"system!": {"settings--": {}, "new_settings": {"cache_size": "256MB"}}}
    assert merge(base, update) == {"system": {"new_settings": {"cache_size": "256MB"}}}


def test_history_appends_lists():
    assert merge({"logs-history": [1, 2]}, {"logs-history": [3, 4]}) == {
        "logs-history": [1, 2, 3, 4]
    }


def test_history_with_non_list_replaces():
    assert merge({"logs-history": [1, 2]}, {"logs-history": "not a list"}) == {
        "logs-history": "not a list"
    }


def test_value_types_round_trip():
    value = {"s": "x", "i": -7, "big": 2**62, "f": 1.5, "t": True, "f2": False, "n": None}
    result = merge(value)
    assert result == value
    assert type(result["t"]) is bool
    assert type(result["i"]) is int
    assert type(result["f"]) is float


def test_type_conflict_last_wins():
    assert merge({"data": {"values": [1, 2, 3]}}, {"data": "invalid"}) == {"data": "invalid"}


def test_inputs_are_not_mutated():
    a = {"a": {"x": 1}}
    b = {"a": {"y": 2}, "b--": None}
    merge(a, b)
    assert a == {"a": {"x": 1}}
    assert b == {"a": {"y": 2}, "b--": None}


@pytest.mark.parametrize("bad", [[1, 2, 3], "not a dict", 1, None])
def test_non_dict_input_raises_type_error(bad):
    with pytest.raises(TypeError, match="All inputs must be dictionaries"):
        merge({"a": 1}, bad)


def test_unsupported_value_type_raises_type_error():
    with pytest.raises(TypeError, match="Unsupported type"):
        merge({"a": object()})


def test_non_string_key_raises_type_error():
    with pytest.raises(TypeError):
        merge({1: "a"})


LETTERS = ["a", "b", "c", "d", "e"]


def apply(array, ops):
    return merge({"k": array}, {"k": ops})["k"]


TICKET_CONFIG = {
    "data": {"rating": 3},
    "debug": {"level": 1},
    "plugins": ["basic", "medium", "advanced", "legend", {"custom": 123}, "extra"],
    "temp_data": {"key": "value"},
}

TICKET_RESULT = {
    "data": {"rating": 3, "source": "user"},
    "debug": {"format": "verbose"},
    "plugins": [
        "basic",
        "pro",
        "expert",
        "legend",
        {"custom": 123, "name": "plug1"},
        "supergenius",
        "deity",
    ],
}


def ticket_update(plugins):
    return {
        "data": {"source": "user"},
        "debug!": {"format": "verbose"},
        "plugins": plugins,
        "temp_data--": None,
    }


def test_object_into_array_ticket_example():
    update = ticket_update({
        "1--": None,
        2: "pro",
        8: "watcher",
        "3^": "expert",
        4: {"name": "plug1"},
        "4/": None,
        "-^^": ["supergenius", "deity"],
    })
    assert merge(TICKET_CONFIG, update) == TICKET_RESULT


def test_object_into_array_ticket_slug_example():
    update = ticket_update({
        "medium--": None,
        "advanced": "pro",
        8: "watcher",
        "legend^": "expert",
        4: {"name": "plug1"},
        "4/": None,
        "-^^": ["supergenius", "deity"],
    })
    assert merge(TICKET_CONFIG, update) == TICKET_RESULT


def test_array_replace_item():
    assert apply(LETTERS, {1: "B"}) == ["a", "B", "c", "d", "e"]


def test_array_replace_merges_dict_into_dict_item():
    assert apply([{"x": 1, "y": {"z": 1}}], {0: {"y": {"w": 2}, "x--": None}}) == [
        {"y": {"z": 1, "w": 2}}
    ]


def test_array_replace_applies_ops_to_nested_array_item():
    assert apply([["a", "b", "c"], "x"], {0: {1: "B", "0--": None, "-^": "d"}}) == [
        ["B", "c", "d"],
        "x",
    ]


def test_array_replace_list_into_list_item_replaces():
    assert apply([[1, 2], "x"], {0: [3]}) == [[3], "x"]


def test_array_replace_non_mergeable_item_replaces():
    assert apply(["a", {"x": 1}, ["l"]], {0: {"y": 1, "z--": 2}, 1: "s", 2: 5}) == [
        {"y": 1},
        "s",
        5,
    ]


def test_array_insert_before():
    assert apply(LETTERS, {"2^": "X"}) == ["a", "b", "X", "c", "d", "e"]


def test_array_insert_list_as_single_item():
    assert apply(["a", "b"], {"1^": [1, 2]}) == ["a", [1, 2], "b"]


def test_array_insert_each():
    assert apply(["a", "b"], {"1^^": [1, 2]}) == ["a", 1, 2, "b"]


@pytest.mark.parametrize("key", ["1^^", "-^^", "99^^", "nomatch^^"])
@pytest.mark.parametrize("value", ["x", 1, None, {"a": 1}])
def test_array_insert_each_requires_list(key, value):
    with pytest.raises(ValueError, match="must be a list"):
        apply(LETTERS, {key: value})


def test_array_delete_ignores_value():
    assert apply(LETTERS, {"1--": {"any": "thing"}}) == ["a", "c", "d", "e"]


def test_array_truncate_ignores_value():
    assert apply(LETTERS, {"1/": ["any"]}) == ["a", "b"]


def test_array_append_one():
    assert apply(["a"], {"-^": [1, 2]}) == ["a", [1, 2]]


def test_array_append_each():
    assert apply(["a"], {"-^^": [1, 2]}) == ["a", 1, 2]


def test_array_appends_unaffected_by_truncate_and_delete():
    assert apply(LETTERS, {"-^": "Y", "0/": None, "0--": None, "-^^": ["Z"]}) == ["Y", "Z"]


def test_array_append_to_empty_array():
    assert apply([], {"-^": 1, 0: "ignored"}) == [1]


def test_array_appends_keep_key_order():
    assert apply([], {"-^^": [1, 2], "-^": 3}) == [1, 2, 3]
    assert apply([], {"-^": 3, "-^^": [1, 2]}) == [3, 1, 2]


def test_array_int_and_string_keys_are_equivalent():
    assert apply(LETTERS, {1: "B"}) == apply(LETTERS, {"1": "B"})
    assert apply(LETTERS, {0: "A", "1": "B"}) == ["A", "B", "c", "d", "e"]


@pytest.mark.parametrize("ops", [{2: "x", "2": "y"}, {"0": "x", 0: "y"}])
def test_array_int_and_string_key_for_same_index_raise(ops):
    with pytest.raises(ValueError, match="both int key"):
        apply(LETTERS, ops)


def test_array_index_zero_is_valid():
    assert apply(LETTERS, {0: "A"}) == ["A", "b", "c", "d", "e"]


def test_array_indices_refer_to_original_array():
    assert apply(LETTERS, {"0--": None, 1: "B", "1^": "X", 3: "D"}) == ["X", "B", "c", "D", "e"]


def test_array_variadic_indices_refer_to_previous_step():
    assert merge({"k": ["a", "b", "c"]}, {"k": {"0--": None}}, {"k": {0: "B"}}) == {
        "k": ["B", "c"]
    }


def test_array_out_of_bounds_ignored():
    ops = {
        2: "x",
        "2^": "x",
        "2^^": ["x"],
        "2--": None,
        "2/": None,
        99: "x",
        2**70: "x",
        "99999999999999999999999999": "x",
    }
    assert apply(["a", "b"], ops) == ["a", "b"]


@pytest.mark.parametrize("key", ["", "^", "^^", "--", "/"])
def test_array_empty_target_raises(key):
    with pytest.raises(ValueError, match="Invalid array key .*empty"):
        apply(LETTERS, {key: 1})


@pytest.mark.parametrize("key", ["01", "02", "00", "007^", "01--", "02/", "00^^"])
def test_array_leading_zero_index_raises(key):
    with pytest.raises(ValueError, match="Invalid array key .*leading zeros"):
        apply(LETTERS, {key: 1})


@pytest.mark.parametrize("key", [-1, -12, "-1", "-0", "-01", "-1^", "-12^^", "-3--", "-4/"])
def test_array_negative_index_raises(key):
    with pytest.raises(ValueError, match="Invalid array key .*negative"):
        apply(LETTERS, {key: 1})


@pytest.mark.parametrize("key", ["-", "---", "-/"])
def test_array_dash_without_append_suffix_raises(key):
    with pytest.raises(ValueError, match=r"Invalid array key .*must be followed by \^ or \^\^"):
        apply(LETTERS, {key: 1})


def test_array_malformed_key_raises_even_with_valid_keys():
    with pytest.raises(ValueError, match='"01"'):
        apply(LETTERS, {0: "A", "c": "C", "01": 1})


def test_array_nested_malformed_key_raises():
    with pytest.raises(ValueError, match="Invalid array key"):
        merge({"a": {"b": [[1]]}}, {"a": {"b": {0: {"-1": 1}}}})


def test_array_slug_replace_item():
    assert apply(LETTERS, {"b": "B"}) == ["a", "B", "c", "d", "e"]


def test_array_slug_replace_with_object_applies_modifiers():
    assert apply(["a", "b"], {"b": {"x": 1, "y--": 2}}) == ["a", {"x": 1}]


def test_array_slug_insert_before():
    assert apply(LETTERS, {"c^": [1, 2]}) == ["a", "b", [1, 2], "c", "d", "e"]


def test_array_slug_insert_each():
    assert apply(LETTERS, {"c^^": [1, 2]}) == ["a", "b", 1, 2, "c", "d", "e"]


@pytest.mark.parametrize("key", ["c^^", "nomatch^^"])
def test_array_slug_insert_each_requires_list(key):
    with pytest.raises(ValueError, match="must be a list"):
        apply(LETTERS, {key: "x"})


def test_array_slug_delete():
    assert apply(LETTERS, {"b--": "ignored"}) == ["a", "c", "d", "e"]


def test_array_slug_truncate():
    assert apply(LETTERS, {"b/": "ignored"}) == ["a", "b"]


def test_array_slug_picks_first_of_duplicates():
    assert apply(["x", "a", "x", "x"], {"x": "X", "x^": "I"}) == ["I", "X", "a", "x", "x"]
    assert apply(["x", "a", "x"], {"x--": None}) == ["a", "x"]


def test_array_slug_never_matches_non_string_items():
    array = [{"x": 1}, ["x"], True, None, 1.5, {"a": "x"}, "x"]
    ops = {"x": "X", "True--": None, "true--": None, "None--": None, "1.5--": None, "a--": None}
    assert apply(array, ops) == [{"x": 1}, ["x"], True, None, 1.5, {"a": "x"}, "X"]


def test_array_slug_is_exact_and_case_sensitive():
    assert apply(["Medium", " medium", "medium ", "medium"], {"medium": "M"}) == [
        "Medium", " medium", "medium ", "M",
    ]
    assert apply(["medium", " medium"], {" medium": "S"}) == ["medium", "S"]


def test_array_unmatched_slug_ignored():
    ops = {"zz": 1, "zz^": 2, "zz^^": [3], "zz--": None, "zz/": None}
    assert apply(LETTERS, ops) == LETTERS
    assert apply([], {"a": 1, "-^": "z"}) == ["z"]


@pytest.mark.parametrize(
    "key",
    [" 2", "2 ", "\t2", "3x", "2.0", "+2", "1e3", "\uff12", "-x", "foo", "2!", "2-", "-^-"],
)
def test_array_non_index_strings_are_slugs(key):
    assert apply(["a", key, "b"], {key: "hit"}) == ["a", "hit", "b"]


def test_array_slug_target_keeps_inner_suffix_characters():
    assert apply(["2^", "2-", "2/"], {"2^^^": ["A"], "2---": None, "2//": None}) == [
        "A", "2^", "2/",
    ]


def test_array_slug_known_limitation():
    array = ["12", "a^", "b--", "c/", "a", "b", "c"]
    ops = {"12": "X", "a^": "Y", "b--": None, "c/": None}
    assert apply(array, ops) == ["12", "a^", "b--", "c/", "Y", "a", "c"]


def test_array_slug_and_index_same_item_delete_wins():
    array = ["basic", "medium", "advanced"]
    assert apply(array, {"medium--": None, 1: "x"}) == ["basic", "advanced"]
    assert apply(array, {1: "x", "medium--": None}) == ["basic", "advanced"]


def test_array_slug_and_index_same_item_inserts_keep_key_order():
    assert apply(["a", "b"], {"b^": "X", "1^^": ["Y", "Z"], "b^^": ["W"]}) == [
        "a", "X", "Y", "Z", "W", "b",
    ]


def test_array_slug_and_index_smallest_truncation_wins():
    assert apply(LETTERS, {"d/": None, "1/": None}) == ["a", "b"]
    assert apply(LETTERS, {"3/": None, "b/": None}) == ["a", "b"]


def test_array_slug_and_index_truncate_with_replace():
    assert apply(LETTERS, {"c": "C", "2/": None}) == ["a", "b", "C"]


def test_array_slug_and_index_bare_keys_last_wins():
    assert apply(LETTERS, {"b": "slug", 1: "index"}) == ["a", "index", "c", "d", "e"]
    assert apply(LETTERS, {1: "index", "b": "slug"}) == ["a", "slug", "c", "d", "e"]


def test_array_slugs_resolve_against_before_merge_array():
    ops = {"a--": None, "b^": "a", "a^": "z", "new--": None, "-^": "new", "c": "C"}
    assert apply(["a", "b", "c"], ops) == ["z", "a", "b", "C", "new"]


def test_array_variadic_slugs_resolve_against_previous_step():
    assert merge(
        {"k": ["a", "b"]},
        {"k": {"a--": None, "-^": "c"}},
        {"k": {"a": "A", "c": "C", "b^": "x"}},
    ) == {"k": ["x", "b", "C"]}


def test_array_slug_in_nested_array_item():
    assert apply([["x", "y"], "z"], {0: {"y--": None, "x^": "w"}}) == [["w", "x"], "z"]


def test_array_ops_after_truncation_ignored():
    ops = {"1/": None, 0: "A", "1^": "X", 2: "C", "3^": "Y", "4--": None}
    assert apply(LETTERS, ops) == ["A", "X", "b"]


def test_array_smallest_truncation_wins():
    assert apply(LETTERS, {"3/": None, "1/": None, "2/": None}) == ["a", "b"]


def test_array_insert_before_deleted_item():
    assert apply(LETTERS, {"1--": None, "1^": "X", "1^^": ["Y", "Z"]}) == [
        "a", "X", "Y", "Z", "c", "d", "e",
    ]


def test_array_delete_wins_over_replace():
    assert apply(LETTERS, {1: "B", "1--": None}) == ["a", "c", "d", "e"]
    assert apply(LETTERS, {"1--": None, 1: "B"}) == ["a", "c", "d", "e"]


def test_array_truncate_with_replace_on_same_index():
    assert apply(LETTERS, {2: "C", "2/": None}) == ["a", "b", "C"]


def test_array_truncate_with_delete_on_same_index():
    assert apply(LETTERS, {"2/": None, "2--": None}) == ["a", "b"]


def test_array_truncate_with_insert_on_same_index():
    assert apply(LETTERS, {"2/": None, "2^": "X"}) == ["a", "b", "X", "c"]


def test_array_inserts_at_one_index_keep_key_order():
    assert apply(["a", "b"], {"1^^": ["Y", "Z"], "1^": "X"}) == ["a", "Y", "Z", "X", "b"]
    assert apply(["a", "b"], {"1^": "X", "1^^": ["Y", "Z"]}) == ["a", "X", "Y", "Z", "b"]


def test_array_empty_object_leaves_array_unchanged():
    assert apply(LETTERS, {}) == LETTERS


def test_array_inserted_object_modifiers_applied():
    assert apply(["a"], {"0^": {"x!": 1, "y--": 2}, "-^": {"z": 3}}) == [{"x": 1}, "a", {"z": 3}]


def test_replace_modifier_replaces_array_with_object():
    assert merge({"plugins": ["a", "b"]}, {"plugins!": {"0": "x", "1--": None}}) == {
        "plugins": {"0": "x"}
    }


def test_omit_modifier_removes_array():
    assert merge({"plugins": ["a"], "k": 1}, {"plugins--": {0: "x"}}) == {"k": 1}


def test_history_key_object_still_replaces_array():
    assert merge({"logs-history": [1, 2]}, {"logs-history": {"0": 9}}) == {
        "logs-history": {"0": 9}
    }


def test_index_like_keys_into_object_are_object_keys():
    assert merge({"k": {"1": "a", "2": "b"}}, {"k": {"1--": None, "-^": "c"}}) == {
        "k": {"2": "b", "-^": "c"}
    }


def test_nested_int_keys_become_strings():
    assert merge({"k": {}}, {"k": {1: "a"}}) == {"k": {"1": "a"}}


@pytest.mark.parametrize("key", [True, 1.5])
def test_nested_non_str_non_int_key_raises_type_error(key):
    with pytest.raises(TypeError):
        merge({"k": [1]}, {"k": {key: "a"}})


def test_key_order_follows_inputs():
    result = merge({"z": 1, "a": 2, "m": 3}, {"a--": None, "b": 4, "z": 5})
    assert list(result) == ["z", "m", "b"]


def test_keys_in_one_object_apply_in_order():
    assert merge({"x": 0}, {"x--": None, "x": 1}) == {"x": 1}
    assert merge({"x": 0}, {"x": 1, "x--": None}) == {}


def test_array_inputs_are_not_mutated():
    a = {"k": ["a", {"x": 1}]}
    b = {"k": {"0--": None, 1: {"y": 2}, "-^": "z"}}
    merge(a, b)
    assert a == {"k": ["a", {"x": 1}]}
    assert b == {"k": {"0--": None, 1: {"y": 2}, "-^": "z"}}


def _marked_dicts(marker):
    # Each dict holds a list so the garbage collector keeps tracking it.
    return [
        obj for obj in gc.get_objects()
        if type(obj) is dict and obj.get("leak_marker") == marker
    ]


@pytest.mark.parametrize("arg_count", [1, 2, 3])
def test_merge_does_not_leak_dicts(arg_count):
    marker = [f"leak-check-{arg_count}"]

    gc.collect()
    for _ in range(LEAK_ITERATIONS):
        merge(*[{"leak_marker": marker, "n": [i]} for i in range(arg_count)])
    gc.collect()
    leaked = len(_marked_dicts(marker))

    assert leaked == 0, f"{leaked} dicts leaked over {LEAK_ITERATIONS} calls"


@pytest.mark.parametrize("arg_count", [1, 2, 3])
def test_merge_does_not_hold_input_references(arg_count):
    inputs = [{"nested": {"n": [i]}} for i in range(arg_count)]
    refcounts_before = [sys.getrefcount(obj) for obj in inputs]

    for _ in range(LEAK_ITERATIONS):
        merge(*inputs)

    assert [sys.getrefcount(obj) for obj in inputs] == refcounts_before


@pytest.mark.parametrize(
    "ops",
    [{0: {"n": [1]}, "1^": {"n": [2]}, "-^^": [{"n": [3]}]}, {0: "x", "-1": 1}],
    ids=["array-ops", "value-error"],
)
def test_array_ops_do_not_leak(ops):
    marker = [f"leak-check-{len(ops)}"]
    base = {"k": [{"leak_marker": marker}, {"leak_marker": marker}]}
    refcounts_before = [sys.getrefcount(base), sys.getrefcount(ops)]

    gc.collect()
    for _ in range(LEAK_ITERATIONS):
        try:
            merge(base, {"k": ops})
        except ValueError:
            pass
    gc.collect()

    assert len(_marked_dicts(marker)) == 2
    assert [sys.getrefcount(base), sys.getrefcount(ops)] == refcounts_before
