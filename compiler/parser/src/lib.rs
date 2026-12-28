use rlang_ast::*;
use rlang_diagnostics::{Diagnostic, DiagnosticKind, Span};
use rlang_lexer::{StringSegment, Token, TokenKind, tokenize, tokenize_with_base};

pub struct ParseResult {
    pub program: Program,
    pub diagnostics: Vec<Diagnostic>,
}

pub fn parse(source: &str, file_id: usize) -> ParseResult {
    let lex = tokenize(source, file_id);
    let mut parser = Parser {
        tokens: lex.tokens,
        pos: 0,
        file_id,
        diagnostics: lex.diagnostics,
    };
    let program = parser.parse_program();
    ParseResult {
        program,
        diagnostics: parser.diagnostics,
    }
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    file_id: usize,
    diagnostics: Vec<Diagnostic>,
}

impl Parser {
    fn peek(&self) -> &Token {
        self.tokens
            .get(self.pos)
            .unwrap_or_else(|| self.tokens.last().unwrap())
    }

    fn peek_n(&self, n: usize) -> &Token {
        self.tokens
            .get(self.pos + n)
            .unwrap_or_else(|| self.tokens.last().unwrap())
    }

    fn at_eof(&self) -> bool {
        matches!(self.peek().kind, TokenKind::Eof)
    }

    fn advance(&mut self) -> Token {
        let tok = self.peek().clone();
        if self.pos + 1 < self.tokens.len() {
            self.pos += 1;
        }
        tok
    }

    fn skip_newlines(&mut self) {
        while matches!(self.peek().kind, TokenKind::Newline) {
            self.advance();
        }
    }

    fn expect_newline_or_eof(&mut self) {
        if matches!(
            self.peek().kind,
            TokenKind::Newline | TokenKind::Eof | TokenKind::Dedent
        ) {
            if matches!(self.peek().kind, TokenKind::Newline) {
                self.advance();
            }
        } else {
            let span = self.peek().span;
            self.diagnostics.push(
                Diagnostic::error(
                    DiagnosticKind::Syntax,
                    "E1101",
                    format!("Expected end of line, found {:?}.", self.peek().kind),
                    span,
                )
                .with_suggestion("Put each statement on its own line."),
            );
            self.synchronize_line();
        }
    }

    fn expect(&mut self, expected: TokenKind, msg: &str) -> Option<Token> {
        if self.peek().kind == expected {
            Some(self.advance())
        } else {
            let span = self.peek().span;
            self.diagnostics.push(Diagnostic::error(
                DiagnosticKind::Syntax,
                "E1102",
                msg,
                span,
            ));
            None
        }
    }

    fn expect_ident(&mut self, msg: &str) -> Option<(String, Span)> {
        match &self.peek().kind {
            TokenKind::Ident(name) => {
                let name = name.clone();
                let tok = self.advance();
                Some((name, tok.span))
            }
            _ => {
                let span = self.peek().span;
                self.diagnostics.push(Diagnostic::error(
                    DiagnosticKind::Syntax,
                    "E1103",
                    msg,
                    span,
                ));
                None
            }
        }
    }

    fn synchronize_line(&mut self) {
        while !matches!(
            self.peek().kind,
            TokenKind::Newline | TokenKind::Dedent | TokenKind::Eof
        ) {
            self.advance();
        }
        if matches!(self.peek().kind, TokenKind::Newline) {
            self.advance();
        }
    }

    fn parse_program(&mut self) -> Program {
        let start_span = self.peek().span;
        let mut items = Vec::new();
        self.skip_newlines();
        while !self.at_eof() {
            if matches!(self.peek().kind, TokenKind::Dedent) {
                self.advance();
                self.skip_newlines();
                continue;
            }
            if let Some(item) = self.parse_top_item() {
                items.push(item);
            } else {
                self.synchronize_line();
            }
            self.skip_newlines();
        }
        let end_span = self.peek().span;
        Program {
            items,
            span: start_span.merge(end_span),
        }
    }

    fn parse_top_item(&mut self) -> Option<Item> {
        match &self.peek().kind {
            TokenKind::Import | TokenKind::From => self.parse_import().map(Item::Import),
            TokenKind::Constant => self.parse_constant().map(Item::Constant),
            TokenKind::TypeKw => self.parse_type_alias().map(Item::TypeAlias),
            TokenKind::Abstract | TokenKind::Class => self.parse_class().map(Item::Class),
            TokenKind::Interface => self.parse_interface().map(Item::Interface),
            TokenKind::Enum => self.parse_enum().map(Item::Enum),
            TokenKind::Export
            | TokenKind::Async
            | TokenKind::Static
            | TokenKind::Override
            | TokenKind::Private
            | TokenKind::Public
            | TokenKind::Make => self.parse_fn_decl().map(Item::Function),
            _ => self.parse_stmt().map(Item::Stmt),
        }
    }

    fn parse_import(&mut self) -> Option<ImportDecl> {
        let start = self.peek().span;
        if matches!(self.peek().kind, TokenKind::Import) {
            self.advance();
            let mut path = Vec::new();
            let (first, mut end) = self.expect_ident("Expected module name after `import`.")?;
            path.push(first);
            while matches!(self.peek().kind, TokenKind::Dot) {
                self.advance();
                let (seg, s) = self.expect_ident("Expected module segment after `.`.")?;
                end = s;
                path.push(seg);
            }
            let alias = if matches!(self.peek().kind, TokenKind::As) {
                self.advance();
                let (a, s) = self.expect_ident("Expected alias after `as`.")?;
                end = s;
                Some(a)
            } else {
                None
            };
            self.expect_newline_or_eof();
            Some(ImportDecl::Module {
                path,
                alias,
                span: start.merge(end),
            })
        } else {
            self.advance(); // from
            let mut path = Vec::new();
            let (first, _) = self.expect_ident("Expected module name after `from`.")?;
            path.push(first);
            while matches!(self.peek().kind, TokenKind::Dot) {
                self.advance();
                let (seg, _) = self.expect_ident("Expected module segment after `.`.")?;
                path.push(seg);
            }
            self.expect(
                TokenKind::Import,
                "Expected `import` in `from ... import ...`.",
            )?;
            let mut names = Vec::new();
            let (n, mut end) = self.expect_ident("Expected imported symbol name.")?;
            names.push(n);
            while matches!(self.peek().kind, TokenKind::Comma) {
                self.advance();
                let (n, s) = self.expect_ident("Expected symbol name after `,`.")?;
                end = s;
                names.push(n);
            }
            self.expect_newline_or_eof();
            Some(ImportDecl::From {
                path,
                names,
                span: start.merge(end),
            })
        }
    }

