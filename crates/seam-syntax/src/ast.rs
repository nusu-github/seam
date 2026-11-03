//! Abstract syntax of the surface syntax (`docs/language/`).

use std::fmt;

use seam_base::source::Span;
use seam_base::types::Location;

#[derive(Clone, Debug, PartialEq)]
pub struct Ident {
    pub name: String,
    pub span: Span,
}

/// `minecraft:zombie`, `boss_fight:phase2`, or a bare `zombie`, whose
/// namespace is `minecraft`.
#[derive(Clone, Debug, PartialEq)]
pub struct Resource {
    pub namespace: Option<String>,
    pub path: String,
    pub span: Span,
}

impl Resource {
    /// `minecraft:zombie`, with the default namespace made explicit.
    pub fn render(&self) -> String {
        format!(
            "{}:{}",
            self.namespace.as_deref().unwrap_or("minecraft"),
            self.path
        )
    }
}

/// One source file: `namespace ns` followed by items.
#[derive(Clone, Debug, PartialEq)]
pub struct Module {
    /// `namespace <ns>`: required of the root file, optional in a file
    /// read through `import`, which inherits the root's (spec 3.10).
    pub namespace: Option<Ident>,
    pub items: Vec<Item>,
}

/// `import "<path>"` at the top of a file: `path` is as written, relative to
/// the importing file, `.seam` optional (spec 3.10).
#[derive(Clone, Debug, PartialEq)]
pub struct ImportDecl {
    pub path: String,
    pub path_span: Span,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Entity(EntityDecl),
    Fn(FnDecl),
    Global(GlobalDecl),
    Const(ConstDecl),
    Enum(EnumDecl),
    Tick(Block),
    Load(Block),
    Import(ImportDecl),
    /// `on Player.kill of Zombie at this cost <= 12 { ... }`
    Handler(HandlerDecl),
    /// `every 1s { ... }`: the period in ticks, its span, and the body.
    Every(u64, Span, Block),
    /// `sweep every 1d grace 3d`: the program's record sweep (spec 3.3, D49).
    Sweep(SweepDecl),
    /// `extern fn #bs.math:sin() cost <= 18`
    Extern(ExternDecl),
}

/// `extern fn [#]ns:path() [-> int] [row] [cost <= N]`: a function or
/// function tag of another pack, with the row and the cost its author
/// asserts (spec 3.11, D47). No parameters and no body.
#[derive(Clone, Debug, PartialEq)]
pub struct ExternDecl {
    /// `#ns:path`: a function tag.
    pub tag: bool,
    /// `bs.math:sin`, without the `#`.
    pub id: String,
    pub id_span: Span,
    pub ret: Option<TypeExpr>,
    pub row: RowSyntax,
    /// `cost <= n`
    pub cost: Option<(i64, Span)>,
    pub span: Span,
}

impl ExternDecl {
    /// The id as a `function` command names it: `#bs.math:sin`, `ns:x`.
    pub fn target(&self) -> String {
        if self.tag {
            format!("#{}", self.id)
        } else {
            self.id.clone()
        }
    }
}

/// `sweep every <time> [grace <time>]`: each period, look up a batch of the
/// indexed record ids and delete the records of the entities missing for the
/// grace (spec 3.3, D49). Times are in ticks.
#[derive(Clone, Debug, PartialEq)]
pub struct SweepDecl {
    pub period: (u64, Span),
    pub grace: Option<(u64, Span)>,
    pub span: Span,
}

