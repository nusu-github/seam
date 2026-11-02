//! A program from its files: the root file and, through `import "<path>"`,
//! the files it names (spec 3.10, D38). The result is one module whose items
//! are those of every file, in reading order, with the root's namespace.
//!
//! Reading is done through a closure, so the library itself performs no I/O
//! and a test can feed files from memory.

use std::path::{Component, Path, PathBuf};

use seam_base::diag::Diagnostic;
use seam_base::source::{SourceFile, SourceMap, Span};
use seam_syntax::ast::{Ident, Item, Module};
use seam_syntax::parser::parse_at;

/// A reader of source text by path.
pub type Read<'a> = &'a mut dyn FnMut(&Path) -> std::io::Result<String>;

/// A loaded program.
#[derive(Clone, Debug)]
pub struct Loaded {
    /// Every file read, the root first, each at its base offset.
    pub map: SourceMap,
    /// The items of every file in reading order: an imported file's items
    /// come before the items of the file that imports it, since the
    /// `import` stands at its top.
    pub module: Module,
}

/// Load the program rooted at `root`. Errors come with the map of the files
/// read so far, so that they can be rendered.
pub fn load(root: &Path, read: Read) -> Result<Loaded, (SourceMap, Vec<Diagnostic>)> {
    let mut loader = Loader {
        map: SourceMap::default(),
        diagnostics: Vec::new(),
        items: Vec::new(),
        visited: Vec::new(),
        namespace: None,
        root_seen: false,
    };
    loader.visit(root, None, read);
    if loader.diagnostics.iter().any(Diagnostic::is_error) {
        return Err((loader.map, loader.diagnostics));
    }
    Ok(Loaded {
        map: loader.map,
        module: Module {
            namespace: loader.namespace,
            items: loader.items,
        },
    })
}

struct Loader {
    map: SourceMap,
    diagnostics: Vec<Diagnostic>,
    items: Vec<Item>,
    visited: Vec<PathBuf>,
    namespace: Option<Ident>,
    root_seen: bool,
}

impl Loader {
    fn visit(&mut self, path: &Path, from: Option<Span>, read: Read) {
        let key = normalize(path);
        if self.visited.contains(&key) {
            // Read once: a repeated import, or a cycle.
            return;
        }
        self.visited.push(key.clone());
        let text = match read(path) {
            Ok(text) => text,
            Err(error) => {
                let message = format!("cannot read `{}`: {error}", path.display());
                let diagnostic = match from {
                    Some(span) => Diagnostic::error(message).with_label(span, "imported here"),
                    None => Diagnostic::error(message),
                };
                self.diagnostics.push(diagnostic);
                return;
            }
        };
        let file = SourceFile::new(path.display().to_string(), text);
        let base = self.map.add(file.clone());
        let module = match parse_at(&file, base) {
            Ok(module) => module,
            Err(diagnostics) => {
                self.diagnostics.extend(diagnostics);
                return;
            }
        };
        if !self.root_seen {
            self.root_seen = true;
            match &module.namespace {
                Some(namespace) => self.namespace = Some(namespace.clone()),
                None => self.diagnostics.push(
                    Diagnostic::error(format!(
                        "the root file `{}` declares no `namespace`",
                        path.display()
                    ))
                    .with_note("a program starts with `namespace <name>`; only a file read through `import` may leave it out (spec 3.10)"),
                ),
            }
        } else if let (Some(namespace), Some(root)) = (&module.namespace, &self.namespace)
            && namespace.name != root.name
        {
            self.diagnostics.push(
                Diagnostic::error(format!(
                    "`{}` declares namespace `{}`, but the root file is `{}`",
                    path.display(),
                    namespace.name,
                    root.name
                ))
                .with_label(namespace.span, "declared here")
                .with_label(root.span, "the root's namespace")
                .with_note("a pack has one namespace; an imported file may omit the declaration and inherit it (spec 3.10)"),
            );
        }
        let dir = path.parent().unwrap_or_else(|| Path::new(""));
        for item in module.items {
            match item {
                Item::Import(decl) => {
                    let target = resolve(dir, &decl.path);
                    if normalize(&target) == key {
                        self.diagnostics.push(
                            Diagnostic::error("a file cannot import itself")
                                .with_label(decl.span, "here"),
                        );
                        continue;
                    }
                    self.visit(&target, Some(decl.path_span), read);
                }
                other => self.items.push(other),
            }
        }
    }
}

/// `dir/<path>`, with `.seam` added when the path names no extension.
fn resolve(dir: &Path, path: &str) -> PathBuf {
    let mut target = dir.join(path);
    if target.extension().is_none() {
        target.set_extension("seam");
    }
    target
}

/// A path made absolute and freed of `.` and `..`, without touching the
/// file system, so that two spellings of one file compare equal.
fn normalize(path: &Path) -> PathBuf {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let mut out = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}
