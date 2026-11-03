//! Declarations: classes, fields, methods, free functions, globals and
//! constants, collected before any body is checked so that order does not
//! matter.

use super::{Const, EvalError, eval};
use seam_base::ctx::{At, ClassId, Classes, EnumId, In, Row, This};
use seam_base::diag::Diagnostic;
use seam_base::source::Span;
use seam_base::types::{Location, Multiplicity, Ty};
use seam_syntax::ast::*;
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldInfo {
    pub name: String,
    pub kind: FieldKind,
    pub ty: Ty,
    /// The objective of a `score` field or the tag of a `tag` field: the
    /// `in "..."` binding, or the field's name (D47). Unused for `nbt`.
    pub physical: String,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FnInfo {
    pub name: String,
    /// The index in `Module::items` of the `fn` item, or of the `entity`
    /// item that declares the method.
    pub item: usize,
    pub class: Option<ClassId>,
    pub params: Vec<(String, Ty)>,
    pub ret: Option<Ty>,
    pub row: Row,
    pub is_async: bool,
    /// `poll every <time>`: the period in ticks (spec 3.8, D49).
    pub poll: Option<u64>,
    pub has_ensures: bool,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClassInfo {
    pub name: String,
    /// The index in `Module::items` of the `entity` item; `None` for the
    /// built-in classes.
    pub item: Option<usize>,
    /// The vanilla entity type of this class, when it declares one itself.
    pub vanilla: Option<String>,
    pub fields: Vec<FieldInfo>,
    pub methods: Vec<FnInfo>,
    pub builtin: bool,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub struct VarInfo {
    pub name: String,
    /// The index in `Module::items` of the declaration.
    pub item: usize,
    pub location: Location,
    pub ty: Ty,
    /// The value of a `const` whose initializer folds; `None` for a global.
    pub value: Option<Const>,
    /// The holder and objective of a `score` global bound with `in "..."`
    /// (D47); `None` for `#<name>` in `<ns>.seam`.
    pub physical: Option<(String, String)>,
    pub span: Span,
}

/// An `extern fn`: a function or function tag of another pack, with the
/// row and the cost its author asserts (spec 3.11, D47).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExternInfo {
    /// As a `function` command names it: `#bs.math:sin`, `ns:x`.
    pub id: String,
    /// The index in `Module::items` of the declaration.
    pub item: usize,
    pub row: Row,
    /// `-> int`
    pub ret: Option<Ty>,
    /// `cost <= n`
    pub cost: Option<u32>,
    pub span: Span,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FnRef {
    Free(usize),
    Method(ClassId, usize),
    /// An event handler, `on Player.<event>` (spec, events): a function
    /// the game calls through an advancement reward.
    Handler(usize),
}

/// What an event's filter names, resolved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HandlerTarget {
    None,
    /// `of Zombie` / `by Zombie`
    Class(ClassId),
    /// An item, block or dimension id (`minecraft:stone`), or a `#tag`.
    Resource {
        id: String,
        tag: bool,
    },
    /// The escape hatch: any trigger, with its conditions JSON verbatim.
    Advancement {
        trigger: String,
        conditions: Option<(String, Span)>,
    },
    /// `stat <criterion>`: the scoreboard criterion, as written.
    Criterion(String),
    /// `on trigger <name>[(<param>: int)]`: the objective and the parameter.
    Trigger {
        name: String,
        param: Option<String>,
    },
    /// `on change <field>`: the `score` field watched.
    Change {
        field: String,
    },
}

/// A handler, besides its `FnInfo`: what it listens to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HandlerMeta {
    /// The index in `Module::items` of the `on` item.
    pub item: usize,
    pub class: ClassId,
    /// The event name as written (`kill`, `advancement`, ...).
    pub event: String,
    /// The advancement trigger id; empty for an event the tick scans.
    pub trigger: String,
    pub target: HandlerTarget,
    pub span: Span,
}

impl HandlerMeta {
    /// Whether the tick scans for this event (`death`, `join`, `leave`,
    /// `stat`, `on trigger`; spec 3.12, D40) instead of the game pushing it
    /// through an advancement.
    pub fn scanned(&self) -> bool {
        self.trigger.is_empty()
    }
}

/// What a preset event's filter is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventTakes {
    /// `of <Class>`: the entity the player acted on.
    Of,
    /// `by <Class>`: the entity that acted on the player.
    By,
    /// An item id or `#tag`.
    Item,
    /// A block id or `#tag`.
    Block,
    /// A dimension id.
    Dimension,
    /// A scoreboard criterion.
    Criterion,
    Nothing,
}

/// The preset events of `on Player.<event>` and their advancement
/// triggers: the triggers that fire on an action, fire again after a
/// `revoke`, and whose filter maps onto the trigger's conditions. The last
/// four have no trigger: the tick scans them (spec 3.12).
pub const EVENTS: &[(&str, &str, EventTakes)] = &[
    ("kill", "minecraft:player_killed_entity", EventTakes::Of),
    ("killed", "minecraft:entity_killed_player", EventTakes::By),
    ("hurt", "minecraft:entity_hurt_player", EventTakes::By),
    ("consume", "minecraft:consume_item", EventTakes::Item),
    ("place", "minecraft:placed_block", EventTakes::Block),
    ("use_on", "minecraft:item_used_on_block", EventTakes::Block),
    (
        "inventory",
        "minecraft:inventory_changed",
        EventTakes::Nothing,
    ),
    (
        "dimension",
        "minecraft:changed_dimension",
        EventTakes::Dimension,
    ),
    ("sleep", "minecraft:slept_in_bed", EventTakes::Nothing),
    ("tame", "minecraft:tame_animal", EventTakes::Nothing),
    ("trade", "minecraft:villager_trade", EventTakes::Nothing),
    ("death", "", EventTakes::Nothing),
    ("join", "", EventTakes::Nothing),
    ("leave", "", EventTakes::Nothing),
    ("stat", "", EventTakes::Criterion),
];

/// The criteria the game writes and a command cannot, so that `stat` could
/// never reset them; and the two that nothing counts.
const NOT_A_STAT: &[&str] = &[
    "health", "food", "air", "armor", "xp", "level", "dummy", "trigger",
];

/// A declared `enum`: its variants in declaration order with their values
/// (design 3.4, D27).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnumInfo {
    pub name: String,
    /// The index in `Module::items` of the declaration.
    pub item: usize,
    pub variants: Vec<(String, i32)>,
    pub span: Span,
}

impl EnumInfo {
    pub fn value(&self, variant: &str) -> Option<i32> {
        self.variants
            .iter()
            .find(|(name, _)| name == variant)
            .map(|(_, value)| *value)
    }

    /// The name of the variant with `value`, if any.
    pub fn variant_named(&self, value: i32) -> Option<&str> {
        self.variants
            .iter()
            .find(|(_, v)| *v == value)
            .map(|(name, _)| name.as_str())
    }

