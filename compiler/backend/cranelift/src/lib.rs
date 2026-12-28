pub mod linker;

use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift_codegen::ir::{AbiParam, Block, InstBuilder, Signature, UserFuncName, types};
use cranelift_codegen::settings::{self, Configurable};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Variable};
use cranelift_module::{DataDescription, DataId, FuncId, Linkage, Module};
use cranelift_object::{ObjectBuilder, ObjectModule};
use rlang_ir::*;
use rlang_optimizer::OptLevel;
use std::collections::HashMap;
use std::path::Path;
use target_lexicon::Triple;

pub struct CompileOptions {
    pub opt_level: OptLevel,
    pub target_triple: Option<Triple>,
}

impl Default for CompileOptions {
    fn default() -> Self {
        Self {
            opt_level: OptLevel::Basic,
            target_triple: None,
        }
    }
}

pub fn compile_to_object(
    ir: &IrModule,
    obj_path: &Path,
    opts: &CompileOptions,
) -> Result<(), String> {
    let mut flag_builder = settings::builder();
    let opt_str = match opts.opt_level {
        OptLevel::None => "none",
        OptLevel::Basic => "speed",
        OptLevel::Release => "speed_and_size",
    };
    flag_builder
        .set("opt_level", opt_str)
        .map_err(|e| format!("Cranelift setting error: {}", e))?;
    flag_builder
        .set("is_pic", "true")
        .map_err(|e| format!("Cranelift PIC error: {}", e))?;

    let isa_builder = match &opts.target_triple {
        Some(triple) => cranelift_codegen::isa::lookup(triple.clone())
            .map_err(|e| format!("Unsupported target triple {}: {}", triple, e))?,
        None => cranelift_native::builder().map_err(|e| format!("Host ISA error: {}", e))?,
    };
    let isa = isa_builder
        .finish(settings::Flags::new(flag_builder))
        .map_err(|e| format!("ISA finish error: {}", e))?;

    let obj_builder = ObjectBuilder::new(
        isa,
        "rlang_module",
        cranelift_module::default_libcall_names(),
    )
    .map_err(|e| format!("ObjectBuilder error: {}", e))?;
    let mut module = ObjectModule::new(obj_builder);

    let ptr_ty = module.target_config().pointer_type();
    let call_conv = module.target_config().default_call_conv;

    // 1. Declare string literals as static data
    let mut string_ids: Vec<DataId> = Vec::with_capacity(ir.strings.len());
    for (idx, s) in ir.strings.iter().enumerate() {
        let name = format!("__rl_str_{}", idx);
        let id = module
            .declare_data(&name, Linkage::Local, false, false)
            .map_err(|e| format!("Data decl error: {}", e))?;
        let mut bytes = s.as_bytes().to_vec();
        bytes.push(0); // null-terminated C string
        let mut desc = DataDescription::new();
        desc.define(bytes.into_boxed_slice());
        module
            .define_data(id, &desc)
            .map_err(|e| format!("Data def error: {}", e))?;
        string_ids.push(id);
    }

    // 2. Declare all user functions
    let mut user_funcs: HashMap<String, FuncId> = HashMap::new();
    for f in &ir.functions {
        let mut sig = Signature::new(call_conv);
        for (_, pty) in &f.params {
            sig.params.push(AbiParam::new(ir_to_cl(*pty, ptr_ty)));
        }
        if f.ret_ty != IrType::Void {
            sig.returns.push(AbiParam::new(ir_to_cl(f.ret_ty, ptr_ty)));
        }
        let linkage = if f.is_entry {
            Linkage::Export
        } else {
            Linkage::Local
        };
        let fid = module
            .declare_function(&f.name, linkage, &sig)
            .map_err(|e| format!("Func decl error for {}: {}", f.name, e))?;
        user_funcs.insert(f.name.clone(), fid);
    }

    let mut rt_funcs: HashMap<String, FuncId> = HashMap::new();
    let mut fb_ctx = FunctionBuilderContext::new();

    // 3. Compile each IR function
    for f in &ir.functions {
        let fid = user_funcs[&f.name];
        let mut ctx = module.make_context();
        ctx.func.name = UserFuncName::user(0, fid.as_u32());
        for (_, pty) in &f.params {
            ctx.func
                .signature
                .params
                .push(AbiParam::new(ir_to_cl(*pty, ptr_ty)));
        }
        if f.ret_ty != IrType::Void {
            ctx.func
                .signature
                .returns
                .push(AbiParam::new(ir_to_cl(f.ret_ty, ptr_ty)));
        }

        {
            let mut builder = FunctionBuilder::new(&mut ctx.func, &mut fb_ctx);
            let mut cl_blocks: Vec<Block> = Vec::with_capacity(f.blocks.len());
            for _ in &f.blocks {
                cl_blocks.push(builder.create_block());
            }

            if !cl_blocks.is_empty() {
                builder.append_block_params_for_function_params(cl_blocks[0]);
            }

            // Declare local slots as Cranelift Variables
            let mut local_vars: Vec<Variable> = Vec::with_capacity(f.locals.len());
            for loc in &f.locals {
                let var = builder.declare_var(ir_to_cl(loc.ty, ptr_ty));
                local_vars.push(var);
            }

            // Declare SSA virtual registers as Cranelift Variables (offset after locals)
            let reg_base = f.locals.len() as u32;
            let mut reg_types: HashMap<usize, types::Type> = HashMap::new();
            for (i, (_, pty)) in f.params.iter().enumerate() {
                reg_types.insert(i, ir_to_cl(*pty, ptr_ty));
            }
            for b in &f.blocks {
                for inst in &b.insts {
                    match inst {
                        IrInst::Assign { dst, ty, .. }
                        | IrInst::BinOp { dst, ty, .. }
                        | IrInst::UnOp { dst, ty, .. }
                        | IrInst::LoadLocal { dst, ty, .. } => {
                            let cty = match inst {
                                IrInst::BinOp { op, .. } if is_cmp_op(*op) => types::I8,
                                _ => ir_to_cl(*ty, ptr_ty),
                            };
                            reg_types.insert(dst.0, cty);
                        }
                        IrInst::IntToFloat { dst, .. } => {
                            reg_types.insert(dst.0, types::F64);
                        }
                        IrInst::FloatToInt { dst, .. } => {
                            reg_types.insert(dst.0, types::I64);
                        }
                        IrInst::BoxVal { dst, .. } | IrInst::FuncAddr { dst, .. } => {
                            reg_types.insert(dst.0, ptr_ty);
                        }
                        IrInst::UnboxVal { dst, kind, .. } => {
                            let t = match kind {
                                ValueKind::Float => types::F64,
                                ValueKind::Bool => types::I8,
                                _ => types::I64,
                            };
                            reg_types.insert(dst.0, t);
                        }
                        IrInst::Call {
                            dst: Some(dst),
                            ret_ty,
                            ..
                        }
                        | IrInst::CallRuntime {
                            dst: Some(dst),
                            ret_ty,
                            ..
                        }
                        | IrInst::CallIndirect {
                            dst: Some(dst),
                            ret_ty,
                            ..
                        } => {
                            reg_types.insert(dst.0, ir_to_cl(*ret_ty, ptr_ty));
                        }
                        _ => {}
                    }
                }
            }

            let max_reg = f
                .next_reg
                .max(reg_types.keys().copied().max().map(|m| m + 1).unwrap_or(0));
            for r in 0..max_reg {
                let ty = reg_types.get(&r).copied().unwrap_or(types::I64);
                builder.declare_var(ty);
            }

            // Emit entry parameter bindings
            if !cl_blocks.is_empty() {
                builder.switch_to_block(cl_blocks[0]);
                let entry_params: Vec<_> = builder.block_params(cl_blocks[0]).to_vec();
                for (i, pval) in entry_params.into_iter().enumerate() {
                    let var = Variable::from_u32(reg_base + i as u32);
                    builder.def_var(var, pval);
                }
            }

            // Emit each block
            for (bidx, blk) in f.blocks.iter().enumerate() {
                if matches!(blk.term, IrTerm::Unreachable) && blk.insts.is_empty() && bidx > 0 {
                    continue;
                }
                if bidx > 0 {
                    builder.switch_to_block(cl_blocks[bidx]);
                }
                let mut terminated = false;

                for inst in &blk.insts {
                    if terminated {
                        break;
                    }
                    match inst {
                        IrInst::Assign { dst, ty, val } => {
                            let cty = ir_to_cl(*ty, ptr_ty);
                            let v = eval_val(
                                &mut builder,
                                &mut module,
                                &string_ids,
                                reg_base,
                                &reg_types,
                                val,
                                cty,
                                ptr_ty,
                            )?;
                            builder.def_var(Variable::from_u32(reg_base + dst.0 as u32), v);
                        }
                        IrInst::LoadLocal { dst, slot, .. } => {
                            let v = builder.use_var(local_vars[slot.0]);
                            builder.def_var(Variable::from_u32(reg_base + dst.0 as u32), v);
                        }
                        IrInst::StoreLocal { slot, val, ty } => {
                            let cty = ir_to_cl(*ty, ptr_ty);
                            let v = eval_val(
                                &mut builder,
                                &mut module,
                                &string_ids,
                                reg_base,
                                &reg_types,
                                val,
                                cty,
                                ptr_ty,
                            )?;
                            builder.def_var(local_vars[slot.0], v);
                        }
                        IrInst::BinOp {
                            dst,
                            ty,
                            op,
                            lhs,
                            rhs,
                        } => {
                            let cty = ir_to_cl(*ty, ptr_ty);
                            let lv = eval_val(
                                &mut builder,
                                &mut module,
                                &string_ids,
                                reg_base,
                                &reg_types,
                                lhs,
                                cty,
                                ptr_ty,
                            )?;
                            let rv = eval_val(
                                &mut builder,
                                &mut module,
                                &string_ids,
                                reg_base,
                                &reg_types,
                                rhs,
                                cty,
                                ptr_ty,
                            )?;
                            let res = emit_cl_binop(&mut builder, cty, *op, lv, rv);
                            builder.def_var(Variable::from_u32(reg_base + dst.0 as u32), res);
                        }
                        IrInst::UnOp {
                            dst,
                            ty,
                            op,
                            operand,
                        } => {
                            let cty = ir_to_cl(*ty, ptr_ty);
                            let ov = eval_val(
                                &mut builder,
                                &mut module,
                                &string_ids,
                                reg_base,
                                &reg_types,
                                operand,
                                cty,
                                ptr_ty,
                            )?;
                            let res = match op {
                                IrUnOp::Neg => {
                                    if cty == types::F64 {
                                        builder.ins().fneg(ov)
                                    } else {
                                        builder.ins().ineg(ov)
                                    }
                                }
                                IrUnOp::Not => {
                                    let one = builder.ins().iconst(types::I8, 1);
                                    builder.ins().bxor(ov, one)
                                }
                            };
                            builder.def_var(Variable::from_u32(reg_base + dst.0 as u32), res);
                        }
                        IrInst::IntToFloat { dst, val } => {
                            let v = eval_val(
                                &mut builder,
                                &mut module,
                                &string_ids,
                                reg_base,
                                &reg_types,
                                val,
                                types::I64,
                                ptr_ty,
                            )?;
                            let fval = builder.ins().fcvt_from_sint(types::F64, v);
                            builder.def_var(Variable::from_u32(reg_base + dst.0 as u32), fval);
                        }
                        IrInst::FloatToInt { dst, val } => {
                            let v = eval_val(
                                &mut builder,
                                &mut module,
                                &string_ids,
                                reg_base,
                                &reg_types,
                                val,
                                types::F64,
                                ptr_ty,
                            )?;
                            let ival = builder.ins().fcvt_to_sint_sat(types::I64, v);
                            builder.def_var(Variable::from_u32(reg_base + dst.0 as u32), ival);
                        }
                        IrInst::BoxVal { dst, val, kind } => {
                            let (sym, arg_ty) = match kind {
                                ValueKind::Int => ("rl_box_int", types::I64),
                                ValueKind::Float => ("rl_box_float", types::F64),
                                ValueKind::Bool => ("rl_box_bool", types::I8),
                                ValueKind::Char => ("rl_box_char", types::I64),
                                ValueKind::Nothing => ("rl_box_nothing", types::I64),
                                ValueKind::Ptr => ("rl_retain", ptr_ty),
                            };
                            let fid = ensure_rt_func(
                                &mut module,
                                &mut rt_funcs,
                                sym,
                                if *kind == ValueKind::Nothing {
                                    &[]
                                } else {
                                    std::slice::from_ref(&arg_ty)
                                },
                                Some(ptr_ty),
                                call_conv,
                            )?;
                            let fref = module.declare_func_in_func(fid, builder.func);
                            let call = if *kind == ValueKind::Nothing {
                                builder.ins().call(fref, &[])
                            } else {
                                let av = eval_val(
                                    &mut builder,
                                    &mut module,
                                    &string_ids,
                                    reg_base,
                                    &reg_types,
                                    val,
                                    arg_ty,
                                    ptr_ty,
                                )?;
                                builder.ins().call(fref, &[av])
                            };
                            let res = builder.inst_results(call)[0];
                            builder.def_var(Variable::from_u32(reg_base + dst.0 as u32), res);
                        }
                        IrInst::UnboxVal { dst, val, kind } => {
                            let (sym, ret_cl) = match kind {
                                ValueKind::Int => ("rl_unbox_int", types::I64),
                                ValueKind::Float => ("rl_unbox_float", types::F64),
                                ValueKind::Bool => ("rl_unbox_bool", types::I8),
                                ValueKind::Char => ("rl_unbox_char", types::I64),
                                _ => ("rl_unbox_int", types::I64),
                            };
                            let fid = ensure_rt_func(
                                &mut module,
                                &mut rt_funcs,
                                sym,
                                &[ptr_ty],
                                Some(ret_cl),
                                call_conv,
                            )?;
                            let fref = module.declare_func_in_func(fid, builder.func);
                            let av = eval_val(
                                &mut builder,
                                &mut module,
                                &string_ids,
                                reg_base,
                                &reg_types,
                                val,
                                ptr_ty,
                                ptr_ty,
                            )?;
                            let call = builder.ins().call(fref, &[av]);
                            let res = builder.inst_results(call)[0];
                            builder.def_var(Variable::from_u32(reg_base + dst.0 as u32), res);
                        }
                        IrInst::FuncAddr { dst, func } => {
                            if let Some(&target_fid) = user_funcs.get(func) {
                                let fref = module.declare_func_in_func(target_fid, builder.func);
                                let addr = builder.ins().func_addr(ptr_ty, fref);
                                builder.def_var(Variable::from_u32(reg_base + dst.0 as u32), addr);
                            } else {
                                let z = builder.ins().iconst(ptr_ty, 0);
                                builder.def_var(Variable::from_u32(reg_base + dst.0 as u32), z);
                            }
                        }
                        IrInst::Call {
                            dst,
                            func,
                            args,
                            ret_ty,
                        } => {
                            if let Some(&target_fid) = user_funcs.get(func) {
                                let target_ir = ir.functions.iter().find(|x| &x.name == func);
                                let mut cl_args = Vec::with_capacity(args.len());
                                for (idx, a) in args.iter().enumerate() {
                                    let pty = target_ir
                                        .and_then(|tf| tf.params.get(idx))
                                        .map(|(_, t)| ir_to_cl(*t, ptr_ty))
                                        .unwrap_or(types::I64);
                                    cl_args.push(eval_val(
                                        &mut builder,
                                        &mut module,
                                        &string_ids,
                                        reg_base,
                                        &reg_types,
                                        a,
                                        pty,
                                        ptr_ty,
                                    )?);
                                }
                                let fref = module.declare_func_in_func(target_fid, builder.func);
                                let call = builder.ins().call(fref, &cl_args);
                                if let Some(d) = dst {
                                    if *ret_ty != IrType::Void {
                                        let res = builder.inst_results(call)[0];
                                        builder.def_var(
                                            Variable::from_u32(reg_base + d.0 as u32),
                                            res,
                                        );
                                    }
                                }
                            }
                        }
                        IrInst::CallRuntime {
                            dst,
                            sym,
                            args,
                            ret_ty,
                        } => {
                            let param_tys: Vec<types::Type> =
                                args.iter().map(|(_, t)| ir_to_cl(*t, ptr_ty)).collect();
                            let ret_opt = if *ret_ty == IrType::Void {
                                None
                            } else {
                                Some(ir_to_cl(*ret_ty, ptr_ty))
                            };
                            let fid = ensure_rt_func(
                                &mut module,
                                &mut rt_funcs,
                                sym,
                                &param_tys,
                                ret_opt,
                                call_conv,
                            )?;
                            let mut cl_args = Vec::with_capacity(args.len());
                            for (a, t) in args {
                                cl_args.push(eval_val(
                                    &mut builder,
                                    &mut module,
                                    &string_ids,
                                    reg_base,
                                    &reg_types,
                                    a,
                                    ir_to_cl(*t, ptr_ty),
                                    ptr_ty,
                                )?);
                            }
                            let fref = module.declare_func_in_func(fid, builder.func);
                            let call = builder.ins().call(fref, &cl_args);
                            if let (Some(d), Some(_)) = (dst, ret_opt) {
                                let res = builder.inst_results(call)[0];
                                builder.def_var(Variable::from_u32(reg_base + d.0 as u32), res);
                            }
                        }
                        IrInst::CallIndirect {
                            dst, closure, args, ..
                        } => {
                            let sym = match args.len() {
                                0 => "rl_closure_call0",
                                1 => "rl_closure_call1",
                                2 => "rl_closure_call2",
                                _ => {
                                    return Err(
                                        "Closures currently accept at most two arguments.".into()
                                    );
                                }
                            };
                            let mut param_tys = vec![ptr_ty];
                            for _ in 0..args.len().min(2) {
                                param_tys.push(ptr_ty);
                            }
                            let fid = ensure_rt_func(
                                &mut module,
                                &mut rt_funcs,
                                sym,
                                &param_tys,
                                Some(ptr_ty),
                                call_conv,
                            )?;
                            let mut cl_args = vec![eval_val(
                                &mut builder,
                                &mut module,
                                &string_ids,
                                reg_base,
                                &reg_types,
                                closure,
                                ptr_ty,
                                ptr_ty,
                            )?];
                            for (a, _) in args.iter().take(2) {
                                cl_args.push(eval_val(
                                    &mut builder,
                                    &mut module,
                                    &string_ids,
                                    reg_base,
                                    &reg_types,
                                    a,
                                    ptr_ty,
                                    ptr_ty,
                                )?);
                            }
                            let fref = module.declare_func_in_func(fid, builder.func);
                            let call = builder.ins().call(fref, &cl_args);
                            if let Some(d) = dst {
                                let res = builder.inst_results(call)[0];
                                builder.def_var(Variable::from_u32(reg_base + d.0 as u32), res);
                            }
                        }
                        IrInst::CheckError { catch_bb, span } => {
                            let fid = ensure_rt_func(
                                &mut module,
                                &mut rt_funcs,
                                "rl_has_error_at",
                                &[types::I64, types::I64, types::I64],
                                Some(types::I8),
                                call_conv,
                            )?;
                            let fref = module.declare_func_in_func(fid, builder.func);
                            let loc = [span.file_id, span.line, span.column]
                                .map(|v| builder.ins().iconst(types::I64, v as i64));
                            let call = builder.ins().call(fref, &loc);
                            let flag = builder.inst_results(call)[0];
                            let cont_bb = builder.create_block();
                            builder
                                .ins()
                                .brif(flag, cl_blocks[catch_bb.0], &[], cont_bb, &[]);
                            builder.switch_to_block(cont_bb);
                        }
                        IrInst::DebugHook { file_id, line, col } => {
                            let fid = ensure_rt_func(
                                &mut module,
                                &mut rt_funcs,
                                "rl_dbg_hook",
                                &[types::I64, types::I64, types::I64],
                                None,
                                call_conv,
                            )?;
                            let fref = module.declare_func_in_func(fid, builder.func);
                            let a0 = builder.ins().iconst(types::I64, *file_id as i64);
                            let a1 = builder.ins().iconst(types::I64, *line as i64);
                            let a2 = builder.ins().iconst(types::I64, *col as i64);
                            builder.ins().call(fref, &[a0, a1, a2]);
                        }
                    }
                }

                if !terminated {
                    match &blk.term {
                        IrTerm::Jump(target) => {
                            builder.ins().jump(cl_blocks[target.0], &[]);
                        }
                        IrTerm::Branch {
                            cond,
                            then_bb,
                            else_bb,
                        } => {
                            let cv = eval_val(
                                &mut builder,
                                &mut module,
                                &string_ids,
                                reg_base,
                                &reg_types,
                                cond,
                                types::I8,
                                ptr_ty,
                            )?;
                            builder.ins().brif(
                                cv,
                                cl_blocks[then_bb.0],
                                &[],
                                cl_blocks[else_bb.0],
                                &[],
                            );
                        }
                        IrTerm::Return(opt) => {
                            if f.ret_ty == IrType::Void {
                                builder.ins().return_(&[]);
                            } else if let Some(v) = opt {
                                let rty = ir_to_cl(f.ret_ty, ptr_ty);
                                let rv = eval_val(
                                    &mut builder,
                                    &mut module,
                                    &string_ids,
                                    reg_base,
                                    &reg_types,
                                    v,
                                    rty,
                                    ptr_ty,
                                )?;
                                builder.ins().return_(&[rv]);
                            } else {
                                let z = builder.ins().iconst(ir_to_cl(f.ret_ty, ptr_ty), 0);
                                builder.ins().return_(&[z]);
                            }
                        }
                        IrTerm::Unreachable => {
                            if f.ret_ty == IrType::Void {
                                builder.ins().return_(&[]);
                            } else {
                                let rty = ir_to_cl(f.ret_ty, ptr_ty);
                                let z = if rty == types::F64 {
                                    builder.ins().f64const(0.0)
                                } else {
                                    builder.ins().iconst(rty, 0)
                                };
                                builder.ins().return_(&[z]);
                            }
                        }
                    }
                    let _ = &mut terminated;
                }
            }

            builder.seal_all_blocks();
            builder.finalize(module.target_config());
        }

        module
            .define_function(fid, &mut ctx)
            .map_err(|e| format!("Cranelift define_function error in {}: {:?}", f.name, e))?;
        module.clear_context(&mut ctx);
    }

    // 4. Generate C `main(argc, argv) -> i32` wrapper calling `rl_rt_init`, `rlang_main`, `rl_report_uncaught_error`, `rl_rt_shutdown`
    if let Some(&entry_fid) = user_funcs.get("rlang_main") {
        let mut sig = Signature::new(call_conv);
        sig.params.push(AbiParam::new(types::I32));
        sig.params.push(AbiParam::new(ptr_ty));
        sig.returns.push(AbiParam::new(types::I32));
        let main_id = module
            .declare_function("main", Linkage::Export, &sig)
            .map_err(|e| format!("Declare main error: {}", e))?;

        let init_id = ensure_rt_func(
            &mut module,
            &mut rt_funcs,
            "rl_rt_init",
            &[types::I32, ptr_ty],
            None,
            call_conv,
        )?;
        let report_id = ensure_rt_func(
            &mut module,
            &mut rt_funcs,
            "rl_report_uncaught_error",
            &[],
            Some(types::I32),
            call_conv,
        )?;
        let shutdown_id = ensure_rt_func(
            &mut module,
            &mut rt_funcs,
            "rl_rt_shutdown",
            &[],
            None,
            call_conv,
        )?;

        let mut ctx = module.make_context();
        ctx.func.name = UserFuncName::user(0, main_id.as_u32());
        ctx.func.signature = sig;
        {
            let mut builder = FunctionBuilder::new(&mut ctx.func, &mut fb_ctx);
            let bb = builder.create_block();
            builder.append_block_params_for_function_params(bb);
            builder.switch_to_block(bb);
            let argc = builder.block_params(bb)[0];
            let argv = builder.block_params(bb)[1];

            let init_ref = module.declare_func_in_func(init_id, builder.func);
            builder.ins().call(init_ref, &[argc, argv]);

            let entry_ref = module.declare_func_in_func(entry_fid, builder.func);
            builder.ins().call(entry_ref, &[]);

            let report_ref = module.declare_func_in_func(report_id, builder.func);
            let rc_call = builder.ins().call(report_ref, &[]);
            let rc = builder.inst_results(rc_call)[0];

            let shut_ref = module.declare_func_in_func(shutdown_id, builder.func);
            builder.ins().call(shut_ref, &[]);

            builder.ins().return_(&[rc]);
            builder.seal_all_blocks();
            builder.finalize(module.target_config());
        }
        module
            .define_function(main_id, &mut ctx)
            .map_err(|e| format!("Define main error: {:?}", e))?;
        module.clear_context(&mut ctx);
    }

    let product = module.finish();
    let bytes = product
        .emit()
        .map_err(|e| format!("Object emit error: {}", e))?;
    if let Some(parent) = obj_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("Create dir error: {}", e))?;
    }
    std::fs::write(obj_path, bytes).map_err(|e| format!("Write object file error: {}", e))?;
    Ok(())
}

