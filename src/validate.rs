use crate::diag::{DiagEngine, Diagnostic};
use crate::model::*;

// ---- Controlled vocabularies ----

const EQUIPMENT_TYPES: &[&str] = &[
    "pump", "pump_centrifugal", "pump_positive_displacement",
    "heat_exchanger", "heat_exchanger_shell_tube",
    "tank", "vessel", "separator", "separator_3phase",
    "reactor_cstr", "reactor_batch", "reactor_pfr",
    "compressor", "blower", "mixer", "distillation_column",
    "connector", "heat_pad",
    "vacuum_pump", "canister", "motor", "thermostat",
];

const VALVE_TYPES: &[&str] = &[
    "gate", "globe", "ball", "butterfly", "plug", "needle", "three_way",
    "control_valve", "check_valve", "relief_valve", "safety_valve",
    "pressure_reducer", "bursting_disc",
];

const INSTRUMENT_TYPES: &[&str] = &[
    "temperature_indicator", "pressure_indicator", "flow_indicator", "level_indicator",
    "temperature_transmitter", "pressure_transmitter", "flow_transmitter", "level_transmitter",
    "temperature_controller", "pressure_controller", "flow_controller", "level_controller",
    "alarm", "relay", "transducer", "level_gauge",
];

const LINE_CLASSES: &[&str] = &["process", "utility", "drain", "vent"];

const SIGNAL_TYPES: &[&str] = &["electrical", "pneumatic", "hydraulic", "digital"];

const LOCATIONS: &[&str] = &["field", "panel", "control_room", "shared"];

pub fn property_choices(kind: &str, key: &str) -> &'static [&'static str] {
    match (kind, key) {
        ("equipment", "type") => EQUIPMENT_TYPES,
        ("valve", "type") => VALVE_TYPES,
        ("instrument", "type") => INSTRUMENT_TYPES,
        ("instrument", "location") => LOCATIONS,
        ("line", "class") => LINE_CLASSES,
        ("signal", "type") => SIGNAL_TYPES,
        ("valve", "state") => &["no", "nc"],
        ("valve", "fail") => &["open", "closed", "last"],
        ("valve", "actuator") => &["manual", "pneumatic", "electric", "solenoid", "diaphragm"],
        _ => &[],
    }
}

pub fn validate(diagram: &Diagram, diags: &mut DiagEngine) {
    validate_with_source(diagram, None, diags);
}

pub(crate) fn validate_with_source(
    diagram: &Diagram,
    document: Option<&crate::ast::Document>,
    diags: &mut DiagEngine,
) {
    let declarations: std::collections::HashMap<_, _> = document.into_iter()
        .flat_map(|doc| &doc.decls)
        .map(|decl| (decl.id.as_str(), decl))
        .collect();
    let mut emit = |id: &str, key: &str, diagnostic: Diagnostic| {
        let span = declarations.get(id).map(|decl| {
            decl.form.props().iter().find(|prop| prop.key == key)
                .map_or(decl.span, |prop| prop.span)
        });
        diags.emit(match span {
            Some(span) => diagnostic.with_span(span),
            None => diagnostic,
        });
    };
    for eq in diagram.equipment.values() {
        if let Some(diag) = vocabulary(&eq.equip_type, EQUIPMENT_TYPES, "equipment type", &eq.id) {
            emit(&eq.id, "type", diag);
        }
        if let Some(diag) = eq.attach.as_ref().and_then(|attach| reference(diagram, attach, "equipment", &eq.id, "attach")) {
            emit(&eq.id, "attach", diag);
        }
    }
    for valve in diagram.valves.values() {
        if let Some(diag) = vocabulary(&valve.valve_type, VALVE_TYPES, "valve type", &valve.id) {
            emit(&valve.id, "type", diag);
        }
    }
    for line in diagram.lines.values() {
        if let Some(diag) = vocabulary(&line.class, LINE_CLASSES, "line class", &line.id) {
            emit(&line.id, "class", diag);
        }
        for (key, endpoint) in [("from", Some(&line.from)), ("to", line.to.as_ref())] {
            if let Some(diag) = endpoint.and_then(|endpoint| reference(diagram, endpoint, "line", &line.id, key)) {
                emit(&line.id, key, diag);
            }
        }
    }
    for instrument in diagram.instruments.values() {
        if let Some(diag) = vocabulary(&instrument.instr_type, INSTRUMENT_TYPES, "instrument type", &instrument.id) {
            emit(&instrument.id, "type", diag);
        }
        if let Some(diag) = instrument.location.as_ref().and_then(|location| vocabulary(location, LOCATIONS, "location", &instrument.id)) {
            emit(&instrument.id, "location", diag);
        }
        if let Some(diag) = instrument.attach.as_ref().and_then(|attach| reference(diagram, attach, "instrument", &instrument.id, "attach")) {
            emit(&instrument.id, "attach", diag);
        }
    }
    for signal in diagram.signals.values() {
        if let Some(diag) = vocabulary(&signal.sig_type, SIGNAL_TYPES, "signal type", &signal.id) {
            emit(&signal.id, "type", diag);
        }
        for (key, endpoint) in [("from", &signal.from), ("to", &signal.to)] {
            if let Some(diag) = reference(diagram, endpoint, "signal", &signal.id, key) {
                emit(&signal.id, key, diag);
            }
        }
    }
}