    fn parse_constant(&mut self) -> Option<ConstantDecl> {
        let start = self.advance().span; // constant
        let (name, _) = self.expect_ident("Expected constant name after `constant`.")?;
        let ty = if matches!(self.peek().kind, TokenKind::Colon) {
            self.advance();
            Some(self.parse_type_expr()?)
        } else {
            None
        };
        self.expect(TokenKind::Eq, "Expected `=` in constant declaration.")?;
        let value = self.parse_expr()?;
        let span = start.merge(value.span);
        self.expect_newline_or_eof();
        Some(ConstantDecl {
            name,
            ty,
            value,
            span,
        })
    }

    fn parse_type_alias(&mut self) -> Option<TypeAliasDecl> {
        let start = self.advance().span; // type
        let (name, _) = self.expect_ident("Expected type alias name.")?;
        let type_params = self.parse_optional_type_params();
        self.expect(TokenKind::Eq, "Expected `=` in type alias.")?;
        let target = self.parse_type_expr()?;
        let span = start.merge(target.span);
        self.expect_newline_or_eof();
        Some(TypeAliasDecl {
            name,
            type_params,
            target,
            span,
        })
    }

    fn parse_optional_type_params(&mut self) -> Vec<String> {
        let mut params = Vec::new();
        if matches!(self.peek().kind, TokenKind::Lt) {
            self.advance();
            while !matches!(self.peek().kind, TokenKind::Gt | TokenKind::Eof) {
                if let Some((name, _)) = self.expect_ident("Expected generic type parameter name.")
                {
                    params.push(name);
                } else {
                    break;
                }
                if matches!(self.peek().kind, TokenKind::Comma) {
                    self.advance();
                } else {
                    break;
                }
            }
            self.expect(TokenKind::Gt, "Expected `>` to close generic parameters.");
        }
        params
    }

    fn parse_fn_decl(&mut self) -> Option<FnDecl> {
        let start = self.peek().span;
        let mut is_exported = false;
        let mut is_async = false;
        let mut is_static = false;
        let mut is_override = false;
        let mut visibility = Visibility::Public;

        loop {
            match self.peek().kind {
                TokenKind::Export => {
                    is_exported = true;
                    self.advance();
                }
                TokenKind::Async => {
                    is_async = true;
                    self.advance();
                }
                TokenKind::Static => {
                    is_static = true;
                    self.advance();
                }
                TokenKind::Override => {
                    is_override = true;
                    self.advance();
                }
                TokenKind::Private => {
                    visibility = Visibility::Private;
                    self.advance();
                }
                TokenKind::Public => {
                    visibility = Visibility::Public;
                    self.advance();
                }
                _ => break,
            }
        }

        self.expect(TokenKind::Make, "Expected `make` to declare a function.")?;
        let (name, _) = self.expect_ident("Expected function name after `make`.")?;
        let type_params = self.parse_optional_type_params();
        self.expect(TokenKind::LParen, "Expected `(` after function name.")?;
        let params = self.parse_param_list();
        self.expect(TokenKind::RParen, "Expected `)` after parameter list.")?;

        let return_type = if matches!(self.peek().kind, TokenKind::Arrow) {
            self.advance();
            Some(self.parse_type_expr()?)
        } else {
            None
        };

        let (body, end_span) = self.parse_block()?;
        Some(FnDecl {
            name,
            type_params,
            params,
            return_type,
            body,
            is_async,
            is_static,
            is_override,
            is_exported,
            visibility,
            span: start.merge(end_span),
        })
    }

    fn parse_param_list(&mut self) -> Vec<Param> {
        let mut params = Vec::new();
        while !matches!(self.peek().kind, TokenKind::RParen | TokenKind::Eof) {
            let Some((name, pstart)) = self.expect_ident("Expected parameter name.") else {
                break;
            };
            let mut pend = pstart;
            let ty = if matches!(self.peek().kind, TokenKind::Colon) {
                self.advance();
                if let Some(t) = self.parse_type_expr() {
                    pend = t.span;
                    Some(t)
                } else {
                    None
                }
            } else {
                None
            };
            let default = if matches!(self.peek().kind, TokenKind::Eq) {
                self.advance();
                if let Some(e) = self.parse_expr() {
                    pend = e.span;
                    Some(e)
                } else {
                    None
                }
            } else {
                None
            };
            params.push(Param {
                name,
                ty,
                default,
                span: pstart.merge(pend),
            });
            if matches!(self.peek().kind, TokenKind::Comma) {
                self.advance();
            } else {
                break;
            }
        }
        params
    }

