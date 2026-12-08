use pidc::diag::DiagEngine;
use pidc::layout::compute_layout;
use pidc::lexer::lex;
use pidc::normalize::normalize;
use pidc::parser::parse;
use pidc::render::svg::render;
use pidc::render::SvgOptions;
use pidc::route::route;
use pidc::validate::validate;

const SAMPLE: &str = include_str!("cases/sample.pid");

fn compile_sample() -> (pidc::model::Diagram, DiagEngine) {
    let mut diags = DiagEngine::new();
    let lines = lex(SAMPLE, &mut diags);
    let doc = parse(&lines, &mut diags);
    let diagram = normalize(&doc, &mut diags);
    validate(&diagram, &mut diags);
    (diagram, diags)
}

#[test]
fn test_sample_parses_ok() {
    let (_, diags) = compile_sample();
    assert!(!diags.has_errors(), "Sample should parse without errors: {:?}", diags.diagnostics);
}

#[test]
fn test_sample_validates_ok() {
    let (_, diags) = compile_sample();
    let errors: Vec<_> = diags.diagnostics.iter()
        .filter(|d| d.severity == pidc::diag::Severity::Error)
        .collect();
    assert!(errors.is_empty(), "Sample should validate without errors: {:?}", errors);
}

#[test]
fn test_sample_svg_generated() {
    let (diagram, diags) = compile_sample();
    assert!(!diags.has_errors());

    let layout = compute_layout(&diagram);
    let routes = route(&diagram, &layout);
    let opts = SvgOptions::default();
    let svg = render(&diagram, &layout, &routes.segments, &opts);

    assert!(svg.starts_with("<svg"), "Output should be SVG");
    assert!(svg.contains("</svg>"), "SVG should be closed");
}

#[test]
fn test_sample_svg_contains_elements() {
    let (diagram, diags) = compile_sample();
    assert!(!diags.has_errors());

    let layout = compute_layout(&diagram);
    let routes = route(&diagram, &layout);
    let opts = SvgOptions::default();
    let svg = render(&diagram, &layout, &routes.segments, &opts);

    // Check all declared items are in the SVG
    assert!(svg.contains("id=\"P101\""), "P101 equipment should be rendered");
    assert!(svg.contains("id=\"CV101\""), "CV101 valve should be rendered");
    assert!(svg.contains("id=\"E101\""), "E101 equipment should be rendered");
    assert!(svg.contains("id=\"TI101\""), "TI101 instrument should be rendered");
    assert!(svg.contains("id=\"TIC101\""), "TIC101 instrument should be rendered");
}

#[test]
fn test_sample_svg_has_lines_and_signals() {
    let (diagram, diags) = compile_sample();
    assert!(!diags.has_errors());

    let layout = compute_layout(&diagram);
    let routes = route(&diagram, &layout);
    let opts = SvgOptions::default();
    let svg = render(&diagram, &layout, &routes.segments, &opts);

    assert!(svg.contains("id=\"lines\""), "SVG should have lines group");
    assert!(svg.contains("id=\"signals\""), "SVG should have signals group");
    assert!(svg.contains("id=\"symbols\""), "SVG should have symbols group");
    assert!(svg.contains("id=\"labels\""), "SVG should have labels group");
}

#[test]
fn test_svg_output_is_deterministic() {
    let (diagram1, _) = compile_sample();
    let layout1 = compute_layout(&diagram1);
    let routes1 = route(&diagram1, &layout1);
    let svg1 = render(&diagram1, &layout1, &routes1.segments, &SvgOptions::default());

    let (diagram2, _) = compile_sample();
    let layout2 = compute_layout(&diagram2);
    let routes2 = route(&diagram2, &layout2);
    let svg2 = render(&diagram2, &layout2, &routes2.segments, &SvgOptions::default());

    assert_eq!(svg1, svg2, "SVG output should be deterministic");
}

