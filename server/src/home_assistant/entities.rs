//! MQTT discovery messages for Home Assistant.
//!
//! Everything is published retained, so Home Assistant finds the entities and their latest state
//! whenever it connects again. One device, "RollCall", holds five entities, and one more for each
//! printer:
//!
//! - Total spools (sealed and open, not empty), Total open, Total sealed;
//! - Low filament, on while any product is low on stock, listing those products;
//! - Items in review (the Review page's count);
//! - "<printer> request": the title of the request one of the printer's jobs is printing, or
//!   "None", with its requester, progress, priority and link. A removed printer's goes.
//!
//! The entities are unavailable while the server isn't connected to the broker.
//!
//! Before the rename the node was `filament_tracker`. Its topics still count as the server's, so
//! every connection clears whatever retained messages it left behind.

use serde_json::{Value, json};

use super::snapshot::{PrinterRequest, Snapshot};
use crate::inventory::Summary;
use crate::python::sorted_json;

pub const NODE: &str = "rollcall";
/// Every node whose retained messages this server owns, the old one included.
const OWNED_NODES: [&str; 2] = [NODE, "filament_tracker"];
pub const AVAILABILITY_TOPIC: &str = "rollcall/status";
pub const ONLINE: &str = "online";
pub const OFFLINE: &str = "offline";
pub const TOTALS_TOPIC: &str = "rollcall/totals";
pub const LOW_STOCK_TOPIC: &str = "rollcall/low_stock";
pub const DEVICE_NAME: &str = "RollCall";

/// Object ID, name, the field of the totals message, and icon.
pub const TOTALS: [(&str, &str, &str, &str); 4] = [
    (
        "total_spools",
        "Total spools",
        "spools",
        "mdi:printer-3d-nozzle",
    ),
    ("total_open", "Total open", "open", "mdi:package-variant"),
    (
        "total_sealed",
        "Total sealed",
        "sealed",
        "mdi:package-variant-closed",
    ),
    (
        "in_review",
        "Items in review",
        "in_review",
        "mdi:clipboard-alert-outline",
    ),
];
pub const LOW_FILAMENT: (&str, &str) = ("low_filament", "Low filament");

/// Retained messages by topic, in the order they are made.
pub type Messages = Vec<(String, String)>;

/// Where Home Assistant says it has started again.
pub fn birth_topic(prefix: &str) -> String {
    format!("{prefix}/status")
}

/// Subscriptions that cover every retained message this server could have published, those of
/// older versions and of the old node included, so stale ones can be cleared.
pub fn owned_topics(prefix: &str) -> Vec<String> {
    OWNED_NODES
        .iter()
        .flat_map(|node| [format!("{prefix}/+/{node}/+/config"), format!("{node}/#")])
        .collect()
}

pub fn is_owned(topic: &str, prefix: &str) -> bool {
    let parts: Vec<&str> = topic.split('/').collect();
    if OWNED_NODES.contains(&parts[0]) && parts.len() > 1 {
        return true;
    }
    let head: Vec<&str> = prefix.split('/').collect();
    parts.len() == head.len() + 4
        && parts[..head.len()] == head[..]
        && OWNED_NODES.contains(&parts[head.len() + 1])
        && parts[parts.len() - 1] == "config"
}

pub fn config_topic(prefix: &str, component: &str, object_id: &str) -> String {
    format!("{prefix}/{component}/{NODE}/{object_id}/config")
}

fn config(prefix: &str, component: &str, object_id: &str, fields: Value) -> (String, String) {
    let mut payload = json!({
        "unique_id": format!("{NODE}_{object_id}"),
        "has_entity_name": true,
        "device": {
            "identifiers": [NODE],
            "name": DEVICE_NAME,
            "manufacturer": "RollCall",
            "model": "Spool tracker server",
        },
        "availability_topic": AVAILABILITY_TOPIC,
        "payload_available": ONLINE,
        "payload_not_available": OFFLINE,
    });
    if let (Value::Object(payload), Value::Object(fields)) = (&mut payload, fields) {
        payload.extend(fields);
    }
    (
        config_topic(prefix, component, object_id),
        sorted_json(&payload),
    )
}

/// The swatch color as `#RRGGBB`, the tag's alpha byte left out.
pub fn color(rgba: &str) -> String {
    let rgb: String = rgba.chars().take(6).collect();
    format!("#{}", rgb.to_uppercase())
}

fn low_product(product: &Summary) -> Value {
    json!({
        "name": product.product.display_name,
        "filament_type": product.product.filament_type,
        "color": color(&product.product.color_rgba),
        "sealed": product.counts.sealed,
        "threshold": product.product.low_stock_threshold,
        // Spools ordered and not here yet: never counted in sealed.
        "on_order": product.on_order,
    })
}

