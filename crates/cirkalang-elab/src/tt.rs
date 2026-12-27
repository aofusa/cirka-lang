//! TT: the dependently typed core language of CirkaLang (spec-v0.0.1.md
//! §4.1), its values (for normalization by evaluation) and the elaborated
//! program.

use cirka_diagnostics::Span;
pub use cirkalang_resolve::rast::GName;
pub use cirkalang_resolve::rast::Totality;
pub use cirkalang_resolve::rast::{Abi, CRecord};
use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use std::rc::Rc;

pub type Name = Rc<str>;
pub type MetaId = u32;

/// Multiplicities {0, 1, ω} (spec §4.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mult {
    Zero,
    One,
    Many,
}

impl Mult {
    pub fn plus(self, o: Mult) -> Mult {
        match (self, o) {
            (Mult::Zero, x) | (x, Mult::Zero) => x,
            _ => Mult::Many,
        }
    }

    pub fn times(self, o: Mult) -> Mult {
        match (self, o) {
            (Mult::Zero, _) | (_, Mult::Zero) => Mult::Zero,
            (Mult::One, x) | (x, Mult::One) => x,
            _ => Mult::Many,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Mult::Zero => "0",
            Mult::One => "1",
            Mult::Many => "ω",
        }
    }

    /// The name of the multiplicity in the notation `n`: `0`, `1`, `ω` in
    /// the legacy syntax, the keywords `erased`, `lin`, `many` in the v2
    /// syntax.
    pub fn name_in(self, n: Notation) -> &'static str {
        match (n, self) {
            (Notation::Legacy, m) => m.name(),
            (Notation::V2, Mult::Zero) => "erased",
            (Notation::V2, Mult::One) => "lin",
            (Notation::V2, Mult::Many) => "many",
        }
    }
}