/// An event handler (spec, events; D39): the game calls it. `class` is
/// `Player` or a class derived from it, `event` one of the preset names or
/// `advancement` for the escape hatch, `filter` what the event name takes.
#[derive(Clone, Debug, PartialEq)]
pub struct HandlerDecl {
    pub class: Ident,
    pub event: Ident,
    pub filter: Option<HandlerFilter>,
    /// `at this` written out; the row is the same either way.
    pub at_this: bool,
    /// `cost <= n`
    pub cost: Option<(i64, Span)>,
    pub body: Block,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub enum HandlerFilter {
    /// `of Zombie`: the other entity's class.
    Of(Ident),
    /// `by Zombie`: the other entity's class.
    By(Ident),
    /// `minecraft:golden_apple`, `minecraft:the_nether`: an item, block or dimension.
    Resource(Resource),
    /// `#minecraft:logs`: a tag of items or blocks.
    Tag(Resource),
    /// `advancement minecraft:using_item `{...}``: any trigger, with its
    /// conditions JSON verbatim.
    Advancement {
        trigger: Resource,
        conditions: Option<(String, Span)>,
    },
    /// `minecraft.custom:minecraft.jump`: the scoreboard criterion of `stat`.
    Criterion(String, Span),
    /// `on trigger menu(choice: int)`: the objective's name and the
    /// parameter that takes its value.
    Trigger { name: Ident, param: Option<Param> },
    /// `on change hp`, written in `entity Grunt`: the `score` field watched.
    Change(Ident),
}

/// `enum Phase { Idle, Charge = 5, Laser }` (syntax 9, design 3.4).
#[derive(Clone, Debug, PartialEq)]
pub struct EnumDecl {
    pub name: Ident,
    pub variants: Vec<Variant>,
    pub span: Span,
}

/// One variant: its name, and its value when written (`Charge = 5`); an
/// unwritten value is the previous one plus one, the first 0.
#[derive(Clone, Debug, PartialEq)]
pub struct Variant {
    pub name: Ident,
    pub value: Option<i64>,
    pub span: Span,
}

/// `entity Boss : minecraft:zombie { ... }`
#[derive(Clone, Debug, PartialEq)]
pub struct EntityDecl {
    pub name: Ident,
    pub parent: Option<Parent>,
    pub fields: Vec<FieldDecl>,
    pub invariants: Vec<Expr>,
    pub methods: Vec<FnDecl>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Parent {
    /// Another entity class.
    Class(Ident),
    /// A vanilla entity type.
    Vanilla(Resource),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldKind {
    Score,
    Nbt,
    Tag,
}

/// `score hp: int`, `tag enraged`, `nbt data: float`
#[derive(Clone, PartialEq)]
pub struct FieldDecl {
    pub kind: FieldKind,
    pub name: Ident,
    pub ty: Option<TypeExpr>,
    /// `in "boss_hp"`: the objective or tag the field lives in, when it
    /// is not the field's name (D47).
    pub binding: Option<(String, Span)>,
    /// `= expr` after the type; `None` means 0 or `false`.
    pub default: Option<Expr>,
    pub span: Span,
}

/// Written by hand so that a field without `in` prints as it did before
/// bindings existed: the build id hashes this text (D44, D47).
impl fmt::Debug for FieldDecl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut out = f.debug_struct("FieldDecl");
        out.field("kind", &self.kind)
            .field("name", &self.name)
            .field("ty", &self.ty);
        if self.binding.is_some() {
            out.field("binding", &self.binding);
        }
        out.field("default", &self.default)
            .field("span", &self.span)
            .finish()
    }
}

/// `[async] fn hit(dmg: int) -> int when hp > 0 at this requires ... ensures ... assume ... cost <= 40 { ... }`
#[derive(Clone, PartialEq)]
pub struct FnDecl {
    pub name: Ident,
    pub is_async: bool,
    pub params: Vec<Param>,
    pub ret: Option<TypeExpr>,
    /// `when expr`: the body runs only when it holds (spec 3.5).
    pub guard: Option<Expr>,
    pub row: RowSyntax,
    /// `poll every <time>` on an entity coroutine: the period in ticks of
    /// its wake while an instance runs (spec 3.8, D49).
    pub poll: Option<(u64, Span)>,
    pub requires: Vec<Expr>,
    pub ensures: Vec<Expr>,
    pub assumes: Vec<Expr>,
    /// `cost <= n`
    pub cost: Option<(i64, Span)>,
    pub body: Block,
    pub span: Span,
}

/// Written by hand so that a function without `when` or `poll every`
/// prints as it did before they existed: the build id hashes this text
/// (D44, D49).
impl fmt::Debug for FnDecl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut out = f.debug_struct("FnDecl");
        out.field("name", &self.name)
            .field("is_async", &self.is_async)
            .field("params", &self.params)
            .field("ret", &self.ret);
        if self.guard.is_some() {
            out.field("guard", &self.guard);
        }
        out.field("row", &self.row);
        if self.poll.is_some() {
            out.field("poll", &self.poll);
        }
        out.field("requires", &self.requires)
            .field("ensures", &self.ensures)
            .field("assumes", &self.assumes)
            .field("cost", &self.cost)
            .field("body", &self.body)
            .field("span", &self.span)
            .finish()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Param {
    pub name: Ident,
    pub ty: TypeExpr,
}

/// The context slots a signature writes out: `as Class`, `at` or `at this`,
/// `in <dimension>`. Inside `entity`, `this` is implicit and `as` is not
/// written.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RowSyntax {
    pub this: Option<Ident>,
    pub at: Option<AtSyntax>,
    pub dim: Option<Resource>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AtSyntax {
    /// `at`: some position.
    Some,
    /// `at this`: the executor's own position.
    This,
}

/// `score kills: int = 0`, `nbt log: string`
#[derive(Clone, PartialEq)]
pub struct GlobalDecl {
    pub location: Location,
    pub name: Ident,
    pub ty: Option<TypeExpr>,
    /// `in "$sin.x bs.in"` or `in "bs.in"`: the holder and objective, or
    /// the objective alone, the global lives in (D47).
    pub binding: Option<(String, Span)>,
    pub init: Option<Expr>,
    pub span: Span,
}

/// Written by hand so that a global without `in` prints as it did before
/// bindings existed: the build id hashes this text (D44, D47).
impl fmt::Debug for GlobalDecl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut out = f.debug_struct("GlobalDecl");
        out.field("location", &self.location)
            .field("name", &self.name)
            .field("ty", &self.ty);
        if self.binding.is_some() {
            out.field("binding", &self.binding);
        }
        out.field("init", &self.init)
            .field("span", &self.span)
            .finish()
    }
}