    /// The lowest and the highest value: the hull a debug build checks a
    /// field against (design 3.7).
    pub fn hull(&self) -> (i32, i32) {
        let values = self.variants.iter().map(|(_, v)| *v);
        (values.clone().min().unwrap_or(0), values.max().unwrap_or(0))
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Symbols {
    pub classes: Classes,
    /// One entry per class, parallel to `classes`.
    pub info: Vec<ClassInfo>,
    pub functions: Vec<FnInfo>,
    /// Event handlers, as functions (`FnRef::Handler`), with the
    /// declaration the checker and the lowering read them through: a
    /// handler is a function with no parameters, a fixed row and at most a
    /// `cost` clause, so it is checked, lowered and costed as one.
    pub handlers: Vec<FnInfo>,
    pub handler_decls: Vec<FnDecl>,
    pub handler_meta: Vec<HandlerMeta>,
    pub globals: Vec<VarInfo>,
    pub consts: Vec<VarInfo>,
    /// One entry per enum, parallel to the enums of `classes`.
    pub enums: Vec<EnumInfo>,
    pub externs: Vec<ExternInfo>,
}

/// The `execute on` relations, readable as fields of any entity.
pub const RELATIONS: &[(&str, Multiplicity)] = &[
    ("attacker", Multiplicity::Optional),
    ("controller", Multiplicity::Optional),
    ("leasher", Multiplicity::Optional),
    ("origin", Multiplicity::Optional),
    ("owner", Multiplicity::Optional),
    ("passengers", Multiplicity::Many),
    ("target", Multiplicity::Optional),
    ("vehicle", Multiplicity::Optional),
];

/// Names that are functions of the language itself.
pub const BUILTIN_FUNCTIONS: &[&str] = &[
    "abs",
    "avg",
    "ceil",
    "cos",
    "count",
    "exists",
    "float",
    "floor",
    "int",
    "len",
    "max",
    "min",
    "pow",
    "round",
    "sin",
    "sqrt",
    "swap",
    "truncate",
    "wrapping_add",
    "wrapping_mul",
    "wrapping_sub",
];

impl Symbols {
    pub fn entity(&self) -> ClassId {
        ClassId(0)
    }

    pub fn player(&self) -> ClassId {
        ClassId(1)
    }

    pub fn class(&self, id: ClassId) -> &ClassInfo {
        &self.info[id.0]
    }

    pub fn class_named(&self, name: &str) -> Option<ClassId> {
        self.info
            .iter()
            .position(|class| class.name == name)
            .map(ClassId)
    }

    pub fn enum_named(&self, name: &str) -> Option<EnumId> {
        self.enums
            .iter()
            .position(|info| info.name == name)
            .map(EnumId)
    }

    pub fn enum_info(&self, id: EnumId) -> &EnumInfo {
        &self.enums[id.0]
    }

    /// The inclusive interval a checked pattern covers, against the enum
    /// of the value matched or `None` for an `int`; `None` for `_` (and
    /// for a pattern the checker rejected).
    pub fn pattern_interval(
        &self,
        subject: Option<EnumId>,
        pattern: &Pattern,
    ) -> Option<(i32, i32)> {
        match pattern {
            Pattern::Wildcard(_) => None,
            Pattern::Variant { name, .. } => {
                let value = self.enum_info(subject?).value(&name.name)?;
                Some((value, value))
            }
            Pattern::Int(value, _) => {
                let value = i32::try_from(*value).ok()?;
                Some((value, value))
            }
            Pattern::Range(low, high, _) => {
                Some((i32::try_from(*low).ok()?, i32::try_from(high - 1).ok()?))
            }
        }
    }

    /// The enums that have a variant named `variant`, for the help of a
    /// bare variant name written where the enum is not known.
    pub fn enums_with_variant(&self, variant: &str) -> Vec<&EnumInfo> {
        self.enums
            .iter()
            .filter(|info| info.value(variant).is_some())
            .collect()
    }

    pub fn function(&self, reference: FnRef) -> &FnInfo {
        match reference {
            FnRef::Free(index) => &self.functions[index],
            FnRef::Method(class, index) => &self.info[class.0].methods[index],
            FnRef::Handler(index) => &self.handlers[index],
        }
    }

    /// The function whose data pack path is `path`: a free function by its
    /// name, a method as `<class>/<method>` with the class name in lower
    /// case, which is how the lowering names them (design 3.10).
    pub fn function_at_path(&self, path: &str) -> Option<FnRef> {
        if let Some(index) = self.free_fn_named(path) {
            return Some(FnRef::Free(index));
        }
        let (class_part, method_name) = path.split_once('/')?;
        let (class, info) = self
            .info
            .iter()
            .enumerate()
            .find(|(_, info)| !info.builtin && info.name.to_lowercase() == class_part)?;
        let index = info
            .methods
            .iter()
            .position(|method| method.name == method_name)?;
        Some(FnRef::Method(ClassId(class), index))
    }

    /// The data pack paths of every declared function, for suggestions.
    pub fn function_paths(&self) -> Vec<String> {
        let mut paths: Vec<String> = self.functions.iter().map(|f| f.name.clone()).collect();
        for info in self.info.iter().filter(|info| !info.builtin) {
            let class = info.name.to_lowercase();
            paths.extend(info.methods.iter().map(|m| format!("{class}/{}", m.name)));
        }
        paths
    }

    pub fn free_fn_named(&self, name: &str) -> Option<usize> {
        self.functions
            .iter()
            .position(|function| function.name == name)
    }

    /// A method of the class or of one of its parents.
    pub fn method(&self, class: ClassId, name: &str) -> Option<FnRef> {
        let mut current = Some(class);
        while let Some(id) = current {
            if let Some(index) = self.info[id.0].methods.iter().position(|m| m.name == name) {
                return Some(FnRef::Method(id, index));
            }
            current = self.classes.parent(id);
        }
        None
    }

    /// A field of the class or of one of its parents.
    pub fn field(&self, class: ClassId, name: &str) -> Option<&FieldInfo> {
        let mut current = Some(class);
        while let Some(id) = current {
            if let Some(field) = self.info[id.0].fields.iter().find(|f| f.name == name) {
                return Some(field);
            }
            current = self.classes.parent(id);
        }
        None
    }

    /// The vanilla entity type a class is summoned as, from itself or the
    /// nearest parent that declares one.
    pub fn vanilla_type(&self, class: ClassId) -> Option<&str> {
        let mut current = Some(class);
        while let Some(id) = current {
            if let Some(vanilla) = &self.info[id.0].vanilla {
                return Some(vanilla);
            }
            current = self.classes.parent(id);
        }
        None
    }

    pub fn global_named(&self, name: &str) -> Option<&VarInfo> {
        self.globals.iter().find(|var| var.name == name)
    }

    pub fn const_named(&self, name: &str) -> Option<&VarInfo> {
        self.consts.iter().find(|var| var.name == name)
    }

    /// The `extern fn` that declares `id` (`#bs.math:sin`, `ns:x`).
    pub fn extern_named(&self, id: &str) -> Option<usize> {
        self.externs.iter().position(|info| info.id == id)
    }
}

/// Whether the game takes `name` as an objective or an entity tag:
/// letters, digits, `_`, `.`, `+` and `-` (`StringReader`'s unquoted
/// characters).
fn physical_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'+' | b'-'))
}

/// Whether an objective or tag name belongs to the compiler: `<ns>.seam`,
/// `<ns>.id` and every other `<ns>.` name (spec 3.10).
fn compiler_name(name: &str, namespace: &str) -> bool {
    !namespace.is_empty()
        && name
            .strip_prefix(namespace)
            .is_some_and(|rest| rest.starts_with('.'))
}