/// The notation in which terms are printed: that of one of the two
/// syntaxes (open item 34 of 12-cirkalang.md §9.1). Diagnostics print
/// terms in the notation of the file of their primary label (the rule of
/// their helps, ADR-162), and `--dump=tt` in that of the program
/// ([`Program::notation_of`], [`Program::notation`]). The v2 notation uses
/// the forms of the v2 syntax wherever it has one; the forms that no
/// syntax can write are the same in both: a precondition in a function
/// type, `{requires p} -> B`, and an implicit lambda, `\{x} => e`. A
/// pattern binds its fields as each syntax does, plus one display-only
/// mark in braces: the legacy notation marks an erased field, `C {n} x`;
/// the v2 one binds an erased field as any other, `C n x` (its
/// multiplicity follows from the match), and marks an implicit field,
/// which no pattern writes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Notation {
    /// `{x : A | p}`, `{a : Type} ->`, `{ω _ : Show a} ->`, `(0 x : A)
    /// ->`, `(1 x : A) ->`, `Equal x y`, `let x = v in e`, `case e of { P
    /// => a; … }`.
    #[default]
    Legacy,
    /// `refined(x : A | p)`, `[implicit a : Type, Show a] ->`, `(erased x
    /// : A) ->`, `(lin x : A) ->`, `x === y`, `{ let erased x = v; e }`,
    /// `match e { y :: ys => a; … }`, an operator as a value `(+)`.
    V2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icit {
    Expl,
    Impl,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Lit {
    Int(i64),
    UInt(u64),
    Float(f64),
    Char(char),
    Str(Rc<str>),
}

impl std::fmt::Display for Lit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Lit::Int(n) => write!(f, "{n}"),
            Lit::UInt(n) => write!(f, "{n}u"),
            Lit::Float(x) => write!(f, "{x:?}"),
            Lit::Char(c) => write!(f, "{c:?}"),
            Lit::Str(s) => write!(f, "{s:?}"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Term {
    /// De Bruijn index.
    Var(u32),
    /// A definition, constructor, data type or primitive.
    Global(GName),
    Type,
    LType,
    Pi(Name, Mult, Icit, Rc<Term>, Rc<Term>),
    /// `\(π x : A) => t` (the binder type is kept for lowering and Lint).
    Lam(Name, Mult, Icit, Rc<Term>, Rc<Term>),
    App(Rc<Term>, Rc<Term>, Icit),
    /// Strict `let π x : A = t in u`.
    Let(Name, Mult, Rc<Term>, Rc<Term>, Rc<Term>),
    Lit(Lit),
    Case(Rc<Case>),
    Meta(MetaId),
    /// A meta applied to the bound variables of the context (mask by level).
    InsertedMeta(MetaId, Rc<Vec<bool>>),
    /// The result of an error that has been reported.
    Error,
}

/// `case scrut return ret of alts` (spec §4.5). Elaborated programs always
/// scrutinize a variable; quoted stuck cases may have any neutral.
#[derive(Clone, Debug, PartialEq)]
pub struct Case {
    pub scrut: Term,
    /// Type of the whole expression (in the context of the case).
    pub ret: Term,
    pub alts: Vec<Alt>,
    pub default: Option<Term>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Alt {
    Con {
        con: GName,
        /// All fields (implicit and erased ones included), with their
        /// multiplicity and type (each in the context of the previous ones).
        fields: Vec<(Name, Mult, Term)>,
        /// Index refinements learnt by dependent pattern matching:
        /// variable (de Bruijn index in the body's context) := term.
        refine: Vec<(u32, Term)>,
        body: Term,
    },
    Lit {
        lit: Lit,
        body: Term,
    },
}

// ---------------------------------------------------------------------
// Values

pub type Env = Vec<Val>;

#[derive(Clone, Debug)]
pub struct Closure {
    pub env: Env,
    pub body: Rc<Term>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Head {
    /// Bound variable (de Bruijn level).
    Var(u32),
    Meta(MetaId),
    /// Definition or primitive (unfolded on demand).
    Global(GName),
}

#[derive(Clone, Debug)]
pub enum Elim {
    App(Val, Icit),
    /// A case stuck on the neutral (branches evaluated in `env`). The
    /// environment is shared (BUG-0250): a value holding a stuck match is
    /// copied into the environment of the next one, and copying it whole
    /// each time would double the size of a chain of `let`s of matches.
    Case(Rc<Env>, Rc<Case>),
}

#[derive(Clone, Debug)]
pub enum Val {
    Neutral(Head, Vec<Elim>),
    /// Constructor applied to (some of) its arguments: parameters, then
    /// fields.
    Con(GName, Vec<Val>),
    /// Data type applied to (some of) its parameters and indices.
    Data(GName, Vec<(Val, Icit)>),
    Lam(Name, Mult, Icit, Rc<Val>, Closure),
    Pi(Name, Mult, Icit, Rc<Val>, Closure),
    Type,
    LType,
    Lit(Lit),
    Error,
}

impl Val {
    pub fn var(l: u32) -> Val {
        Val::Neutral(Head::Var(l), Vec::new())
    }
}

// ---------------------------------------------------------------------
// The elaborated program

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Univ {
    Type,
    LType,
}

#[derive(Clone, Debug)]
pub enum Global {
    /// Not elaborated (because of an earlier error).
    Missing,
    Def {
        ty: Term,
        /// `None` while being elaborated (opaque) or after an error.
        body: Option<Term>,
    },
    Data {
        ty: Term,
        nparams: usize,
        univ: Univ,
        cons: Vec<GName>,
        /// Parameters of sort `LType` whose linearity the type propagates:
        /// `univ` is the universe when they are all instantiated with
        /// shareable types, and the type is linear when one of them is
        /// (spec-v0.0.2.md §5.1).
        lin_params: Vec<bool>,
    },
    Con {
        ty: Term,
        data: GName,
        nparams: usize,
        /// Field multiplicities (after the parameters).
        field_mults: Vec<Mult>,
        /// Field plicities (implicit fields are not written in patterns).
        field_icits: Vec<Icit>,
        /// Fields declared `ω` (spec-v0.0.2.md §5.6): unrestricted even in
        /// a linear value. Other fields are used as often as the value.
        field_shared: Vec<bool>,
        tag: usize,
    },
    Prim {
        ty: Term,
        prim: Prim,
    },
    /// A function of an `extern` block (spec-v0.0.2.md §8), called by its
    /// source name.
    Extern {
        ty: Term,
        abi: Abi,
        info: ExternInfo,
    },
}

/// How an extern function is called (spec-v0.0.6.md §1.4, §1.5).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExternInfo {
    /// The C symbol (`"sym" name`), when it is not the name.
    pub symbol: Option<String>,
    pub call: ExternCall,
    /// The number of fixed parameters of a variadic function.
    pub variadic: Option<usize>,
    /// The libraries of the block (`link "z"`).
    pub links: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ExternCall {
    /// Calls the C function.
    #[default]
    Call,
    /// `"dynamic"`: calls the function pointer given first.
    Dynamic,
    /// `"wrapper"`: a new function pointer calling the closure given.
    Wrapper,
    /// `"&sym"`: the address of the symbol.
    Addr,
}

/// The primitives known to the compiler (spec §5.4, §5.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Prim {
    // Types.
    Int,
    UInt,
    Float,
    Char,
    String,
    IO,
    IO1,
    Unique,
    // Int.
    AddInt,
    SubInt,
    MulInt,
    DivInt,
    ModInt,
    NegInt,
    EqInt,
    LtInt,
    LeInt,
    AndInt,
    OrInt,
    XorInt,
    ShlInt,
    ShrInt,
    // UInt.
    AddUInt,
    SubUInt,
    MulUInt,
    EqUInt,
    LtUInt,
    LeUInt,
    IntToUInt,
    UIntToInt,
    // Float.
    AddFloat,
    SubFloat,
    MulFloat,
    DivFloat,
    NegFloat,
    EqFloat,
    LtFloat,
    LeFloat,
    IntToFloat,
    FloatToInt,
    SqrtFloat,
    TruncFloat,
    // Char.
    CharToInt,
    IntToChar,
    // String.
    StrLength,
    StrIndex,
    StrConcat,
    StrEq,
    // Byte-level string operations (spec-v0.0.2.md §7.4).
    StrSlice,
    StrFindByte,
    StrFind,
    StrRangeEq,
    StrNew,
    StrWrite,
    StrSetByte,
    StrResize,
    IntToStr,
    FloatToStr,
    CharToStr,
    // IO.
    Pure,
    Bind,
    PutStr,
    PrintInt,
    PrintFloat,
    PutChar,
    ReadInt,
    ArgCount,
    GetArg,
    Exit,
    Panic,
    /// `primRewrite {a} p x y eq v : p x` for `v : p y` (spec-v0.0.4.md §2.2).
    Rewrite,
    /// `primRefine {a} p site x = x`: marks a value checked against a
    /// refinement type (spec-v0.0.4.md §3).
    Refine,
    /// `subsetOf a p = a`: the refinement type `{x : a | p x}`.
    Subset,
    /// `primCoerce {a} {b} w f = f`: the function value `f`, used at a
    /// type `b` whose function types have other refinements than its type
    /// `a` (12-cirkalang.md §9.1). The erased `w` is `f` eta-expanded, with
    /// the marks (`primRefine`) of what the use must show.
    Coerce,
    /// Operations whose check a proof makes unnecessary (spec-v0.0.4.md
    /// §5): used only by library functions whose arguments are refined.
    ArrayIndexProved,
    /// The same for the unique arrays with their size in the type, the
    /// unboxed arrays and the views of strings (FEAT-0254).
    ArrayReadProved,
    ArrayWriteProved,
    UArrayIndexWordProved,
    UArrayIndexFloatProved,
    UArrayReadWordProved,
    UArrayReadFloatProved,
    UArrayWriteWordProved,
    UArrayWriteFloatProved,
    StrIndexProved,
    DivProved,
    ModProved,
    Unreachable,
    // Unique.
    MkUnique,
    Freeze,
    // Resources: giving up a value that holds only memory.
    DropFree,
    ReleaseFree,
    // Arrays (spec-v0.0.2.md §7): boxed `Array a` and unboxed `UArray a`
    // (8-byte words). Updates of a unique array are in place.
    Array,
    UArray,
    ArrayNew,
    ArrayEmpty,
    ArraySize,
    ArrayIndex,
    ArrayRead,
    ArrayLength,
    ArrayWrite,
    ArrayThaw,
    UArrayNew,
    UArraySize,
    UArrayLength,
    UArrayThaw,
    UArrayIndexWord,
    UArrayReadWord,
    UArrayWriteWord,
    UArrayIndexFloat,
    UArrayReadFloat,
    UArrayWriteFloat,
    // Copies between an unboxed array and C memory (spec-v0.0.6.md §4.3).
    UArrayStore,
    UArrayLoad,
    UArrayLoadInto,
    UArrayAddr,
    UArrayTouch,
    // Dense numeric arrays (19-dense-simd.md §4, §8.1): `Dense a` is a
    // runtime object, and each operation calls a `cirka_dense_*` function.
    // Writes and `thaw` go through `cirka_dense_unique`, which consumes the
    // array.
    Dense,
    DenseNew,
    DenseLen,
    DenseBytes,
    DenseCode,
    DenseLength,
    DenseThaw,
    DenseCopy,
    DenseGetF,
    DenseGetI,
    DenseReadF,
    DenseReadI,
    DenseWriteF,
    DenseWriteI,
    DenseByte,
    DenseFromBytes,
    DenseFromWords,
    DenseToWords,
    DenseConvert,
    DenseAddr,
    DenseTouch,
    DenseStore,
    DenseLoad,
    DenseKernels,
    // The kernels (19-dense-simd.md §4.6, §8.2): the outputs go through
    // `cirka_dense_unique` like `DenseConvert`; `DenseDot` is pure.
    DenseMap,
    DenseRmsnorm,
    DenseRopeCache,
    DenseRope,
    DenseDot,
    DenseGemv,
    DenseGemm,
    // An `IO` action run as a pure value, for libraries whose actions only
    // touch memory that they allocate and free (spec-v0.0.6.md §4.3).
    UnsafeRunIO,
    // Borrows (spec-v0.0.3.md §2): the types and the wrappers of their
    // representations.
    Region,
    Ref,
    Borrow,
    BorrowIO,
    RegionVal,
    RefVal,
    BorrowWrap,
    BorrowRun,
    BorrowIOWrap,
    BorrowIORun,
    // Effects (spec-v0.0.7.md §2): the computation type, its
    // representation (a newtype of `Handlers es -> IO a`) and the cells
    // that keep the state of handlers.
    Eff,
    EffWrap,
    EffRun,
    Cell,
    CellNew,
    CellRead,
    CellWrite,
    // Regions (spec-v0.0.3.md §3): an arena of cells addressed by `Int`.
    Arena,
    RIO,
    In,
    RefIn,
    RegionNew,
    RegionFree,
    RegionCell,
    RegionGet,
    RegionSet,
    RIOWrap,
    RIORun,
    InWrap,
    InCell,
    RefInWrap,
    RefInCell,
    // Explicit laziness (spec-v0.0.3.md §4).
    Lazy,
    Delay,
    Force,
    /// A capability (spec-v0.0.7.md §1): a token without a value.
    Cap,
    // Threads (spec-v0.0.5.md §1): the mark of values bound to their
    // thread, and the runtime's thread handles, `MVar`s and channels.
    ThreadBound,
    ThreadBoundVal,
    Thread,
    MVar,
    Chan,
    /// A runtime object of `extern "cirka"` functions (`Foreign.Handle`).
    Handle,
    ThreadSpawn,
    ThreadJoin,
    MVarNew,
    MVarNewEmpty,
    MVarTake,
    MVarRead,
    MVarPut,
    MVarTryTake,
    MVarTryPut,
    ChanNew,
    ChanSend,
    ChanRecv,
    ChanTryRecv,
    ChanLength,
    /// `primUnsafeCastChan : Chan a -> Chan b` (spec-v0.0.7.md §3.4): the
    /// same channel with another type of elements, for `Std.Session`,
    /// whose two channels carry the values of every step of a protocol.
    ChanCast,
    /// `primCLayout {a} p k` (spec-v0.0.6.md §1.9): the size (`k = 0`),
    /// alignment (1) or offset of field `k - 2` of the C struct or union
    /// `a`, computed by the lowering.
    CLayout,
}

impl Prim {
    pub const ALL: &'static [(&'static str, Prim)] = &[
        ("Int", Prim::Int),
        ("UInt", Prim::UInt),
        ("Float", Prim::Float),
        ("Char", Prim::Char),
        ("String", Prim::String),
        ("IO", Prim::IO),
        ("IO1", Prim::IO1),
        ("Unique", Prim::Unique),
        ("primAddInt", Prim::AddInt),
        ("primSubInt", Prim::SubInt),
        ("primMulInt", Prim::MulInt),
        ("primDivInt", Prim::DivInt),
        ("primModInt", Prim::ModInt),
        ("primNegInt", Prim::NegInt),
        ("primEqInt", Prim::EqInt),
        ("primLtInt", Prim::LtInt),
        ("primLeInt", Prim::LeInt),
        ("primAndInt", Prim::AndInt),
        ("primOrInt", Prim::OrInt),
        ("primXorInt", Prim::XorInt),
        ("primShlInt", Prim::ShlInt),
        ("primShrInt", Prim::ShrInt),
        ("primAddUInt", Prim::AddUInt),
        ("primSubUInt", Prim::SubUInt),
        ("primMulUInt", Prim::MulUInt),
        ("primEqUInt", Prim::EqUInt),
        ("primLtUInt", Prim::LtUInt),
        ("primLeUInt", Prim::LeUInt),
        ("primIntToUInt", Prim::IntToUInt),
        ("primUIntToInt", Prim::UIntToInt),
        ("primAddFloat", Prim::AddFloat),
        ("primSubFloat", Prim::SubFloat),
        ("primMulFloat", Prim::MulFloat),
        ("primDivFloat", Prim::DivFloat),
        ("primNegFloat", Prim::NegFloat),
        ("primEqFloat", Prim::EqFloat),
        ("primLtFloat", Prim::LtFloat),
        ("primLeFloat", Prim::LeFloat),
        ("primIntToFloat", Prim::IntToFloat),
        ("primFloatToInt", Prim::FloatToInt),
        ("primSqrtFloat", Prim::SqrtFloat),
        ("primTruncFloat", Prim::TruncFloat),
        ("primCharToInt", Prim::CharToInt),
        ("primIntToChar", Prim::IntToChar),
        ("primStrLength", Prim::StrLength),
        ("primStrIndex", Prim::StrIndex),
        ("primStrConcat", Prim::StrConcat),
        ("primStrEq", Prim::StrEq),
        ("primStrSlice", Prim::StrSlice),
        ("primStrFindByte", Prim::StrFindByte),
        ("primStrFind", Prim::StrFind),
        ("primStrRangeEq", Prim::StrRangeEq),
        ("primStrNew", Prim::StrNew),
        ("primStrWrite", Prim::StrWrite),
        ("primStrSetByte", Prim::StrSetByte),
        ("primStrResize", Prim::StrResize),
        ("primIntToStr", Prim::IntToStr),
        ("primFloatToStr", Prim::FloatToStr),
        ("primCharToStr", Prim::CharToStr),
        ("primPure", Prim::Pure),
        ("primBind", Prim::Bind),
        // The same operations at other types (spec-v0.0.2.md §5.2).
        ("primPure1", Prim::Pure),
        ("primBind1", Prim::Bind),
        ("primBindTo1", Prim::Bind),
        ("primBind11", Prim::Bind),
        ("putStr", Prim::PutStr),
        ("printInt", Prim::PrintInt),
        ("printFloat", Prim::PrintFloat),
        ("putChar", Prim::PutChar),
        ("readInt", Prim::ReadInt),
        ("argCount", Prim::ArgCount),
        ("getArg", Prim::GetArg),
        ("exit", Prim::Exit),
        ("panic", Prim::Panic),
        ("primRewrite", Prim::Rewrite),
        ("primRefine", Prim::Refine),
        ("subsetOf", Prim::Subset),
        ("primCoerce", Prim::Coerce),
        ("primArrayIndexProved", Prim::ArrayIndexProved),
        ("primArrayReadProved", Prim::ArrayReadProved),
        ("primArrayWriteProved", Prim::ArrayWriteProved),
        ("primUArrayIndexWordProved", Prim::UArrayIndexWordProved),
        ("primUArrayIndexFloatProved", Prim::UArrayIndexFloatProved),
        ("primUArrayReadWordProved", Prim::UArrayReadWordProved),
        ("primUArrayReadFloatProved", Prim::UArrayReadFloatProved),
        ("primUArrayWriteWordProved", Prim::UArrayWriteWordProved),
        ("primUArrayWriteFloatProved", Prim::UArrayWriteFloatProved),
        ("primStrIndexProved", Prim::StrIndexProved),
        ("primDivProved", Prim::DivProved),
        ("primModProved", Prim::ModProved),
        ("primUnreachable", Prim::Unreachable),
        ("unique", Prim::MkUnique),
        ("freeze", Prim::Freeze),
        ("dropFree", Prim::DropFree),
        ("releaseFree", Prim::ReleaseFree),
        ("Array", Prim::Array),
        ("UArray", Prim::UArray),
        ("primArrayNew", Prim::ArrayNew),
        ("primArrayEmpty", Prim::ArrayEmpty),
        ("primArraySize", Prim::ArraySize),
        ("primArrayIndex", Prim::ArrayIndex),
        ("primArrayRead", Prim::ArrayRead),
        ("primArrayLength", Prim::ArrayLength),
        ("primArrayWrite", Prim::ArrayWrite),
        ("primArrayThaw", Prim::ArrayThaw),
        ("primUArrayNew", Prim::UArrayNew),
        ("primUArraySize", Prim::UArraySize),
        ("primUArrayLength", Prim::UArrayLength),
        ("primUArrayThaw", Prim::UArrayThaw),
        ("primUArrayIndexWord", Prim::UArrayIndexWord),
        ("primUArrayReadWord", Prim::UArrayReadWord),
        ("primUArrayWriteWord", Prim::UArrayWriteWord),
        ("primUArrayIndexFloat", Prim::UArrayIndexFloat),
        ("primUArrayReadFloat", Prim::UArrayReadFloat),
        ("primUArrayWriteFloat", Prim::UArrayWriteFloat),
        ("primUArrayStore", Prim::UArrayStore),
        ("primUArrayLoad", Prim::UArrayLoad),
        ("primUArrayLoadInto", Prim::UArrayLoadInto),
        ("primUArrayAddr", Prim::UArrayAddr),
        ("primUArrayTouch", Prim::UArrayTouch),
        ("Dense", Prim::Dense),
        ("primDenseNew", Prim::DenseNew),
        ("primDenseLen", Prim::DenseLen),
        ("primDenseBytes", Prim::DenseBytes),
        ("primDenseCode", Prim::DenseCode),
        ("primDenseLength", Prim::DenseLength),
        ("primDenseThaw", Prim::DenseThaw),
        ("primDenseCopy", Prim::DenseCopy),
        ("primDenseGetF", Prim::DenseGetF),
        ("primDenseGetI", Prim::DenseGetI),
        ("primDenseReadF", Prim::DenseReadF),
        ("primDenseReadI", Prim::DenseReadI),
        ("primDenseWriteF", Prim::DenseWriteF),
        ("primDenseWriteI", Prim::DenseWriteI),
        ("primDenseByte", Prim::DenseByte),
        ("primDenseFromBytes", Prim::DenseFromBytes),
        ("primDenseFromWords", Prim::DenseFromWords),
        ("primDenseToWords", Prim::DenseToWords),
        ("primDenseConvert", Prim::DenseConvert),
        ("primDenseAddr", Prim::DenseAddr),
        ("primDenseTouch", Prim::DenseTouch),
        ("primDenseStore", Prim::DenseStore),
        ("primDenseLoad", Prim::DenseLoad),
        ("primDenseKernels", Prim::DenseKernels),
        ("primDenseMap", Prim::DenseMap),
        ("primDenseRmsnorm", Prim::DenseRmsnorm),
        ("primDenseRopeCache", Prim::DenseRopeCache),
        ("primDenseRope", Prim::DenseRope),
        ("primDenseDot", Prim::DenseDot),
        ("primDenseGemv", Prim::DenseGemv),
        ("primDenseGemm", Prim::DenseGemm),
        ("primUnsafeRunIO", Prim::UnsafeRunIO),
        ("Region", Prim::Region),
        ("Ref", Prim::Ref),
        ("Borrow", Prim::Borrow),
        ("BorrowIO", Prim::BorrowIO),
        ("primRegion", Prim::RegionVal),
        ("primRef", Prim::RefVal),
        ("primBorrowWrap", Prim::BorrowWrap),
        ("primBorrowRun", Prim::BorrowRun),
        ("primBorrowIOWrap", Prim::BorrowIOWrap),
        ("primBorrowIORun", Prim::BorrowIORun),
        ("Eff", Prim::Eff),
        ("primEffWrap", Prim::EffWrap),
        ("primEffRun", Prim::EffRun),
        ("Cell", Prim::Cell),
        ("primNewCell", Prim::CellNew),
        ("primReadCell", Prim::CellRead),
        ("primWriteCell", Prim::CellWrite),
        ("Arena", Prim::Arena),
        ("RIO", Prim::RIO),
        ("In", Prim::In),
        ("RefIn", Prim::RefIn),
        ("primRegionNew", Prim::RegionNew),
        ("primRegionFree", Prim::RegionFree),
        ("primRegionCell", Prim::RegionCell),
        ("primRegionGet", Prim::RegionGet),
        ("primRegionSet", Prim::RegionSet),
        ("primRIO", Prim::RIOWrap),
        ("primRunRIO", Prim::RIORun),
        ("primIn", Prim::InWrap),
        ("primInCell", Prim::InCell),
        ("primRefIn", Prim::RefInWrap),
        ("primRefCell", Prim::RefInCell),
        ("Lazy", Prim::Lazy),
        ("primDelay", Prim::Delay),
        ("primForce", Prim::Force),
        ("Cap", Prim::Cap),
        ("ThreadBound", Prim::ThreadBound),
        ("threadBound", Prim::ThreadBoundVal),
        ("Thread", Prim::Thread),
        ("MVar", Prim::MVar),
        ("Chan", Prim::Chan),
        ("Handle", Prim::Handle),
        ("primSpawn", Prim::ThreadSpawn),
        ("primJoin", Prim::ThreadJoin),
        ("primNewMVar", Prim::MVarNew),
        ("primNewEmptyMVar", Prim::MVarNewEmpty),
        ("primTakeMVar", Prim::MVarTake),
        ("primReadMVar", Prim::MVarRead),
        ("primPutMVar", Prim::MVarPut),
        ("primTryTakeMVar", Prim::MVarTryTake),
        ("primTryPutMVar", Prim::MVarTryPut),
        ("primNewChan", Prim::ChanNew),
        ("primSend", Prim::ChanSend),
        ("primRecv", Prim::ChanRecv),
        ("primTryRecv", Prim::ChanTryRecv),
        ("primChanLength", Prim::ChanLength),
        ("primUnsafeCastChan", Prim::ChanCast),
        ("primCLayout", Prim::CLayout),
    ];

    pub fn from_name(s: &str) -> Option<Prim> {
        Prim::ALL.iter().find(|(n, _)| *n == s).map(|x| x.1)
    }

    pub fn name(self) -> &'static str {
        Prim::ALL
            .iter()
            .find(|(_, p)| *p == self)
            .map(|x| x.0)
            .unwrap()
    }

    /// Is this a type (former) rather than a function?
    pub fn is_type(self) -> bool {
        matches!(
            self,
            Prim::Int
                | Prim::UInt
                | Prim::Float
                | Prim::Char
                | Prim::String
                | Prim::IO
                | Prim::IO1
                | Prim::Unique
                | Prim::Array
                | Prim::UArray
                | Prim::Dense
                | Prim::Region
                | Prim::Ref
                | Prim::Borrow
                | Prim::BorrowIO
                | Prim::Eff
                | Prim::Cell
                | Prim::Arena
                | Prim::RIO
                | Prim::In
                | Prim::RefIn
                | Prim::Lazy
                | Prim::Cap
                | Prim::ThreadBound
                | Prim::Thread
                | Prim::MVar
                | Prim::Chan
                | Prim::Handle
        )
    }

    /// The variance of the `k`th argument of this type former (BUG-0080).
    /// Covariant where the prim operations only take values of the argument
    /// out: the result of an action (`IO`, `IO1`, and of `RIO r` and `Eff
    /// es`), a thunk (`Lazy`), a thread (`Thread`, whose `join` gives its
    /// result), the elements of a shared read-only array (`Array`: an
    /// update needs a `Unique (Array a)`, and `thaw` copies an array that
    /// is shared), and a unique value (`Unique`, which nothing else refers
    /// to). Invariant elsewhere: mutable cells and channels (`MVar`,
    /// `Chan`, `Cell`, `Ref`, `In`, `RefIn`, `Borrow`), regions and effect
    /// lists, `UArray`, `Dense`.
    pub fn variance(self, k: usize) -> Variance {
        match (self, k) {
            (Prim::IO | Prim::IO1 | Prim::Lazy | Prim::Array | Prim::Unique | Prim::Thread, 0)
            | (Prim::RIO | Prim::Eff, 1) => Variance::Co,
            _ => Variance::Inv,
        }
    }
}

