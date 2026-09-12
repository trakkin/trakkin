use std::collections::BTreeSet;

use serde_json::Value;

pub fn assert_openapi(document: &Value) {
    let mut names = BTreeSet::new();
    for (path, methods) in document["paths"].as_object().unwrap() {
        for (method, operation) in methods.as_object().unwrap() {
            if operation.get("responses").is_none() {
                continue;
            }
            let Some(name) = operation["operationId"]
                .as_str()
                .filter(|id| !id.is_empty())
            else {
                panic!("Missing operation ID for {method} {path}");
            };
            assert!(names.insert(name), "Duplicate operation ID {name}");
        }
    }
    assert_references(document, document);
}

fn assert_references(value: &Value, document: &Value) {
    match value {
        Value::Object(fields) => {
            if let Some(reference) = fields.get("$ref").and_then(Value::as_str)
                && let Some(pointer) = reference.strip_prefix('#')
            {
                assert!(
                    document.pointer(pointer).is_some(),
                    "Unresolved reference {reference}"
                );
            }
            for field in fields.values() {
                assert_references(field, document);
            }
        }
        Value::Array(items) => {
            for item in items {
                assert_references(item, document);
            }
        }
        _ => {}
    }
}
