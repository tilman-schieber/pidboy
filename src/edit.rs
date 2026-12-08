//! Span-based source edits: reposition a node by rewriting its `at:` prop.
//!
//! The `.pid` source stays the single source of truth for the interactive
//! editor — a drag becomes a textual edit here, then a fresh compile.
//! Everything outside the edited range is preserved byte-for-byte.

use crate::ast::{Decl, DeclForm, DeclKind, PropVal};
use crate::diag::DiagEngine;
use crate::lexer;
use crate::lexer::Token;
use crate::normalize;
use crate::parser;
use crate::span::Span;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditError {
    UnknownId(String),
    InvalidId(String),
    DuplicateId(String),
    InvalidEndpoint(String),
    InvalidProperty(String),
    UnsupportedKind(String),
    UnsupportedLabel(String),
    NotPositionable { id: String, kind: String },
    FramedGroupMember { id: String, group: String },
}

impl std::fmt::Display for EditError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EditError::UnknownId(id) => write!(f, "no declaration with id `{}`", id),
            EditError::InvalidId(id) => write!(
                f,
                "invalid tag `{id}`. Use letters, numbers, underscores, or hyphens"
            ),
            EditError::DuplicateId(id) => write!(f, "tag `{id}` is already in use"),
            EditError::UnsupportedLabel(id) => write!(f, "`{id}` has no label"),
            EditError::InvalidProperty(message) => write!(f, "{message}"),
            EditError::UnsupportedKind(kind) => write!(f, "cannot insert a {kind}"),
            EditError::InvalidEndpoint(endpoint) => {
                write!(f, "invalid port reference `{endpoint}`")
            }
            EditError::NotPositionable { id, kind } => {
                write!(f, "`{}` is a {} and has no position of its own", id, kind)
            }
            EditError::FramedGroupMember { id, group } => write!(
                f,
                "`{}` belongs to framed module `{}`; its position is set by the module",
                id, group
            ),
        }
    }
}

impl std::error::Error for EditError {}

/// Kinds whose `at:` prop is honoured by layout (see `get_explicit_pos`).
fn is_positionable(kind: DeclKind) -> bool {
    matches!(
        kind,
        DeclKind::Equipment
            | DeclKind::Valve
            | DeclKind::Instrument
            | DeclKind::Junction
            | DeclKind::Note
    )
}

/// Byte offset of the start of every line, so line-relative spans can be
/// mapped into the source string.
fn line_starts(source: &str) -> Vec<usize> {
    let mut starts = vec![0];
    for (i, b) in source.bytes().enumerate() {
        if b == b'\n' {
            starts.push(i + 1);
        }
    }
    starts
}

fn parse(source: &str) -> (Vec<lexer::LexLine>, crate::ast::Document, DiagEngine) {
    let mut diags = DiagEngine::new();
    let lex_lines = lexer::lex(source, &mut diags);
    let doc = parser::parse(&lex_lines, &mut diags);
    (lex_lines, doc, diags)
}

fn declaration<'a>(doc: &'a crate::ast::Document, id: &str) -> Result<&'a Decl, EditError> {
    doc.decls
        .iter()
        .find(|decl| decl.id == id)
        .ok_or_else(|| EditError::UnknownId(id.to_string()))
}

pub fn set_node_position(source: &str, id: &str, x: i32, y: i32) -> Result<String, EditError> {
    change_position(source, id, Some(&format!("({x},{y})")))
}

pub fn reset_node_position(source: &str, id: &str) -> Result<String, EditError> {
    change_position(source, id, None)
}

