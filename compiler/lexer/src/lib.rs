use rlang_diagnostics::{Diagnostic, DiagnosticKind, Span};

#[derive(Debug, Clone, PartialEq)]
pub enum StringSegment {
    Literal(String),
    Expr {
        source: String,
        offset: usize,
        line: usize,
        column: usize,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum TokenKind {
    // Structural
    Newline,
    Indent,
    Dedent,
    Eof,

    // Literals
    Int(i64),
    Float(f64),
    Text(String),
    InterpText(Vec<StringSegment>),
    Char(char),
    Bool(bool),
    Nothing,

    // Identifiers
    Ident(String),

    // Keywords
    Say,
    Ask,
    Constant,
    Make,
    Return,
    If,
    Elif,
    Else,
    While,
    For,
    In,
    Repeat,
    Break,
    Continue,
    Class,
    Interface,
    Enum,
    TypeKw,
    Extends,
    Implements,
    SelfKw,
    SuperKw,
    Static,
    Abstract,
    Override,
    Private,
    Public,
    Try,
    Catch,
    Finally,
    Throw,
    Match,
    Case,
    Import,
    From,
    As,
    Export,
    Async,
    Await,
    Unsafe,
    FnKw,
    And,
    Or,
    Not,
    Is,

    // Operators & Punctuation
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    PlusEq,
    MinusEq,
    StarEq,
    SlashEq,
    PercentEq,
    EqEq,
    BangEq,
    Lt,
    LtEq,
    Gt,
    GtEq,
    Eq,
    Arrow,
    FatArrow,
    QuestionDot,
    QuestionQuestion,
    Question,
    Colon,
    Comma,
    Dot,
    LParen,
    RParen,
    LBracket,
    RBracket,
    LBrace,
    RBrace,
    HashBrace,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
}

impl Token {
    pub fn new(kind: TokenKind, span: Span) -> Self {
        Self { kind, span }
    }
}

pub struct LexResult {
    pub tokens: Vec<Token>,
    pub diagnostics: Vec<Diagnostic>,
}

pub fn tokenize(source: &str, file_id: usize) -> LexResult {
    tokenize_with_base(source, file_id, 0, 1, 1, true)
}

pub fn tokenize_with_base(
    source: &str,
    file_id: usize,
    base_offset: usize,
    start_line: usize,
    start_col: usize,
    emit_indentation: bool,
) -> LexResult {
    let mut lexer = Lexer {
        chars: source.char_indices().peekable(),
        source,
        file_id,
        base_offset,
        line: start_line,
        col: start_col,
        indent_stack: vec![0],
        paren_depth: 0,
        at_line_start: emit_indentation,
        emit_indentation,
        tokens: Vec::new(),
        diagnostics: Vec::new(),
        end_offset: base_offset + source.len(),
    };
    lexer.run();
    LexResult {
        tokens: lexer.tokens,
        diagnostics: lexer.diagnostics,
    }
}

struct Lexer<'a> {
    chars: std::iter::Peekable<std::str::CharIndices<'a>>,
    source: &'a str,
    file_id: usize,
    base_offset: usize,
    line: usize,
    col: usize,
    indent_stack: Vec<usize>,
    paren_depth: usize,
    at_line_start: bool,
    emit_indentation: bool,
    tokens: Vec<Token>,
    diagnostics: Vec<Diagnostic>,
    end_offset: usize,
}

impl<'a> Lexer<'a> {
    fn peek(&mut self) -> Option<(usize, char)> {
        self.chars.peek().copied()
    }

    fn advance(&mut self) -> Option<(usize, char)> {
        let next = self.chars.next();
        if let Some((_, ch)) = next {
            if ch == '\n' {
                self.line += 1;
                self.col = 1;
            } else {
                self.col += 1;
            }
        }
        next
    }

    fn make_span(&self, start_off: usize, end_off: usize, line: usize, col: usize) -> Span {
        Span::new(
            self.file_id,
            self.base_offset + start_off,
            self.base_offset + end_off,
            line,
            col,
        )
    }