/// The objective or tag of an `in "..."` on a field, checked; `None` after
/// an error.
fn field_binding(
    field: &FieldDecl,
    namespace: &str,
    errors: &mut Vec<Diagnostic>,
) -> Option<String> {
    let (name, span) = field.binding.as_ref()?;
    let what = match field.kind {
        FieldKind::Tag => "an entity tag",
        _ => "an objective",
    };
    if !physical_name(name) {
        errors.push(error(
            *span,
            format!("`{name}` is not {what} name: letters, digits, `_`, `.`, `+` and `-`"),
            "binding",
        ));
        return None;
    }
    if compiler_name(name, namespace) {
        errors.push(
            error(
                *span,
                format!("`{name}` belongs to the compiler"),
                "binding",
            )
            .with_note(format!(
                "the objectives and tags that start with `{namespace}.` are the compiler's (spec 3.10)"
            )),
        );
        return None;
    }
    Some(name.clone())
}

/// The holder and objective of an `in "..."` on a `score` global, checked:
/// `"<holder> <objective>"`, or `"<objective>"` with the holder `#<name>`.
fn global_binding(
    decl: &GlobalDecl,
    namespace: &str,
    errors: &mut Vec<Diagnostic>,
) -> Option<(String, String)> {
    let (text, span) = decl.binding.as_ref()?;
    let words: Vec<&str> = text.split_whitespace().collect();
    let (holder, objective) = match words.as_slice() {
        [objective] => (format!("#{}", decl.name.name), *objective),
        [holder, objective] => (holder.to_string(), *objective),
        _ => {
            errors.push(
                error(*span, format!("`{text}` is not a score"), "binding")
                    .with_help("write `\"<holder> <objective>\"`, or `\"<objective>\"` for the holder `#<name>`"),
            );
            return None;
        }
    };
    if holder.contains(['"', '\\']) {
        errors.push(
            error(
                *span,
                format!("`{holder}` holds a quote or a backslash"),
                "binding",
            )
            .with_note("the game takes any holder without a space, but the compiler writes it unescaped into the SNBT of a `compute` provider"),
        );
        return None;
    }
    if holder.starts_with('@') || holder == "*" {
        errors.push(
            error(
                *span,
                format!("`{holder}` is not a score holder of one score"),
                "binding",
            )
            .with_note("a global is one score; a selector or `*` names many"),
        );
        return None;
    }
    if !physical_name(objective) {
        errors.push(error(
            *span,
            format!(
                "`{objective}` is not an objective name: letters, digits, `_`, `.`, `+` and `-`"
            ),
            "binding",
        ));
        return None;
    }
    if compiler_name(objective, namespace) {
        errors.push(
            error(
                *span,
                format!("`{objective}` belongs to the compiler"),
                "binding",
            )
            .with_note(format!(
                "the objectives that start with `{namespace}.` are the compiler's (spec 3.10)"
            )),
        );
        return None;
    }
    Some((holder, objective.to_owned()))
}

fn error(span: Span, message: impl Into<String>, label: impl Into<String>) -> Diagnostic {
    Diagnostic::error(message).with_label(span, label)
}

/// `int`, `float`, `bool`, `string`, a class, `Class?` or `Query<Class>`.
pub fn resolve_type(symbols: &Symbols, ty: &TypeExpr) -> Result<Ty, String> {
    let (name, multiplicity) = match ty {
        TypeExpr::Named(name) => match name.name.as_str() {
            "int" => return Ok(Ty::Int),
            "float" => return Ok(Ty::Float),
            "bool" => return Ok(Ty::Bool),
            "string" => return Ok(Ty::Str),
            _ => (name, Multiplicity::One),
        },
        TypeExpr::Optional(name) => (name, Multiplicity::Optional),
        TypeExpr::Query(name) => (name, Multiplicity::Many),
    };
    if let Some(id) = symbols.enum_named(&name.name) {
        return match multiplicity {
            Multiplicity::One => Ok(Ty::Enum(id)),
            _ => Err(format!(
                "`{}` is an enum, a value: it has no `?` or `Query<...>` form",
                name.name
            )),
        };
    }
    match symbols.class_named(&name.name) {
        Some(class) => Ok(Ty::Entity(class, multiplicity)),
        None => Err(format!("unknown type `{}`", name.name)),
    }
}

/// The type of a constant initializer, from literals, other constants and
/// the built-ins that fold.
fn const_type(symbols: &Symbols, expr: &Expr) -> Result<Ty, Span> {
    match expr {
        Expr::Int(_, _) => Ok(Ty::Int),
        Expr::Float(_, _) => Ok(Ty::Float),
        Expr::Bool(_, _) => Ok(Ty::Bool),
        Expr::Str(_, _) => Ok(Ty::Str),
        Expr::Name(name) => symbols
            .const_named(&name.name)
            .map(|c| c.ty.clone())
            .ok_or(name.span),
        // `Phase.Idle`: a variant of a declared enum.
        Expr::Field { base, name } => match &**base {
            Expr::Name(prefix) => match symbols.enum_named(&prefix.name) {
                Some(id) if symbols.enum_info(id).value(&name.name).is_some() => Ok(Ty::Enum(id)),
                _ => Err(name.span),
            },
            other => Err(other.span()),
        },
        Expr::Unary {
            op: UnaryOp::Neg,
            expr: inner,
            span,
        } => match const_type(symbols, inner)? {
            ty if ty.is_numeric() => Ok(ty),
            _ => Err(*span),
        },
        Expr::Unary {
            op: UnaryOp::Not,
            expr: inner,
            span,
        } => match const_type(symbols, inner)? {
            Ty::Bool => Ok(Ty::Bool),
            _ => Err(*span),
        },
        Expr::Binary { op, lhs, rhs, span } => {
            let (left, right) = (const_type(symbols, lhs)?, const_type(symbols, rhs)?);
            if left != right {
                return Err(*span);
            }
            match op {
                BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Rem
                    if left.is_numeric() =>
                {
                    Ok(left)
                }
                BinaryOp::And | BinaryOp::Or if left == Ty::Bool => Ok(Ty::Bool),
                BinaryOp::Eq | BinaryOp::Ne => Ok(Ty::Bool),
                BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge if left.is_numeric() => {
                    Ok(Ty::Bool)
                }
                _ => Err(*span),
            }
        }
        // The built-ins that fold (syntax 7).
        Expr::Call { callee, args, span } => {
            let Expr::Name(function) = &**callee else {
                return Err(callee.span());
            };
            let types = args
                .iter()
                .map(|arg| const_type(symbols, arg))
                .collect::<Result<Vec<_>, _>>()?;
            let floats = !types.is_empty() && types.iter().all(|ty| *ty == Ty::Float);
            match (function.name.as_str(), types.as_slice()) {
                ("float", [Ty::Int]) => Ok(Ty::Float),
                ("int", [Ty::Float | Ty::Enum(_)]) => Ok(Ty::Int),
                ("sqrt" | "sin" | "cos" | "floor" | "ceil" | "round" | "truncate", [Ty::Float])
                | ("pow", [Ty::Float, Ty::Float]) => Ok(Ty::Float),
                ("avg", _) if floats => Ok(Ty::Float),
                ("abs", [ty]) if ty.is_numeric() => Ok(ty.clone()),
                ("min" | "max", [a, b]) if a == b && a.is_numeric() => Ok(a.clone()),
                _ => Err(*span),
            }
        }
        other => Err(other.span()),
    }
}

