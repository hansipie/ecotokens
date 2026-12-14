use serde::{Deserialize, Serialize};
use std::path::Path;
use tantivy::collector::TopDocs;
use tantivy::query::TermQuery;
use tantivy::schema::IndexRecordOption;
use tantivy::schema::Value;
use tantivy::{doc, IndexWriter, TantivyDocument};
use tantivy::{Index, ReloadPolicy, Term};
use tree_sitter::{Language, Node, Parser};

use super::index::build_schema;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Symbol {
    /// Stable ID: "{rel_file_path}::{name}#{kind}"
    pub id: String,
    pub name: String,
    /// "fn" | "struct" | "impl" | "enum" | "trait" | "interface" | "type" | "signal" | "rule" | "media"
    /// | "keyframes" | "element" | "h1" | "h2" | "h3" | "table" | "key"
    pub kind: String,
    pub file_path: String,
    pub line_start: u64,
    pub line_end: u64,
    pub source: String,
}

#[derive(Debug)]
pub enum SymbolError {
    Io(std::io::Error),
    Parse,
}

impl std::fmt::Display for SymbolError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SymbolError::Io(e) => write!(f, "io error: {e}"),
            SymbolError::Parse => write!(f, "parse error"),
        }
    }
}

impl From<std::io::Error> for SymbolError {
    fn from(e: std::io::Error) -> Self {
        SymbolError::Io(e)
    }
}

impl std::error::Error for SymbolError {}

fn language_for_ext(ext: &str) -> Option<Language> {
    match ext {
        "rs" => Some(tree_sitter_rust::LANGUAGE.into()),
        "py" => Some(tree_sitter_python::LANGUAGE.into()),
        "ts" => Some(tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into()),
        "tsx" => Some(tree_sitter_typescript::LANGUAGE_TSX.into()),
        "js" | "jsx" => Some(tree_sitter_javascript::LANGUAGE.into()),
        "c" | "h" => Some(tree_sitter_c::LANGUAGE.into()),
        "cpp" | "cc" | "cxx" | "hpp" | "hh" | "hxx" => Some(tree_sitter_cpp::LANGUAGE.into()),
        "gd" => Some(tree_sitter_gdscript::LANGUAGE.into()),
        "go" => Some(tree_sitter_go::LANGUAGE.into()),
        "java" => Some(tree_sitter_java::LANGUAGE.into()),
        "sh" | "bash" => Some(tree_sitter_bash::LANGUAGE.into()),
        "html" => Some(tree_sitter_html::LANGUAGE.into()),
        "css" => Some(tree_sitter_css::LANGUAGE.into()),
        _ => None,
    }
}

/// Node kinds that represent top-level declarations for each language.
fn is_declaration_node(node_kind: &str) -> Option<&'static str> {
    match node_kind {
        "function_item" => Some("fn"),
        "struct_item" => Some("struct"),
        "impl_item" => Some("impl"),
        "enum_item" => Some("enum"),
        "trait_item" => Some("trait"),
        "function_definition" => Some("fn"), // Python, C, C++, GDScript
        "class_definition" => Some("struct"), // Python, GDScript
        "function_declaration" => Some("fn"), // JS
        "class_declaration" => Some("struct"), // JS
        "struct_specifier" => Some("struct"), // C, C++
        "enum_specifier" => Some("enum"),    // C, C++
        "type_definition" => Some("type"),   // C (typedef)
        "class_specifier" => Some("struct"), // C++
        "namespace_definition" => Some("namespace"), // C++
        "class_name_statement" => Some("struct"), // GDScript (`class_name Foo`)
        "enum_definition" => Some("enum"),   // GDScript
        "signal_statement" => Some("signal"), // GDScript
        _ => None,
    }
}

/// Top-level declaration kinds for `ext`. Go, Java, shell and CSS have their
/// own table, so their node kinds never change what the other languages
/// extract; every other language uses [`is_declaration_node`]. Go types are
/// handled apart, one symbol per `type_spec`.
fn declaration_kind(ext: &str, node_kind: &str) -> Option<&'static str> {
    match ext {
        "go" => match node_kind {
            "function_declaration" | "method_declaration" => Some("fn"),
            _ => None,
        },
        "java" => match node_kind {
            "class_declaration" | "record_declaration" => Some("struct"),
            "interface_declaration" | "annotation_type_declaration" => Some("interface"),
            "enum_declaration" => Some("enum"),
            _ => None,
        },
        "sh" | "bash" => match node_kind {
            "function_definition" => Some("fn"),
            _ => None,
        },
        "css" => match node_kind {
            "rule_set" => Some("rule"),
            "media_statement" => Some("media"),
            "keyframes_statement" => Some("keyframes"),
            _ => None,
        },
        _ => is_declaration_node(node_kind),
    }
}