/// How a type former's type changes with one of its arguments (BUG-0080):
/// where a refinement inside the argument may be forgotten or added
/// (`Ev::sub`, with `Ev::strict_refinements`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Variance {
    /// The values of the argument are only taken out (fields, results of
    /// actions): `List {d : Int | d /= 0}` is a `List Int`, a refinement
    /// may be forgotten there but not added.
    Co,
    /// The values of the argument are only given (the parameters of
    /// functions): a refinement may be added there but not forgotten.
    Contra,
    /// Both, or not known (indices, mutable cells, the argument of a type
    /// variable): the refinements must be the same.
    Inv,
}

impl Variance {
    /// The variance of a place of variance `inner` inside a place of
    /// variance `self`.
    pub fn then(self, inner: Variance) -> Variance {
        match self {
            Variance::Co => inner,
            Variance::Contra => inner.flip(),
            Variance::Inv => Variance::Inv,
        }
    }

    /// The variance of the parameter of a function type at a place of
    /// variance `self`.
    pub fn flip(self) -> Variance {
        match self {
            Variance::Co => Variance::Contra,
            Variance::Contra => Variance::Co,
            Variance::Inv => Variance::Inv,
        }
    }
}

/// The module of effects (spec-v0.0.7.md §2): its `Has` is solved by the
/// compiler.
pub const EFFECT_MODULE: &str = "Std.Effect";