    fn run(&mut self) {
        while self.peek().is_some() {
            if self.at_line_start && self.paren_depth == 0 && !self.handle_indentation() {
                continue;
            }
            // Indentation can consume multiple characters. Dispatch on the
            // first token after whitespace, never on the old space or tab.
            let Some((idx, ch)) = self.peek() else { break };

            match ch {
                ' ' | '\t' | '\r' => {
                    self.advance();
                }
                '\n' => {
                    let line = self.line;
                    let col = self.col;
                    self.advance();
                    if self.paren_depth == 0 {
                        let should_emit = self.tokens.last().is_some_and(|t| {
                            !matches!(
                                t.kind,
                                TokenKind::Newline | TokenKind::Indent | TokenKind::Dedent
                            )
                        });
                        if should_emit {
                            self.tokens.push(Token::new(
                                TokenKind::Newline,
                                self.make_span(idx, idx + 1, line, col),
                            ));
                        }
                        self.at_line_start = self.emit_indentation;
                    }
                }
                '#' => {
                    // Check for #{ set literal vs ### block comment vs # line comment
                    if self.source[idx..].starts_with("#{") {
                        let line = self.line;
                        let col = self.col;
                        self.advance();
                        self.advance();
                        self.paren_depth += 1;
                        self.tokens.push(Token::new(
                            TokenKind::HashBrace,
                            self.make_span(idx, idx + 2, line, col),
                        ));
                    } else if self.source[idx..].starts_with("###") {
                        self.skip_block_comment(idx);
                    } else {
                        while let Some((_, c)) = self.peek() {
                            if c == '\n' {
                                break;
                            }
                            self.advance();
                        }
                    }
                }
                '"' => self.lex_string(),
                '\'' => self.lex_char(),
                c if c.is_ascii_digit() => self.lex_number(),
                c if is_ident_start(c) => self.lex_ident_or_keyword(),
                _ => self.lex_operator_or_punct(),
            }
        }

        if self.emit_indentation {
            let needs_newline = self
                .tokens
                .last()
                .is_some_and(|t| !matches!(t.kind, TokenKind::Newline | TokenKind::Dedent));
            if needs_newline {
                self.tokens.push(Token::new(
                    TokenKind::Newline,
                    Span::new(
                        self.file_id,
                        self.end_offset,
                        self.end_offset,
                        self.line,
                        self.col,
                    ),
                ));
            }
            while self.indent_stack.len() > 1 {
                self.indent_stack.pop();
                self.tokens.push(Token::new(
                    TokenKind::Dedent,
                    Span::new(
                        self.file_id,
                        self.end_offset,
                        self.end_offset,
                        self.line,
                        self.col,
                    ),
                ));
            }
        }

        self.tokens.push(Token::new(
            TokenKind::Eof,
            Span::new(
                self.file_id,
                self.end_offset,
                self.end_offset,
                self.line,
                self.col,
            ),
        ));
    }

    fn handle_indentation(&mut self) -> bool {
        let start_line = self.line;
        let start_col = self.col;
        let start_idx = self.peek().map(|(i, _)| i).unwrap_or(self.source.len());
        let mut spaces = 0usize;
        let mut saw_spaces = false;
        let mut saw_tabs = false;

        while let Some((_, ch)) = self.peek() {
            match ch {
                ' ' => {
                    saw_spaces = true;
                    spaces += 1;
                    self.advance();
                }
                '\t' => {
                    saw_tabs = true;
                    spaces += 4;
                    self.advance();
                }
                '\r' => {
                    self.advance();
                }
                _ => break,
            }
        }

        // Blank line or comment-only line: ignore indentation
        if let Some((idx, ch)) = self.peek() {
            if ch == '\n' {
                self.advance();
                return false;
            }
            if ch == '#' && !self.source[idx..].starts_with("#{") {
                if self.source[idx..].starts_with("###") {
                    self.skip_block_comment(idx);
                } else {
                    while let Some((_, c)) = self.peek() {
                        if c == '\n' {
                            break;
                        }
                        self.advance();
                    }
                }
                return false;
            }
        } else {
            self.at_line_start = false;
            return false;
        }

        if saw_spaces && saw_tabs {
            let end_idx = self.peek().map(|(i, _)| i).unwrap_or(self.source.len());
            self.diagnostics.push(
                Diagnostic::error(
                    DiagnosticKind::Syntax,
                    "E1001",
                    "Mixed spaces and tabs in indentation on the same line.",
                    self.make_span(start_idx, end_idx, start_line, start_col),
                )
                .with_suggestion("Use 4 spaces per indentation level consistently."),
            );
        }

        self.at_line_start = false;
        let current = *self.indent_stack.last().unwrap_or(&0);
        let end_idx = self.peek().map(|(i, _)| i).unwrap_or(self.source.len());
        let span = self.make_span(start_idx, end_idx, start_line, start_col);

        if spaces > current {
            self.indent_stack.push(spaces);
            self.tokens.push(Token::new(TokenKind::Indent, span));
        } else if spaces < current {
            while let Some(&top) = self.indent_stack.last() {
                if top > spaces {
                    self.indent_stack.pop();
                    self.tokens.push(Token::new(TokenKind::Dedent, span));
                } else {
                    break;
                }
            }
            if *self.indent_stack.last().unwrap_or(&0) != spaces {
                self.diagnostics.push(
                    Diagnostic::error(
                        DiagnosticKind::Syntax,
                        "E1002",
                        "Inconsistent dedent: indentation does not match any outer block level.",
                        span,
                    )
                    .with_suggestion("Align this line with an outer block (multiple of 4 spaces)."),
                );
            }
        }
        true
    }

