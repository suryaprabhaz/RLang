use rlang_ir::*;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OptLevel {
    None,
    Basic,
    Release,
}

pub fn optimize(module: &mut IrModule, level: OptLevel) {
    if level == OptLevel::None {
        return;
    }
    for func in &mut module.functions {
        fold_and_propagate(func);
        local_cse(func);
        eliminate_dead_code(func);
        simplify_cfg(func);
    }
    if level == OptLevel::Release {
        inline_small_functions(module);
        for func in &mut module.functions {
            fold_and_propagate(func);
            eliminate_dead_code(func);
            simplify_cfg(func);
        }
    }
}

fn fold_and_propagate(func: &mut IrFunction) {
    let mut consts: HashMap<Reg, IrValue> = HashMap::new();
    for block in &mut func.blocks {
        consts.clear();
        for inst in &mut block.insts {
            substitute_inst(inst, &consts);
            match inst {
                IrInst::Assign { dst, val, .. } => {
                    if is_const_or_reg(val) {
                        consts.insert(*dst, val.clone());
                    }
                }
                IrInst::BinOp {
                    dst,
                    ty,
                    op,
                    lhs,
                    rhs,
                } => {
                    if let Some(folded) = try_fold_binop(*ty, *op, lhs, rhs) {
                        let d = *dst;
                        let t = if matches!(folded, IrValue::ConstBool(_)) {
                            IrType::Bool
                        } else {
                            *ty
                        };
                        *inst = IrInst::Assign {
                            dst: d,
                            ty: t,
                            val: folded.clone(),
                        };
                        consts.insert(d, folded);
                    }
                }
                IrInst::UnOp {
                    dst,
                    ty,
                    op,
                    operand,
                } => {
                    if let Some(folded) = try_fold_unop(*op, operand) {
                        let d = *dst;
                        let t = if matches!(folded, IrValue::ConstBool(_)) {
                            IrType::Bool
                        } else {
                            *ty
                        };
                        *inst = IrInst::Assign {
                            dst: d,
                            ty: t,
                            val: folded.clone(),
                        };
                        consts.insert(d, folded);
                    }
                }
                _ => {}
            }
        }
        if let IrTerm::Branch { cond, .. } = &mut block.term {
            *cond = resolve_val(cond, &consts);
        } else if let IrTerm::Return(Some(v)) = &mut block.term {
            *v = resolve_val(v, &consts);
        }
    }
}

fn is_const_or_reg(v: &IrValue) -> bool {
    matches!(
        v,
        IrValue::ConstInt(_) | IrValue::ConstFloat(_) | IrValue::ConstBool(_) | IrValue::Reg(_)
    )
}

fn resolve_val(v: &IrValue, map: &HashMap<Reg, IrValue>) -> IrValue {
    let mut cur = v.clone();
    let mut hops = 0;
    while let IrValue::Reg(r) = cur {
        if let Some(next) = map.get(&r) {
            cur = next.clone();
            hops += 1;
            if hops > 16 {
                break;
            }
        } else {
            break;
        }
    }
    cur
}

fn substitute_inst(inst: &mut IrInst, map: &HashMap<Reg, IrValue>) {
    match inst {
        IrInst::Assign { val, .. } => *val = resolve_val(val, map),
        IrInst::BinOp { lhs, rhs, .. } => {
            *lhs = resolve_val(lhs, map);
            *rhs = resolve_val(rhs, map);
        }
        IrInst::UnOp { operand, .. } => *operand = resolve_val(operand, map),
        IrInst::StoreLocal { val, .. } => *val = resolve_val(val, map),
        IrInst::IntToFloat { val, .. } | IrInst::FloatToInt { val, .. } => {
            *val = resolve_val(val, map);
        }
        IrInst::BoxVal { val, .. } | IrInst::UnboxVal { val, .. } => {
            *val = resolve_val(val, map);
        }
        IrInst::Call { args, .. } => {
            for a in args {
                *a = resolve_val(a, map);
            }
        }
        IrInst::CallRuntime { args, .. } => {
            for (a, _) in args {
                *a = resolve_val(a, map);
            }
        }
        IrInst::CallIndirect { closure, args, .. } => {
            *closure = resolve_val(closure, map);
            for (a, _) in args {
                *a = resolve_val(a, map);
            }
        }
        _ => {}
    }
}

