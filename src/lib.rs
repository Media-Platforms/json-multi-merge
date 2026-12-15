use pyo3::prelude::*;
use pyo3::types::{PyBool, PyDict, PyInt, PyList, PyTuple};
use pyo3::exceptions::{PyTypeError, PyValueError};
use serde_json::{Map, Value};

#[pyfunction(signature = (*objs))]
fn merge<'py>(objs: &Bound<'py, PyTuple>) -> PyResult<Bound<'py, PyAny>> {
    let py = objs.py();
    let mut merged = Value::Object(Map::new());

    if objs.is_empty() {
        return json_to_py_object(py, &merged);
    }

    for obj in objs.iter() {
        let dict = obj
            .cast::<PyDict>()
            .map_err(|_| PyTypeError::new_err("All inputs must be dictionaries"))?;

        // A top-level dict always merges into an object, never into an array, so its keys
        // can't be array indices and must be strings.
        let current = py_dict_to_json(dict, false)?;
        merged = merge_json_objects(&merged, &current)?;
    }

    json_to_py_object(py, &merged)
}

#[derive(Debug, PartialEq)]
struct MergeError(String);

impl From<MergeError> for PyErr {
    fn from(err: MergeError) -> PyErr {
        PyValueError::new_err(err.0)
    }
}

type MergeResult = Result<Value, MergeError>;

#[derive(Debug)]
enum Action {
    Omit,
    Replace,
    Merge,
    Append,
}

fn process_key(key: &str) -> (String, Action) {
    if let Some(base) = key.strip_suffix("--") {
        (base.to_string(), Action::Omit)
    } else if let Some(base) = key.strip_suffix('!') {
        (base.to_string(), Action::Replace)
    } else if key.ends_with("-history") {
        (key.to_string(), Action::Append)
    } else {
        (key.to_string(), Action::Merge)
    }
}

fn merge_json_objects(a: &Value, b: &Value) -> MergeResult {
    match b {
        Value::Object(b_obj) => {
            let mut base = match a {
                Value::Object(a_obj) => a_obj.clone(),
                _ => Map::new(),
            };

            for (raw_key, b_val) in b_obj {
                let (base_key, action) = process_key(raw_key);

                match action {
                    Action::Omit => {
                        base.shift_remove(&base_key);
                    },
                    Action::Replace => {
                        let replaced = merge_json_objects(&Value::Null, b_val)?;
                        base.insert(base_key, replaced);
                    },
                    Action::Append => {
                        let existing = base.get(&base_key).unwrap_or(&Value::Null);

                        match (existing, b_val) {
                            (Value::Array(existing_arr), Value::Array(new_arr)) => {
                                let mut combined = existing_arr.clone();
                                combined.extend(new_arr.clone());
                                base.insert(base_key, Value::Array(combined));
                            },
                            (Value::Null, Value::Array(new_arr)) => {
                                base.insert(base_key, Value::Array(new_arr.clone()));
                            },
                            _ => {
                                let merged = merge_json_objects(existing, b_val)?;
                                base.insert(base_key, merged);
                            }
                        }
                    },
                    Action::Merge => {
                        let existing = base.get(&base_key).unwrap_or(&Value::Null);
                        let merged = merge_value(existing, b_val)?;
                        base.insert(base_key, merged);
                    }
                }
            }
            Ok(Value::Object(base))
        },
        Value::Array(_) => Ok(b.clone()),
        _ => Ok(b.clone()),
    }
}

