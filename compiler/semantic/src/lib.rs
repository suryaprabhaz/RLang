use rlang_ast::*;
use rlang_diagnostics::{Diagnostic, DiagnosticKind, Span};
use rlang_types::Type;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone)]
pub struct SymbolInfo {
    pub name: String,
    pub ty: Type,
    pub is_const: bool,
    pub def_span: Span,
    pub kind: SymbolKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SymbolKind {
    Variable,
    Constant,
    Parameter,
    Function,
    Class,
    Interface,
    Enum,
    Field,
    Module,
}

#[derive(Debug, Clone)]
pub struct FunctionSig {
    pub name: String,
    pub type_params: Vec<String>,
    pub params: Vec<(String, Type, bool)>, // (name, type, has_default)
    pub ret: Type,
    pub is_async: bool,
    pub is_static: bool,
    pub visibility: Visibility,
    pub def_span: Span,
}

#[derive(Debug, Clone)]
pub struct ClassInfo {
    pub name: String,
    pub type_params: Vec<String>,
    pub base: Option<String>,
    pub interfaces: Vec<String>,
    pub is_abstract: bool,
    pub fields: HashMap<String, (Type, Visibility, Span)>,
    pub methods: HashMap<String, FunctionSig>,
    pub def_span: Span,
}

#[derive(Debug, Clone)]
pub struct InterfaceInfo {
    pub name: String,
    pub methods: HashMap<String, FunctionSig>,
    pub def_span: Span,
}

#[derive(Debug, Clone)]
pub struct EnumInfo {
    pub name: String,
    pub variants: HashMap<String, Vec<Type>>,
    pub def_span: Span,
}

#[derive(Debug, Clone)]
pub struct ReferenceInfo {
    pub name: String,
    pub span: Span,
    pub def_span: Span,
}

#[derive(Debug, Clone)]
pub struct SemanticResult {
    pub diagnostics: Vec<Diagnostic>,
    pub expr_types: HashMap<(usize, usize, usize), Type>, // (file_id, start, end) -> Type
    pub symbols: Vec<SymbolInfo>,
    pub references: Vec<ReferenceInfo>,
    pub classes: HashMap<String, ClassInfo>,
    pub functions: HashMap<String, FunctionSig>,
    pub enums: HashMap<String, EnumInfo>,
}

impl SemanticResult {
    pub fn type_of(&self, span: Span) -> Type {
        self.expr_types
            .get(&(span.file_id, span.start, span.end))
            .cloned()
            .unwrap_or(Type::Unknown)
    }
}

pub fn analyze(program: &Program) -> SemanticResult {
    let mut analyzer = Analyzer::new();
    analyzer.register_builtins();
    analyzer.collect_top_level(program);
    analyzer.check_program(program);
    SemanticResult {
        diagnostics: analyzer.diagnostics,
        expr_types: analyzer.expr_types,
        symbols: analyzer.all_symbols,
        references: analyzer.references,
        classes: analyzer.classes,
        functions: analyzer.functions,
        enums: analyzer.enums,
    }
}

struct Analyzer {
    scopes: Vec<HashMap<String, SymbolInfo>>,
    functions: HashMap<String, FunctionSig>,
    classes: HashMap<String, ClassInfo>,
    interfaces: HashMap<String, InterfaceInfo>,
    enums: HashMap<String, EnumInfo>,
    type_aliases: HashMap<String, Type>,
    stdlib_modules: HashMap<String, HashMap<String, FunctionSig>>,
    imported_modules: HashMap<String, String>,
    diagnostics: Vec<Diagnostic>,
    expr_types: HashMap<(usize, usize, usize), Type>,
    all_symbols: Vec<SymbolInfo>,
    references: Vec<ReferenceInfo>,
    current_return_type: Option<Type>,
    current_class: Option<String>,
    loop_depth: usize,
    unsafe_depth: usize,
}

impl Analyzer {
    fn new() -> Self {
        Self {
            scopes: vec![HashMap::new()],
            functions: HashMap::new(),
            classes: HashMap::new(),
            interfaces: HashMap::new(),
            enums: HashMap::new(),
            type_aliases: HashMap::new(),
            stdlib_modules: HashMap::new(),
            imported_modules: HashMap::new(),
            diagnostics: Vec::new(),
            expr_types: HashMap::new(),
            all_symbols: Vec::new(),
            references: Vec::new(),
            current_return_type: None,
            current_class: None,
            loop_depth: 0,
            unsafe_depth: 0,
        }
    }

    fn push_scope(&mut self) {
        self.scopes.push(HashMap::new());
    }

    fn pop_scope(&mut self) {
        if self.scopes.len() > 1 {
            self.scopes.pop();
        }
    }

    fn define_symbol(&mut self, info: SymbolInfo) {
        self.all_symbols.push(info.clone());
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(info.name.clone(), info);
        }
    }

    fn lookup(&self, name: &str) -> Option<&SymbolInfo> {
        for scope in self.scopes.iter().rev() {
            if let Some(sym) = scope.get(name) {
                return Some(sym);
            }
        }
        None
    }

    fn record_expr_type(&mut self, span: Span, ty: Type) -> Type {
        self.expr_types
            .insert((span.file_id, span.start, span.end), ty.clone());
        ty
    }

    fn register_builtins(&mut self) {
        let sp = Span::default();
        let builtins = vec![
            ("integer", vec![("value", Type::Any, false)], Type::Integer),
            ("decimal", vec![("value", Type::Any, false)], Type::Decimal),
            ("text", vec![("value", Type::Any, false)], Type::Text),
            ("boolean", vec![("value", Type::Any, false)], Type::Boolean),
            ("len", vec![("collection", Type::Any, false)], Type::Integer),
            (
                "range",
                vec![
                    ("start", Type::Integer, false),
                    ("end", Type::Integer, false),
                    ("step", Type::Integer, true),
                ],
                Type::List(Box::new(Type::Integer)),
            ),
            ("type_of", vec![("value", Type::Any, false)], Type::Text),
            (
                "assert",
                vec![("cond", Type::Boolean, false), ("msg", Type::Text, true)],
                Type::Nothing,
            ),
            ("panic", vec![("msg", Type::Text, false)], Type::Nothing),
            ("chr", vec![("code", Type::Integer, false)], Type::Char),
            ("ord", vec![("ch", Type::Char, false)], Type::Integer),
        ];

        for (name, params, ret) in builtins {
            let ptypes: Vec<Type> = params.iter().map(|(_, t, _)| t.clone()).collect();
            let sig = FunctionSig {
                name: name.to_string(),
                type_params: Vec::new(),
                params: params
                    .into_iter()
                    .map(|(n, t, d)| (n.to_string(), t, d))
                    .collect(),
                ret: ret.clone(),
                is_async: false,
                is_static: false,
                visibility: Visibility::Public,
                def_span: sp,
            };
            self.functions.insert(name.to_string(), sig);
            self.define_symbol(SymbolInfo {
                name: name.to_string(),
                ty: Type::Function {
                    params: ptypes,
                    ret: Box::new(ret),
                },
                is_const: true,
                def_span: sp,
                kind: SymbolKind::Function,
            });
        }

        self.register_stdlib_modules();
    }

