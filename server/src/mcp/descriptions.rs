//! What an agent is told about each tool: what it does, what its arguments are, and what it gives.
//!
//! `tools.json` has that for each tool, but not what the models in it look like. Most are the
//! API's own, so they come from its document (api_docs/); `tools.json` has the others.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use rmcp::model::{JsonObject, Tool};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::api_docs;

/// How both files refer to a model.
const MODELS: &str = "#/components/schemas/";

/// Fields that are null unless a model has them. The API's document doesn't say so, but an agent
/// has always been told.
const WITH_DEFAULT: [(&str, &str); 2] = [
    ("ChoiceOut", "suggested_grams"),
    ("ProductDetail", "catalog_link"),
];

#[derive(Deserialize)]
struct Described {
    tools: BTreeMap<String, Description>,
    models: JsonObject,
}

#[derive(Deserialize)]
struct Description {
    description: String,
    arguments: JsonObject,
    result: JsonObject,
}

static TOOLS: LazyLock<BTreeMap<String, Tool>> = LazyLock::new(|| {
    read(include_str!("tools.json"))
        .expect("tools.json and openapi.json are part of the program, and the tests read them")
});

/// The tool with this name, which must be one of `tools::TOOLS`.
pub fn describe(name: &str) -> Tool {
    TOOLS[name].clone()
}

fn read(tools: &str) -> Result<BTreeMap<String, Tool>, serde_json::Error> {
    let Described { tools, models } = serde_json::from_str(tools)?;
    let mut known = api_docs::models()?;
    known.extend(models);
    for (model, field) in WITH_DEFAULT {
        known[model]["properties"][field]["default"] = Value::Null;
    }
    let tools = tools.into_iter().map(|(name, tool)| {
        let arguments = with_models(tool.arguments, &known);
        let result = with_models(result_of(&name, tool.result), &known);
        let described = Tool::new(name.clone(), tool.description, arguments);
        (name, described.with_raw_output_schema(result.into()))
    });
    Ok(tools.collect())
}

/// The object that a result is sent in.
fn result_of(tool: &str, mut result: JsonObject) -> JsonObject {
    if !result.contains_key("$ref") {
        result.insert("title".to_owned(), json!("Result"));
    }
    let whole = [
        ("properties", json!({"result": result})),
        ("required", json!(["result"])),
        ("title", json!(format!("{tool}_result"))),
        ("type", json!("object")),
    ];
    let whole = whole.into_iter();
    whole
        .map(|(name, value)| (name.to_owned(), value))
        .collect()
}

/// Put the models that a schema refers to in the schema, and those that they refer to.
fn with_models(mut schema: JsonObject, known: &JsonObject) -> JsonObject {
    let mut found = BTreeMap::new();
    let mut wanted = Vec::new();
    refer_to_own(&mut schema, &mut wanted);
    while let Some(name) = wanted.pop() {
        if let Some(Value::Object(model)) = known.get(&name)
            && !found.contains_key(short(&name))
        {
            let mut model = model.clone();
            refer_to_own(&mut model, &mut wanted);
            found.insert(short(&name).to_owned(), model);
        }
    }
    if !found.is_empty() {
        schema.insert("$defs".to_owned(), json!(found));
    }
    schema
}

/// Change each reference to one to the schema's own models, and add its name to `wanted`. Most are
/// a `$ref`, but the models that one value can be are also listed by their kind.
fn refer_to_own(schema: &mut JsonObject, wanted: &mut Vec<String>) {
    for value in schema.values_mut() {
        match value {
            Value::String(text) => {
                if let Some(model) = text.strip_prefix(MODELS) {
                    wanted.push(model.to_owned());
                    *text = format!("#/$defs/{}", short(model));
                }
            }
            Value::Object(inner) => refer_to_own(inner, wanted),
            Value::Array(items) => {
                let inner = items.iter_mut().filter_map(Value::as_object_mut);
                inner.for_each(|inner| refer_to_own(inner, wanted));
            }
            _ => {}
        }
    }
}

/// The API has two models with the same name, so there they have the name of their module too:
/// `rollcall__api__print_job_requests__ProgressOut`.
fn short(name: &str) -> &str {
    name.rsplit("__").next().unwrap_or(name)
}