/// Merges `b` into `a` under a plain key or into an array item: an object merged into an
/// array mutates the array by index, and anything else follows `merge_json_objects`.
fn merge_value(a: &Value, b: &Value) -> MergeResult {
    match (a, b) {
        (Value::Array(arr), Value::Object(ops)) => apply_array_ops(arr, ops),
        _ => merge_json_objects(a, b),
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum ArrayOp {
    Replace,
    InsertOne,
    InsertEach,
    Delete,
    Truncate,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Target<'a> {
    Index(usize),
    Slug(&'a str),
    End,
}

fn is_ascii_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// Splits an array key into its target and operation: one suffix (`^^`, `^`, `--` or `/`,
/// checked in that order) is stripped, and the rest is `-` (append), a canonical decimal
/// index, or a slug.
fn parse_array_key(key: &str) -> Result<(Target<'_>, ArrayOp), MergeError> {
    let invalid = |reason: &str| MergeError(format!("Invalid array key {key:?}: {reason}"));

    let (target, op) = if let Some(target) = key.strip_suffix("^^") {
        (target, ArrayOp::InsertEach)
    } else if let Some(target) = key.strip_suffix('^') {
        (target, ArrayOp::InsertOne)
    } else if let Some(target) = key.strip_suffix("--") {
        (target, ArrayOp::Delete)
    } else if let Some(target) = key.strip_suffix('/') {
        (target, ArrayOp::Truncate)
    } else {
        (key, ArrayOp::Replace)
    };

    if target == "-" {
        return match op {
            ArrayOp::InsertOne | ArrayOp::InsertEach => Ok((Target::End, op)),
            _ => Err(invalid("\"-\" appends and must be followed by ^ or ^^")),
        };
    }
    if target.is_empty() {
        return Err(invalid("the target before the suffix is empty"));
    }
    if target.strip_prefix('-').is_some_and(is_ascii_digits) {
        return Err(invalid("negative indices are not allowed"));
    }
    if is_ascii_digits(target) {
        if target.len() > 1 && target.starts_with('0') {
            return Err(invalid("indices can't have leading zeros"));
        }
        // Only overflow can fail here, and an index that large is out of bounds for any array.
        let index = target.parse().unwrap_or(usize::MAX);
        return Ok((Target::Index(index), op));
    }
    Ok((Target::Slug(target), op))
}

/// Applies the operations in `ops` to `arr`. Every target (index or slug) resolves against
/// `arr` as given, not against the array as it changes.
fn apply_array_ops(arr: &[Value], ops: &Map<String, Value>) -> MergeResult {
    let len = arr.len();
    let mut replacements: Vec<Option<&Value>> = vec![None; len];
    let mut deleted = vec![false; len];
    let mut inserts: Vec<Vec<Value>> = vec![Vec::new(); len];
    let mut appends = Vec::new();
    let mut last_kept = len.checked_sub(1);

    for (key, val) in ops {
        let (target, op) = parse_array_key(key)?;
        let items = match op {
            ArrayOp::InsertOne => vec![merge_json_objects(&Value::Null, val)?],
            ArrayOp::InsertEach => match val {
                Value::Array(values) => values.clone(),
                _ => {
                    return Err(MergeError(format!(
                        "Value for array key {key:?} must be a list, got {}",
                        json_type_name(val)
                    )))
                }
            },
            _ => Vec::new(),
        };

        let i = match target {
            Target::End => {
                appends.extend(items);
                continue;
            }
            Target::Index(i) if i < len => i,
            Target::Index(_) => continue,
            Target::Slug(slug) => match arr.iter().position(|item| item.as_str() == Some(slug)) {
                Some(i) => i,
                None => continue,
            },
        };
        match op {
            ArrayOp::Replace => replacements[i] = Some(val),
            ArrayOp::Delete => deleted[i] = true,
            ArrayOp::Truncate => last_kept = last_kept.map(|last| last.min(i)),
            ArrayOp::InsertOne | ArrayOp::InsertEach => inserts[i].extend(items),
        }
    }

    let kept = last_kept.map_or(0, |last| last + 1);
    let mut result = Vec::with_capacity(kept + appends.len());
    for (i, item) in arr.iter().enumerate().take(kept) {
        result.append(&mut inserts[i]);
        if deleted[i] {
            continue;
        }
        result.push(match replacements[i] {
            Some(val) => merge_value(item, val)?,
            None => item.clone(),
        });
    }
    result.extend(appends);
    Ok(Value::Array(result))
}

fn json_type_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "bool",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "list",
        Value::Object(_) => "dict",
    }
}

/// Converts a dict to a JSON object. With `allow_int_keys`, int keys become their decimal
/// strings (as in `json.dumps`) so that they can address array items.
fn py_dict_to_json(dict: &Bound<'_, PyDict>, allow_int_keys: bool) -> PyResult<Value> {
    let mut map = Map::new();
    for (key, value) in dict.iter() {
        let key_str = if allow_int_keys
            && key.is_instance_of::<PyInt>()
            && !key.is_instance_of::<PyBool>()
        {
            key.str()?.extract::<String>()?
        } else {
            key.extract::<String>()?
        };
        // Two str keys can't collide, so a collision means an int key and its decimal string.
        if map.contains_key(&key_str) {
            return Err(PyValueError::new_err(format!(
                "Dict has both int key {key_str} and string key '{key_str}'"
            )));
        }
        let value_json = py_object_to_json(&value)?;
        map.insert(key_str, value_json);
    }
    Ok(Value::Object(map))
}

fn py_object_to_json(obj: &Bound<'_, PyAny>) -> PyResult<Value> {
    if let Ok(dict) = obj.cast::<PyDict>() {
        py_dict_to_json(dict, true)
    } else if let Ok(list) = obj.cast::<PyList>() {
        let mut arr = Vec::new();
        for item in list.iter() {
            arr.push(py_object_to_json(&item)?);
        }
        Ok(Value::Array(arr))
    } else if let Ok(s) = obj.extract::<String>() {
        Ok(Value::String(s))
    } else if let Ok(b) = obj.extract::<bool>() {
        Ok(Value::Bool(b))
    } else if let Ok(i) = obj.extract::<i64>() {
        Ok(Value::Number(i.into()))
    } else if let Ok(f) = obj.extract::<f64>() {
        serde_json::Number::from_f64(f)
            .map(Value::Number)
            .ok_or_else(|| PyErr::new::<pyo3::exceptions::PyValueError, _>("Invalid float"))
    } else if obj.is_none() {
        Ok(Value::Null)
    } else {
        Err(PyErr::new::<pyo3::exceptions::PyTypeError, _>(
            "Unsupported type",
        ))
    }
}

fn json_to_py_object<'py>(py: Python<'py>, value: &Value) -> PyResult<Bound<'py, PyAny>> {
    Ok(match value {
        Value::Null => py.None().into_bound(py),
        Value::Bool(b) => b.into_pyobject(py)?.to_owned().into_any(),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i.into_pyobject(py)?.into_any()
            } else if let Some(f) = n.as_f64() {
                f.into_pyobject(py)?.into_any()
            } else {
                return Err(PyErr::new::<pyo3::exceptions::PyValueError, _>(
                    "Invalid number",
                ));
            }
        }
        Value::String(s) => s.into_pyobject(py)?.into_any(),
        Value::Array(arr) => {
            let py_list = PyList::empty(py);
            for item in arr {
                py_list.append(json_to_py_object(py, item)?)?;
            }
            py_list.into_any()
        }
        Value::Object(obj) => {
            let py_dict = PyDict::new(py);
            for (k, v) in obj {
                py_dict.set_item(k, json_to_py_object(py, v)?)?;
            }
            py_dict.into_any()
        }
    })
}