#[derive(Clone, Debug, Default)]
pub struct Program {
    /// Indexed like the resolver's globals.
    pub globals: Vec<Global>,
    /// Names for printing (qualified).
    pub names: Vec<String>,
    pub main: Option<GName>,
    /// Definitions in elaboration order (for lowering).
    pub order: Vec<GName>,
    pub builtins: Builtins,
    /// Traits, by the name of their dictionary type.
    pub traits: HashMap<GName, TraitInfo>,
    /// Implementations of each trait.
    pub impls: HashMap<GName, Vec<ImplInfo>>,
    /// The positions in `impls` of the implementations of a trait with a
    /// `key` (`None`: those without one), so that instance search only
    /// tries those that can match (FEAT-0255).
    pub impl_index: HashMap<(GName, Option<GName>), Vec<usize>>,
    /// The structs and unions of extern blocks, by data type
    /// (spec-v0.0.6.md §1.3).
    pub c_records: HashMap<GName, CRecord>,
    /// Declared totality of definitions (spec-v0.0.4.md §1); absent is
    /// `covering`.
    pub totality: HashMap<GName, (Totality, Span)>,
    /// Definitions declared `trusted` (spec-v0.0.5.md §4.2): the
    /// refinements of their result and their `total` are assumed.
    pub trusted: HashSet<GName>,
    /// `decreasing` measures of definitions.
    pub measures: HashMap<GName, Measure>,
    /// Where values are checked against refinement types: the `site` of
    /// each `primRefine` (spec-v0.0.4.md §3).
    pub refine_sites: Vec<RefineSite>,
    /// The globals used in the erased values of definition bodies (proofs
    /// and indices, not types), with the place of each use: an erased
    /// value is never computed, so they must be total (spec-v0.0.4.md
    /// §2.4, BUG-0033).
    pub erased_uses: Vec<(GName, Span)>,
    /// Every refinement was proved or is checked at run time
    /// (`--contracts=verify|check`): the operations that rely on proofs
    /// may drop their checks (spec-v0.0.4.md §5). `false` (the default)
    /// keeps the checks.
    pub proofs_trusted: bool,
    /// The items of extern blocks that the program does not use
    /// (definitions, data types, functions, implementations and their
    /// methods, FEAT-0255): not lowered.
    pub unused: HashSet<GName>,
    /// The height of each definition with a body, indexed like `globals`:
    /// one more than the greatest height of the definitions that its body
    /// names (those defined before it), 0 for the other globals. Of two
    /// definitions that do not match, unification unfolds the higher one
    /// first (`Ev::unify`).
    pub heights: Vec<u32>,
    /// The methods of the `impl`s with erased variables that hold values
    /// (their sorts are the types of values): by the position of each
    /// variable (the leading lambdas of the method), how to declare it to
    /// pass it at run time, in the syntax of the `impl` ("declare it `many
    /// n : Int` in the `impl`"), for the helps of later stages (a check at
    /// run time that would use it, `cirkalang-check`; open item 19 of
    /// 12-cirkalang.md §9.1).
    pub impl_var_decls: HashMap<GName, Vec<Option<String>>>,
    /// The files in the v2 syntax: the helps of later stages are worded in
    /// the syntax of the file they point to (FEAT-0306, ADR-162), and the
    /// terms that their diagnostics print are in its notation
    /// ([`Program::notation_of`]).
    pub v2_files: HashSet<cirka_diagnostics::FileId>,
    /// The variance of each parameter of each data type (BUG-0080), from
    /// the types of its constructors (`elab/variance.rs`). Read with
    /// [`Program::variance`].
    pub variances: HashMap<GName, Vec<Variance>>,
    /// The file of the root module (the last module, which imports the
    /// others): the program is in its syntax ([`Program::notation`]).
    pub root_file: Option<cirka_diagnostics::FileId>,
    /// The functions exported to C that passed their checks
    /// (`export "C" fn`, spec-v0.1.1.md §1), in the order of the modules.
    pub exports: Vec<ExportInfo>,
}

