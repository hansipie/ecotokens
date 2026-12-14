use ecotokens::search::index::{open_or_create_index, IndexOptions};
use ecotokens::search::symbols::{lookup_symbol, parse_symbols, write_symbols};
use std::fs;
use tempfile::TempDir;

// ── T046 — parse_symbols ──────────────────────────────────────────────────────

#[test]
fn parse_rust_extracts_fn_and_struct() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("lib.rs");
    fs::write(
        &path,
        "pub fn greet(name: &str) -> String { format!(\"hi {name}\") }\npub struct Foo;\n",
    )
    .unwrap();
    let symbols = parse_symbols(&path).unwrap();
    assert!(!symbols.is_empty(), "should extract at least one symbol");
    let kinds: Vec<&str> = symbols.iter().map(|s| s.kind.as_str()).collect();
    assert!(kinds.contains(&"fn"), "should extract fn, got: {kinds:?}");
    assert!(
        kinds.contains(&"struct"),
        "should extract struct, got: {kinds:?}"
    );
}

#[test]
fn parse_empty_file_returns_empty() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("empty.rs");
    fs::write(&path, "").unwrap();
    let symbols = parse_symbols(&path).unwrap();
    assert!(symbols.is_empty(), "empty file should yield no symbols");
}

#[test]
fn parse_rust_extracts_impl() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("types.rs");
    fs::write(
        &path,
        "pub struct Bar;\nimpl Bar { pub fn new() -> Self { Bar } }\n",
    )
    .unwrap();
    let symbols = parse_symbols(&path).unwrap();
    let kinds: Vec<&str> = symbols.iter().map(|s| s.kind.as_str()).collect();
    assert!(
        kinds.contains(&"impl") || kinds.contains(&"fn"),
        "should extract impl or fn inside impl, got: {kinds:?}"
    );
}

#[test]
fn symbol_ids_are_stable() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("lib.rs");
    fs::write(&path, "pub fn hello() {}\n").unwrap();
    let s1 = parse_symbols(&path).unwrap();
    let s2 = parse_symbols(&path).unwrap();
    assert!(!s1.is_empty());
    assert_eq!(s1[0].id, s2[0].id, "IDs should be stable across calls");
}

#[test]
fn symbol_id_contains_name_and_kind() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("foo.rs");
    fs::write(&path, "pub fn do_thing() {}\n").unwrap();
    let symbols = parse_symbols(&path).unwrap();
    let fn_sym = symbols.iter().find(|s| s.kind == "fn").unwrap();
    assert!(
        fn_sym.id.contains("do_thing"),
        "ID should contain function name, got: {}",
        fn_sym.id
    );
    assert!(
        fn_sym.id.contains("fn"),
        "ID should contain kind 'fn', got: {}",
        fn_sym.id
    );
}

// ── T048 — lookup_symbol ──────────────────────────────────────────────────────

#[test]
fn lookup_invalid_id_returns_none_or_error() {
    let idx = TempDir::new().unwrap();
    let result = lookup_symbol("nonexistent::ghost#fn", idx.path());
    match result {
        Ok(None) => {}
        Ok(Some(_)) => panic!("should not return a snippet for unknown id"),
        Err(_) => {} // acceptable for an empty/missing index
    }
}

#[test]
fn lookup_valid_id_returns_source_snippet() {
    let dir = TempDir::new().unwrap();
    let idx = TempDir::new().unwrap();
    let path = dir.path().join("lib.rs");
    fs::write(&path, "pub fn compute(x: u32) -> u32 { x * 2 }\n").unwrap();

    let symbols = parse_symbols(&path).unwrap();
    assert!(!symbols.is_empty(), "parse_symbols should find fn compute");

    // Index the symbols so lookup_symbol can find them
    let opts = IndexOptions {
        reset: false,
        path: dir.path().to_path_buf(),
        index_dir: idx.path().to_path_buf(),
        progress: None,
        embed_provider: ecotokens::config::settings::EmbedProvider::None,
        log_tx: None,
    };
    let index = open_or_create_index(&opts.index_dir, opts.reset).unwrap();
    let mut writer = index.writer(50_000_000).unwrap();
    write_symbols(&symbols, &mut writer).unwrap();
    writer.commit().unwrap();

    let sym = symbols.iter().find(|s| s.kind == "fn").unwrap();
    let snippet = lookup_symbol(&sym.id, idx.path()).unwrap();
    assert!(
        snippet.is_some(),
        "should return source for valid id after indexing"
    );
    assert!(
        snippet.unwrap().contains("compute"),
        "snippet should contain the function name"
    );
}

// ── GDScript ──────────────────────────────────────────────────────────────────

const GDSCRIPT_FIXTURE: &str = "class_name Player\nextends CharacterBody2D\n\nsignal died(reason)\n\nenum State { IDLE, RUN }\n\nconst SPEED := 200.0\nvar hp: int = 3\n\nfunc _ready() -> void:\n\ttake_damage(1)\n\nstatic func create() -> Player:\n\treturn Player.new()\n\nfunc take_damage(amount: int) -> void:\n\thp -= amount\n\nclass Inventory:\n\tvar items = []\n";