    fn skip_block_comment(&mut self, start_idx: usize) {
        let start_line = self.line;
        let start_col = self.col;
        // Consume opening ###
        self.advance();
        self.advance();
        self.advance();
        while let Some((idx, _)) = self.peek() {
            if self.source[idx..].starts_with("###") {
                self.advance();
                self.advance();
                self.advance();
                return;
            }
            self.advance();
        }
        self.diagnostics.push(
            Diagnostic::error(
                DiagnosticKind::Syntax,
                "E1003",
                "Unterminated block comment (missing closing `###`).",
                self.make_span(start_idx, self.source.len(), start_line, start_col),
            )
            .with_suggestion("Add `###` to close the block comment."),
        );
    }

    fn lex_string(&mut self) {
        let start_line = self.line;
        let start_col = self.col;
        let (start_idx, _) = self.advance().unwrap(); // opening '"'
        let mut segments: Vec<StringSegment> = Vec::new();
        let mut buf = String::new();
        let mut has_interp = false;

        while let Some((idx, ch)) = self.peek() {
            match ch {
                '"' => {
                    self.advance();
                    let end_idx = idx + 1;
                    let span = self.make_span(start_idx, end_idx, start_line, start_col);
                    if !has_interp {
                        self.tokens.push(Token::new(TokenKind::Text(buf), span));
                    } else {
                        if !buf.is_empty() {
                            segments.push(StringSegment::Literal(buf));
                        }
                        self.tokens
                            .push(Token::new(TokenKind::InterpText(segments), span));
                    }
                    return;
                }
                '\n' => {
                    self.diagnostics.push(
                        Diagnostic::error(
                            DiagnosticKind::Syntax,
                            "E1004",
                            "Unterminated text literal before end of line.",
                            self.make_span(start_idx, idx, start_line, start_col),
                        )
                        .with_suggestion("Close the string with `\"`."),
                    );
                    self.tokens.push(Token::new(
                        TokenKind::Text(buf),
                        self.make_span(start_idx, idx, start_line, start_col),
                    ));
                    return;
                }
                '\\' => {
                    self.advance();
                    if let Some((_, esc)) = self.advance() {
                        match esc {
                            'n' => buf.push('\n'),
                            'r' => buf.push('\r'),
                            't' => buf.push('\t'),
                            '\\' => buf.push('\\'),
                            '"' => buf.push('"'),
                            '{' => buf.push('{'),
                            '}' => buf.push('}'),
                            '0' => buf.push('\0'),
                            other => {
                                buf.push('\\');
                                buf.push(other);
                            }
                        }
                    }
                }
                '{' => {
                    has_interp = true;
                    if !buf.is_empty() {
                        segments.push(StringSegment::Literal(std::mem::take(&mut buf)));
                    }
                    self.advance(); // consume '{'
                    let expr_line = self.line;
                    let expr_col = self.col;
                    let expr_start = self.peek().map(|(i, _)| i).unwrap_or(self.source.len());
                    let mut depth = 1usize;
                    let mut expr_end = expr_start;
                    let mut closed = false;

                    while let Some((eidx, ech)) = self.peek() {
                        if ech == '{' {
                            depth += 1;
                            self.advance();
                        } else if ech == '}' {
                            depth -= 1;
                            if depth == 0 {
                                expr_end = eidx;
                                self.advance();
                                closed = true;
                                break;
                            }
                            self.advance();
                        } else if matches!(ech, '"' | '\'') {
                            // Braces in quoted strings and characters are literal.
                            self.advance();
                            while let Some((_, sch)) = self.peek() {
                                self.advance();
                                if sch == '\\' {
                                    self.advance();
                                } else if sch == ech || sch == '\n' {
                                    break;
                                }
                            }
                        } else if ech == '\n' {
                            break;
                        } else {
                            self.advance();
                        }
                    }

                    if !closed {
                        self.diagnostics.push(
                            Diagnostic::error(
                                DiagnosticKind::Syntax,
                                "E1005",
                                "Unterminated string interpolation `{...}`.",
                                self.make_span(idx, self.source.len(), expr_line, expr_col - 1),
                            )
                            .with_suggestion("Add a closing `}` for the interpolated expression."),
                        );
                        return;
                    }

                    let expr_src = self.source[expr_start..expr_end].to_string();
                    segments.push(StringSegment::Expr {
                        source: expr_src,
                        offset: self.base_offset + expr_start,
                        line: expr_line,
                        column: expr_col,
                    });
                }
                _ => {
                    self.advance();
                    buf.push(ch);
                }
            }
        }

        self.diagnostics.push(
            Diagnostic::error(
                DiagnosticKind::Syntax,
                "E1004",
                "Unterminated text literal at end of file.",
                self.make_span(start_idx, self.source.len(), start_line, start_col),
            )
            .with_suggestion("Close the string with `\"`."),
        );
    }