fn ir_to_cl(ty: IrType, ptr_ty: types::Type) -> types::Type {
    match ty {
        IrType::I64 => types::I64,
        IrType::F64 => types::F64,
        IrType::Bool => types::I8,
        IrType::Ptr => ptr_ty,
        IrType::Void => types::I64,
    }
}

fn is_cmp_op(op: IrBinOp) -> bool {
    matches!(
        op,
        IrBinOp::Eq | IrBinOp::Ne | IrBinOp::Lt | IrBinOp::Le | IrBinOp::Gt | IrBinOp::Ge
    )
}

fn ensure_rt_func(
    module: &mut ObjectModule,
    cache: &mut HashMap<String, FuncId>,
    name: &str,
    params: &[types::Type],
    ret: Option<types::Type>,
    call_conv: cranelift_codegen::isa::CallConv,
) -> Result<FuncId, String> {
    if let Some(&id) = cache.get(name) {
        return Ok(id);
    }
    let mut sig = Signature::new(call_conv);
    for &p in params {
        sig.params.push(AbiParam::new(p));
    }
    if let Some(r) = ret {
        sig.returns.push(AbiParam::new(r));
    }
    let id = module
        .declare_function(name, Linkage::Import, &sig)
        .map_err(|e| format!("Import runtime fn {} failed: {}", name, e))?;
    cache.insert(name.to_string(), id);
    Ok(id)
}