/// Extract the declaration name from a node (first `identifier` child, or
/// `name` child for GDScript).
/// For C/C++ functions, the name is nested inside `function_declarator` or
/// `pointer_declarator`, so we recurse into those.
fn extract_name<'a>(node: tree_sitter::Node<'a>, source: &'a str) -> Option<&'a str> {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if matches!(child.kind(), "identifier" | "type_identifier" | "name") {
            return child.utf8_text(source.as_bytes()).ok();
        }
        if matches!(child.kind(), "function_declarator" | "pointer_declarator") {
            if let Some(name) = extract_name(child, source) {
                return Some(name);
            }
        }
    }
    None
}

/// The text of the node's `name` field (Go, Java, shell declarations).
fn field_name(node: Node<'_>, source: &str) -> Option<String> {
    let name = node.child_by_field_name("name")?;
    let text = name.utf8_text(source.as_bytes()).ok()?.trim();
    (!text.is_empty()).then(|| text.to_string())
}

/// The prelude of a CSS statement, before its block, on one line: the
/// selectors of a rule (`.btn, a::before`), or the at-rule and its query
/// (`@media screen and (max-width: 600px)`, `@keyframes spin`).
fn css_header(node: Node<'_>, source: &str) -> Option<String> {
    let text = node.utf8_text(source.as_bytes()).ok()?;
    let head = text.split('{').next().unwrap_or("");
    let header = head.split_whitespace().collect::<Vec<_>>().join(" ");
    (!header.is_empty()).then_some(header)
}

/// The value of an HTML element's `id` attribute, if it has a non-empty one.
fn html_id(element: Node<'_>, source: &str) -> Option<String> {
    let mut cursor = element.walk();
    let tag = element
        .children(&mut cursor)
        .find(|c| matches!(c.kind(), "start_tag" | "self_closing_tag"))?;
    let mut tag_cursor = tag.walk();
    for attr in tag.children(&mut tag_cursor) {
        if attr.kind() != "attribute" {
            continue;
        }
        let mut attr_cursor = attr.walk();
        let parts: Vec<Node<'_>> = attr.children(&mut attr_cursor).collect();
        let is_id = parts.iter().any(|p| {
            p.kind() == "attribute_name"
                && p.utf8_text(source.as_bytes())
                    .is_ok_and(|n| n.eq_ignore_ascii_case("id"))
        });
        if !is_id {
            continue;
        }
        let value = parts.iter().find_map(|p| match p.kind() {
            "attribute_value" => Some(*p),
            "quoted_attribute_value" => p.named_child(0),
            _ => None,
        })?;
        let text = value.utf8_text(source.as_bytes()).ok()?.trim();
        return (!text.is_empty()).then(|| text.to_string());
    }
    None
}

/// One symbol per HTML element that has an `id`, at any depth. Walks with an
/// explicit stack, so a deeply nested page cannot overflow the call stack.
fn html_symbols(root: Node<'_>, rel: &str, source: &str) -> Vec<Symbol> {
    let mut symbols = Vec::new();
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        if matches!(node.kind(), "element" | "script_element" | "style_element") {
            if let Some(id) = html_id(node, source) {
                symbols.push(symbol_at(rel, &id, "element", node, source));
            }
        }
        let mut cursor = node.walk();
        let children: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
        // Reversed, so elements come out in document order.
        stack.extend(children.into_iter().rev());
    }
    symbols
}

/// The methods and constructors declared in the body of a Java type (an
/// enum's sit after its constants, in `enum_body_declarations`).
fn java_member_symbols(decl: Node<'_>, rel: &str, source: &str, symbols: &mut Vec<Symbol>) {
    let Some(body) = decl.child_by_field_name("body") else {
        return;
    };
    let mut cursor = body.walk();
    let mut members: Vec<Node<'_>> = Vec::new();
    for child in body.named_children(&mut cursor) {
        if child.kind() == "enum_body_declarations" {
            let mut inner = child.walk();
            members.extend(child.named_children(&mut inner));
        } else {
            members.push(child);
        }
    }
    for member in members {
        if matches!(
            member.kind(),
            "method_declaration" | "constructor_declaration"
        ) {
            if let Some(name) = field_name(member, source) {
                symbols.push(symbol_at(rel, &name, "fn", member, source));
            }
        }
    }
}