/// How deep the type of a parameter or the result of an exported function
/// may nest (E1277, `check_exports`): one level for each function pointer,
/// pointer, array and type wrapping one value; the fields of a struct or
/// union start again at level 0, as the header spells each record once,
/// by itself. A C type
/// of `Foreign` that [`foreign_c_name`] spells (`CInt`) is a leaf and
/// spends no level. The C header (`cirkalang-lower`, `header.rs`) spells
/// the types of exports with the same limit, counted the same way, so it
/// can spell every type the check accepts.
pub const EXPORT_TYPE_DEPTH: u32 = 16;

/// An instantiated data type, compared after evaluation (`Ev::data_key`):
/// the data type and its arguments in normal form.
pub type DataKey = (GName, Vec<Term>);

/// The level at which `Ev::data_key` reads back the arguments: above the
/// level of any context, so the variables of distinct levels stay
/// distinct, and low enough that binders inside cannot overflow it.
pub const DATA_KEY_LVL: u32 = 1 << 20;

/// The fields of a struct or union, each name and place paired with its
/// item, keeping those that `f` reads a value from. The name travels with
/// its item through the filter, so a field left out (a union member whose
/// type cannot be read) never shifts the names of those after it onto the
/// wrong values (BUG-0194).
pub fn pair_named<T, V>(
    names: &[(String, Span)],
    items: &[T],
    f: impl Fn(&T) -> Option<V>,
) -> Vec<(String, Span, V)> {
    names
        .iter()
        .zip(items)
        .filter_map(|((n, sp), it)| Some((n.clone(), *sp, f(it)?)))
        .collect()
}

/// The C spelling of a type of `Foreign` (by its name after `Foreign.`),
/// of the size and signedness that lowering passes it with
/// (`cirkalang-lower`'s `foreign_cty`). `CSSize` is `ptrdiff_t` (`ssize_t`
/// is POSIX, not C), `CBool` is `uint8_t` (one byte, as C's `_Bool`, also
/// in C++). `CLLong` and `CULLong` are `long long` and `unsigned long
/// long`, 64 bits on every target, so the header checks no size for them
/// (it does for `long`, FEAT-1049).
///
/// The one table for both users: the C header writes these names
/// (`header.rs`), and the depth check of the types of exports (E1277,
/// [`EXPORT_TYPE_DEPTH`]) treats these types as leaves, spending no level
/// on them, as the header spells them at once.
pub fn foreign_c_name(name: &str) -> Option<&'static str> {
    Some(match name {
        "CChar" => "char",
        "CUChar" => "unsigned char",
        "CShort" => "short",
        "CUShort" => "unsigned short",
        "CInt" => "int",
        "CUInt" => "unsigned int",
        "CLong" => "long",
        "CULong" => "unsigned long",
        "CLLong" => "long long",
        "CULLong" => "unsigned long long",
        "CSize" => "size_t",
        "CSSize" => "ptrdiff_t",
        "CFloat" => "float",
        "CDouble" => "double",
        "CBool" => "uint8_t",
        _ => return None,
    })
}

/// A function exported to C (spec-v0.1.1.md §1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportInfo {
    /// The definition, whose type is checked: no implicit, erased or linear
    /// parameters, and parameters and result that cross the boundary.
    pub def: GName,
    /// The C symbol.
    pub symbol: String,
    /// Where the symbol is written (`export "C" fn f`, `= "sym"`).
    pub span: Span,
}

/// A place where a value must satisfy a refinement.
#[derive(Clone, Debug)]
pub struct RefineSite {
    pub span: Span,
    /// The definition it is in.
    pub def: String,
    /// The site proves a precondition: an application that reaches an
    /// erased implicit parameter of type `{u : () | p}` (`requires` in the
    /// v2 syntax, 12-cirkalang.md §9.1). `false` for a value checked
    /// against a refinement type.
    pub precondition: bool,
    /// The function whose precondition it is: the head of the application,
    /// a function by name whose own type has the parameter. `None` when
    /// the parameter comes from elsewhere (a local function, or the result
    /// of `id` in `id clamp 5 1 3`), and for a refinement.
    pub callee: Option<String>,
    /// The check never runs where it is (unless in the predicate of a check
    /// that runs): the marked value (for a precondition, the application)
    /// is erased, in a type, an erased `let`, a definition that is a type,
    /// or inside an erased argument, or it is an erased argument of an
    /// application that is erased. Lowering drops it, and with it a
    /// check: one that is not proved is E0501 (BUG-0075).
    pub erased: bool,
    /// The marked value is an erased argument of an application (`f a`
    /// with `f : (0 n : {k : Int | k > 0}) -> …`, or a precondition of
    /// it), not a value inside one (BUG-0075). Lowering drops the
    /// argument: where the check runs (the application runs, or it is in
    /// the predicate of a check that runs), it runs before the
    /// application, in a strict `let` (`refine::insert`), so its predicate
    /// and its value must not use an erased variable (E0501).
    pub hoist: bool,
    /// The refinement is one that a function value must meet where it is
    /// used at a function type without it (a mark in the wrapper of
    /// `primCoerce`).
    pub coerced: Option<Coerced>,
}

/// A refinement that a function value must meet where it is used at a
/// function type without it (`map (divNZ 10) xs`, 12-cirkalang.md §9.1):
/// where it is in the type of the value, for the diagnostics and the
/// message of the run-time check.
#[derive(Clone, Debug)]
pub struct Coerced {
    /// The parameter of the value's type that has the refinement: its
    /// name, or `None` when it has none (or for the result).
    pub param: Option<String>,
    /// The refinement is that of the value's result (its type promises it).
    pub result: bool,
    /// Deeper than the parameters and the result of the value's type (in
    /// the type of a parameter that is itself a function).
    pub nested: bool,
    pub function: CoercedFn,
    /// The type the value is used at, printed.
    pub used_as: String,
}

/// The function value of a [`Coerced`] refinement.
#[derive(Clone, Debug)]
pub enum CoercedFn {
    /// A function named by a global (applied or not): its name.
    Global(String),
    Lambda,
    /// A local or another value.
    Value,
}

/// A termination measure (spec-v0.0.4.md §1.3): a term of type `Int` or
/// `Nat` in the context of the first `nparams` parameters of the
/// definition (its leading lambdas).
#[derive(Clone, Debug)]
pub struct Measure {
    pub term: Term,
    pub nparams: usize,
    /// `Nat` (non-negative by construction) rather than `Int`.
    pub nat: bool,
    pub span: Span,
}

/// A trait: its dictionary type is the `Global::Data` of the same name,
/// with one constructor whose fields are the supertraits, then the methods
/// (spec-v0.0.2.md §3).
#[derive(Clone, Debug)]
pub struct TraitInfo {
    pub con: GName,
    /// Selector of each supertrait.
    pub supers: Vec<GName>,
    pub super_traits: Vec<GName>,
    /// Default definition of each method.
    pub defaults: Vec<Option<GName>>,
}

/// An instance: `dict : {vars} -> {ω ctx} -> Trait args`.
#[derive(Clone, Copy, Debug)]
pub struct ImplInfo {
    pub dict: GName,
    pub nvars: usize,
    pub nctx: usize,
    /// The type constructor at the head of the first argument of the
    /// instance (`Storable (Ptr a)`: `Ptr`), when there is one: the
    /// instance only matches goals with the same one.
    pub key: Option<GName>,
}

