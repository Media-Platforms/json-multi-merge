use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList, PyTuple};
use pyo3::exceptions::PyTypeError;
use serde_json::{Map, Value};

#[pyfunction(signature = (*objs))]
fn merge<'py>(objs: &Bound<'py, PyTuple>) -> PyResult<Bound<'py, PyAny>> {
    let py = objs.py();
    let mut merged = Value::Object(Map::new());

    if objs.is_empty() {
        return json_to_py_object(py, &merged);
    }

    for obj in objs.iter() {
        // Validate input is a dictionary
        if !obj.is_instance_of::<PyDict>() {
            return Err(PyTypeError::new_err("All inputs must be dictionaries"));
        }

        let current = py_object_to_json(&obj)?;
        merged = merge_json_objects(&merged, &current);
    }

    json_to_py_object(py, &merged)
}

#[derive(Debug)]
enum Action {
    Omit,
    Replace,
    Merge,
    Append,
    Union,
}

fn process_key(key: &str) -> (String, Action) {
    if let Some(base) = key.strip_suffix("--") {
        (base.to_string(), Action::Omit)
    } else if let Some(base) = key.strip_suffix('!') {
        (base.to_string(), Action::Replace)
    } else if let Some(base) = key.strip_suffix('+') {
        (base.to_string(), Action::Union)
    } else if key.ends_with("-history") {
        (key.to_string(), Action::Append)
    } else {
        (key.to_string(), Action::Merge)
    }
}

/// Merge two arrays as a set union: drop duplicates, keep first-seen order.
fn union_arrays(existing: &[Value], new: &[Value]) -> Vec<Value> {
    let mut combined = Vec::with_capacity(existing.len() + new.len());
    for item in existing.iter().chain(new.iter()) {
        if !combined.contains(item) {
            combined.push(item.clone());
        }
    }
    combined
}

fn merge_json_objects(a: &Value, b: &Value) -> Value {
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
                        base.remove(&base_key);
                    },
                    Action::Replace => {
                        let replaced = merge_json_objects(&Value::Null, b_val);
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
                                let merged = merge_json_objects(existing, b_val);
                                base.insert(base_key, merged);
                            }
                        }
                    },
                    Action::Union => {
                        let existing = base.get(&base_key).unwrap_or(&Value::Null);

                        match (existing, b_val) {
                            (Value::Array(existing_arr), Value::Array(new_arr)) => {
                                let combined = union_arrays(existing_arr, new_arr);
                                base.insert(base_key, Value::Array(combined));
                            },
                            (Value::Null, Value::Array(new_arr)) => {
                                let combined = union_arrays(&[], new_arr);
                                base.insert(base_key, Value::Array(combined));
                            },
                            _ => {
                                // Type conflict: last value wins; merge against null like Replace.
                                let merged = merge_json_objects(&Value::Null, b_val);
                                base.insert(base_key, merged);
                            }
                        }
                    },
                    Action::Merge => {
                        let existing = base.get(&base_key).unwrap_or(&Value::Null);
                        let merged = merge_json_objects(existing, b_val);
                        base.insert(base_key, merged);
                    }
                }
            }
            Value::Object(base)
        },
        Value::Array(_) => b.clone(),
        _ => b.clone(),
    }
}