    fn lex_char(&mut self) {
        let start_line = self.line;
        let start_col = self.col;
        let (start_idx, _) = self.advance().unwrap(); // '\''
        let ch = match self.advance() {
            Some((_, '\\')) => match self.advance() {
                Some((_, 'n')) => '\n',
                Some((_, 'r')) => '\r',
                Some((_, 't')) => '\t',
                Some((_, '\\')) => '\\',
                Some((_, '\'')) => '\'',
                Some((_, '0')) => '\0',
                Some((_, c)) => c,
                None => '\0',
            },
            Some((_, c)) => c,
            None => {
                self.diagnostics.push(Diagnostic::error(
                    DiagnosticKind::Syntax,
                    "E1006",
                    "Unterminated character literal.",
                    self.make_span(start_idx, self.source.len(), start_line, start_col),
                ));
                return;
            }
        };

        match self.peek() {
            Some((end_idx, '\'')) => {
                self.advance();
                self.tokens.push(Token::new(
                    TokenKind::Char(ch),
                    self.make_span(start_idx, end_idx + 1, start_line, start_col),
                ));
            }
            _ => {
                let end_idx = self.peek().map(|(i, _)| i).unwrap_or(self.source.len());
                self.diagnostics.push(
                    Diagnostic::error(
                        DiagnosticKind::Syntax,
                        "E1006",
                        "Invalid character literal (expected closing `'`).",
                        self.make_span(start_idx, end_idx, start_line, start_col),
                    )
                    .with_suggestion("Use single quotes for a single character like `'a'`, or double quotes for text."),
                );
            }
        }
    }

    fn validate_number(&mut self, start: usize, end: usize, radix: u32, span: Span) -> bool {
        let digits = &self.source[start..end];
        let bad_separator = digits.match_indices('_').any(|(i, _)| {
            !digits[..i].ends_with(|c: char| c.is_digit(radix))
                || !digits[i + 1..].starts_with(|c: char| c.is_digit(radix))
        });
        if bad_separator || self.peek().is_some_and(|(_, c)| is_ident_continue(c)) {
            self.diagnostics.push(Diagnostic::error(
                DiagnosticKind::Syntax,
                "E1010",
                format!("Invalid base-{radix} number. Use underscores only between digits."),
                span,
            ));
            return false;
        }
        true
    }