/// Prelude types and constructors used by built-in sugar (literals,
/// `if`, tuples, lists, `do`) and primitive types.
#[derive(Clone, Debug, Default)]
pub struct Builtins {
    pub bool_: Option<GName>,
    pub true_: Option<GName>,
    pub false_: Option<GName>,
    pub unit: Option<GName>,
    pub mk_unit: Option<GName>,
    pub pair: Option<GName>,
    pub mk_pair: Option<GName>,
    pub list: Option<GName>,
    pub nil: Option<GName>,
    pub cons: Option<GName>,
    pub nat: Option<GName>,
    pub zero: Option<GName>,
    pub succ: Option<GName>,
    pub bind: Option<GName>,
    pub prim_bind: Option<GName>,
    pub then: Option<GName>,
    pub num: Option<GName>,
    pub from_int: Option<GName>,
    pub negate: Option<GName>,
    pub int: Option<GName>,
    pub uint: Option<GName>,
    pub float: Option<GName>,
    pub char_: Option<GName>,
    pub string: Option<GName>,
    pub io: Option<GName>,
    pub unique: Option<GName>,
    // IO with a linear result (spec-v0.0.2.md §5.2).
    pub io1: Option<GName>,
    pub prim_pure: Option<GName>,
    pub prim_pure1: Option<GName>,
    pub prim_bind1: Option<GName>,
    pub prim_bind_to1: Option<GName>,
    pub prim_bind11: Option<GName>,
    // Resources (§5.3).
    pub drop_trait: Option<GName>,
    pub release_trait: Option<GName>,
    pub drop_method: Option<GName>,
    pub release_method: Option<GName>,
    pub drop_free: Option<GName>,
    pub release_free: Option<GName>,
    pub release_by_drop: Option<GName>,
    pub drop_after: Option<GName>,
    pub release_after: Option<GName>,
    pub drop_after1: Option<GName>,
    pub release_after1: Option<GName>,
    // Errors (§6).
    pub result: Option<GName>,
    pub ok: Option<GName>,
    pub err: Option<GName>,
    // Unrestricted values (§5.6).
    pub mk_ur: Option<GName>,
    // Short-circuit operators (spec-v0.0.3.md §4.3).
    pub and: Option<GName>,
    pub or: Option<GName>,
    // Proofs (spec-v0.0.4.md §2).
    pub equal: Option<GName>,
    pub refl: Option<GName>,
    pub void: Option<GName>,
    pub rewrite: Option<GName>,
    /// `subsetOf a p`: the refinement type `{x : a | p x}` (spec-v0.0.4.md §3).
    pub subset_of: Option<GName>,
    /// `primRefine {a} p site x`: `x` checked against `{y : a | p y}`.
    pub refine: Option<GName>,
    /// `primCoerce {a} {b} w f`: the function value `f` used at a type with
    /// other refinements ([`Prim::Coerce`]).
    pub coerce: Option<GName>,
    // Threads (spec-v0.0.5.md §1).
    pub send_trait: Option<GName>,
    /// `Cap` and `Capability` (spec-v0.0.7.md §1).
    pub cap: Option<GName>,
    pub capability: Option<GName>,
    pub maybe: Option<GName>,
    pub nothing: Option<GName>,
    pub just: Option<GName>,
    /// `Has` and `Handlers` of `Std.Effect` (spec-v0.0.7.md §2.3), when
    /// the program uses it.
    pub has_trait: Option<GName>,
    pub handlers: Option<GName>,
}

impl Program {
    pub fn get(&self, g: GName) -> &Global {
        &self.globals[g.0 as usize]
    }

    pub fn name(&self, g: GName) -> &str {
        &self.names[g.0 as usize]
    }

    /// Short (unqualified) name.
    pub fn short_name(&self, g: GName) -> &str {
        let n = self.name(g);
        match n.rfind('.') {
            Some(i) if i + 1 < n.len() && !n[..i].ends_with('.') => &n[i + 1..],
            _ => n,
        }
    }

    pub fn type_of(&self, g: GName) -> Option<&Term> {
        match self.get(g) {
            Global::Def { ty, .. }
            | Global::Data { ty, .. }
            | Global::Con { ty, .. }
            | Global::Prim { ty, .. }
            | Global::Extern { ty, .. } => Some(ty),
            Global::Missing => None,
        }
    }

    pub fn prim_of(&self, g: GName) -> Option<Prim> {
        match self.get(g) {
            Global::Prim { prim, .. } => Some(*prim),
            _ => None,
        }
    }

    /// The height of `g` (`heights`).
    pub fn height(&self, g: GName) -> u32 {
        self.heights.get(g.0 as usize).copied().unwrap_or(0)
    }

    /// The variance of the `k`th argument of the type former `g`
    /// (BUG-0080): of a data type, `variances`; of a primitive type,
    /// [`Prim::variance`]. Invariant where it is not known (an index).
    pub fn variance(&self, g: GName, k: usize) -> Variance {
        match self.get(g) {
            Global::Prim { prim, .. } => prim.variance(k),
            _ => self
                .variances
                .get(&g)
                .and_then(|v| v.get(k).copied())
                .unwrap_or(Variance::Inv),
        }
    }

    /// Whether `g` is a primitive type former (`IO`, `Int`).
    pub fn is_prim_type(&self, g: GName) -> bool {
        self.prim_of(g).is_some_and(Prim::is_type)
    }

    /// The notation of the syntax of the file `file`: a diagnostic prints
    /// terms in that of the file of its primary label (open item 34 of
    /// 12-cirkalang.md §9.1). A place in no file (`Span::DUMMY`) is in
    /// that of the program ([`Program::notation`]), in every stage.
    pub fn notation_of(&self, file: cirka_diagnostics::FileId) -> Notation {
        if file == cirka_diagnostics::Span::DUMMY.file {
            self.notation()
        } else if self.v2_files.contains(&file) {
            Notation::V2
        } else {
            Notation::Legacy
        }
    }

    /// The notation of the syntax of the program, that of its root module
    /// (`--dump=tt`, [`print_program`]).
    pub fn notation(&self) -> Notation {
        match self.root_file {
            Some(f) if self.v2_files.contains(&f) => Notation::V2,
            _ => Notation::Legacy,
        }
    }
}

// ---------------------------------------------------------------------
// Printing

/// Prints a term in the notation `n`, with `names` giving the names of
/// the variables in scope (outermost first).
pub fn print_term(p: &Program, names: &mut Vec<Name>, t: &Term, n: Notation) -> String {
    let mut s = String::new();
    pt(p, n, names, t, 0, &mut s);
    s
}

fn fresh_name(names: &[Name], x: &Name) -> Name {
    if x.as_ref() == "_" {
        return x.clone();
    }
    let mut cand: Name = x.clone();
    let mut i = 1;
    while names.contains(&cand) {
        cand = format!("{x}{i}").into();
        i += 1;
    }
    cand
}

/// The multiplicity of an explicit binder: `(0 x : A)`, `(erased x : A)`.
fn mult_prefix(m: Mult, n: Notation) -> &'static str {
    match (n, m) {
        (_, Mult::Many) => "",
        (Notation::Legacy, Mult::Zero) => "0 ",
        (Notation::Legacy, Mult::One) => "1 ",
        (Notation::V2, Mult::Zero) => "erased ",
        (Notation::V2, Mult::One) => "lin ",
    }
}

/// `x` is the name of an operator (`+`, `::`), not of a function or a
/// constructor: it is written infix, and in parentheses as a value.
fn is_operator(x: &str) -> bool {
    x.starts_with(|c: char| !(c.is_alphanumeric() || c == '_' || c == '\''))
}

/// `a` is a constraint: a trait applied to arguments (the type of an
/// instance argument, `[C a] ->` in the v2 notation).
fn is_constraint(p: &Program, a: &Term) -> bool {
    let mut h = a;
    while let Term::App(f, _, _) = h {
        h = f;
    }
    matches!(h, Term::Global(g) if p.traits.contains_key(g))
}