/// A symbol covering `node`, with ID `"{rel}::{name}#{kind}"`.
fn symbol_at(rel: &str, name: &str, kind: &str, node: Node<'_>, source: &str) -> Symbol {
    let end_byte = node.end_byte().min(source.len());
    Symbol {
        id: format!("{rel}::{name}#{kind}"),
        name: name.to_string(),
        kind: kind.to_string(),
        file_path: rel.to_string(),
        line_start: node.start_position().row as u64,
        line_end: node.end_position().row as u64,
        source: source[node.start_byte()..end_byte].to_string(),
    }
}

/// Parse symbols from a source file using tree-sitter AST.
/// Returns an empty vec for unsupported file extensions (no error).
pub fn parse_symbols(path: &Path) -> Result<Vec<Symbol>, SymbolError> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    let lang = match language_for_ext(ext) {
        Some(l) => l,
        None => return Ok(vec![]),
    };

    let content = std::fs::read_to_string(path)?;
    if content.is_empty() {
        return Ok(vec![]);
    }

    let mut parser = Parser::new();
    parser.set_language(&lang).map_err(|_| SymbolError::Parse)?;
    let tree = parser.parse(&content, None).ok_or(SymbolError::Parse)?;

    let rel = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let root = tree.root_node();
    if ext == "html" {
        return Ok(html_symbols(root, rel, &content));
    }

    let mut symbols = Vec::new();
    let mut cursor = root.walk();
    for child in root.children(&mut cursor) {
        if ext == "go" && child.kind() == "type_declaration" {
            let mut spec_cursor = child.walk();
            let specs: Vec<Node<'_>> = child
                .named_children(&mut spec_cursor)
                .filter(|n| n.kind() == "type_spec")
                .collect();
            // `type S struct{}` keeps its keyword; a grouped `type ( … )`
            // yields one symbol per type.
            let single = specs.len() == 1;
            for spec in specs {
                if let Some(name) = field_name(spec, &content) {
                    let node = if single { child } else { spec };
                    symbols.push(symbol_at(rel, &name, "type", node, &content));
                }
            }
            continue;
        }
        let Some(kind) = declaration_kind(ext, child.kind()) else {
            continue;
        };
        let name = match ext {
            "go" | "java" | "sh" | "bash" => field_name(child, &content),
            "css" => css_header(child, &content),
            _ => extract_name(child, &content).map(str::to_string),
        };
        let Some(name) = name else {
            continue;
        };
        symbols.push(symbol_at(rel, &name, kind, child, &content));
        if ext == "java" {
            java_member_symbols(child, rel, &content, &mut symbols);
        }
    }

    Ok(symbols)
}

/// Write a list of symbols into an open tantivy IndexWriter.
/// Caller is responsible for calling writer.commit().
pub fn write_symbols(symbols: &[Symbol], writer: &mut IndexWriter) -> tantivy::Result<()> {
    let (_, file_path_field, content_field, kind_field, line_start_field, symbol_id_field) =
        build_schema();
    for sym in symbols {
        writer.add_document(doc!(
            file_path_field => sym.file_path.clone(),
            content_field   => sym.source.clone(),
            kind_field      => "symbol",
            line_start_field => sym.line_start,
            symbol_id_field => sym.id.clone(),
        ))?;
    }
    Ok(())
}

/// Look up a symbol by stable ID from the tantivy symbolic index.
/// Returns None if the ID is not found or the index is empty/missing.
pub fn lookup_symbol(id: &str, index_dir: &Path) -> tantivy::Result<Option<String>> {
    let index = match Index::open_in_dir(index_dir) {
        Ok(i) => i,
        Err(_) => return Ok(None),
    };
    let (_, _, content_field, _, _, symbol_id_field) = build_schema();

    let reader = index
        .reader_builder()
        .reload_policy(ReloadPolicy::OnCommitWithDelay)
        .try_into()?;
    let searcher = reader.searcher();

    let term = Term::from_field_text(symbol_id_field, id);
    let query = TermQuery::new(term, IndexRecordOption::Basic);
    let top_docs = searcher.search(&query, &TopDocs::with_limit(1).order_by_score())?;

    if let Some((_, addr)) = top_docs.first() {
        let doc: TantivyDocument = searcher.doc(*addr)?;
        let source = doc
            .get_first(content_field)
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        return Ok(source);
    }
    Ok(None)
}