    fn lex_number(&mut self) {
        let start_line = self.line;
        let start_col = self.col;
        let (start_idx, first) = self.peek().unwrap();
        let mut raw = String::new();
        let mut is_float = false;

        // Hex or binary prefix
        if first == '0' {
            let rest = &self.source[start_idx..];
            if rest.starts_with("0x") || rest.starts_with("0X") {
                self.advance();
                self.advance();
                while let Some((_, c)) = self.peek() {
                    if c.is_ascii_hexdigit() || c == '_' {
                        if c != '_' {
                            raw.push(c);
                        }
                        self.advance();
                    } else {
                        break;
                    }
                }
                let end_idx = self.peek().map(|(i, _)| i).unwrap_or(self.source.len());
                let span = self.make_span(start_idx, end_idx, start_line, start_col);
                if !self.validate_number(start_idx + 2, end_idx, 16, span) {
                    return;
                }
                match i64::from_str_radix(&raw, 16) {
                    Ok(v) => self.tokens.push(Token::new(TokenKind::Int(v), span)),
                    Err(_) => self.diagnostics.push(Diagnostic::error(
                        DiagnosticKind::Syntax,
                        "E1007",
                        "Invalid hexadecimal integer literal.",
                        span,
                    )),
                }
                return;
            }
            if rest.starts_with("0b") || rest.starts_with("0B") {
                self.advance();
                self.advance();
                while let Some((_, c)) = self.peek() {
                    if c == '0' || c == '1' || c == '_' {
                        if c != '_' {
                            raw.push(c);
                        }
                        self.advance();
                    } else {
                        break;
                    }
                }
                let end_idx = self.peek().map(|(i, _)| i).unwrap_or(self.source.len());
                let span = self.make_span(start_idx, end_idx, start_line, start_col);
                if !self.validate_number(start_idx + 2, end_idx, 2, span) {
                    return;
                }
                match i64::from_str_radix(&raw, 2) {
                    Ok(v) => self.tokens.push(Token::new(TokenKind::Int(v), span)),
                    Err(_) => self.diagnostics.push(Diagnostic::error(
                        DiagnosticKind::Syntax,
                        "E1007",
                        "Invalid binary integer literal.",
                        span,
                    )),
                }
                return;
            }
        }

        while let Some((_, c)) = self.peek() {
            if c.is_ascii_digit() {
                raw.push(c);
                self.advance();
            } else if c == '_' {
                self.advance();
            } else {
                break;
            }
        }

        if let Some((dot_idx, '.')) = self.peek() {
            let after_dot = self.source[dot_idx + 1..].chars().next();
            if after_dot.is_some_and(|c| c.is_ascii_digit()) {
                is_float = true;
                raw.push('.');
                self.advance();
                while let Some((_, c)) = self.peek() {
                    if c.is_ascii_digit() {
                        raw.push(c);
                        self.advance();
                    } else if c == '_' {
                        self.advance();
                    } else {
                        break;
                    }
                }
            }
        }

        let end_idx = self.peek().map(|(i, _)| i).unwrap_or(self.source.len());
        let span = self.make_span(start_idx, end_idx, start_line, start_col);

        if !self.validate_number(start_idx, end_idx, 10, span) {
            return;
        }
        if is_float {
            match raw.parse::<f64>() {
                Ok(v) if v.is_finite() => self.tokens.push(Token::new(TokenKind::Float(v), span)),
                _ => self.diagnostics.push(Diagnostic::error(
                    DiagnosticKind::Syntax,
                    "E1008",
                    "Invalid decimal literal.",
                    span,
                )),
            }
        } else {
            match raw.parse::<i64>() {
                Ok(v) => self.tokens.push(Token::new(TokenKind::Int(v), span)),
                Err(_) => self.diagnostics.push(Diagnostic::error(
                    DiagnosticKind::Syntax,
                    "E1007",
                    "Integer literal is out of 64-bit signed range.",
                    span,
                )),
            }
        }
    }