// Precedence: 0 = top (lambda, pi, let), 1 = application spine, 2 = atom.
// In the v2 notation, a block and a `match` are operands (in parentheses
// only at 2).
fn pt(p: &Program, n: Notation, names: &mut Vec<Name>, t: &Term, prec: u8, s: &mut String) {
    let paren = |s: &mut String, open: bool| {
        if open {
            s.push('(');
        }
    };
    let v2 = n == Notation::V2;
    match t {
        Term::Var(i) => {
            let k = names.len() as i64 - 1 - *i as i64;
            match names.get(k as usize) {
                Some(x) if k >= 0 => s.push_str(x),
                _ => {
                    let _ = write!(s, "#{i}");
                }
            }
        }
        // An operator that is not applied to its two operands is a value,
        // `(+)` in the v2 notation (where `- 10` and `(/ 1)` mean other
        // things).
        Term::Global(g) if v2 && is_operator(p.short_name(*g)) => {
            let _ = write!(s, "({})", p.short_name(*g));
        }
        Term::Global(g) => s.push_str(p.short_name(*g)),
        Term::Type => s.push_str("Type"),
        Term::LType => s.push_str("LType"),
        Term::Lit(l) => {
            let _ = write!(s, "{l}");
        }
        Term::Meta(m) | Term::InsertedMeta(m, _) => {
            // Not numbered: the numbers change with the size of the Prelude.
            let _ = m;
            s.push('_');
        }
        Term::Error => s.push_str("<error>"),
        Term::App(..) => {
            let mut args = Vec::new();
            let mut h = t;
            while let Term::App(f, a, i) = h {
                args.push((a, *i));
                h = f;
            }
            args.reverse();
            // A refinement type (spec-v0.0.4.md §3): `subsetOf A (\x => p)`
            // is printed as written, `{x : A | p}`, `refined(x : A | p)` in
            // the v2 notation.
            if let Term::Global(g) = h
                && p.builtins.subset_of == Some(*g)
                && let [(a, Icit::Expl), (pred, Icit::Expl)] = args.as_slice()
                && let Term::Lam(x, _, _, _, body) = &***pred
            {
                let x2 = fresh_name(names, x);
                if v2 {
                    let _ = write!(s, "refined({x2} : ");
                } else {
                    let _ = write!(s, "{{{x2} : ");
                }
                pt(p, n, names, a, 0, s);
                s.push_str(" | ");
                names.push(x2);
                pt(p, n, names, body, 0, s);
                names.pop();
                s.push(if v2 { ')' } else { '}' });
                return;
            }
            if args.iter().all(|(_, i)| *i == Icit::Impl) {
                pt(p, n, names, h, prec, s);
                return;
            }
            // An operator applied to its two operands is printed infix
            // (`f :: es`); the fixities are not known here, so an operand
            // that is itself infix is parenthesized.
            let explicit: Vec<&Term> = args
                .iter()
                .filter(|(_, i)| *i == Icit::Expl)
                .map(|(a, _)| &***a)
                .collect();
            // Propositional equality, `x === y` in the v2 notation (which
            // binds less tightly than the operators).
            if v2
                && let (Term::Global(g), [l, r]) = (h, explicit.as_slice())
                && p.builtins.equal == Some(*g)
            {
                paren(s, prec > 0);
                pt(p, n, names, l, 1, s);
                s.push_str(" === ");
                pt(p, n, names, r, 1, s);
                if prec > 0 {
                    s.push(')');
                }
                return;
            }
            if let (Term::Global(g), [l, r]) = (h, explicit.as_slice())
                && is_operator(p.short_name(*g))
            {
                paren(s, prec > 0);
                pt(p, n, names, l, 1, s);
                let _ = write!(s, " {} ", p.short_name(*g));
                pt(p, n, names, r, 1, s);
                if prec > 0 {
                    s.push(')');
                }
                return;
            }
            paren(s, prec > 1);
            // Hide implicit arguments in the printed form.
            pt(p, n, names, h, 2, s);
            for (a, i) in args {
                if i == Icit::Impl {
                    continue;
                }
                s.push(' ');
                pt(p, n, names, a, 2, s);
            }
            if prec > 1 {
                s.push(')');
            }
        }
        // A precondition (`requires p` in the v2 syntax, 12-cirkalang.md
        // §9.1): `{requires p} -> B`, and `{requires …} -> B` once its type
        // is unfolded. No syntax writes it in a type, so the v2 notation
        // prints it alike.
        Term::Pi(x, Mult::Zero, Icit::Impl, a, b) if x.as_ref() == "requires$" => {
            paren(s, prec > 0);
            s.push_str("{requires ");
            match a.as_ref() {
                Term::App(f, pred, _)
                    if matches!(f.as_ref(), Term::App(h, _, _)
                        if matches!(h.as_ref(), Term::Global(g) if p.builtins.subset_of == Some(*g)))
                        && let Term::Lam(u, _, _, _, body) = pred.as_ref() =>
                {
                    names.push(u.clone());
                    pt(p, n, names, body, 0, s);
                    names.pop();
                }
                _ => s.push('…'),
            }
            s.push_str("} -> ");
            names.push(x.clone());
            pt(p, n, names, b, 0, s);
            names.pop();
            if prec > 0 {
                s.push(')');
            }
        }
        // The implicit binders of the v2 notation, in one pair of brackets:
        // `[implicit a : Type, Show a, many n : Int] -> B`. An instance
        // argument is its constraint (when the rest does not use it).
        Term::Pi(x, _, Icit::Impl, _, _) if v2 && x.as_ref() != "requires$" => {
            paren(s, prec > 0);
            s.push('[');
            let base = names.len();
            let mut t = t;
            while let Term::Pi(x, m, Icit::Impl, a, b) = t
                && x.as_ref() != "requires$"
            {
                if names.len() > base {
                    s.push_str(", ");
                }
                let x2 = fresh_name(names, x);
                if *m == Mult::Many && !term_mentions(b, 0) && is_constraint(p, a) {
                    pt(p, n, names, a, 1, s);
                } else {
                    let word = match m {
                        Mult::Zero => "implicit",
                        m => m.name_in(n),
                    };
                    let _ = write!(s, "{word} {x2} : ");
                    pt(p, n, names, a, 0, s);
                }
                names.push(x2);
                t = b;
            }
            s.push_str("] -> ");
            pt(p, n, names, t, 0, s);
            names.truncate(base);
            if prec > 0 {
                s.push(')');
            }
        }
        Term::Pi(x, m, i, a, b) => {
            paren(s, prec > 0);
            let dependent = term_mentions(b, 0);
            let x2 = fresh_name(names, x);
            match (i, dependent || *m != Mult::Many) {
                (Icit::Impl, _) => {
                    let _ = write!(s, "{{{}{x2} : ", mult_prefix_impl(*m));
                    pt(p, n, names, a, 0, s);
                    s.push_str("} -> ");
                }
                (Icit::Expl, true) => {
                    let _ = write!(s, "({}{x2} : ", mult_prefix(*m, n));
                    pt(p, n, names, a, 0, s);
                    s.push_str(") -> ");
                }
                (Icit::Expl, false) => {
                    pt(p, n, names, a, 1, s);
                    s.push_str(" -> ");
                }
            }
            names.push(x2);
            pt(p, n, names, b, 0, s);
            names.pop();
            if prec > 0 {
                s.push(')');
            }
        }
        Term::Lam(x, _, i, _, b) => {
            paren(s, prec > 0);
            let x2 = fresh_name(names, x);
            if *i == Icit::Impl {
                let _ = write!(s, "\\{{{x2}}} => ");
            } else {
                let _ = write!(s, "\\{x2} => ");
            }
            names.push(x2);
            pt(p, n, names, b, 0, s);
            names.pop();
            if prec > 0 {
                s.push(')');
            }
        }
        // A `let` of the v2 notation is a block, with the `let`s that
        // follow it: `{ let x = v; let erased y = w; e }` (with the
        // multiplicity, as for a binder: `let lin x = v;`).
        Term::Let(..) if v2 => {
            paren(s, prec > 1);
            s.push_str("{ ");
            let base = names.len();
            let mut t = t;
            while let Term::Let(x, m, _, v, b) = t {
                let x2 = fresh_name(names, x);
                let _ = write!(s, "let {}{x2} = ", mult_prefix(*m, n));
                pt(p, n, names, v, 0, s);
                s.push_str("; ");
                names.push(x2);
                t = b;
            }
            pt(p, n, names, t, 0, s);
            names.truncate(base);
            s.push_str(" }");
            if prec > 1 {
                s.push(')');
            }
        }
        Term::Let(x, _, _, v, b) => {
            paren(s, prec > 0);
            let x2 = fresh_name(names, x);
            let _ = write!(s, "let {x2} = ");
            pt(p, n, names, v, 0, s);
            s.push_str(" in ");
            names.push(x2);
            pt(p, n, names, b, 0, s);
            names.pop();
            if prec > 0 {
                s.push(')');
            }
        }
        // `case e of { P => a; … }`, `match e { P => a; … }` in the v2
        // notation.
        Term::Case(c) => {
            let open = if v2 { prec > 1 } else { prec > 0 };
            paren(s, open);
            if v2 {
                s.push_str("match ");
                pt(p, n, names, &c.scrut, 1, s);
                s.push_str(" {");
            } else {
                s.push_str("case ");
                pt(p, n, names, &c.scrut, 0, s);
                s.push_str(" of {");
            }
            for (k, a) in c.alts.iter().enumerate() {
                if k > 0 {
                    s.push(';');
                }
                s.push(' ');
                match a {
                    // The legacy notation marks an erased field, `S {k}`.
                    // The v2 one binds the fields as v2 patterns do: an
                    // erased field as any other (`S k`: its multiplicity
                    // follows from the match), and the two fields of an
                    // operator infix (`y :: ys`). An implicit field, which
                    // no pattern writes, is in braces there (display-only,
                    // as an implicit lambda).
                    Alt::Con {
                        con, fields, body, ..
                    } => {
                        let cn = p.short_name(*con);
                        let icits = match p.get(*con) {
                            Global::Con { field_icits, .. } => field_icits.as_slice(),
                            _ => &[],
                        };
                        let base = names.len();
                        // Each field's name, and whether it is in braces.
                        let mut bound = Vec::with_capacity(fields.len());
                        for (j, (x, m, _)) in fields.iter().enumerate() {
                            let x2 = fresh_name(names, x);
                            let braced = if v2 {
                                icits.get(j) == Some(&Icit::Impl)
                            } else {
                                *m == Mult::Zero
                            };
                            bound.push((x2.clone(), braced));
                            names.push(x2);
                        }
                        match bound.as_slice() {
                            [(l, false), (r, false)] if v2 && is_operator(cn) => {
                                let _ = write!(s, "{l} {cn} {r}");
                            }
                            _ => {
                                if v2 && is_operator(cn) {
                                    let _ = write!(s, "({cn})");
                                } else {
                                    s.push_str(cn);
                                }
                                for (x2, braced) in &bound {
                                    if *braced {
                                        let _ = write!(s, " {{{x2}}}");
                                    } else {
                                        let _ = write!(s, " {x2}");
                                    }
                                }
                            }
                        }
                        s.push_str(" => ");
                        pt(p, n, names, body, 0, s);
                        names.truncate(base);
                    }
                    Alt::Lit { lit, body } => {
                        let _ = write!(s, "{lit} => ");
                        pt(p, n, names, body, 0, s);
                    }
                }
            }
            if let Some(d) = &c.default {
                s.push_str("; _ => ");
                pt(p, n, names, d, 0, s);
            }
            s.push_str(" }");
            if open {
                s.push(')');
            }
        }
    }
}

