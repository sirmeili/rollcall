//! The tools, who may use each, and what runs when one is called.

use rmcp::model::JsonObject;
use serde::Serialize;
use serde_json::{Value, to_value, to_vec};

use super::{reads, requests};
use crate::answers::Failure;
use crate::app::App;
use crate::callers::{Caller, Role};
use crate::fields::Fields;
use crate::json;
use crate::printer::status_of_printers;
use crate::shopping_list::{add_wanted, read_list};

pub struct Tool {
    pub name: &'static str,
    /// The role that the tool's route in the API needs.
    role: Role,
}

const fn viewer(name: &'static str) -> Tool {
    let role = Role::Viewer;
    Tool { name, role }
}

const fn editor(name: &'static str) -> Tool {
    let role = Role::Editor;
    Tool { name, role }
}

/// In the order in which an agent is told about them.
const TOOLS: [Tool; 12] = [
    viewer("stock_lookup"),
    viewer("catalog_search"),
    editor("request_list"),
    editor("request_get"),
    editor("check_request"),
    viewer("shopping_list"),
    editor("shopping_list_add"),
    editor("printer_status"),
    editor("request_set_status"),
    editor("hold_add"),
    editor("hold_set"),
    editor("hold_release"),
];

/// The tools that the caller may use.
pub fn offered(caller: &Caller) -> impl Iterator<Item = &'static Tool> {
    TOOLS.iter().filter(|tool| caller.may(tool.role))
}

/// The caller's role is checked first, so that nobody learns more about a tool than that it is
/// there.
pub async fn run(
    app: &App,
    caller: &Caller,
    name: &str,
    arguments: JsonObject,
) -> Result<Value, Failure> {
    let unknown = || Failure::ToolNotFound(name.to_owned());
    let tool = TOOLS.iter().find(|tool| tool.name == name);
    let tool = tool.ok_or_else(unknown)?;
    if !caller.may(tool.role) {
        return Err(Failure::RoleNeeded(tool.role));
    }
    let fields = read(&arguments)?;
    match tool.name {
        "stock_lookup" => as_json(reads::stock_lookup(app, fields).await?),
        "catalog_search" => as_json(reads::catalog_search(app, fields).await?),
        "request_list" => as_json(requests::list(app, caller, fields).await?),
        "request_get" => as_json(requests::get(app, caller, fields).await?),
        "check_request" => as_json(requests::check(app, caller, fields).await?),
        "shopping_list" => as_json(read_list(app, caller).await?),
        "shopping_list_add" => as_json(add_wanted(app, caller, fields).await?),
        "printer_status" => as_json(status_of_printers(app).await?),
        "request_set_status" => as_json(requests::set_status(app, caller, fields).await?),
        "hold_add" => as_json(requests::add_hold(app, caller, fields).await?),
        "hold_set" => as_json(requests::set_hold(app, caller, fields).await?),
        "hold_release" => as_json(requests::release_hold(app, caller, fields).await?),
        _ => Err(unknown()),
    }
}

/// The arguments, to be checked as the fields of a body are.
fn read(arguments: &JsonObject) -> Result<Fields, Failure> {
    let text = to_vec(arguments).map_err(|error| Failure::broken("a tool's arguments", error))?;
    let read = json::parse(&text);
    let read = read.map_err(|why| Failure::broken("a tool's arguments", format!("{why:?}")))?;
    Ok(Fields::of_arguments(read))
}

fn as_json(result: impl Serialize) -> Result<Value, Failure> {
    to_value(result).map_err(|error| Failure::broken("a tool's result", error))
}
