//! Serialization and browser bindings for the shared compiler and source editor.

use pidc::ast::{DeclKind, PropVal};
use pidc::edit::{self, EditError};
use pidc::layout::{framed_group_of, SvgPos, SvgRect};
use pidc::model::Side;
use pidc::render::SvgOptions;
use serde::{Deserialize, Serialize};
use serde_json::json;
use wasm_bindgen::prelude::*;

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Settings {
    strict: bool,
    grid: Option<u32>,
    interactive: bool,
    legend: bool,
    table: bool,
    title: Option<String>,
    footers: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Item<'a> {
    id: &'a str,
    kind: String,
    detail: Option<&'a str>,
    label: Option<&'a str>,
    line: u32,
    ports: Vec<Port<'a>>,
    ends: Option<Connection<'a>>,
    module: Option<&'a str>,
    position: Option<Position>,
    properties: std::collections::BTreeMap<&'a str, String>,
}

#[derive(Serialize)]
struct Port<'a> {
    name: &'a str,
    side: Option<&'a str>,
    x: Option<f64>,
    y: Option<f64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Position {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    grid_x: f64,
    grid_y: f64,
    pinned: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Connection<'a> {
    from: String,
    from_id: &'a str,
    to: Option<String>,
    to_id: Option<&'a str>,
}

#[wasm_bindgen]
pub fn compile(source: &str, settings: &str) -> Result<String, JsError> {
    let settings = serde_json::from_str::<Settings>(settings)?;
    let opts = SvgOptions {
        grid: settings.grid,
        interactive: settings.interactive,
        legend: settings.legend,
        table: settings.table,
        title: settings.title,
        footers: settings.footers,
        pretty: !settings.interactive,
        ..SvgOptions::default()
    };
    let res = pidc::compile::compile_to_parts(source, settings.strict, &opts);
    let diagnostics: Vec<_> = res
        .diags
        .diagnostics
        .iter()
        .map(|d| {
            json!({
                "severity": d.severity.to_string(),
                "message": d.message,
                "line": d.span.map(|s| s.line),
                "start": d.span.map(|s| s.start),
                "end": d.span.map(|s| s.end),
                "note": d.note,
                "help": d.help,
            })
        })
        .collect();

    let mut items = Vec::new();
    if let (Some(diagram), Some(layout)) = (
        res.diagram.as_ref().filter(|_| opts.interactive),
        &res.layout,
    ) {
        let framed = framed_group_of(diagram);
        let modules: Vec<_> = diagram
            .groups
            .values()
            .filter(|group| group.frame)
            .collect();
        let (shift_x, shift_y) = layout.origin_shift;
        for decl in &res.document.decls {
            let id = decl.id.as_str();
            let (detail, label, pinned, ends) = match decl.kind {
                DeclKind::Equipment => {
                    let item = &diagram.equipment[id];
                    (
                        Some(item.equip_type.as_str()),
                        item.label.as_deref(),
                        item.pos.is_some(),
                        None,
                    )
                }
                DeclKind::Valve => {
                    let item = &diagram.valves[id];
                    (
                        Some(item.valve_type.as_str()),
                        item.label.as_deref(),
                        item.pos.is_some(),
                        None,
                    )
                }
                DeclKind::Instrument => {
                    let item = &diagram.instruments[id];
                    (
                        Some(item.instr_type.as_str()),
                        item.label.as_deref(),
                        item.pos.is_some(),
                        None,
                    )
                }
                DeclKind::Group => {
                    let item = &diagram.groups[id];
                    (
                        item.frame.then_some("Plant module"),
                        item.label.as_deref(),
                        item.pos.is_some(),
                        None,
                    )
                }
                DeclKind::Note => {
                    let item = &diagram.notes[id];
                    (None, item.text.as_deref(), item.pos.is_some(), None)
                }
                DeclKind::Junction => (None, None, diagram.junctions[id].pos.is_some(), None),
                DeclKind::Area => (None, diagram.areas[id].label.as_deref(), false, None),
                DeclKind::Line => {
                    let item = &diagram.lines[id];
                    (
                        Some(item.class.as_str()),
                        item.label.as_deref(),
                        false,
                        Some(connection(&item.from, item.to.as_ref())),
                    )
                }
                DeclKind::Signal => {
                    let item = &diagram.signals[id];
                    (
                        Some(item.sig_type.as_str()),
                        item.label.as_deref(),
                        false,
                        Some(connection(&item.from, Some(&item.to))),
                    )
                }
            };
            let ports = if decl.kind == DeclKind::Junction {
                [
                    ("north", 0.0, -14.0),
                    ("east", 14.0, 0.0),
                    ("south", 0.0, 14.0),
                    ("west", -14.0, 0.0),
                ]
                .map(|(name, dx, dy)| {
                    port_out(
                        name,
                        Some(name),
                        layout.get_pos(id).map(|pos| SvgPos {
                            x: pos.x + dx,
                            y: pos.y + dy,
                        }),
                    )
                })
                .into()
            } else {
                let ports = diagram.get_ports(id).unwrap_or_default();
                ports
                    .iter()
                    .map(|port| {
                        let side = port.side.map(|side| match side {
                            Side::North => "north",
                            Side::East => "east",
                            Side::South => "south",
                            Side::West => "west",
                        });
                        port_out(&port.name, side, layout.port_pos(id, &port.name, ports))
                    })
                    .collect()
            };
            let bounds = if let Some(group) = diagram.groups.get(id).filter(|group| group.frame) {
                group
                    .members
                    .iter()
                    .filter_map(|member| layout.bounds.get(member).cloned())
                    .reduce(|first, second| {
                        let x = first.x.min(second.x);
                        let y = first.y.min(second.y);
                        let w = (first.x + first.w).max(second.x + second.w) - x;
                        let h = (first.y + first.h).max(second.y + second.h) - y;
                        SvgRect { x, y, w, h }
                    })
            } else {
                layout.bounds.get(id).cloned()
            };
            let position = bounds.map(|bounds| {
                let x = bounds.x + bounds.w / 2.0;
                let y = bounds.y + bounds.h / 2.0;
                Position {
                    x,
                    y,
                    w: bounds.w,
                    h: bounds.h,
                    grid_x: (x - shift_x) / layout.grid_scale,
                    grid_y: (y - shift_y) / layout.grid_scale,
                    pinned,
                }
            });
            items.push(Item {
                id,
                kind: decl.kind.to_string(),
                detail,
                label,
                line: decl.span.line,
                ports,
                ends,
                module: framed.get(id).map(|index| modules[*index].id.as_str()),
                position,
                properties: decl
                    .form
                    .props()
                    .iter()
                    .filter_map(|prop| {
                        if let PropVal::Value(value) = &prop.value {
                            Some((prop.key.as_str(), value.to_string()))
                        } else {
                            None
                        }
                    })
                    .collect(),
            });
        }
    }

    Ok(serde_json::to_string(&json!({
        "ok": res.svg.is_some(),
        "svg": res.svg,
        "diagnostics": diagnostics,
        "items": items,
        "grid": res.layout.as_ref().map(|layout| layout.grid_scale),
        "origin": res.layout.as_ref().map(|layout| json!({"x": layout.origin_shift.0, "y": layout.origin_shift.1})),
    }))?)
}