fn try_fold_binop(ty: IrType, op: IrBinOp, lhs: &IrValue, rhs: &IrValue) -> Option<IrValue> {
    match (lhs, rhs) {
        (IrValue::ConstInt(a), IrValue::ConstInt(b)) => match op {
            IrBinOp::Add => Some(IrValue::ConstInt(a.wrapping_add(*b))),
            IrBinOp::Sub => Some(IrValue::ConstInt(a.wrapping_sub(*b))),
            IrBinOp::Mul => Some(IrValue::ConstInt(a.wrapping_mul(*b))),
            IrBinOp::Div if *b != 0 => a.checked_div(*b).map(IrValue::ConstInt),
            IrBinOp::Mod if *b != 0 => a.checked_rem(*b).map(IrValue::ConstInt),
            IrBinOp::Eq => Some(IrValue::ConstBool(a == b)),
            IrBinOp::Ne => Some(IrValue::ConstBool(a != b)),
            IrBinOp::Lt => Some(IrValue::ConstBool(a < b)),
            IrBinOp::Le => Some(IrValue::ConstBool(a <= b)),
            IrBinOp::Gt => Some(IrValue::ConstBool(a > b)),
            IrBinOp::Ge => Some(IrValue::ConstBool(a >= b)),
            _ => None,
        },
        (IrValue::ConstFloat(a), IrValue::ConstFloat(b)) => match op {
            IrBinOp::Add => Some(IrValue::ConstFloat(a + b)),
            IrBinOp::Sub => Some(IrValue::ConstFloat(a - b)),
            IrBinOp::Mul => Some(IrValue::ConstFloat(a * b)),
            IrBinOp::Div if *b != 0.0 => Some(IrValue::ConstFloat(a / b)),
            IrBinOp::Eq => Some(IrValue::ConstBool(a == b)),
            IrBinOp::Ne => Some(IrValue::ConstBool(a != b)),
            IrBinOp::Lt => Some(IrValue::ConstBool(a < b)),
            IrBinOp::Le => Some(IrValue::ConstBool(a <= b)),
            IrBinOp::Gt => Some(IrValue::ConstBool(a > b)),
            IrBinOp::Ge => Some(IrValue::ConstBool(a >= b)),
            _ => None,
        },
        (IrValue::ConstBool(a), IrValue::ConstBool(b)) => match op {
            IrBinOp::And => Some(IrValue::ConstBool(*a && *b)),
            IrBinOp::Or => Some(IrValue::ConstBool(*a || *b)),
            IrBinOp::Eq => Some(IrValue::ConstBool(a == b)),
            IrBinOp::Ne => Some(IrValue::ConstBool(a != b)),
            _ => None,
        },
        // Algebraic identities
        (x, IrValue::ConstInt(0)) if ty == IrType::I64 && op == IrBinOp::Add => Some(x.clone()),
        (IrValue::ConstInt(0), x) if ty == IrType::I64 && op == IrBinOp::Add => Some(x.clone()),
        (x, IrValue::ConstInt(1)) if ty == IrType::I64 && op == IrBinOp::Mul => Some(x.clone()),
        (IrValue::ConstInt(1), x) if ty == IrType::I64 && op == IrBinOp::Mul => Some(x.clone()),
        (_, IrValue::ConstInt(0)) if ty == IrType::I64 && op == IrBinOp::Mul => {
            Some(IrValue::ConstInt(0))
        }
        _ => None,
    }
}

fn try_fold_unop(op: IrUnOp, operand: &IrValue) -> Option<IrValue> {
    match (op, operand) {
        (IrUnOp::Neg, IrValue::ConstInt(v)) => Some(IrValue::ConstInt(v.wrapping_neg())),
        (IrUnOp::Neg, IrValue::ConstFloat(v)) => Some(IrValue::ConstFloat(-v)),
        (IrUnOp::Not, IrValue::ConstBool(b)) => Some(IrValue::ConstBool(!b)),
        _ => None,
    }
}