    fn parse_class(&mut self) -> Option<ClassDecl> {
        let start = self.peek().span;
        let is_abstract = if matches!(self.peek().kind, TokenKind::Abstract) {
            self.advance();
            true
        } else {
            false
        };
        self.expect(TokenKind::Class, "Expected `class`.")?;
        let (name, _) = self.expect_ident("Expected class name.")?;
        let type_params = self.parse_optional_type_params();
        let base = if matches!(self.peek().kind, TokenKind::Extends) {
            self.advance();
            Some(self.parse_type_expr()?)
        } else {
            None
        };
        let mut interfaces = Vec::new();
        if matches!(self.peek().kind, TokenKind::Implements) {
            self.advance();
            loop {
                interfaces.push(self.parse_type_expr()?);
                if matches!(self.peek().kind, TokenKind::Comma) {
                    self.advance();
                } else {
                    break;
                }
            }
        }

        self.expect(TokenKind::Colon, "Expected `:` after class header.")?;
        self.expect(TokenKind::Newline, "Expected newline after class header.")?;
        self.skip_newlines();
        self.expect(TokenKind::Indent, "Expected indented class body.")?;

        let mut fields = Vec::new();
        let mut methods = Vec::new();
        let mut end_span = start;
        while !matches!(self.peek().kind, TokenKind::Dedent | TokenKind::Eof) {
            self.skip_newlines();
            if matches!(self.peek().kind, TokenKind::Dedent | TokenKind::Eof) {
                break;
            }
            if matches!(
                self.peek().kind,
                TokenKind::Make
                    | TokenKind::Async
                    | TokenKind::Static
                    | TokenKind::Override
                    | TokenKind::Export
            ) || (matches!(self.peek().kind, TokenKind::Private | TokenKind::Public)
                && matches!(
                    self.peek_n(1).kind,
                    TokenKind::Make | TokenKind::Async | TokenKind::Static | TokenKind::Override
                ))
            {
                if let Some(m) = self.parse_fn_decl() {
                    end_span = m.span;
                    methods.push(m);
                } else {
                    self.synchronize_line();
                }
            } else {
                let fstart = self.peek().span;
                let visibility = match self.peek().kind {
                    TokenKind::Private => {
                        self.advance();
                        Visibility::Private
                    }
                    TokenKind::Public => {
                        self.advance();
                        Visibility::Public
                    }
                    _ => Visibility::Public,
                };
                if let Some((fname, fspan)) =
                    self.expect_ident("Expected field or method inside class.")
                {
                    let mut fend = fspan;
                    let ty = if matches!(self.peek().kind, TokenKind::Colon) {
                        self.advance();
                        let t = self.parse_type_expr()?;
                        fend = t.span;
                        Some(t)
                    } else {
                        None
                    };
                    let default = if matches!(self.peek().kind, TokenKind::Eq) {
                        self.advance();
                        let e = self.parse_expr()?;
                        fend = e.span;
                        Some(e)
                    } else {
                        None
                    };
                    self.expect_newline_or_eof();
                    end_span = fstart.merge(fend);
                    fields.push(FieldDecl {
                        name: fname,
                        ty,
                        default,
                        visibility,
                        span: end_span,
                    });
                } else {
                    self.synchronize_line();
                }
            }
            self.skip_newlines();
        }
        if matches!(self.peek().kind, TokenKind::Dedent) {
            end_span = self.advance().span;
        }
        Some(ClassDecl {
            name,
            type_params,
            base,
            interfaces,
            is_abstract,
            fields,
            methods,
            span: start.merge(end_span),
        })
    }

    fn parse_interface(&mut self) -> Option<InterfaceDecl> {
        let start = self.advance().span; // interface
        let (name, _) = self.expect_ident("Expected interface name.")?;
        let type_params = self.parse_optional_type_params();
        self.expect(TokenKind::Colon, "Expected `:` after interface header.")?;
        self.expect(
            TokenKind::Newline,
            "Expected newline after interface header.",
        )?;
        self.skip_newlines();
        self.expect(TokenKind::Indent, "Expected indented interface body.")?;

        let mut methods = Vec::new();
        let mut end_span = start;
        while !matches!(self.peek().kind, TokenKind::Dedent | TokenKind::Eof) {
            self.skip_newlines();
            if matches!(self.peek().kind, TokenKind::Dedent | TokenKind::Eof) {
                break;
            }
            let mstart = self.peek().span;
            let is_async = if matches!(self.peek().kind, TokenKind::Async) {
                self.advance();
                true
            } else {
                false
            };
            self.expect(
                TokenKind::Make,
                "Expected `make` in interface method signature.",
            )?;
            let (mname, _) = self.expect_ident("Expected method name.")?;
            self.expect(TokenKind::LParen, "Expected `(`.")?;
            let params = self.parse_param_list();
            let rpar = self.expect(TokenKind::RParen, "Expected `)`.");
            let mut mend = rpar.map(|t| t.span).unwrap_or(mstart);
            let return_type = if matches!(self.peek().kind, TokenKind::Arrow) {
                self.advance();
                let t = self.parse_type_expr()?;
                mend = t.span;
                Some(t)
            } else {
                None
            };
            self.expect_newline_or_eof();
            end_span = mstart.merge(mend);
            methods.push(InterfaceMethodSig {
                name: mname,
                params,
                return_type,
                is_async,
                span: end_span,
            });
            self.skip_newlines();
        }
        if matches!(self.peek().kind, TokenKind::Dedent) {
            end_span = self.advance().span;
        }
        Some(InterfaceDecl {
            name,
            type_params,
            methods,
            span: start.merge(end_span),
        })
    }

    fn parse_enum(&mut self) -> Option<EnumDecl> {
        let start = self.advance().span; // enum
        let (name, _) = self.expect_ident("Expected enum name.")?;
        let type_params = self.parse_optional_type_params();
        self.expect(TokenKind::Colon, "Expected `:` after enum header.")?;
        self.expect(TokenKind::Newline, "Expected newline after enum header.")?;
        self.skip_newlines();
        self.expect(TokenKind::Indent, "Expected indented enum body.")?;

        let mut variants = Vec::new();
        let mut end_span = start;
        while !matches!(self.peek().kind, TokenKind::Dedent | TokenKind::Eof) {
            self.skip_newlines();
            if matches!(self.peek().kind, TokenKind::Dedent | TokenKind::Eof) {
                break;
            }
            let (vname, vstart) = self.expect_ident("Expected enum variant name.")?;
            let mut vend = vstart;
            let mut fields = Vec::new();
            if matches!(self.peek().kind, TokenKind::LParen) {
                self.advance();
                while !matches!(self.peek().kind, TokenKind::RParen | TokenKind::Eof) {
                    fields.push(self.parse_type_expr()?);
                    if matches!(self.peek().kind, TokenKind::Comma) {
                        self.advance();
                    } else {
                        break;
                    }
                }
                if let Some(t) = self.expect(TokenKind::RParen, "Expected `)`.") {
                    vend = t.span;
                }
            }
            self.expect_newline_or_eof();
            end_span = vstart.merge(vend);
            variants.push(EnumVariant {
                name: vname,
                fields,
                span: end_span,
            });
            self.skip_newlines();
        }
        if matches!(self.peek().kind, TokenKind::Dedent) {
            end_span = self.advance().span;
        }
        Some(EnumDecl {
            name,
            type_params,
            variants,
            span: start.merge(end_span),
        })
    }

    fn parse_block(&mut self) -> Option<(Vec<Stmt>, Span)> {
        let colon = self.expect(TokenKind::Colon, "Expected `:` before indented block.")?;
        self.expect(TokenKind::Newline, "Expected newline after `:`.")?;
        self.skip_newlines();
        self.expect(TokenKind::Indent, "Expected indented block.")?;
        let mut stmts = Vec::new();
        let mut end_span = colon.span;
        while !matches!(self.peek().kind, TokenKind::Dedent | TokenKind::Eof) {
            self.skip_newlines();
            if matches!(self.peek().kind, TokenKind::Dedent | TokenKind::Eof) {
                break;
            }
            if let Some(s) = self.parse_stmt() {
                end_span = s.span;
                stmts.push(s);
            } else {
                self.synchronize_line();
            }
            self.skip_newlines();
        }
        if matches!(self.peek().kind, TokenKind::Dedent) {
            end_span = self.advance().span;
        }
        Some((stmts, end_span))
    }