fn change_position(source: &str, id: &str, value: Option<&str>) -> Result<String, EditError> {
    // Unrelated errors must not block editing a declaration that parses fine.
    let (_, doc, mut diags) = parse(source);
    let decl = declaration(&doc, id)?;
    let diagram = normalize::normalize(&doc, &mut diags);

    // Framed groups are positionable as whole modules; anything else must
    // be a kind whose `at:` layout honours.
    if decl.kind == DeclKind::Group {
        let framed = diagram.groups.get(id).map(|g| g.frame).unwrap_or(false);
        if !framed {
            return Err(EditError::NotPositionable {
                id: id.to_string(),
                kind: "group without frame".to_string(),
            });
        }
    } else if !is_positionable(decl.kind) {
        return Err(EditError::NotPositionable {
            id: id.to_string(),
            kind: decl.kind.to_string(),
        });
    }

    // Layout ignores `at:` on framed-group members (the module places them),
    // so refuse the edit instead of writing a dead prop.
    for group in diagram.groups.values() {
        if group.frame && group.members.iter().any(|m| m == id) {
            return Err(EditError::FramedGroupMember {
                id: id.to_string(),
                group: group.id.clone(),
            });
        }
    }

    Ok(rewrite_property(source, decl, "at", value))
}

pub fn set_label(source: &str, id: &str, label: &str) -> Result<String, EditError> {
    let (_, doc, _) = parse(source);
    let decl = declaration(&doc, id)?;
    let key = match decl.kind {
        DeclKind::Note => "text",
        DeclKind::Junction => {
            return Err(EditError::UnsupportedLabel(id.to_string()));
        }
        _ => "label",
    };
    Ok(rewrite_property(source, decl, key, Some(&quote(label))))
}

fn quote(value: &str) -> String {
    format!(
        "\"{}\"",
        value
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace("\r\n", "\n")
            .replace(['\r', '\n'], "\\n")
            .replace('\t', "\\t")
    )
}

fn line_offset(starts: &[usize], line: u32) -> usize {
    starts[line as usize - 1]
}

fn span_range(starts: &[usize], span: Span) -> std::ops::Range<usize> {
    let base = line_offset(starts, span.line);
    base + span.start..base + span.end
}

fn rewrite_property(source: &str, decl: &Decl, key: &str, value: Option<&str>) -> String {
    let starts = line_starts(source);
    let newline = if source.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let props = decl.form.props();
    let existing = props
        .iter()
        .filter(|prop| prop.key == key && matches!(prop.value, PropVal::Value(_)));
    let mut out = source.to_string();
    if let Some(value) = value {
        let inline = matches!(decl.form, DeclForm::Inline(_));
        let assignment = if inline {
            format!("{key}={value}")
        } else {
            format!("{key}: {value}")
        };
        if let Some(prop) = existing.into_iter().next() {
            out.replace_range(span_range(&starts, prop.span), &assignment);
        } else if inline {
            let span = props.last().map_or_else(|| decl.span, |prop| prop.span);
            out.insert_str(span_range(&starts, span).end, &format!(" {assignment}"));
        } else if let Some(&next_line) = starts.get(decl.span.line as usize) {
            out.insert_str(next_line, &format!("  {assignment}{newline}"));
        } else {
            out.push_str(&format!("{newline}  {assignment}{newline}"));
        }
    } else {
        for prop in existing.rev() {
            let range = span_range(&starts, prop.span);
            let line_start = line_offset(&starts, prop.span.line);
            if matches!(decl.form, DeclForm::Inline(_)) {
                let start = source[line_start..range.start].trim_end().len() + line_start;
                out.replace_range(start..range.end, "");
            } else {
                let next = starts
                    .get(prop.span.line as usize)
                    .copied()
                    .unwrap_or(source.len());
                if source[range.end..next].trim().is_empty() {
                    out.replace_range(line_start..next, "");
                } else {
                    // Preserve a comment attached to the property line.
                    let end = range.end + source[range.end..next].len()
                        - source[range.end..next]
                            .trim_start_matches([' ', '\t'])
                            .len();
                    out.replace_range(range.start..end, "");
                }
            }
        }
    }
    out
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '-')
}