fn local_cse(func: &mut IrFunction) {
    #[derive(Hash, PartialEq, Eq)]
    enum ExprKey {
        Bin(IrBinOp, String, String),
        Un(IrUnOp, String),
    }

    fn val_key(v: &IrValue) -> Option<String> {
        match v {
            IrValue::Reg(r) => Some(format!("r{}", r.0)),
            IrValue::ConstInt(i) => Some(format!("i{}", i)),
            IrValue::ConstBool(b) => Some(format!("b{}", b)),
            _ => None,
        }
    }

    for block in &mut func.blocks {
        let mut seen: HashMap<ExprKey, Reg> = HashMap::new();
        for inst in &mut block.insts {
            match inst {
                IrInst::BinOp {
                    dst,
                    ty,
                    op,
                    lhs,
                    rhs,
                } if *op != IrBinOp::Div && *op != IrBinOp::Mod => {
                    if let (Some(lk), Some(rk)) = (val_key(lhs), val_key(rhs)) {
                        let key = ExprKey::Bin(*op, lk, rk);
                        if let Some(&prev) = seen.get(&key) {
                            *inst = IrInst::Assign {
                                dst: *dst,
                                ty: *ty,
                                val: IrValue::Reg(prev),
                            };
                        } else {
                            seen.insert(key, *dst);
                        }
                    }
                }
                IrInst::UnOp {
                    dst,
                    ty,
                    op,
                    operand,
                } => {
                    if let Some(ok) = val_key(operand) {
                        let key = ExprKey::Un(*op, ok);
                        if let Some(&prev) = seen.get(&key) {
                            *inst = IrInst::Assign {
                                dst: *dst,
                                ty: *ty,
                                val: IrValue::Reg(prev),
                            };
                        } else {
                            seen.insert(key, *dst);
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

fn eliminate_dead_code(func: &mut IrFunction) {
    let mut used = HashSet::new();
    let collect_val = |v: &IrValue, set: &mut HashSet<Reg>| {
        if let IrValue::Reg(r) = v {
            set.insert(*r);
        }
    };

    for block in &func.blocks {
        for inst in &block.insts {
            match inst {
                IrInst::Assign { val, .. }
                | IrInst::StoreLocal { val, .. }
                | IrInst::IntToFloat { val, .. }
                | IrInst::FloatToInt { val, .. }
                | IrInst::BoxVal { val, .. }
                | IrInst::UnboxVal { val, .. } => collect_val(val, &mut used),
                IrInst::BinOp { lhs, rhs, .. } => {
                    collect_val(lhs, &mut used);
                    collect_val(rhs, &mut used);
                }
                IrInst::UnOp { operand, .. } => collect_val(operand, &mut used),
                IrInst::Call { args, .. } => {
                    for a in args {
                        collect_val(a, &mut used);
                    }
                }
                IrInst::CallRuntime { args, .. } => {
                    for (a, _) in args {
                        collect_val(a, &mut used);
                    }
                }
                IrInst::CallIndirect { closure, args, .. } => {
                    collect_val(closure, &mut used);
                    for (a, _) in args {
                        collect_val(a, &mut used);
                    }
                }
                _ => {}
            }
        }
        match &block.term {
            IrTerm::Branch { cond, .. } => collect_val(cond, &mut used),
            IrTerm::Return(Some(v)) => collect_val(v, &mut used),
            _ => {}
        }
    }

    for block in &mut func.blocks {
        block.insts.retain(|inst| match inst {
            IrInst::Assign { dst, .. }
            | IrInst::UnOp { dst, .. }
            | IrInst::IntToFloat { dst, .. }
            | IrInst::FloatToInt { dst, .. }
            | IrInst::FuncAddr { dst, .. } => used.contains(dst),
            IrInst::BinOp { dst, op, .. } if *op != IrBinOp::Div && *op != IrBinOp::Mod => {
                used.contains(dst)
            }
            _ => true,
        });
    }
}

fn simplify_cfg(func: &mut IrFunction) {
    for block in &mut func.blocks {
        if let IrTerm::Branch {
            cond: IrValue::ConstBool(b),
            then_bb,
            else_bb,
        } = block.term
        {
            block.term = IrTerm::Jump(if b { then_bb } else { else_bb });
        }
    }

    // Mark reachable blocks via BFS from BlockId(0)
    let mut reachable = HashSet::new();
    let mut queue = vec![BlockId(0)];
    while let Some(bb) = queue.pop() {
        if !reachable.insert(bb.0) {
            continue;
        }
        if let Some(b) = func.blocks.get(bb.0) {
            for inst in &b.insts {
                if let IrInst::CheckError { catch_bb, .. } = inst {
                    queue.push(*catch_bb);
                }
            }
            match b.term {
                IrTerm::Jump(t) => queue.push(t),
                IrTerm::Branch {
                    then_bb, else_bb, ..
                } => {
                    queue.push(then_bb);
                    queue.push(else_bb);
                }
                _ => {}
            }
        }
    }
    for (idx, b) in func.blocks.iter_mut().enumerate() {
        if !reachable.contains(&idx) {
            b.insts.clear();
            b.term = IrTerm::Unreachable;
        }
    }
}

fn inline_small_functions(module: &mut IrModule) {
    // Identify small single-block pure/leaf functions (<= 8 insts, no calls, not entry)
    let mut candidates: HashMap<String, IrFunction> = HashMap::new();
    for f in &module.functions {
        if !f.is_entry && f.blocks.len() == 1 && f.blocks[0].insts.len() <= 8 {
            // Only inline instructions the register remapper handles.
            let unsupported = f.blocks[0].insts.iter().any(|i| {
                !matches!(
                    i,
                    IrInst::StoreLocal { .. }
                        | IrInst::LoadLocal { .. }
                        | IrInst::BinOp { .. }
                        | IrInst::Assign { .. }
                )
            });
            if !unsupported && matches!(f.blocks[0].term, IrTerm::Return(Some(_))) {
                candidates.insert(f.name.clone(), f.clone());
            }
        }
    }
    if candidates.is_empty() {
        return;
    }

    for func in &mut module.functions {
        if candidates.contains_key(&func.name) {
            continue;
        }
        let mut next = func.next_reg;
        for b_idx in 0..func.blocks.len() {
            let mut new_insts = Vec::with_capacity(func.blocks[b_idx].insts.len());
            let old_insts = std::mem::take(&mut func.blocks[b_idx].insts);
            for inst in old_insts {
                if let IrInst::Call {
                    dst: Some(dst),
                    ref func,
                    ref args,
                    ret_ty,
                } = inst
                {
                    if let Some(callee) = candidates.get(func) {
                        if args.len() == callee.params.len() {
                            // Map callee registers & locals cleanly into caller
                            let mut reg_map: HashMap<Reg, IrValue> = HashMap::new();
                            let mut slot_map: HashMap<LocalSlot, IrValue> = HashMap::new();
                            for (pi, arg) in args.iter().enumerate() {
                                reg_map.insert(Reg(pi), arg.clone());
                            }
                            let remap = |v: &IrValue, rm: &HashMap<Reg, IrValue>| -> IrValue {
                                match v {
                                    IrValue::Reg(r) => rm.get(r).cloned().unwrap_or(v.clone()),
                                    other => other.clone(),
                                }
                            };
                            for ci in &callee.blocks[0].insts {
                                match ci {
                                    IrInst::StoreLocal { slot, val, .. } => {
                                        let v = remap(val, &reg_map);
                                        slot_map.insert(*slot, v);
                                    }
                                    IrInst::LoadLocal { dst: ld, slot, .. } => {
                                        if let Some(v) = slot_map.get(slot) {
                                            reg_map.insert(*ld, v.clone());
                                        }
                                    }
                                    IrInst::BinOp {
                                        dst: bd,
                                        ty,
                                        op,
                                        lhs,
                                        rhs,
                                    } => {
                                        let new_r = Reg(next);
                                        next += 1;
                                        new_insts.push(IrInst::BinOp {
                                            dst: new_r,
                                            ty: *ty,
                                            op: *op,
                                            lhs: remap(lhs, &reg_map),
                                            rhs: remap(rhs, &reg_map),
                                        });
                                        reg_map.insert(*bd, IrValue::Reg(new_r));
                                    }
                                    IrInst::Assign { dst: ad, ty, val } => {
                                        let new_r = Reg(next);
                                        next += 1;
                                        new_insts.push(IrInst::Assign {
                                            dst: new_r,
                                            ty: *ty,
                                            val: remap(val, &reg_map),
                                        });
                                        reg_map.insert(*ad, IrValue::Reg(new_r));
                                    }
                                    _ => {}
                                }
                            }
                            if let IrTerm::Return(Some(ret_v)) = &callee.blocks[0].term {
                                new_insts.push(IrInst::Assign {
                                    dst,
                                    ty: ret_ty,
                                    val: remap(ret_v, &reg_map),
                                });
                                continue;
                            }
                        }
                    }
                }
                new_insts.push(inst);
            }
            func.blocks[b_idx].insts = new_insts;
        }
        func.next_reg = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folds_constants_and_eliminates_dead_branch() {
        let mut module = IrModule::new();
        let mut b0 = IrBlock {
            id: BlockId(0),
            insts: vec![IrInst::BinOp {
                dst: Reg(0),
                ty: IrType::I64,
                op: IrBinOp::Lt,
                lhs: IrValue::ConstInt(2),
                rhs: IrValue::ConstInt(5),
            }],
            term: IrTerm::Branch {
                cond: IrValue::Reg(Reg(0)),
                then_bb: BlockId(1),
                else_bb: BlockId(2),
            },
        };
        let b1 = IrBlock {
            id: BlockId(1),
            insts: vec![],
            term: IrTerm::Return(Some(IrValue::ConstInt(1))),
        };
        let b2 = IrBlock {
            id: BlockId(2),
            insts: vec![],
            term: IrTerm::Return(Some(IrValue::ConstInt(0))),
        };
        let _ = &mut b0;
        module.functions.push(IrFunction {
            name: "test_fn".into(),
            params: vec![],
            ret_ty: IrType::I64,
            locals: vec![],
            blocks: vec![b0, b1, b2],
            next_reg: 1,
            is_entry: false,
        });
        optimize(&mut module, OptLevel::Basic);
        assert!(matches!(
            module.functions[0].blocks[0].term,
            IrTerm::Jump(BlockId(1))
        ));
        assert!(matches!(
            module.functions[0].blocks[2].term,
            IrTerm::Unreachable
        ));
    }
}