fn port_out<'a>(name: &'a str, side: Option<&'a str>, pos: Option<SvgPos>) -> Port<'a> {
    Port {
        name,
        side,
        x: pos.map(|pos| pos.x),
        y: pos.map(|pos| pos.y),
    }
}

fn connection<'a>(
    from: &'a pidc::model::ObjRef,
    to: Option<&'a pidc::model::ObjRef>,
) -> Connection<'a> {
    Connection {
        from: from.to_string(),
        from_id: &from.id,
        to: to.map(ToString::to_string),
        to_id: to.map(|endpoint| endpoint.id.as_str()),
    }
}

fn edit_result(result: Result<String, EditError>) -> Result<String, JsError> {
    result.map_err(|err| JsError::new(&err.to_string()))
}

#[wasm_bindgen]
pub fn move_node(source: &str, id: &str, x: i32, y: i32) -> Result<String, JsError> {
    edit_result(edit::set_node_position(source, id, x, y))
}

#[wasm_bindgen]
pub fn reset_position(source: &str, id: &str) -> Result<String, JsError> {
    edit_result(edit::reset_node_position(source, id))
}

#[wasm_bindgen]
pub fn set_label(source: &str, id: &str, label: &str) -> Result<String, JsError> {
    edit_result(edit::set_label(source, id, label))
}

#[wasm_bindgen]
pub fn rename_tag(source: &str, id: &str, new_id: &str) -> Result<String, JsError> {
    edit_result(edit::rename_tag(source, id, new_id))
}

#[wasm_bindgen]
pub fn connect_ports(source: &str, id: &str, from: &str, to: &str) -> Result<String, JsError> {
    edit_result(edit::connect_ports(source, id, from, to))
}

#[wasm_bindgen]
pub fn property_catalog() -> String {
    use pidc::validate::property_choices;
    let mut catalog = serde_json::Map::new();
    for (kind, keys) in [
        ("equipment", &["type"][..]),
        ("valve", &["type", "state", "fail", "actuator"][..]),
        ("instrument", &["type", "location"][..]),
        ("line", &["class"][..]),
        ("signal", &["type"][..]),
    ] {
        let properties: serde_json::Map<_, _> = keys
            .iter()
            .map(|key| (key.to_string(), json!(property_choices(kind, key))))
            .collect();
        catalog.insert(kind.to_string(), serde_json::Value::Object(properties));
    }
    serde_json::Value::Object(catalog).to_string()
}

#[wasm_bindgen]
pub fn insert_element(
    source: &str,
    id: &str,
    kind: &str,
    subtype: &str,
    label: &str,
    x: i32,
    y: i32,
) -> Result<String, JsError> {
    edit_result(edit::insert_element(source, id, kind, subtype, label, x, y))
}

#[wasm_bindgen]
pub fn set_property(source: &str, id: &str, key: &str, value: &str) -> Result<String, JsError> {
    edit_result(edit::set_property(source, id, key, value))
}

#[wasm_bindgen]
pub fn remove_element(source: &str, id: &str) -> Result<String, JsError> {
    edit_result(edit::remove_element(source, id))
}

#[wasm_bindgen]
pub fn create_connection(
    source: &str,
    id: &str,
    kind: &str,
    style: &str,
    from: &str,
    to: &str,
) -> Result<String, JsError> {
    edit_result(edit::create_connection(source, id, kind, style, from, to))
}
