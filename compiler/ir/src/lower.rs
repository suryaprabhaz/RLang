use crate::*;
use rlang_ast::*;
use rlang_diagnostics::Span;
use rlang_semantic::SemanticResult;
use rlang_types::Type;
use std::collections::HashMap;

pub struct LowerOptions {
    pub debug_hooks: bool,
}

impl Default for LowerOptions {
    fn default() -> Self {
        Self { debug_hooks: false }
    }
}

pub fn lower_program(program: &Program, sem: &SemanticResult, opts: &LowerOptions) -> IrModule {
    let mut lowerer = Lowerer {
        module: IrModule::new(),
        sem,
        opts,
        classes: HashMap::new(),
        fn_decls: HashMap::new(),
        synth_counter: 0,
    };
    lowerer.collect_decls(program);
    lowerer.lower_all(program);
    lowerer.module
}

#[derive(Clone)]
struct ClassLayout {
    id: i64,
    fields: Vec<String>,
    methods: HashMap<String, FnDecl>,
    base: Option<String>,
}

struct Lowerer<'a> {
    module: IrModule,
    sem: &'a SemanticResult,
    opts: &'a LowerOptions,
    classes: HashMap<String, ClassLayout>,
    fn_decls: HashMap<String, FnDecl>,
    synth_counter: usize,
}

// An inner lambda may use a local from its grandparent. Walk nested
// bodies as well, masking each lambda's own parameters as we descend.
fn free_names(
    expr: &Expr,
    bound: &mut Vec<String>,
    names: &mut std::collections::BTreeSet<String>,
) {
    use ExprKind::*;
    match &expr.kind {
        Ident(name) if !bound.contains(name) => {
            names.insert(name.clone());
        }
        SelfRef => {
            names.insert("self".into());
        }
        Lambda { params, body } => {
            let len = bound.len();
            bound.extend(params.iter().map(|p| p.name.clone()));
            free_names(body, bound, names);
            bound.truncate(len);
        }
        InterpText(parts) => {
            for part in parts {
                if let InterpPart::Expr(value) = part {
                    free_names(value, bound, names);
                }
            }
        }
        List(items) | Set(items) | Tuple(items) => {
            for item in items {
                free_names(item, bound, names);
            }
        }
        Map(entries) => {
            for (key, value) in entries {
                free_names(key, bound, names);
                free_names(value, bound, names);
            }
        }
        Ask(e) | Unary { operand: e, .. } | Member { object: e, .. } => free_names(e, bound, names),
        Binary { left, right, .. }
        | Index {
            object: left,
            index: right,
        } => {
            free_names(left, bound, names);
            free_names(right, bound, names);
        }
        Call { callee, args, .. } => {
            free_names(callee, bound, names);
            for arg in args {
                free_names(&arg.value, bound, names);
            }
        }
        Slice { object, start, end } => {
            free_names(object, bound, names);
            for index in start.iter().chain(end) {
                free_names(index, bound, names);
            }
        }
        IfExpr {
            cond,
            then_expr,
            else_expr,
        } => {
            for part in [cond, then_expr, else_expr] {
                free_names(part, bound, names);
            }
        }
        _ => {}
    }
}

#[derive(Clone)]
struct Cleanup {
    body: Vec<Stmt>,
    scopes: usize,
    loops: usize,
    catches: usize,
}

struct FnBuilder {
    statement: Span,
    cleanups: Vec<Cleanup>,
    name: String,
    params: Vec<(String, IrType)>,
    ret_ty: IrType,
    locals: Vec<IrLocal>,
    blocks: Vec<IrBlock>,
    cur_bb: BlockId,
    next_reg: usize,
    scopes: Vec<HashMap<String, (LocalSlot, Type)>>,
    loop_stack: Vec<(BlockId, BlockId)>, // (continue_bb, break_bb)
    catch_stack: Vec<BlockId>,
    propagate: Option<BlockId>,
    is_entry: bool,
}

impl FnBuilder {
    fn new(name: String, params: Vec<(String, IrType)>, ret_ty: IrType, is_entry: bool) -> Self {
        let entry = IrBlock {
            id: BlockId(0),
            insts: Vec::new(),
            term: IrTerm::Unreachable,
        };
        Self {
            name,
            params,
            ret_ty,
            locals: Vec::new(),
            blocks: vec![entry],
            statement: Span::default(),
            cur_bb: BlockId(0),
            next_reg: 0,
            scopes: vec![HashMap::new()],
            loop_stack: Vec::new(),
            catch_stack: Vec::new(),
            cleanups: Vec::new(),
            propagate: None,
            is_entry,
        }
    }

    fn fresh_reg(&mut self) -> Reg {
        let r = Reg(self.next_reg);
        self.next_reg += 1;
        r
    }

    fn new_block(&mut self) -> BlockId {
        let id = BlockId(self.blocks.len());
        self.blocks.push(IrBlock {
            id,
            insts: Vec::new(),
            term: IrTerm::Unreachable,
        });
        id
    }

    fn switch_to(&mut self, bb: BlockId) {
        self.cur_bb = bb;
    }

    fn is_terminated(&self) -> bool {
        !matches!(self.blocks[self.cur_bb.0].term, IrTerm::Unreachable)
    }

    fn emit(&mut self, inst: IrInst) {
        if !self.is_terminated() {
            self.blocks[self.cur_bb.0].insts.push(inst);
        }
    }