    fn register_stdlib_modules(&mut self) {
        let mut add_mod = |mname: &str, fns: Vec<(&str, Vec<(&str, Type, bool)>, Type)>| {
            let mut map = HashMap::new();
            for (fname, params, ret) in fns {
                map.insert(
                    fname.to_string(),
                    FunctionSig {
                        name: fname.to_string(),
                        type_params: Vec::new(),
                        params: params
                            .into_iter()
                            .map(|(n, t, d)| (n.to_string(), t, d))
                            .collect(),
                        ret,
                        is_async: false,
                        is_static: true,
                        visibility: Visibility::Public,
                        def_span: Span::default(),
                    },
                );
            }
            self.stdlib_modules.insert(mname.to_string(), map);
        };

        add_mod(
            "math",
            vec![
                ("abs", vec![("x", Type::Number, false)], Type::Decimal),
                ("sqrt", vec![("x", Type::Number, false)], Type::Decimal),
                (
                    "pow",
                    vec![("base", Type::Number, false), ("exp", Type::Number, false)],
                    Type::Decimal,
                ),
                ("sin", vec![("x", Type::Number, false)], Type::Decimal),
                ("cos", vec![("x", Type::Number, false)], Type::Decimal),
                ("tan", vec![("x", Type::Number, false)], Type::Decimal),
                ("floor", vec![("x", Type::Number, false)], Type::Integer),
                ("ceil", vec![("x", Type::Number, false)], Type::Integer),
                ("round", vec![("x", Type::Number, false)], Type::Integer),
                (
                    "min",
                    vec![("a", Type::Number, false), ("b", Type::Number, false)],
                    Type::Decimal,
                ),
                (
                    "max",
                    vec![("a", Type::Number, false), ("b", Type::Number, false)],
                    Type::Decimal,
                ),
                ("pi", vec![], Type::Decimal),
            ],
        );

        add_mod(
            "text",
            vec![
                ("upper", vec![("s", Type::Text, false)], Type::Text),
                ("lower", vec![("s", Type::Text, false)], Type::Text),
                ("trim", vec![("s", Type::Text, false)], Type::Text),
                (
                    "split",
                    vec![("s", Type::Text, false), ("sep", Type::Text, false)],
                    Type::List(Box::new(Type::Text)),
                ),
                (
                    "join",
                    vec![
                        ("items", Type::List(Box::new(Type::Text)), false),
                        ("sep", Type::Text, false),
                    ],
                    Type::Text,
                ),
                (
                    "contains",
                    vec![("s", Type::Text, false), ("sub", Type::Text, false)],
                    Type::Boolean,
                ),
                (
                    "replace",
                    vec![
                        ("s", Type::Text, false),
                        ("from", Type::Text, false),
                        ("to", Type::Text, false),
                    ],
                    Type::Text,
                ),
                (
                    "starts_with",
                    vec![("s", Type::Text, false), ("prefix", Type::Text, false)],
                    Type::Boolean,
                ),
                (
                    "ends_with",
                    vec![("s", Type::Text, false), ("suffix", Type::Text, false)],
                    Type::Boolean,
                ),
                ("length", vec![("s", Type::Text, false)], Type::Integer),
            ],
        );

        add_mod(
            "file",
            vec![
                ("read", vec![("path", Type::Text, false)], Type::Text),
                (
                    "write",
                    vec![("path", Type::Text, false), ("content", Type::Text, false)],
                    Type::Boolean,
                ),
                (
                    "append",
                    vec![("path", Type::Text, false), ("content", Type::Text, false)],
                    Type::Boolean,
                ),
                ("exists", vec![("path", Type::Text, false)], Type::Boolean),
                ("delete", vec![("path", Type::Text, false)], Type::Boolean),
                (
                    "list_dir",
                    vec![("path", Type::Text, false)],
                    Type::List(Box::new(Type::Text)),
                ),
            ],
        );

        add_mod(
            "path",
            vec![
                (
                    "join",
                    vec![("a", Type::Text, false), ("b", Type::Text, false)],
                    Type::Text,
                ),
                ("basename", vec![("p", Type::Text, false)], Type::Text),
                ("dirname", vec![("p", Type::Text, false)], Type::Text),
                ("extension", vec![("p", Type::Text, false)], Type::Text),
            ],
        );

        add_mod(
            "json",
            vec![
                ("encode", vec![("value", Type::Any, false)], Type::Text),
                ("decode", vec![("raw", Type::Text, false)], Type::Any),
            ],
        );

        add_mod(
            "time",
            vec![
                ("now_ms", vec![], Type::Integer),
                ("now_sec", vec![], Type::Integer),
                (
                    "sleep_ms",
                    vec![("ms", Type::Integer, false)],
                    Type::Nothing,
                ),
            ],
        );

        add_mod(
            "random",
            vec![
                (
                    "int",
                    vec![("min", Type::Integer, false), ("max", Type::Integer, false)],
                    Type::Integer,
                ),
                ("float", vec![], Type::Decimal),
            ],
        );

        add_mod(
            "crypto",
            vec![
                ("sha256", vec![("data", Type::Text, false)], Type::Text),
                ("hex_encode", vec![("data", Type::Text, false)], Type::Text),
            ],
        );

        add_mod(
            "process",
            vec![
                (
                    "run",
                    vec![
                        ("cmd", Type::Text, false),
                        ("args", Type::List(Box::new(Type::Text)), true),
                    ],
                    Type::Integer,
                ),
                (
                    "capture",
                    vec![
                        ("cmd", Type::Text, false),
                        ("args", Type::List(Box::new(Type::Text)), true),
                    ],
                    Type::Text,
                ),
            ],
        );

        add_mod(
            "system",
            vec![
                ("env", vec![("key", Type::Text, false)], Type::Text),
                (
                    "set_env",
                    vec![("key", Type::Text, false), ("val", Type::Text, false)],
                    Type::Nothing,
                ),
                ("os", vec![], Type::Text),
                ("arch", vec![], Type::Text),
                ("args", vec![], Type::List(Box::new(Type::Text))),
                ("exit", vec![("code", Type::Integer, false)], Type::Nothing),
            ],
        );

        add_mod(
            "network",
            vec![
                (
                    "tcp_connect",
                    vec![("addr", Type::Text, false)],
                    Type::Integer,
                ),
                (
                    "tcp_send",
                    vec![
                        ("handle", Type::Integer, false),
                        ("data", Type::Text, false),
                    ],
                    Type::Integer,
                ),
                (
                    "tcp_recv",
                    vec![("handle", Type::Integer, false)],
                    Type::Text,
                ),
                (
                    "tcp_close",
                    vec![("handle", Type::Integer, false)],
                    Type::Nothing,
                ),
            ],
        );

        add_mod(
            "web",
            vec![
                ("get", vec![("url", Type::Text, false)], Type::Text),
                (
                    "post",
                    vec![("url", Type::Text, false), ("body", Type::Text, false)],
                    Type::Text,
                ),
                (
                    "serve_once",
                    vec![("addr", Type::Text, false), ("body", Type::Text, false)],
                    Type::Nothing,
                ),
            ],
        );

        add_mod(
            "database",
            vec![
                ("open", vec![("path", Type::Text, false)], Type::Integer),
                (
                    "set",
                    vec![
                        ("db", Type::Integer, false),
                        ("key", Type::Text, false),
                        ("val", Type::Text, false),
                    ],
                    Type::Boolean,
                ),
                (
                    "get",
                    vec![("db", Type::Integer, false), ("key", Type::Text, false)],
                    Type::Text,
                ),
                ("close", vec![("db", Type::Integer, false)], Type::Nothing),
            ],
        );

        add_mod(
            "thread",
            vec![
                ("current_id", vec![], Type::Integer),
                (
                    "sleep_ms",
                    vec![("ms", Type::Integer, false)],
                    Type::Nothing,
                ),
            ],
        );

        add_mod("async", vec![("yield_now", vec![], Type::Nothing)]);

        add_mod(
            "test",
            vec![
                (
                    "assert_eq",
                    vec![("actual", Type::Any, false), ("expected", Type::Any, false)],
                    Type::Nothing,
                ),
                (
                    "assert_true",
                    vec![("cond", Type::Boolean, false), ("msg", Type::Text, true)],
                    Type::Nothing,
                ),
            ],
        );

        add_mod(
            "list",
            vec![
                (
                    "push",
                    vec![
                        ("items", Type::List(Box::new(Type::Any)), false),
                        ("val", Type::Any, false),
                    ],
                    Type::Nothing,
                ),
                (
                    "pop",
                    vec![("items", Type::List(Box::new(Type::Any)), false)],
                    Type::Any,
                ),
                (
                    "len",
                    vec![("items", Type::List(Box::new(Type::Any)), false)],
                    Type::Integer,
                ),
            ],
        );

        add_mod(
            "map",
            vec![
                (
                    "has",
                    vec![
                        (
                            "m",
                            Type::Map(Box::new(Type::Any), Box::new(Type::Any)),
                            false,
                        ),
                        ("key", Type::Any, false),
                    ],
                    Type::Boolean,
                ),
                (
                    "keys",
                    vec![(
                        "m",
                        Type::Map(Box::new(Type::Any), Box::new(Type::Any)),
                        false,
                    )],
                    Type::List(Box::new(Type::Any)),
                ),
                (
                    "remove",
                    vec![
                        (
                            "m",
                            Type::Map(Box::new(Type::Any), Box::new(Type::Any)),
                            false,
                        ),
                        ("key", Type::Any, false),
                    ],
                    Type::Boolean,
                ),
            ],
        );

        add_mod(
            "set",
            vec![
                (
                    "add",
                    vec![
                        ("s", Type::Set(Box::new(Type::Any)), false),
                        ("val", Type::Any, false),
                    ],
                    Type::Boolean,
                ),
                (
                    "has",
                    vec![
                        ("s", Type::Set(Box::new(Type::Any)), false),
                        ("val", Type::Any, false),
                    ],
                    Type::Boolean,
                ),
                (
                    "len",
                    vec![("s", Type::Set(Box::new(Type::Any)), false)],
                    Type::Integer,
                ),
            ],
        );

        add_mod("core", vec![("version", vec![], Type::Text)]);
    }

    fn resolve_type_expr(&mut self, te: &TypeExpr, type_params: &[String]) -> Type {
        match &te.kind {
            TypeExprKind::Named { name, args } => {
                if type_params.contains(name) {
                    return Type::GenericParam(name.clone());
                }
                if let Some(alias) = self.type_aliases.get(name).cloned() {
                    return alias;
                }
                match name.as_str() {
                    "integer" | "int" => Type::Integer,
                    "decimal" | "float" => Type::Decimal,
                    "number" => Type::Number,
                    "boolean" | "bool" => Type::Boolean,
                    "text" | "string" => Type::Text,
                    "char" => Type::Char,
                    "nothing" | "void" => Type::Nothing,
                    "any" => Type::Any,
                    "list" => {
                        let inner = args
                            .first()
                            .map(|a| self.resolve_type_expr(a, type_params))
                            .unwrap_or(Type::Any);
                        Type::List(Box::new(inner))
                    }
                    "set" => {
                        let inner = args
                            .first()
                            .map(|a| self.resolve_type_expr(a, type_params))
                            .unwrap_or(Type::Any);
                        Type::Set(Box::new(inner))
                    }
                    "map" => {
                        let k = args
                            .first()
                            .map(|a| self.resolve_type_expr(a, type_params))
                            .unwrap_or(Type::Any);
                        let v = args
                            .get(1)
                            .map(|a| self.resolve_type_expr(a, type_params))
                            .unwrap_or(Type::Any);
                        Type::Map(Box::new(k), Box::new(v))
                    }
                    other => {
                        let resolved_args: Vec<Type> = args
                            .iter()
                            .map(|a| self.resolve_type_expr(a, type_params))
                            .collect();
                        if self.classes.contains_key(other) {
                            Type::Class {
                                name: other.to_string(),
                                type_args: resolved_args,
                            }
                        } else if self.interfaces.contains_key(other) {
                            Type::Interface {
                                name: other.to_string(),
                                type_args: resolved_args,
                            }
                        } else if self.enums.contains_key(other) {
                            Type::Enum {
                                name: other.to_string(),
                                type_args: resolved_args,
                            }
                        } else {
                            self.diagnostics.push(
                                Diagnostic::error(
                                    DiagnosticKind::Type,
                                    "E2010",
                                    format!("Unknown type `{}`.", other),
                                    te.span,
                                )
                                .with_suggestion("Check spelling or import the type."),
                            );
                            Type::Unknown
                        }
                    }
                }
            }
            TypeExprKind::Optional(inner) => {
                Type::Optional(Box::new(self.resolve_type_expr(inner, type_params)))
            }
            TypeExprKind::Tuple(elems) => Type::Tuple(
                elems
                    .iter()
                    .map(|e| self.resolve_type_expr(e, type_params))
                    .collect(),
            ),
            TypeExprKind::Function { params, ret } => Type::Function {
                params: params
                    .iter()
                    .map(|p| self.resolve_type_expr(p, type_params))
                    .collect(),
                ret: Box::new(self.resolve_type_expr(ret, type_params)),
            },
        }
    }