    fn parse_stmt(&mut self) -> Option<Stmt> {
        let start = self.peek().span;
        match &self.peek().kind {
            TokenKind::Say => {
                self.advance();
                let expr = self.parse_expr()?;
                let span = start.merge(expr.span);
                self.expect_newline_or_eof();
                Some(Stmt {
                    kind: StmtKind::Say(expr),
                    span,
                })
            }
            TokenKind::Constant => {
                let c = self.parse_constant()?;
                let span = c.span;
                Some(Stmt {
                    kind: StmtKind::Constant(c),
                    span,
                })
            }
            TokenKind::If => self.parse_if_stmt(),
            TokenKind::While => {
                self.advance();
                let cond = self.parse_expr()?;
                let (body, end_span) = self.parse_block()?;
                Some(Stmt {
                    kind: StmtKind::While { cond, body },
                    span: start.merge(end_span),
                })
            }
            TokenKind::Repeat => {
                self.advance();
                let count = self.parse_expr()?;
                let (body, end_span) = self.parse_block()?;
                Some(Stmt {
                    kind: StmtKind::Repeat { count, body },
                    span: start.merge(end_span),
                })
            }
            TokenKind::For => {
                self.advance();
                let (var, _) = self.expect_ident("Expected loop variable after `for`.")?;
                self.expect(TokenKind::In, "Expected `in` after loop variable.")?;
                let iter = self.parse_expr()?;
                let (body, end_span) = self.parse_block()?;
                Some(Stmt {
                    kind: StmtKind::For { var, iter, body },
                    span: start.merge(end_span),
                })
            }
            TokenKind::Match => self.parse_match_stmt(),
            TokenKind::Try => self.parse_try_stmt(),
            TokenKind::Return => {
                self.advance();
                let value = if matches!(
                    self.peek().kind,
                    TokenKind::Newline | TokenKind::Dedent | TokenKind::Eof
                ) {
                    None
                } else {
                    Some(self.parse_expr()?)
                };
                let end = value.as_ref().map(|e| e.span).unwrap_or(start);
                self.expect_newline_or_eof();
                Some(Stmt {
                    kind: StmtKind::Return(value),
                    span: start.merge(end),
                })
            }
            TokenKind::Throw => {
                self.advance();
                let value = self.parse_expr()?;
                let span = start.merge(value.span);
                self.expect_newline_or_eof();
                Some(Stmt {
                    kind: StmtKind::Throw(value),
                    span,
                })
            }
            TokenKind::Break => {
                self.advance();
                self.expect_newline_or_eof();
                Some(Stmt {
                    kind: StmtKind::Break,
                    span: start,
                })
            }
            TokenKind::Continue => {
                self.advance();
                self.expect_newline_or_eof();
                Some(Stmt {
                    kind: StmtKind::Continue,
                    span: start,
                })
            }
            TokenKind::Unsafe => {
                self.advance();
                let (body, end_span) = self.parse_block()?;
                Some(Stmt {
                    kind: StmtKind::Unsafe(body),
                    span: start.merge(end_span),
                })
            }
            TokenKind::Make | TokenKind::Async => {
                let f = self.parse_fn_decl()?;
                let span = f.span;
                Some(Stmt {
                    kind: StmtKind::Function(f),
                    span,
                })
            }
            _ => {
                // Typed declaration: `ident : Type = expr`
                if let (TokenKind::Ident(name), TokenKind::Colon) =
                    (&self.peek().kind, &self.peek_n(1).kind)
                {
                    let name = name.clone();
                    self.advance(); // ident
                    self.advance(); // :
                    let ty = self.parse_type_expr()?;
                    self.expect(TokenKind::Eq, "Expected `=` after type annotation.")?;
                    let value = self.parse_expr()?;
                    let span = start.merge(value.span);
                    self.expect_newline_or_eof();
                    return Some(Stmt {
                        kind: StmtKind::VarDecl {
                            name,
                            ty: Some(ty),
                            value,
                        },
                        span,
                    });
                }

                let expr = self.parse_expr()?;
                let assign_op = match self.peek().kind {
                    TokenKind::Eq => Some(AssignOp::Assign),
                    TokenKind::PlusEq => Some(AssignOp::AddAssign),
                    TokenKind::MinusEq => Some(AssignOp::SubAssign),
                    TokenKind::StarEq => Some(AssignOp::MulAssign),
                    TokenKind::SlashEq => Some(AssignOp::DivAssign),
                    TokenKind::PercentEq => Some(AssignOp::ModAssign),
                    _ => None,
                };

                if let Some(op) = assign_op {
                    self.advance();
                    let value = self.parse_expr()?;
                    let span = expr.span.merge(value.span);
                    self.expect_newline_or_eof();
                    Some(Stmt {
                        kind: StmtKind::Assign {
                            target: expr,
                            op,
                            value,
                        },
                        span,
                    })
                } else {
                    let span = expr.span;
                    self.expect_newline_or_eof();
                    Some(Stmt {
                        kind: StmtKind::Expr(expr),
                        span,
                    })
                }
            }
        }
    }

    fn parse_if_stmt(&mut self) -> Option<Stmt> {
        let start = self.advance().span; // if
        let cond = self.parse_expr()?;
        let (then_body, mut end_span) = self.parse_block()?;
        let mut elifs = Vec::new();
        while matches!(self.peek().kind, TokenKind::Elif) {
            let estart = self.advance().span;
            let econd = self.parse_expr()?;
            let (ebody, eend) = self.parse_block()?;
            end_span = eend;
            elifs.push(ElifBranch {
                cond: econd,
                body: ebody,
                span: estart.merge(eend),
            });
        }
        let else_body = if matches!(self.peek().kind, TokenKind::Else) {
            self.advance();
            let (ebody, eend) = self.parse_block()?;
            end_span = eend;
            Some(ebody)
        } else {
            None
        };
        Some(Stmt {
            kind: StmtKind::If {
                cond,
                then_body,
                elifs,
                else_body,
            },
            span: start.merge(end_span),
        })
    }

