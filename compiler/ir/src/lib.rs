pub mod lower;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IrType {
    I64,
    F64,
    Bool,
    Ptr,
    Void,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BlockId(pub usize);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Reg(pub usize);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LocalSlot(pub usize);

#[derive(Debug, Clone, PartialEq)]
pub enum IrValue {
    Reg(Reg),
    ConstInt(i64),
    ConstFloat(f64),
    ConstBool(bool),
    ConstStr(usize), // index into IrModule.strings
    ConstNull,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IrBinOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IrUnOp {
    Neg,
    Not,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueKind {
    Int,
    Float,
    Bool,
    Char,
    Ptr,
    Nothing,
}

#[derive(Debug, Clone)]
pub enum IrInst {
    Assign {
        dst: Reg,
        ty: IrType,
        val: IrValue,
    },
    BinOp {
        dst: Reg,
        ty: IrType,
        op: IrBinOp,
        lhs: IrValue,
        rhs: IrValue,
    },
    UnOp {
        dst: Reg,
        ty: IrType,
        op: IrUnOp,
        operand: IrValue,
    },
    LoadLocal {
        dst: Reg,
        slot: LocalSlot,
        ty: IrType,
    },
    StoreLocal {
        slot: LocalSlot,
        val: IrValue,
        ty: IrType,
    },
    IntToFloat {
        dst: Reg,
        val: IrValue,
    },
    FloatToInt {
        dst: Reg,
        val: IrValue,
    },
    BoxVal {
        dst: Reg,
        val: IrValue,
        kind: ValueKind,
    },
    UnboxVal {
        dst: Reg,
        val: IrValue,
        kind: ValueKind,
    },
    Call {
        dst: Option<Reg>,
        func: String,
        args: Vec<IrValue>,
        ret_ty: IrType,
    },
    CallRuntime {
        dst: Option<Reg>,
        sym: String,
        args: Vec<(IrValue, IrType)>,
        ret_ty: IrType,
    },
    CallIndirect {
        dst: Option<Reg>,
        closure: IrValue,
        args: Vec<(IrValue, IrType)>,
        ret_ty: IrType,
    },
    FuncAddr {
        dst: Reg,
        func: String,
    },
    CheckError {
        span: rlang_diagnostics::Span,
        catch_bb: BlockId,
    },
    DebugHook {
        file_id: usize,
        line: usize,
        col: usize,
    },
}

#[derive(Debug, Clone)]
pub enum IrTerm {
    Jump(BlockId),
    Branch {
        cond: IrValue,
        then_bb: BlockId,
        else_bb: BlockId,
    },
    Return(Option<IrValue>),
    Unreachable,
}

#[derive(Debug, Clone)]
pub struct IrBlock {
    pub id: BlockId,
    pub insts: Vec<IrInst>,
    pub term: IrTerm,
}

#[derive(Debug, Clone)]
pub struct IrLocal {
    pub name: String,
    pub ty: IrType,
}

#[derive(Debug, Clone)]
pub struct IrFunction {
    pub name: String,
    pub params: Vec<(String, IrType)>,
    pub ret_ty: IrType,
    pub locals: Vec<IrLocal>,
    pub blocks: Vec<IrBlock>,
    pub next_reg: usize,
    pub is_entry: bool,
}

#[derive(Debug, Clone)]
pub struct IrModule {
    pub functions: Vec<IrFunction>,
    pub strings: Vec<String>,
}

impl IrModule {
    pub fn new() -> Self {
        Self {
            functions: Vec::new(),
            strings: Vec::new(),
        }
    }

    pub fn intern_string(&mut self, s: &str) -> usize {
        if let Some(pos) = self.strings.iter().position(|x| x == s) {
            pos
        } else {
            let idx = self.strings.len();
            self.strings.push(s.to_string());
            idx
        }
    }
}

impl Default for IrModule {
    fn default() -> Self {
        Self::new()
    }
}