    fn terminate(&mut self, term: IrTerm) {
        if !self.is_terminated() {
            self.blocks[self.cur_bb.0].term = term;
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

    fn alloc_local(&mut self, name: &str, rlang_ty: Type) -> LocalSlot {
        let ir_ty = type_to_ir(&rlang_ty);
        let slot = LocalSlot(self.locals.len());
        self.locals.push(IrLocal {
            name: name.to_string(),
            ty: ir_ty,
        });
        if let Some(sc) = self.scopes.last_mut() {
            sc.insert(name.to_string(), (slot, rlang_ty));
        }
        slot
    }

    fn lookup_local(&self, name: &str) -> Option<(LocalSlot, Type)> {
        for sc in self.scopes.iter().rev() {
            if let Some(v) = sc.get(name) {
                return Some(v.clone());
            }
        }
        None
    }

    fn finish(self) -> IrFunction {
        IrFunction {
            name: self.name,
            params: self.params,
            ret_ty: self.ret_ty,
            locals: self.locals,
            blocks: self.blocks,
            next_reg: self.next_reg,
            is_entry: self.is_entry,
        }
    }
}

pub fn type_to_ir(ty: &Type) -> IrType {
    match ty {
        Type::Integer | Type::Char => IrType::I64,
        Type::Decimal | Type::Number => IrType::F64,
        Type::Boolean => IrType::Bool,
        Type::Nothing => IrType::I64, // represent nothing as 0i64 uniformly
        _ => IrType::Ptr,
    }
}

pub fn type_to_value_kind(ty: &Type) -> ValueKind {
    match ty {
        Type::Integer => ValueKind::Int,
        Type::Char => ValueKind::Char,
        Type::Decimal | Type::Number => ValueKind::Float,
        Type::Boolean => ValueKind::Bool,
        Type::Nothing => ValueKind::Nothing,
        _ => ValueKind::Ptr,
    }
}

impl<'a> Lowerer<'a> {
    fn collect_decls(&mut self, program: &Program) {
        let mut next_cid = 1i64;
        for item in &program.items {
            match item {
                Item::Function(f) => {
                    self.fn_decls.insert(f.name.clone(), f.clone());
                }
                Item::Class(c) => {
                    let mut fields: Vec<String> = c.fields.iter().map(|f| f.name.clone()).collect();
                    // Also discover `self.field = ...` assignments in methods
                    for m in &c.methods {
                        Self::collect_self_fields(&m.body, &mut fields);
                    }
                    let mut methods = HashMap::new();
                    for m in &c.methods {
                        methods.insert(m.name.clone(), m.clone());
                    }
                    let base = c.base.as_ref().and_then(|b| match &b.kind {
                        TypeExprKind::Named { name, .. } => Some(name.clone()),
                        _ => None,
                    });
                    self.classes.insert(
                        c.name.clone(),
                        ClassLayout {
                            id: next_cid,
                            fields,
                            methods,
                            base,
                        },
                    );
                    next_cid += 1;
                }
                _ => {}
            }
        }
        // Preserve inherited field offsets for methods compiled against a base.
        let declared = self.classes.clone();
        for layout in self.classes.values_mut() {
            let mut parent = layout.base.as_ref();
            let mut fields = layout.fields.clone();
            for _ in 0..declared.len() {
                let Some(base) = parent.and_then(|name| declared.get(name)) else {
                    break;
                };
                fields.retain(|name| !base.fields.contains(name));
                fields.splice(..0, base.fields.iter().cloned());
                parent = base.base.as_ref();
            }
            layout.fields = fields;
        }
    }

    fn owner(&self, class: &str, method: &str) -> Option<String> {
        let mut name = class;
        for _ in 0..self.classes.len() {
            let layout = self.classes.get(name)?;
            if layout.methods.contains_key(method) {
                return Some(name.to_owned());
            }
            name = layout.base.as_deref()?;
        }
        None
    }

    fn collect_self_fields(stmts: &[Stmt], fields: &mut Vec<String>) {
        for s in stmts {
            match &s.kind {
                StmtKind::Assign { target, .. } => {
                    if let ExprKind::Member { object, member, .. } = &target.kind {
                        if matches!(object.kind, ExprKind::SelfRef) && !fields.contains(member) {
                            fields.push(member.clone());
                        }
                    }
                }
                StmtKind::If {
                    then_body,
                    elifs,
                    else_body,
                    ..
                } => {
                    Self::collect_self_fields(then_body, fields);
                    for e in elifs {
                        Self::collect_self_fields(&e.body, fields);
                    }
                    if let Some(eb) = else_body {
                        Self::collect_self_fields(eb, fields);
                    }
                }
                StmtKind::While { body, .. }
                | StmtKind::Repeat { body, .. }
                | StmtKind::For { body, .. }
                | StmtKind::Unsafe(body) => Self::collect_self_fields(body, fields),
                _ => {}
            }
        }
    }

    fn lower_all(&mut self, program: &Program) {
        // Lower user functions
        let fns: Vec<FnDecl> = program
            .items
            .iter()
            .filter_map(|i| match i {
                Item::Function(f) => Some(f.clone()),
                _ => None,
            })
            .collect();
        for f in fns {
            self.lower_fn(&f, None);
        }

        // Lower class methods
        let classes: Vec<ClassDecl> = program
            .items
            .iter()
            .filter_map(|i| match i {
                Item::Class(c) => Some(c.clone()),
                _ => None,
            })
            .collect();
        for c in classes {
            for m in &c.methods {
                self.lower_fn(m, Some(&c.name));
            }
        }

        // Lower top-level constants and statements into `rlang_main`
        let mut main_fb = FnBuilder::new("rlang_main".to_string(), vec![], IrType::I64, true);
        for item in &program.items {
            match item {
                Item::Constant(c) => {
                    let (val, ty) = self.lower_expr(&mut main_fb, &c.value);
                    let slot = main_fb.alloc_local(&c.name, ty.clone());
                    main_fb.emit(IrInst::StoreLocal {
                        slot,
                        val,
                        ty: type_to_ir(&ty),
                    });
                }
                Item::Stmt(s) => self.lower_stmt(&mut main_fb, s),
                _ => {}
            }
        }
        main_fb.terminate(IrTerm::Return(Some(IrValue::ConstInt(0))));
        self.module.functions.push(main_fb.finish());
    }

    fn lower_fn(&mut self, f: &FnDecl, class_name: Option<&str>) {
        let fn_name = match class_name {
            Some(c) => format!("{}__{}", c, f.name),
            None => f.name.clone(),
        };

        let sig_opt = if let Some(c) = class_name {
            self.sem
                .classes
                .get(c)
                .and_then(|ci| ci.methods.get(&f.name))
        } else {
            self.sem.functions.get(&f.name)
        };

        let mut ir_params = Vec::new();
        let mut param_types = Vec::new();
        if let Some(cname) = class_name {
            ir_params.push(("self".to_string(), IrType::Ptr));
            param_types.push((
                "self".to_string(),
                Type::Class {
                    name: cname.to_string(),
                    type_args: Vec::new(),
                },
            ));
        }
        for (idx, p) in f.params.iter().enumerate() {
            let pty = sig_opt
                .and_then(|s| s.params.get(idx))
                .map(|(_, t, _)| t.clone())
                .unwrap_or(Type::Any);
            ir_params.push((p.name.clone(), type_to_ir(&pty)));
            param_types.push((p.name.clone(), pty));
        }

        let ret_rlang = sig_opt.map(|s| s.ret.clone()).unwrap_or(Type::Nothing);
        let ret_ir = if ret_rlang == Type::Nothing {
            IrType::I64
        } else {
            type_to_ir(&ret_rlang)
        };

        let mut fb = FnBuilder::new(fn_name, ir_params, ret_ir, false);
        for (idx, (pname, pty)) in param_types.into_iter().enumerate() {
            let slot = fb.alloc_local(&pname, pty.clone());
            // Params arrive in initial registers `Reg(0..n)`? We'll represent param loads
            // via StoreLocal from special param pseudo-regs allocated by backend: Reg(idx)
            // Make sure fresh_reg starts after param count!
            let _ = idx;
            let param_reg = fb.fresh_reg();
            fb.emit(IrInst::StoreLocal {
                slot,
                val: IrValue::Reg(param_reg),
                ty: type_to_ir(&pty),
            });
        }

        for s in &f.body {
            self.lower_stmt(&mut fb, s);
        }

        if !fb.is_terminated() {
            fb.terminate(IrTerm::Return(Some(IrValue::ConstInt(0))));
        }
        self.module.functions.push(fb.finish());
    }

    fn emit_debug(&self, fb: &mut FnBuilder, span: Span) {
        if self.opts.debug_hooks && span.line > 0 {
            fb.emit(IrInst::DebugHook {
                file_id: span.file_id,
                line: span.line,
                col: span.column,
            });
        }
    }

    fn emit_check_error(&self, fb: &mut FnBuilder) {
        // An uncaught error must escape the function immediately. Its caller
        // checks the thread-local error before using the dummy return value.
        let catch_bb = match fb.catch_stack.last().copied().or(fb.propagate) {
            Some(existing) => existing,
            None => {
                let bb = fb.new_block();
                fb.blocks[bb.0].term = IrTerm::Return(Some(IrValue::ConstInt(0)));
                fb.propagate = Some(bb);
                bb
            }
        };
        fb.emit(IrInst::CheckError {
            catch_bb,
            span: fb.statement,
        });
    }

    // A transfer only leaves regions inside the destination loop. Restore
    // lexical state afterwards so sibling branches still see the same scopes.
    fn unwind(&mut self, fb: &mut FnBuilder, returning: bool) {
        let depth = fb.loop_stack.len();
        if fb.cleanups.is_empty() {
            return;
        }
        let saved = (
            fb.cleanups.clone(),
            fb.scopes.clone(),
            fb.loop_stack.clone(),
            fb.catch_stack.clone(),
        );
        while let Some(cleanup) = fb.cleanups.pop() {
            if !returning && cleanup.loops < depth {
                break;
            }
            fb.scopes.truncate(cleanup.scopes);
            fb.loop_stack.truncate(cleanup.loops);
            fb.catch_stack.truncate(cleanup.catches);
            fb.push_scope();
            for stmt in &cleanup.body {
                self.lower_stmt(fb, stmt);
            }
            fb.pop_scope();
            if fb.is_terminated() {
                break;
            }
        }
        (fb.cleanups, fb.scopes, fb.loop_stack, fb.catch_stack) = saved;
    }

    fn lower_stmt(&mut self, fb: &mut FnBuilder, stmt: &Stmt) {
        if fb.is_terminated() {
            return;
        }
        let previous = std::mem::replace(&mut fb.statement, stmt.span);
        self.lower_statement_body(fb, stmt);
        fb.statement = previous;
    }

    fn lower_statement_body(&mut self, fb: &mut FnBuilder, stmt: &Stmt) {
        self.emit_debug(fb, stmt.span);
        match &stmt.kind {
            StmtKind::Say(expr) => {
                let (val, ty) = self.lower_expr(fb, expr);
                let txt = self.coerce_to_text(fb, val, &ty);
                fb.emit(IrInst::CallRuntime {
                    dst: None,
                    sym: "rl_say".to_string(),
                    args: vec![(txt.clone(), IrType::Ptr)],
                    ret_ty: IrType::Void,
                });
                if Self::owns_text(expr, &ty) {
                    Self::release_text(fb, txt);
                }
            }
            StmtKind::Constant(c) => {
                let (val, ty) = self.lower_expr(fb, &c.value);
                let slot = fb.alloc_local(&c.name, ty.clone());
                fb.emit(IrInst::StoreLocal {
                    slot,
                    val,
                    ty: type_to_ir(&ty),
                });
            }
            StmtKind::VarDecl { name, value, .. } => {
                let (val, ty) = self.lower_expr(fb, value);
                let slot = fb.alloc_local(name, ty.clone());
                fb.emit(IrInst::StoreLocal {
                    slot,
                    val,
                    ty: type_to_ir(&ty),
                });
            }
            StmtKind::Assign { target, op, value } => {
                let (rhs_val, rhs_ty) = self.lower_expr(fb, value);
                match &target.kind {
                    ExprKind::Ident(name) => {
                        if let Some((slot, var_ty)) = fb.lookup_local(name) {
                            let ir_ty = type_to_ir(&var_ty);
                            let final_val = if matches!(op, AssignOp::Assign) {
                                self.coerce_value(fb, rhs_val, &rhs_ty, &var_ty)
                            } else {
                                let cur = fb.fresh_reg();
                                fb.emit(IrInst::LoadLocal {
                                    dst: cur,
                                    slot,
                                    ty: ir_ty,
                                });
                                let bin_op = match op {
                                    AssignOp::AddAssign => IrBinOp::Add,
                                    AssignOp::SubAssign => IrBinOp::Sub,
                                    AssignOp::MulAssign => IrBinOp::Mul,
                                    AssignOp::DivAssign => IrBinOp::Div,
                                    AssignOp::ModAssign => IrBinOp::Mod,
                                    AssignOp::Assign => unreachable!(),
                                };
                                self.emit_binop(
                                    fb,
                                    bin_op,
                                    IrValue::Reg(cur),
                                    &var_ty,
                                    rhs_val,
                                    &rhs_ty,
                                )
                                .0
                            };
                            fb.emit(IrInst::StoreLocal {
                                slot,
                                val: final_val,
                                ty: ir_ty,
                            });
                        } else {
                            let ty = self.sem.type_of(target.span);
                            let effective_ty = if ty == Type::Unknown {
                                rhs_ty.clone()
                            } else {
                                ty
                            };
                            let slot = fb.alloc_local(name, effective_ty.clone());
                            let coerced = self.coerce_value(fb, rhs_val, &rhs_ty, &effective_ty);
                            fb.emit(IrInst::StoreLocal {
                                slot,
                                val: coerced,
                                ty: type_to_ir(&effective_ty),
                            });
                        }
                    }
                    ExprKind::Member { object, member, .. } => {
                        let (obj_val, obj_ty) = self.lower_expr(fb, object);
                        let cname = match obj_ty {
                            Type::Class { name, .. } => name,
                            _ => String::new(),
                        };
                        let field_idx = self.resolve_field_index(&cname, member);
                        let boxed = self.box_value(fb, rhs_val, &rhs_ty);
                        fb.emit(IrInst::CallRuntime {
                            dst: None,
                            sym: "rl_obj_set_field".to_string(),
                            args: vec![
                                (obj_val, IrType::Ptr),
                                (IrValue::ConstInt(field_idx), IrType::I64),
                                (boxed, IrType::Ptr),
                            ],
                            ret_ty: IrType::Void,
                        });
                    }
                    ExprKind::Index { object, index } => {
                        let (obj_val, obj_ty) = self.lower_expr(fb, object);
                        let (idx_val, idx_ty) = self.lower_expr(fb, index);
                        let boxed_val = self.box_value(fb, rhs_val, &rhs_ty);
                        match obj_ty {
                            Type::Map(_, _) => {
                                let boxed_key = self.box_value(fb, idx_val, &idx_ty);
                                fb.emit(IrInst::CallRuntime {
                                    dst: None,
                                    sym: "rl_map_set".to_string(),
                                    args: vec![
                                        (obj_val, IrType::Ptr),
                                        (boxed_key, IrType::Ptr),
                                        (boxed_val, IrType::Ptr),
                                    ],
                                    ret_ty: IrType::Void,
                                });
                            }
                            _ => {
                                fb.emit(IrInst::CallRuntime {
                                    dst: None,
                                    sym: "rl_list_set".to_string(),
                                    args: vec![
                                        (obj_val, IrType::Ptr),
                                        (idx_val, IrType::I64),
                                        (boxed_val, IrType::Ptr),
                                    ],
                                    ret_ty: IrType::Void,
                                });
                                self.emit_check_error(fb);
                            }
                        }
                    }
                    _ => {}
                }
            }
            StmtKind::If {
                cond,
                then_body,
                elifs,
                else_body,
            } => {
                let merge_bb = fb.new_block();
                let (cval, cty) = self.lower_expr(fb, cond);
                let cbool = self.to_bool(fb, cval, &cty);
                let then_bb = fb.new_block();
                let mut next_bb = fb.new_block();
                fb.terminate(IrTerm::Branch {
                    cond: cbool,
                    then_bb,
                    else_bb: next_bb,
                });

                fb.switch_to(then_bb);
                fb.push_scope();
                for s in then_body {
                    self.lower_stmt(fb, s);
                }
                fb.pop_scope();
                fb.terminate(IrTerm::Jump(merge_bb));

                for el in elifs {
                    fb.switch_to(next_bb);
                    let (ecval, ecty) = self.lower_expr(fb, &el.cond);
                    let ecbool = self.to_bool(fb, ecval, &ecty);
                    let ethen = fb.new_block();
                    next_bb = fb.new_block();
                    fb.terminate(IrTerm::Branch {
                        cond: ecbool,
                        then_bb: ethen,
                        else_bb: next_bb,
                    });

                    fb.switch_to(ethen);
                    fb.push_scope();
                    for s in &el.body {
                        self.lower_stmt(fb, s);
                    }
                    fb.pop_scope();
                    fb.terminate(IrTerm::Jump(merge_bb));
                }

                fb.switch_to(next_bb);
                if let Some(eb) = else_body {
                    fb.push_scope();
                    for s in eb {
                        self.lower_stmt(fb, s);
                    }
                    fb.pop_scope();
                }
                fb.terminate(IrTerm::Jump(merge_bb));
                fb.switch_to(merge_bb);
            }
            StmtKind::While { cond, body } => {
                let cond_bb = fb.new_block();
                let body_bb = fb.new_block();
                let exit_bb = fb.new_block();
                fb.terminate(IrTerm::Jump(cond_bb));

                fb.switch_to(cond_bb);
                let (cval, cty) = self.lower_expr(fb, cond);
                let cbool = self.to_bool(fb, cval, &cty);
                fb.terminate(IrTerm::Branch {
                    cond: cbool,
                    then_bb: body_bb,
                    else_bb: exit_bb,
                });

                fb.switch_to(body_bb);
                fb.loop_stack.push((cond_bb, exit_bb));
                fb.push_scope();
                for s in body {
                    self.lower_stmt(fb, s);
                }
                fb.pop_scope();
                fb.loop_stack.pop();
                fb.terminate(IrTerm::Jump(cond_bb));

                fb.switch_to(exit_bb);
            }
            StmtKind::Repeat { count, body } => {
                let (cnt_val, _) = self.lower_expr(fb, count);
                let idx_slot = fb.alloc_local("__repeat_idx", Type::Integer);
                let lim_slot = fb.alloc_local("__repeat_lim", Type::Integer);
                fb.emit(IrInst::StoreLocal {
                    slot: idx_slot,
                    val: IrValue::ConstInt(0),
                    ty: IrType::I64,
                });
                fb.emit(IrInst::StoreLocal {
                    slot: lim_slot,
                    val: cnt_val,
                    ty: IrType::I64,
                });

                let cond_bb = fb.new_block();
                let body_bb = fb.new_block();
                let step_bb = fb.new_block();
                let exit_bb = fb.new_block();
                fb.terminate(IrTerm::Jump(cond_bb));

                fb.switch_to(cond_bb);
                let cur_r = fb.fresh_reg();
                fb.emit(IrInst::LoadLocal {
                    dst: cur_r,
                    slot: idx_slot,
                    ty: IrType::I64,
                });
                let lim_r = fb.fresh_reg();
                fb.emit(IrInst::LoadLocal {
                    dst: lim_r,
                    slot: lim_slot,
                    ty: IrType::I64,
                });
                let cmp_r = fb.fresh_reg();
                fb.emit(IrInst::BinOp {
                    dst: cmp_r,
                    ty: IrType::I64,
                    op: IrBinOp::Lt,
                    lhs: IrValue::Reg(cur_r),
                    rhs: IrValue::Reg(lim_r),
                });
                fb.terminate(IrTerm::Branch {
                    cond: IrValue::Reg(cmp_r),
                    then_bb: body_bb,
                    else_bb: exit_bb,
                });

                fb.switch_to(body_bb);
                fb.loop_stack.push((step_bb, exit_bb));
                fb.push_scope();
                for s in body {
                    self.lower_stmt(fb, s);
                }
                fb.pop_scope();
                fb.loop_stack.pop();
                fb.terminate(IrTerm::Jump(step_bb));

                fb.switch_to(step_bb);
                let c2 = fb.fresh_reg();
                fb.emit(IrInst::LoadLocal {
                    dst: c2,
                    slot: idx_slot,
                    ty: IrType::I64,
                });
                let nxt = fb.fresh_reg();
                fb.emit(IrInst::BinOp {
                    dst: nxt,
                    ty: IrType::I64,
                    op: IrBinOp::Add,
                    lhs: IrValue::Reg(c2),
                    rhs: IrValue::ConstInt(1),
                });
                fb.emit(IrInst::StoreLocal {
                    slot: idx_slot,
                    val: IrValue::Reg(nxt),
                    ty: IrType::I64,
                });
                fb.terminate(IrTerm::Jump(cond_bb));

                fb.switch_to(exit_bb);
            }
            StmtKind::For { var, iter, body } => {
                let (iter_val, iter_ty) = self.lower_expr(fb, iter);
                // Convert map/set/text into a list for uniform iteration
                let list_val = match &iter_ty {
                    Type::List(_) => iter_val,
                    Type::Map(_, _) => {
                        let r = fb.fresh_reg();
                        fb.emit(IrInst::CallRuntime {
                            dst: Some(r),
                            sym: "rl_map_keys".to_string(),
                            args: vec![(iter_val, IrType::Ptr)],
                            ret_ty: IrType::Ptr,
                        });
                        IrValue::Reg(r)
                    }
                    Type::Set(_) => {
                        let r = fb.fresh_reg();
                        fb.emit(IrInst::CallRuntime {
                            dst: Some(r),
                            sym: "rl_set_to_list".to_string(),
                            args: vec![(iter_val, IrType::Ptr)],
                            ret_ty: IrType::Ptr,
                        });
                        IrValue::Reg(r)
                    }
                    Type::Text => {
                        let r = fb.fresh_reg();
                        fb.emit(IrInst::CallRuntime {
                            dst: Some(r),
                            sym: "rl_str_chars".to_string(),
                            args: vec![(iter_val, IrType::Ptr)],
                            ret_ty: IrType::Ptr,
                        });
                        IrValue::Reg(r)
                    }
                    _ => iter_val,
                };
                let elem_ty = match iter_ty {
                    Type::List(t) | Type::Set(t) => *t,
                    Type::Map(k, _) => *k,
                    Type::Text => Type::Char,
                    _ => Type::Any,
                };

                let list_slot = fb.alloc_local("__for_list", Type::List(Box::new(elem_ty.clone())));
                let idx_slot = fb.alloc_local("__for_idx", Type::Integer);
                let len_slot = fb.alloc_local("__for_len", Type::Integer);
                fb.emit(IrInst::StoreLocal {
                    slot: list_slot,
                    val: list_val.clone(),
                    ty: IrType::Ptr,
                });
                fb.emit(IrInst::StoreLocal {
                    slot: idx_slot,
                    val: IrValue::ConstInt(0),
                    ty: IrType::I64,
                });
                let len_r = fb.fresh_reg();
                fb.emit(IrInst::CallRuntime {
                    dst: Some(len_r),
                    sym: "rl_list_len".to_string(),
                    args: vec![(list_val, IrType::Ptr)],
                    ret_ty: IrType::I64,
                });
                fb.emit(IrInst::StoreLocal {
                    slot: len_slot,
                    val: IrValue::Reg(len_r),
                    ty: IrType::I64,
                });

                let cond_bb = fb.new_block();
                let body_bb = fb.new_block();
                let step_bb = fb.new_block();
                let exit_bb = fb.new_block();
                fb.terminate(IrTerm::Jump(cond_bb));

                fb.switch_to(cond_bb);
                let cur_i = fb.fresh_reg();
                fb.emit(IrInst::LoadLocal {
                    dst: cur_i,
                    slot: idx_slot,
                    ty: IrType::I64,
                });
                let cur_l = fb.fresh_reg();
                fb.emit(IrInst::LoadLocal {
                    dst: cur_l,
                    slot: len_slot,
                    ty: IrType::I64,
                });
                let cmp = fb.fresh_reg();
                fb.emit(IrInst::BinOp {
                    dst: cmp,
                    ty: IrType::I64,
                    op: IrBinOp::Lt,
                    lhs: IrValue::Reg(cur_i),
                    rhs: IrValue::Reg(cur_l),
                });
                fb.terminate(IrTerm::Branch {
                    cond: IrValue::Reg(cmp),
                    then_bb: body_bb,
                    else_bb: exit_bb,
                });

                fb.switch_to(body_bb);
                fb.push_scope();
                let l_r = fb.fresh_reg();
                fb.emit(IrInst::LoadLocal {
                    dst: l_r,
                    slot: list_slot,
                    ty: IrType::Ptr,
                });
                let i_r = fb.fresh_reg();
                fb.emit(IrInst::LoadLocal {
                    dst: i_r,
                    slot: idx_slot,
                    ty: IrType::I64,
                });
                let boxed_elem = fb.fresh_reg();
                fb.emit(IrInst::CallRuntime {
                    dst: Some(boxed_elem),
                    sym: "rl_list_get".to_string(),
                    args: vec![
                        (IrValue::Reg(l_r), IrType::Ptr),
                        (IrValue::Reg(i_r), IrType::I64),
                    ],
                    ret_ty: IrType::Ptr,
                });
                let unboxed = self.unbox_value(fb, IrValue::Reg(boxed_elem), &elem_ty);
                let var_slot = fb.alloc_local(var, elem_ty.clone());
                fb.emit(IrInst::StoreLocal {
                    slot: var_slot,
                    val: unboxed,
                    ty: type_to_ir(&elem_ty),
                });

                fb.loop_stack.push((step_bb, exit_bb));
                for s in body {
                    self.lower_stmt(fb, s);
                }
                fb.loop_stack.pop();
                fb.pop_scope();
                fb.terminate(IrTerm::Jump(step_bb));

                fb.switch_to(step_bb);
                let c2 = fb.fresh_reg();
                fb.emit(IrInst::LoadLocal {
                    dst: c2,
                    slot: idx_slot,
                    ty: IrType::I64,
                });
                let nxt = fb.fresh_reg();
                fb.emit(IrInst::BinOp {
                    dst: nxt,
                    ty: IrType::I64,
                    op: IrBinOp::Add,
                    lhs: IrValue::Reg(c2),
                    rhs: IrValue::ConstInt(1),
                });
                fb.emit(IrInst::StoreLocal {
                    slot: idx_slot,
                    val: IrValue::Reg(nxt),
                    ty: IrType::I64,
                });
                fb.terminate(IrTerm::Jump(cond_bb));

                fb.switch_to(exit_bb);
            }
            StmtKind::Match { subject, arms } => {
                let (subj_val, subj_ty) = self.lower_expr(fb, subject);
                let merge_bb = fb.new_block();
                for arm in arms {
                    let arm_bb = fb.new_block();
                    let next_bb = fb.new_block();
                    match &arm.pattern {
                        Pattern::Wildcard(_) => {
                            fb.terminate(IrTerm::Jump(arm_bb));
                        }
                        Pattern::Binding(name, _) => {
                            fb.push_scope();
                            let slot = fb.alloc_local(name, subj_ty.clone());
                            fb.emit(IrInst::StoreLocal {
                                slot,
                                val: subj_val.clone(),
                                ty: type_to_ir(&subj_ty),
                            });
                            for s in &arm.body {
                                self.lower_stmt(fb, s);
                            }
                            fb.pop_scope();
                            fb.terminate(IrTerm::Jump(merge_bb));
                            fb.switch_to(next_bb);
                            continue;
                        }
                        Pattern::Literal(lit_expr) => {
                            let (lval, lty) = self.lower_expr(fb, lit_expr);
                            let (cmp, _) = self.emit_binop(
                                fb,
                                IrBinOp::Eq,
                                subj_val.clone(),
                                &subj_ty,
                                lval,
                                &lty,
                            );
                            fb.terminate(IrTerm::Branch {
                                cond: cmp,
                                then_bb: arm_bb,
                                else_bb: next_bb,
                            });
                        }
                        Pattern::Variant { .. } => {
                            fb.terminate(IrTerm::Jump(next_bb));
                        }
                    }
                    fb.switch_to(arm_bb);
                    fb.push_scope();
                    for s in &arm.body {
                        self.lower_stmt(fb, s);
                    }
                    fb.pop_scope();
                    fb.terminate(IrTerm::Jump(merge_bb));
                    fb.switch_to(next_bb);
                }
                fb.terminate(IrTerm::Jump(merge_bb));
                fb.switch_to(merge_bb);
            }
            StmtKind::Try {
                try_body,
                catch_var,
                catch_body,
                finally_body,
            } => {
                let catch_bb = fb.new_block();
                let finally_bb = fb.new_block();
                let merge_bb = fb.new_block();

                let cleanup = finally_body.as_ref().map(|body| Cleanup {
                    body: body.clone(),
                    scopes: fb.scopes.len(),
                    loops: fb.loop_stack.len(),
                    catches: fb.catch_stack.len(),
                });
                if let Some(c) = &cleanup {
                    fb.cleanups.push(c.clone());
                }
                fb.catch_stack.push(catch_bb);
                fb.push_scope();
                for s in try_body {
                    self.lower_stmt(fb, s);
                }
                fb.pop_scope();
                fb.catch_stack.pop();
                if cleanup.is_some() {
                    fb.cleanups.pop();
                }
                fb.terminate(IrTerm::Jump(finally_bb));

                fb.switch_to(catch_bb);
                let err_reg = fb.fresh_reg();
                fb.emit(IrInst::CallRuntime {
                    dst: Some(err_reg),
                    sym: "rl_take_error".to_string(),
                    args: vec![],
                    ret_ty: IrType::Ptr,
                });
                if let Some(cb) = catch_body {
                    let rethrow = cleanup.as_ref().map(|c| {
                        fb.cleanups.push(c.clone());
                        let block = fb.new_block();
                        fb.catch_stack.push(block);
                        block
                    });
                    fb.push_scope();
                    if let Some(var) = catch_var {
                        let slot = fb.alloc_local(var, Type::ErrorType);
                        fb.emit(IrInst::StoreLocal {
                            slot,
                            val: IrValue::Reg(err_reg),
                            ty: IrType::Ptr,
                        });
                    }
                    for s in cb {
                        self.lower_stmt(fb, s);
                    }
                    fb.pop_scope();
                    fb.terminate(IrTerm::Jump(finally_bb));
                    if let Some(block) = rethrow {
                        fb.catch_stack.pop();
                        fb.cleanups.pop();
                        fb.switch_to(block);
                        let saved = fb.fresh_reg();
                        fb.emit(IrInst::CallRuntime {
                            dst: Some(saved),
                            sym: "rl_take_error".into(),
                            args: vec![],
                            ret_ty: IrType::Ptr,
                        });
                        fb.push_scope();
                        for stmt in finally_body.iter().flatten() {
                            self.lower_stmt(fb, stmt);
                        }
                        fb.pop_scope();
                        fb.emit(IrInst::CallRuntime {
                            dst: None,
                            sym: "rl_restore_error".into(),
                            args: vec![(IrValue::Reg(saved), IrType::Ptr)],
                            ret_ty: IrType::Void,
                        });
                        self.emit_check_error(fb);
                        fb.terminate(IrTerm::Jump(merge_bb));
                    }
                } else {
                    // Run cleanup with the error temporarily removed. A new
                    // failure in cleanup supersedes the saved exception.
                    if let Some(body) = finally_body {
                        fb.push_scope();
                        for stmt in body {
                            self.lower_stmt(fb, stmt);
                        }
                        fb.pop_scope();
                    }
                    fb.emit(IrInst::CallRuntime {
                        dst: None,
                        sym: "rl_restore_error".into(),
                        args: vec![(IrValue::Reg(err_reg), IrType::Ptr)],
                        ret_ty: IrType::Void,
                    });
                    self.emit_check_error(fb);
                    fb.terminate(IrTerm::Jump(merge_bb));
                }

                fb.switch_to(finally_bb);
                if let Some(fbody) = finally_body {
                    fb.push_scope();
                    for s in fbody {
                        self.lower_stmt(fb, s);
                    }
                    fb.pop_scope();
                }
                fb.terminate(IrTerm::Jump(merge_bb));
                fb.switch_to(merge_bb);
            }
            StmtKind::Throw(expr) => {
                let (val, ty) = self.lower_expr(fb, expr);
                let txt = self.coerce_to_text(fb, val, &ty);
                fb.emit(IrInst::CallRuntime {
                    dst: None,
                    sym: "rl_throw".to_string(),
                    args: vec![(txt, IrType::Ptr)],
                    ret_ty: IrType::Void,
                });
                self.emit_check_error(fb);
            }
            StmtKind::Return(opt) => {
                let v = if let Some(e) = opt {
                    let (val, ty) = self.lower_expr(fb, e);
                    Some(
                        if fb.ret_ty == IrType::Ptr && type_to_ir(&ty) != IrType::Ptr {
                            self.box_value(fb, val, &ty)
                        } else if ty == Type::Any && fb.ret_ty != IrType::Ptr {
                            let expected = match fb.ret_ty {
                                IrType::F64 => Type::Decimal,
                                IrType::Bool => Type::Boolean,
                                _ => Type::Integer,
                            };
                            self.unbox_value(fb, val, &expected)
                        } else {
                            val
                        },
                    )
                } else {
                    Some(IrValue::ConstInt(0))
                };
                self.unwind(fb, true);
                fb.terminate(IrTerm::Return(v));
            }
            StmtKind::Break => {
                if let Some(&(_, exit_bb)) = fb.loop_stack.last() {
                    self.unwind(fb, false);
                    fb.terminate(IrTerm::Jump(exit_bb));
                }
            }
            StmtKind::Continue => {
                if let Some(&(cont_bb, _)) = fb.loop_stack.last() {
                    self.unwind(fb, false);
                    fb.terminate(IrTerm::Jump(cont_bb));
                }
            }
            StmtKind::Unsafe(body) => {
                fb.push_scope();
                for s in body {
                    self.lower_stmt(fb, s);
                }
                fb.pop_scope();
            }
            StmtKind::Function(f) => {
                self.fn_decls.insert(f.name.clone(), f.clone());
                self.lower_fn(f, None);
            }
            StmtKind::Expr(e) => {
                self.lower_expr(fb, e);
            }
        }
    }

    fn resolve_field_index(&self, class_name: &str, field: &str) -> i64 {
        if let Some(cl) = self.classes.get(class_name) {
            if let Some(idx) = cl.fields.iter().position(|f| f == field) {
                return idx as i64;
            }
        }
        // Deterministic hash fallback if dynamic
        let mut h: i64 = 0;
        for b in field.bytes() {
            h = (h * 31 + b as i64) & 0xFF;
        }
        h
    }

    fn lower_expr(&mut self, fb: &mut FnBuilder, expr: &Expr) -> (IrValue, Type) {
        let inferred_ty = self.sem.type_of(expr.span);
        match &expr.kind {
            ExprKind::Int(v) => (IrValue::ConstInt(*v), Type::Integer),
            ExprKind::Float(v) => (IrValue::ConstFloat(*v), Type::Decimal),
            ExprKind::Bool(b) => (IrValue::ConstBool(*b), Type::Boolean),
            ExprKind::Char(c) => (IrValue::ConstInt(*c as i64), Type::Char),
            ExprKind::Nothing => (IrValue::ConstInt(0), Type::Nothing),
            ExprKind::Text(s) => {
                let sid = self.module.intern_string(s);
                let r = fb.fresh_reg();
                fb.emit(IrInst::CallRuntime {
                    dst: Some(r),
                    sym: "rl_str_from_cstr".to_string(),
                    args: vec![(IrValue::ConstStr(sid), IrType::Ptr)],
                    ret_ty: IrType::Ptr,
                });
                (IrValue::Reg(r), Type::Text)
            }
            ExprKind::InterpText(parts) => {
                let empty_id = self.module.intern_string("");
                let init_r = fb.fresh_reg();
                fb.emit(IrInst::CallRuntime {
                    dst: Some(init_r),
                    sym: "rl_str_from_cstr".to_string(),
                    args: vec![(IrValue::ConstStr(empty_id), IrType::Ptr)],
                    ret_ty: IrType::Ptr,
                });
                let mut acc = IrValue::Reg(init_r);
                for part in parts {
                    let mut owned = true;
                    let piece = match part {
                        InterpPart::Literal(lit) => {
                            let lid = self.module.intern_string(lit);
                            let lr = fb.fresh_reg();
                            fb.emit(IrInst::CallRuntime {
                                dst: Some(lr),
                                sym: "rl_str_from_cstr".to_string(),
                                args: vec![(IrValue::ConstStr(lid), IrType::Ptr)],
                                ret_ty: IrType::Ptr,
                            });
                            IrValue::Reg(lr)
                        }
                        InterpPart::Expr(e) => {
                            let (ev, ety) = self.lower_expr(fb, e);
                            owned = Self::owns_text(e, &ety);
                            self.coerce_to_text(fb, ev, &ety)
                        }
                    };
                    let joined = fb.fresh_reg();
                    fb.emit(IrInst::CallRuntime {
                        dst: Some(joined),
                        sym: "rl_str_concat".to_string(),
                        args: vec![(acc.clone(), IrType::Ptr), (piece.clone(), IrType::Ptr)],
                        ret_ty: IrType::Ptr,
                    });
                    Self::release_text(fb, acc);
                    if owned {
                        Self::release_text(fb, piece);
                    }
                    acc = IrValue::Reg(joined);
                }
                (acc, Type::Text)
            }
            ExprKind::Ask(prompt) => {
                let (pv, pty) = self.lower_expr(fb, prompt);
                let ptxt = self.coerce_to_text(fb, pv, &pty);
                let r = fb.fresh_reg();
                fb.emit(IrInst::CallRuntime {
                    dst: Some(r),
                    sym: "rl_ask".to_string(),
                    args: vec![(ptxt, IrType::Ptr)],
                    ret_ty: IrType::Ptr,
                });
                (IrValue::Reg(r), Type::Text)
            }
            ExprKind::SelfRef | ExprKind::SuperRef => {
                if let Some((slot, mut ty)) = fb.lookup_local("self") {
                    if matches!(expr.kind, ExprKind::SuperRef) {
                        ty = inferred_ty;
                    }
                    let r = fb.fresh_reg();
                    fb.emit(IrInst::LoadLocal {
                        dst: r,
                        slot,
                        ty: IrType::Ptr,
                    });
                    (IrValue::Reg(r), ty)
                } else {
                    (IrValue::ConstNull, Type::Any)
                }
            }

            ExprKind::Ident(name) => {
                if let Some((slot, ty)) = fb.lookup_local(name) {
                    let r = fb.fresh_reg();
                    fb.emit(IrInst::LoadLocal {
                        dst: r,
                        slot,
                        ty: type_to_ir(&ty),
                    });
                    (IrValue::Reg(r), ty)
                } else if let Some(sig) = self
                    .sem
                    .functions
                    .get(name)
                    .cloned()
                    .filter(|_| self.fn_decls.contains_key(name))
                {
                    // Named functions take native primitives. A closure caller
                    // passes a hidden environment followed by boxed values.
                    let adapter = format!("__adapter_{}", self.synth_counter);
                    self.synth_counter += 1;
                    let mut params = vec![("__env".into(), IrType::Ptr)];
                    params.extend(sig.params.iter().map(|(n, _, _)| (n.clone(), IrType::Ptr)));
                    let mut thunk = FnBuilder::new(adapter.clone(), params, IrType::Ptr, false);
                    thunk.next_reg = thunk.params.len();
                    let mut args = Vec::new();
                    for (i, (_, ty, _)) in sig.params.iter().enumerate() {
                        args.push(self.unbox_value(&mut thunk, IrValue::Reg(Reg(i + 1)), ty));
                    }
                    let result = thunk.fresh_reg();
                    thunk.emit(IrInst::Call {
                        dst: Some(result),
                        func: name.clone(),
                        args,
                        ret_ty: type_to_ir(&sig.ret),
                    });
                    self.emit_check_error(&mut thunk);
                    let result = self.box_value(&mut thunk, IrValue::Reg(result), &sig.ret);
                    thunk.terminate(IrTerm::Return(Some(result)));
                    self.module.functions.push(thunk.finish());
                    let fr = fb.fresh_reg();
                    fb.emit(IrInst::FuncAddr {
                        dst: fr,
                        func: adapter,
                    });
                    let cr = fb.fresh_reg();
                    fb.emit(IrInst::CallRuntime {
                        dst: Some(cr),
                        sym: "rl_closure_new".to_string(),
                        args: vec![
                            (IrValue::Reg(fr), IrType::Ptr),
                            (IrValue::ConstNull, IrType::Ptr),
                            (IrValue::ConstInt(sig.params.len() as i64), IrType::I64),
                        ],
                        ret_ty: IrType::Ptr,
                    });
                    (IrValue::Reg(cr), inferred_ty)
                } else {
                    (IrValue::ConstInt(0), inferred_ty)
                }
            }
            ExprKind::List(items) | ExprKind::Tuple(items) => {
                let r = fb.fresh_reg();
                fb.emit(IrInst::CallRuntime {
                    dst: Some(r),
                    sym: "rl_list_new".to_string(),
                    args: vec![],
                    ret_ty: IrType::Ptr,
                });
                for item in items {
                    let (iv, ity) = self.lower_expr(fb, item);
                    let boxed = self.box_value(fb, iv, &ity);
                    fb.emit(IrInst::CallRuntime {
                        dst: None,
                        sym: "rl_list_push".to_string(),
                        args: vec![(IrValue::Reg(r), IrType::Ptr), (boxed, IrType::Ptr)],
                        ret_ty: IrType::Void,
                    });
                }
                (IrValue::Reg(r), inferred_ty)
            }
            ExprKind::Set(items) => {
                let r = fb.fresh_reg();
                fb.emit(IrInst::CallRuntime {
                    dst: Some(r),
                    sym: "rl_set_new".to_string(),
                    args: vec![],
                    ret_ty: IrType::Ptr,
                });
                for item in items {
                    let (iv, ity) = self.lower_expr(fb, item);
                    let boxed = self.box_value(fb, iv, &ity);
                    fb.emit(IrInst::CallRuntime {
                        dst: None,
                        sym: "rl_set_add".to_string(),
                        args: vec![(IrValue::Reg(r), IrType::Ptr), (boxed, IrType::Ptr)],
                        ret_ty: IrType::Bool,
                    });
                }
                (IrValue::Reg(r), inferred_ty)
            }
            ExprKind::Map(entries) => {
                let r = fb.fresh_reg();
                fb.emit(IrInst::CallRuntime {
                    dst: Some(r),
                    sym: "rl_map_new".to_string(),
                    args: vec![],
                    ret_ty: IrType::Ptr,
                });
                for (k, v) in entries {
                    let (kv, kty) = self.lower_expr(fb, k);
                    let (vv, vty) = self.lower_expr(fb, v);
                    let bk = self.box_value(fb, kv, &kty);
                    let bv = self.box_value(fb, vv, &vty);
                    fb.emit(IrInst::CallRuntime {
                        dst: None,
                        sym: "rl_map_set".to_string(),
                        args: vec![
                            (IrValue::Reg(r), IrType::Ptr),
                            (bk, IrType::Ptr),
                            (bv, IrType::Ptr),
                        ],
                        ret_ty: IrType::Void,
                    });
                }
                (IrValue::Reg(r), inferred_ty)
            }
            ExprKind::Unary { op, operand } => {
                let (val, ty) = self.lower_expr(fb, operand);
                match op {
                    UnOp::Pos | UnOp::Await => (val, ty),
                    UnOp::Neg => {
                        let r = fb.fresh_reg();
                        let ir_ty = type_to_ir(&ty);
                        fb.emit(IrInst::UnOp {
                            dst: r,
                            ty: ir_ty,
                            op: IrUnOp::Neg,
                            operand: val,
                        });
                        (IrValue::Reg(r), ty)
                    }
                    UnOp::Not => {
                        let r = fb.fresh_reg();
                        let b = self.to_bool(fb, val, &ty);
                        fb.emit(IrInst::UnOp {
                            dst: r,
                            ty: IrType::Bool,
                            op: IrUnOp::Not,
                            operand: b,
                        });
                        (IrValue::Reg(r), Type::Boolean)
                    }
                }
            }
            ExprKind::Binary { left, op, right } => {
                if matches!(op, BinOp::And | BinOp::Or) {
                    let (lv, lty) = self.lower_expr(fb, left);
                    let cond = self.to_bool(fb, lv, &lty);
                    let evaluate = fb.new_block();
                    let merge = fb.new_block();
                    let slot = fb.alloc_local("__logical", Type::Boolean);
                    let is_or = *op == BinOp::Or;
                    fb.emit(IrInst::StoreLocal {
                        slot,
                        val: IrValue::ConstBool(is_or),
                        ty: IrType::Bool,
                    });
                    fb.terminate(IrTerm::Branch {
                        cond,
                        then_bb: if is_or { merge } else { evaluate },
                        else_bb: if is_or { evaluate } else { merge },
                    });
                    fb.switch_to(evaluate);
                    let (rv, rty) = self.lower_expr(fb, right);
                    let val = self.to_bool(fb, rv, &rty);
                    fb.emit(IrInst::StoreLocal {
                        slot,
                        val,
                        ty: IrType::Bool,
                    });
                    fb.terminate(IrTerm::Jump(merge));
                    fb.switch_to(merge);
                    let dst = fb.fresh_reg();
                    fb.emit(IrInst::LoadLocal {
                        dst,
                        slot,
                        ty: IrType::Bool,
                    });
                    return (IrValue::Reg(dst), Type::Boolean);
                }
                if *op == BinOp::NullCoalesce {
                    let (lv, lty) = self.lower_expr(fb, left);
                    let (rv, rty) = self.lower_expr(fb, right);
                    let res_ty = if inferred_ty != Type::Unknown {
                        inferred_ty
                    } else {
                        rty
                    };
                    let _ = lty;
                    let r = fb.fresh_reg();
                    let is_null = fb.fresh_reg();
                    fb.emit(IrInst::BinOp {
                        dst: is_null,
                        ty: IrType::I64,
                        op: IrBinOp::Eq,
                        lhs: lv.clone(),
                        rhs: IrValue::ConstInt(0),
                    });
                    let then_bb = fb.new_block();
                    let else_bb = fb.new_block();
                    let merge_bb = fb.new_block();
                    fb.terminate(IrTerm::Branch {
                        cond: IrValue::Reg(is_null),
                        then_bb,
                        else_bb,
                    });
                    let ir_ty = type_to_ir(&res_ty);
                    let slot = fb.alloc_local("__nc", res_ty.clone());
                    fb.switch_to(then_bb);
                    fb.emit(IrInst::StoreLocal {
                        slot,
                        val: rv,
                        ty: ir_ty,
                    });
                    fb.terminate(IrTerm::Jump(merge_bb));
                    fb.switch_to(else_bb);
                    fb.emit(IrInst::StoreLocal {
                        slot,
                        val: lv,
                        ty: ir_ty,
                    });
                    fb.terminate(IrTerm::Jump(merge_bb));
                    fb.switch_to(merge_bb);
                    fb.emit(IrInst::LoadLocal {
                        dst: r,
                        slot,
                        ty: ir_ty,
                    });
                    return (IrValue::Reg(r), res_ty);
                }

                let (lv, lty) = self.lower_expr(fb, left);
                let (rv, rty) = self.lower_expr(fb, right);
                if *op == BinOp::In {
                    let boxed = self.box_value(fb, lv, &lty);
                    let r = fb.fresh_reg();
                    let sym = match rty {
                        Type::Map(_, _) => "rl_map_has",
                        Type::Set(_) => "rl_set_has",
                        Type::Text => "rl_str_contains_char_or_str",
                        _ => "rl_list_contains",
                    };
                    fb.emit(IrInst::CallRuntime {
                        dst: Some(r),
                        sym: sym.to_string(),
                        args: vec![(rv, IrType::Ptr), (boxed, IrType::Ptr)],
                        ret_ty: IrType::Bool,
                    });
                    return (IrValue::Reg(r), Type::Boolean);
                }
                let ir_op = match op {
                    BinOp::Add => IrBinOp::Add,
                    BinOp::Sub => IrBinOp::Sub,
                    BinOp::Mul => IrBinOp::Mul,
                    BinOp::Div => IrBinOp::Div,
                    BinOp::Mod => IrBinOp::Mod,
                    BinOp::Eq | BinOp::Is => IrBinOp::Eq,
                    BinOp::Ne => IrBinOp::Ne,
                    BinOp::Lt => IrBinOp::Lt,
                    BinOp::Le => IrBinOp::Le,
                    BinOp::Gt => IrBinOp::Gt,
                    BinOp::Ge => IrBinOp::Ge,
                    BinOp::And => IrBinOp::And,
                    BinOp::Or => IrBinOp::Or,
                    BinOp::In | BinOp::NullCoalesce => unreachable!(),
                };
                self.emit_binop(fb, ir_op, lv, &lty, rv, &rty)
            }
            ExprKind::Member { object, member, .. } => {
                let (ov, oty) = self.lower_expr(fb, object);
                match &oty {
                    Type::ErrorType if member == "message" => {
                        let r = fb.fresh_reg();
                        fb.emit(IrInst::CallRuntime {
                            dst: Some(r),
                            sym: "rl_error_message".to_string(),
                            args: vec![(ov, IrType::Ptr)],
                            ret_ty: IrType::Ptr,
                        });
                        (IrValue::Reg(r), Type::Text)
                    }
                    Type::Text if member == "length" => {
                        let r = fb.fresh_reg();
                        fb.emit(IrInst::CallRuntime {
                            dst: Some(r),
                            sym: "rl_str_len".to_string(),
                            args: vec![(ov, IrType::Ptr)],
                            ret_ty: IrType::I64,
                        });
                        (IrValue::Reg(r), Type::Integer)
                    }
                    Type::List(_) if member == "length" => {
                        let r = fb.fresh_reg();
                        fb.emit(IrInst::CallRuntime {
                            dst: Some(r),
                            sym: "rl_list_len".to_string(),
                            args: vec![(ov, IrType::Ptr)],
                            ret_ty: IrType::I64,
                        });
                        (IrValue::Reg(r), Type::Integer)
                    }
                    Type::Class { name, .. } => {
                        let idx = self.resolve_field_index(name, member);
                        let r = fb.fresh_reg();
                        fb.emit(IrInst::CallRuntime {
                            dst: Some(r),
                            sym: "rl_obj_get_field".to_string(),
                            args: vec![(ov, IrType::Ptr), (IrValue::ConstInt(idx), IrType::I64)],
                            ret_ty: IrType::Ptr,
                        });
                        let fty = self
                            .sem
                            .classes
                            .get(name)
                            .and_then(|ci| ci.fields.get(member))
                            .map(|(t, _, _)| t.clone())
                            .unwrap_or(inferred_ty);
                        let unboxed = self.unbox_value(fb, IrValue::Reg(r), &fty);
                        (unboxed, fty)
                    }
                    _ => (ov, inferred_ty),
                }
            }
            ExprKind::Index { object, index } => {
                let (ov, oty) = self.lower_expr(fb, object);
                let (iv, ity) = self.lower_expr(fb, index);
                match oty {
                    Type::List(elem) => {
                        let r = fb.fresh_reg();
                        fb.emit(IrInst::CallRuntime {
                            dst: Some(r),
                            sym: "rl_list_get".to_string(),
                            args: vec![(ov, IrType::Ptr), (iv, IrType::I64)],
                            ret_ty: IrType::Ptr,
                        });
                        self.emit_check_error(fb);
                        let u = self.unbox_value(fb, IrValue::Reg(r), &elem);
                        (u, *elem)
                    }
                    Type::Tuple(_) => {
                        let r = fb.fresh_reg();
                        fb.emit(IrInst::CallRuntime {
                            dst: Some(r),
                            sym: "rl_list_get".to_string(),
                            args: vec![(ov, IrType::Ptr), (iv, IrType::I64)],
                            ret_ty: IrType::Ptr,
                        });
                        self.emit_check_error(fb);
                        let u = self.unbox_value(fb, IrValue::Reg(r), &inferred_ty);
                        (u, inferred_ty)
                    }
                    Type::Map(_, val_ty) => {
                        let bk = self.box_value(fb, iv, &ity);
                        let r = fb.fresh_reg();
                        fb.emit(IrInst::CallRuntime {
                            dst: Some(r),
                            sym: "rl_map_get".to_string(),
                            args: vec![(ov, IrType::Ptr), (bk, IrType::Ptr)],
                            ret_ty: IrType::Ptr,
                        });
                        self.emit_check_error(fb);
                        let u = self.unbox_value(fb, IrValue::Reg(r), &val_ty);
                        (u, *val_ty)
                    }
                    Type::Text => {
                        let r = fb.fresh_reg();
                        fb.emit(IrInst::CallRuntime {
                            dst: Some(r),
                            sym: "rl_str_char_at".to_string(),
                            args: vec![(ov, IrType::Ptr), (iv, IrType::I64)],
                            ret_ty: IrType::I64,
                        });
                        (IrValue::Reg(r), Type::Char)
                    }
                    _ => (IrValue::ConstNull, inferred_ty),
                }
            }
            ExprKind::Slice { object, start, end } => {
                let (ov, oty) = self.lower_expr(fb, object);
                let sv = start
                    .as_ref()
                    .map(|s| self.lower_expr(fb, s).0)
                    .unwrap_or(IrValue::ConstInt(0));
                let ev = end
                    .as_ref()
                    .map(|e| self.lower_expr(fb, e).0)
                    .unwrap_or(IrValue::ConstInt(-1));
                let r = fb.fresh_reg();
                let sym = if oty == Type::Text {
                    "rl_str_slice"
                } else {
                    "rl_list_slice"
                };
                fb.emit(IrInst::CallRuntime {
                    dst: Some(r),
                    sym: sym.to_string(),
                    args: vec![(ov, IrType::Ptr), (sv, IrType::I64), (ev, IrType::I64)],
                    ret_ty: IrType::Ptr,
                });
                (IrValue::Reg(r), oty)
            }
            ExprKind::Call { callee, args, .. } => self.lower_call(fb, callee, args, inferred_ty),
            ExprKind::Lambda { params, body } => {
                let synth_name = format!("__lambda_{}", self.synth_counter);
                self.synth_counter += 1;
                // Lower lambda as a function taking (env_ptr, params...)
                let mut ir_params = vec![("__env".to_string(), IrType::Ptr)];
                for p in params {
                    ir_params.push((p.name.clone(), IrType::Ptr));
                }
                let mut lfb = FnBuilder::new(synth_name.clone(), ir_params, IrType::Ptr, false);
                // Reserve all incoming argument registers before materializing
                // any temporary used for unboxing or environment lookup.
                lfb.next_reg = lfb.params.len();
                for (i, p) in params.iter().enumerate() {
                    let ty = match &inferred_ty {
                        Type::Function { params, .. } => {
                            params.get(i).cloned().unwrap_or(Type::Any)
                        }
                        _ => Type::Any,
                    };
                    let slot = lfb.alloc_local(&p.name, ty.clone());
                    let val = self.unbox_value(&mut lfb, IrValue::Reg(Reg(i + 1)), &ty);
                    lfb.emit(IrInst::StoreLocal {
                        slot,
                        val,
                        ty: type_to_ir(&ty),
                    });
                }
                let mut names = std::collections::BTreeSet::new();
                free_names(expr, &mut Vec::new(), &mut names);
                let captures: Vec<_> = names
                    .into_iter()
                    .filter_map(|name| fb.lookup_local(&name).map(|(slot, ty)| (name, slot, ty)))
                    .collect();
                let env = if captures.is_empty() {
                    IrValue::ConstNull
                } else {
                    let dst = fb.fresh_reg();
                    fb.emit(IrInst::CallRuntime {
                        dst: Some(dst),
                        sym: "rl_list_new".into(),
                        args: vec![],
                        ret_ty: IrType::Ptr,
                    });
                    IrValue::Reg(dst)
                };
                for (i, (name, slot, ty)) in captures.into_iter().enumerate() {
                    let dst = fb.fresh_reg();
                    let ir_ty = type_to_ir(&ty);
                    fb.emit(IrInst::LoadLocal {
                        dst,
                        slot,
                        ty: ir_ty,
                    });
                    let value = self.box_value(fb, IrValue::Reg(dst), &ty);
                    fb.emit(IrInst::CallRuntime {
                        dst: None,
                        sym: "rl_list_push".into(),
                        args: vec![(env.clone(), IrType::Ptr), (value.clone(), IrType::Ptr)],
                        ret_ty: IrType::Void,
                    });
                    if ir_ty != IrType::Ptr {
                        fb.emit(IrInst::CallRuntime {
                            dst: None,
                            sym: "rl_release".into(),
                            args: vec![(value, IrType::Ptr)],
                            ret_ty: IrType::Void,
                        });
                    }
                    let field = lfb.fresh_reg();
                    lfb.emit(IrInst::CallRuntime {
                        dst: Some(field),
                        sym: "rl_closure_capture".into(),
                        args: vec![
                            (IrValue::Reg(Reg(0)), IrType::Ptr),
                            (IrValue::ConstInt(i as i64), IrType::I64),
                        ],
                        ret_ty: IrType::Ptr,
                    });
                    let val = self.unbox_value(&mut lfb, IrValue::Reg(field), &ty);
                    let slot = lfb.alloc_local(&name, ty);
                    lfb.emit(IrInst::StoreLocal {
                        slot,
                        val,
                        ty: ir_ty,
                    });
                }
                let (bval, bty) = self.lower_expr(&mut lfb, body);
                let boxed_ret = self.box_value(&mut lfb, bval, &bty);
                lfb.terminate(IrTerm::Return(Some(boxed_ret)));
                self.module.functions.push(lfb.finish());

                let fr = fb.fresh_reg();
                fb.emit(IrInst::FuncAddr {
                    dst: fr,
                    func: synth_name,
                });
                let cr = fb.fresh_reg();
                fb.emit(IrInst::CallRuntime {
                    dst: Some(cr),
                    sym: "rl_closure_new".to_string(),
                    args: vec![
                        (IrValue::Reg(fr), IrType::Ptr),
                        (env.clone(), IrType::Ptr),
                        (IrValue::ConstInt(params.len() as i64), IrType::I64),
                    ],
                    ret_ty: IrType::Ptr,
                });
                if env != IrValue::ConstNull {
                    fb.emit(IrInst::CallRuntime {
                        dst: None,
                        sym: "rl_release".into(),
                        args: vec![(env, IrType::Ptr)],
                        ret_ty: IrType::Void,
                    });
                }
                (IrValue::Reg(cr), inferred_ty)
            }
            ExprKind::IfExpr {
                cond,
                then_expr,
                else_expr,
            } => {
                let (cv, cty) = self.lower_expr(fb, cond);
                let cb = self.to_bool(fb, cv, &cty);
                let then_bb = fb.new_block();
                let else_bb = fb.new_block();
                let merge_bb = fb.new_block();
                let res_ty = if inferred_ty == Type::Unknown {
                    Type::Any
                } else {
                    inferred_ty
                };
                let ir_ty = type_to_ir(&res_ty);
                let slot = fb.alloc_local("__ifexpr", res_ty.clone());
                fb.terminate(IrTerm::Branch {
                    cond: cb,
                    then_bb,
                    else_bb,
                });
                fb.switch_to(then_bb);
                let (tv, tty) = self.lower_expr(fb, then_expr);
                let tv2 = self.coerce_value(fb, tv, &tty, &res_ty);
                fb.emit(IrInst::StoreLocal {
                    slot,
                    val: tv2,
                    ty: ir_ty,
                });
                fb.terminate(IrTerm::Jump(merge_bb));
                fb.switch_to(else_bb);
                let (ev, ety) = self.lower_expr(fb, else_expr);
                let ev2 = self.coerce_value(fb, ev, &ety, &res_ty);
                fb.emit(IrInst::StoreLocal {
                    slot,
                    val: ev2,
                    ty: ir_ty,
                });
                fb.terminate(IrTerm::Jump(merge_bb));
                fb.switch_to(merge_bb);
                let out = fb.fresh_reg();
                fb.emit(IrInst::LoadLocal {
                    dst: out,
                    slot,
                    ty: ir_ty,
                });
                (IrValue::Reg(out), res_ty)
            }
        }
    }

    fn lower_call(
        &mut self,
        fb: &mut FnBuilder,
        callee: &Expr,
        args: &[CallArg],
        inferred_ty: Type,
    ) -> (IrValue, Type) {
        // 1. Direct builtin / user function / class constructor call
        if let ExprKind::Ident(name) = &callee.kind {
            if let Some(cl) = self.classes.get(name).cloned() {
                let obj_r = fb.fresh_reg();
                fb.emit(IrInst::CallRuntime {
                    dst: Some(obj_r),
                    sym: "rl_obj_new".to_string(),
                    args: vec![
                        (IrValue::ConstInt(cl.id), IrType::I64),
                        (
                            IrValue::ConstInt(cl.fields.len().max(1) as i64),
                            IrType::I64,
                        ),
                    ],
                    ret_ty: IrType::Ptr,
                });
                if let Some(owner) = self.owner(name, "init") {
                    let init_decl = &self.classes[&owner].methods["init"].clone();
                    let ordered = self.order_args(init_decl, args, fb, Some(name));
                    let mut full_args = vec![IrValue::Reg(obj_r)];
                    full_args.extend(ordered);
                    fb.emit(IrInst::Call {
                        dst: None,
                        func: format!("{}__{}", owner, "init"),
                        args: full_args,
                        ret_ty: IrType::I64,
                    });
                    self.emit_check_error(fb);
                }
                return (
                    IrValue::Reg(obj_r),
                    Type::Class {
                        name: name.clone(),
                        type_args: Vec::new(),
                    },
                );
            }

            if let Some(res) = self.try_lower_builtin(fb, name, args) {
                return res;
            }

            if let Some(fdecl) = self.fn_decls.get(name).cloned() {
                let ordered = self.order_args(&fdecl, args, fb, None);
                let ret_rlang = self
                    .sem
                    .functions
                    .get(name)
                    .map(|s| s.ret.clone())
                    .unwrap_or(inferred_ty);
                let ret_ir = if ret_rlang == Type::Nothing {
                    IrType::I64
                } else {
                    type_to_ir(&ret_rlang)
                };
                let dst = fb.fresh_reg();
                fb.emit(IrInst::Call {
                    dst: Some(dst),
                    func: name.clone(),
                    args: ordered,
                    ret_ty: ret_ir,
                });
                self.emit_check_error(fb);
                return (IrValue::Reg(dst), ret_rlang);
            }

            // Closure variable call
            if let Some((slot, _)) = fb.lookup_local(name) {
                let cr = fb.fresh_reg();
                fb.emit(IrInst::LoadLocal {
                    dst: cr,
                    slot,
                    ty: IrType::Ptr,
                });
                let mut boxed_args = Vec::new();
                for a in args {
                    let (av, aty) = self.lower_expr(fb, &a.value);
                    boxed_args.push((self.box_value(fb, av, &aty), IrType::Ptr));
                }
                let r = fb.fresh_reg();
                fb.emit(IrInst::CallIndirect {
                    dst: Some(r),
                    closure: IrValue::Reg(cr),
                    args: boxed_args,
                    ret_ty: IrType::Ptr,
                });
                self.emit_check_error(fb);
                let result = self.unbox_value(fb, IrValue::Reg(r), &inferred_ty);
                return (result, inferred_ty);
            }
        }

        // 2. Module or method call `obj.method(args)`
        if let ExprKind::Member { object, member, .. } = &callee.kind {
            if let ExprKind::Ident(mod_name) = &object.kind {
                if self.sem.type_of(object.span) == Type::Module(mod_name.clone())
                    || matches!(
                        mod_name.as_str(),
                        "math"
                            | "text"
                            | "list"
                            | "map"
                            | "set"
                            | "file"
                            | "path"
                            | "time"
                            | "random"
                            | "json"
                            | "web"
                            | "network"
                            | "crypto"
                            | "database"
                            | "process"
                            | "thread"
                            | "async"
                            | "test"
                            | "system"
                            | "core"
                    )
                {
                    return self.lower_stdlib_call(fb, mod_name, member, args, inferred_ty);
                }
            }

            let (ov, oty) = self.lower_expr(fb, object);
            match &oty {
                Type::Class { name, .. } => {
                    let owner = self.owner(name, member).unwrap_or_else(|| name.clone());
                    let method_decl = self
                        .classes
                        .get(&owner)
                        .and_then(|cl| cl.methods.get(member))
                        .cloned();
                    let mut full_args = vec![ov];
                    if let Some(md) = method_decl {
                        full_args.extend(self.order_args(&md, args, fb, Some(name)));
                    } else {
                        for a in args {
                            full_args.push(self.lower_expr(fb, &a.value).0);
                        }
                    }
                    let ret_rlang = self
                        .sem
                        .classes
                        .get(name)
                        .and_then(|ci| ci.methods.get(member))
                        .map(|s| s.ret.clone())
                        .unwrap_or(inferred_ty);
                    let ret_ir = if ret_rlang == Type::Nothing {
                        IrType::I64
                    } else {
                        type_to_ir(&ret_rlang)
                    };
                    let r = fb.fresh_reg();
                    fb.emit(IrInst::Call {
                        dst: Some(r),
                        func: format!("{}__{}", owner, member),
                        args: full_args,
                        ret_ty: ret_ir,
                    });
                    self.emit_check_error(fb);
                    return (IrValue::Reg(r), ret_rlang);
                }
                Type::List(_) => match member.as_str() {
                    "push" => {
                        if let Some(a) = args.first() {
                            let (av, aty) = self.lower_expr(fb, &a.value);
                            let bv = self.box_value(fb, av, &aty);
                            fb.emit(IrInst::CallRuntime {
                                dst: None,
                                sym: "rl_list_push".to_string(),
                                args: vec![(ov, IrType::Ptr), (bv, IrType::Ptr)],
                                ret_ty: IrType::Void,
                            });
                        }
                        return (IrValue::ConstInt(0), Type::Nothing);
                    }
                    "pop" => {
                        let r = fb.fresh_reg();
                        fb.emit(IrInst::CallRuntime {
                            dst: Some(r),
                            sym: "rl_list_pop".to_string(),
                            args: vec![(ov, IrType::Ptr)],
                            ret_ty: IrType::Ptr,
                        });
                        return (IrValue::Reg(r), inferred_ty);
                    }
                    _ => {}
                },
                Type::Text => match member.as_str() {
                    "upper" | "lower" | "trim" => {
                        let r = fb.fresh_reg();
                        fb.emit(IrInst::CallRuntime {
                            dst: Some(r),
                            sym: format!("rl_str_{}", member),
                            args: vec![(ov, IrType::Ptr)],
                            ret_ty: IrType::Ptr,
                        });
                        return (IrValue::Reg(r), Type::Text);
                    }
                    _ => {}
                },
                _ => {}
            }
        }

        (IrValue::ConstInt(0), inferred_ty)
    }

    fn order_args(
        &mut self,
        fdecl: &FnDecl,
        args: &[CallArg],
        fb: &mut FnBuilder,
        class: Option<&str>,
    ) -> Vec<IrValue> {
        let sig = match class {
            Some(name) => self
                .sem
                .classes
                .get(name)
                .and_then(|c| c.methods.get(&fdecl.name)),
            None => self.sem.functions.get(&fdecl.name),
        }
        .cloned();
        let mut slots: Vec<Option<IrValue>> = vec![None; fdecl.params.len()];
        for (i, arg) in args.iter().enumerate() {
            let target_idx = if let Some(ref name) = arg.name {
                fdecl
                    .params
                    .iter()
                    .position(|p| &p.name == name)
                    .unwrap_or(i)
            } else {
                i
            };
            if target_idx < slots.len() {
                let (v, vty) = self.lower_expr(fb, &arg.value);
                let pty = sig
                    .as_ref()
                    .and_then(|s| s.params.get(target_idx))
                    .map(|(_, t, _)| t.clone())
                    .unwrap_or(Type::Any);
                slots[target_idx] = Some(self.coerce_value(fb, v, &vty, &pty));
            }
        }
        let mut out = Vec::with_capacity(fdecl.params.len());
        for (i, p) in fdecl.params.iter().enumerate() {
            if let Some(v) = slots[i].take() {
                out.push(v);
            } else if let Some(ref def) = p.default {
                let (v, from) = self.lower_expr(fb, def);
                let to = sig
                    .as_ref()
                    .and_then(|s| s.params.get(i))
                    .map(|(_, t, _)| t)
                    .unwrap_or(&Type::Any);
                out.push(self.coerce_value(fb, v, &from, to));
            } else {
                out.push(IrValue::ConstInt(0));
            }
        }
        out
    }

    fn try_lower_builtin(
        &mut self,
        fb: &mut FnBuilder,
        name: &str,
        args: &[CallArg],
    ) -> Option<(IrValue, Type)> {
        match name {
            "chr" | "ord" => {
                let (value, from) = self.lower_expr(fb, &args.first()?.value);
                if name == "ord" {
                    return Some((
                        self.coerce_value(fb, value, &from, &Type::Char),
                        Type::Integer,
                    ));
                }
                let code = self.coerce_value(fb, value, &from, &Type::Integer);
                let dst = fb.fresh_reg();
                fb.emit(IrInst::CallRuntime {
                    dst: Some(dst),
                    sym: "rl_chr".into(),
                    args: vec![(code, IrType::I64)],
                    ret_ty: IrType::I64,
                });
                self.emit_check_error(fb);
                Some((IrValue::Reg(dst), Type::Char))
            }
            "integer" => {
                let (v, ty) = self.lower_expr(fb, &args[0].value);
                let r = fb.fresh_reg();
                match ty {
                    Type::Integer | Type::Char => return Some((v, Type::Integer)),
                    Type::Decimal | Type::Number => {
                        fb.emit(IrInst::FloatToInt { dst: r, val: v });
                    }
                    Type::Boolean => return Some((v, Type::Integer)),
                    Type::Text => {
                        fb.emit(IrInst::CallRuntime {
                            dst: Some(r),
                            sym: "rl_str_to_int".to_string(),
                            args: vec![(v, IrType::Ptr)],
                            ret_ty: IrType::I64,
                        });
                        self.emit_check_error(fb);
                    }
                    _ => {
                        fb.emit(IrInst::CallRuntime {
                            dst: Some(r),
                            sym: "rl_any_to_int".to_string(),
                            args: vec![(v, IrType::Ptr)],
                            ret_ty: IrType::I64,
                        });
                        self.emit_check_error(fb);
                    }
                }
                Some((IrValue::Reg(r), Type::Integer))
            }
            "decimal" => {
                let (v, ty) = self.lower_expr(fb, &args[0].value);
                let r = fb.fresh_reg();
                match ty {
                    Type::Decimal | Type::Number => return Some((v, Type::Decimal)),
                    Type::Integer | Type::Char | Type::Boolean => {
                        fb.emit(IrInst::IntToFloat { dst: r, val: v });
                    }
                    Type::Text => {
                        fb.emit(IrInst::CallRuntime {
                            dst: Some(r),
                            sym: "rl_str_to_float".to_string(),
                            args: vec![(v, IrType::Ptr)],
                            ret_ty: IrType::F64,
                        });
                        self.emit_check_error(fb);
                    }
                    _ => {
                        fb.emit(IrInst::CallRuntime {
                            dst: Some(r),
                            sym: "rl_any_to_float".to_string(),
                            args: vec![(v, IrType::Ptr)],
                            ret_ty: IrType::F64,
                        });
                    }
                }
                Some((IrValue::Reg(r), Type::Decimal))
            }
            "text" => {
                let (v, ty) = self.lower_expr(fb, &args[0].value);
                let txt = self.coerce_to_text(fb, v, &ty);
                Some((txt, Type::Text))
            }
            "boolean" => {
                let (v, ty) = self.lower_expr(fb, &args[0].value);
                let b = self.to_bool(fb, v, &ty);
                Some((b, Type::Boolean))
            }
            "len" => {
                let (v, ty) = self.lower_expr(fb, &args[0].value);
                let r = fb.fresh_reg();
                let sym = match ty {
                    Type::Text => "rl_str_len",
                    Type::Map(_, _) => "rl_map_len",
                    Type::Set(_) => "rl_set_len",
                    _ => "rl_list_len",
                };
                fb.emit(IrInst::CallRuntime {
                    dst: Some(r),
                    sym: sym.to_string(),
                    args: vec![(v, IrType::Ptr)],
                    ret_ty: IrType::I64,
                });
                Some((IrValue::Reg(r), Type::Integer))
            }
            "range" => {
                let (s, _) = self.lower_expr(fb, &args[0].value);
                let (e, _) = self.lower_expr(fb, &args[1].value);
                let step = args
                    .get(2)
                    .map(|a| self.lower_expr(fb, &a.value).0)
                    .unwrap_or(IrValue::ConstInt(1));
                let r = fb.fresh_reg();
                fb.emit(IrInst::CallRuntime {
                    dst: Some(r),
                    sym: "rl_range".to_string(),
                    args: vec![(s, IrType::I64), (e, IrType::I64), (step, IrType::I64)],
                    ret_ty: IrType::Ptr,
                });
                Some((IrValue::Reg(r), Type::List(Box::new(Type::Integer))))
            }
            "type_of" => {
                let (_, ty) = self.lower_expr(fb, &args[0].value);
                let tname = ty.to_string();
                let sid = self.module.intern_string(&tname);
                let r = fb.fresh_reg();
                fb.emit(IrInst::CallRuntime {
                    dst: Some(r),
                    sym: "rl_str_from_cstr".to_string(),
                    args: vec![(IrValue::ConstStr(sid), IrType::Ptr)],
                    ret_ty: IrType::Ptr,
                });
                Some((IrValue::Reg(r), Type::Text))
            }
            "assert" => {
                let (cond, cty) = self.lower_expr(fb, &args[0].value);
                let b = self.to_bool(fb, cond, &cty);
                let msg = if let Some(m) = args.get(1) {
                    let (mv, mty) = self.lower_expr(fb, &m.value);
                    self.coerce_to_text(fb, mv, &mty)
                } else {
                    let sid = self.module.intern_string("Assertion failed");
                    let r = fb.fresh_reg();
                    fb.emit(IrInst::CallRuntime {
                        dst: Some(r),
                        sym: "rl_str_from_cstr".to_string(),
                        args: vec![(IrValue::ConstStr(sid), IrType::Ptr)],
                        ret_ty: IrType::Ptr,
                    });
                    IrValue::Reg(r)
                };
                fb.emit(IrInst::CallRuntime {
                    dst: None,
                    sym: "rl_assert".to_string(),
                    args: vec![(b, IrType::Bool), (msg, IrType::Ptr)],
                    ret_ty: IrType::Void,
                });
                self.emit_check_error(fb);
                Some((IrValue::ConstInt(0), Type::Nothing))
            }
            "panic" => {
                let (mv, mty) = self.lower_expr(fb, &args[0].value);
                let msg = self.coerce_to_text(fb, mv, &mty);
                fb.emit(IrInst::CallRuntime {
                    dst: None,
                    sym: "rl_throw".to_string(),
                    args: vec![(msg, IrType::Ptr)],
                    ret_ty: IrType::Void,
                });
                self.emit_check_error(fb);
                Some((IrValue::ConstInt(0), Type::Nothing))
            }
            _ => None,
        }
    }

    fn lower_stdlib_call(
        &mut self,
        fb: &mut FnBuilder,
        module: &str,
        func: &str,
        args: &[CallArg],
        inferred_ty: Type,
    ) -> (IrValue, Type) {
        let sym = format!("rl_std_{}_{}", module, func);
        let sig = self
            .sem
            .functions
            .get(&format!("{}.{}", module, func))
            .cloned();
        let _ = sig;

        let mut rt_args = Vec::new();
        for a in args {
            let (av, aty) = self.lower_expr(fb, &a.value);
            // Math stdlib functions accept `number` -> widen integer to f64
            if module == "math" && aty == Type::Integer {
                let fr = fb.fresh_reg();
                fb.emit(IrInst::IntToFloat { dst: fr, val: av });
                rt_args.push((IrValue::Reg(fr), IrType::F64));
            } else if aty == Type::Any
                || matches!(
                    (module, func),
                    ("json", "encode")
                        | ("test", "assert_eq")
                        | ("list", "push")
                        | ("map", "has")
                        | ("map", "remove")
                        | ("set", "add")
                        | ("set", "has")
                ) && rt_args.len() == usize::from(matches!(module, "list" | "map" | "set"))
                || (module == "json" && func == "encode")
                || (module == "test" && func == "assert_eq")
            {
                rt_args.push((self.box_value(fb, av, &aty), IrType::Ptr));
            } else {
                rt_args.push((av, type_to_ir(&aty)));
            }
        }

        let ret_ty = if inferred_ty == Type::Unknown {
            Type::Any
        } else {
            inferred_ty
        };
        let ret_ir = if ret_ty == Type::Nothing {
            IrType::Void
        } else {
            type_to_ir(&ret_ty)
        };
        let dst = if ret_ir == IrType::Void {
            None
        } else {
            Some(fb.fresh_reg())
        };
        fb.emit(IrInst::CallRuntime {
            dst,
            sym,
            args: rt_args,
            ret_ty: ret_ir,
        });
        self.emit_check_error(fb);
        match dst {
            Some(r) => (IrValue::Reg(r), ret_ty),
            None => (IrValue::ConstInt(0), Type::Nothing),
        }
    }

    fn emit_binop(
        &mut self,
        fb: &mut FnBuilder,
        op: IrBinOp,
        lhs: IrValue,
        lty: &Type,
        rhs: IrValue,
        rty: &Type,
    ) -> (IrValue, Type) {
        if *lty == Type::Text && *rty == Type::Text {
            let r = fb.fresh_reg();
            match op {
                IrBinOp::Add => {
                    fb.emit(IrInst::CallRuntime {
                        dst: Some(r),
                        sym: "rl_str_concat".to_string(),
                        args: vec![(lhs, IrType::Ptr), (rhs, IrType::Ptr)],
                        ret_ty: IrType::Ptr,
                    });
                    return (IrValue::Reg(r), Type::Text);
                }
                IrBinOp::Eq => {
                    fb.emit(IrInst::CallRuntime {
                        dst: Some(r),
                        sym: "rl_str_eq".to_string(),
                        args: vec![(lhs, IrType::Ptr), (rhs, IrType::Ptr)],
                        ret_ty: IrType::Bool,
                    });
                    return (IrValue::Reg(r), Type::Boolean);
                }
                IrBinOp::Ne => {
                    let eq_r = fb.fresh_reg();
                    fb.emit(IrInst::CallRuntime {
                        dst: Some(eq_r),
                        sym: "rl_str_eq".to_string(),
                        args: vec![(lhs, IrType::Ptr), (rhs, IrType::Ptr)],
                        ret_ty: IrType::Bool,
                    });
                    fb.emit(IrInst::UnOp {
                        dst: r,
                        ty: IrType::Bool,
                        op: IrUnOp::Not,
                        operand: IrValue::Reg(eq_r),
                    });
                    return (IrValue::Reg(r), Type::Boolean);
                }
                _ => {}
            }
        }

        // Boxed dynamic arithmetic/comparison
        if *lty == Type::Any || *rty == Type::Any || (*lty == Type::Text && *rty == Type::Text) {
            let bl = self.box_value(fb, lhs, lty);
            let br = self.box_value(fb, rhs, rty);
            let sym = match op {
                IrBinOp::Add => "rl_any_add",
                IrBinOp::Sub => "rl_any_sub",
                IrBinOp::Mul => "rl_any_mul",
                IrBinOp::Div => "rl_any_div",
                IrBinOp::Mod => "rl_any_mod",
                IrBinOp::Eq | IrBinOp::Ne => "rl_any_eq",
                IrBinOp::Lt | IrBinOp::Le | IrBinOp::Gt | IrBinOp::Ge => "rl_any_lt",
                IrBinOp::And | IrBinOp::Or => unreachable!("logical operators short-circuit"),
            };
            let is_cmp = matches!(
                op,
                IrBinOp::Eq | IrBinOp::Ne | IrBinOp::Lt | IrBinOp::Le | IrBinOp::Gt | IrBinOp::Ge
            );
            let (bl, br) = if matches!(op, IrBinOp::Gt | IrBinOp::Le) {
                (br, bl)
            } else {
                (bl, br)
            };
            let r = fb.fresh_reg();
            fb.emit(IrInst::CallRuntime {
                dst: Some(r),
                sym: sym.to_string(),
                args: vec![(bl, IrType::Ptr), (br, IrType::Ptr)],
                ret_ty: if is_cmp { IrType::Bool } else { IrType::Ptr },
            });
            if !is_cmp {
                self.emit_check_error(fb);
            } else if matches!(op, IrBinOp::Ne | IrBinOp::Le | IrBinOp::Ge) {
                let dst = fb.fresh_reg();
                fb.emit(IrInst::UnOp {
                    dst,
                    ty: IrType::Bool,
                    op: IrUnOp::Not,
                    operand: IrValue::Reg(r),
                });
                return (IrValue::Reg(dst), Type::Boolean);
            }
            return (
                IrValue::Reg(r),
                if is_cmp { Type::Boolean } else { Type::Any },
            );
        }

        let is_float = *lty == Type::Decimal
            || *rty == Type::Decimal
            || *lty == Type::Number
            || *rty == Type::Number;
        let (lval, rval, op_ty, val_ty) = if is_float {
            let l2 = if *lty == Type::Integer {
                let fr = fb.fresh_reg();
                fb.emit(IrInst::IntToFloat { dst: fr, val: lhs });
                IrValue::Reg(fr)
            } else {
                lhs
            };
            let r2 = if *rty == Type::Integer {
                let fr = fb.fresh_reg();
                fb.emit(IrInst::IntToFloat { dst: fr, val: rhs });
                IrValue::Reg(fr)
            } else {
                rhs
            };
            (l2, r2, IrType::F64, Type::Decimal)
        } else if *lty == Type::Boolean && *rty == Type::Boolean {
            (lhs, rhs, IrType::Bool, Type::Boolean)
        } else {
            (lhs, rhs, IrType::I64, Type::Integer)
        };

        let is_cmp = matches!(
            op,
            IrBinOp::Eq
                | IrBinOp::Ne
                | IrBinOp::Lt
                | IrBinOp::Le
                | IrBinOp::Gt
                | IrBinOp::Ge
                | IrBinOp::And
                | IrBinOp::Or
        );

        let r = fb.fresh_reg();
        if matches!(op, IrBinOp::Div | IrBinOp::Mod) {
            let sym = match (is_float, op) {
                (false, IrBinOp::Div) => "rl_int_div",
                (false, _) => "rl_int_mod",
                (true, IrBinOp::Div) => "rl_float_div",
                (true, _) => "rl_float_mod",
            };
            fb.emit(IrInst::CallRuntime {
                dst: Some(r),
                sym: sym.into(),
                args: vec![(lval, op_ty), (rval, op_ty)],
                ret_ty: op_ty,
            });
            self.emit_check_error(fb);
            return (IrValue::Reg(r), val_ty);
        }
        fb.emit(IrInst::BinOp {
            dst: r,
            ty: op_ty,
            op,
            lhs: lval,
            rhs: rval,
        });
        if is_cmp {
            (IrValue::Reg(r), Type::Boolean)
        } else {
            (IrValue::Reg(r), val_ty)
        }
    }

    // Conversions and literal construction create fresh strings. Other
    // text expressions may alias a binding, field, or function argument.
    fn owns_text(expr: &Expr, ty: &Type) -> bool {
        *ty != Type::Text || matches!(expr.kind, ExprKind::Text(_) | ExprKind::InterpText(_))
    }

    fn release_text(fb: &mut FnBuilder, text: IrValue) {
        fb.emit(IrInst::CallRuntime {
            dst: None,
            sym: "rl_release".into(),
            args: vec![(text, IrType::Ptr)],
            ret_ty: IrType::Void,
        });
    }

    fn coerce_to_text(&mut self, fb: &mut FnBuilder, val: IrValue, ty: &Type) -> IrValue {
        match ty {
            Type::Text => val,
            Type::Integer => {
                let r = fb.fresh_reg();
                fb.emit(IrInst::CallRuntime {
                    dst: Some(r),
                    sym: "rl_int_to_str".to_string(),
                    args: vec![(val, IrType::I64)],
                    ret_ty: IrType::Ptr,
                });
                IrValue::Reg(r)
            }
            Type::Decimal | Type::Number => {
                let r = fb.fresh_reg();
                fb.emit(IrInst::CallRuntime {
                    dst: Some(r),
                    sym: "rl_float_to_str".to_string(),
                    args: vec![(val, IrType::F64)],
                    ret_ty: IrType::Ptr,
                });
                IrValue::Reg(r)
            }
            Type::Boolean => {
                let r = fb.fresh_reg();
                fb.emit(IrInst::CallRuntime {
                    dst: Some(r),
                    sym: "rl_bool_to_str".to_string(),
                    args: vec![(val, IrType::Bool)],
                    ret_ty: IrType::Ptr,
                });
                IrValue::Reg(r)
            }
            Type::Char => {
                let r = fb.fresh_reg();
                fb.emit(IrInst::CallRuntime {
                    dst: Some(r),
                    sym: "rl_char_to_str".to_string(),
                    args: vec![(val, IrType::I64)],
                    ret_ty: IrType::Ptr,
                });
                IrValue::Reg(r)
            }
            Type::Nothing => {
                let sid = self.module.intern_string("nothing");
                let r = fb.fresh_reg();
                fb.emit(IrInst::CallRuntime {
                    dst: Some(r),
                    sym: "rl_str_from_cstr".to_string(),
                    args: vec![(IrValue::ConstStr(sid), IrType::Ptr)],
                    ret_ty: IrType::Ptr,
                });
                IrValue::Reg(r)
            }
            _ => {
                let r = fb.fresh_reg();
                fb.emit(IrInst::CallRuntime {
                    dst: Some(r),
                    sym: "rl_val_to_str".to_string(),
                    args: vec![(val, IrType::Ptr)],
                    ret_ty: IrType::Ptr,
                });
                IrValue::Reg(r)
            }
        }
    }

    fn coerce_value(
        &mut self,
        fb: &mut FnBuilder,
        val: IrValue,
        from: &Type,
        to: &Type,
    ) -> IrValue {
        if from == to {
            return val;
        }
        if *to == Type::Any {
            return self.box_value(fb, val, from);
        }
        if *from == Type::Any && *to != Type::Any {
            return self.unbox_value(fb, val, to);
        }
        if *from == Type::Integer && (*to == Type::Decimal || *to == Type::Number) {
            let r = fb.fresh_reg();
            fb.emit(IrInst::IntToFloat { dst: r, val });
            return IrValue::Reg(r);
        }
        val
    }

    fn box_value(&mut self, fb: &mut FnBuilder, val: IrValue, ty: &Type) -> IrValue {
        if *ty == Type::Any || ty.is_heap_ref() && !matches!(ty, Type::Optional(_)) {
            return val;
        }
        let kind = type_to_value_kind(ty);
        let r = fb.fresh_reg();
        fb.emit(IrInst::BoxVal { dst: r, val, kind });
        IrValue::Reg(r)
    }

    fn unbox_value(&mut self, fb: &mut FnBuilder, val: IrValue, ty: &Type) -> IrValue {
        if *ty == Type::Any || *ty == Type::Unknown || ty.is_heap_ref() {
            return val;
        }
        let kind = type_to_value_kind(ty);
        let r = fb.fresh_reg();
        fb.emit(IrInst::UnboxVal { dst: r, val, kind });
        IrValue::Reg(r)
    }

    fn to_bool(&mut self, fb: &mut FnBuilder, val: IrValue, ty: &Type) -> IrValue {
        match ty {
            Type::Boolean => val,
            Type::Integer | Type::Char | Type::Number | Type::Decimal => {
                let dst = fb.fresh_reg();
                let ty = type_to_ir(ty);
                let rhs = if ty == IrType::F64 {
                    IrValue::ConstFloat(0.0)
                } else {
                    IrValue::ConstInt(0)
                };
                fb.emit(IrInst::BinOp {
                    dst,
                    ty,
                    op: IrBinOp::Ne,
                    lhs: val,
                    rhs,
                });
                IrValue::Reg(dst)
            }
            Type::Nothing => IrValue::ConstBool(false),
            _ => {
                let r = fb.fresh_reg();
                fb.emit(IrInst::CallRuntime {
                    dst: Some(r),
                    sym: "rl_any_to_bool".to_string(),
                    args: vec![(val, IrType::Ptr)],
                    ret_ty: IrType::Bool,
                });
                IrValue::Reg(r)
            }
        }
    }
}