    fn collect_top_level(&mut self, program: &Program) {
        // First pass: register type names (classes, interfaces, enums, aliases)
        for item in &program.items {
            match item {
                Item::Class(c) => {
                    if self.classes.contains_key(&c.name) {
                        self.diagnostics.push(Diagnostic::error(
                            DiagnosticKind::Semantic,
                            "E3001",
                            format!("Duplicate class declaration `{}`.", c.name),
                            c.span,
                        ));
                    } else {
                        self.classes.insert(
                            c.name.clone(),
                            ClassInfo {
                                name: c.name.clone(),
                                type_params: c.type_params.clone(),
                                base: None,
                                interfaces: Vec::new(),
                                is_abstract: c.is_abstract,
                                fields: HashMap::new(),
                                methods: HashMap::new(),
                                def_span: c.span,
                            },
                        );
                    }
                }
                Item::Interface(i) => {
                    self.interfaces.insert(
                        i.name.clone(),
                        InterfaceInfo {
                            name: i.name.clone(),
                            methods: HashMap::new(),
                            def_span: i.span,
                        },
                    );
                }
                Item::Enum(e) => {
                    self.enums.insert(
                        e.name.clone(),
                        EnumInfo {
                            name: e.name.clone(),
                            variants: HashMap::new(),
                            def_span: e.span,
                        },
                    );
                }
                _ => {}
            }
        }

        // Second pass: resolve signatures, aliases, class fields/methods, imports
        for item in &program.items {
            match item {
                Item::TypeAlias(ta) => {
                    let target = self.resolve_type_expr(&ta.target, &ta.type_params);
                    self.type_aliases.insert(ta.name.clone(), target);
                }
                Item::Import(imp) => match imp {
                    ImportDecl::Module { path, alias, span } => {
                        let full = path.join(".");
                        let bind_name = alias
                            .clone()
                            .unwrap_or_else(|| path.last().unwrap().clone());
                        self.imported_modules
                            .insert(bind_name.clone(), full.clone());
                        self.define_symbol(SymbolInfo {
                            name: bind_name,
                            ty: Type::Module(full),
                            is_const: true,
                            def_span: *span,
                            kind: SymbolKind::Module,
                        });
                    }
                    ImportDecl::From { path, names, span } => {
                        let full = path.join(".");
                        for n in names {
                            let ty = self
                                .stdlib_modules
                                .get(&full)
                                .and_then(|m| m.get(n))
                                .map(|sig| Type::Function {
                                    params: sig.params.iter().map(|(_, t, _)| t.clone()).collect(),
                                    ret: Box::new(sig.ret.clone()),
                                })
                                .unwrap_or(Type::Any);
                            if let Some(sig) = self
                                .stdlib_modules
                                .get(&full)
                                .and_then(|m| m.get(n))
                                .cloned()
                            {
                                self.functions.insert(n.clone(), sig);
                            }
                            self.define_symbol(SymbolInfo {
                                name: n.clone(),
                                ty,
                                is_const: true,
                                def_span: *span,
                                kind: SymbolKind::Function,
                            });
                        }
                    }
                },
                Item::Function(f) => {
                    if self.functions.contains_key(&f.name) {
                        self.diagnostics.push(Diagnostic::error(
                            DiagnosticKind::Semantic,
                            "E3002",
                            format!("Duplicate function declaration `{}`.", f.name),
                            f.span,
                        ));
                    } else {
                        let sig = self.build_fn_sig(f, &f.type_params);
                        let fty = Type::Function {
                            params: sig.params.iter().map(|(_, t, _)| t.clone()).collect(),
                            ret: Box::new(sig.ret.clone()),
                        };
                        self.functions.insert(f.name.clone(), sig);
                        self.define_symbol(SymbolInfo {
                            name: f.name.clone(),
                            ty: fty,
                            is_const: true,
                            def_span: f.span,
                            kind: SymbolKind::Function,
                        });
                    }
                }
                Item::Class(c) => {
                    let base = c.base.as_ref().and_then(|b| match &b.kind {
                        TypeExprKind::Named { name, .. } => Some(name.clone()),
                        _ => None,
                    });
                    let ifaces: Vec<String> = c
                        .interfaces
                        .iter()
                        .filter_map(|i| match &i.kind {
                            TypeExprKind::Named { name, .. } => Some(name.clone()),
                            _ => None,
                        })
                        .collect();
                    let mut fields = HashMap::new();
                    for f in &c.fields {
                        let fty =
                            f.ty.as_ref()
                                .map(|t| self.resolve_type_expr(t, &c.type_params))
                                .unwrap_or(Type::Any);
                        fields.insert(f.name.clone(), (fty, f.visibility, f.span));
                    }
                    let mut methods = HashMap::new();
                    for m in &c.methods {
                        let mut tp = c.type_params.clone();
                        tp.extend(m.type_params.iter().cloned());
                        let sig = self.build_fn_sig(m, &tp);
                        methods.insert(m.name.clone(), sig);
                    }
                    if let Some(info) = self.classes.get_mut(&c.name) {
                        info.base = base;
                        info.interfaces = ifaces;
                        info.fields = fields;
                        info.methods = methods;
                    }
                    self.define_symbol(SymbolInfo {
                        name: c.name.clone(),
                        ty: Type::Class {
                            name: c.name.clone(),
                            type_args: Vec::new(),
                        },
                        is_const: true,
                        def_span: c.span,
                        kind: SymbolKind::Class,
                    });
                }
                Item::Interface(i) => {
                    let mut methods = HashMap::new();
                    for m in &i.methods {
                        let mut params = Vec::new();
                        for p in &m.params {
                            let pt =
                                p.ty.as_ref()
                                    .map(|t| self.resolve_type_expr(t, &i.type_params))
                                    .unwrap_or(Type::Any);
                            params.push((p.name.clone(), pt, p.default.is_some()));
                        }
                        let ret = m
                            .return_type
                            .as_ref()
                            .map(|t| self.resolve_type_expr(t, &i.type_params))
                            .unwrap_or(Type::Nothing);
                        methods.insert(
                            m.name.clone(),
                            FunctionSig {
                                name: m.name.clone(),
                                type_params: Vec::new(),
                                params,
                                ret,
                                is_async: m.is_async,
                                is_static: false,
                                visibility: Visibility::Public,
                                def_span: m.span,
                            },
                        );
                    }
                    if let Some(info) = self.interfaces.get_mut(&i.name) {
                        info.methods = methods;
                    }
                    self.define_symbol(SymbolInfo {
                        name: i.name.clone(),
                        ty: Type::Interface {
                            name: i.name.clone(),
                            type_args: Vec::new(),
                        },
                        is_const: true,
                        def_span: i.span,
                        kind: SymbolKind::Interface,
                    });
                }
                Item::Enum(e) => {
                    let mut variants = HashMap::new();
                    for v in &e.variants {
                        let fts = v
                            .fields
                            .iter()
                            .map(|t| self.resolve_type_expr(t, &e.type_params))
                            .collect();
                        variants.insert(v.name.clone(), fts);
                    }
                    if let Some(info) = self.enums.get_mut(&e.name) {
                        info.variants = variants;
                    }
                    self.define_symbol(SymbolInfo {
                        name: e.name.clone(),
                        ty: Type::Enum {
                            name: e.name.clone(),
                            type_args: Vec::new(),
                        },
                        is_const: true,
                        def_span: e.span,
                        kind: SymbolKind::Enum,
                    });
                }
                _ => {}
            }
        }
    }

