use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub struct Span {
    pub file_id: usize,
    pub start: usize,
    pub end: usize,
    pub line: usize,
    pub column: usize,
}

impl Span {
    pub fn new(file_id: usize, start: usize, end: usize, line: usize, column: usize) -> Self {
        Self {
            file_id,
            start,
            end,
            line,
            column,
        }
    }

    pub fn merge(self, other: Span) -> Span {
        let (line, column) = if self.start <= other.start {
            (self.line, self.column)
        } else {
            (other.line, other.column)
        };
        Span {
            file_id: self.file_id,
            start: self.start.min(other.start),
            end: self.end.max(other.end),
            line,
            column,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Severity {
    Error,
    Warning,
    Note,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DiagnosticKind {
    Syntax,
    Type,
    Semantic,
    Runtime,
    Linker,
    Package,
}

impl DiagnosticKind {
    pub fn label(self) -> &'static str {
        match self {
            DiagnosticKind::Syntax => "Syntax",
            DiagnosticKind::Type => "Type",
            DiagnosticKind::Semantic => "Semantic",
            DiagnosticKind::Runtime => "Runtime",
            DiagnosticKind::Linker => "Linker",
            DiagnosticKind::Package => "Package",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    pub kind: DiagnosticKind,
    pub severity: Severity,
    pub code: String,
    pub message: String,
    pub span: Span,
    pub suggestion: Option<String>,
    pub note: Option<String>,
}

impl Diagnostic {
    pub fn error(
        kind: DiagnosticKind,
        code: impl Into<String>,
        message: impl Into<String>,
        span: Span,
    ) -> Self {
        Self {
            kind,
            severity: Severity::Error,
            code: code.into(),
            message: message.into(),
            span,
            suggestion: None,
            note: None,
        }
    }

    pub fn warning(
        kind: DiagnosticKind,
        code: impl Into<String>,
        message: impl Into<String>,
        span: Span,
    ) -> Self {
        Self {
            kind,
            severity: Severity::Warning,
            code: code.into(),
            message: message.into(),
            span,
            suggestion: None,
            note: None,
        }
    }

    pub fn with_suggestion(mut self, suggestion: impl Into<String>) -> Self {
        self.suggestion = Some(suggestion.into());
        self
    }

    pub fn with_note(mut self, note: impl Into<String>) -> Self {
        self.note = Some(note.into());
        self
    }
}

#[derive(Debug, Clone, Default)]
pub struct SourceFile {
    pub id: usize,
    pub name: String,
    pub source: String,
}

impl SourceFile {
    pub fn new(id: usize, name: impl Into<String>, source: impl Into<String>) -> Self {
        Self {
            id,
            name: name.into(),
            source: source.into(),
        }
    }

    pub fn line_text(&self, line_1_based: usize) -> Option<&str> {
        if line_1_based == 0 {
            return None;
        }
        self.source.split('\n').nth(line_1_based - 1)
            .map(|line| line.strip_suffix('\r').unwrap_or(line))
    }
}

#[derive(Debug, Clone, Default)]
pub struct DiagnosticEngine {
    pub files: Vec<SourceFile>,
    pub diagnostics: Vec<Diagnostic>,
}

impl DiagnosticEngine {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_file(&mut self, name: impl Into<String>, source: impl Into<String>) -> usize {
        let id = self.files.len();
        self.files.push(SourceFile::new(id, name, source));
        id
    }

    pub fn push(&mut self, diag: Diagnostic) {
        self.diagnostics.push(diag);
    }

    pub fn extend(&mut self, diags: impl IntoIterator<Item = Diagnostic>) {
        self.diagnostics.extend(diags);
    }

    pub fn has_errors(&self) -> bool {
        self.diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error)
    }

    pub fn error_count(&self) -> usize {
        self.diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .count()
    }

    pub fn format_diagnostic(&self, d: &Diagnostic) -> String {
        let mut out = String::new();
        let sev = match d.severity {
            Severity::Error => "Error",
            Severity::Warning => "Warning",
            Severity::Note => "Note",
        };
        out.push_str(&format!(
            "RLang {} {} [{}]\n\n",
            d.kind.label(),
            sev,
            d.code
        ));
        out.push_str(&format!("{}\n\n", d.message));

        let file = self.files.get(d.span.file_id);
        let file_name = file.map(|f| f.name.as_str()).unwrap_or("<unknown>");
        out.push_str(&format!(
            "Location: {}:{}:{}\n",
            file_name,
            d.span.line.max(1),
            d.span.column.max(1)
        ));

        if let Some(f) = file {
            if let Some(line_str) = f.line_text(d.span.line) {
                let line_num = d.span.line.to_string();
                let pad = " ".repeat(line_num.len());
                out.push_str(&format!("  {} |\n", pad));
                out.push_str(&format!("  {} | {}\n", line_num, line_str));
                // Lexer offsets are UTF-8 bytes; columns count scalar values.
                // Preserve literal tabs so both rows share the same tab stops.
                let prefix: String = line_str
                    .chars()
                    .take(d.span.column.saturating_sub(1))
                    .map(|c| if c == '\t' { c } else { ' ' })
                    .collect();
                let caret_len = f
                    .source
                    .get(d.span.start..d.span.end)
                    .and_then(|s| s.lines().next())
                    .map_or(1, |line| line.chars().count().max(1));
                out.push_str(&format!(
                    "  {} | {}{}\n",
                    pad,
                    prefix,
                    "^".repeat(caret_len)
                ));
            }
        }

        if let Some(ref sug) = d.suggestion {
            out.push_str("\nSuggested correction:\n\n");
            for line in sug.lines() {
                out.push_str(&format!("    {}\n", line));
            }
        }

        if let Some(ref note) = d.note {
            out.push_str(&format!("\nNote: {}\n", note));
        }

        // Preserve layout while neutralising terminal escapes and bidi overrides.
        if out.chars().any(unsafe_display) {
            return out.chars().map(|c| if unsafe_display(c) { '�' } else { c }).collect();
        }
        out
    }

    pub fn render_all(&self) -> String {
        self.diagnostics
            .iter()
            .map(|d| self.format_diagnostic(d))
            .collect::<Vec<_>>()
            .join("\n---\n\n")
    }
}

fn unsafe_display(c: char) -> bool {
    (c.is_control() && !matches!(c, '\n' | '\t'))
        || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

impl fmt::Display for DiagnosticEngine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.render_all())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_final_line_and_terminal_controls() {
        let mut engine = DiagnosticEngine::new();
        let id = engine.add_file("demo.rl", "ok\r\n");
        assert_eq!(engine.files[id].line_text(1), Some("ok"));
        assert_eq!(engine.files[id].line_text(2), Some(""));
        let error = Diagnostic::error(DiagnosticKind::Syntax, "E", "\x1b[2J\u{202e}", Span::new(id, 4, 4, 2, 1));
        let rendered = engine.format_diagnostic(&error);
        assert!(rendered.contains("�[2J�"));
        assert!(rendered.contains("| ^"));
    }

    #[test]
    fn formats_beginner_friendly_type_error() {
        let mut eng = DiagnosticEngine::new();
        let fid = eng.add_file("main.rl", "age = 20\nsay age + \"years\"\n");
        eng.push(
            Diagnostic::error(
                DiagnosticKind::Type,
                "E2001",
                "You cannot add a number and text directly.",
                Span::new(fid, 13, 26, 2, 5),
            )
            .with_suggestion("say text(age) + \" years\""),
        );
        let rendered = eng.render_all();
        assert!(rendered.contains("RLang Type Error"));
        assert!(rendered.contains("You cannot add a number and text directly."));
        assert!(rendered.contains("Location: main.rl:2:5"));
        assert!(rendered.contains("Suggested correction:"));
        assert!(rendered.contains("say text(age) + \" years\""));
    }

    #[test]
    fn unicode_and_multiline_spans_highlight_only_the_first_line() {
        let mut eng = DiagnosticEngine::new();
        let id = eng.add_file("demo.rl", "\tπ = café\r\nnext");
        let diagnostic = Diagnostic::error(
            DiagnosticKind::Type,
            "E2004",
            "Invalid value",
            Span::new(id, 6, 17, 1, 6),
        );
        assert!(
            eng.format_diagnostic(&diagnostic)
                .ends_with("| \t    ^^^^\n")
        );
    }
}