    fn lex_ident_or_keyword(&mut self) {
        let start_line = self.line;
        let start_col = self.col;
        let (start_idx, _) = self.peek().unwrap();
        let mut word = String::new();
        while let Some((_, c)) = self.peek() {
            if is_ident_continue(c) {
                word.push(c);
                self.advance();
            } else {
                break;
            }
        }
        let end_idx = self.peek().map(|(i, _)| i).unwrap_or(self.source.len());
        let span = self.make_span(start_idx, end_idx, start_line, start_col);
        let kind = match word.as_str() {
            "say" => TokenKind::Say,
            "ask" => TokenKind::Ask,
            "constant" => TokenKind::Constant,
            "make" => TokenKind::Make,
            "return" => TokenKind::Return,
            "if" => TokenKind::If,
            "elif" => TokenKind::Elif,
            "else" => TokenKind::Else,
            "while" => TokenKind::While,
            "for" => TokenKind::For,
            "in" => TokenKind::In,
            "repeat" => TokenKind::Repeat,
            "break" => TokenKind::Break,
            "continue" => TokenKind::Continue,
            "class" => TokenKind::Class,
            "interface" => TokenKind::Interface,
            "enum" => TokenKind::Enum,
            "type" => TokenKind::TypeKw,
            "extends" => TokenKind::Extends,
            "implements" => TokenKind::Implements,
            "self" => TokenKind::SelfKw,
            "super" => TokenKind::SuperKw,
            "static" => TokenKind::Static,
            "abstract" => TokenKind::Abstract,
            "override" => TokenKind::Override,
            "private" => TokenKind::Private,
            "public" => TokenKind::Public,
            "try" => TokenKind::Try,
            "catch" => TokenKind::Catch,
            "finally" => TokenKind::Finally,
            "throw" => TokenKind::Throw,
            "match" => TokenKind::Match,
            "case" => TokenKind::Case,
            "import" => TokenKind::Import,
            "from" => TokenKind::From,
            "as" => TokenKind::As,
            "export" => TokenKind::Export,
            "async" => TokenKind::Async,
            "await" => TokenKind::Await,
            "unsafe" => TokenKind::Unsafe,
            "fn" => TokenKind::FnKw,
            "true" => TokenKind::Bool(true),
            "false" => TokenKind::Bool(false),
            "nothing" => TokenKind::Nothing,
            "and" => TokenKind::And,
            "or" => TokenKind::Or,
            "not" => TokenKind::Not,
            "is" => TokenKind::Is,
            _ => TokenKind::Ident(word),
        };
        self.tokens.push(Token::new(kind, span));
    }