#[pymodule]
fn json_multi_merge(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(merge, m)?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn merge_ok(a: &Value, b: &Value) -> Value {
        merge_json_objects(a, b).expect("merge failed")
    }

    #[test]
    fn test_basic_merge() {
        let a = json!({"a": 1, "b": 2});
        let b = json!({"b": 3, "c": 4});
        let merged = merge_ok(&a, &b);
        assert_eq!(merged, json!({"a": 1, "b": 3, "c": 4}));
    }

    #[test]
    fn test_variadic_merge() {
        let a = json!({"a": 1});
        let b = json!({"b": 2});
        let c = json!({"c": 3});

        let merged = merge_ok(&merge_ok(&a, &b), &c);
        assert_eq!(merged, json!({"a": 1, "b": 2, "c": 3}));
    }

    #[test]
    fn test_single_argument() {
        let a = json!({"a": 1});
        let merged = merge_ok(&Value::Object(Map::new()), &a);
        assert_eq!(merged, a);
    }

    #[test]
    fn test_empty_input() {
        assert_eq!(merge_ok(&Value::Null, &Value::Null), Value::Null);
    }

    #[test]
    fn test_three_level_merge() {
        let objs = vec![
            json!({"config": {"debug": true}}),
            json!({"config": {"port": 8080}}),
            json!({"config!": {"production": true}}),
        ];
        let merged = objs.into_iter().fold(Value::Null, |acc, x| merge_ok(&acc, &x));
        assert_eq!(merged, json!({"config": {"production": true}}));
    }

    #[test]
    fn test_nested_merge() {
        let a = json!({
            "user": {
                "name": "Alice",
                "address": {"city": "Paris"}
            }
        });
        let b = json!({
            "user": {
                "age": 30,
                "address": {"country": "France"}
            }
        });
        let expected = json!({
            "user": {
                "name": "Alice",
                "age": 30,
                "address": {"city": "Paris", "country": "France"}
            }
        });
        assert_eq!(merge_ok(&a, &b), expected);
    }

    #[test]
    fn test_array_replacement() {
        let a = json!({"items": [1, 2], "tags": ["old"]});
        let b = json!({"items": [3, 4], "tags!": ["new"]});
        let merged = merge_ok(&a, &b);
        assert_eq!(merged["items"], json!([3, 4]));
        assert_eq!(merged["tags"], json!(["new"]));
    }

    #[test]
    fn test_omit_modifier() {
        let a = json!({"keep": 1, "remove_me": 2});
        let b = json!({"remove_me--": 3, "new_key": 4});
        let merged = merge_ok(&a, &b);
        assert_eq!(merged, json!({"keep": 1, "new_key": 4}));
    }

    #[test]
    fn test_replace_modifier() {
        let a = json!({
            "config": {
                "debug": false,
                "plugins": ["basic"]
            }
        });
        let b = json!({
            "config!": {
                "production": true,
                "plugins": ["advanced"]
            }
        });
        let expected = json!({
            "config": {
                "production": true,
                "plugins": ["advanced"]
            }
        });
        assert_eq!(merge_ok(&a, &b), expected);
    }

    #[test]
    fn test_nested_modifiers() {
        let a = json!({"user": {"name": "Alice"}});
        let b = json!({"user!": {"meta--": {"id": 123}, "role": "admin"}});
        let merged = merge_ok(&a, &b);
        assert_eq!(merged["user"], json!({"role": "admin"}));
    }

    #[test]
    fn test_complex_modifiers() {
        let a = json!({"a": {"c": [1, 2]}});
        let b = json!({"a!": {"b": {"new": 2}, "c--": [3, 4]}});
        let merged = merge_ok(&a, &b);
        assert_eq!(merged["a"], json!({"b": {"new": 2}}));
    }

    #[test]
    fn test_deeply_nested_structures() {
        let b = json!({
            "level1": {
                "level2!": {
                    "level3": {
                        "update!": {"b": 2},
                        "new": "value"
                    }
                }
            }
        });
        let merged = merge_ok(&Value::Null, &b);
        assert_eq!(
            merged["level1"]["level2"]["level3"],
            json!({"update": {"b": 2}, "new": "value"})
        );
    }

    #[test]
    fn test_deeply_nested_structures_2() {
        let a = json!({
            "level1": {
                "level2": {
                    "level3": {
                        "keep": "original",
                        "update": {"a": 1}
                    }
                }
            }
        });
        let b = json!({
            "level1": {
                "level2!": {
                    "level3": {
                        "update!": {"b": 2},
                        "new": "value"
                    }
                }
            }
        });
        let expected = json!({
            "level1": {
                "level2": {
                    "level3": {
                        "update": {"b": 2},
                        "new": "value"
                    }
                }
            }
        });
        assert_eq!(merge_ok(&a, &b), expected);
    }

    #[test]
    fn test_edge_cases() {
        assert_eq!(merge_ok(&json!({}), &json!({})), json!({}));

        let a = json!({"key": null});
        let b = json!({"key!": "value"});
        assert_eq!(merge_ok(&a, &b), json!({"key": "value"}));

        let a = json!({"key": {"nested": 1}});
        let b = json!({"key": [1, 2, 3]});
        assert_eq!(merge_ok(&a, &b), json!({"key": [1, 2, 3]}));
    }

    #[test]
    fn test_history_append() {
        let a = json!({"logs-history": [1, 2]});
        let b = json!({"logs-history": [3, 4]});
        let merged = merge_ok(&a, &b);
        assert_eq!(merged["logs-history"], json!([1, 2, 3, 4]));
    }

    #[test]
    fn test_history_append_empty() {
        let a = json!({"logs-history": []});
        let b = json!({"logs-history": [1, 2]});
        let merged = merge_ok(&a, &b);
        assert_eq!(merged["logs-history"], json!([1, 2]));
    }

    #[test]
    fn test_history_append_new_key() {
        let a = json!({});
        let b = json!({"logs-history": [1, 2]});
        let merged = merge_ok(&a, &b);
        assert_eq!(merged["logs-history"], json!([1, 2]));
    }

    #[test]
    fn test_history_append_type_mismatch() {
        let a = json!({"logs-history": "not an array"});
        let b = json!({"logs-history": [1, 2]});
        let merged = merge_ok(&a, &b);
        assert_eq!(merged["logs-history"], json!([1, 2]));
    }

    #[test]
    fn test_history_append_wrong_new_type() {
        let a = json!({"logs-history": [1, 2]});
        let b = json!({"logs-history": "not an array"});
        let merged = merge_ok(&a, &b);
        assert_eq!(merged["logs-history"], "not an array");
    }

    #[test]
    fn test_history_append_with_other_keys() {
        let a = json!({"logs-history": [1, 2], "count": 2});
        let b = json!({"logs-history": [3, 4], "count": 4});
        let merged = merge_ok(&a, &b);
        assert_eq!(merged["logs-history"], json!([1, 2, 3, 4]));
        assert_eq!(merged["count"], 4);
    }

    fn merge_err(a: &Value, b: &Value) -> String {
        merge_json_objects(a, b).expect_err("merge should fail").0
    }

    fn apply(arr: Value, ops: Value) -> Value {
        merge_ok(&json!({"k": arr}), &json!({"k": ops}))["k"].clone()
    }

    fn apply_err(arr: Value, ops: Value) -> String {
        merge_err(&json!({"k": arr}), &json!({"k": ops}))
    }

    fn letters() -> Value {
        json!(["a", "b", "c", "d", "e"])
    }

    #[test]
    fn test_array_ticket_example() {
        let config = json!({
            "data": {"rating": 3},
            "debug": {"level": 1},
            "plugins": ["basic", "medium", "advanced", "legend", {"custom": 123}, "extra"],
            "temp_data": {"key": "value"}
        });
        let update = json!({
            "data": {"source": "user"},
            "debug!": {"format": "verbose"},
            "plugins": {
                "1--": null,
                "2": "pro",
                "8": "watcher",
                "3^": "expert",
                "4": {"name": "plug1"},
                "4/": null,
                "-^^": ["supergenius", "deity"]
            },
            "temp_data--": null
        });
        assert_eq!(
            merge_ok(&config, &update),
            json!({
                "data": {"rating": 3, "source": "user"},
                "debug": {"format": "verbose"},
                "plugins": [
                    "basic",
                    "pro",
                    "expert",
                    "legend",
                    {"custom": 123, "name": "plug1"},
                    "supergenius",
                    "deity"
                ]
            })
        );
    }

    #[test]
    fn test_array_replace_item() {
        assert_eq!(apply(letters(), json!({"1": "B"})), json!(["a", "B", "c", "d", "e"]));
    }

    #[test]
    fn test_array_replace_merges_dict_into_dict_item() {
        assert_eq!(
            apply(json!([{"x": 1, "y": {"z": 1}}]), json!({"0": {"y": {"w": 2}, "x--": null}})),
            json!([{"y": {"z": 1, "w": 2}}])
        );
    }

    #[test]
    fn test_array_replace_applies_ops_to_nested_array_item() {
        assert_eq!(
            apply(json!([["a", "b", "c"], "x"]), json!({"0": {"1--": null, "-^": "d"}})),
            json!([["a", "c", "d"], "x"])
        );
    }

    #[test]
    fn test_array_replace_list_into_list_item_replaces() {
        assert_eq!(apply(json!([[1, 2], "x"]), json!({"0": [3]})), json!([[3], "x"]));
    }

    #[test]
    fn test_array_replace_non_mergeable_item_replaces() {
        assert_eq!(
            apply(json!(["a", {"x": 1}, ["l"]]), json!({"0": {"y": 1, "z--": 2}, "1": "s", "2": 5})),
            json!([{"y": 1}, "s", 5])
        );
    }

    #[test]
    fn test_array_insert_before() {
        assert_eq!(apply(letters(), json!({"2^": "X"})), json!(["a", "b", "X", "c", "d", "e"]));
    }

    #[test]
    fn test_array_insert_list_as_single_item() {
        assert_eq!(apply(json!(["a", "b"]), json!({"1^": [1, 2]})), json!(["a", [1, 2], "b"]));
    }

    #[test]
    fn test_array_insert_each() {
        assert_eq!(apply(json!(["a", "b"]), json!({"1^^": [1, 2]})), json!(["a", 1, 2, "b"]));
    }

    #[test]
    fn test_array_insert_each_requires_list() {
        for val in [json!("x"), json!(1), json!(null), json!({"a": 1})] {
            let err = apply_err(letters(), json!({"1^^": val}));
            assert!(err.contains("\"1^^\"") && err.contains("must be a list"), "{err}");
        }
    }

    #[test]
    fn test_array_delete_ignores_value() {
        assert_eq!(apply(letters(), json!({"1--": {"any": "thing"}})), json!(["a", "c", "d", "e"]));
    }

    #[test]
    fn test_array_truncate_ignores_value() {
        assert_eq!(apply(letters(), json!({"1/": ["any"]})), json!(["a", "b"]));
    }

    #[test]
    fn test_array_append_one() {
        assert_eq!(apply(json!(["a"]), json!({"-^": [1, 2]})), json!(["a", [1, 2]]));
    }

    #[test]
    fn test_array_append_each() {
        assert_eq!(apply(json!(["a"]), json!({"-^^": [1, 2]})), json!(["a", 1, 2]));
    }

    #[test]
    fn test_array_append_each_requires_list() {
        let err = apply_err(letters(), json!({"-^^": "x"}));
        assert!(err.contains("\"-^^\"") && err.contains("must be a list"), "{err}");
    }

    #[test]
    fn test_array_appends_unaffected_by_truncate_and_delete() {
        assert_eq!(
            apply(letters(), json!({"-^": "Y", "0/": null, "0--": null, "-^^": ["Z"]})),
            json!(["Y", "Z"])
        );
    }

    #[test]
    fn test_array_append_to_empty_array() {
        assert_eq!(apply(json!([]), json!({"-^": 1, "0": "ignored"})), json!([1]));
    }

    #[test]
    fn test_array_appends_keep_key_order() {
        assert_eq!(
            apply(json!([]), json!({"-^^": [1, 2], "-^": 3})),
            json!([1, 2, 3])
        );
        assert_eq!(
            apply(json!([]), json!({"-^": 3, "-^^": [1, 2]})),
            json!([3, 1, 2])
        );
    }

    #[test]
    fn test_array_index_zero_is_valid() {
        assert_eq!(apply(letters(), json!({"0": "A"})), json!(["A", "b", "c", "d", "e"]));
    }

    #[test]
    fn test_array_indices_refer_to_original_array() {
        assert_eq!(
            apply(letters(), json!({"0--": null, "1": "B", "1^": "X", "3": "D"})),
            json!(["X", "B", "c", "D", "e"])
        );
    }

    #[test]
    fn test_array_variadic_indices_refer_to_previous_step() {
        let steps = [
            json!({"k": ["a", "b", "c"]}),
            json!({"k": {"0--": null}}),
            json!({"k": {"0": "B"}}),
        ];
        let merged = steps.iter().fold(json!({}), |acc, x| merge_ok(&acc, x));
        assert_eq!(merged, json!({"k": ["B", "c"]}));
    }

    #[test]
    fn test_array_out_of_bounds_ignored() {
        assert_eq!(
            apply(
                json!(["a", "b"]),
                json!({
                    "2": "x",
                    "2^": "x",
                    "2^^": ["x"],
                    "2--": null,
                    "2/": null,
                    "99": "x",
                    "99999999999999999999999999": "x"
                })
            ),
            json!(["a", "b"])
        );
    }

    fn assert_key_error(key: &str, reason: &str) {
        let err = apply_err(letters(), json!({key: 1}));
        assert!(err.starts_with(&format!("Invalid array key {key:?}")), "{key:?}: {err}");
        assert!(err.contains(reason), "{key:?}: {err}");
    }

    #[test]
    fn test_array_empty_target_raises() {
        for key in ["", "^", "^^", "--", "/"] {
            assert_key_error(key, "empty");
        }
    }

    #[test]
    fn test_array_leading_zero_index_raises() {
        for key in ["01", "02", "00", "007^", "01--", "02/", "00^^"] {
            assert_key_error(key, "leading zeros");
        }
    }

    #[test]
    fn test_array_negative_index_raises() {
        for key in ["-1", "-0", "-01", "-1^", "-12^^", "-3--", "-4/"] {
            assert_key_error(key, "negative");
        }
    }

    #[test]
    fn test_array_dash_without_append_suffix_raises() {
        for key in ["-", "---", "-/"] {
            assert_key_error(key, "must be followed by ^ or ^^");
        }
    }

    #[test]
    fn test_array_malformed_key_raises_even_with_valid_keys() {
        let err = apply_err(letters(), json!({"0": "A", "c": "C", "01": 1}));
        assert!(err.contains("\"01\""), "{err}");
    }

    #[test]
    fn test_array_nested_malformed_key_raises() {
        let err = merge_err(&json!({"a": {"b": [[1]]}}), &json!({"a": {"b": {"0": {"-1": 1}}}}));
        assert!(err.contains("\"-1\""), "{err}");
    }

    #[test]
    fn test_array_slug_ticket_example_matches_index_example() {
        let config = json!({
            "data": {"rating": 3},
            "debug": {"level": 1},
            "plugins": ["basic", "medium", "advanced", "legend", {"custom": 123}, "extra"],
            "temp_data": {"key": "value"}
        });
        let by_slug = json!({
            "data": {"source": "user"},
            "debug!": {"format": "verbose"},
            "plugins": {
                "medium--": null,
                "advanced": "pro",
                "8": "watcher",
                "legend^": "expert",
                "4": {"name": "plug1"},
                "4/": null,
                "-^^": ["supergenius", "deity"]
            },
            "temp_data--": null
        });
        let by_index = json!({
            "data": {"source": "user"},
            "debug!": {"format": "verbose"},
            "plugins": {
                "1--": null,
                "2": "pro",
                "8": "watcher",
                "3^": "expert",
                "4": {"name": "plug1"},
                "4/": null,
                "-^^": ["supergenius", "deity"]
            },
            "temp_data--": null
        });
        assert_eq!(merge_ok(&config, &by_slug), merge_ok(&config, &by_index));
        assert_eq!(
            merge_ok(&config, &by_slug)["plugins"],
            json!(["basic", "pro", "expert", "legend", {"custom": 123, "name": "plug1"}, "supergenius", "deity"])
        );
    }

    #[test]
    fn test_array_slug_replace_item() {
        assert_eq!(apply(letters(), json!({"b": "B"})), json!(["a", "B", "c", "d", "e"]));
    }

    #[test]
    fn test_array_slug_replace_with_object_applies_modifiers() {
        assert_eq!(
            apply(json!(["a", "b"]), json!({"b": {"x": 1, "y--": 2}})),
            json!(["a", {"x": 1}])
        );
    }

    #[test]
    fn test_array_slug_insert_before() {
        assert_eq!(apply(letters(), json!({"c^": [1, 2]})), json!(["a", "b", [1, 2], "c", "d", "e"]));
    }

    #[test]
    fn test_array_slug_insert_each() {
        assert_eq!(apply(letters(), json!({"c^^": [1, 2]})), json!(["a", "b", 1, 2, "c", "d", "e"]));
    }

    #[test]
    fn test_array_slug_insert_each_requires_list() {
        for key in ["c^^", "nomatch^^"] {
            let err = apply_err(letters(), json!({key: "x"}));
            assert!(err.contains("must be a list"), "{err}");
        }
    }

    #[test]
    fn test_array_slug_delete() {
        assert_eq!(apply(letters(), json!({"b--": "ignored"})), json!(["a", "c", "d", "e"]));
    }

    #[test]
    fn test_array_slug_truncate() {
        assert_eq!(apply(letters(), json!({"b/": "ignored"})), json!(["a", "b"]));
    }

    #[test]
    fn test_array_slug_picks_first_of_duplicates() {
        assert_eq!(
            apply(json!(["x", "a", "x", "x"]), json!({"x": "X", "x^": "I"})),
            json!(["I", "X", "a", "x", "x"])
        );
        assert_eq!(apply(json!(["x", "a", "x"]), json!({"x--": null})), json!(["a", "x"]));
    }

    #[test]
    fn test_array_slug_never_matches_non_string_items() {
        let arr = json!([{"x": 1}, ["x"], true, null, 1.5, {"a": "x"}, "x"]);
        assert_eq!(
            apply(arr, json!({"x": "X", "true--": null, "null--": null, "1.5--": null, "a--": null})),
            json!([{"x": 1}, ["x"], true, null, 1.5, {"a": "x"}, "X"])
        );
    }

    #[test]
    fn test_array_slug_is_exact_and_case_sensitive() {
        assert_eq!(
            apply(json!(["Medium", " medium", "medium ", "medium"]), json!({"medium": "M"})),
            json!(["Medium", " medium", "medium ", "M"])
        );
        assert_eq!(
            apply(json!(["medium", " medium"]), json!({" medium": "S"})),
            json!(["medium", "S"])
        );
    }

    #[test]
    fn test_array_unmatched_slug_ignored() {
        assert_eq!(
            apply(letters(), json!({"zz": 1, "zz^": 2, "zz^^": [3], "zz--": null, "zz/": null})),
            letters()
        );
        assert_eq!(apply(json!([]), json!({"a": 1, "-^": "z"})), json!(["z"]));
    }

    #[test]
    fn test_array_non_index_strings_are_slugs() {
        let keys = [
            " 2", "2 ", "\t2", "3x", "2.0", "+2", "1e3", "\u{ff12}", "-x", "foo", "2!", "2-", "-^-",
        ];
        for key in keys {
            assert_eq!(
                apply(json!(["a", key, "b"]), json!({key: "hit"})),
                json!(["a", "hit", "b"]),
                "{key:?}"
            );
        }
    }

    #[test]
    fn test_array_slug_target_keeps_inner_suffix_characters() {
        assert_eq!(
            apply(json!(["2^", "2-", "2/"]), json!({"2^^^": ["A"], "2---": null, "2//": null})),
            json!(["A", "2^", "2/"])
        );
    }

    #[test]
    fn test_array_slug_known_limitation() {
        assert_eq!(
            apply(json!(["12", "a^", "b--", "c/", "a", "b", "c"]), json!({"12": "X", "a^": "Y", "b--": null, "c/": null})),
            json!(["12", "a^", "b--", "c/", "Y", "a", "c"])
        );
    }

    #[test]
    fn test_array_slug_and_index_same_item_delete_wins() {
        let arr = json!(["basic", "medium", "advanced"]);
        assert_eq!(apply(arr.clone(), json!({"medium--": null, "1": "x"})), json!(["basic", "advanced"]));
        assert_eq!(apply(arr, json!({"1": "x", "medium--": null})), json!(["basic", "advanced"]));
    }

    #[test]
    fn test_array_slug_and_index_same_item_inserts_keep_key_order() {
        assert_eq!(
            apply(json!(["a", "b"]), json!({"b^": "X", "1^^": ["Y", "Z"], "b^^": ["W"]})),
            json!(["a", "X", "Y", "Z", "W", "b"])
        );
    }

    #[test]
    fn test_array_slug_and_index_smallest_truncation_wins() {
        assert_eq!(apply(letters(), json!({"d/": null, "1/": null})), json!(["a", "b"]));
        assert_eq!(apply(letters(), json!({"3/": null, "b/": null})), json!(["a", "b"]));
    }

    #[test]
    fn test_array_slug_and_index_truncate_with_replace() {
        assert_eq!(apply(letters(), json!({"c": "C", "2/": null})), json!(["a", "b", "C"]));
    }

    #[test]
    fn test_array_slug_and_index_bare_keys_last_wins() {
        assert_eq!(apply(letters(), json!({"b": "slug", "1": "index"})), json!(["a", "index", "c", "d", "e"]));
        assert_eq!(apply(letters(), json!({"1": "index", "b": "slug"})), json!(["a", "slug", "c", "d", "e"]));
    }

    #[test]
    fn test_array_slugs_resolve_against_before_merge_array() {
        assert_eq!(
            apply(
                json!(["a", "b", "c"]),
                json!({"a--": null, "b^": "a", "a^": "z", "new--": null, "-^": "new", "c": "C"})
            ),
            json!(["z", "a", "b", "C", "new"])
        );
    }

    #[test]
    fn test_array_variadic_slugs_resolve_against_previous_step() {
        let steps = [
            json!({"k": ["a", "b"]}),
            json!({"k": {"a--": null, "-^": "c"}}),
            json!({"k": {"a": "A", "c": "C", "b^": "x"}}),
        ];
        let merged = steps.iter().fold(json!({}), |acc, x| merge_ok(&acc, x));
        assert_eq!(merged, json!({"k": ["x", "b", "C"]}));
    }

    #[test]
    fn test_array_slug_in_nested_array_item() {
        assert_eq!(
            apply(json!([["x", "y"], "z"]), json!({"0": {"y--": null, "x^": "w"}})),
            json!([["w", "x"], "z"])
        );
    }

    #[test]
    fn test_array_ops_after_truncation_ignored() {
        assert_eq!(
            apply(letters(), json!({"1/": null, "0": "A", "1^": "X", "2": "C", "3^": "Y", "4--": null})),
            json!(["A", "X", "b"])
        );
    }

    #[test]
    fn test_array_smallest_truncation_wins() {
        assert_eq!(apply(letters(), json!({"3/": null, "1/": null, "2/": null})), json!(["a", "b"]));
    }

    #[test]
    fn test_array_insert_before_deleted_item() {
        assert_eq!(
            apply(letters(), json!({"1--": null, "1^": "X", "1^^": ["Y", "Z"]})),
            json!(["a", "X", "Y", "Z", "c", "d", "e"])
        );
    }

    #[test]
    fn test_array_delete_wins_over_replace() {
        assert_eq!(apply(letters(), json!({"1": "B", "1--": null})), json!(["a", "c", "d", "e"]));
        assert_eq!(apply(letters(), json!({"1--": null, "1": "B"})), json!(["a", "c", "d", "e"]));
    }

    #[test]
    fn test_array_truncate_with_replace_on_same_index() {
        assert_eq!(apply(letters(), json!({"2": "C", "2/": null})), json!(["a", "b", "C"]));
    }

    #[test]
    fn test_array_truncate_with_delete_on_same_index() {
        assert_eq!(apply(letters(), json!({"2/": null, "2--": null})), json!(["a", "b"]));
    }

    #[test]
    fn test_array_truncate_with_insert_on_same_index() {
        assert_eq!(apply(letters(), json!({"2/": null, "2^": "X"})), json!(["a", "b", "X", "c"]));
    }

    #[test]
    fn test_array_inserts_at_one_index_keep_key_order() {
        assert_eq!(
            apply(json!(["a", "b"]), json!({"1^^": ["Y", "Z"], "1^": "X"})),
            json!(["a", "Y", "Z", "X", "b"])
        );
        assert_eq!(
            apply(json!(["a", "b"]), json!({"1^": "X", "1^^": ["Y", "Z"]})),
            json!(["a", "X", "Y", "Z", "b"])
        );
    }

    #[test]
    fn test_array_empty_object_leaves_array_unchanged() {
        assert_eq!(apply(letters(), json!({})), letters());
    }

    #[test]
    fn test_array_inserted_object_modifiers_applied() {
        assert_eq!(
            apply(json!(["a"]), json!({"0^": {"x!": 1, "y--": 2}, "-^": {"z": 3}})),
            json!([{"x": 1}, "a", {"z": 3}])
        );
    }

    #[test]
    fn test_replace_modifier_replaces_array_with_object() {
        assert_eq!(
            merge_ok(&json!({"plugins": ["a", "b"]}), &json!({"plugins!": {"0": "x", "1--": null}})),
            json!({"plugins": {"0": "x"}})
        );
    }

    #[test]
    fn test_omit_modifier_removes_array() {
        assert_eq!(merge_ok(&json!({"plugins": ["a"], "k": 1}), &json!({"plugins--": {"0": "x"}})), json!({"k": 1}));
    }

    #[test]
    fn test_history_key_object_still_replaces_array() {
        assert_eq!(
            merge_ok(&json!({"logs-history": [1, 2]}), &json!({"logs-history": {"0": 9}})),
            json!({"logs-history": {"0": 9}})
        );
    }

    #[test]
    fn test_index_like_keys_into_object_are_object_keys() {
        assert_eq!(
            merge_ok(&json!({"k": {"1": "a", "2": "b"}}), &json!({"k": {"1--": null, "-^": "c"}})),
            json!({"k": {"2": "b", "-^": "c"}})
        );
    }

    #[test]
    fn test_key_order_follows_inputs() {
        let merged = merge_ok(
            &json!({"z": 1, "a": 2, "m": 3}),
            &json!({"a--": null, "b": 4, "z": 5}),
        );
        let keys: Vec<&String> = merged.as_object().unwrap().keys().collect();
        assert_eq!(keys, ["z", "m", "b"]);
    }

    #[test]
    fn test_keys_in_one_object_apply_in_order() {
        assert_eq!(merge_ok(&json!({"x": 0}), &json!({"x--": null, "x": 1})), json!({"x": 1}));
        assert_eq!(merge_ok(&json!({"x": 0}), &json!({"x": 1, "x--": null})), json!({}));
    }

    fn with_py<R>(f: impl for<'py> FnOnce(Python<'py>) -> R) -> R {
        Python::initialize();
        Python::attach(f)
    }

    #[test]
    fn test_py_int_keys_address_array_items() {
        with_py(|py| {
            let ops = PyDict::new(py);
            ops.set_item(1, "B").unwrap();
            ops.set_item("0--", py.None()).unwrap();
            let update = PyDict::new(py);
            update.set_item("k", ops).unwrap();
            let update = py_dict_to_json(&update, false).unwrap();
            assert_eq!(update, json!({"k": {"1": "B", "0--": null}}));
            assert_eq!(merge_ok(&json!({"k": ["a", "b"]}), &update), json!({"k": ["B"]}));
        });
    }

    #[test]
    fn test_py_negative_int_key_is_malformed() {
        with_py(|py| {
            let ops = PyDict::new(py);
            ops.set_item(-1, "x").unwrap();
            let update = PyDict::new(py);
            update.set_item("k", ops).unwrap();
            let update = py_dict_to_json(&update, false).unwrap();
            let err = merge_err(&json!({"k": ["a"]}), &update);
            assert!(err.contains("\"-1\""), "{err}");
        });
    }

    #[test]
    fn test_py_int_and_string_key_for_same_index_raise() {
        with_py(|py| {
            let ops = PyDict::new(py);
            ops.set_item(2, "x").unwrap();
            ops.set_item("2", "y").unwrap();
            let err = py_dict_to_json(&ops, true).unwrap_err();
            assert!(err.is_instance_of::<PyValueError>(py));
            assert!(err.to_string().contains("int key 2 and string key '2'"), "{err}");
        });
    }

    #[test]
    fn test_py_top_level_int_key_rejected() {
        with_py(|py| {
            let top = PyDict::new(py);
            top.set_item(1, "a").unwrap();
            assert!(py_dict_to_json(&top, false).unwrap_err().is_instance_of::<PyTypeError>(py));
        });
    }

    #[test]
    fn test_py_bool_key_rejected() {
        with_py(|py| {
            let ops = PyDict::new(py);
            ops.set_item(true, "a").unwrap();
            assert!(py_dict_to_json(&ops, true).unwrap_err().is_instance_of::<PyTypeError>(py));
        });
    }

    #[test]
    fn test_merge_error_becomes_value_error() {
        with_py(|py| {
            let err: PyErr = MergeError("boom".into()).into();
            assert!(err.is_instance_of::<PyValueError>(py));
        });
    }
}