/// The signature of a function or method.
fn fn_info(
    symbols: &Symbols,
    decl: &FnDecl,
    item: usize,
    class: Option<ClassId>,
    errors: &mut Vec<Diagnostic>,
) -> FnInfo {
    if decl.name.name.chars().any(char::is_uppercase) {
        errors.push(
            error(
                decl.name.span,
                format!("`{}` cannot name a function", decl.name.name),
                "capitals",
            )
            .with_note(
                "the name is the path of a function file, and the game's paths are lower case",
            ),
        );
    }
    let mut params = Vec::new();
    for param in &decl.params {
        let ty = match resolve_type(symbols, &param.ty) {
            Ok(Ty::Entity(..)) => {
                errors.push(
                    error(
                        param.name.span,
                        format!("parameter `{}` cannot be an entity", param.name.name),
                        "entities are contexts, not values",
                    )
                    .with_help("call the function inside `for b in q { ... }` and use `this`"),
                );
                Ty::Int
            }
            Ok(ty) => ty,
            Err(message) => {
                errors.push(error(param.name.span, message, "in this parameter"));
                Ty::Int
            }
        };
        if params.iter().any(|(name, _)| name == &param.name.name) {
            errors.push(error(
                param.name.span,
                format!("parameter `{}` is declared twice", param.name.name),
                "second",
            ));
        }
        params.push((param.name.name.clone(), ty));
    }
    let ret = match &decl.ret {
        None => None,
        Some(ty) => match resolve_type(symbols, ty) {
            Ok(ty @ (Ty::Int | Ty::Bool | Ty::Float | Ty::Str)) => Some(ty),
            Ok(_) => {
                errors.push(
                    error(
                        decl.name.span,
                        "a function returns a value, not an entity",
                        "return type",
                    )
                    .with_note("entities are contexts: bind one with `if let` or `for` instead"),
                );
                Some(Ty::Int)
            }
            Err(message) => {
                errors.push(error(decl.name.span, message, "in the return type"));
                Some(Ty::Int)
            }
        },
    };
    let Row { this, at, dim } = match (class, &decl.row.this) {
        (Some(class), None) => Row {
            this: This::Entity(class),
            ..row_of(symbols, &decl.row, errors)
        },
        (Some(_), Some(name)) => {
            errors.push(error(
                name.span,
                "a method cannot declare `as`; its executor is its class",
                "remove this",
            ));
            Row {
                this: This::Entity(class.unwrap_or(symbols.entity())),
                ..row_of(
                    symbols,
                    &RowSyntax {
                        this: None,
                        ..decl.row.clone()
                    },
                    errors,
                )
            }
        }
        (None, _) => row_of(symbols, &decl.row, errors),
    };
    // An entity coroutine may declare `at this` (#80): every resume has the
    // executor's own position, and the start is given it by its caller's
    // lowering. A bare `at`, an `in`, or `at this` on a global coroutine
    // name a position no resume can restore.
    if decl.is_async && (at == At::Some || dim != In::Any) {
        errors.push(
            error(
                decl.name.span,
                "an async function cannot require a bare `at` or `in`",
                "async",
            )
            .with_note("after an `await` only the executor's own position is left; see spec 3.8")
            .with_help("an entity coroutine may declare `at this`"),
        );
    }
    if decl.is_async && at == At::This && this == This::None {
        errors.push(
            error(
                decl.name.span,
                "only an entity coroutine can declare `at this`",
                "async",
            )
            .with_note("a global coroutine resumes from `schedule`, which has no position"),
        );
    }
    if let Some((ticks, span)) = decl.poll {
        poll_errors(decl, this, ticks, span, errors);
    }
    if decl.is_async && !decl.ensures.is_empty() {
        errors.push(
            error(
                decl.name.span,
                "an async function cannot have `ensures`",
                "async",
            )
            .with_note("a postcondition has no meaning across an `await`"),
        );
    }
    FnInfo {
        name: decl.name.name.clone(),
        item,
        class,
        params,
        ret,
        row: Row { this, at, dim },
        is_async: decl.is_async,
        poll: decl.poll.map(|(ticks, _)| ticks),
        has_ensures: !decl.ensures.is_empty(),
        span: decl.span,
    }
}

/// `poll every` (spec 3.8, D49) belongs to an entity coroutine that
/// awaits: its periodic function wakes the instances whose wake passed
/// while their entity was unloaded, and a global coroutine runs without an
/// entity, so its wake is never skipped.
fn poll_errors(decl: &FnDecl, this: This, ticks: u64, span: Span, errors: &mut Vec<Diagnostic>) {
    if !decl.is_async {
        errors.push(
            error(span, "only a coroutine can declare `poll every`", "here")
                .with_help("declare the function `async fn`"),
        );
    } else if this == This::None {
        errors.push(
            error(
                span,
                "only an entity coroutine can declare `poll every`",
                "here",
            )
            .with_note("a global coroutine runs without an entity, so no unloaded chunk can make it miss its wake"),
        );
    } else if !decl.body.awaits() {
        errors.push(
            error(
                span,
                "a coroutine that never awaits has nothing to poll",
                "here",
            )
            .with_note("it finishes in the chain that starts it"),
        );
    }
    if ticks == 0 || ticks > i32::MAX as u64 {
        errors.push(error(
            span,
            "the period of `poll every` is at least `1t` and fits a `schedule` time",
            "period",
        ));
    }
}

/// The row a signature writes out, outside any class: `as Class`, `at`,
/// `in <dimension>`.
fn row_of(symbols: &Symbols, row: &RowSyntax, errors: &mut Vec<Diagnostic>) -> Row {
    let this = match &row.this {
        Some(name) => match symbols.class_named(&name.name) {
            Some(class) => This::Entity(class),
            None => {
                errors.push(error(
                    name.span,
                    format!("unknown class `{}` after `as`", name.name),
                    "unknown",
                ));
                This::None
            }
        },
        None => This::None,
    };
    let at = match row.at {
        None => At::None,
        Some(AtSyntax::Some) => At::Some,
        Some(AtSyntax::This) => At::This,
    };
    let dim = match &row.dim {
        Some(resource) => In::Dim(resource.render()),
        None => In::Any,
    };
    Row { this, at, dim }
}

/// An `extern fn`, checked: another namespace, one declaration per id, an
/// `int` result if any, a cost that fits.
fn extern_info(
    symbols: &Symbols,
    decl: &ExternDecl,
    item: usize,
    namespace: &str,
    errors: &mut Vec<Diagnostic>,
) -> Option<ExternInfo> {
    let id = decl.target();
    let own = decl.id.split_once(':').map(|(ns, _)| ns) == Some(namespace);
    if own {
        errors.push(
            error(
                decl.id_span,
                format!("`{id}` is in this program's namespace"),
                "own namespace",
            )
            .with_note(format!(
                "the compiler owns `data/{namespace}/function/`; a function of this program is declared with `fn`"
            )),
        );
        return None;
    }
    if let Some(other) = symbols.extern_named(&id) {
        errors.push(
            error(
                decl.id_span,
                format!("`{id}` is already declared"),
                "second declaration",
            )
            .with_label(symbols.externs[other].span, "first declaration"),
        );
        return None;
    }
    let ret = match &decl.ret {
        None => None,
        Some(TypeExpr::Named(name)) if name.name == "int" => Some(Ty::Int),
        Some(_) => {
            errors.push(
                error(decl.span, "an `extern fn` returns `int` or nothing", "return type")
                    .with_note("its result is the `return` value of an mcfunction, stored with `execute store result`"),
            );
            None
        }
    };
    let cost = match decl.cost {
        None => None,
        Some((n, span)) => match u32::try_from(n) {
            Ok(n) => Some(n),
            Err(_) => {
                errors.push(error(span, "the cost does not fit in 32 bits", "cost"));
                None
            }
        },
    };
    Some(ExternInfo {
        id,
        item,
        row: row_of(symbols, &decl.row, errors),
        ret,
        cost,
        span: decl.span,
    })
}