pub fn rename_tag(source: &str, id: &str, new_id: &str) -> Result<String, EditError> {
    let (lines, doc, _) = parse(source);
    let target = declaration(&doc, id)?;
    if id == new_id {
        return Ok(source.to_string());
    }
    if !valid_id(new_id) {
        return Err(EditError::InvalidId(new_id.to_string()));
    }
    if doc.decls.iter().any(|decl| decl.id == new_id) {
        return Err(EditError::DuplicateId(new_id.to_string()));
    }
    let starts = line_starts(source);
    let header = &lines[target.span.line as usize - 1];
    let mut edits = vec![(
        span_range(&starts, header.tokens[1].span),
        new_id.to_string(),
    )];
    for decl in &doc.decls {
        for prop in decl.form.props() {
            let members = decl.kind == DeclKind::Group && prop.key == "members";
            let reference = match decl.kind {
                DeclKind::Line | DeclKind::Signal => matches!(prop.key.as_str(), "from" | "to"),
                DeclKind::Equipment | DeclKind::Instrument => prop.key == "attach",
                _ => false,
            };
            if !members && !reference {
                continue;
            }

            let tokens = &lines[prop.span.line as usize - 1].tokens;
            let values = tokens
                .iter()
                .filter(|token| {
                    token.span.start > prop.span.start && token.span.end <= prop.span.end
                })
                .skip(1); // skip the assignment delimiter
            for token in values {
                let replacement = match &token.token {
                    Token::Ident(name) if name == id => Some(new_id.to_string()),
                    Token::Quoted(value) if value == id => Some(quote(new_id)),
                    Token::Quoted(value) if reference => value
                        .split_once('.')
                        .filter(|(name, _)| *name == id)
                        .map(|(_, port)| quote(&format!("{new_id}.{port}"))),
                    _ => None,
                };
                if let Some(replacement) = replacement {
                    edits.push((span_range(&starts, token.span), replacement));
                }
                if reference {
                    break;
                }
            }
        }
    }
    edits.sort_unstable_by_key(|(range, _)| std::cmp::Reverse(range.start));
    let mut out = source.to_string();
    for (range, value) in edits {
        out.replace_range(range, &value);
    }
    Ok(out)
}

pub fn connect_ports(source: &str, id: &str, from: &str, to: &str) -> Result<String, EditError> {
    create_connection(source, id, "line", "process", from, to)
}

pub fn create_connection(
    source: &str,
    id: &str,
    kind: &str,
    style: &str,
    from: &str,
    to: &str,
) -> Result<String, EditError> {
    let (_, doc, _) = parse(source);
    check_new_id(&doc, id)?;
    let key = match kind {
        "line" => "class",
        "signal" => "type",
        _ => return Err(EditError::UnsupportedKind(kind.to_owned())),
    };
    if !crate::validate::property_choices(kind, key).contains(&style) {
        return Err(EditError::InvalidProperty(
            "Choose a connection type".into(),
        ));
    }
    for endpoint in [from, to] {
        let tag = endpoint.split('.').next().unwrap_or_default();
        if !valid_endpoint(endpoint) {
            return Err(EditError::InvalidEndpoint(endpoint.to_owned()));
        }
        declaration(&doc, tag)?;
    }
    if from == to {
        return Err(EditError::InvalidProperty(
            "Choose two different endpoints".into(),
        ));
    }
    Ok(append_declaration(
        source,
        &format!("{kind} {id}:\n  {key}: {style}\n  from: {from}\n  to: {to}\n"),
    ))
}

pub fn insert_element(
    source: &str,
    id: &str,
    kind: &str,
    subtype: &str,
    label: &str,
    x: i32,
    y: i32,
) -> Result<String, EditError> {
    let (_, doc, _) = parse(source);
    check_new_id(&doc, id)?;
    let mut contents = format!("{kind} {id}:\n  at: ({x},{y})\n");
    match kind {
        "junction" => {}
        "note" => contents.push_str(&format!("  text: {}\n", quote(label))),
        "equipment" | "valve" | "instrument" => {
            if !crate::validate::property_choices(kind, "type").contains(&subtype) {
                return Err(EditError::InvalidProperty(
                    "Choose a known symbol type".into(),
                ));
            }
            contents.push_str(&format!("  type: {subtype}\n  label: {}\n", quote(label)));
            if matches!(kind, "equipment" | "valve") {
                contents.push_str("  ports:\n    in: west\n    out: east\n");
            }
        }
        _ => return Err(EditError::UnsupportedKind(kind.to_owned())),
    }
    Ok(append_declaration(source, &contents))
}