    fn parse_match_stmt(&mut self) -> Option<Stmt> {
        let start = self.advance().span; // match
        let subject = self.parse_expr()?;
        self.expect(TokenKind::Colon, "Expected `:` after match subject.")?;
        self.expect(TokenKind::Newline, "Expected newline after `match ...:`.")?;
        self.skip_newlines();
        self.expect(TokenKind::Indent, "Expected indented match arms.")?;
        let mut arms = Vec::new();
        let mut end_span = start;
        while !matches!(self.peek().kind, TokenKind::Dedent | TokenKind::Eof) {
            self.skip_newlines();
            if matches!(self.peek().kind, TokenKind::Dedent | TokenKind::Eof) {
                break;
            }
            let cstart = self.peek().span;
            self.expect(TokenKind::Case, "Expected `case` inside match block.")?;
            let pattern = self.parse_pattern()?;
            let (body, cend) = self.parse_block()?;
            end_span = cend;
            arms.push(MatchArm {
                pattern,
                body,
                span: cstart.merge(cend),
            });
            self.skip_newlines();
        }
        if matches!(self.peek().kind, TokenKind::Dedent) {
            end_span = self.advance().span;
        }
        Some(Stmt {
            kind: StmtKind::Match { subject, arms },
            span: start.merge(end_span),
        })
    }

    fn parse_pattern(&mut self) -> Option<Pattern> {
        let tok = self.peek().clone();
        match &tok.kind {
            TokenKind::Ident(s) if s == "_" => {
                self.advance();
                Some(Pattern::Wildcard(tok.span))
            }
            TokenKind::Ident(s) => {
                let name = s.clone();
                self.advance();
                if matches!(self.peek().kind, TokenKind::LParen) {
                    self.advance();
                    let mut subpatterns = Vec::new();
                    while !matches!(self.peek().kind, TokenKind::RParen | TokenKind::Eof) {
                        subpatterns.push(self.parse_pattern()?);
                        if matches!(self.peek().kind, TokenKind::Comma) {
                            self.advance();
                        } else {
                            break;
                        }
                    }
                    let end = self
                        .expect(TokenKind::RParen, "Expected `)` in pattern.")
                        .map(|t| t.span)
                        .unwrap_or(tok.span);
                    Some(Pattern::Variant {
                        name,
                        subpatterns,
                        span: tok.span.merge(end),
                    })
                } else {
                    Some(Pattern::Binding(name, tok.span))
                }
            }
            TokenKind::Int(_)
            | TokenKind::Float(_)
            | TokenKind::Text(_)
            | TokenKind::Char(_)
            | TokenKind::Bool(_)
            | TokenKind::Nothing
            | TokenKind::Minus => {
                let lit = self.parse_expr()?;
                Some(Pattern::Literal(lit))
            }
            _ => {
                self.diagnostics.push(Diagnostic::error(
                    DiagnosticKind::Syntax,
                    "E1104",
                    "Expected pattern in `case` arm.",
                    tok.span,
                ));
                None
            }
        }
    }

    fn parse_try_stmt(&mut self) -> Option<Stmt> {
        let start = self.advance().span; // try
        let (try_body, mut end_span) = self.parse_block()?;
        let mut catch_var = None;
        let mut catch_body = None;
        if matches!(self.peek().kind, TokenKind::Catch) {
            self.advance();
            if let TokenKind::Ident(name) = &self.peek().kind {
                catch_var = Some(name.clone());
                self.advance();
            }
            let (cb, cend) = self.parse_block()?;
            end_span = cend;
            catch_body = Some(cb);
        }
        let finally_body = if matches!(self.peek().kind, TokenKind::Finally) {
            self.advance();
            let (fb, fend) = self.parse_block()?;
            end_span = fend;
            Some(fb)
        } else {
            None
        };
        if catch_body.is_none() && finally_body.is_none() {
            self.diagnostics.push(
                Diagnostic::error(
                    DiagnosticKind::Syntax,
                    "E1105",
                    "`try` block must be followed by `catch` or `finally`.",
                    start,
                )
                .with_suggestion("Add a `catch error:` or `finally:` block."),
            );
        }
        Some(Stmt {
            kind: StmtKind::Try {
                try_body,
                catch_var,
                catch_body,
                finally_body,
            },
            span: start.merge(end_span),
        })
    }

    fn parse_type_expr(&mut self) -> Option<TypeExpr> {
        let start = self.peek().span;
        let mut base = if matches!(self.peek().kind, TokenKind::FnKw) {
            self.advance();
            self.expect(
                TokenKind::LParen,
                "Expected `(` after `fn` in function type.",
            )?;
            let mut params = Vec::new();
            while !matches!(self.peek().kind, TokenKind::RParen | TokenKind::Eof) {
                params.push(self.parse_type_expr()?);
                if matches!(self.peek().kind, TokenKind::Comma) {
                    self.advance();
                } else {
                    break;
                }
            }
            self.expect(TokenKind::RParen, "Expected `)` in function type.")?;
            self.expect(TokenKind::Arrow, "Expected `->` in function type.")?;
            let ret = self.parse_type_expr()?;
            let span = start.merge(ret.span);
            TypeExpr {
                kind: TypeExprKind::Function {
                    params,
                    ret: Box::new(ret),
                },
                span,
            }
        } else if matches!(self.peek().kind, TokenKind::LParen) {
            self.advance();
            let mut elems = Vec::new();
            while !matches!(self.peek().kind, TokenKind::RParen | TokenKind::Eof) {
                elems.push(self.parse_type_expr()?);
                if matches!(self.peek().kind, TokenKind::Comma) {
                    self.advance();
                } else {
                    break;
                }
            }
            let rpar = self.expect(TokenKind::RParen, "Expected `)` in tuple type.");
            let end = rpar.map(|t| t.span).unwrap_or(start);
            TypeExpr {
                kind: TypeExprKind::Tuple(elems),
                span: start.merge(end),
            }
        } else {
            let (name, nspan) = match &self.peek().kind {
                TokenKind::Nothing => {
                    let t = self.advance();
                    ("nothing".to_string(), t.span)
                }
                _ => self.expect_ident("Expected type name.")?,
            };
            let mut end = nspan;
            let mut args = Vec::new();
            if matches!(self.peek().kind, TokenKind::Lt) {
                self.advance();
                while !matches!(self.peek().kind, TokenKind::Gt | TokenKind::Eof) {
                    args.push(self.parse_type_expr()?);
                    if matches!(self.peek().kind, TokenKind::Comma) {
                        self.advance();
                    } else {
                        break;
                    }
                }
                if let Some(gt) = self.expect(
                    TokenKind::Gt,
                    "Expected `>` to close generic type arguments.",
                ) {
                    end = gt.span;
                }
            }
            TypeExpr {
                kind: TypeExprKind::Named { name, args },
                span: start.merge(end),
            }
        };

        while matches!(self.peek().kind, TokenKind::Question) {
            let q = self.advance().span;
            let span = base.span.merge(q);
            base = TypeExpr {
                kind: TypeExprKind::Optional(Box::new(base)),
                span,
            };
        }
        Some(base)
    }