/// Collect every declaration of the module. `namespace` is the program's,
/// which an `extern fn` and a physical name must stay out of.
pub fn collect(module: &Module, namespace: &str) -> (Symbols, Vec<Diagnostic>) {
    let mut errors = Vec::new();
    let mut symbols = Symbols::default();

    let entity = symbols.classes.add("Entity", None);
    symbols.info.push(ClassInfo {
        name: "Entity".to_owned(),
        item: None,
        vanilla: None,
        fields: Vec::new(),
        methods: Vec::new(),
        builtin: true,
        span: Span::default(),
    });
    let player = symbols.classes.add("Player", Some(entity));
    symbols.info.push(ClassInfo {
        name: "Player".to_owned(),
        item: None,
        vanilla: Some("minecraft:player".to_owned()),
        fields: Vec::new(),
        methods: Vec::new(),
        builtin: true,
        span: Span::default(),
    });
    debug_assert_eq!(player, symbols.player());

    // Enums first: a field or a constant may be of one.
    for (index, item) in module.items.iter().enumerate() {
        let Item::Enum(decl) = item else { continue };
        if symbols.enum_named(&decl.name.name).is_some() {
            errors.push(error(
                decl.name.span,
                format!("`{}` is already declared", decl.name.name),
                "second declaration",
            ));
            continue;
        }
        let mut variants: Vec<(String, i32)> = Vec::new();
        let mut next: i64 = 0;
        for variant in &decl.variants {
            let value = variant.value.unwrap_or(next);
            next = value + 1;
            let Ok(value) = i32::try_from(value) else {
                errors.push(error(
                    variant.span,
                    format!(
                        "`{}` has a value outside the 32-bit range",
                        variant.name.name
                    ),
                    "value",
                ));
                continue;
            };
            if variants.iter().any(|(name, _)| *name == variant.name.name) {
                errors.push(error(
                    variant.name.span,
                    format!("variant `{}` is declared twice", variant.name.name),
                    "second",
                ));
                continue;
            }
            if let Some((other, _)) = variants.iter().find(|(_, v)| *v == value) {
                errors.push(
                    error(
                        variant.span,
                        format!(
                            "`{}` and `{other}` have the same value, {value}",
                            variant.name.name
                        ),
                        "same value",
                    )
                    .with_help("every variant of an enum has a value of its own"),
                );
                continue;
            }
            variants.push((variant.name.name.clone(), value));
        }
        symbols.classes.add_enum(decl.name.name.clone());
        symbols.enums.push(EnumInfo {
            name: decl.name.name.clone(),
            item: index,
            variants,
            span: decl.span,
        });
    }

    // Classes first, so that parents and fields may refer to later ones.
    let mut declared: Vec<(ClassId, &EntityDecl)> = Vec::new();
    for (index, item) in module.items.iter().enumerate() {
        let Item::Entity(decl) = item else { continue };
        if symbols.class_named(&decl.name.name).is_some()
            || symbols.enum_named(&decl.name.name).is_some()
        {
            errors.push(error(
                decl.name.span,
                format!("`{}` is already declared", decl.name.name),
                "second declaration",
            ));
            continue;
        }
        let id = symbols.classes.add(decl.name.name.clone(), None);
        symbols.info.push(ClassInfo {
            name: decl.name.name.clone(),
            item: Some(index),
            vanilla: None,
            fields: Vec::new(),
            methods: Vec::new(),
            builtin: false,
            span: decl.span,
        });
        declared.push((id, decl));
    }
    for (id, decl) in &declared {
        match &decl.parent {
            None => symbols.classes.set_parent(*id, Some(entity)),
            Some(Parent::Vanilla(resource)) => {
                symbols.classes.set_parent(*id, Some(entity));
                symbols.info[id.0].vanilla = Some(resource.render());
            }
            Some(Parent::Class(name)) => match symbols.class_named(&name.name) {
                Some(parent) if parent != *id => symbols.classes.set_parent(*id, Some(parent)),
                Some(_) => {
                    errors.push(error(
                        name.span,
                        format!("`{}` cannot be its own parent", name.name),
                        "here",
                    ));
                    symbols.classes.set_parent(*id, Some(entity));
                }
                None => {
                    errors.push(
                        error(
                            name.span,
                            format!("unknown parent class `{}`", name.name),
                            "unknown",
                        )
                        .with_help(
                            "a vanilla type is written with its namespace: `minecraft:zombie`",
                        ),
                    );
                    symbols.classes.set_parent(*id, Some(entity));
                }
            },
        }
    }
    for (id, decl) in &declared {
        let mut seen = vec![*id];
        let mut current = symbols.classes.parent(*id);
        while let Some(parent) = current {
            if seen.contains(&parent) {
                errors.push(error(
                    decl.name.span,
                    format!("`{}` inherits from itself", decl.name.name),
                    "cycle",
                ));
                symbols.classes.set_parent(*id, Some(entity));
                break;
            }
            seen.push(parent);
            current = symbols.classes.parent(parent);
        }
    }
    for (id, decl) in &declared {
        let mut fields: Vec<FieldInfo> = Vec::new();
        for field in &decl.fields {
            if fields.iter().any(|f| f.name == field.name.name) {
                errors.push(error(
                    field.name.span,
                    format!("field `{}` is declared twice", field.name.name),
                    "second",
                ));
                continue;
            }
            let ty = match field.kind {
                FieldKind::Tag => Ty::Bool,
                FieldKind::Score => match &field.ty {
                    None => Ty::Int,
                    Some(ty) => match resolve_type(&symbols, ty) {
                        Ok(ty @ (Ty::Int | Ty::Bool | Ty::Enum(_))) => ty,
                        Ok(_) => {
                            errors.push(
                                error(
                                    field.name.span,
                                    "a `score` field holds an `int`, a `bool` or an enum",
                                    "field",
                                )
                                .with_help("use `nbt` for other types"),
                            );
                            Ty::Int
                        }
                        Err(message) => {
                            errors.push(error(field.name.span, message, "field"));
                            Ty::Int
                        }
                    },
                },
                FieldKind::Nbt => match &field.ty {
                    None => {
                        errors.push(error(
                            field.name.span,
                            "an `nbt` field needs a type",
                            "field",
                        ));
                        Ty::Int
                    }
                    Some(ty) => match resolve_type(&symbols, ty) {
                        Ok(ty) if ty.allowed_in(Location::Nbt) => ty,
                        Ok(_) => {
                            errors.push(error(
                                field.name.span,
                                "an `nbt` field holds a value, not an entity",
                                "field",
                            ));
                            Ty::Int
                        }
                        Err(message) => {
                            errors.push(error(field.name.span, message, "field"));
                            Ty::Int
                        }
                    },
                },
            };
            let physical = field_binding(field, namespace, &mut errors)
                .unwrap_or_else(|| field.name.name.clone());
            fields.push(FieldInfo {
                name: field.name.name.clone(),
                kind: field.kind,
                ty,
                physical,
                span: field.span,
            });
        }
        symbols.info[id.0].fields = fields;
    }
    // Along one class chain, a field name is one value in one place: a
    // subclass that redeclares a field keeps its kind, its type and its
    // objective or tag, and two names never share an objective or a tag
    // (D47).
    for (id, _) in &declared {
        let mut seen: Vec<&FieldInfo> = Vec::new();
        let mut current = Some(*id);
        while let Some(class) = current {
            for field in &symbols.info[class.0].fields {
                // `seen` holds the fields of subclasses: `field` is the
                // ancestor's.
                if let Some(redeclared) = seen.iter().find(|f| f.name == field.name) {
                    let what = if redeclared.kind != field.kind {
                        Some("another kind of field")
                    } else if redeclared.ty != field.ty {
                        Some("another type")
                    } else if field.kind != FieldKind::Nbt && redeclared.physical != field.physical
                    {
                        Some("another objective or tag")
                    } else {
                        None
                    };
                    if let Some(what) = what {
                        let message =
                            format!("`{}` redeclares an inherited field with {what}", field.name);
                        if !errors.iter().any(|e| {
                            e.message == message
                                && e.labels.first().map(|l| l.span) == Some(redeclared.span)
                        }) {
                            errors.push(
                                error(redeclared.span, message, "redeclared here")
                                    .with_label(field.span, "inherited field")
                                    .with_note("an instance of the subclass is an instance of its parent: the parent's methods, selectors and handlers read the same field")
                                    .with_help("remove the redeclaration, or give the field another name"),
                            );
                        }
                    }
                    continue;
                }
                if field.kind != FieldKind::Nbt
                    && let Some(other) = seen
                        .iter()
                        .find(|f| f.kind == field.kind && f.physical == field.physical)
                {
                    let (first, second) = if other.span.start < field.span.start {
                        (*other, field)
                    } else {
                        (field, *other)
                    };
                    let message = format!(
                        "`{}` and `{}` both live in `{}`",
                        first.name, second.name, field.physical
                    );
                    if !errors.iter().any(|e| e.message == message) {
                        errors.push(
                            error(second.span, message, "second")
                                .with_label(first.span, "first")
                                .with_note("two fields of one entity in one objective or tag would be one value under two names"),
                        );
                    }
                }
                seen.push(field);
            }
            current = symbols.classes.parent(class);
        }
    }
    for (id, decl) in &declared {
        let mut methods: Vec<FnInfo> = Vec::new();
        for method in &decl.methods {
            if methods.iter().any(|m| m.name == method.name.name) {
                errors.push(error(
                    method.name.span,
                    format!("method `{}` is declared twice", method.name.name),
                    "second",
                ));
                continue;
            }
            let item = symbols.info[id.0]
                .item
                .expect("a declared class has an item");
            methods.push(fn_info(&symbols, method, item, Some(*id), &mut errors));
        }
        symbols.info[id.0].methods = methods;
    }

    let mut pending: Vec<(usize, &ConstDecl)> = Vec::new();
    for (index, item) in module.items.iter().enumerate() {
        match item {
            Item::Fn(decl) => {
                if BUILTIN_FUNCTIONS.contains(&decl.name.name.as_str()) {
                    errors.push(error(
                        decl.name.span,
                        format!("`{}` is a built-in function", decl.name.name),
                        "shadows it",
                    ));
                    continue;
                }
                if symbols.free_fn_named(&decl.name.name).is_some() {
                    errors.push(error(
                        decl.name.span,
                        format!("`{}` is already declared", decl.name.name),
                        "second declaration",
                    ));
                    continue;
                }
                let info = fn_info(&symbols, decl, index, None, &mut errors);
                symbols.functions.push(info);
            }
            Item::Global(decl) => {
                if symbols.global_named(&decl.name.name).is_some()
                    || symbols.const_named(&decl.name.name).is_some()
                {
                    errors.push(error(
                        decl.name.span,
                        format!("`{}` is already declared", decl.name.name),
                        "second declaration",
                    ));
                    continue;
                }
                let ty = match (decl.location, &decl.ty) {
                    (Location::Score, None) => Ty::Int,
                    (Location::Score, Some(ty)) => match resolve_type(&symbols, ty) {
                        Ok(ty @ (Ty::Int | Ty::Bool | Ty::Enum(_))) => ty,
                        Ok(_) => {
                            errors.push(
                                error(
                                    decl.name.span,
                                    "a `score` holds an `int`, a `bool` or an enum",
                                    "variable",
                                )
                                .with_help("use `nbt` for other types"),
                            );
                            Ty::Int
                        }
                        Err(message) => {
                            errors.push(error(decl.name.span, message, "variable"));
                            Ty::Int
                        }
                    },
                    (_, None) => {
                        errors.push(error(
                            decl.name.span,
                            "an `nbt` variable needs a type",
                            "variable",
                        ));
                        Ty::Int
                    }
                    (_, Some(ty)) => match resolve_type(&symbols, ty) {
                        Ok(ty) if ty.allowed_in(Location::Nbt) => ty,
                        Ok(ty) => {
                            errors.push(error(
                                decl.name.span,
                                format!("`{}` cannot be stored", ty.render(&symbols.classes)),
                                "variable",
                            ));
                            Ty::Int
                        }
                        Err(message) => {
                            errors.push(error(decl.name.span, message, "variable"));
                            Ty::Int
                        }
                    },
                };
                let physical = global_binding(decl, namespace, &mut errors);
                if let Some(bound) = &physical
                    && let Some(other) = symbols
                        .globals
                        .iter()
                        .find(|g| g.physical.as_ref() == Some(bound))
                {
                    errors.push(
                        error(
                            decl.span,
                            format!(
                                "`{}` and `{}` both live in `{} {}`",
                                other.name, decl.name.name, bound.0, bound.1
                            ),
                            "second",
                        )
                        .with_label(other.span, "first"),
                    );
                }
                symbols.globals.push(VarInfo {
                    name: decl.name.name.clone(),
                    item: index,
                    location: decl.location,
                    ty,
                    value: None,
                    physical,
                    span: decl.span,
                });
            }
            Item::Const(decl) => {
                if symbols.global_named(&decl.name.name).is_some()
                    || symbols.const_named(&decl.name.name).is_some()
                {
                    errors.push(error(
                        decl.name.span,
                        format!("`{}` is already declared", decl.name.name),
                        "second declaration",
                    ));
                    continue;
                }
                // Typed and folded by `global_consts`, once every constant
                // is declared.
                pending.push((symbols.consts.len(), decl));
                symbols.consts.push(VarInfo {
                    name: decl.name.name.clone(),
                    item: index,
                    location: Location::Const,
                    ty: Ty::Int,
                    value: None,
                    physical: None,
                    span: decl.span,
                });
            }
            Item::Extern(decl) => {
                if let Some(info) = extern_info(&symbols, decl, index, namespace, &mut errors) {
                    symbols.externs.push(info);
                }
            }
            _ => {}
        }
    }
    global_consts(&mut symbols, &pending, &mut errors);
    field_const_clashes(&symbols, &mut errors);
    handlers(module, &mut symbols, &mut errors);
    (symbols, errors)
}