#[allow(clippy::too_many_arguments)]
fn eval_val(
    builder: &mut FunctionBuilder,
    module: &mut ObjectModule,
    string_ids: &[DataId],
    reg_base: u32,
    reg_types: &HashMap<usize, types::Type>,
    val: &IrValue,
    expected: types::Type,
    ptr_ty: types::Type,
) -> Result<cranelift_codegen::ir::Value, String> {
    let raw = match val {
        IrValue::Reg(r) => {
            let v = builder.use_var(Variable::from_u32(reg_base + r.0 as u32));
            let actual = reg_types.get(&r.0).copied().unwrap_or(expected);
            if actual == expected {
                return Ok(v);
            }
            if actual == types::I64 && expected == types::F64 {
                return Ok(builder.ins().fcvt_from_sint(types::F64, v));
            }
            if actual == types::I8 && expected == types::I64 {
                return Ok(builder.ins().uextend(types::I64, v));
            }
            if actual == types::I64 && expected == types::I8 {
                return Ok(builder.ins().ireduce(types::I8, v));
            }
            v
        }
        IrValue::ConstInt(i) => {
            if expected == types::F64 {
                builder.ins().f64const(*i as f64)
            } else if expected == types::I8 {
                builder.ins().iconst(types::I8, i64::from(*i != 0))
            } else {
                builder.ins().iconst(expected, *i)
            }
        }
        IrValue::ConstFloat(f) => builder.ins().f64const(*f),
        IrValue::ConstBool(b) => {
            if expected == types::I64 {
                builder.ins().iconst(types::I64, i64::from(*b))
            } else {
                builder.ins().iconst(types::I8, i64::from(*b))
            }
        }
        IrValue::ConstStr(idx) => {
            let did = string_ids[*idx];
            let gv = module.declare_data_in_func(did, builder.func);
            builder.ins().symbol_value(ptr_ty, gv)
        }
        IrValue::ConstNull => builder.ins().iconst(expected, 0),
    };
    Ok(raw)
}