fn mult_prefix_impl(m: Mult) -> &'static str {
    match m {
        Mult::Zero => "",
        Mult::One => "1 ",
        Mult::Many => "ω ",
    }
}

/// Does `t` mention the variable with index `i` (relative to `t`)?
pub fn term_mentions(t: &Term, i: u32) -> bool {
    match t {
        Term::Var(j) => *j == i,
        Term::Global(_) | Term::Type | Term::LType | Term::Lit(_) | Term::Meta(_) | Term::Error => {
            false
        }
        Term::InsertedMeta(..) => true,
        Term::Pi(_, _, _, a, b) | Term::Lam(_, _, _, a, b) => {
            term_mentions(a, i) || term_mentions(b, i + 1)
        }
        Term::App(f, a, _) => term_mentions(f, i) || term_mentions(a, i),
        Term::Let(_, _, a, v, b) => {
            term_mentions(a, i) || term_mentions(v, i) || term_mentions(b, i + 1)
        }
        Term::Case(c) => {
            term_mentions(&c.scrut, i)
                || term_mentions(&c.ret, i)
                || c.default.as_ref().is_some_and(|d| term_mentions(d, i))
                || c.alts.iter().any(|a| match a {
                    Alt::Con { fields, body, .. } => {
                        fields
                            .iter()
                            .enumerate()
                            .any(|(k, (_, _, ty))| term_mentions(ty, i + k as u32))
                            || term_mentions(body, i + fields.len() as u32)
                    }
                    Alt::Lit { body, .. } => term_mentions(body, i),
                })
        }
    }
}

/// Whether `f` holds of `t` or of a term inside it (the walk stops at the
/// first such term).
pub fn term_any(t: &Term, f: &mut impl FnMut(&Term) -> bool) -> bool {
    if f(t) {
        return true;
    }
    match t {
        Term::Pi(_, _, _, a, b) | Term::Lam(_, _, _, a, b) | Term::App(a, b, _) => {
            term_any(a, f) || term_any(b, f)
        }
        Term::Let(_, _, a, v, b) => term_any(a, f) || term_any(v, f) || term_any(b, f),
        Term::Case(c) => case_any(c, f),
        Term::Var(_)
        | Term::Global(_)
        | Term::Type
        | Term::LType
        | Term::Lit(_)
        | Term::Meta(_)
        | Term::InsertedMeta(..)
        | Term::Error => false,
    }
}

/// [`term_any`] of the terms of the match `c` (its scrutinee, return type,
/// alternatives and default), without the match itself.
pub fn case_any(c: &Case, f: &mut impl FnMut(&Term) -> bool) -> bool {
    term_any(&c.scrut, f)
        || term_any(&c.ret, f)
        || c.default.as_ref().is_some_and(|d| term_any(d, f))
        || c.alts.iter().any(|a| match a {
            Alt::Con {
                fields,
                refine,
                body,
                ..
            } => {
                fields.iter().any(|(_, _, t)| term_any(t, f))
                    || refine.iter().any(|(_, t)| term_any(t, f))
                    || term_any(body, f)
            }
            Alt::Lit { body, .. } => term_any(body, f),
        })
}

/// Shifts the variables of `t` with index `>= cutoff` by `by` (for moving
/// a term under `by` new binders).
pub fn shift(t: &Term, cutoff: u32, by: u32) -> Term {
    let s = |t: &Term, c: u32| Rc::new(shift(t, c, by));
    match t {
        Term::Var(i) if *i >= cutoff => Term::Var(i + by),
        Term::Var(_)
        | Term::Global(_)
        | Term::Type
        | Term::LType
        | Term::Lit(_)
        | Term::Meta(_)
        | Term::InsertedMeta(..)
        | Term::Error => t.clone(),
        Term::Pi(x, m, i, a, b) => Term::Pi(x.clone(), *m, *i, s(a, cutoff), s(b, cutoff + 1)),
        Term::Lam(x, m, i, a, b) => Term::Lam(x.clone(), *m, *i, s(a, cutoff), s(b, cutoff + 1)),
        Term::App(f, a, i) => Term::App(s(f, cutoff), s(a, cutoff), *i),
        Term::Let(x, m, a, v, b) => {
            Term::Let(x.clone(), *m, s(a, cutoff), s(v, cutoff), s(b, cutoff + 1))
        }
        Term::Case(k) => Term::Case(Rc::new(Case {
            scrut: shift(&k.scrut, cutoff, by),
            ret: shift(&k.ret, cutoff, by),
            default: k.default.as_ref().map(|d| shift(d, cutoff, by)),
            alts: k
                .alts
                .iter()
                .map(|a| match a {
                    Alt::Con {
                        con,
                        fields,
                        refine,
                        body,
                    } => {
                        let n = fields.len() as u32;
                        Alt::Con {
                            con: *con,
                            fields: fields
                                .iter()
                                .enumerate()
                                .map(|(j, (x, m, ty))| {
                                    (x.clone(), *m, shift(ty, cutoff + j as u32, by))
                                })
                                .collect(),
                            refine: refine
                                .iter()
                                .map(|(ix, t)| {
                                    let ix = if *ix >= cutoff + n { ix + by } else { *ix };
                                    (ix, shift(t, cutoff + n, by))
                                })
                                .collect(),
                            body: shift(body, cutoff + n, by),
                        }
                    }
                    Alt::Lit { lit, body } => Alt::Lit {
                        lit: lit.clone(),
                        body: shift(body, cutoff, by),
                    },
                })
                .collect(),
        })),
    }
}

/// Prints the definitions for dumps (`--dump=tt`), in the notation of the
/// program ([`Program::notation`]).
pub fn print_program(p: &Program) -> String {
    let n = p.notation();
    let mut s = String::new();
    for g in &p.order {
        let name = p.name(*g).to_string();
        match p.get(*g) {
            Global::Def { ty, body } => {
                let _ = writeln!(s, "{name} : {}", print_term(p, &mut Vec::new(), ty, n));
                if let Some(b) = body {
                    let _ = writeln!(s, "{name} = {}", print_term(p, &mut Vec::new(), b, n));
                }
            }
            Global::Data { ty, univ, .. } => {
                let _ = writeln!(
                    s,
                    "data {name} : {} ({:?})",
                    print_term(p, &mut Vec::new(), ty, n),
                    univ
                );
            }
            Global::Con { ty, .. } => {
                let _ = writeln!(
                    s,
                    "  con {name} : {}",
                    print_term(p, &mut Vec::new(), ty, n)
                );
            }
            Global::Prim { ty, .. } => {
                let _ = writeln!(s, "prim {name} : {}", print_term(p, &mut Vec::new(), ty, n));
            }
            Global::Extern { ty, abi, info } => {
                let sym = match (&info.symbol, info.call) {
                    (_, ExternCall::Dynamic) => " \"dynamic\"".to_string(),
                    (_, ExternCall::Wrapper) => " \"wrapper\"".to_string(),
                    (Some(x), ExternCall::Addr) => format!(" \"&{x}\""),
                    (Some(x), _) => format!(" {x:?}"),
                    (None, _) => String::new(),
                };
                let var = match info.variadic {
                    Some(k) => format!(" (variadic {k})"),
                    None => String::new(),
                };
                let _ = writeln!(
                    s,
                    "extern {abi:?}{sym}{var} {name} : {}",
                    print_term(p, &mut Vec::new(), ty, n)
                );
            }
            Global::Missing => {}
        }
    }
    s
}

#[cfg(test)]
mod c_name_tests {
    use super::*;

    /// A field left out before another keeps the names with their values.
    #[test]
    fn pair_named_keeps_names_with_their_items() {
        let names: Vec<(String, Span)> = ["a", "b", "c"]
            .iter()
            .map(|n| (n.to_string(), Span::DUMMY))
            .collect();
        let got = pair_named(&names, &[1, -2, 3], |x| (*x > 0).then_some(*x * 10));
        let got: Vec<(&str, i32)> = got.iter().map(|(n, _, v)| (n.as_str(), *v)).collect();
        assert_eq!(got, [("a", 10), ("c", 30)]);
    }
}