/// Every retained message for this snapshot.
pub fn messages(snapshot: &Snapshot, prefix: &str) -> Messages {
    let mut found = Messages::new();
    for (object_id, name, key, icon) in TOTALS {
        found.push(config(
            prefix,
            "sensor",
            object_id,
            json!({
                "name": name,
                "state_topic": TOTALS_TOPIC,
                "value_template": format!("{{{{ value_json.{key} }}}}"),
                "unit_of_measurement": "spools",
                "state_class": "measurement",
                "icon": icon,
            }),
        ));
    }
    found.push(config(
        prefix,
        "binary_sensor",
        LOW_FILAMENT.0,
        json!({
            "name": LOW_FILAMENT.1,
            "state_topic": LOW_STOCK_TOPIC,
            "value_template": "{{ 'ON' if value_json.low else 'OFF' }}",
            "json_attributes_topic": LOW_STOCK_TOPIC,
            "json_attributes_template":
                "{{ {'count': value_json.count, 'products': value_json.products} | tojson }}",
            "device_class": "problem",
            "icon": "mdi:cart-arrow-down",
        }),
    ));
    let totals = json!({
        "spools": snapshot.total_sealed + snapshot.total_open,
        "open": snapshot.total_open,
        "sealed": snapshot.total_sealed,
        "in_review": snapshot.in_review,
    });
    found.push((TOTALS_TOPIC.to_owned(), sorted_json(&totals)));
    let low: Vec<Value> = snapshot.low_stock().map(low_product).collect();
    let low = json!({"low": !low.is_empty(), "count": low.len(), "products": low});
    found.push((LOW_STOCK_TOPIC.to_owned(), sorted_json(&low)));
    for printer in &snapshot.printers {
        found.extend(printer_request(printer, prefix));
    }
    found
}

/// A printer's request sensor: the title of the request being printed, or "None".
fn printer_request(printer: &PrinterRequest, prefix: &str) -> [(String, String); 2] {
    let state_topic = format!("rollcall/printer/{}/request", printer.printer_id);
    let object_id = format!("printer_{}_request", printer.printer_id);
    let config = config(
        prefix,
        "sensor",
        &object_id,
        json!({
            "name": format!("{} request", printer.printer_name),
            "state_topic": state_topic,
            "value_template": "{{ value_json.state }}",
            "json_attributes_topic": state_topic,
            "json_attributes_template": "{{ value_json.attributes | tojson }}",
            "icon": "mdi:printer-3d",
        }),
    );
    let request = printer.request.as_ref();
    let progress = request.and_then(|request| request.progress.as_ref());
    let progress =
        progress.map(|progress| format!("{} of {} printed", progress.finished, progress.job_count));
    let state = json!({
        "state": request.map_or("None", |request| &request.title),
        "attributes": {
            "requester": request.map(|request| &request.requester),
            "progress": progress,
            "priority": request.map(|request| &request.priority),
            "url": printer.url,
        },
    });
    [config, (state_topic, sorted_json(&state))]
}

/// What to publish to go from `published` to `current`: new or changed messages, and an empty
/// retained message for each one that is gone, which removes the entity. Discovery messages go
/// first, so Home Assistant knows an entity before its state arrives, and are removed last.
pub fn changes(published: &Messages, current: &Messages) -> Messages {
    let find = |messages: &Messages, topic: &str| {
        let found = messages.iter().find(|(other, _)| other == topic);
        found.map(|(_, payload)| payload.clone())
    };
    let is_config = |(topic, _): &(String, String)| topic.ends_with("/config");
    let mut updates: Messages = current
        .iter()
        .filter(|(topic, payload)| find(published, topic).as_ref() != Some(payload))
        .cloned()
        .collect();
    let mut removals: Messages = published
        .iter()
        .filter(|(topic, _)| find(current, topic).is_none())
        .map(|(topic, _)| (topic.clone(), String::new()))
        .collect();
    updates.sort_by_key(|message| !is_config(message));
    removals.sort_by_key(is_config);
    updates.append(&mut removals);
    updates
}

#[cfg(test)]
mod tests {
    use super::*;

    fn messages(pairs: &[(&str, &str)]) -> Messages {
        let pairs = pairs.iter();
        pairs
            .map(|(topic, payload)| ((*topic).to_owned(), (*payload).to_owned()))
            .collect()
    }

    #[test]
    fn configs_are_published_first_and_removed_last() {
        let published = messages(&[
            ("a/config", "1"),
            ("a/state", "1"),
            ("b/config", "1"),
            ("b/state", "1"),
            ("c/state", "1"),
        ]);
        let current = messages(&[
            ("c/state", "2"),
            ("d/config", "2"),
            ("a/state", "1"),
            ("e/state", "2"),
            ("f/config", "2"),
        ]);

        assert_eq!(
            changes(&published, &current),
            messages(&[
                ("d/config", "2"),
                ("f/config", "2"),
                ("c/state", "2"),
                ("e/state", "2"),
                ("b/state", ""),
                ("a/config", ""),
                ("b/config", ""),
            ])
        );
        assert_eq!(changes(&current, &current), Messages::new());
    }

    #[test]
    fn the_server_s_topics_are_known_under_any_prefix() {
        for (topic, prefix, owned) in [
            ("rollcall/status", "homeassistant", true),
            ("rollcall/printer/1/request", "homeassistant", true),
            ("filament_tracker/totals", "homeassistant", true),
            ("rollcall", "homeassistant", false),
            (
                "homeassistant/sensor/rollcall/x/config",
                "homeassistant",
                true,
            ),
            (
                "homeassistant/sensor/filament_tracker/x/config",
                "homeassistant",
                true,
            ),
            (
                "homeassistant/sensor/other/x/config",
                "homeassistant",
                false,
            ),
            (
                "homeassistant/sensor/rollcall/x/state",
                "homeassistant",
                false,
            ),
            ("my/ha/sensor/rollcall/x/config", "my/ha", true),
            ("homeassistant/sensor/rollcall/x/config", "my/ha", false),
            ("homeassistant/status", "homeassistant", false),
        ] {
            assert_eq!(is_owned(topic, prefix), owned, "{topic} {prefix}");
        }
    }
}