pub fn set_property(source: &str, id: &str, key: &str, value: &str) -> Result<String, EditError> {
    let (_, doc, _) = parse(source);
    let decl = declaration(&doc, id)?;
    let kind = decl.kind.to_string();
    let raw = value;
    let value = value.trim();
    let choices = crate::validate::property_choices(&kind, key);
    let serialized = match (decl.kind, key) {
        (DeclKind::Note, "text") => Some(quote(raw)),
        (_, "label") if decl.kind != DeclKind::Junction && decl.kind != DeclKind::Note => {
            (!value.is_empty()).then(|| quote(raw))
        }
        (DeclKind::Equipment | DeclKind::Valve, "ports") => {
            return replace_ports(source, decl, value)
        }
        (DeclKind::Equipment, "size") if value.is_empty() => None,
        (DeclKind::Equipment, "size") => {
            let pair = value
                .trim_start_matches('(')
                .trim_end_matches(')')
                .split_once(',');
            let Some((w, h)) = pair.and_then(|(w, h)| {
                let w = w.trim().parse::<i32>().ok()?;
                let h = h.trim().parse::<i32>().ok()?;
                (w > 0 && h > 0).then_some((w, h))
            }) else {
                return Err(EditError::InvalidProperty(
                    "Size requires two positive integers in grid units".into(),
                ));
            };
            Some(format!("({w},{h})"))
        }
        (DeclKind::Line, "from" | "to")
        | (DeclKind::Signal, "from" | "to")
        | (DeclKind::Equipment | DeclKind::Instrument, "attach") => {
            let optional = key == "attach" || (decl.kind == DeclKind::Line && key == "to");
            if value.is_empty() && optional {
                None
            } else if valid_endpoint(value) {
                Some(value.to_owned())
            } else {
                return Err(EditError::InvalidEndpoint(value.to_owned()));
            }
        }
        _ if !choices.is_empty() && choices.contains(&value) => Some(value.to_owned()),
        _ if !choices.is_empty() && value.is_empty() && !matches!(key, "type" | "class") => None,
        _ => {
            return Err(EditError::InvalidProperty(format!(
                "Invalid value for `{key}`"
            )))
        }
    };
    Ok(rewrite_property(source, decl, key, serialized.as_deref()))
}

fn check_new_id(doc: &crate::ast::Document, id: &str) -> Result<(), EditError> {
    if !valid_id(id) {
        return Err(EditError::InvalidId(id.to_owned()));
    }
    if doc.decls.iter().any(|decl| decl.id == id) {
        return Err(EditError::DuplicateId(id.to_owned()));
    }
    Ok(())
}

fn valid_endpoint(reference: &str) -> bool {
    reference.split_once('.').map_or_else(
        || valid_id(reference),
        |(id, port)| valid_id(id) && valid_id(port),
    )
}

fn newline_for(source: &str) -> &str {
    if source.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    }
}

fn append_declaration(source: &str, declaration: &str) -> String {
    let newline = newline_for(source);
    let mut out = source.to_owned();
    if !out.is_empty() {
        if !out.ends_with(newline) {
            out.push_str(newline);
        }
        out.push_str(newline);
    }
    out.push_str(&declaration.replace('\n', newline));
    out
}

