//! Abstract syntax of the sketch syntax (`docs/design.md` section 5).

use crate::source::Span;
use crate::types::{Location, Multiplicity};

#[derive(Clone, Debug, PartialEq)]
pub struct Ident {
    pub name: String,
    pub span: Span,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Module {
    pub items: Vec<Item>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Entity(EntityDecl),
    Fn(FnDecl),
    Tick(Block),
    Load(Block),
}

/// `entity Boss : Zombie { ... }`
#[derive(Clone, Debug, PartialEq)]
pub struct EntityDecl {
    pub name: Ident,
    pub parent: Option<Ident>,
    pub fields: Vec<FieldDecl>,
    pub invariants: Vec<Expr>,
    pub methods: Vec<FnDecl>,
    pub span: Span,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldKind {
    Score,
    Nbt,
    Tag,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FieldDecl {
    pub kind: FieldKind,
    pub name: Ident,
    pub ty: Option<TypeExpr>,
    pub span: Span,
}

/// `fn hit(dmg: int) at this requires ... ensures ... { ... }`
#[derive(Clone, Debug, PartialEq)]
pub struct FnDecl {
    pub name: Ident,
    pub is_async: bool,
    pub params: Vec<Param>,
    pub row: RowSyntax,
    pub requires: Vec<Expr>,
    pub ensures: Vec<Expr>,
    pub body: Block,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Param {
    pub name: Ident,
    pub ty: TypeExpr,
}

/// The context slots a signature writes out. `this` is implicit inside
/// `entity`; free functions have none.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RowSyntax {
    pub at: Option<AtSyntax>,
    pub dim: Option<Ident>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AtSyntax {
    /// `at`: some position.
    Some,
    /// `at this`: the executor's own position.
    This,
}

/// `int`, `Boss`, `Boss?`, `Boss[]`
#[derive(Clone, Debug, PartialEq)]
pub struct TypeExpr {
    pub name: Ident,
    pub multiplicity: Multiplicity,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub stmts: Vec<Stmt>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Stmt {
    /// `score x: int = ...`, `nbt f: float = ...`, `let q = @e[...]`
    Let {
        location: Option<Location>,
        name: Ident,
        ty: Option<TypeExpr>,
        init: Expr,
    },
    Assign {
        target: Expr,
        op: AssignOp,
        value: Expr,
    },
    Expr(Expr),
    If {
        cond: Expr,
        then: Block,
        otherwise: Option<Block>,
    },
    /// `if let b = this.attacker { ... } else { ... }`
    IfLet {
        name: Ident,
        value: Expr,
        then: Block,
        otherwise: Option<Block>,
    },
    /// `for b in @e[...] [at b] { ... }`
    For {
        name: Ident,
        query: Expr,
        at: bool,
        body: Block,
    },
    While {
        cond: Expr,
        body: Block,
    },
    Return(Option<Expr>),
    AwaitTicks(Expr),
    AwaitUntil(Expr),
    Spawn(Expr),
    Cancel(Expr),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssignOp {
    Set,
    Add,
    Sub,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Int(i64, Span),
    Float(f64, Span),
    Bool(bool, Span),
    Str(String, Span),
    Name(Ident),
    This(Span),
    /// `@e[Boss, distance <= 10]`
    Selector {
        var: char,
        args: Vec<SelectorArg>,
        span: Span,
    },
    Field {
        base: Box<Expr>,
        name: Ident,
    },
    Call {
        callee: Box<Expr>,
        args: Vec<Expr>,
        span: Span,
    },
    Unary {
        op: UnaryOp,
        expr: Box<Expr>,
        span: Span,
    },
    Binary {
        op: BinaryOp,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
        span: Span,
    },
    /// `old(hp)` in an `ensures` clause.
    Old(Box<Expr>, Span),
}

#[derive(Clone, Debug, PartialEq)]
pub enum SelectorArg {
    /// `Boss`: an entity class, sugar for its type filter and tag.
    Class(Ident),
    /// `distance <= 10`
    Compare {
        key: Ident,
        op: BinaryOp,
        value: Box<Expr>,
    },
    /// `nearest` and other bare flags.
    Flag(Ident),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnaryOp {
    Neg,
    Not,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}
