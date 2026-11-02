//! Diagnostics. Producers build [`Diagnostic`] values, which know nothing
//! of how they are shown; [`render`] draws them as plain text through
//! `codespan-reporting`. A language server would map them to its own
//! diagnostic type instead and never render.

use crate::source::{SourceFile, SourceMap, Span};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Label {
    pub span: Span,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub severity: Severity,
    pub message: String,
    pub labels: Vec<Label>,
    pub notes: Vec<String>,
    pub help: Option<String>,
}

impl Diagnostic {
    pub fn new(severity: Severity, message: impl Into<String>) -> Self {
        Self {
            severity,
            message: message.into(),
            labels: Vec::new(),
            notes: Vec::new(),
            help: None,
        }
    }

    pub fn error(message: impl Into<String>) -> Self {
        Self::new(Severity::Error, message)
    }

    pub fn warning(message: impl Into<String>) -> Self {
        Self::new(Severity::Warning, message)
    }

    pub fn with_label(mut self, span: Span, message: impl Into<String>) -> Self {
        self.labels.push(Label {
            span,
            message: message.into(),
        });
        self
    }

    pub fn with_note(mut self, note: impl Into<String>) -> Self {
        self.notes.push(note.into());
        self
    }

    pub fn with_help(mut self, help: impl Into<String>) -> Self {
        self.help = Some(help.into());
        self
    }

    pub fn is_error(&self) -> bool {
        self.severity == Severity::Error
    }
}

/// Render diagnostics for one file as plain text, without colour:
///
/// ```text
/// error: `pulse` requires a position, but `tick` has none
///   --> main.seam:2:5
///   |
/// 2 |     pulse()
///   |     ^^^^^^^ called here
///   |
///   = note: `@e[Boss, distance <= 10]` measures from the executor position
///   = help: `for p in @a at p { pulse() }`
///
/// ```
///
/// The first label is the primary one, underlined with `^`; the others
/// are drawn with `-`.
pub fn render(file: &SourceFile, diagnostics: &[Diagnostic]) -> String {
    let mut map = SourceMap::default();
    map.add(file.clone());
    render_map(&map, diagnostics)
}

/// `render` over several files: each label is drawn in the file its span
/// lies in, named as the loader named it.
pub fn render_map(map: &SourceMap, diagnostics: &[Diagnostic]) -> String {
    use codespan_reporting::diagnostic as cs;
    use codespan_reporting::files::SimpleFiles;
    use codespan_reporting::term::{self, Chars, Config};

    let mut files = SimpleFiles::new();
    let ids: Vec<usize> = map
        .files()
        .iter()
        .map(|file| files.add(file.name.as_str(), file.text.as_str()))
        .collect();
    let config = Config {
        chars: Chars::ascii(),
        ..Config::default()
    };
    let mut out = String::new();
    for diagnostic in diagnostics {
        let severity = match diagnostic.severity {
            Severity::Error => cs::Severity::Error,
            Severity::Warning => cs::Severity::Warning,
        };
        let labels: Vec<_> = diagnostic
            .labels
            .iter()
            .enumerate()
            .filter_map(|(index, label)| {
                let style = if index == 0 {
                    cs::LabelStyle::Primary
                } else {
                    cs::LabelStyle::Secondary
                };
                let (file, range) = map.locate(label.span)?;
                Some(cs::Label::new(style, ids[file], range).with_message(&label.message))
            })
            .collect();
        let mut notes: Vec<String> = diagnostic
            .notes
            .iter()
            .map(|note| format!("note: {note}"))
            .collect();
        if let Some(help) = &diagnostic.help {
            notes.push(format!("help: {help}"));
        }
        let drawn = cs::Diagnostic::new(severity)
            .with_message(&diagnostic.message)
            .with_labels(labels)
            .with_notes(notes);
        if term::emit_to_string(&mut out, &config, &files, &drawn).is_err() {
            // A span outside the file: a bug in a producer, not a reason
            // to lose the message.
            let kind = match diagnostic.severity {
                Severity::Error => "error",
                Severity::Warning => "warning",
            };
            out.push_str(&format!("{kind}: {}\n", diagnostic.message));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_a_labelled_error() {
        let file = SourceFile::new("main.seam", "tick {\n    pulse()\n}\n");
        let diagnostic = Diagnostic::error("`pulse` requires a position, but `tick` has none")
            .with_label(Span::new(11, 18), "called here")
            .with_label(Span::new(0, 4), "in `tick`")
            .with_note("`@e[Boss, distance <= 10]` measures from the executor position")
            .with_help("`for p in @a at p { pulse() }`");
        let expected = "\
error: `pulse` requires a position, but `tick` has none
  --> main.seam:2:5
  |
1 | tick {
  | ---- in `tick`
2 |     pulse()
  |     ^^^^^^^ called here
  |
  = note: `@e[Boss, distance <= 10]` measures from the executor position
  = help: `for p in @a at p { pulse() }`

";
        assert_eq!(render(&file, &[diagnostic]), expected);
    }

    #[test]
    fn renders_without_a_label() {
        let file = SourceFile::new("main.seam", "");
        let diagnostic = Diagnostic::warning("nothing to do");
        assert_eq!(render(&file, &[diagnostic]), "warning: nothing to do\n\n");
    }
}