fn replace_ports(source: &str, decl: &Decl, value: &str) -> Result<String, EditError> {
    let newline = newline_for(source);
    let starts = line_starts(source);
    let mut block = String::new();
    let mut seen = std::collections::HashSet::new();
    for row in value.lines().map(str::trim).filter(|row| !row.is_empty()) {
        let (name, side) = row.split_once(':').unwrap_or((row, ""));
        let (name, side) = (name.trim(), side.trim());
        if !valid_id(name) || (!side.is_empty() && crate::model::Side::from_str(side).is_none()) {
            return Err(EditError::InvalidProperty(format!(
                "Invalid port `{row}`. Use a name and a side, such as in: west"
            )));
        }
        if !seen.insert(name) {
            return Err(EditError::InvalidProperty(format!(
                "Duplicate port name `{name}`"
            )));
        }
        block.push_str(&format!("    {name}: {side}{newline}"));
    }
    if !block.is_empty() {
        block.insert_str(0, &format!("  ports:{newline}"));
    }

    let existing = decl.form.props().iter().find(|prop| prop.key == "ports");
    let mut out = source.to_owned();
    if let DeclForm::Inline(props) = &decl.form {
        if block.is_empty() {
            return Ok(rewrite_property(source, decl, "ports", None));
        }
        let first = line_offset(&starts, decl.span.line);
        let last = starts
            .get(decl.span.line as usize)
            .copied()
            .unwrap_or(source.len());
        let header = span_range(&starts, decl.span);
        let end = props
            .last()
            .map_or(header.end, |prop| span_range(&starts, prop.span).end);
        let comment = source[end..last].trim_end_matches(['\r', '\n']);
        let mut replacement = format!("{}:{comment}{newline}", &source[first..header.end]);
        for prop in props.iter().filter(|prop| prop.key != "ports") {
            let raw = &source[span_range(&starts, prop.span)];
            let value = raw
                .split_once('=')
                .map_or("", |(_, value)| value.trim_start());
            replacement.push_str(&format!("  {}: {value}{newline}", prop.key));
        }
        replacement.push_str(&block);
        out.replace_range(first..last, &replacement);
        return Ok(out);
    }

    if let Some(prop) = existing {
        let start = line_offset(&starts, prop.span.line);
        let last_line = match &prop.value {
            PropVal::Block(children) => children
                .last()
                .map_or(prop.span.line, |child| child.span.line),
            _ => prop.span.line,
        };
        let end = starts
            .get(last_line as usize)
            .copied()
            .unwrap_or(source.len());
        // Retain comments from the old port block, including remarks on removed ports.
        let (lex_lines, _, _) = parse(source);
        let lines = &lex_lines[(prop.span.line - 1) as usize..last_line as usize];
        let mut comments = String::new();
        for line in lines {
            let last_token = line.tokens.last().map_or(0, |token| token.span.end);
            let line_start = line_offset(&starts, line.line_num);
            let next_line = starts
                .get(line.line_num as usize)
                .copied()
                .unwrap_or(source.len());
            let tail = source[(line_start + last_token)..next_line].trim();
            if tail.starts_with('#') {
                comments.push_str(&format!("  {tail}{newline}"));
            }
        }
        block.insert_str(0, &comments);
        out.replace_range(start..end, &block);
    } else if !block.is_empty() {
        if let Some(&next_line) = starts.get(decl.span.line as usize) {
            out.insert_str(next_line, &block);
        } else {
            out.push_str(newline);
            out.push_str(&block);
        }
    }
    Ok(out)
}

