#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ty {
    Int,
    Float,
    Bool,
    /// Pointer to a reference-counted heap object (string, list, map, class instance).
    Ref,
    Unit,
    /// A C struct passed by value (ADR 0077).
    CStruct(usize),
}

pub use kode_sema::types::CFieldKind;

#[derive(Clone, Debug)]
pub struct CFieldDef {
    pub name: String,
    pub kind: CFieldKind,
}

#[derive(Clone, Debug)]
pub struct CStructDef {
    pub name: String,
    pub fields: Vec<CFieldDef>,
}

pub type LocalId = usize;
pub type BlockId = usize;

#[derive(Clone, Debug, PartialEq)]
pub enum Operand {
    Local(LocalId),
    Int(i64),
    Float(f64),
    Bool(bool),
    /// Index into `MirProgram::strings` (a static, never-freed string).
    Str(usize),
    /// A null reference (`none`, or a variable that has no value yet).
    NullRef,
    /// The address of generated task thunk `i` (see `MirProgram::thunks`).
    Thunk(usize),
    /// The address of user function `i`.
    FuncAddr(usize),
    /// The address of closure body `i` (see `MirProgram::closures`).
    ClosureFn(usize),
    /// The address of the wrapper that lets user function `i` be a value
    /// (see `MirProgram::fnvals`).
    FnVal(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    /// Proven non-overflowing signed ops emitted by `opt::elide_loop_overflow`.
    AddNsw,
    SubNsw,
    MulNsw,
    Div,
    Rem,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnOp {
    Neg,
    Not,
    BitNot,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CastKind {
    IntToFloat,
    FloatToInt,
    BoolToInt,
    IntToBool,
    FloatToBits,
    BitsToFloat,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Rvalue {
    Use(Operand),
    Unary(UnOp, Operand),
    Binary(BinOp, Operand, Operand),
    /// Wrapping `add`/`sub`/`mul` for speculative execution of a checked arm.
    Wrapping(BinOp, Operand, Operand),
    /// True when the wrapping `add`/`sub`/`mul` overflowed.
    Overflow(BinOp, Operand, Operand),
    Cast(CastKind, Operand),
    /// `cond ? a : b` without a branch.
    Select(Operand, Operand, Operand),
    /// Build a C struct value from its fields (ADR 0077).
    CStruct(usize, Vec<Operand>),
    /// Read one field from a C struct value.
    CField(usize, usize, Operand),
}

/// Functions provided by the runtime library (`kode-rt`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RtFn {
    PrintInt,
    PrintFloat,
    PrintBool,
    PrintStr,
    PrintSep,
    PrintNl,
    /// `stderr(...)`: the print family, on the diagnostic stream.
    ErrInt,
    ErrFloat,
    ErrBool,
    ErrStr,
    ErrSep,
    ErrNl,
    StrConcat,
    StrEq,
    IntToStr,
    FloatToStr,
    BoolToStr,
    /// The text of a list or map; the second argument is a type descriptor.
    Repr,
    StrLen,
    /// A temporary NUL-terminated C copy of a string for an `extern fn` call.
    StrCstr,
    /// Free a copy made by `StrCstr` after the C call.
    CstrFree,
    ListNew,
    ListPush,
    ListGet,
    ListSet,
    ListLen,
    /// Lists of `bool` use one byte per item.
    ListNewPacked,
    BytesNew,
    BytesSet,
    /// `StringBuilder()`: a growable buffer for building text (ADR 0044).
    BufferNew,
    /// Append the bytes of a string to a builder.
    BufferPush,
    /// The text built so far, as a new string.
    BufferBuild,
    ListPush8,
    ListFill8,
    ListGet8,
    ListSet8,
    /// A copy of a range of items (`xs[a..b]`).
    ListSlice,
    /// The same for a packed list of bools.
    ListSlice8,
    /// Lists of optional scalars use two u64 slots per item.
    ListNewWide,
    ListPushWide,
    ListGetWideVal,
    ListGetWideFlag,
    ListSetWide,
    ListSliceWide,
    MapNew,
    MapNewWide,
    MapSet,
    MapSetOwned,
    MapSetWide,
    MapSetWideOwned,
    MapGet,
    MapGetWideVal,
    MapGetWideFlag,
    MapHas,
    MapLen,
    MapKeyAt,
    MapValAt,
    MapValAtWideVal,
    MapValAtWideFlag,
    MapKeys,
    ObjNew,
    /// Like `ObjNew`, but records the class id in the object header for
    /// interface dispatch.
    ObjNewClass,
    /// Scoped bump-pointer arena handle (ADR 0069 Phase 2).
    ArenaNew,
    /// Allocate a plain scalar class instance inside an arena.
    ArenaAllocClass,
    /// Free all slab chunks owned by an arena handle.
    ArenaDrop,
    /// The variant tag of an enum object (ADR 0039).
    EnumTag,
    ErrThrow,
    ErrPending,
    ErrTake,
    Uncaught,
    UnwrapFail,
    Exit,
    ListOob,
    ChanNew,
    ChanSend,
    ChanRecv,
    ChanClose,
    WeakSet,
    WeakGet,
    WeakDrop,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Callee {
    /// Index into `MirProgram::funcs`.
    User(usize),
    Rt(RtFn),
    /// Index into `MirProgram::std_sigs`: a runtime library function called by name.
    Std(usize),
    /// A C symbol declared with `extern fn` (ADR 0062).
    Extern(String),
}

/// One `extern fn` signature the program links against.
#[derive(Clone, Debug)]
pub struct ExternSig {
    pub name: String,
    pub params: Vec<Ty>,
    pub ret: Ty,
}

/// A runtime library function used by the program.
#[derive(Clone, Debug)]
pub struct StdSig {
    pub name: &'static str,
    pub params: Vec<Ty>,
    pub ret: Ty,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Inst {
    Assign {
        dst: LocalId,
        rv: Rvalue,
    },
    Call {
        dst: Option<LocalId>,
        callee: Callee,
        args: Vec<Operand>,
    },
    /// Read a field: `dst = *(base + offset)`.
    Load {
        dst: LocalId,
        base: Operand,
        offset: i32,
        ty: Ty,
    },
    /// Call a function value: the closure object is passed first, then the args.
    CallIndirect {
        dst: Option<LocalId>,
        callee: Operand,
        args: Vec<Operand>,
    },
    /// Write a field: `*(base + offset) = value`.
    Store {
        base: Operand,
        offset: i32,
        value: Operand,
    },
    /// Add one owner to a heap object.
    Retain(Operand),
    /// Remove one owner; frees the object when the last owner leaves.
    Release(Operand),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Terminator {
    Goto(BlockId),
    Branch {
        cond: Operand,
        then_bb: BlockId,
        else_bb: BlockId,
    },
    Return(Option<Operand>),
    Unreachable,
}

#[derive(Clone, Debug)]
pub struct LocalDecl {
    pub ty: Ty,
    pub name: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Block {
    pub insts: Vec<Inst>,
    /// Source line for each instruction, parallel to `insts`; `0` means no
    /// location (synthetic instructions added by the optimizer).
    pub lines: Vec<u32>,
    pub term: Terminator,
    pub term_line: u32,
}

#[derive(Clone, Debug)]
pub struct MirFunc {
    pub name: String,
    /// The first `param_count` locals are the parameters.
    pub param_count: usize,
    pub ret: Ty,
    pub locals: Vec<LocalDecl>,
    /// Block 0 is the entry block.
    pub blocks: Vec<Block>,
}

#[derive(Clone, Debug)]
pub struct MirProgram {
    pub funcs: Vec<MirFunc>,
    /// Static string literals.
    pub strings: Vec<String>,
    /// Index of the top-level script function.
    pub entry: usize,
    /// Small generated functions that start tasks (see `spawn`).
    pub thunks: Vec<MirFunc>,
    /// Bodies of closure literals; parameter 0 is the closure object itself.
    pub closures: Vec<MirFunc>,
    /// Wrappers that adapt a named function to the closure calling convention.
    pub fnvals: Vec<MirFunc>,
    pub std_sigs: Vec<StdSig>,
    /// C symbols declared with `extern fn`, sorted by name for deterministic IR.
    pub externs: Vec<ExternSig>,
    /// C structs declared with `extern struct`, in declaration order.
    pub cstructs: Vec<CStructDef>,
}

impl MirFunc {
    pub fn param_tys(&self) -> Vec<Ty> {
        self.locals[..self.param_count]
            .iter()
            .map(|l| l.ty)
            .collect()
    }

    pub fn operand_ty(&self, op: &Operand) -> Ty {
        match op {
            Operand::Local(id) => self.locals[*id].ty,
            Operand::Int(_)
            | Operand::Thunk(_)
            | Operand::FuncAddr(_)
            | Operand::ClosureFn(_)
            | Operand::FnVal(_) => Ty::Int,
            Operand::Float(_) => Ty::Float,
            Operand::Bool(_) => Ty::Bool,
            Operand::Str(_) | Operand::NullRef => Ty::Ref,
        }
    }
}

impl RtFn {
    pub fn arity(&self) -> usize {
        match self {
            Self::PrintSep
            | Self::PrintNl
            | Self::ErrSep
            | Self::ErrNl
            | Self::ListNewPacked
            | Self::ListNewWide
            | Self::MapNewWide
            | Self::BufferNew
            | Self::ErrPending
            | Self::ErrTake
            | Self::Uncaught
            | Self::ChanNew
            | Self::ArenaNew => 0,
            Self::PrintInt
            | Self::PrintFloat
            | Self::PrintBool
            | Self::PrintStr
            | Self::ErrInt
            | Self::ErrFloat
            | Self::ErrBool
            | Self::ErrStr
            | Self::EnumTag
            | Self::IntToStr
            | Self::FloatToStr
            | Self::BoolToStr
            | Self::StrLen
            | Self::StrCstr
            | Self::CstrFree
            | Self::ListNew
            | Self::ListLen
            | Self::BytesNew
            | Self::BufferBuild
            | Self::MapNew
            | Self::MapLen
            | Self::MapKeys
            | Self::ErrThrow
            | Self::UnwrapFail
            | Self::Exit
            | Self::ChanRecv
            | Self::ChanClose
            | Self::WeakDrop
            | Self::ArenaDrop => 1,
            Self::StrConcat
            | Self::StrEq
            | Self::Repr
            | Self::ListPush
            | Self::BufferPush
            | Self::ListPush8
            | Self::MapHas
            | Self::MapKeyAt
            | Self::MapValAt
            | Self::MapValAtWideVal
            | Self::MapValAtWideFlag
            | Self::ObjNew
            | Self::WeakGet => 2,
            Self::ListGet
            | Self::ListGet8
            | Self::ListGetWideVal
            | Self::ListGetWideFlag
            | Self::ListSlice
            | Self::ListSlice8
            | Self::ListSliceWide
            | Self::ListPushWide
            | Self::ListFill8
            | Self::MapSet
            | Self::MapSetOwned
            | Self::MapGet
            | Self::MapGetWideVal
            | Self::MapGetWideFlag
            | Self::ListOob
            | Self::ChanSend
            | Self::WeakSet => 3,
            Self::ListSetWide | Self::ArenaAllocClass => 5,
            Self::ListSet
            | Self::BytesSet
            | Self::ListSet8
            | Self::MapSetWide
            | Self::MapSetWideOwned
            | Self::ObjNewClass => 4,
        }
    }
    pub fn returns(&self) -> bool {
        !matches!(
            self,
            Self::PrintInt
                | Self::PrintFloat
                | Self::PrintBool
                | Self::PrintStr
                | Self::PrintSep
                | Self::PrintNl
                | Self::ErrInt
                | Self::ErrFloat
                | Self::ErrBool
                | Self::ErrStr
                | Self::ErrSep
                | Self::ErrNl
                | Self::CstrFree
                | Self::ListPush
                | Self::ListSet
                | Self::BytesSet
                | Self::BufferPush
                | Self::ListPush8
                | Self::ListPushWide
                | Self::ListFill8
                | Self::ListSet8
                | Self::ListSetWide
                | Self::MapSet
                | Self::MapSetOwned
                | Self::MapSetWide
                | Self::MapSetWideOwned
                | Self::ErrThrow
                | Self::Uncaught
                | Self::UnwrapFail
                | Self::Exit
                | Self::ListOob
                | Self::ChanSend
                | Self::ChanClose
                | Self::WeakSet
                | Self::WeakDrop
                | Self::ArenaDrop
        )
    }
}