/// Types and folds the global constants (spec 3.4) in any order, across
/// files: each once every constant it reads is done. A constant left when
/// no more can be done reads itself through a cycle.
fn global_consts(
    symbols: &mut Symbols,
    pending: &[(usize, &ConstDecl)],
    errors: &mut Vec<Diagnostic>,
) {
    let mut done = vec![false; pending.len()];
    // The constants not done yet that `decl` reads.
    let waits_on = |done: &[bool], decl: &ConstDecl| -> Vec<String> {
        let mut idents = Vec::new();
        seam_syntax::names::idents_in_expr(&decl.init, &mut idents);
        let mut names: Vec<String> = Vec::new();
        for ident in idents {
            let open = pending
                .iter()
                .zip(done)
                .any(|((_, other), done)| !done && other.name.name == ident.name);
            if open && !names.contains(&ident.name) {
                names.push(ident.name);
            }
        }
        names
    };
    loop {
        let mut progress = false;
        for (n, (slot, decl)) in pending.iter().enumerate() {
            if done[n] || !waits_on(&done, decl).is_empty() {
                continue;
            }
            done[n] = true;
            progress = true;
            let (ty, value) = global_const(symbols, decl, errors);
            symbols.consts[*slot].ty = ty;
            symbols.consts[*slot].value = value;
        }
        if !progress {
            break;
        }
    }
    for (n, (_, decl)) in pending.iter().enumerate() {
        if done[n] {
            continue;
        }
        let through: Vec<String> = waits_on(&done, decl)
            .iter()
            .map(|name| format!("`{name}`"))
            .collect();
        errors.push(
            error(
                decl.name.span,
                format!("the value of `{}` depends on itself", decl.name.name),
                "in a cycle",
            )
            .with_note(format!(
                "it reads {}, which is not done before it",
                through.join(", ")
            )),
        );
    }
}