#[test]
fn test_inline_form_parses() {
    let src = "line L100 class=process from=P101.out to=CV101.in\n\
               equipment P101:\n  type: pump\n\
               equipment CV101:\n  type: pump\n";
    let mut diags = DiagEngine::new();
    let lines = lex(src, &mut diags);
    let doc = parse(&lines, &mut diags);
    let diagram = normalize(&doc, &mut diags);
    assert!(!diags.has_errors(), "{:?}", diags.diagnostics);
    assert_eq!(diagram.lines.len(), 1);
    assert_eq!(diagram.equipment.len(), 2);
}

#[test]
fn test_check_rejects_invalid() {
    // Missing required `type` property for equipment
    let src = "equipment P101:\n  at: (1,1)\n";
    let mut diags = DiagEngine::new();
    let lines = lex(src, &mut diags);
    let doc = parse(&lines, &mut diags);
    let diagram = normalize(&doc, &mut diags);
    validate(&diagram, &mut diags);
    assert!(diags.has_errors(), "Should have errors for missing `type`");
}

#[test]
fn test_unresolved_references_detected() {
    let src = "line L1:\n  class: process\n  from: GHOST\n  to: PHANTOM\n";
    let mut diags = DiagEngine::new();
    let lines = lex(src, &mut diags);
    let doc = parse(&lines, &mut diags);
    let diagram = normalize(&doc, &mut diags);
    validate(&diagram, &mut diags);
    assert!(diags.has_errors());
}

#[test]
fn test_edit_round_trip_on_example() {
    let before = include_str!("../examples/boiler_feed_water.pid");
    let after = pidc::edit::set_node_position(before, "P101", 13, 8).unwrap();

    // Exactly one line differs.
    let changed: Vec<(usize, &str, &str)> = before
        .lines()
        .zip(after.lines())
        .enumerate()
        .filter(|(_, (b, a))| b != a)
        .map(|(i, (b, a))| (i + 1, b, a))
        .collect();
    assert_eq!(changed.len(), 1, "exactly one changed line, got {:?}", changed);
    assert_eq!(changed[0].1.trim(), "at: (12,8)");
    assert_eq!(changed[0].2.trim(), "at: (13,8)");

    // The edited source still compiles cleanly and the node moved.
    let res = pidc::compile::compile_to_parts(&after, false, &SvgOptions::default());
    assert!(!res.diags.has_errors(), "{:?}", res.diags.diagnostics);
    let diagram = res.diagram.unwrap();
    let pos = diagram.equipment["P101"].pos.as_ref().unwrap();
    assert_eq!((pos.x, pos.y), (13, 8));
}

#[test]
fn editor_renames_tags_and_preserves_unrelated_source() {
    let source = "\
equipment T1:
  type: tank
  ports:
    out: east
  label: \"T1 stays in the label\"
  at: (2,1) # keep this note
equipment P1 type=pump ports=in
line L1:
  class: process
  from: \"T1.out\"
  to: P1.in
group G1:
  members: T1, P1
# T1 stays in the source comment
";
    let renamed = pidc::edit::rename_tag(source, "T1", "T-01").unwrap();
    assert!(renamed.contains("equipment T-01:"));
    assert!(renamed.contains("from: \"T-01.out\""));
    assert!(renamed.contains("members: T-01, P1"));
    assert!(renamed.contains("label: \"T1 stays in the label\""));
    assert!(renamed.contains("# T1 stays in the source comment"));

    let reset = pidc::edit::reset_node_position(&renamed, "T-01").unwrap();
    assert!(!reset.contains("at:"));
    assert!(reset.contains("  # keep this note\n"));
    let labeled = pidc::edit::set_label(&reset, "T-01", "Öl – \"primary\"").unwrap();
    let connected = pidc::edit::connect_ports(&labeled, "L2", "T-01.out", "P1.in").unwrap();
    let res = pidc::compile::compile_to_parts(&connected, true, &SvgOptions::default());
    let diagram = res.diagram.unwrap_or_else(|| panic!("{:?}", res.diags.diagnostics));
    assert_eq!(diagram.equipment["T-01"].label.as_deref(), Some("Öl – \"primary\""));
    assert_eq!(diagram.lines["L2"].from.id, "T-01");
}