fn vocabulary(value: &str, known: &[&str], kind: &str, id: &str) -> Option<Diagnostic> {
    (!known.contains(&value)).then(|| Diagnostic::warning(format!(
        "unknown {kind} `{value}` for `{id}`; known values: {}", known.join(", ")
    )))
}

fn reference(diagram: &Diagram, endpoint: &ObjRef, kind: &str, id: &str, key: &str) -> Option<Diagnostic> {
    if !diagram.id_exists(&endpoint.id) {
        return Some(Diagnostic::error(format!(
            "{kind} `{id}` property `{key}` references unknown ID `{}`", endpoint.id
        )));
    }
    let port = endpoint.port.as_ref()?;
    let ports = diagram.get_ports(&endpoint.id)?;
    if !ports.is_empty() && !ports.iter().any(|declared| &declared.name == port) {
        return Some(Diagnostic::error(format!(
            "reference `{endpoint}` points to missing port `{port}`; declared ports: {}",
            ports.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(", ")
        )));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diag::DiagEngine;
    use crate::lexer::lex;
    use crate::parser::parse;
    use crate::normalize::normalize;

    fn compile(src: &str) -> (Diagram, DiagEngine) {
        let mut diags = DiagEngine::new();
        let lines = lex(src, &mut diags);
        let doc = parse(&lines, &mut diags);
        let diagram = normalize(&doc, &mut diags);
        validate(&diagram, &mut diags);
        (diagram, diags)
    }

    #[test]
    fn test_duplicate_ids() {
        let src = "equipment P101:\n  type: pump\n\nequipment P101:\n  type: vessel\n";
        let (_d, diags) = compile(src);
        assert!(diags.has_errors());
        assert!(diags.diagnostics.iter().any(|d| d.message.contains("duplicate")));
    }

    #[test]
    fn test_unresolved_ref() {
        let src = "line L1:\n  class: process\n  from: MISSING\n  to: ALSOMISSING\n";
        let (_d, diags) = compile(src);
        assert!(diags.has_errors());
    }

    #[test]
    fn test_bad_port_ref() {
        let src = "equipment P101:\n  type: pump\n  ports: in, out\n\nline L1:\n  class: process\n  from: P101.nosuchport\n  to: P101.out\n";
        let (_d, diags) = compile(src);
        assert!(diags.has_errors());
    }

    #[test]
    fn test_missing_required_prop() {
        let src = "equipment P101:\n  at: (1,1)\n";
        let (_d, diags) = compile(src);
        assert!(diags.has_errors());
    }

    #[test]
    fn test_unknown_enum() {
        let src = "equipment P101:\n  type: magical_unicorn\n";
        let (_d, diags) = compile(src);
        // Should have a warning (not an error) for unknown type
        assert!(diags.diagnostics.iter().any(|d| d.message.contains("unknown equipment type")));
    }
}
