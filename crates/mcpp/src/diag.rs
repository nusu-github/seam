//! Diagnostics. Producers build [`Diagnostic`] values; [`render`] turns them
//! into plain text. A richer renderer (ariadne or miette) can replace
//! [`render`] later without touching the producers.

use crate::source::{SourceFile, Span};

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

/// Render diagnostics for one file as plain text:
///
/// ```text
/// error: `pulse` requires a position, but `tick` has none
///   --> main.mcpp:2:5
///   |
/// 2 |     pulse()
///   |     ^^^^^^^ called here
///   note: `@e[Boss, distance <= 10]` measures from the executor position
///   help: `for p in @a at p { pulse() }`
/// ```
pub fn render(file: &SourceFile, diagnostics: &[Diagnostic]) -> String {
    let mut out = String::new();
    for diagnostic in diagnostics {
        let kind = match diagnostic.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
        };
        out.push_str(&format!("{kind}: {}\n", diagnostic.message));
        for label in &diagnostic.labels {
            let (line, col) = file.line_col(label.span.start as usize);
            let text = file.line_text(line);
            let width = line.to_string().len();
            let available = text.chars().count().saturating_sub(col - 1).max(1);
            let carets =
                ((label.span.end.saturating_sub(label.span.start)) as usize).clamp(1, available);
            out.push_str(&format!("  --> {}:{line}:{col}\n", file.name));
            out.push_str(&format!("{:>width$} |\n", ""));
            out.push_str(&format!("{line:>width$} | {text}\n"));
            out.push_str(&format!(
                "{:>width$} | {}{} {}\n",
                "",
                " ".repeat(col - 1),
                "^".repeat(carets),
                label.message
            ));
        }
        for note in &diagnostic.notes {
            out.push_str(&format!("  note: {note}\n"));
        }
        if let Some(help) = &diagnostic.help {
            out.push_str(&format!("  help: {help}\n"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_a_labelled_error() {
        let file = SourceFile::new("main.mcpp", "tick {\n    pulse()\n}\n");
        let diagnostic = Diagnostic::error("`pulse` requires a position, but `tick` has none")
            .with_label(Span::new(11, 18), "called here")
            .with_note("`@e[Boss, distance <= 10]` measures from the executor position")
            .with_help("`for p in @a at p { pulse() }`");
        let expected = "\
error: `pulse` requires a position, but `tick` has none
  --> main.mcpp:2:5
  |
2 |     pulse()
  |     ^^^^^^^ called here
  note: `@e[Boss, distance <= 10]` measures from the executor position
  help: `for p in @a at p { pulse() }`
";
        assert_eq!(render(&file, &[diagnostic]), expected);
    }

    #[test]
    fn renders_without_a_label() {
        let file = SourceFile::new("main.mcpp", "");
        let diagnostic = Diagnostic::warning("nothing to do");
        assert_eq!(render(&file, &[diagnostic]), "warning: nothing to do\n");
    }
}