    fn build_fn_sig(&mut self, f: &FnDecl, type_params: &[String]) -> FunctionSig {
        let mut params = Vec::new();
        let mut names = HashSet::new();
        for p in &f.params {
            if !names.insert(&p.name) {
                self.diagnostics.push(Diagnostic::error(
                    DiagnosticKind::Semantic,
                    "E3011",
                    format!("Duplicate parameter `{}` in `{}`.", p.name, f.name),
                    p.span,
                ));
            }
            let pty =
                p.ty.as_ref()
                    .map(|t| self.resolve_type_expr(t, type_params))
                    .unwrap_or(Type::Any);
            params.push((p.name.clone(), pty, p.default.is_some()));
        }
        let ret = f
            .return_type
            .as_ref()
            .map(|t| self.resolve_type_expr(t, type_params))
            .unwrap_or(Type::Nothing);
        FunctionSig {
            name: f.name.clone(),
            type_params: f.type_params.clone(),
            params,
            ret,
            is_async: f.is_async,
            is_static: f.is_static,
            visibility: f.visibility,
            def_span: f.span,
        }
    }

    fn check_program(&mut self, program: &Program) {
        // Resolve inheritance after collecting every class, independent of file order.
        let declared = self.classes.clone();
        for info in self.classes.values_mut() {
            let mut seen = std::collections::HashSet::from([info.name.clone()]);
            let mut parent = info.base.as_ref();
            while let Some(name) = parent {
                if !seen.insert(name.clone()) {
                    self.diagnostics.push(Diagnostic::error(
                        DiagnosticKind::Type,
                        "E2030",
                        format!("Inheritance cycle through `{name}`."),
                        info.def_span,
                    ));
                    break;
                }
                let Some(base) = declared.get(name) else {
                    self.diagnostics.push(Diagnostic::error(
                        DiagnosticKind::Type,
                        "E2031",
                        format!("Unknown base class `{name}`."),
                        info.def_span,
                    ));
                    break;
                };
                for (key, field) in &base.fields {
                    info.fields
                        .entry(key.clone())
                        .or_insert_with(|| field.clone());
                }
                for (key, method) in &base.methods {
                    info.methods
                        .entry(key.clone())
                        .or_insert_with(|| method.clone());
                }
                parent = base.base.as_ref();
            }
        }
        for item in &program.items {
            match item {
                Item::Constant(c) => self.check_constant(c),
                Item::Function(f) => self.check_fn(f, None),
                Item::Class(c) => self.check_class(c),
                Item::Stmt(s) => self.check_stmt(s),
                Item::Import(_) | Item::Interface(_) | Item::Enum(_) | Item::TypeAlias(_) => {}
            }
        }
    }

    fn check_constant(&mut self, c: &ConstantDecl) {
        if self.lookup(&c.name).is_some() {
            self.diagnostics.push(Diagnostic::error(
                DiagnosticKind::Semantic,
                "E3003",
                format!("Duplicate declaration of constant `{}`.", c.name),
                c.span,
            ));
        }
        let val_ty = self.check_expr(&c.value);
        let final_ty = if let Some(ref ann) = c.ty {
            let ann_ty = self.resolve_type_expr(ann, &[]);
            if !val_ty.is_assignable_to(&ann_ty) {
                self.diagnostics.push(Diagnostic::error(
                    DiagnosticKind::Type,
                    "E2002",
                    format!(
                        "Constant `{}` is declared as `{}`, but initialized with `{}`.",
                        c.name, ann_ty, val_ty
                    ),
                    c.value.span,
                ));
            }
            ann_ty
        } else {
            val_ty
        };
        self.define_symbol(SymbolInfo {
            name: c.name.clone(),
            ty: final_ty,
            is_const: true,
            def_span: c.span,
            kind: SymbolKind::Constant,
        });
    }

    fn check_class(&mut self, c: &ClassDecl) {
        self.current_class = Some(c.name.clone());
        // Verify interface conformance
        let iface_names = self
            .classes
            .get(&c.name)
            .map(|ci| ci.interfaces.clone())
            .unwrap_or_default();
        for iname in iface_names {
            if let Some(iface) = self.interfaces.get(&iname).cloned() {
                for mname in iface.methods.keys() {
                    let has = self
                        .classes
                        .get(&c.name)
                        .is_some_and(|ci| ci.methods.contains_key(mname));
                    if !has && !c.is_abstract {
                        self.diagnostics.push(Diagnostic::error(
                            DiagnosticKind::Type,
                            "E2020",
                            format!(
                                "Class `{}` implements interface `{}`, but is missing method `{}`.",
                                c.name, iname, mname
                            ),
                            c.span,
                        ));
                    }
                }
            }
        }

        for field in &c.fields {
            if let Some(default) = &field.default {
                let actual = self.check_expr(default);
                if let Some((expected, _, _)) = self
                    .classes
                    .get(&c.name)
                    .and_then(|ci| ci.fields.get(&field.name))
                {
                    if !actual.is_assignable_to(expected) {
                        self.diagnostics.push(Diagnostic::error(
                            DiagnosticKind::Type,
                            "E2004",
                            format!(
                                "Field `{}` expects `{expected}`, got `{actual}`.",
                                field.name
                            ),
                            default.span,
                        ));
                    }
                }
            }
        }
        for m in &c.methods {
            self.check_fn(m, Some(&c.name));
        }
        self.current_class = None;
    }

    fn check_fn(&mut self, f: &FnDecl, class_name: Option<&str>) {
        self.push_scope();
        let mut type_params = f.type_params.clone();
        if let Some(cname) = class_name {
            if let Some(class) = self.classes.get(cname) {
                type_params.extend(class.type_params.iter().cloned());
            }
            self.define_symbol(SymbolInfo {
                name: "self".to_string(),
                ty: Type::Class {
                    name: cname.to_string(),
                    type_args: Vec::new(),
                },
                is_const: true,
                def_span: f.span,
                kind: SymbolKind::Parameter,
            });
        }
        for p in &f.params {
            let pty =
                p.ty.as_ref()
                    .map(|t| self.resolve_type_expr(t, &type_params))
                    .unwrap_or(Type::Any);
            if let Some(ref def) = p.default {
                let dty = self.check_expr(def);
                if p.ty.is_some() && !dty.is_assignable_to(&pty) {
                    self.diagnostics.push(Diagnostic::error(
                        DiagnosticKind::Type,
                        "E2003",
                        format!(
                            "Default value for parameter `{}` has type `{}`, expected `{}`.",
                            p.name, dty, pty
                        ),
                        def.span,
                    ));
                }
            }
            self.define_symbol(SymbolInfo {
                name: p.name.clone(),
                ty: pty,
                is_const: false,
                def_span: p.span,
                kind: SymbolKind::Parameter,
            });
        }

        let prev_ret = self.current_return_type.clone();
        let ret_ty = f
            .return_type
            .as_ref()
            .map(|t| self.resolve_type_expr(t, &type_params))
            .unwrap_or(Type::Nothing);
        self.current_return_type = Some(ret_ty);

        for s in &f.body {
            self.check_stmt(s);
        }

        self.current_return_type = prev_ret;
        self.pop_scope();
    }