#[test]
fn compiler_rejects_malformed_coordinates_and_destinations_at_their_source() {
    let source = "\
equipment T1:
  type: tank
  at: north
  size: (1, 2, 3)
line L1:
  class: process
  from: T1
  to: (1, 2)
";
    let res = pidc::compile::compile_to_parts(source, true, &SvgOptions::default());
    assert!(res.svg.is_none());
    for line in [3, 4, 8] {
        assert!(res.diags.diagnostics.iter().any(|diag| diag.span.is_some_and(|span| span.line == line)));
    }
}

#[test]
fn grid_changes_explicit_geometry() {
    let source = "equipment T1 type=tank at=(1,1)\nequipment P1 type=pump at=(4,1)\n";
    for grid in [80, 160] {
        let options = SvgOptions { grid: Some(grid), ..SvgOptions::default() };
        let res = pidc::compile::compile_to_parts(source, false, &options);
        let layout = res.layout.unwrap();
        assert_eq!(layout.positions["P1"].x - layout.positions["T1"].x, 3.0 * f64::from(grid));
    }
}

#[test]
fn editor_builds_a_diagram_with_palette_items_and_connections() {
    use pidc::edit::{create_connection, insert_element, set_property};
    let mut source = insert_element("", "E1", "equipment", "tank", "Feed", -2, 1).unwrap();
    source = insert_element(&source, "V1", "valve", "control_valve", "Valve", 2, 1).unwrap();
    source = insert_element(&source, "I1", "instrument", "pressure_controller", "PIC", 1, -2).unwrap();
    source = set_property(&source, "V1", "actuator", "diaphragm").unwrap();
    source = create_connection(&source, "L1", "line", "utility", "E1.out", "V1.in").unwrap();
    source = create_connection(&source, "S1", "signal", "electrical", "I1", "V1").unwrap();
    let result = pidc::compile::compile_to_parts(&source, true, &SvgOptions::default());
    let diagram = result.diagram.unwrap_or_else(|| panic!("{:?}", result.diags.diagnostics));
    assert_eq!(diagram.lines["L1"].class, "utility");
    assert_eq!(diagram.signals["S1"].to.id, "V1");
    assert_eq!(diagram.equipment["E1"].pos.as_ref().unwrap().x, -2);
}

#[test]
fn editor_can_add_or_replace_ports_without_losing_other_properties() {
    let source = "equipment E1 type=tank label=\"Feed tank\" ports=in,out # header\n";
    let block = pidc::edit::set_property(source, "E1", "ports", "in: north\nout: east").unwrap();
    let block = block.replace("    out: east\n", "    out: east # retained\n");
    let changed = pidc::edit::set_property(&block, "E1", "ports", "out: south").unwrap();
    let result = pidc::compile::compile_to_parts(&changed, true, &SvgOptions::default());
    let diagram = result.diagram.unwrap_or_else(|| panic!("{:?}", result.diags.diagnostics));
    assert_eq!(diagram.equipment["E1"].ports.len(), 1);
    assert_eq!(diagram.equipment["E1"].ports[0].side, Some(pidc::model::Side::South));
    assert_eq!(diagram.equipment["E1"].label.as_deref(), Some("Feed tank"));
    assert!(changed.contains("# header") && changed.contains("# retained"));
}

#[test]
fn editor_deletion_updates_connected_declarations_and_preserves_surrounding_comments() {
    let source = "\
equipment A type=tank ports=out
# Leave the other component.
equipment B type=pump ports=in
line L class=process from=A.out to=B.in
instrument I type=pressure_indicator attach=A
group M:
  members: A, B
  frame: true
";
    let after = pidc::edit::remove_element(source, "A").unwrap();
    let result = pidc::compile::compile_to_parts(&after, true, &SvgOptions::default());
    let diagram = result.diagram.unwrap_or_else(|| panic!("{:?}", result.diags.diagnostics));
    assert!(diagram.lines.is_empty());
    assert!(diagram.instruments["I"].attach.is_none());
    assert_eq!(diagram.groups["M"].members, ["B"]);
    assert!(after.contains("# Leave the other component."));
}