/// A field of a class and a global constant may not share a name (D48): a
/// bare name would read the field in one position and the constant in
/// another. The later declaration is the error.
fn field_const_clashes(symbols: &Symbols, errors: &mut Vec<Diagnostic>) {
    for constant in &symbols.consts {
        for class in &symbols.info {
            for field in class.fields.iter().filter(|f| f.name == constant.name) {
                let (second, first, what) = if field.span.start > constant.span.start {
                    (field.span, constant.span, "a field")
                } else {
                    (constant.span, field.span, "a global `const`")
                };
                errors.push(
                    error(
                        second,
                        format!(
                            "`{}` is both a global `const` and a field of `{}`",
                            constant.name, class.name
                        ),
                        format!("declared again here, as {what}"),
                    )
                    .with_label(first, "first declared here")
                    .with_help("rename one of them"),
                );
            }
        }
    }
}

/// The type and the value of a global constant whose constants are done.
fn global_const(
    symbols: &Symbols,
    decl: &ConstDecl,
    errors: &mut Vec<Diagnostic>,
) -> (Ty, Option<Const>) {
    let inferred = match const_type(symbols, &decl.init) {
        Ok(ty) => ty,
        Err(span) => {
            errors.push(
                error(span, "a `const` needs a constant initializer", "not constant").with_help(
                    "literals, other constants, arithmetic and the numeric built-ins on them are constant",
                ),
            );
            return (Ty::Int, None);
        }
    };
    let ty = match &decl.ty {
        None => inferred,
        Some(ty) => match resolve_type(symbols, ty) {
            Ok(declared) if declared == inferred => declared,
            Ok(declared) => {
                errors.push(error(
                    decl.init.span(),
                    format!(
                        "`{}` is declared `{}`, but the initializer is `{}`",
                        decl.name.name,
                        declared.render(&symbols.classes),
                        inferred.render(&symbols.classes)
                    ),
                    "initializer",
                ));
                declared
            }
            Err(message) => {
                errors.push(error(decl.name.span, message, "constant"));
                inferred
            }
        },
    };
    let mut builtins: HashMap<Span, &'static str> = HashMap::new();
    builtin_calls(&decl.init, &mut builtins);
    let value = match eval(
        &decl.init,
        &|name| symbols.const_named(name).and_then(|c| c.value.clone()),
        &|prefix, variant| {
            let id = symbols.enum_named(prefix)?;
            symbols.enum_info(id).value(variant).map(Const::Int)
        },
        &|span| builtins.get(&span).copied(),
    ) {
        Ok(value) => Some(value),
        Err(EvalError::Invalid(span, message)) => {
            errors.push(error(span, message, "here"));
            None
        }
        Err(EvalError::Unknown) => None,
    };
    (ty, value)
}

/// The calls to built-ins in a constant initializer, by span: at the top
/// level nothing shadows a built-in's name.
fn builtin_calls(expr: &Expr, out: &mut HashMap<Span, &'static str>) {
    match expr {
        Expr::Call { callee, args, span } => {
            if let Expr::Name(name) = &**callee
                && let Some(builtin) = BUILTIN_FUNCTIONS.iter().find(|b| **b == name.name)
            {
                out.insert(*span, builtin);
            }
            for arg in args {
                builtin_calls(arg, out);
            }
        }
        Expr::Unary { expr: inner, .. } => builtin_calls(inner, out),
        Expr::Binary { lhs, rhs, .. } => {
            builtin_calls(lhs, out);
            builtin_calls(rhs, out);
        }
        _ => {}
    }
}