pub fn remove_element(source: &str, id: &str) -> Result<String, EditError> {
    let (lines, doc, mut diags) = parse(source);
    declaration(&doc, id)?;
    let diagram = normalize::normalize(&doc, &mut diags);
    let mut remove = std::collections::HashSet::from([id]);
    for line in diagram.lines.values() {
        if line.from.id == id || line.to.as_ref().is_some_and(|to| to.id == id) {
            remove.insert(&line.id);
        }
    }
    for signal in diagram.signals.values() {
        if signal.from.id == id || signal.to.id == id {
            remove.insert(&signal.id);
        }
    }
    let mut groups = Vec::new();
    for group in diagram.groups.values() {
        let members: Vec<_> = group
            .members
            .iter()
            .filter(|member| !remove.contains(member.as_str()))
            .map(String::as_str)
            .collect();
        if members.len() != group.members.len() {
            if members.is_empty() {
                remove.insert(&group.id);
            } else {
                groups.push((group.id.as_str(), members.join(", ")));
            }
        }
    }
    let starts = line_starts(source);
    let mut updated = source.to_owned();
    for decl in doc
        .decls
        .iter()
        .rev()
        .filter(|decl| remove.contains(decl.id.as_str()))
    {
        let start = line_offset(&starts, decl.span.line);
        let mut end_line = decl.span.line;
        for line in lines.iter().skip(decl.span.line as usize) {
            if line.indent == 0 && !line.is_blank && !line.is_comment {
                break;
            }
            if !line.is_blank && !line.is_comment {
                end_line = line.line_num;
            }
        }
        let end = starts
            .get(end_line as usize)
            .copied()
            .unwrap_or(source.len());
        updated.replace_range(start..end, "");
    }

    let attached = diagram
        .equipment
        .values()
        .filter(|item| {
            item.attach
                .as_ref()
                .is_some_and(|reference| remove.contains(reference.id.as_str()))
        })
        .map(|item| item.id.as_str())
        .chain(
            diagram
                .instruments
                .values()
                .filter(|item| {
                    item.attach
                        .as_ref()
                        .is_some_and(|reference| remove.contains(reference.id.as_str()))
                })
                .map(|item| item.id.as_str()),
        );
    for tag in attached.filter(|tag| !remove.contains(tag)) {
        updated = set_property(&updated, tag, "attach", "")?;
    }
    for (group, members) in groups {
        if !remove.contains(group) {
            let (_, doc, _) = parse(&updated);
            updated = rewrite_property(
                &updated,
                declaration(&doc, group)?,
                "members",
                Some(&members),
            );
        }
    }
    Ok(updated)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::GridPos;

    fn grid_pos_of(source: &str, id: &str) -> Option<GridPos> {
        let (_doc, diagram, diags) = crate::compile::analyze(source, false);
        assert!(
            !diags.has_errors(),
            "sample must compile: {:?}",
            diags.diagnostics
        );
        diagram
            .equipment
            .get(id)
            .and_then(|e| e.pos.clone())
            .or_else(|| {
                diagram
                    .valves
                    .get(id)
                    .and_then(|v| v.pos.clone())
                    .or_else(|| {
                        diagram
                            .instruments
                            .get(id)
                            .and_then(|i| i.pos.clone())
                            .or_else(|| diagram.junctions.get(id).and_then(|j| j.pos.clone()))
                    })
            })
    }

    /// Assert the edit changed nothing outside `[s..e)` of the original.
    fn assert_only_range_changed(before: &str, after: &str, changed_line: u32) {
        let b: Vec<&str> = before.lines().collect();
        let a: Vec<&str> = after.lines().collect();
        for (i, (bl, al)) in b.iter().zip(a.iter()).enumerate() {
            if (i + 1) as u32 != changed_line {
                assert_eq!(bl, al, "line {} must be untouched", i + 1);
            }
        }
    }

    const BLOCK: &str = "\
equipment T1:
  type: tank
  ports:
    out: east
  at: (2,3)

equipment P1: # trailing header comment
  type: pump_centrifugal
  ports:
    in: west

line L1:
  class: process
  from: T1.out
  to: P1.in
";

    #[test]
    fn replace_block_form() {
        let out = set_node_position(BLOCK, "T1", 7, -4).unwrap();
        assert!(out.contains("at: (7,-4)"));
        assert!(!out.contains("at: (2,3)"));
        assert_only_range_changed(BLOCK, &out, 5);
        assert_eq!(grid_pos_of(&out, "T1").map(|p| (p.x, p.y)), Some((7, -4)));
    }

    #[test]
    fn insert_block_form_after_header() {
        let out = set_node_position(BLOCK, "P1", 5, 3).unwrap();
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines[6], "equipment P1: # trailing header comment");
        assert_eq!(lines[7], "  at: (5,3)");
        assert_eq!(lines[8], "  type: pump_centrifugal");
        assert_eq!(grid_pos_of(&out, "P1").map(|p| (p.x, p.y)), Some((5, 3)));
    }

    #[test]
    fn replace_preserves_trailing_comment() {
        let src = "equipment T1:\n  type: tank\n  at: (2,3) # keep me\n";
        let out = set_node_position(src, "T1", 9, 9).unwrap();
        assert!(out.contains("at: (9,9) # keep me"));
    }

    #[test]
    fn replace_inline_form() {
        let src = "junction J1 at=(4,4)\nequipment T1:\n  type: tank\n";
        let out = set_node_position(src, "J1", 6, 2).unwrap();
        assert!(out.starts_with("junction J1 at=(6,2)\n"));
        assert_eq!(grid_pos_of(&out, "J1").map(|p| (p.x, p.y)), Some((6, 2)));
    }

    #[test]
    fn insert_inline_form_after_last_prop() {
        let src = "equipment T9 type=tank # comment\n";
        let out = set_node_position(src, "T9", 3, 4).unwrap();
        assert!(
            out.starts_with("equipment T9 type=tank at=(3,4) # comment"),
            "got: {out}"
        );
    }

    #[test]
    fn bare_header_decl_gets_block_prop() {
        // A header without colon or props parses as an empty block decl,
        // so the new prop lands indented on the next line.
        let src = "junction J1\njunction J2\n";
        let out = set_node_position(src, "J1", 1, 2).unwrap();
        assert!(
            out.starts_with("junction J1\n  at: (1,2)\njunction J2\n"),
            "got: {out}"
        );
    }

    #[test]
    fn insert_when_header_is_last_line_without_newline() {
        let src = "equipment T1:\n  type: tank\n\nequipment X9:";
        let out = set_node_position(src, "X9", 1, 1).unwrap();
        assert!(out.ends_with("equipment X9:\n  at: (1,1)\n"), "got: {out}");
    }

    #[test]
    fn malformed_at_is_repaired() {
        let src = "equipment T1:\n  type: tank\n  at: junk\n";
        let out = set_node_position(src, "T1", 2, 2).unwrap();
        assert!(out.contains("at: (2,2)"));
        assert!(!out.contains("junk"));
    }

    #[test]
    fn duplicate_at_edits_the_first() {
        let src = "equipment T1:\n  type: tank\n  at: (1,1)\n  at: (5,5)\n";
        let out = set_node_position(src, "T1", 8, 8).unwrap();
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines[2], "  at: (8,8)");
        assert_eq!(lines[3], "  at: (5,5)");
    }

    #[test]
    fn unknown_id_rejected() {
        assert_eq!(
            set_node_position(BLOCK, "NOPE", 1, 1),
            Err(EditError::UnknownId("NOPE".into()))
        );
    }

    #[test]
    fn line_is_not_positionable() {
        assert!(matches!(
            set_node_position(BLOCK, "L1", 1, 1),
            Err(EditError::NotPositionable { .. })
        ));
    }

    #[test]
    fn framed_group_member_rejected() {
        let src = "\
equipment T1:
  type: tank

equipment T2:
  type: tank

group M1:
  members: T1
  frame: true
  label: \"Module\"
";
        assert_eq!(
            set_node_position(src, "T1", 1, 1),
            Err(EditError::FramedGroupMember {
                id: "T1".into(),
                group: "M1".into()
            })
        );
        // Non-members stay editable.
        assert!(set_node_position(src, "T2", 1, 1).is_ok());
    }

    #[test]
    fn framed_group_itself_is_movable() {
        let src = "\
equipment T1:
  type: tank

group M1:
  members: T1
  frame: true
";
        let out = set_node_position(src, "M1", 7, 3).unwrap();
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines[3], "group M1:");
        assert_eq!(lines[4], "  at: (7,3)");

        // Unframed groups are not positionable.
        let plain = "equipment T1:\n  type: tank\n\ngroup G1:\n  members: T1\n";
        assert!(matches!(
            set_node_position(plain, "G1", 1, 1),
            Err(EditError::NotPositionable { .. })
        ));
    }

    #[test]
    fn edit_survives_unrelated_errors() {
        let src = "equipment T1:\n  type: tank\n  at: (2,3)\n\nline L9:\n  from: A.b\n  to: C.d\n";
        let out = set_node_position(src, "T1", 4, 4).unwrap();
        assert!(out.contains("at: (4,4)"));
    }
}