    fn parse_expr(&mut self) -> Option<Expr> {
        if matches!(self.peek().kind, TokenKind::FnKw) {
            let start = self.advance().span;
            self.expect(TokenKind::LParen, "Expected `(` after `fn`.")?;
            let params = self.parse_param_list();
            self.expect(TokenKind::RParen, "Expected `)` after lambda parameters.")?;
            self.expect(TokenKind::FatArrow, "Expected `=>` before lambda body.")?;
            let body = self.parse_expr()?;
            let span = start.merge(body.span);
            return Some(Expr {
                kind: ExprKind::Lambda {
                    params,
                    body: Box::new(body),
                },
                span,
            });
        }

        let expr = self.parse_null_coalesce()?;
        // Inline conditional expression: `a if cond else b`
        if matches!(self.peek().kind, TokenKind::If) {
            self.advance();
            let cond = self.parse_null_coalesce()?;
            self.expect(
                TokenKind::Else,
                "Expected `else` in conditional expression.",
            )?;
            let else_expr = self.parse_expr()?;
            let span = expr.span.merge(else_expr.span);
            return Some(Expr {
                kind: ExprKind::IfExpr {
                    cond: Box::new(cond),
                    then_expr: Box::new(expr),
                    else_expr: Box::new(else_expr),
                },
                span,
            });
        }
        Some(expr)
    }

    fn parse_null_coalesce(&mut self) -> Option<Expr> {
        let mut left = self.parse_or()?;
        while matches!(self.peek().kind, TokenKind::QuestionQuestion) {
            self.advance();
            let right = self.parse_or()?;
            let span = left.span.merge(right.span);
            left = Expr {
                kind: ExprKind::Binary {
                    left: Box::new(left),
                    op: BinOp::NullCoalesce,
                    right: Box::new(right),
                },
                span,
            };
        }
        Some(left)
    }

    fn parse_or(&mut self) -> Option<Expr> {
        let mut left = self.parse_and()?;
        while matches!(self.peek().kind, TokenKind::Or) {
            self.advance();
            let right = self.parse_and()?;
            let span = left.span.merge(right.span);
            left = Expr {
                kind: ExprKind::Binary {
                    left: Box::new(left),
                    op: BinOp::Or,
                    right: Box::new(right),
                },
                span,
            };
        }
        Some(left)
    }

    fn parse_and(&mut self) -> Option<Expr> {
        let mut left = self.parse_not()?;
        while matches!(self.peek().kind, TokenKind::And) {
            self.advance();
            let right = self.parse_not()?;
            let span = left.span.merge(right.span);
            left = Expr {
                kind: ExprKind::Binary {
                    left: Box::new(left),
                    op: BinOp::And,
                    right: Box::new(right),
                },
                span,
            };
        }
        Some(left)
    }

    fn parse_not(&mut self) -> Option<Expr> {
        if matches!(self.peek().kind, TokenKind::Not) {
            let start = self.advance().span;
            let operand = self.parse_not()?;
            let span = start.merge(operand.span);
            Some(Expr {
                kind: ExprKind::Unary {
                    op: UnOp::Not,
                    operand: Box::new(operand),
                },
                span,
            })
        } else {
            self.parse_cmp()
        }
    }

    fn parse_cmp(&mut self) -> Option<Expr> {
        let mut left = self.parse_add()?;
        while let Some(op) = match self.peek().kind {
            TokenKind::EqEq => Some(BinOp::Eq),
            TokenKind::BangEq => Some(BinOp::Ne),
            TokenKind::Lt => Some(BinOp::Lt),
            TokenKind::LtEq => Some(BinOp::Le),
            TokenKind::Gt => Some(BinOp::Gt),
            TokenKind::GtEq => Some(BinOp::Ge),
            TokenKind::Is => Some(BinOp::Is),
            TokenKind::In => Some(BinOp::In),
            _ => None,
        } {
            self.advance();
            let right = self.parse_add()?;
            let span = left.span.merge(right.span);
            left = Expr {
                kind: ExprKind::Binary {
                    left: Box::new(left),
                    op,
                    right: Box::new(right),
                },
                span,
            };
        }
        Some(left)
    }

    fn parse_add(&mut self) -> Option<Expr> {
        let mut left = self.parse_mul()?;
        while let Some(op) = match self.peek().kind {
            TokenKind::Plus => Some(BinOp::Add),
            TokenKind::Minus => Some(BinOp::Sub),
            _ => None,
        } {
            self.advance();
            let right = self.parse_mul()?;
            let span = left.span.merge(right.span);
            left = Expr {
                kind: ExprKind::Binary {
                    left: Box::new(left),
                    op,
                    right: Box::new(right),
                },
                span,
            };
        }
        Some(left)
    }

    fn parse_mul(&mut self) -> Option<Expr> {
        let mut left = self.parse_unary()?;
        while let Some(op) = match self.peek().kind {
            TokenKind::Star => Some(BinOp::Mul),
            TokenKind::Slash => Some(BinOp::Div),
            TokenKind::Percent => Some(BinOp::Mod),
            _ => None,
        } {
            self.advance();
            let right = self.parse_unary()?;
            let span = left.span.merge(right.span);
            left = Expr {
                kind: ExprKind::Binary {
                    left: Box::new(left),
                    op,
                    right: Box::new(right),
                },
                span,
            };
        }
        Some(left)
    }