    fn lex_operator_or_punct(&mut self) {
        let start_line = self.line;
        let start_col = self.col;
        let (start_idx, ch) = self.advance().unwrap();
        let next = self.peek().map(|(_, c)| c);

        let kind = match (ch, next) {
            ('+', Some('=')) => {
                self.advance();
                TokenKind::PlusEq
            }
            ('+', _) => TokenKind::Plus,
            ('-', Some('=')) => {
                self.advance();
                TokenKind::MinusEq
            }
            ('-', Some('>')) => {
                self.advance();
                TokenKind::Arrow
            }
            ('-', _) => TokenKind::Minus,
            ('*', Some('=')) => {
                self.advance();
                TokenKind::StarEq
            }
            ('*', _) => TokenKind::Star,
            ('/', Some('=')) => {
                self.advance();
                TokenKind::SlashEq
            }
            ('/', _) => TokenKind::Slash,
            ('%', Some('=')) => {
                self.advance();
                TokenKind::PercentEq
            }
            ('%', _) => TokenKind::Percent,
            ('=', Some('=')) => {
                self.advance();
                TokenKind::EqEq
            }
            ('=', Some('>')) => {
                self.advance();
                TokenKind::FatArrow
            }
            ('=', _) => TokenKind::Eq,
            ('!', Some('=')) => {
                self.advance();
                TokenKind::BangEq
            }
            ('<', Some('=')) => {
                self.advance();
                TokenKind::LtEq
            }
            ('<', _) => TokenKind::Lt,
            ('>', Some('=')) => {
                self.advance();
                TokenKind::GtEq
            }
            ('>', _) => TokenKind::Gt,
            ('?', Some('.')) => {
                self.advance();
                TokenKind::QuestionDot
            }
            ('?', Some('?')) => {
                self.advance();
                TokenKind::QuestionQuestion
            }
            ('?', _) => TokenKind::Question,
            (':', _) => TokenKind::Colon,
            (',', _) => TokenKind::Comma,
            ('.', _) => TokenKind::Dot,
            ('(', _) => {
                self.paren_depth += 1;
                TokenKind::LParen
            }
            (')', _) => {
                self.paren_depth = self.paren_depth.saturating_sub(1);
                TokenKind::RParen
            }
            ('[', _) => {
                self.paren_depth += 1;
                TokenKind::LBracket
            }
            (']', _) => {
                self.paren_depth = self.paren_depth.saturating_sub(1);
                TokenKind::RBracket
            }
            ('{', _) => {
                self.paren_depth += 1;
                TokenKind::LBrace
            }
            ('}', _) => {
                self.paren_depth = self.paren_depth.saturating_sub(1);
                TokenKind::RBrace
            }
            _ => {
                let end_idx = self.peek().map(|(i, _)| i).unwrap_or(self.source.len());
                self.diagnostics.push(Diagnostic::error(
                    DiagnosticKind::Syntax,
                    "E1009",
                    format!("Unexpected character `{}`.", ch),
                    self.make_span(start_idx, end_idx, start_line, start_col),
                ));
                return;
            }
        };

        let end_idx = self.peek().map(|(i, _)| i).unwrap_or(self.source.len());
        self.tokens.push(Token::new(
            kind,
            self.make_span(start_idx, end_idx, start_line, start_col),
        ));
    }
}

fn is_ident_start(c: char) -> bool {
    c == '_' || unicode_ident::is_xid_start(c)
}

fn is_ident_continue(c: char) -> bool {
    unicode_ident::is_xid_continue(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lexes_indentation_and_keywords() {
        let src = "if age >= 18:\n    say \"Adult\"\nelse:\n    say \"Child\"\n";
        let res = tokenize(src, 0);
        assert!(res.diagnostics.is_empty());
        let kinds: Vec<_> = res.tokens.into_iter().map(|t| t.kind).collect();
        assert!(kinds.contains(&TokenKind::If));
        assert!(kinds.contains(&TokenKind::Indent));
        assert!(kinds.contains(&TokenKind::Dedent));
        assert!(kinds.contains(&TokenKind::Say));
    }

    #[test]
    fn lexes_string_interpolation() {
        let src = "say \"Hello, {name}! Age: {age + 1}\"\n";
        let res = tokenize(src, 0);
        assert!(res.diagnostics.is_empty());
        assert!(
            res.tokens
                .iter()
                .any(|t| matches!(t.kind, TokenKind::InterpText(_)))
        );
    }

    #[test]
    fn reports_mixed_indentation() {
        let src = "if true:\n \t  say 1\n";
        let res = tokenize(src, 0);
        assert!(!res.diagnostics.is_empty());
    }

    #[test]
    fn ignores_newlines_inside_maps_and_lists() {
        let src = "student = {\n    \"name\": \"Rizz\",\n    \"age\": 22\n}\n";
        let res = tokenize(src, 0);
        assert!(res.diagnostics.is_empty());
        assert!(!res.tokens.iter().any(|t| t.kind == TokenKind::Indent));
    }

    #[test]
    fn keeps_first_token_after_indent_and_dedent() {
        let src = "if true:\r\n    if true:\r\n        say 12\r\n    say 3\r\nsay 4";
        let result = tokenize(src, 0);
        assert!(result.diagnostics.is_empty());
        let positions: Vec<_> = result
            .tokens
            .iter()
            .filter(|t| t.kind == TokenKind::Say)
            .map(|t| (t.span.line, t.span.column))
            .collect();
        assert_eq!(positions, [(3, 9), (4, 5), (5, 1)]);
    }

    #[test]
    fn unicode_identifiers_have_byte_spans_and_scalar_columns() {
        let source = "नाम = café + α";
        let result = tokenize(source, 2);
        assert!(result.diagnostics.is_empty());
        let token = &result.tokens[4];
        assert_eq!(token.kind, TokenKind::Ident("α".into()));
        assert_eq!(&source[token.span.start..token.span.end], "α");
        assert_eq!(token.span.column, source.chars().count());
    }

    #[test]
    fn validates_numeric_separators_and_suffixes() {
        for n in ["2_", "0x_F", "0b102", "2__4", "1_.5", "10abc"] {
            assert!(!tokenize(n, 0).diagnostics.is_empty(), "{n}");
        }
        for n in ["0xF_F", "0b10_01", "1_000.0_1"] {
            assert!(tokenize(n, 0).diagnostics.is_empty(), "{n}");
        }
    }
}