    fn check_stmt(&mut self, stmt: &Stmt) {
        match &stmt.kind {
            StmtKind::Say(e) => {
                self.check_expr(e);
            }
            StmtKind::Constant(c) => self.check_constant(c),
            StmtKind::VarDecl { name, ty, value } => {
                let val_ty = self.check_expr(value);
                let final_ty = if let Some(ann) = ty {
                    let ann_ty = self.resolve_type_expr(ann, &[]);
                    if !val_ty.is_assignable_to(&ann_ty) {
                        self.diagnostics.push(Diagnostic::error(
                            DiagnosticKind::Type,
                            "E2004",
                            format!(
                                "Cannot initialize `{}` (type `{}`) with a value of type `{}`.",
                                name, ann_ty, val_ty
                            ),
                            value.span,
                        ));
                    }
                    ann_ty
                } else {
                    val_ty
                };
                self.define_symbol(SymbolInfo {
                    name: name.clone(),
                    ty: final_ty,
                    is_const: false,
                    def_span: stmt.span,
                    kind: SymbolKind::Variable,
                });
            }
            StmtKind::Assign { target, op, value } => {
                let val_ty = self.check_expr(value);
                match &target.kind {
                    ExprKind::Ident(name) => {
                        if matches!(op, AssignOp::Assign) {
                            if let Some(existing) = self.lookup(name).cloned() {
                                self.references.push(ReferenceInfo {
                                    name: name.clone(),
                                    span: target.span,
                                    def_span: existing.def_span,
                                });
                                if existing.is_const {
                                    self.diagnostics.push(Diagnostic::error(
                                        DiagnosticKind::Semantic,
                                        "E3004",
                                        format!("Cannot reassign constant `{}`.", name),
                                        target.span,
                                    ));
                                } else if !val_ty.is_assignable_to(&existing.ty) {
                                    self.diagnostics.push(
                                        Diagnostic::error(
                                            DiagnosticKind::Type,
                                            "E2005",
                                            format!(
                                                "Cannot assign `{}` to variable `{}` because its type is `{}`.",
                                                val_ty, name, existing.ty
                                            ),
                                            value.span,
                                        )
                                        .with_suggestion(format!(
                                            "If `{}` should hold multiple types, declare it as `{}: any = ...`.",
                                            name, name
                                        )),
                                    );
                                }
                                self.record_expr_type(target.span, existing.ty);
                            } else {
                                // Implicit variable declaration on first `x = expr`
                                self.record_expr_type(target.span, val_ty.clone());
                                self.define_symbol(SymbolInfo {
                                    name: name.clone(),
                                    ty: val_ty,
                                    is_const: false,
                                    def_span: target.span,
                                    kind: SymbolKind::Variable,
                                });
                            }
                        } else {
                            // Compound assignment `+=`, `-=`, etc.
                            let lhs_ty = self.check_expr(target);
                            if let Some(sym) = self.lookup(name) {
                                if sym.is_const {
                                    self.diagnostics.push(Diagnostic::error(
                                        DiagnosticKind::Semantic,
                                        "E3004",
                                        format!("Cannot modify constant `{}`.", name),
                                        target.span,
                                    ));
                                }
                            }
                            if !lhs_ty.is_numeric() || !val_ty.is_numeric() {
                                if !(matches!(op, AssignOp::AddAssign)
                                    && lhs_ty == Type::Text
                                    && val_ty == Type::Text)
                                {
                                    self.diagnostics.push(Diagnostic::error(
                                        DiagnosticKind::Type,
                                        "E2006",
                                        format!(
                                            "Operator cannot be applied to `{}` and `{}`.",
                                            lhs_ty, val_ty
                                        ),
                                        stmt.span,
                                    ));
                                }
                            }
                        }
                    }
                    ExprKind::Member { object, member, .. } => {
                        let obj_ty = self.check_expr(object);
                        if matches!(object.kind, ExprKind::SelfRef) {
                            if let Some(cname) = self.current_class.clone() {
                                if let Some(ci) = self.classes.get_mut(&cname) {
                                    ci.fields.entry(member.clone()).or_insert((
                                        val_ty.clone(),
                                        Visibility::Public,
                                        target.span,
                                    ));
                                }
                            }
                        }
                        if let Type::Class { name, .. } = obj_ty {
                            if let Some(ci) = self.classes.get(&name) {
                                if let Some((fty, vis, _)) = ci.fields.get(member) {
                                    if *vis == Visibility::Private
                                        && self.current_class.as_deref() != Some(name.as_str())
                                    {
                                        self.diagnostics.push(Diagnostic::error(
                                            DiagnosticKind::Semantic,
                                            "E3005",
                                            format!(
                                                "Field `{}` on class `{}` is private.",
                                                member, name
                                            ),
                                            target.span,
                                        ));
                                    }
                                    if !val_ty.is_assignable_to(fty) {
                                        self.diagnostics.push(Diagnostic::error(
                                            DiagnosticKind::Type,
                                            "E2005",
                                            format!(
                                                "Cannot assign `{}` to field `{}.{}` of type `{}`.",
                                                val_ty, name, member, fty
                                            ),
                                            value.span,
                                        ));
                                    }
                                }
                            }
                        }
                    }
                    ExprKind::Index { object, index } => {
                        let obj_ty = self.check_expr(object);
                        let idx_ty = self.check_expr(index);
                        match obj_ty {
                            Type::List(elem) => {
                                if idx_ty != Type::Integer && idx_ty != Type::Any {
                                    self.diagnostics.push(Diagnostic::error(
                                        DiagnosticKind::Type,
                                        "E2007",
                                        format!("List index must be `integer`, got `{}`.", idx_ty),
                                        index.span,
                                    ));
                                }
                                if !val_ty.is_assignable_to(&elem) {
                                    self.diagnostics.push(Diagnostic::error(
                                        DiagnosticKind::Type,
                                        "E2007",
                                        format!("Cannot store `{}` in `list<{}>`.", val_ty, elem),
                                        value.span,
                                    ));
                                }
                            }
                            Type::Map(k, v) => {
                                if !idx_ty.is_assignable_to(&k) {
                                    self.diagnostics.push(Diagnostic::error(
                                        DiagnosticKind::Type,
                                        "E2007",
                                        format!("Map key must be `{}`, got `{}`.", k, idx_ty),
                                        index.span,
                                    ));
                                }
                                if !val_ty.is_assignable_to(&v) {
                                    self.diagnostics.push(Diagnostic::error(
                                        DiagnosticKind::Type,
                                        "E2007",
                                        format!("Map value must be `{}`, got `{}`.", v, val_ty),
                                        value.span,
                                    ));
                                }
                            }
                            _ => {}
                        }
                    }
                    _ => {
                        self.diagnostics.push(Diagnostic::error(
                            DiagnosticKind::Syntax,
                            "E1110",
                            "Invalid assignment target.",
                            target.span,
                        ));
                    }
                }
            }
            StmtKind::If {
                cond,
                then_body,
                elifs,
                else_body,
            } => {
                let cty = self.check_expr(cond);
                self.expect_boolean(&cty, cond.span, "if condition");
                self.push_scope();
                for s in then_body {
                    self.check_stmt(s);
                }
                self.pop_scope();
                for el in elifs {
                    let ety = self.check_expr(&el.cond);
                    self.expect_boolean(&ety, el.cond.span, "elif condition");
                    self.push_scope();
                    for s in &el.body {
                        self.check_stmt(s);
                    }
                    self.pop_scope();
                }
                if let Some(eb) = else_body {
                    self.push_scope();
                    for s in eb {
                        self.check_stmt(s);
                    }
                    self.pop_scope();
                }
            }
            StmtKind::While { cond, body } => {
                let cty = self.check_expr(cond);
                self.expect_boolean(&cty, cond.span, "while condition");
                self.loop_depth += 1;
                self.push_scope();
                for s in body {
                    self.check_stmt(s);
                }
                self.pop_scope();
                self.loop_depth -= 1;
            }
            StmtKind::Repeat { count, body } => {
                let cty = self.check_expr(count);
                if cty != Type::Integer && cty != Type::Any && cty != Type::Unknown {
                    self.diagnostics.push(Diagnostic::error(
                        DiagnosticKind::Type,
                        "E2008",
                        format!("`repeat` count must be an `integer`, got `{}`.", cty),
                        count.span,
                    ));
                }
                self.loop_depth += 1;
                self.push_scope();
                for s in body {
                    self.check_stmt(s);
                }
                self.pop_scope();
                self.loop_depth -= 1;
            }
            StmtKind::For { var, iter, body } => {
                let ity = self.check_expr(iter);
                let elem_ty = match ity {
                    Type::List(t) | Type::Set(t) => *t,
                    Type::Text => Type::Char,
                    Type::Map(k, _) => *k,
                    Type::Any => Type::Any,
                    Type::Unknown => Type::Unknown,
                    other => {
                        self.diagnostics.push(Diagnostic::error(
                            DiagnosticKind::Type,
                            "E2009",
                            format!("Cannot iterate over `{}` in `for` loop.", other),
                            iter.span,
                        ));
                        Type::Unknown
                    }
                };
                self.loop_depth += 1;
                self.push_scope();
                self.define_symbol(SymbolInfo {
                    name: var.clone(),
                    ty: elem_ty,
                    is_const: false,
                    def_span: stmt.span,
                    kind: SymbolKind::Variable,
                });
                for s in body {
                    self.check_stmt(s);
                }
                self.pop_scope();
                self.loop_depth -= 1;
            }
            StmtKind::Match { subject, arms } => {
                let subj_ty = self.check_expr(subject);
                for arm in arms {
                    self.push_scope();
                    self.bind_pattern(&arm.pattern, &subj_ty);
                    for s in &arm.body {
                        self.check_stmt(s);
                    }
                    self.pop_scope();
                }
            }
            StmtKind::Try {
                try_body,
                catch_var,
                catch_body,
                finally_body,
            } => {
                self.push_scope();
                for s in try_body {
                    self.check_stmt(s);
                }
                self.pop_scope();
                if let Some(cb) = catch_body {
                    self.push_scope();
                    if let Some(var) = catch_var {
                        self.define_symbol(SymbolInfo {
                            name: var.clone(),
                            ty: Type::ErrorType,
                            is_const: true,
                            def_span: stmt.span,
                            kind: SymbolKind::Variable,
                        });
                    }
                    for s in cb {
                        self.check_stmt(s);
                    }
                    self.pop_scope();
                }
                if let Some(fb) = finally_body {
                    self.push_scope();
                    for s in fb {
                        self.check_stmt(s);
                    }
                    self.pop_scope();
                }
            }
            StmtKind::Return(opt_expr) => {
                let rty = opt_expr
                    .as_ref()
                    .map(|e| self.check_expr(e))
                    .unwrap_or(Type::Nothing);
                if let Some(expected) = &self.current_return_type {
                    if !rty.is_assignable_to(expected) {
                        self.diagnostics.push(Diagnostic::error(
                            DiagnosticKind::Type,
                            "E2011",
                            format!("Function returns `{}`, but expected `{}`.", rty, expected),
                            stmt.span,
                        ));
                    }
                } else {
                    self.diagnostics.push(Diagnostic::error(
                        DiagnosticKind::Semantic,
                        "E3006",
                        "`return` can only be used inside a function.",
                        stmt.span,
                    ));
                }
            }
            StmtKind::Throw(e) => {
                self.check_expr(e);
            }
            StmtKind::Break | StmtKind::Continue => {
                if self.loop_depth == 0 {
                    self.diagnostics.push(Diagnostic::error(
                        DiagnosticKind::Semantic,
                        "E3007",
                        "`break` or `continue` can only be used inside a loop.",
                        stmt.span,
                    ));
                }
            }
            StmtKind::Unsafe(body) => {
                self.unsafe_depth += 1;
                self.push_scope();
                for s in body {
                    self.check_stmt(s);
                }
                self.pop_scope();
                self.unsafe_depth -= 1;
            }
            StmtKind::Function(f) => {
                let sig = self.build_fn_sig(f, &f.type_params);
                let fty = Type::Function {
                    params: sig.params.iter().map(|(_, t, _)| t.clone()).collect(),
                    ret: Box::new(sig.ret.clone()),
                };
                self.functions.insert(f.name.clone(), sig);
                self.define_symbol(SymbolInfo {
                    name: f.name.clone(),
                    ty: fty,
                    is_const: true,
                    def_span: f.span,
                    kind: SymbolKind::Function,
                });
                self.check_fn(f, None);
            }
            StmtKind::Expr(e) => {
                self.check_expr(e);
            }
        }
    }