    fn parse_unary(&mut self) -> Option<Expr> {
        let start = self.peek().span;
        match self.peek().kind {
            TokenKind::Minus => {
                self.advance();
                let operand = self.parse_unary()?;
                let span = start.merge(operand.span);
                Some(Expr {
                    kind: ExprKind::Unary {
                        op: UnOp::Neg,
                        operand: Box::new(operand),
                    },
                    span,
                })
            }
            TokenKind::Plus => {
                self.advance();
                let operand = self.parse_unary()?;
                let span = start.merge(operand.span);
                Some(Expr {
                    kind: ExprKind::Unary {
                        op: UnOp::Pos,
                        operand: Box::new(operand),
                    },
                    span,
                })
            }
            TokenKind::Await => {
                self.advance();
                let operand = self.parse_unary()?;
                let span = start.merge(operand.span);
                Some(Expr {
                    kind: ExprKind::Unary {
                        op: UnOp::Await,
                        operand: Box::new(operand),
                    },
                    span,
                })
            }
            _ => self.parse_postfix(),
        }
    }

    fn parse_postfix(&mut self) -> Option<Expr> {
        let mut expr = self.parse_primary()?;
        loop {
            match self.peek().kind {
                TokenKind::LParen => {
                    self.advance();
                    let args = self.parse_call_args();
                    let end = self
                        .expect(TokenKind::RParen, "Expected `)` after call arguments.")
                        .map(|t| t.span)
                        .unwrap_or(expr.span);
                    let span = expr.span.merge(end);
                    expr = Expr {
                        kind: ExprKind::Call {
                            callee: Box::new(expr),
                            type_args: Vec::new(),
                            args,
                        },
                        span,
                    };
                }
                TokenKind::Dot | TokenKind::QuestionDot => {
                    let optional = matches!(self.peek().kind, TokenKind::QuestionDot);
                    self.advance();
                    let (member, mspan) = self.expect_ident("Expected member name after `.`.")?;
                    let span = expr.span.merge(mspan);
                    expr = Expr {
                        kind: ExprKind::Member {
                            object: Box::new(expr),
                            member,
                            optional,
                        },
                        span,
                    };
                }
                TokenKind::LBracket => {
                    self.advance();
                    if matches!(self.peek().kind, TokenKind::Colon) {
                        self.advance();
                        let end_expr = if matches!(self.peek().kind, TokenKind::RBracket) {
                            None
                        } else {
                            Some(Box::new(self.parse_expr()?))
                        };
                        let rbr = self.expect(TokenKind::RBracket, "Expected `]` after slice.");
                        let end = rbr.map(|t| t.span).unwrap_or(expr.span);
                        let span = expr.span.merge(end);
                        expr = Expr {
                            kind: ExprKind::Slice {
                                object: Box::new(expr),
                                start: None,
                                end: end_expr,
                            },
                            span,
                        };
                    } else {
                        let first = self.parse_expr()?;
                        if matches!(self.peek().kind, TokenKind::Colon) {
                            self.advance();
                            let end_expr = if matches!(self.peek().kind, TokenKind::RBracket) {
                                None
                            } else {
                                Some(Box::new(self.parse_expr()?))
                            };
                            let rbr = self.expect(TokenKind::RBracket, "Expected `]` after slice.");
                            let end = rbr.map(|t| t.span).unwrap_or(expr.span);
                            let span = expr.span.merge(end);
                            expr = Expr {
                                kind: ExprKind::Slice {
                                    object: Box::new(expr),
                                    start: Some(Box::new(first)),
                                    end: end_expr,
                                },
                                span,
                            };
                        } else {
                            let rbr = self.expect(TokenKind::RBracket, "Expected `]` after index.");
                            let end = rbr.map(|t| t.span).unwrap_or(first.span);
                            let span = expr.span.merge(end);
                            expr = Expr {
                                kind: ExprKind::Index {
                                    object: Box::new(expr),
                                    index: Box::new(first),
                                },
                                span,
                            };
                        }
                    }
                }
                _ => break,
            }
        }
        Some(expr)
    }

    fn parse_call_args(&mut self) -> Vec<CallArg> {
        let mut args = Vec::new();
        while !matches!(self.peek().kind, TokenKind::RParen | TokenKind::Eof) {
            let astart = self.peek().span;
            if let (TokenKind::Ident(name), TokenKind::Colon) =
                (&self.peek().kind, &self.peek_n(1).kind)
            {
                let name = name.clone();
                self.advance();
                self.advance();
                if let Some(value) = self.parse_expr() {
                    let span = astart.merge(value.span);
                    args.push(CallArg {
                        name: Some(name),
                        value,
                        span,
                    });
                } else {
                    break;
                }
            } else if let Some(value) = self.parse_expr() {
                let span = value.span;
                args.push(CallArg {
                    name: None,
                    value,
                    span,
                });
            } else {
                break;
            }
            if matches!(self.peek().kind, TokenKind::Comma) {
                self.advance();
            } else {
                break;
            }
        }
        args
    }