/// `const BASE_DAMAGE = 5`
#[derive(Clone, Debug, PartialEq)]
pub struct ConstDecl {
    pub name: Ident,
    pub ty: Option<TypeExpr>,
    pub init: Expr,
    pub span: Span,
}

/// `int`, `Boss`, `Boss?`, `Query<Boss>`
#[derive(Clone, Debug, PartialEq)]
pub enum TypeExpr {
    Named(Ident),
    Optional(Ident),
    Query(Ident),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub stmts: Vec<Stmt>,
    pub span: Span,
}

impl Block {
    /// Whether the block, or a block inside it, awaits.
    pub fn awaits(&self) -> bool {
        self.stmts.iter().any(Stmt::awaits)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Stmt {
    /// `score x: int = e`, `nbt f: float = e`, `const k = e`
    Local {
        location: Location,
        name: Ident,
        ty: Option<TypeExpr>,
        init: Expr,
    },
    /// `let q = @e[...]`, `let a = this.attacker`: a world-side name.
    Let {
        name: Ident,
        init: Expr,
    },
    Assign {
        place: Expr,
        op: AssignOp,
        value: Expr,
    },
    Expr(Expr),
    /// `else if` is parsed as an `else` block holding one `If`.
    If {
        cond: Expr,
        then: Block,
        otherwise: Option<Block>,
    },
    /// `if let b = this.attacker { ... } else { ... }`
    IfLet {
        name: Ident,
        value: Expr,
        /// `at b` after the value: the bound entity's position.
        at: bool,
        then: Block,
        otherwise: Option<Block>,
    },
    /// `for b in @e[...] [at b] { ... }`
    ForQuery {
        name: Ident,
        query: Expr,
        at: bool,
        body: Block,
    },
    /// `for i in a..b { ... }`, half-open.
    ForRange {
        name: Ident,
        from: Expr,
        to: Expr,
        body: Block,
    },
    While {
        cond: Expr,
        body: Block,
    },
    /// `const if c { } else { }`: one branch kept at compile time (#18).
    /// `else if` after it is a `ConstIf` too: `const` applies to the chain.
    ConstIf {
        cond: Expr,
        then: Block,
        otherwise: Option<Block>,
        span: Span,
    },
    /// `const for i in a..b { }`: the body unrolled once per value, `i` a
    /// `const int` in each copy (#18).
    ConstFor {
        name: Ident,
        from: Expr,
        to: Expr,
        body: Block,
        span: Span,
    },
    /// `match phase { Idle => { } Charge, Laser => { } _ => { } }` (syntax
    /// 6, design 3.4): arms of disjoint patterns over an `int` or an enum.
    Match {
        scrutinee: Expr,
        arms: Vec<Arm>,
        span: Span,
    },
    /// `at this { ... }`
    AtThis(Block),
    /// `positioned ~ ~1 ~ { ... }`
    Positioned([Coord; 3], Block),
    /// `in minecraft:the_nether { ... }`
    In(Resource, Block),
    /// `summon Boss { ... }`: the constructor of a class declared in the file.
    Summon {
        class: Ident,
        body: Option<Block>,
        span: Span,
    },
    /// `anchored eyes { ... }`
    Anchored(Anchor, Block),
    /// `return` or `return expr`, with the span of the keyword.
    Return(Option<Expr>, Span),
    /// `await 40t`: the wait in ticks.
    AwaitTime(u64, Span),
    /// `await until expr`
    AwaitUntil(Expr),
    /// `await f(...)`: the async callee inlined into the coroutine (3.8).
    AwaitCall(Expr),
    Start(Expr),
    Cancel(Expr),
    /// `break`: leaves the innermost range or `while` loop (D18).
    Break(Span),
    /// `continue`: skips the rest of the innermost loop or fork body (D17).
    Continue(Span),
    /// `attach Boss { ... }`: the executor becomes a `Boss` if its vanilla
    /// type matches and it is not one yet (D18).
    Attach {
        class: Ident,
        body: Option<Block>,
        span: Span,
    },
    /// `detach Boss`: the executor stops being a `Boss` (D18).
    Detach {
        class: Ident,
        span: Span,
    },
    /// A vanilla command: the source text from the command name to the end
    /// of the line, with its `${...}` splices parsed (syntax 6.1).
    Command(CommandText, Span),
    /// Unchecked lines between backticks, handed to the game unread
    /// (syntax 6.2).
    Unchecked(Vec<String>, Span),
}

/// One arm of a `match`: its patterns, any of which selects the body.
#[derive(Clone, Debug, PartialEq)]
pub struct Arm {
    pub patterns: Vec<Pattern>,
    pub body: Block,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Pattern {
    /// `_`: everything the other arms leave.
    Wildcard(Span),
    /// `Idle`, or `Phase.Idle`.
    Variant {
        enum_name: Option<Ident>,
        name: Ident,
    },
    /// `5`, `-1`
    Int(i64, Span),
    /// `0..10`: half-open, as `for i in 0..10` is.
    Range(i64, i64, Span),
}

impl Pattern {
    pub fn span(&self) -> Span {
        match self {
            Pattern::Wildcard(span) | Pattern::Int(_, span) | Pattern::Range(_, _, span) => *span,
            Pattern::Variant { enum_name, name } => match enum_name {
                Some(prefix) => prefix.span.merge(name.span),
                None => name.span,
            },
        }
    }
}

impl Stmt {
    /// Whether the statement is an `await`, or contains one at any depth.
    pub fn awaits(&self) -> bool {
        match self {
            Stmt::AwaitTime(..) | Stmt::AwaitUntil(_) | Stmt::AwaitCall(_) => true,
            Stmt::If {
                then, otherwise, ..
            }
            | Stmt::IfLet {
                then, otherwise, ..
            }
            | Stmt::ConstIf {
                then, otherwise, ..
            } => then.awaits() || otherwise.as_ref().is_some_and(Block::awaits),
            Stmt::Match { arms, .. } => arms.iter().any(|arm| arm.body.awaits()),
            Stmt::ForQuery { body, .. }
            | Stmt::ForRange { body, .. }
            | Stmt::ConstFor { body, .. }
            | Stmt::While { body, .. }
            | Stmt::AtThis(body)
            | Stmt::Positioned(_, body)
            | Stmt::In(_, body)
            | Stmt::Anchored(_, body) => body.awaits(),
            Stmt::Summon { body, .. } | Stmt::Attach { body, .. } => {
                body.as_ref().is_some_and(Block::awaits)
            }
            _ => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Coord {
    Absolute(f64),
    Relative(f64),
    Local(f64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    Eyes,
    Feet,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssignOp {
    Set,
    Add,
    Sub,
    Mul,
    Div,
    Rem,
}

impl AssignOp {
    /// The operator of a compound assignment: `x op= v` is `x = x op v`.
    /// `None` for `=`.
    pub fn operator(self) -> Option<BinaryOp> {
        Some(match self {
            AssignOp::Set => return None,
            AssignOp::Add => BinaryOp::Add,
            AssignOp::Sub => BinaryOp::Sub,
            AssignOp::Mul => BinaryOp::Mul,
            AssignOp::Div => BinaryOp::Div,
            AssignOp::Rem => BinaryOp::Rem,
        })
    }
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
    Index {
        base: Box<Expr>,
        index: Box<Expr>,
        span: Span,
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
    /// `dyn expr`: lowers to a macro function.
    Dyn(Box<Expr>, Span),
    /// `result of <command>` or `success of <command>` (syntax 6).
    CommandResult {
        success: bool,
        command: CommandText,
        span: Span,
    },
    /// `bs.math:sin` or `#bs.math:sin` before `()`: the callee of a call to
    /// an `extern fn` (D47). `id` is without the `#`.
    Extern {
        tag: bool,
        id: String,
        span: Span,
    },
}

/// The text of a vanilla command with its `${...}` splices parsed (syntax
/// 6.1, design 3.11).
#[derive(Clone, Debug, PartialEq)]
pub struct CommandText {
    pub text: String,
    pub splices: Vec<Splice>,
}

/// `${expr}` inside a command: the byte range of the whole `${...}` in the
/// text, and the expression, whose spans point into the source file.
#[derive(Clone, Debug, PartialEq)]
pub struct Splice {
    pub start: usize,
    pub end: usize,
    pub expr: Expr,
    /// `dyn ${expr}`: the value itself goes into the text, through a
    /// macro (syntax 6.1, design 3.6).
    pub dynamic: bool,
}

impl Expr {
    pub fn span(&self) -> Span {
        match self {
            Expr::Int(_, span)
            | Expr::Float(_, span)
            | Expr::Bool(_, span)
            | Expr::Str(_, span)
            | Expr::This(span)
            | Expr::Selector { span, .. }
            | Expr::Index { span, .. }
            | Expr::Call { span, .. }
            | Expr::Unary { span, .. }
            | Expr::Binary { span, .. }
            | Expr::Old(_, span)
            | Expr::Dyn(_, span)
            | Expr::CommandResult { span, .. }
            | Expr::Extern { span, .. } => *span,
            Expr::Name(ident) => ident.span,
            Expr::Field { base, name } => base.span().merge(name.span),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum SelectorArg {
    /// `Boss` or `enraged`: a class or a tag field, resolved by the checker.
    Name(Ident),
    /// `!enraged`
    Not(Ident),
    /// `hp <= 100`, `distance <= 10`
    Compare {
        key: Ident,
        op: BinaryOp,
        value: Box<Expr>,
    },
    /// `5 <= distance <= 10`
    Between {
        low: Box<Expr>,
        low_op: BinaryOp,
        key: Ident,
        high_op: BinaryOp,
        high: Box<Expr>,
    },
    /// `limit = 1`, `sort = nearest`, `nbt = {...}`: passed through to the game.
    Vanilla { key: Ident, value: SelValue },
}

#[derive(Clone, Debug, PartialEq)]
pub enum SelValue {
    Name(Ident),
    Resource(Resource),
    Int(i64),
    Float(f64),
    Str(String),
    Not(Box<SelValue>),
    /// `{...}`, kept as text.
    Nbt(String),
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

impl std::fmt::Display for CommandText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text)
    }
}