fn emit_cl_binop(
    builder: &mut FunctionBuilder,
    ty: types::Type,
    op: IrBinOp,
    lhs: cranelift_codegen::ir::Value,
    rhs: cranelift_codegen::ir::Value,
) -> cranelift_codegen::ir::Value {
    if ty == types::F64 {
        match op {
            IrBinOp::Add => builder.ins().fadd(lhs, rhs),
            IrBinOp::Sub => builder.ins().fsub(lhs, rhs),
            IrBinOp::Mul => builder.ins().fmul(lhs, rhs),
            IrBinOp::Div => builder.ins().fdiv(lhs, rhs),
            IrBinOp::Mod => {
                let quotient = builder.ins().fdiv(lhs, rhs);
                let whole = builder.ins().trunc(quotient);
                let multiple = builder.ins().fmul(whole, rhs);
                builder.ins().fsub(lhs, multiple)
            }
            IrBinOp::Eq => builder.ins().fcmp(FloatCC::Equal, lhs, rhs),
            IrBinOp::Ne => builder.ins().fcmp(FloatCC::NotEqual, lhs, rhs),
            IrBinOp::Lt => builder.ins().fcmp(FloatCC::LessThan, lhs, rhs),
            IrBinOp::Le => builder.ins().fcmp(FloatCC::LessThanOrEqual, lhs, rhs),
            IrBinOp::Gt => builder.ins().fcmp(FloatCC::GreaterThan, lhs, rhs),
            IrBinOp::Ge => builder.ins().fcmp(FloatCC::GreaterThanOrEqual, lhs, rhs),
            IrBinOp::And => builder.ins().band(lhs, rhs),
            IrBinOp::Or => builder.ins().bor(lhs, rhs),
        }
    } else {
        match op {
            IrBinOp::Add => builder.ins().iadd(lhs, rhs),
            IrBinOp::Sub => builder.ins().isub(lhs, rhs),
            IrBinOp::Mul => builder.ins().imul(lhs, rhs),
            IrBinOp::Div => builder.ins().sdiv(lhs, rhs),
            IrBinOp::Mod => builder.ins().srem(lhs, rhs),
            IrBinOp::Eq => builder.ins().icmp(IntCC::Equal, lhs, rhs),
            IrBinOp::Ne => builder.ins().icmp(IntCC::NotEqual, lhs, rhs),
            IrBinOp::Lt => builder.ins().icmp(IntCC::SignedLessThan, lhs, rhs),
            IrBinOp::Le => builder.ins().icmp(IntCC::SignedLessThanOrEqual, lhs, rhs),
            IrBinOp::Gt => builder.ins().icmp(IntCC::SignedGreaterThan, lhs, rhs),
            IrBinOp::Ge => builder
                .ins()
                .icmp(IntCC::SignedGreaterThanOrEqual, lhs, rhs),
            IrBinOp::And => builder.ins().band(lhs, rhs),
            IrBinOp::Or => builder.ins().bor(lhs, rhs),
        }
    }
}