/// The `on` items: the class must be a player class, the event a preset or
/// `advancement`, the filter what the event takes. Each becomes a function
/// `on/<event>_<n>` with row `{ this: Class, at: this }` and no parameters.
fn handlers(module: &Module, symbols: &mut Symbols, errors: &mut Vec<Diagnostic>) {
    let mut counts: HashMap<String, usize> = HashMap::new();
    let mut triggers: HashMap<String, Span> = HashMap::new();
    for (index, item) in module.items.iter().enumerate() {
        let Item::Handler(decl) = item else { continue };
        let Some(class) = symbols.class_named(&decl.class.name) else {
            errors.push(error(
                decl.class.span,
                format!("`{}` is not a class", decl.class.name),
                "unknown class",
            ));
            continue;
        };
        let change = matches!(decl.filter, Some(HandlerFilter::Change(_)));
        if !change && !symbols.classes.is_subclass(class, symbols.player()) {
            errors.push(
                error(
                    decl.class.span,
                    format!(
                        "only a player class has events; `{}` is a mob",
                        decl.class.name
                    ),
                    "not a player class",
                )
                .with_note("the game pushes a player's actions through advancement triggers; a mob's state is polled")
                .with_help("watch a `score` field with `on change <field>` in the class, or write the event on the player who acts on it: `on Player.kill of Zombie`"),
            );
            continue;
        }
        let event = decl.event.name.as_str();
        let (trigger, takes) = if event == "advancement"
            || change
            || matches!(decl.filter, Some(HandlerFilter::Trigger { .. }))
        {
            (String::new(), None)
        } else if let Some((_, trigger, takes)) = EVENTS.iter().find(|(name, ..)| *name == event) {
            ((*trigger).to_owned(), Some(*takes))
        } else {
            let names: Vec<String> = EVENTS
                .iter()
                .map(|(name, ..)| format!("`{name}`"))
                .collect();
            errors.push(
                error(
                    decl.event.span,
                    format!("unknown event `{}.{event}`", decl.class.name),
                    "unknown event",
                )
                .with_note(format!("the events are {}", names.join(", ")))
                .with_help(if event == "trigger" {
                    "a `/trigger` objective is `on trigger <name>`, on no class"
                } else {
                    "any other advancement trigger is `on Player.advancement <trigger> `<conditions json>``"
                }),
            );
            continue;
        };
        let target = match (takes, &decl.filter) {
            (
                None,
                Some(HandlerFilter::Advancement {
                    trigger,
                    conditions,
                }),
            ) => HandlerTarget::Advancement {
                trigger: trigger.render(),
                conditions: conditions.clone(),
            },
            (None, Some(HandlerFilter::Trigger { name, param })) => {
                if let Some(first) = triggers.insert(name.name.clone(), name.span) {
                    errors.push(
                        error(
                            name.span,
                            format!("`on trigger {}` is declared twice", name.name),
                            "second",
                        )
                        .with_label(first, "first")
                        .with_note(
                            "the trigger's value is read once; the handler calls what it needs",
                        ),
                    );
                    continue;
                }
                HandlerTarget::Trigger {
                    name: name.name.clone(),
                    param: param.as_ref().map(|param| param.name.name.clone()),
                }
            }
            (None, Some(HandlerFilter::Change(field))) => {
                let problem = match symbols.field(class, &field.name) {
                    Some(info) if info.kind == FieldKind::Score => None,
                    Some(info) if info.kind == FieldKind::Tag => Some(format!(
                        "`{}` is a tag; `on change` watches a `score` field",
                        field.name
                    )),
                    Some(_) => Some(format!(
                        "`{}` is an `nbt` field, which has no shadow score; `on change` watches a `score` field",
                        field.name
                    )),
                    None => Some(format!(
                        "`{}` has no field `{}`",
                        decl.class.name, field.name
                    )),
                };
                if let Some(problem) = problem {
                    errors.push(error(field.span, problem, "watched here"));
                    continue;
                }
                HandlerTarget::Change {
                    field: field.name.clone(),
                }
            }
            (None, _) => unreachable!("the parser gives these events their filters"),
            (Some(EventTakes::Criterion), Some(HandlerFilter::Criterion(criterion, span))) => {
                let problem = if NOT_A_STAT.contains(&criterion.as_str()) {
                    Some(format!(
                        "`{criterion}` is not a counter that `stat` can read and reset"
                    ))
                } else {
                    seam_mc::parse::criterion_problem(criterion)
                };
                if let Some(problem) = problem {
                    errors.push(error(*span, problem, "criterion"));
                    continue;
                }
                HandlerTarget::Criterion(criterion.clone())
            }
            (Some(EventTakes::Of), Some(HandlerFilter::Of(other)))
            | (Some(EventTakes::By), Some(HandlerFilter::By(other))) => {
                match symbols.class_named(&other.name) {
                    Some(id) => HandlerTarget::Class(id),
                    None => {
                        errors.push(error(
                            other.span,
                            format!("`{}` is not a class", other.name),
                            "unknown class",
                        ));
                        continue;
                    }
                }
            }
            (
                Some(EventTakes::Item | EventTakes::Block),
                Some(HandlerFilter::Resource(resource)),
            ) => HandlerTarget::Resource {
                id: resource.render(),
                tag: false,
            },
            (Some(EventTakes::Item | EventTakes::Block), Some(HandlerFilter::Tag(resource))) => {
                HandlerTarget::Resource {
                    id: resource.render(),
                    tag: true,
                }
            }
            (Some(EventTakes::Dimension), Some(HandlerFilter::Resource(resource))) => {
                HandlerTarget::Resource {
                    id: resource.render(),
                    tag: false,
                }
            }
            (Some(EventTakes::Nothing), None) => HandlerTarget::None,
            (Some(takes), filter) => {
                let wanted = match takes {
                    EventTakes::Of => format!(
                        "`of <Class>`, the class of what the player killed: `on {}.{event} of Zombie`",
                        decl.class.name
                    ),
                    EventTakes::By => format!(
                        "`by <Class>`, the class of what acted on the player: `on {}.{event} by Zombie`",
                        decl.class.name
                    ),
                    EventTakes::Item => "an item id or `#tag`: `minecraft:golden_apple`".to_owned(),
                    EventTakes::Block => "a block id or `#tag`: `#minecraft:logs`".to_owned(),
                    EventTakes::Dimension => "a dimension id: `minecraft:the_nether`".to_owned(),
                    EventTakes::Criterion => {
                        "a scoreboard criterion: `minecraft.custom:minecraft.jump`".to_owned()
                    }
                    EventTakes::Nothing => "no filter".to_owned(),
                };
                let span = match filter {
                    Some(HandlerFilter::Of(ident) | HandlerFilter::By(ident)) => ident.span,
                    Some(HandlerFilter::Resource(resource) | HandlerFilter::Tag(resource)) => {
                        resource.span
                    }
                    Some(HandlerFilter::Advancement { trigger, .. }) => trigger.span,
                    Some(HandlerFilter::Criterion(_, span)) => *span,
                    Some(HandlerFilter::Trigger { name, .. }) => name.span,
                    Some(HandlerFilter::Change(field)) => field.span,
                    None => decl.event.span,
                };
                errors.push(error(span, format!("`{event}` takes {wanted}"), "filter"));
                continue;
            }
        };
        let name = if let HandlerTarget::Trigger { name, .. } = &target {
            format!("on/trigger_{name}")
        } else if let HandlerTarget::Change { field } = &target {
            // A method's path, with no capitals: a field may have them.
            let base = format!(
                "{}/change_{}",
                decl.class.name.to_lowercase(),
                field.to_lowercase()
            );
            let n = counts.entry(base.clone()).or_insert(0);
            let name = format!("{base}_{n}");
            *n += 1;
            name
        } else {
            let n = counts.entry(event.to_owned()).or_insert(0);
            let name = format!("on/{event}_{n}");
            *n += 1;
            name
        };
        let mut params = Vec::new();
        if let Some(HandlerFilter::Trigger {
            param: Some(param), ..
        }) = &decl.filter
        {
            if !matches!(&param.ty, TypeExpr::Named(ty) if ty.name == "int") {
                errors.push(error(
                    param.name.span,
                    "a trigger's value is an `int`",
                    "this parameter",
                ));
                continue;
            }
            params.push(param.clone());
        }
        let synthetic = FnDecl {
            name: Ident {
                name: name.clone(),
                span: decl.event.span,
            },
            is_async: false,
            params,
            ret: None,
            guard: None,
            poll: None,
            row: RowSyntax {
                this: Some(decl.class.clone()),
                at: Some(AtSyntax::This),
                dim: None,
            },
            requires: Vec::new(),
            ensures: Vec::new(),
            assumes: Vec::new(),
            cost: decl.cost,
            body: decl.body.clone(),
            span: decl.span,
        };
        let mut info = fn_info(symbols, &synthetic, index, None, errors);
        info.row = Row {
            this: This::Entity(class),
            at: At::This,
            dim: In::Any,
        };
        let trigger = match &target {
            HandlerTarget::Advancement { trigger, .. } => trigger.clone(),
            _ => trigger,
        };
        symbols.handlers.push(info);
        symbols.handler_decls.push(synthetic);
        symbols.handler_meta.push(HandlerMeta {
            item: index,
            class,
            event: event.to_owned(),
            trigger,
            target,
            span: decl.span,
        });
    }
}