    fn bind_pattern(&mut self, pattern: &Pattern, subj_ty: &Type) {
        match pattern {
            Pattern::Wildcard(_) => {}
            Pattern::Literal(e) => {
                self.check_expr(e);
            }
            Pattern::Binding(name, sp) => {
                self.define_symbol(SymbolInfo {
                    name: name.clone(),
                    ty: subj_ty.clone(),
                    is_const: true,
                    def_span: *sp,
                    kind: SymbolKind::Variable,
                });
            }
            Pattern::Variant { subpatterns, .. } => {
                for sub in subpatterns {
                    self.bind_pattern(sub, &Type::Any);
                }
            }
        }
    }

    fn expect_boolean(&mut self, ty: &Type, span: Span, context: &str) {
        if *ty != Type::Boolean && *ty != Type::Any && *ty != Type::Unknown {
            self.diagnostics.push(Diagnostic::error(
                DiagnosticKind::Type,
                "E2012",
                format!("Expected `boolean` in {}, found `{}`.", context, ty),
                span,
            ));
        }
    }

    fn check_expr(&mut self, expr: &Expr) -> Type {
        let ty = match &expr.kind {
            ExprKind::Int(_) => Type::Integer,
            ExprKind::Float(_) => Type::Decimal,
            ExprKind::Bool(_) => Type::Boolean,
            ExprKind::Text(_) => Type::Text,
            ExprKind::InterpText(parts) => {
                for p in parts {
                    if let InterpPart::Expr(e) = p {
                        self.check_expr(e);
                    }
                }
                Type::Text
            }
            ExprKind::Char(_) => Type::Char,
            ExprKind::Nothing => Type::Nothing,
            ExprKind::SelfRef => {
                if let Some(sym) = self.lookup("self") {
                    sym.ty.clone()
                } else {
                    self.diagnostics.push(Diagnostic::error(
                        DiagnosticKind::Semantic,
                        "E3008",
                        "`self` can only be used inside a class method.",
                        expr.span,
                    ));
                    Type::Unknown
                }
            }
            ExprKind::SuperRef => {
                match self
                    .current_class
                    .as_ref()
                    .and_then(|name| self.classes.get(name))
                    .and_then(|class| class.base.clone())
                {
                    Some(name) => Type::Class {
                        name,
                        type_args: vec![],
                    },
                    None => {
                        self.diagnostics.push(Diagnostic::error(
                            DiagnosticKind::Type,
                            "E2032",
                            "super requires a base class.",
                            expr.span,
                        ));
                        Type::Unknown
                    }
                }
            }
            ExprKind::Ask(prompt) => {
                let pty = self.check_expr(prompt);
                if pty != Type::Text && pty != Type::Any && pty != Type::Unknown {
                    self.diagnostics.push(Diagnostic::error(
                        DiagnosticKind::Type,
                        "E2013",
                        format!("`ask` prompt must be `text`, got `{}`.", pty),
                        prompt.span,
                    ));
                }
                Type::Text
            }
            ExprKind::Ident(name) => {
                if let Some(sym) = self.lookup(name).cloned() {
                    self.references.push(ReferenceInfo {
                        name: name.clone(),
                        span: expr.span,
                        def_span: sym.def_span,
                    });
                    sym.ty
                } else if self.stdlib_modules.contains_key(name) {
                    Type::Module(name.clone())
                } else {
                    let suggestion = self.find_closest_name(name);
                    let mut d = Diagnostic::error(
                        DiagnosticKind::Semantic,
                        "E3009",
                        format!("Undefined variable or symbol `{}`.", name),
                        expr.span,
                    );
                    if let Some(s) = suggestion {
                        d = d.with_suggestion(format!("Did you mean `{}`?", s));
                    }
                    self.diagnostics.push(d);
                    Type::Unknown
                }
            }
            ExprKind::List(items) => {
                if items.is_empty() {
                    Type::List(Box::new(Type::Unknown))
                } else {
                    let first = self.check_expr(&items[0]);
                    let mut unified = first;
                    for item in &items[1..] {
                        let t = self.check_expr(item);
                        if t != unified && unified != Type::Any {
                            if (unified == Type::Integer && t == Type::Decimal)
                                || (unified == Type::Decimal && t == Type::Integer)
                            {
                                unified = Type::Decimal;
                            } else {
                                unified = Type::Any;
                            }
                        }
                    }
                    Type::List(Box::new(unified))
                }
            }
            ExprKind::Tuple(items) => {
                let ts = items.iter().map(|i| self.check_expr(i)).collect();
                Type::Tuple(ts)
            }
            ExprKind::Set(items) => {
                if items.is_empty() {
                    Type::Set(Box::new(Type::Unknown))
                } else {
                    let first = self.check_expr(&items[0]);
                    for item in &items[1..] {
                        self.check_expr(item);
                    }
                    Type::Set(Box::new(first))
                }
            }
            ExprKind::Map(entries) => {
                if entries.is_empty() {
                    Type::Map(Box::new(Type::Unknown), Box::new(Type::Unknown))
                } else {
                    let k0 = self.check_expr(&entries[0].0);
                    let mut v0 = self.check_expr(&entries[0].1);
                    for (k, v) in &entries[1..] {
                        self.check_expr(k);
                        let vt = self.check_expr(v);
                        if vt != v0 {
                            v0 = Type::Any;
                        }
                    }
                    Type::Map(Box::new(k0), Box::new(v0))
                }
            }
            ExprKind::Unary { op, operand } => {
                let t = self.check_expr(operand);
                match op {
                    UnOp::Neg | UnOp::Pos => {
                        if !t.is_numeric() && t != Type::Any && t != Type::Unknown {
                            self.diagnostics.push(Diagnostic::error(
                                DiagnosticKind::Type,
                                "E2014",
                                format!("Unary sign requires a number, got `{}`.", t),
                                operand.span,
                            ));
                        }
                        t
                    }
                    UnOp::Not => {
                        self.expect_boolean(&t, operand.span, "`not` expression");
                        Type::Boolean
                    }
                    UnOp::Await => t,
                }
            }
            ExprKind::Binary { left, op, right } => {
                let lt = self.check_expr(left);
                let rt = self.check_expr(right);
                self.check_binary_op(&lt, *op, &rt, left, right, expr.span)
            }
            ExprKind::Member {
                object,
                member,
                optional,
            } => {
                let obj_ty = self.check_expr(object);
                let inner_ty = match &obj_ty {
                    Type::Optional(inner) if *optional => inner.as_ref().clone(),
                    _ => obj_ty.clone(),
                };
                let res = match &inner_ty {
                    Type::Module(m) => {
                        if let Some(sig) =
                            self.stdlib_modules.get(m).and_then(|fns| fns.get(member))
                        {
                            Type::Function {
                                params: sig.params.iter().map(|(_, t, _)| t.clone()).collect(),
                                ret: Box::new(sig.ret.clone()),
                            }
                        } else {
                            self.diagnostics.push(Diagnostic::error(
                                DiagnosticKind::Semantic,
                                "E3010",
                                format!("Module `{}` has no member `{}`.", m, member),
                                expr.span,
                            ));
                            Type::Unknown
                        }
                    }
                    Type::ErrorType => match member.as_str() {
                        "message" => Type::Text,
                        "code" => Type::Integer,
                        _ => Type::Any,
                    },
                    Type::Class { name, .. } => {
                        if let Some(ci) = self.classes.get(name) {
                            if let Some((fty, vis, _)) = ci.fields.get(member) {
                                if *vis == Visibility::Private
                                    && self.current_class.as_deref() != Some(name.as_str())
                                {
                                    self.diagnostics.push(Diagnostic::error(
                                        DiagnosticKind::Semantic,
                                        "E3005",
                                        format!("Field `{}` of `{}` is private.", member, name),
                                        expr.span,
                                    ));
                                }
                                fty.clone()
                            } else if let Some(sig) = ci.methods.get(member) {
                                Type::Function {
                                    params: sig.params.iter().map(|(_, t, _)| t.clone()).collect(),
                                    ret: Box::new(sig.ret.clone()),
                                }
                            } else {
                                Type::Any
                            }
                        } else {
                            Type::Unknown
                        }
                    }
                    Type::Text => match member.as_str() {
                        "length" => Type::Integer,
                        "upper" | "lower" | "trim" => Type::Function {
                            params: vec![],
                            ret: Box::new(Type::Text),
                        },
                        _ => Type::Any,
                    },
                    Type::List(elem) => match member.as_str() {
                        "length" => Type::Integer,
                        "push" => Type::Function {
                            params: vec![*elem.clone()],
                            ret: Box::new(Type::Nothing),
                        },
                        "pop" => Type::Function {
                            params: vec![],
                            ret: elem.clone(),
                        },
                        _ => Type::Any,
                    },
                    Type::Any | Type::Unknown => Type::Any,
                    _ => Type::Any,
                };
                if *optional {
                    Type::Optional(Box::new(res))
                } else {
                    res
                }
            }
            ExprKind::Index { object, index } => {
                let obj_ty = self.check_expr(object);
                let idx_ty = self.check_expr(index);
                match obj_ty {
                    Type::List(elem) => {
                        if idx_ty != Type::Integer && idx_ty != Type::Any && idx_ty != Type::Unknown
                        {
                            self.diagnostics.push(Diagnostic::error(
                                DiagnosticKind::Type,
                                "E2007",
                                format!("List index must be `integer`, got `{}`.", idx_ty),
                                index.span,
                            ));
                        }
                        *elem
                    }
                    Type::Map(k, v) => {
                        if !idx_ty.is_assignable_to(&k) {
                            self.diagnostics.push(Diagnostic::error(
                                DiagnosticKind::Type,
                                "E2007",
                                format!("Map key must be `{}`, got `{}`.", k, idx_ty),
                                index.span,
                            ));
                        }
                        *v
                    }
                    Type::Text => {
                        if !idx_ty.is_assignable_to(&Type::Integer) {
                            self.diagnostics.push(Diagnostic::error(
                                DiagnosticKind::Type,
                                "E2007",
                                format!("Text index must be `integer`, got `{idx_ty}`."),
                                index.span,
                            ));
                        }
                        Type::Char
                    }
                    Type::Tuple(elems) => {
                        if let ExprKind::Int(i) = index.kind {
                            elems.get(i as usize).cloned().unwrap_or_else(|| {
                                self.diagnostics.push(Diagnostic::error(
                                    DiagnosticKind::Type,
                                    "E2007",
                                    format!("Tuple of length {} has no index {i}.", elems.len()),
                                    index.span,
                                ));
                                Type::Unknown
                            })
                        } else {
                            Type::Any
                        }
                    }
                    Type::Any | Type::Unknown => Type::Any,
                    other => {
                        self.diagnostics.push(Diagnostic::error(
                            DiagnosticKind::Type,
                            "E2015",
                            format!("Type `{}` does not support indexing.", other),
                            expr.span,
                        ));
                        Type::Unknown
                    }
                }
            }
            ExprKind::Slice { object, start, end } => {
                let obj_ty = self.check_expr(object);
                if !matches!(
                    obj_ty,
                    Type::Text | Type::List(_) | Type::Any | Type::Unknown
                ) {
                    self.diagnostics.push(Diagnostic::error(
                        DiagnosticKind::Type,
                        "E2015",
                        format!("Type `{obj_ty}` does not support slicing."),
                        object.span,
                    ));
                }
                for bound in [start, end].into_iter().flatten() {
                    let ty = self.check_expr(bound);
                    if !ty.is_assignable_to(&Type::Integer) {
                        self.diagnostics.push(Diagnostic::error(
                            DiagnosticKind::Type,
                            "E2007",
                            format!("Slice bound must be `integer`, got `{ty}`."),
                            bound.span,
                        ));
                    }
                }
                obj_ty
            }
            ExprKind::Call { callee, args, .. } => {
                // Evaluate argument expressions
                let mut arg_types = Vec::new();
                for a in args {
                    arg_types.push((a.name.clone(), self.check_expr(&a.value), a.value.span));
                }

                // Class constructor call: `Student("Rizz", 22)`
                if let ExprKind::Ident(name) = &callee.kind {
                    if let Some(ci) = self.classes.get(name).cloned() {
                        if ci.is_abstract {
                            self.diagnostics.push(Diagnostic::error(
                                DiagnosticKind::Type,
                                "E2021",
                                format!("Cannot instantiate abstract class `{}`.", name),
                                expr.span,
                            ));
                        }
                        if let Some(init_sig) = ci.methods.get("init") {
                            self.check_call_against_sig(init_sig, &arg_types, expr.span);
                        }
                        let ty = Type::Class {
                            name: name.clone(),
                            type_args: Vec::new(),
                        };
                        self.record_expr_type(callee.span, ty.clone());
                        return self.record_expr_type(expr.span, ty);
                    }
                    if let Some(sig) = self.functions.get(name).cloned() {
                        self.check_call_against_sig(&sig, &arg_types, expr.span);
                        return self.record_expr_type(expr.span, sig.ret);
                    }
                }

                // Stdlib module call: `file.write(...)`
                if let ExprKind::Member { object, member, .. } = &callee.kind {
                    let obj_ty = self.check_expr(object);
                    if let Type::Class { ref name, .. } = obj_ty {
                        if let Some(sig) = self
                            .classes
                            .get(name)
                            .and_then(|ci| ci.methods.get(member))
                            .cloned()
                        {
                            if sig.visibility == Visibility::Private
                                && self.current_class.as_ref() != Some(name)
                            {
                                self.diagnostics.push(Diagnostic::error(
                                    DiagnosticKind::Semantic,
                                    "E3005",
                                    format!("Method `{member}` of `{name}` is private."),
                                    callee.span,
                                ));
                            }
                            self.check_call_against_sig(&sig, &arg_types, expr.span);
                            self.record_expr_type(
                                callee.span,
                                Type::Function {
                                    params: sig.params.iter().map(|(_, t, _)| t.clone()).collect(),
                                    ret: Box::new(sig.ret.clone()),
                                },
                            );
                            return self.record_expr_type(expr.span, sig.ret);
                        }
                    }
                    if let Type::Module(m) = obj_ty {
                        if let Some(sig) = self
                            .stdlib_modules
                            .get(&m)
                            .and_then(|fns| fns.get(member))
                            .cloned()
                        {
                            self.check_call_against_sig(&sig, &arg_types, expr.span);
                            return self.record_expr_type(expr.span, sig.ret);
                        }
                    }
                }

                let cty = self.check_expr(callee);
                match cty {
                    Type::Function { params, ret } => {
                        if arg_types.len() != params.len() {
                            self.diagnostics.push(Diagnostic::error(
                                DiagnosticKind::Type,
                                "E2016",
                                format!(
                                    "Expected {} argument(s), got {}.",
                                    params.len(),
                                    arg_types.len()
                                ),
                                expr.span,
                            ));
                        }
                        for ((_, aty, aspan), pty) in arg_types.iter().zip(params.iter()) {
                            if !aty.is_assignable_to(pty) {
                                self.diagnostics.push(Diagnostic::error(
                                    DiagnosticKind::Type,
                                    "E2017",
                                    format!("Expected argument of type `{}`, got `{}`.", pty, aty),
                                    *aspan,
                                ));
                            }
                        }
                        *ret
                    }
                    Type::Any | Type::Unknown => Type::Any,
                    other => {
                        self.diagnostics.push(Diagnostic::error(
                            DiagnosticKind::Type,
                            "E2018",
                            format!("Value of type `{}` is not callable.", other),
                            callee.span,
                        ));
                        Type::Unknown
                    }
                }
            }
            ExprKind::Lambda { params, body } => {
                self.push_scope();
                let mut ptypes = Vec::new();
                for p in params {
                    let pty =
                        p.ty.as_ref()
                            .map(|t| self.resolve_type_expr(t, &[]))
                            .unwrap_or(Type::Any);
                    ptypes.push(pty.clone());
                    self.define_symbol(SymbolInfo {
                        name: p.name.clone(),
                        ty: pty,
                        is_const: false,
                        def_span: p.span,
                        kind: SymbolKind::Parameter,
                    });
                }
                let rty = self.check_expr(body);
                self.pop_scope();
                Type::Function {
                    params: ptypes,
                    ret: Box::new(rty),
                }
            }
            ExprKind::IfExpr {
                cond,
                then_expr,
                else_expr,
            } => {
                let cty = self.check_expr(cond);
                self.expect_boolean(&cty, cond.span, "conditional expression");
                let tt = self.check_expr(then_expr);
                let et = self.check_expr(else_expr);
                if tt == et { tt } else { Type::Any }
            }
        };
        self.record_expr_type(expr.span, ty)
    }

