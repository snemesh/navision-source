// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The catalog: NovaOS's tools for an agent whose CLI would carry every
//! schema in every request ([`nova_agent::tool_catalog`]). The everyday
//! tools ([`super::UP_FRONT`]) come whole; every other one is a line —
//! its name, arguments and first sentence — in [`INFO`]'s description,
//! with the server's instructions: there once, where a model server that
//! repeats a server's description in each of its tools (seen 2026-11-15:
//! 4.5 KB × 83 tools, 84 000 tokens) cannot multiply them. The agent asks
//! [`INFO`] for the whole of the tools it needs and runs them with
//! [`CALL`]; NovaOS's CLI adapters ask and allow such a call as the tool
//! it runs, so nothing runs that would not have run whole.

use super::{summary, text, ALWAYS_LOAD, UP_FRONT};
use nova_agent::tool_catalog::{CALL, INFO};
use serde_json::{json, Value};

/// The server's instructions in the catalog: a sentence, since a model
/// server may repeat them in each tool; the whole of them is in [`INFO`].
pub const INSTRUCTIONS: &str = "NovaOS's tools: the everyday ones are loaded; tool_info lists every other one and tells how to work with NovaOS — read it.";

fn everyday(tool: &Value) -> bool {
    tool["name"].as_str().is_some_and(|n| UP_FRONT.contains(&n))
}

/// What `tools/list` gives: the everyday tools of `all` and the catalog's
/// two, which carry `instructions` and a line of every other tool.
pub fn tools(all: Vec<Value>, instructions: &str) -> Vec<Value> {
    let rest: Vec<String> = all.iter().filter(|t| !everyday(t)).map(summary).collect();
    let info = format!(
        "{instructions}\n\nThe tools loaded now are NovaOS's everyday ones. These are NovaOS's too, ready to use: \
         call tool_info with the names you need for their whole description and arguments, then run them with call_tool \
         (a tool how_to names is one of them or a loaded one).\n{}",
        rest.join("\n")
    );
    let names = json!({ "type": "array", "items": { "type": "string" }, "description": "Tool names from the list above" });
    let call_args = json!({
        "name": { "type": "string", "description": "The tool's name, as tool_info or how_to gives it" },
        "arguments": { "type": "object", "description": "Its arguments, as tool_info describes them" },
    });
    let meta = json!({ ALWAYS_LOAD: true });
    let catalog = [
        json!({ "name": INFO, "description": info, "inputSchema": { "type": "object", "properties": { "names": names }, "required": ["names"] },
                "annotations": { "readOnlyHint": true }, "_meta": meta }),
        json!({ "name": CALL, "description": "Run a NovaOS tool of tool_info's list by its name, with its arguments.",
                "inputSchema": { "type": "object", "properties": call_args, "required": ["name"] }, "_meta": meta }),
    ];
    all.into_iter().filter(everyday).chain(catalog).collect()
}

/// [`INFO`]'s answer: each tool of `names` whole, as `tools/list` would
/// give it, or why it is not there.
pub fn info(all: &[Value], args: &Value) -> Result<Vec<Value>, String> {
    let names: Vec<&str> = args["names"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    if names.is_empty() {
        return Err("names: give the names of the tools you need, from tool_info's list".into());
    }
    let told = names.iter().map(|name| match all.iter().find(|t| t["name"] == *name) {
        Some(t) => json!({ "name": name, "description": t["description"], "inputSchema": t["inputSchema"] }).to_string(),
        None => format!("{name}: no such NovaOS tool"),
    });
    Ok(vec![text(told.collect::<Vec<_>>().join("\n\n"))])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::Registry;

    fn names(tools: &[Value]) -> Vec<&str> {
        tools.iter().filter_map(|t| t["name"].as_str()).collect()
    }

    #[test]
    fn the_catalog_has_the_everyday_tools_whole_and_every_other_one_by_a_line() {
        let full = Registry::nova().tools();
        let registry = Registry::nova().catalog(true);
        let served = registry.tools();
        let listed = names(&served);
        for name in UP_FRONT.iter().chain(&[INFO, CALL]) {
            assert!(listed.contains(name), "{name}");
        }
        assert_eq!(listed.len(), UP_FRONT.len() + 2);
        let info = served.iter().find(|t| t["name"] == INFO).unwrap()["description"].as_str().unwrap();
        assert!(info.starts_with(crate::rpc::INSTRUCTIONS), "how to work with NovaOS, once");
        for tool in full.iter().filter(|t| !everyday(t)) {
            assert!(info.contains(&format!("\n{}(", tool["name"].as_str().unwrap())), "{} is in the list", tool["name"]);
        }
        assert_eq!(registry.identity().instructions, INSTRUCTIONS, "a sentence a server may repeat");
        let (whole, lean) = (serde_json::to_string(&full).unwrap().len(), serde_json::to_string(&served).unwrap().len());
        assert!(lean * 3 < whole * 2, "the catalog is less than two thirds: {lean} of {whole}");
    }

    #[test]
    fn a_tool_of_the_list_is_told_whole_and_runs_by_its_name() {
        let registry = Registry::nova().catalog(true);
        let told = registry.call(INFO, &json!({ "names": ["system_status", "nope"] }));
        let said = told["content"][0]["text"].as_str().unwrap();
        assert!(said.contains("\"inputSchema\"") && said.contains("system_status"), "{said}");
        assert!(said.contains("nope: no such NovaOS tool"));
        let ran = registry.call(CALL, &json!({ "name": "system_status", "arguments": {} }));
        assert_ne!(ran["isError"], true, "{ran}");
        assert!(ran["content"][0]["text"].as_str().unwrap().contains("Memory:"));
        let ran = registry.call(CALL, &json!({ "name": "system_status" }));
        assert_ne!(ran["isError"], true, "arguments may be left out: {ran}");
        assert_eq!(registry.call(CALL, &json!({ "name": CALL }))["isError"], true, "not itself");
        assert_eq!(registry.call(INFO, &json!({}))["isError"], true);
        assert_eq!(Registry::nova().call(INFO, &json!({ "names": ["windows"] }))["isError"], true, "no catalog: no such tool");
    }
}