    fn parse_primary(&mut self) -> Option<Expr> {
        let tok = self.peek().clone();
        match tok.kind {
            TokenKind::Int(v) => {
                self.advance();
                Some(Expr {
                    kind: ExprKind::Int(v),
                    span: tok.span,
                })
            }
            TokenKind::Float(v) => {
                self.advance();
                Some(Expr {
                    kind: ExprKind::Float(v),
                    span: tok.span,
                })
            }
            TokenKind::Bool(b) => {
                self.advance();
                Some(Expr {
                    kind: ExprKind::Bool(b),
                    span: tok.span,
                })
            }
            TokenKind::Char(c) => {
                self.advance();
                Some(Expr {
                    kind: ExprKind::Char(c),
                    span: tok.span,
                })
            }
            TokenKind::Nothing => {
                self.advance();
                Some(Expr {
                    kind: ExprKind::Nothing,
                    span: tok.span,
                })
            }
            TokenKind::Text(s) => {
                self.advance();
                Some(Expr {
                    kind: ExprKind::Text(s),
                    span: tok.span,
                })
            }
            TokenKind::InterpText(segments) => {
                self.advance();
                let mut parts = Vec::new();
                for seg in segments {
                    match seg {
                        StringSegment::Literal(lit) => parts.push(InterpPart::Literal(lit)),
                        StringSegment::Expr {
                            source,
                            offset,
                            line,
                            column,
                        } => {
                            let sub_lex = tokenize_with_base(
                                &source,
                                self.file_id,
                                offset,
                                line,
                                column,
                                false,
                            );
                            let mut sub_diags = sub_lex.diagnostics;
                            let mut sub_parser = Parser {
                                tokens: sub_lex.tokens,
                                pos: 0,
                                file_id: self.file_id,
                                diagnostics: Vec::new(),
                            };
                            if let Some(expr) = sub_parser.parse_expr() {
                                sub_parser.expect(
                                    TokenKind::Eof,
                                    "Expected a single expression inside interpolation.",
                                );
                                parts.push(InterpPart::Expr(expr));
                            }
                            self.diagnostics.append(&mut sub_diags);
                            self.diagnostics.append(&mut sub_parser.diagnostics);
                        }
                    }
                }
                Some(Expr {
                    kind: ExprKind::InterpText(parts),
                    span: tok.span,
                })
            }
            TokenKind::Ident(name) => {
                self.advance();
                Some(Expr {
                    kind: ExprKind::Ident(name),
                    span: tok.span,
                })
            }
            TokenKind::SelfKw => {
                self.advance();
                Some(Expr {
                    kind: ExprKind::SelfRef,
                    span: tok.span,
                })
            }
            TokenKind::SuperKw => {
                self.advance();
                Some(Expr {
                    kind: ExprKind::SuperRef,
                    span: tok.span,
                })
            }
            TokenKind::Ask => {
                self.advance();
                let prompt = self.parse_expr()?;
                let span = tok.span.merge(prompt.span);
                Some(Expr {
                    kind: ExprKind::Ask(Box::new(prompt)),
                    span,
                })
            }
            TokenKind::LParen => {
                self.advance();
                if matches!(self.peek().kind, TokenKind::RParen) {
                    let end = self.advance().span;
                    return Some(Expr {
                        kind: ExprKind::Tuple(Vec::new()),
                        span: tok.span.merge(end),
                    });
                }
                let first = self.parse_expr()?;
                if matches!(self.peek().kind, TokenKind::Comma) {
                    let mut items = vec![first];
                    while matches!(self.peek().kind, TokenKind::Comma) {
                        self.advance();
                        if matches!(self.peek().kind, TokenKind::RParen) {
                            break;
                        }
                        items.push(self.parse_expr()?);
                    }
                    let end = self
                        .expect(TokenKind::RParen, "Expected `)` after tuple literal.")
                        .map(|t| t.span)
                        .unwrap_or(tok.span);
                    Some(Expr {
                        kind: ExprKind::Tuple(items),
                        span: tok.span.merge(end),
                    })
                } else {
                    self.expect(
                        TokenKind::RParen,
                        "Expected `)` after parenthesized expression.",
                    );
                    Some(first)
                }
            }
            TokenKind::LBracket => {
                self.advance();
                let mut items = Vec::new();
                while !matches!(self.peek().kind, TokenKind::RBracket | TokenKind::Eof) {
                    items.push(self.parse_expr()?);
                    if matches!(self.peek().kind, TokenKind::Comma) {
                        self.advance();
                    } else {
                        break;
                    }
                }
                let end = self
                    .expect(TokenKind::RBracket, "Expected `]` after list literal.")
                    .map(|t| t.span)
                    .unwrap_or(tok.span);
                Some(Expr {
                    kind: ExprKind::List(items),
                    span: tok.span.merge(end),
                })
            }
            TokenKind::LBrace => {
                self.advance();
                let mut entries = Vec::new();
                while !matches!(self.peek().kind, TokenKind::RBrace | TokenKind::Eof) {
                    let k = self.parse_expr()?;
                    self.expect(TokenKind::Colon, "Expected `:` between map key and value.")?;
                    let v = self.parse_expr()?;
                    entries.push((k, v));
                    if matches!(self.peek().kind, TokenKind::Comma) {
                        self.advance();
                    } else {
                        break;
                    }
                }
                let end = self
                    .expect(TokenKind::RBrace, "Expected `}` after map literal.")
                    .map(|t| t.span)
                    .unwrap_or(tok.span);
                Some(Expr {
                    kind: ExprKind::Map(entries),
                    span: tok.span.merge(end),
                })
            }
            TokenKind::HashBrace => {
                self.advance();
                let mut items = Vec::new();
                while !matches!(self.peek().kind, TokenKind::RBrace | TokenKind::Eof) {
                    items.push(self.parse_expr()?);
                    if matches!(self.peek().kind, TokenKind::Comma) {
                        self.advance();
                    } else {
                        break;
                    }
                }
                let end = self
                    .expect(TokenKind::RBrace, "Expected `}` after set literal.")
                    .map(|t| t.span)
                    .unwrap_or(tok.span);
                Some(Expr {
                    kind: ExprKind::Set(items),
                    span: tok.span.merge(end),
                })
            }
            _ => {
                self.diagnostics.push(Diagnostic::error(
                    DiagnosticKind::Syntax,
                    "E1106",
                    format!("Expected an expression, found {:?}.", tok.kind),
                    tok.span,
                ));
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_alpha_example_program() {
        let src = r#"name = ask "What is your name?"
age = integer(ask "How old are you?")

say "Welcome to RLang, {name}!"

if age >= 18:
    say "You are ready to build!"
else:
    say "Your programming journey begins!"

repeat 3:
    say "Keep learning!"
"#;
        let res = parse(src, 0);
        assert!(res.diagnostics.is_empty(), "diags: {:?}", res.diagnostics);
        assert_eq!(res.program.items.len(), 5);
    }

    #[test]
    fn parses_class_try_and_collections() {
        let src = r#"class Student:
    make init(name, age):
        self.name = name
        self.age = age

    make introduce():
        say "My name is {self.name}"

try:
    value = integer("hello")
catch error:
    say error.message
finally:
    say "Completed"

student = {
    "name": "Rizz",
    "age": 22
}
"#;
        let res = parse(src, 0);
        assert!(res.diagnostics.is_empty(), "diags: {:?}", res.diagnostics);
    }

    #[test]
    fn recovers_from_syntax_error_without_panic() {
        let src = "if :\n    say 1\nx = 10 + \ny = 20\n";
        let res = parse(src, 0);
        assert!(!res.diagnostics.is_empty());
    }

    #[test]
    fn interpolation_is_one_complete_expression() {
        let parsed = parse("say \"é {x y}\"", 17);
        assert_eq!(parsed.diagnostics.len(), 1);
        let span = parsed.diagnostics[0].span;
        assert_eq!((span.file_id, span.line, span.column), (17, 1, 11));
        assert!(!parse("say \"{}\"", 0).diagnostics.is_empty());
        assert!(parse("say \"{'}'}\"", 0).diagnostics.is_empty());
    }
}