    fn check_call_against_sig(
        &mut self,
        sig: &FunctionSig,
        args: &[(Option<String>, Type, Span)],
        call_span: Span,
    ) {
        let min_args = sig.params.iter().filter(|(_, _, has_def)| !has_def).count();
        let max_args = sig.params.len();
        if args.len() < min_args || args.len() > max_args {
            self.diagnostics.push(Diagnostic::error(
                DiagnosticKind::Type,
                "E2016",
                format!(
                    "Function `{}` expects {} to {} argument(s), got {}.",
                    sig.name,
                    min_args,
                    max_args,
                    args.len()
                ),
                call_span,
            ));
            return;
        }
        let mut used = HashSet::new();
        for (idx, (aname, aty, aspan)) in args.iter().enumerate() {
            let param_idx = if let Some(n) = aname {
                match sig.params.iter().position(|(pn, _, _)| pn == n) {
                    Some(pi) => pi,
                    None => {
                        self.diagnostics.push(Diagnostic::error(
                            DiagnosticKind::Type,
                            "E2019",
                            format!("Function `{}` has no parameter named `{}`.", sig.name, n),
                            *aspan,
                        ));
                        continue;
                    }
                }
            } else {
                idx
            };
            if !used.insert(param_idx) {
                self.diagnostics.push(Diagnostic::error(
                    DiagnosticKind::Type,
                    "E2019",
                    format!(
                        "Duplicate argument for parameter `{}`.",
                        sig.params[param_idx].0
                    ),
                    *aspan,
                ));
                continue;
            }
            let expected = &sig.params[param_idx].1;
            if !aty.is_assignable_to(expected) {
                self.diagnostics.push(Diagnostic::error(
                    DiagnosticKind::Type,
                    "E2017",
                    format!(
                        "Argument `{}` to `{}` expects `{}`, got `{}`.",
                        sig.params[param_idx].0, sig.name, expected, aty
                    ),
                    *aspan,
                ));
            }
        }
        for (idx, (name, _, optional)) in sig.params.iter().enumerate() {
            if !optional && !used.contains(&idx) {
                self.diagnostics.push(Diagnostic::error(
                    DiagnosticKind::Type,
                    "E2016",
                    format!("Missing required argument `{name}` for `{}`.", sig.name),
                    call_span,
                ));
            }
        }
    }