#[test]
fn parse_gdscript_extracts_declarations() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("player.gd");
    fs::write(&path, GDSCRIPT_FIXTURE).unwrap();
    let symbols = parse_symbols(&path).unwrap();
    let found: Vec<(String, String)> = symbols
        .iter()
        .map(|s| (s.name.clone(), s.kind.clone()))
        .collect();
    for (name, kind) in [
        ("Player", "struct"),
        ("died", "signal"),
        ("State", "enum"),
        ("_ready", "fn"),
        ("create", "fn"),
        ("take_damage", "fn"),
        ("Inventory", "struct"),
    ] {
        assert!(
            found.contains(&(name.to_string(), kind.to_string())),
            "missing {name}#{kind}, got: {found:?}"
        );
    }
    let ready = symbols.iter().find(|s| s.name == "_ready").unwrap();
    assert_eq!(ready.id, "player.gd::_ready#fn");
    assert_eq!(ready.line_start, 10);
}

/// The `(name, kind)` pairs parsed from `content` saved as `file`.
fn parse_pairs(file: &str, content: &str) -> Vec<(String, String)> {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join(file);
    fs::write(&path, content).unwrap();
    parse_symbols(&path)
        .unwrap()
        .iter()
        .map(|s| (s.name.clone(), s.kind.clone()))
        .collect()
}

fn pairs(expected: &[(&str, &str)]) -> Vec<(String, String)> {
    expected
        .iter()
        .map(|(n, k)| (n.to_string(), k.to_string()))
        .collect()
}

#[test]
fn parse_go_extracts_functions_methods_and_types() {
    let found = parse_pairs(
        "main.go",
        "package main\n\nimport \"fmt\"\n\nfunc main() { fmt.Println(run()) }\n\n\
         func (s *Server) Run() error { return nil }\n\ntype Server struct{}\n\n\
         type (\n\tID int\n\tName string\n)\n\nvar x = 1\n",
    );
    assert_eq!(
        found,
        pairs(&[
            ("main", "fn"),
            ("Run", "fn"),
            ("Server", "type"),
            ("ID", "type"),
            ("Name", "type"),
        ])
    );
}

#[test]
fn parse_go_single_type_keeps_its_keyword() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("t.go");
    fs::write(&path, "package t\n\ntype Server struct{}\n").unwrap();
    let symbols = parse_symbols(&path).unwrap();
    assert_eq!(symbols[0].id, "t.go::Server#type");
    assert_eq!(symbols[0].source, "type Server struct{}");
    assert_eq!(symbols[0].line_start, 2);
}

#[test]
fn parse_java_extracts_types_and_their_members() {
    let found = parse_pairs(
        "App.java",
        "package a;\n\nimport b.C;\n\npublic class App {\n    App() {}\n    void run() {}\n    \
         class Inner { void hidden() {} }\n}\n\ninterface Service { void call(); }\n\n\
         enum Mode { ON, OFF; boolean active() { return true; } }\n\nrecord Point(int x) {}\n",
    );
    assert_eq!(
        found,
        pairs(&[
            ("App", "struct"),
            ("App", "fn"),
            ("run", "fn"),
            ("Service", "interface"),
            ("call", "fn"),
            ("Mode", "enum"),
            ("active", "fn"),
            ("Point", "struct"),
        ])
    );
}

#[test]
fn parse_shell_extracts_both_function_syntaxes() {
    let found = parse_pairs(
        "build.sh",
        "#!/bin/sh\nbuild() { echo hi; }\nfunction deploy { echo x; }\necho top\n",
    );
    assert_eq!(found, pairs(&[("build", "fn"), ("deploy", "fn")]));
}

#[test]
fn parse_bash_extension_is_parsed_like_sh() {
    assert!(ecotokens::search::is_code_extension("bash"));
    assert!(ecotokens::search::is_searched_by_lines("bash"));
    let found = parse_pairs(
        "setup.bash",
        "#!/usr/bin/env bash\ninstall() { echo i; }\nfunction clean { echo c; }\ninstall\n",
    );
    assert_eq!(found, pairs(&[("install", "fn"), ("clean", "fn")]));
}

#[test]
fn parse_css_extracts_rules_media_and_keyframes() {
    let found = parse_pairs(
        "site.css",
        "@import 'a.css';\n.btn,\n  a::before { color: red; }\n#main > p { margin: 0 }\n\
         @media screen and (max-width: 600px) { .a { x: y } }\n@keyframes spin { from { a: b } }\n",
    );
    assert_eq!(
        found,
        pairs(&[
            (".btn, a::before", "rule"),
            ("#main > p", "rule"),
            ("@media screen and (max-width: 600px)", "media"),
            ("@keyframes spin", "keyframes"),
        ])
    );
}

#[test]
fn parse_html_extracts_elements_with_an_id_at_any_depth() {
    let found = parse_pairs(
        "index.html",
        "<!DOCTYPE html>\n<html><body>\n<div id=\"main\"><p ID='intro'>Hi</p><p>no id</p></div>\n\
         <span id=bare>t</span><img id=\"logo\" />\n<script id=\"boot\">go()</script>\n\
         <div id=\"\">empty</div>\n</body></html>\n",
    );
    assert_eq!(
        found,
        pairs(&[
            ("main", "element"),
            ("intro", "element"),
            ("bare", "element"),
            ("logo", "element"),
            ("boot", "element"),
        ])
    );
}