fn py_object_to_json(obj: &Bound<'_, PyAny>) -> PyResult<Value> {
    if let Ok(dict) = obj.cast::<PyDict>() {
        let mut map = Map::new();
        for (key, value) in dict.iter() {
            let key_str = key.extract::<String>()?;
            let value_json = py_object_to_json(&value)?;
            map.insert(key_str, value_json);
        }
        Ok(Value::Object(map))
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

    #[test]
    fn test_basic_merge() {
        let a = json!({"a": 1, "b": 2});
        let b = json!({"b": 3, "c": 4});
        let merged = merge_json_objects(&a, &b);
        assert_eq!(merged, json!({"a": 1, "b": 3, "c": 4}));
    }

    #[test]
    fn test_variadic_merge() {
        let a = json!({"a": 1});
        let b = json!({"b": 2});
        let c = json!({"c": 3});

        let merged = merge_json_objects(&merge_json_objects(&a, &b), &c);
        assert_eq!(merged, json!({"a": 1, "b": 2, "c": 3}));
    }

    #[test]
    fn test_single_argument() {
        let a = json!({"a": 1});
        let merged = merge_json_objects(&Value::Object(Map::new()), &a);
        assert_eq!(merged, a);
    }

    #[test]
    fn test_empty_input() {
        assert_eq!(merge_json_objects(&Value::Null, &Value::Null), Value::Null);
    }

    #[test]
    fn test_three_level_merge() {
        let objs = vec![
            json!({"config": {"debug": true}}),
            json!({"config": {"port": 8080}}),
            json!({"config!": {"production": true}}),
        ];
        let merged = objs.into_iter().fold(Value::Null, |acc, x| merge_json_objects(&acc, &x));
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
        assert_eq!(merge_json_objects(&a, &b), expected);
    }

    #[test]
    fn test_array_replacement() {
        let a = json!({"items": [1, 2], "tags": ["old"]});
        let b = json!({"items": [3, 4], "tags!": ["new"]});
        let merged = merge_json_objects(&a, &b);
        assert_eq!(merged["items"], json!([3, 4]));
        assert_eq!(merged["tags"], json!(["new"]));
    }

    #[test]
    fn test_omit_modifier() {
        let a = json!({"keep": 1, "remove_me": 2});
        let b = json!({"remove_me--": 3, "new_key": 4});
        let merged = merge_json_objects(&a, &b);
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
        assert_eq!(merge_json_objects(&a, &b), expected);
    }

    #[test]
    fn test_nested_modifiers() {
        let a = json!({"user": {"name": "Alice"}});
        let b = json!({"user!": {"meta--": {"id": 123}, "role": "admin"}});
        let merged = merge_json_objects(&a, &b);
        assert_eq!(merged["user"], json!({"role": "admin"}));
    }

    #[test]
    fn test_complex_modifiers() {
        let a = json!({"a": {"c": [1, 2]}});
        let b = json!({"a!": {"b": {"new": 2}, "c--": [3, 4]}});
        let merged = merge_json_objects(&a, &b);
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
        let merged = merge_json_objects(&Value::Null, &b);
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
        assert_eq!(merge_json_objects(&a, &b), expected);
    }

    #[test]
    fn test_edge_cases() {
        assert_eq!(merge_json_objects(&json!({}), &json!({})), json!({}));

        let a = json!({"key": null});
        let b = json!({"key!": "value"});
        assert_eq!(merge_json_objects(&a, &b), json!({"key": "value"}));

        let a = json!({"key": {"nested": 1}});
        let b = json!({"key": [1, 2, 3]});
        assert_eq!(merge_json_objects(&a, &b), json!({"key": [1, 2, 3]}));
    }

    #[test]
    fn test_history_append() {
        let a = json!({"logs-history": [1, 2]});
        let b = json!({"logs-history": [3, 4]});
        let merged = merge_json_objects(&a, &b);
        assert_eq!(merged["logs-history"], json!([1, 2, 3, 4]));
    }

    #[test]
    fn test_history_append_empty() {
        let a = json!({"logs-history": []});
        let b = json!({"logs-history": [1, 2]});
        let merged = merge_json_objects(&a, &b);
        assert_eq!(merged["logs-history"], json!([1, 2]));
    }

    #[test]
    fn test_history_append_new_key() {
        let a = json!({});
        let b = json!({"logs-history": [1, 2]});
        let merged = merge_json_objects(&a, &b);
        assert_eq!(merged["logs-history"], json!([1, 2]));
    }

    #[test]
    fn test_history_append_type_mismatch() {
        let a = json!({"logs-history": "not an array"});
        let b = json!({"logs-history": [1, 2]});
        let merged = merge_json_objects(&a, &b);
        assert_eq!(merged["logs-history"], json!([1, 2]));
    }

    #[test]
    fn test_history_append_wrong_new_type() {
        let a = json!({"logs-history": [1, 2]});
        let b = json!({"logs-history": "not an array"});
        let merged = merge_json_objects(&a, &b);
        assert_eq!(merged["logs-history"], "not an array");
    }

    #[test]
    fn test_history_append_with_other_keys() {
        let a = json!({"logs-history": [1, 2], "count": 2});
        let b = json!({"logs-history": [3, 4], "count": 4});
        let merged = merge_json_objects(&a, &b);
        assert_eq!(merged["logs-history"], json!([1, 2, 3, 4]));
        assert_eq!(merged["count"], 4);
    }

    fn fold_merge(objs: &[Value]) -> Value {
        objs.iter()
            .fold(Value::Object(Map::new()), |acc, x| merge_json_objects(&acc, x))
    }

    #[test]
    fn test_union_set_merge() {
        // Match the Python API: fold from {}, so each object's `+` is processed.
        let merged = fold_merge(&[json!({"a+": ["hnp"]}), json!({"a+": ["hnp", "pilot"]})]);
        assert_eq!(merged, json!({"a": ["hnp", "pilot"]}));
    }

    #[test]
    fn test_union_preserves_first_seen_order() {
        let merged = fold_merge(&[
            json!({"scopes+": ["c", "a"]}),
            json!({"scopes+": ["b", "a", "d"]}),
        ]);
        assert_eq!(merged, json!({"scopes": ["c", "a", "b", "d"]}));
    }

    #[test]
    fn test_union_strips_suffix() {
        let merged = fold_merge(&[json!({"enabled_scopes+": ["hnp"]})]);
        assert_eq!(merged, json!({"enabled_scopes": ["hnp"]}));
        assert!(merged.get("enabled_scopes+").is_none());
    }

    #[test]
    fn test_union_dedupes_first_array() {
        let merged = fold_merge(&[json!({"a+": ["x", "x"]})]);
        assert_eq!(merged, json!({"a": ["x"]}));
    }

    #[test]
    fn test_union_three_levels() {
        let merged = fold_merge(&[
            json!({"scopes+": ["hnp"]}),
            json!({"scopes+": ["pilot"]}),
            json!({"scopes+": ["hnp", "beta"]}),
        ]);
        assert_eq!(merged, json!({"scopes": ["hnp", "pilot", "beta"]}));
    }

    #[test]
    fn test_union_type_mismatch_last_wins() {
        assert_eq!(
            fold_merge(&[json!({"a+": ["hnp"]}), json!({"a+": "not-an-array"})]),
            json!({"a": "not-an-array"})
        );
        assert_eq!(
            fold_merge(&[json!({"a+": "not-an-array"}), json!({"a+": ["hnp"]})]),
            json!({"a": ["hnp"]})
        );
        // Non-array objects must replace, not deep-merge.
        assert_eq!(
            fold_merge(&[
                json!({"a+": {"keep": 1, "old": 2}}),
                json!({"a+": {"keep": 9, "drop--": true}}),
            ]),
            json!({"a": {"keep": 9}})
        );
    }

    #[test]
    fn test_union_with_plain_key_then_suffix() {
        // Plain key leaves an array under "a"; later a+ unions into it.
        let merged = fold_merge(&[json!({"a": ["hnp"]}), json!({"a+": ["pilot", "hnp"]})]);
        assert_eq!(merged, json!({"a": ["hnp", "pilot"]}));
    }

    #[test]
    fn test_history_unchanged_by_union() {
        let merged = fold_merge(&[json!({"logs-history": [1, 2]}), json!({"logs-history": [2, 3]})]);
        // -history still appends without dedupe and keeps the suffix.
        assert_eq!(merged["logs-history"], json!([1, 2, 2, 3]));
    }
}
