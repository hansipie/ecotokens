pub mod embed;
pub mod hnsw;
pub mod index;
pub mod outline;
pub mod query;
pub mod symbols;
pub mod text_docs;

/// Extensions parsed into symbols with a tree-sitter grammar.
pub const CODE_EXTENSIONS: &[&str] = &[
    "rs", "py", "js", "ts", "jsx", "tsx", "c", "h", "cpp", "cc", "cxx", "hpp", "hh", "hxx", "gd",
    "go", "java", "sh", "bash", "html", "css",
];

/// Code extensions whose symbols leave part of the file out, or overlap: Java
/// methods sit inside their class, shell commands outside any function, HTML
/// outside any element with an `id`. Search splits these files into line
/// windows, so nothing goes missing; their symbols still feed `outline`,
/// `symbol` and `trace`.
pub const SEARCH_BY_LINES_EXTENSIONS: &[&str] = &["java", "sh", "bash", "html", "css"];

/// True when search splits files with extension `ext` into line windows even
/// though they have symbols.
pub fn is_searched_by_lines(ext: &str) -> bool {
    SEARCH_BY_LINES_EXTENSIONS.contains(&ext)
}

/// Extensions split into structural sections (headings, tables, top-level keys).
pub const TEXT_DOC_EXTENSIONS: &[&str] = &["md", "markdown", "toml", "json", "yaml", "yml"];

/// Extensions indexed as plain text, chunked by lines.
pub const PLAIN_TEXT_EXTENSIONS: &[&str] = &["txt"];

/// True when `ext` has a tree-sitter grammar for symbol extraction.
pub fn is_code_extension(ext: &str) -> bool {
    CODE_EXTENSIONS.contains(&ext)
}

/// True when `ext` is a structured text document (Markdown, TOML, JSON, YAML).
pub fn is_text_doc_extension(ext: &str) -> bool {
    TEXT_DOC_EXTENSIONS.contains(&ext)
}

/// Directories never indexed or watched, whatever `.gitignore` says: caches,
/// virtualenvs and dependency trees that hold no project source and can be
/// rewritten constantly by the tools that own them.
pub const NOISY_INDEX_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "__pycache__",
    ".venv",
    "venv",
    ".cache",
    ".mypy_cache",
    ".pytest_cache",
    ".ruff_cache",
    ".tox",
    ".next",
    ".gradle",
];

/// True when `name` is one of [`NOISY_INDEX_DIRS`].
pub fn is_noisy_dir_name(name: &str) -> bool {
    NOISY_INDEX_DIRS.contains(&name)
}

/// True when any directory component of `rel` (a path relative to the indexed
/// root) is one of [`NOISY_INDEX_DIRS`].
pub fn is_in_noisy_dir(rel: &std::path::Path) -> bool {
    let mut components = rel.components().peekable();
    while let Some(component) = components.next() {
        // The last component is the file itself, not a directory.
        if components.peek().is_none() {
            break;
        }
        if let std::path::Component::Normal(name) = component {
            if name.to_str().is_some_and(is_noisy_dir_name) {
                return true;
            }
        }
    }
    false
}

/// Common list of indexable file extensions used across the codebase.
pub fn is_indexable_extension(ext: &str) -> bool {
    is_code_extension(ext) || is_text_doc_extension(ext) || PLAIN_TEXT_EXTENSIONS.contains(&ext)
}