    fn check_binary_op(
        &mut self,
        lt: &Type,
        op: BinOp,
        rt: &Type,
        left: &Expr,
        right: &Expr,
        span: Span,
    ) -> Type {
        if *lt == Type::Unknown || *rt == Type::Unknown {
            return Type::Unknown;
        }
        match op {
            BinOp::Add => {
                if *lt == Type::Text && *rt == Type::Text {
                    Type::Text
                } else if (lt.is_numeric() && *rt == Type::Text)
                    || (*lt == Type::Text && rt.is_numeric())
                {
                    let suggestion = if lt.is_numeric() {
                        format!(
                            "say text({}) + {}",
                            expr_hint(left),
                            expr_hint_quoted(right)
                        )
                    } else {
                        format!(
                            "say {} + text({})",
                            expr_hint_quoted(left),
                            expr_hint(right)
                        )
                    };
                    self.diagnostics.push(
                        Diagnostic::error(
                            DiagnosticKind::Type,
                            "E2001",
                            "You cannot add a number and text directly.",
                            span,
                        )
                        .with_suggestion(suggestion),
                    );
                    Type::Unknown
                } else if lt.is_numeric() && rt.is_numeric() {
                    if *lt == Type::Decimal || *rt == Type::Decimal {
                        Type::Decimal
                    } else if *lt == Type::Number || *rt == Type::Number {
                        Type::Number
                    } else {
                        Type::Integer
                    }
                } else if *lt == Type::Any || *rt == Type::Any {
                    Type::Any
                } else {
                    self.diagnostics.push(Diagnostic::error(
                        DiagnosticKind::Type,
                        "E2001",
                        format!("Cannot add `{}` and `{}`.", lt, rt),
                        span,
                    ));
                    Type::Unknown
                }
            }
            BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Mod => {
                if lt.is_numeric() && rt.is_numeric() {
                    if *lt == Type::Decimal || *rt == Type::Decimal {
                        Type::Decimal
                    } else if *lt == Type::Number || *rt == Type::Number {
                        Type::Number
                    } else {
                        Type::Integer
                    }
                } else if *lt == Type::Any || *rt == Type::Any {
                    Type::Any
                } else {
                    self.diagnostics.push(Diagnostic::error(
                        DiagnosticKind::Type,
                        "E2001",
                        format!(
                            "Arithmetic operator requires numbers, got `{}` and `{}`.",
                            lt, rt
                        ),
                        span,
                    ));
                    Type::Unknown
                }
            }
            BinOp::Eq | BinOp::Ne | BinOp::Is => Type::Boolean,
            BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                if (lt.is_numeric() && rt.is_numeric())
                    || (*lt == Type::Text && *rt == Type::Text)
                    || (*lt == Type::Char && *rt == Type::Char)
                    || *lt == Type::Any
                    || *rt == Type::Any
                {
                    Type::Boolean
                } else {
                    self.diagnostics.push(Diagnostic::error(
                        DiagnosticKind::Type,
                        "E2001",
                        format!("Cannot compare `{}` and `{}`.", lt, rt),
                        span,
                    ));
                    Type::Boolean
                }
            }
            BinOp::And | BinOp::Or => {
                self.expect_boolean(lt, left.span, "logical operator");
                self.expect_boolean(rt, right.span, "logical operator");
                Type::Boolean
            }
            BinOp::In => Type::Boolean,
            BinOp::NullCoalesce => match lt {
                Type::Nothing => rt.clone(),
                Type::Optional(inner) => {
                    if !rt.is_assignable_to(inner) {
                        self.diagnostics.push(Diagnostic::error(
                            DiagnosticKind::Type,
                            "E2022",
                            format!("Fallback must be `{inner}`, got `{rt}`."),
                            right.span,
                        ));
                    }
                    *inner.clone()
                }
                _ => lt.clone(),
            },
        }
    }

    fn find_closest_name(&self, target: &str) -> Option<String> {
        let mut best: Option<(usize, String)> = None;
        for scope in &self.scopes {
            for k in scope.keys() {
                let d = levenshtein(target, k);
                if d <= 2 {
                    if best.as_ref().is_none_or(|(bd, _)| d < *bd) {
                        best = Some((d, k.clone()));
                    }
                }
            }
        }
        best.map(|(_, s)| s)
    }
}

fn expr_hint(e: &Expr) -> String {
    match &e.kind {
        ExprKind::Ident(s) => s.clone(),
        ExprKind::Int(i) => i.to_string(),
        ExprKind::Float(f) => f.to_string(),
        _ => "value".to_string(),
    }
}

fn expr_hint_quoted(e: &Expr) -> String {
    match &e.kind {
        ExprKind::Text(s) => format!("\"{}\"", s),
        ExprKind::Ident(s) => s.clone(),
        _ => "\"...\"".to_string(),
    }
}

// Name suggestions only need distances up to two edits. Keep one row and
// inspect the narrow diagonal band that can still yield a suggestion.
fn levenshtein(a: &str, b: &str) -> usize {
    let n = a.chars().count();
    let m = b.chars().count();
    if n.abs_diff(m) > 2 {
        return 3;
    }
    let b: Vec<_> = b.chars().collect();
    let mut row: Vec<_> = (0..=m).collect();
    for (i, c) in a.chars().enumerate() {
        let lo = i.saturating_sub(2);
        let hi = (i + 3).min(m);
        let mut diagonal = row[lo];
        row[lo] = if lo == 0 { i + 1 } else { 3 };
        for j in lo..hi {
            let old = row[j + 1];
            row[j + 1] = (old + 1)
                .min(row[j] + 1)
                .min(diagonal + usize::from(c != b[j]));
            diagonal = old;
        }
        if hi < m {
            row[hi + 1] = 3;
        }
    }
    row[m].min(3)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rlang_parser::parse;

    #[test]
    fn infers_types_and_rejects_mismatch() {
        let src = "age = 20\nage = \"Hello\"\n";
        let p = parse(src, 0);
        assert!(p.diagnostics.is_empty());
        let sem = analyze(&p.program);
        assert!(!sem.diagnostics.is_empty());
        assert!(sem.diagnostics[0].message.contains("integer"));
    }

    #[test]
    fn suggests_fix_for_number_plus_text() {
        let src = "age = 20\nsay age + \"years\"\n";
        let p = parse(src, 0);
        let sem = analyze(&p.program);
        assert!(!sem.diagnostics.is_empty());
        assert_eq!(sem.diagnostics[0].code, "E2001");
        assert!(
            sem.diagnostics[0]
                .suggestion
                .as_deref()
                .unwrap_or("")
                .contains("text(age)")
        );
    }

    #[test]
    fn allows_optional_and_any_and_generics() {
        let src = r#"numbers: list<integer> = [1, 2, 3]
username: text? = nothing
value: any = 100
value = "Hello"
"#;
        let p = parse(src, 0);
        let sem = analyze(&p.program);
        assert!(sem.diagnostics.is_empty(), "diags: {:?}", sem.diagnostics);
    }

    #[test]
    fn rejects_invalid_calls_and_fields() {
        for (source, code) in [
            ("make add(a, b = 1):\n    say a\nadd(b: 2)", "E2016"),
            ("make twice(x, x):\n    say x", "E3011"),
            ("class C:\n    x: integer = \"oops\"", "E2004"),
            (
                "class C:\n    x: integer\n    make init():\n        self.x = false",
                "E2005",
            ),
            ("class C:\n    make f(x):\n        say x\nC().f()", "E2016"),
            ("say \"text\"[true]", "E2007"),
            ("say (1, 2)[2]", "E2007"),
            ("say [1, 2][0:false]", "E2007"),
            ("x: integer? = nothing\nsay x ?? false", "E2022"),
        ] {
            let parsed = parse(source, 0);
            assert!(
                parsed.diagnostics.is_empty(),
                "{source}: {:?}",
                parsed.diagnostics
            );
            let checked = analyze(&parsed.program);
            assert!(
                checked.diagnostics.iter().any(|d| d.code == code),
                "{source}: {:?}",
                checked.diagnostics
            );
        }
    }

    #[test]
    fn checks_generic_method_params_and_named_defaults() {
        let parsed = parse(
            "class C<T>:\n    make echo(x: T) -> T:\n        return x\nmake show(a, b = 1):\n    say a\nshow(a: 2)",
            0,
        );
        assert!(parsed.diagnostics.is_empty());
        let checked = analyze(&parsed.program);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    }

    #[test]
    fn bounded_unicode_spelling_distance() {
        assert_eq!(levenshtein("café", "cafe"), 1);
        assert_eq!(levenshtein("abcd", "abXYcd"), 2);
        assert_eq!(levenshtein("abXYcd", "abcd"), 2);
        assert_eq!(levenshtein("ab", "xyz"), 3);
        assert_eq!(levenshtein(&"π".repeat(5000), &"π".repeat(5000)), 0);
    }
}
