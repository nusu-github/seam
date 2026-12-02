//! Recursive-descent parser for `docs/language/`.
//!
//! Statements end at line breaks or at `;`. There are no newline tokens: at
//! the points where the grammar allows a statement to end, the parser asks
//! whether the next token starts a new line. Inside `(` and `[` line breaks
//! are ignored. A vanilla command statement (syntax 6.1) is taken from the
//! source text rather than from the tokens, and an unchecked command
//! (syntax 6.2) is a single token.
//!
//! Errors are collected, not fatal: after a bad statement the parser skips
//! to the next line, after a bad item header to the next item.

use crate::ast::*;
use crate::lexer::{self, Token};
use seam_base::diag::Diagnostic;
use seam_base::source::{SourceFile, Span};
use seam_base::types::Location;
use seam_mc::command::is_vanilla_command;

/// Parse one file. Every error found is reported; the module is returned
/// only when there was none.
pub fn parse(file: &SourceFile) -> Result<Module, Vec<Diagnostic>> {
    parse_at(file, 0)
}

/// `parse` for a file whose spans start at `base` in a `SourceMap` (spec
/// 3.10): every span of the result, and of every diagnostic, is offset by
/// `base`, so that one program's files share one address space.
pub fn parse_at(file: &SourceFile, base: u32) -> Result<Module, Vec<Diagnostic>> {
    parse_at_with_classes(file, base, &[])
}

/// `parse_at` with the entity class names declared in the other files of the
/// program, so that a bare `summon <Class>` in one file recognizes a class
/// declared in another.
pub fn parse_at_with_classes(
    file: &SourceFile,
    base: u32,
    extra_classes: &[String],
) -> Result<Module, Vec<Diagnostic>> {
    let mut lexed = lexer::lex(&file.text);
    let shift = |span: Span| {
        Span::new(
            span.start as usize + base as usize,
            span.end as usize + base as usize,
        )
    };
    for (_, span) in &mut lexed.tokens {
        *span = shift(*span);
    }
    for span in &mut lexed.errors {
        *span = shift(*span);
    }
    let mut parser = Parser::new(&file.text, lexed.tokens, base as usize);
    for class in extra_classes {
        if !parser.classes.contains(class) {
            parser.classes.push(class.clone());
        }
    }
    let module = parser.module();
    let commands = parser.command_spans;
    let mut diagnostics: Vec<(u32, Diagnostic)> = lexed
        .errors
        .into_iter()
        .filter(|span| {
            !commands
                .iter()
                .any(|c| c.start <= span.start && span.end <= c.end)
        })
        .map(|span| {
            let mut diagnostic =
                Diagnostic::error("unexpected character").with_label(span, "no token starts here");
            // A `#` comment line of an mcfunction, pasted in (syntax 1, #30).
            let local = span.start as usize - base as usize;
            if file.text[local..].starts_with('#')
                && file.text[..local]
                    .rsplit('\n')
                    .next()
                    .is_some_and(|line| line.trim().is_empty())
            {
                diagnostic = diagnostic
                    .with_note("`#` starts a score holder name, not a comment")
                    .with_help("a comment is `//` to the end of the line");
            }
            (span.start, diagnostic)
        })
        .collect();
    diagnostics.extend(parser.diagnostics);
    if diagnostics.is_empty() {
        Ok(module)
    } else {
        diagnostics.sort_by_key(|(at, _)| *at);
        Err(diagnostics.into_iter().map(|(_, d)| d).collect())
    }
}

/// An error that has already been recorded in `Parser::diagnostics`.
#[derive(Debug)]
struct Failed;

type Parsed<T> = Result<T, Failed>;

const PREC_OR: u8 = 1;
const PREC_AND: u8 = 2;
const PREC_CMP: u8 = 3;
const PREC_ADD: u8 = 4;
const PREC_MUL: u8 = 5;

fn binary_op(token: &Token) -> Option<(BinaryOp, u8)> {
    Some(match token {
        Token::OrOr => (BinaryOp::Or, PREC_OR),
        Token::AndAnd => (BinaryOp::And, PREC_AND),
        Token::EqEq => (BinaryOp::Eq, PREC_CMP),
        Token::Ne => (BinaryOp::Ne, PREC_CMP),
        Token::Lt => (BinaryOp::Lt, PREC_CMP),
        Token::Le => (BinaryOp::Le, PREC_CMP),
        Token::Gt => (BinaryOp::Gt, PREC_CMP),
        Token::Ge => (BinaryOp::Ge, PREC_CMP),
        Token::Plus => (BinaryOp::Add, PREC_ADD),
        Token::Minus => (BinaryOp::Sub, PREC_ADD),
        Token::Star => (BinaryOp::Mul, PREC_MUL),
        Token::Slash => (BinaryOp::Div, PREC_MUL),
        Token::Percent => (BinaryOp::Rem, PREC_MUL),
        _ => return None,
    })
}

fn comparison(token: &Token) -> Option<BinaryOp> {
    match binary_op(token) {
        Some((op, PREC_CMP)) => Some(op),
        _ => None,
    }
}

fn assign_op(token: &Token) -> Option<AssignOp> {
    Some(match token {
        Token::Assign => AssignOp::Set,
        Token::PlusAssign => AssignOp::Add,
        Token::MinusAssign => AssignOp::Sub,
        Token::StarAssign => AssignOp::Mul,
        Token::SlashAssign => AssignOp::Div,
        Token::PercentAssign => AssignOp::Rem,
        _ => return None,
    })
}

fn is_place(expr: &Expr) -> bool {
    match expr {
        Expr::Name(_) => true,
        Expr::Field { base, .. } => matches!(**base, Expr::This(_) | Expr::Name(_)),
        _ => false,
    }
}

/// Where a vanilla command that starts at `start` ends: at the line break,
/// at a `;` or an unmatched `}` outside quotes and outside any `{ }` or
/// `[ ]` (so that SNBT arrays such as `[I; 1, 2]` survive), or at a ` //`
/// that follows whitespace at that same depth, which starts a comment
/// (#84): the `//` of a URL inside quoted text or a JSON component is
/// never preceded by whitespace outside quotes.
fn command_end(text: &str, start: usize) -> usize {
    let bytes = text.as_bytes();
    let mut i = start;
    let mut braces: i32 = 0;
    let mut brackets: i32 = 0;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\n' {
            return i;
        }
        if let Some(open) = quote {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == open {
                quote = None;
            }
        } else {
            match b {
                b'"' | b'\'' => quote = Some(b),
                b'{' => braces += 1,
                b'[' => brackets += 1,
                b']' => brackets -= 1,
                b'}' if braces == 0 && brackets == 0 => return i,
                b'}' => braces -= 1,
                b';' if braces == 0 && brackets == 0 => return i,
                b'/' if braces == 0
                    && brackets == 0
                    && i > start
                    && bytes[i - 1].is_ascii_whitespace()
                    && bytes.get(i + 1) == Some(&b'/') =>
                {
                    return i;
                }
                _ => {}
            }
        }
        i += 1;
    }
    bytes.len()
}

/// The end (exclusive) of the `{ ... }` that starts at `start`, honouring
/// quotes, or `None` when it is not closed.
fn balanced_end(text: &str, start: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut i = start;
    let mut depth: i32 = 0;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        match quote {
            Some(q) => {
                if b == b'\\' {
                    i += 2;
                    continue;
                }
                if b == q {
                    quote = None;
                }
            }
            None => match b {
                b'"' | b'\'' => quote = Some(b),
                b'{' | b'[' => depth += 1,
                b'}' | b']' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(i + 1);
                    }
                }
                _ => {}
            },
        }
        i += 1;
    }
    None
}

/// The lines of an unchecked block, without their common indentation and
/// without blank lines.
fn unchecked_lines(text: &str) -> Vec<String> {
    let lines: Vec<&str> = text.lines().map(|l| l.trim_end()).collect();
    let indent = lines
        .iter()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.len() - l.trim_start().len())
        .min()
        .unwrap_or(0);
    lines
        .iter()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l[indent.min(l.len() - l.trim_start().len())..].to_owned())
        .collect()
}

fn spelling(token: &Token) -> &'static str {
    match token {
        Token::Namespace => "namespace",
        Token::Import => "import",
        Token::Hash => "#",
        Token::Entity => "entity",
        Token::Fn => "fn",
        Token::Extern => "extern",
        Token::Async => "async",
        Token::Tick => "tick",
        Token::Load => "load",
        Token::Score => "score",
        Token::Nbt => "nbt",
        Token::Tag => "tag",
        Token::Const => "const",
        Token::Let => "let",
        Token::Dyn => "dyn",
        Token::This => "this",
        Token::As => "as",
        Token::At => "at",
        Token::In => "in",
        Token::Positioned => "positioned",
        Token::Summon => "summon",
        Token::Anchored => "anchored",
        Token::When => "when",
        Token::Requires => "requires",
        Token::Ensures => "ensures",
        Token::Invariant => "invariant",
        Token::Assume => "assume",
        Token::Cost => "cost",
        Token::Old => "old",
        Token::If => "if",
        Token::Else => "else",
        Token::For => "for",
        Token::While => "while",
        Token::Return => "return",
        Token::Await => "await",
        Token::Until => "until",
        Token::Start => "start",
        Token::Cancel => "cancel",
        Token::Break => "break",
        Token::Continue => "continue",
        Token::Attach => "attach",
        Token::Detach => "detach",
        Token::Enum => "enum",
        Token::Match => "match",
        Token::FatArrow => "=>",
        Token::True => "true",
        Token::False => "false",
        Token::LParen => "(",
        Token::RParen => ")",
        Token::LBrace => "{",
        Token::RBrace => "}",
        Token::LBracket => "[",
        Token::RBracket => "]",
        Token::Comma => ",",
        Token::Colon => ":",
        Token::Semi => ";",
        Token::Dot => ".",
        Token::DotDot => "..",
        Token::Arrow => "->",
        Token::Question => "?",
        Token::Bang => "!",
        Token::Assign => "=",
        Token::PlusAssign => "+=",
        Token::MinusAssign => "-=",
        Token::StarAssign => "*=",
        Token::SlashAssign => "/=",
        Token::PercentAssign => "%=",
        Token::EqEq => "==",
        Token::Ne => "!=",
        Token::Lt => "<",
        Token::Le => "<=",
        Token::Gt => ">",
        Token::Ge => ">=",
        Token::Plus => "+",
        Token::Minus => "-",
        Token::Star => "*",
        Token::Slash => "/",
        Token::Percent => "%",
        Token::AndAnd => "&&",
        Token::OrOr => "||",
        Token::Ident(_)
        | Token::Int(_)
        | Token::Float(_)
        | Token::Time(_)
        | Token::Str(_)
        | Token::Selector(_)
        | Token::Relative(_)
        | Token::Local(_)
        | Token::Raw(_)
        | Token::RawBlock(_) => "?",
    }
}

/// The vanilla command nearest to `name`, when it is at most two edits
/// away: insertions, deletions, substitutions and adjacent transpositions.
/// The command table is sorted, so a tie goes to the alphabetically first.
fn closest_command(name: &str) -> Option<&'static str> {
    seam_mc::distance::nearest(name, seam_mc::command::commands(), 2)
}

fn describe(token: &Token) -> String {
    match token {
        Token::Ident(name) => format!("`{name}`"),
        Token::Int(value) => format!("`{value}`"),
        Token::Float(value) => format!("`{value}`"),
        Token::Time(ticks) => format!("a time of {ticks} ticks"),
        Token::Str(_) => "a string".to_owned(),
        Token::Selector(var) => format!("`@{var}`"),
        Token::Relative(_) | Token::Local(_) => "a coordinate".to_owned(),
        Token::Raw(_) => "an unchecked command".to_owned(),
        Token::RawBlock(_) => "an unchecked block".to_owned(),
        other => format!("`{}`", spelling(other)),
    }
}

struct Parser<'a> {
    text: &'a str,
    /// Where `text` starts in the program's address space (`parse_at`);
    /// spans are global, indices into `text` are local.
    base: usize,
    tokens: Vec<(Token, Span)>,
    pos: usize,
    /// Depth of `(` and `[` nesting; line breaks are ignored inside.
    depth: u32,
    line_starts: Vec<usize>,
    diagnostics: Vec<(u32, Diagnostic)>,
    /// Source ranges of vanilla commands; lexer errors inside them are not
    /// errors.
    command_spans: Vec<Span>,
    /// The `on change` handlers of the entity just parsed, which follow it
    /// as items.
    hoisted: Vec<Item>,
    /// Names of the entity classes declared in the file, which tell the
    /// `summon` constructor from the vanilla command.
    classes: Vec<String>,
}

impl<'a> Parser<'a> {
    fn new(text: &'a str, tokens: Vec<(Token, Span)>, base: usize) -> Self {
        let mut line_starts = vec![base];
        for (index, byte) in text.bytes().enumerate() {
            if byte == b'\n' {
                line_starts.push(base + index + 1);
            }
        }
        let classes = tokens
            .windows(2)
            .filter_map(|pair| match pair {
                [(Token::Entity, _), (Token::Ident(name), _)] => Some(name.clone()),
                _ => None,
            })
            .collect();
        Self {
            text,
            base,
            tokens,
            pos: 0,
            depth: 0,
            line_starts,
            diagnostics: Vec::new(),
            command_spans: Vec::new(),
            hoisted: Vec::new(),
            classes,
        }
    }

    // Token access.

    fn line_of(&self, offset: usize) -> usize {
        match self.line_starts.binary_search(&offset) {
            Ok(line) => line,
            Err(line) => line - 1,
        }
    }

    fn at_end(&self) -> bool {
        self.pos >= self.tokens.len()
    }

    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos).map(|(token, _)| token)
    }

    fn peek_at(&self, offset: usize) -> Option<&Token> {
        self.tokens.get(self.pos + offset).map(|(token, _)| token)
    }

    /// The span of the next token, or an empty span at the end of the file.
    fn span(&self) -> Span {
        match self.tokens.get(self.pos) {
            Some((_, span)) => *span,
            None => Span::new(self.base + self.text.len(), self.base + self.text.len()),
        }
    }

    fn prev_span(&self) -> Span {
        match self.pos.checked_sub(1).and_then(|i| self.tokens.get(i)) {
            Some((_, span)) => *span,
            None => Span::new(0, 0),
        }
    }

    fn at(&self, token: &Token) -> bool {
        self.peek() == Some(token)
    }

    fn eat(&mut self, token: &Token) -> Option<Span> {
        if self.at(token) {
            let span = self.span();
            self.pos += 1;
            Some(span)
        } else {
            None
        }
    }

    fn advance(&mut self) -> Option<(Token, Span)> {
        let item = self.tokens.get(self.pos).cloned();
        if item.is_some() {
            self.pos += 1;
        }
        item
    }

    /// Whether the token at `index` is the first on its line. The end of the
    /// file counts as a new line.
    fn starts_line(&self, index: usize) -> bool {
        if index == 0 {
            return true;
        }
        match (self.tokens.get(index - 1), self.tokens.get(index)) {
            (Some((_, prev)), Some((_, next))) => {
                let prev_last = (prev.end as usize)
                    .saturating_sub(1)
                    .max(prev.start as usize);
                self.line_of(next.start as usize) > self.line_of(prev_last)
            }
            _ => true,
        }
    }

    /// Whether the next token starts a new line outside any brackets.
    fn at_line_break(&self) -> bool {
        self.depth == 0 && self.starts_line(self.pos)
    }

    /// Whether the token at `index` starts exactly where the previous one ends.
    fn adjacent(&self, index: usize) -> bool {
        match (
            index.checked_sub(1).and_then(|i| self.tokens.get(i)),
            self.tokens.get(index),
        ) {
            (Some((_, prev)), Some((_, next))) => prev.end == next.start,
            _ => false,
        }
    }

    // Errors and recovery.

    fn error(
        &mut self,
        span: Span,
        message: impl Into<String>,
        label: impl Into<String>,
    ) -> Failed {
        self.diagnostics.push((
            span.start,
            Diagnostic::error(message).with_label(span, label),
        ));
        Failed
    }

    fn error_here(&mut self, expected: &str) -> Failed {
        let found = match self.peek() {
            Some(token) => describe(token),
            None => "the end of the file".to_owned(),
        };
        let span = self.span();
        self.error(
            span,
            format!("expected {expected}, found {found}"),
            format!("expected {expected} here"),
        )
    }

    fn expect(&mut self, token: &Token, expected: &str) -> Parsed<Span> {
        match self.eat(token) {
            Some(span) => Ok(span),
            None => Err(self.error_here(expected)),
        }
    }

    fn expect_ident(&mut self, expected: &str) -> Parsed<Ident> {
        match self.peek() {
            Some(Token::Ident(_)) => {
                let Some((Token::Ident(name), span)) = self.advance() else {
                    unreachable!("peeked an identifier")
                };
                Ok(Ident { name, span })
            }
            _ => Err(self.error_here(expected)),
        }
    }

    /// A word of a resource path: an identifier, or a keyword, which a path
    /// may hold (`minecraft:tick`, `ns:load/init`).
    fn path_word(&mut self, expected: &str) -> Parsed<Ident> {
        if let Some(token) = self.peek() {
            let word = spelling(token);
            if !matches!(token, Token::Ident(_))
                && !word.is_empty()
                && word.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
            {
                let Some((_, span)) = self.advance() else {
                    unreachable!("peeked a keyword")
                };
                return Ok(Ident {
                    name: word.to_owned(),
                    span,
                });
            }
        }
        self.expect_ident(expected)
    }

    fn expect_int(&mut self, expected: &str) -> Parsed<(i64, Span)> {
        match self.peek() {
            Some(Token::Int(value)) => {
                let value = *value;
                let span = self.span();
                self.pos += 1;
                Ok((value, span))
            }
            _ => Err(self.error_here(expected)),
        }
    }

    fn at_statement_end(&self) -> bool {
        self.at_end()
            || self.at(&Token::Semi)
            || self.at(&Token::RBrace)
            || self.starts_line(self.pos)
    }

    fn end_statement(&mut self) -> Parsed<()> {
        if self.eat(&Token::Semi).is_some() || self.at_statement_end() {
            return Ok(());
        }
        Err(self.error_here("a line break or `;`"))
    }

    /// After an error inside a block: skip to the next line, `}` or the end,
    /// stepping over whole `{ ... }` groups on the way.
    fn recover_statement(&mut self) {
        self.depth = 0;
        if !self.at_end() && !self.at(&Token::RBrace) {
            self.skip_token_or_group();
        }
        while !self.at_end() && !self.at(&Token::RBrace) && !self.starts_line(self.pos) {
            self.skip_token_or_group();
        }
    }

    /// Skip one token, or a whole `{ ... }` group when the token opens one.
    fn skip_token_or_group(&mut self) {
        if !self.at(&Token::LBrace) {
            self.pos += 1;
            return;
        }
        let mut depth: i32 = 0;
        while !self.at_end() {
            match self.peek() {
                Some(Token::LBrace) => depth += 1,
                Some(Token::RBrace) => {
                    depth -= 1;
                    if depth == 0 {
                        self.pos += 1;
                        return;
                    }
                }
                _ => {}
            }
            self.pos += 1;
        }
    }

    /// After an error in an item header: skip to the next line that starts
    /// an item, outside any braces.
    fn recover_item(&mut self) {
        self.depth = 0;
        let mut braces: i32 = 0;
        if !self.at_end() {
            self.pos += 1;
        }
        while !self.at_end() {
            match self.peek() {
                Some(Token::LBrace) => braces += 1,
                Some(Token::RBrace) => braces -= 1,
                _ => {}
            }
            let item_start = matches!(
                self.peek(),
                Some(
                    Token::Import
                        | Token::Entity
                        | Token::Fn
                        | Token::Async
                        | Token::Score
                        | Token::Nbt
                        | Token::Const
                        | Token::Enum
                        | Token::Tick
                        | Token::Load
                )
            );
            if braces <= 0 && item_start && self.starts_line(self.pos) {
                return;
            }
            self.pos += 1;
        }
    }

    // Items.

    fn module(&mut self) -> Module {
        // `namespace` is required of the root file and optional in an
        // imported one (spec 3.10); the loader enforces which is which.
        let namespace = if matches!(self.peek(), Some(Token::Namespace)) {
            match self.namespace_decl() {
                Ok(namespace) => Some(namespace),
                Err(Failed) => {
                    self.recover_item();
                    None
                }
            }
        } else {
            None
        };
        let mut items = Vec::new();
        // `import "<path>"` lines come first, after `namespace`.
        while matches!(self.peek(), Some(Token::Import)) {
            match self.import_decl() {
                Ok(decl) => items.push(Item::Import(decl)),
                Err(Failed) => self.recover_item(),
            }
        }
        while !self.at_end() {
            if self.eat(&Token::Semi).is_some() {
                continue;
            }
            match self.item() {
                Ok(item) => {
                    items.push(item);
                    items.append(&mut self.hoisted);
                }
                Err(Failed) => self.recover_item(),
            }
        }
        Module { namespace, items }
    }

    fn namespace_decl(&mut self) -> Parsed<Ident> {
        self.expect(&Token::Namespace, "`namespace` at the start of the file")?;
        let name = self.expect_ident("the namespace name")?;
        self.end_statement()?;
        Ok(name)
    }

    /// `on <Class>.<event> [filter] [at this] { clause } block` (spec, events).
    fn handler_decl(&mut self) -> Parsed<HandlerDecl> {
        let start = self.span();
        self.pos += 1; // `on`
        if self.starts_trigger() {
            return self.trigger_handler(start);
        }
        let class =
            self.expect_ident("the class of the handler, `Player` or a class derived from it")?;
        if !(self.at(&Token::Dot) && self.adjacent(self.pos)) {
            return Err(self.error_here("`.` and the event name, as in `on Player.kill`"));
        }
        self.pos += 1;
        let event = self.expect_ident("the event name after `.`")?;
        let filter = match self.peek() {
            Some(Token::Ident(word)) if word == "of" || word == "by" => {
                let by = word == "by";
                self.pos += 1;
                let other = self.expect_ident("the class of the other entity")?;
                Some(if by {
                    HandlerFilter::By(other)
                } else {
                    HandlerFilter::Of(other)
                })
            }
            Some(Token::Ident(word)) if word == "advancement" && event.name == "advancement" => {
                // `on Player.advancement minecraft:using_item `{...}``: the
                // first word was consumed as the event name; the trigger
                // follows directly.
                let _ = word;
                None
            }
            _ => None,
        };
        let filter = if event.name == "advancement" {
            let trigger = self.resource("the advancement trigger, as in `minecraft:using_item`")?;
            let conditions = match self.peek() {
                Some(Token::Raw(text)) => {
                    let text = text.clone();
                    let span = self.span();
                    self.pos += 1;
                    Some((text, span))
                }
                _ => None,
            };
            Some(HandlerFilter::Advancement {
                trigger,
                conditions,
            })
        } else if event.name == "stat" {
            let (criterion, span) = self.criterion()?;
            Some(HandlerFilter::Criterion(criterion, span))
        } else if filter.is_some() {
            filter
        } else {
            match self.peek() {
                Some(Token::Hash) => {
                    let hash = self.span();
                    self.pos += 1;
                    if !self.adjacent(self.pos) {
                        return Err(
                            self.error_here("a tag right after `#`, as in `#minecraft:logs`")
                        );
                    }
                    let mut resource = self.resource("a tag after `#`")?;
                    resource.span = hash.merge(resource.span);
                    Some(HandlerFilter::Tag(resource))
                }
                Some(Token::Ident(_)) if !self.at_block_or_clause() => Some(
                    HandlerFilter::Resource(self.resource("an item, block or dimension")?),
                ),
                _ => None,
            }
        };
        self.handler_rest(start, class, event, filter)
    }

    /// `on trigger <name>[(<param>: int)] ...`, after `on`: a handler of
    /// `Player` whose event is the objective's `/trigger`.
    fn trigger_handler(&mut self, start: Span) -> Parsed<HandlerDecl> {
        let span = self.span();
        self.pos += 1; // `trigger`
        let class = Ident {
            name: "Player".to_owned(),
            span,
        };
        let event = Ident {
            name: "trigger".to_owned(),
            span,
        };
        let name = self.expect_ident("the name of the trigger")?;
        let mut param = None;
        if self.at(&Token::LParen) {
            self.pos += 1;
            self.depth += 1;
            let name = self.expect_ident("the parameter that takes the trigger's value")?;
            self.expect(&Token::Colon, "`:` and `int`")?;
            let ty = self.type_expr()?;
            self.depth -= 1;
            self.expect(&Token::RParen, "`)`: a trigger has one value")?;
            param = Some(Param { name, ty });
        }
        let filter = Some(HandlerFilter::Trigger { name, param });
        self.handler_rest(start, class, event, filter)
    }

    /// `[at this] { clause } block`, the end of every handler.
    fn handler_rest(
        &mut self,
        start: Span,
        class: Ident,
        event: Ident,
        filter: Option<HandlerFilter>,
    ) -> Parsed<HandlerDecl> {
        let mut at_this = false;
        if self.eat(&Token::At).is_some() {
            if self.eat(&Token::This).is_none() {
                return Err(self.error(
                    self.prev_span(),
                    "a handler's row is fixed: write `at this`, or nothing",
                    "bare `at`",
                ));
            }
            at_this = true;
        }
        let mut cost = None;
        loop {
            match self.peek() {
                Some(Token::Cost) => {
                    self.pos += 1;
                    self.expect(&Token::Le, "`<=` after `cost`")?;
                    cost = Some(self.expect_int("the command budget")?);
                }
                Some(Token::Requires | Token::Ensures | Token::Assume) => {
                    return Err(self.error(
                        self.span(),
                        "a handler takes only `cost <= N`; it has no caller to hold a contract to",
                        "clause",
                    ));
                }
                Some(Token::When) => {
                    let span = self.span();
                    self.diagnostics.push((
                        span.start,
                        Diagnostic::error("a handler has no `when` guard")
                            .with_label(span, "guard")
                            .with_help("test the condition with an `if` in the handler's body"),
                    ));
                    return Err(Failed);
                }
                _ => break,
            }
        }
        let body = self.block()?;
        let span = start.merge(body.span);
        Ok(HandlerDecl {
            class,
            event,
            filter,
            at_this,
            cost,
            body,
            span,
        })
    }

    /// `on <Class>.`: the word `on`, a name and an adjacent `.`; or
    /// `on trigger <name>`.
    fn starts_handler(&self) -> bool {
        matches!(self.peek_at(1), Some(Token::Ident(_)))
            && (matches!(self.peek_at(2), Some(Token::Dot))
                || (matches!(self.peek_at(1), Some(Token::Ident(word)) if word == "trigger")
                    && matches!(self.peek_at(2), Some(Token::Ident(_)))))
    }

    /// `every <time> { ... }`, a periodic entry point (spec 3.12).
    fn every(&mut self) -> Parsed<Item> {
        self.pos += 1; // `every`
        let span = self.span();
        let Some(Token::Time(ticks)) = self.peek() else {
            unreachable!("the caller saw a time");
        };
        let ticks = *ticks;
        self.pos += 1;
        Ok(Item::Every(ticks, span, self.block()?))
    }

    /// `sweep every <time> [grace <time>]`, the record sweep (spec 3.3).
    fn sweep(&mut self) -> Parsed<Item> {
        let start = self.span();
        self.pos += 2; // `sweep every`
        let period = self.expect_time("the period of the sweep, as `20t`, `5s` or `1d`")?;
        let grace = match self.peek() {
            Some(Token::Ident(word)) if word == "grace" => {
                self.pos += 1;
                Some(self.expect_time("the grace, as `20t`, `5s` or `1d`")?)
            }
            _ => None,
        };
        let span = start.merge(self.prev_span());
        self.end_statement()?;
        Ok(Item::Sweep(SweepDecl {
            period,
            grace,
            span,
        }))
    }

    /// A time literal and its span.
    fn expect_time(&mut self, expected: &str) -> Parsed<(u64, Span)> {
        match self.peek() {
            Some(Token::Time(ticks)) => {
                let ticks = *ticks;
                let span = self.span();
                self.pos += 1;
                Ok((ticks, span))
            }
            _ => Err(self.error_here(expected)),
        }
    }

    /// `on change <field>`, not a class named `change`.
    fn starts_change(&self) -> bool {
        matches!(self.peek_at(1), Some(Token::Ident(word)) if word == "change")
            && matches!(self.peek_at(2), Some(Token::Ident(_)))
    }

    /// `on change <field> [at this] { clause } block`, in `entity <class>`.
    /// It becomes an item of its own, after the entity's: a handler like the
    /// others, whose class is the one it is written in.
    fn change_handler(&mut self, class: &Ident) -> Parsed<()> {
        let start = self.span();
        self.pos += 2; // `on change`
        let field = self.expect_ident("the `score` field to watch")?;
        let event = Ident {
            name: "change".to_owned(),
            span: field.span,
        };
        let filter = Some(HandlerFilter::Change(field));
        let decl = self.handler_rest(start, class.clone(), event, filter)?;
        self.hoisted.push(Item::Handler(decl));
        Ok(())
    }

    /// After `on`: the word `trigger` and a name, not a class named `trigger`.
    fn starts_trigger(&self) -> bool {
        matches!(self.peek(), Some(Token::Ident(word)) if word == "trigger")
            && matches!(self.peek_at(1), Some(Token::Ident(_)))
    }

    /// A scoreboard criterion, `minecraft.custom:minecraft.jump`: one word
    /// of the source, whatever tokens it lexes to (its parts may be keywords).
    fn criterion(&mut self) -> Parsed<(String, Span)> {
        if self.at_block_or_clause() || self.at_end() {
            return Err(self
                .error_here("the criterion of the stat, as in `minecraft.custom:minecraft.jump`"));
        }
        let start = self.span();
        let mut end = start;
        self.pos += 1;
        while self.adjacent(self.pos) && !self.at_block_or_clause() && !self.at_end() {
            end = self.span();
            self.pos += 1;
        }
        let span = start.merge(end);
        let text = &self.text[span.start as usize - self.base..span.end as usize - self.base];
        Ok((text.to_owned(), span))
    }

    /// Whether the next token opens the handler's body or its clauses, so
    /// that a bare word before it is a filter and not the body.
    fn at_block_or_clause(&self) -> bool {
        matches!(
            self.peek(),
            Some(
                Token::LBrace
                    | Token::At
                    | Token::When
                    | Token::Cost
                    | Token::Requires
                    | Token::Ensures
                    | Token::Assume
            )
        )
    }

    /// A `#` where an item or statement starts: a comment line of an
    /// mcfunction pasted in (syntax 1, #30). `#` is a token only for the
    /// `#tag` of a handler filter; anywhere else it is the character the
    /// lexer used to refuse.
    fn hash_comment(&mut self) -> Failed {
        let span = self.span();
        let diagnostic = Diagnostic::error("unexpected character")
            .with_label(span, "no token starts here")
            .with_note("`#` starts a score holder name, not a comment")
            .with_help("a comment is `//` to the end of the line");
        self.diagnostics.push((span.start, diagnostic));
        self.pos += 1;
        Failed
    }

    fn import_decl(&mut self) -> Parsed<ImportDecl> {
        let start = self.span();
        self.expect(&Token::Import, "`import`")?;
        let path_span = self.span();
        let path = match self.peek() {
            Some(Token::Str(path)) => {
                let path = path.clone();
                self.pos += 1;
                path
            }
            _ => {
                return Err(self.error(
                    path_span,
                    "an `import` names a file in quotes, relative to this file: `import \"lib/zone\"`",
                    "expected a path",
                ));
            }
        };
        if path.trim().is_empty() {
            return Err(self.error(path_span, "an `import` path cannot be empty", "here"));
        }
        self.end_statement()?;
        Ok(ImportDecl {
            path,
            path_span,
            span: start.merge(self.prev_span()),
        })
    }

    fn item(&mut self) -> Parsed<Item> {
        match self.peek() {
            Some(Token::Import) => Err(self.error(
                self.span(),
                "`import` goes at the top of the file, after `namespace` and before any item",
                "here",
            )),
            // `on` is a word, not a keyword (a parameter may be named `on`):
            // a handler is `on <Class>.` at the start of an item.
            Some(Token::Ident(word)) if word == "on" && self.starts_change() => Err(self
                .error_here(
                    "an item: `on change <field>` goes inside the `entity` that has the field",
                )),
            // `every` is a word too: `every <time>` at the start of an item.
            Some(Token::Ident(word))
                if word == "every" && matches!(self.peek_at(1), Some(Token::Time(_))) =>
            {
                self.every()
            }
            // And `sweep`: `sweep every` at the start of an item.
            Some(Token::Ident(word))
                if word == "sweep"
                    && matches!(self.peek_at(1), Some(Token::Ident(next)) if next == "every") =>
            {
                self.sweep()
            }
            Some(Token::Ident(word)) if word == "on" && self.starts_handler() => {
                self.handler_decl().map(Item::Handler)
            }
            Some(Token::Hash) => Err(self.hash_comment()),
            Some(Token::Entity) => self.entity_decl().map(Item::Entity),
            Some(Token::Fn | Token::Async) => self.fn_decl().map(Item::Fn),
            Some(Token::Extern) => self.extern_decl().map(Item::Extern),
            Some(Token::Score) => self.global(Location::Score).map(Item::Global),
            Some(Token::Nbt) => self.global(Location::Nbt).map(Item::Global),
            Some(Token::Const) => self.const_decl().map(Item::Const),
            Some(Token::Enum) => self.enum_decl().map(Item::Enum),
            Some(Token::Tick) => {
                self.pos += 1;
                self.block().map(Item::Tick)
            }
            Some(Token::Load) => {
                self.pos += 1;
                self.block().map(Item::Load)
            }
            _ => {
                // `function hit(...)` at item level: the vanilla word for the
                // language's `fn` (#48).
                let help = match (self.peek(), self.peek_at(1)) {
                    (Some(Token::Ident(word)), next) if word == "function" => {
                        let name = match next {
                            Some(Token::Ident(name)) => name.clone(),
                            _ => "name".to_owned(),
                        };
                        Some(format!(
                            "`fn {name}(...)` declares a function; `function` is the vanilla command that calls one"
                        ))
                    }
                    _ => None,
                };
                let failed = self.error_here(
                    "an item: `entity`, `fn`, `extern fn`, `score`, `nbt`, `const`, `enum`, `tick` or `load`",
                );
                if let Some(help) = help
                    && let Some((_, diagnostic)) = self.diagnostics.last_mut()
                {
                    diagnostic.help = Some(help);
                }
                Err(failed)
            }
        }
    }

    fn entity_decl(&mut self) -> Parsed<EntityDecl> {
        let start = self.expect(&Token::Entity, "`entity`")?;
        let name = self.expect_ident("the entity name")?;
        let parent = if self.eat(&Token::Colon).is_some() {
            Some(self.parent()?)
        } else {
            None
        };
        self.expect(&Token::LBrace, "`{`")?;
        let mut fields = Vec::new();
        let mut invariants = Vec::new();
        let mut methods = Vec::new();
        while !self.at_end() && !self.at(&Token::RBrace) {
            if self.eat(&Token::Semi).is_some() {
                continue;
            }
            if self
                .member(&name, &mut fields, &mut invariants, &mut methods)
                .is_err()
            {
                self.recover_statement();
            }
        }
        let end = self.expect(&Token::RBrace, "`}`")?;
        Ok(EntityDecl {
            name,
            parent,
            fields,
            invariants,
            methods,
            span: start.merge(end),
        })
    }

    fn parent(&mut self) -> Parsed<Parent> {
        let resource = self.resource("the parent class or entity type")?;
        Ok(match resource.namespace {
            Some(_) => Parent::Vanilla(resource),
            None => Parent::Class(Ident {
                name: resource.path,
                span: resource.span,
            }),
        })
    }

    fn member(
        &mut self,
        class: &Ident,
        fields: &mut Vec<FieldDecl>,
        invariants: &mut Vec<Expr>,
        methods: &mut Vec<FnDecl>,
    ) -> Parsed<()> {
        let start = self.span();
        match self.peek() {
            Some(Token::Score) => {
                self.pos += 1;
                let name = self.expect_ident("the field name")?;
                let ty = if self.eat(&Token::Colon).is_some() {
                    Some(self.type_expr()?)
                } else {
                    None
                };
                let binding = self.binding("the objective the field lives in")?;
                let default = self.field_default()?;
                let span = start.merge(self.prev_span());
                self.end_statement()?;
                fields.push(FieldDecl {
                    kind: FieldKind::Score,
                    name,
                    ty,
                    binding,
                    default,
                    span,
                });
            }
            Some(Token::Tag) => {
                self.pos += 1;
                let name = self.expect_ident("the tag name")?;
                let binding = self.binding("the entity tag the field lives in")?;
                let span = start.merge(self.prev_span());
                self.end_statement()?;
                fields.push(FieldDecl {
                    kind: FieldKind::Tag,
                    name,
                    ty: None,
                    binding,
                    default: None,
                    span,
                });
            }
            Some(Token::Nbt) => {
                self.pos += 1;
                let name = self.expect_ident("the field name")?;
                self.expect(&Token::Colon, "`:` and the field's type")?;
                let ty = Some(self.type_expr()?);
                if self.at(&Token::In) {
                    return Err(self.binding_on_nbt());
                }
                let default = self.field_default()?;
                let span = start.merge(self.prev_span());
                self.end_statement()?;
                fields.push(FieldDecl {
                    kind: FieldKind::Nbt,
                    name,
                    ty,
                    binding: None,
                    default,
                    span,
                });
            }
            Some(Token::Invariant) => {
                self.pos += 1;
                let condition = self.expr()?;
                self.end_statement()?;
                invariants.push(condition);
            }
            Some(Token::Fn | Token::Async) => methods.push(self.fn_decl()?),
            Some(Token::Ident(word)) if word == "on" && self.starts_change() => {
                self.change_handler(class)?;
            }
            _ => {
                return Err(self.error_here(
                    "a field (`score`, `tag`, `nbt`), an `invariant`, an `on change` or a method",
                ));
            }
        }
        Ok(())
    }

    /// `= expr` after a field's type.
    fn field_default(&mut self) -> Parsed<Option<Expr>> {
        if self.eat(&Token::Assign).is_none() {
            return Ok(None);
        }
        Ok(Some(self.expr()?))
    }

    /// `in "boss_hp"` after a `score` or `tag` field's name and type, or a
    /// `score` global's: the physical name, checked by the checker (D47).
    fn binding(&mut self, expected: &str) -> Parsed<Option<(String, Span)>> {
        if self.eat(&Token::In).is_none() {
            return Ok(None);
        }
        match self.peek() {
            Some(Token::Str(name)) => {
                let name = name.clone();
                let span = self.span();
                self.pos += 1;
                Ok(Some((name, span)))
            }
            _ => Err(self.error_here(&format!("{expected}, in quotes"))),
        }
    }

    /// `in "..."` after an `nbt` field or global: storage has no name of
    /// its own to bind (D47).
    fn binding_on_nbt(&mut self) -> Failed {
        let span = self.span();
        self.diagnostics.push((
            span.start,
            Diagnostic::error("an `nbt` field or global has no physical name to bind")
                .with_label(span, "`in` here")
                .with_help("`in \"...\"` binds the objective of a `score` or the tag of a `tag`"),
        ));
        Failed
    }

    fn fn_decl(&mut self) -> Parsed<FnDecl> {
        let start = self.span();
        let is_async = self.eat(&Token::Async).is_some();
        self.expect(&Token::Fn, "`fn`")?;
        let name = self.expect_ident("the function name")?;
        self.expect(&Token::LParen, "`(`")?;
        self.depth += 1;
        let mut params = Vec::new();
        while !self.at(&Token::RParen) {
            let param = self.expect_ident("a parameter name")?;
            self.expect(&Token::Colon, "`:` and the parameter's type")?;
            let ty = self.type_expr()?;
            params.push(Param { name: param, ty });
            if self.eat(&Token::Comma).is_none() {
                break;
            }
        }
        self.depth -= 1;
        self.expect(&Token::RParen, "`)`")?;
        let ret = if self.eat(&Token::Arrow).is_some() {
            Some(self.type_expr()?)
        } else {
            None
        };
        let guard = if self.eat(&Token::When).is_some() {
            Some(self.expr()?)
        } else {
            None
        };
        let row = self.row()?;
        let mut poll = None;
        let mut requires = Vec::new();
        let mut ensures = Vec::new();
        let mut assumes = Vec::new();
        let mut cost = None;
        loop {
            match self.peek() {
                Some(Token::Requires) => {
                    self.pos += 1;
                    requires.push(self.expr()?);
                }
                Some(Token::Ensures) => {
                    self.pos += 1;
                    ensures.push(self.expr()?);
                }
                Some(Token::Assume) => {
                    self.pos += 1;
                    assumes.push(self.expr()?);
                }
                Some(Token::Cost) => {
                    self.pos += 1;
                    self.expect(&Token::Le, "`<=` after `cost`")?;
                    cost = Some(self.expect_int("the command budget")?);
                }
                // `poll every <time>`: words, not keywords, among the clauses.
                Some(Token::Ident(first))
                    if first == "poll"
                        && matches!(self.peek_at(1), Some(Token::Ident(second)) if second == "every") =>
                {
                    let span = self.span();
                    self.pos += 2;
                    let time =
                        self.expect_time("the period of the poll, as `20t`, `5s` or `1d`")?;
                    if poll.is_some() {
                        return Err(self.error(
                            span,
                            "`poll every` is written once",
                            "a second one",
                        ));
                    }
                    poll = Some(time);
                }
                _ => break,
            }
        }
        let body = self.block()?;
        let span = start.merge(body.span);
        Ok(FnDecl {
            name,
            is_async,
            params,
            ret,
            guard,
            row,
            poll,
            requires,
            ensures,
            assumes,
            cost,
            body,
            span,
        })
    }

    /// `[as Class] [at [this]] [in <dimension>]`, the row of a signature.
    fn row(&mut self) -> Parsed<RowSyntax> {
        let mut row = RowSyntax::default();
        if self.eat(&Token::As).is_some() {
            row.this = Some(self.expect_ident("a class name after `as`")?);
        }
        if self.eat(&Token::At).is_some() {
            row.at = Some(if self.eat(&Token::This).is_some() {
                AtSyntax::This
            } else {
                AtSyntax::Some
            });
        }
        if self.eat(&Token::In).is_some() {
            row.dim = Some(self.resource("a dimension")?);
        }
        Ok(row)
    }

    /// `extern fn [#]ns:path() [-> int] [row] [cost <= N]` (spec 3.11,
    /// D47): a declaration only, so a body or another clause is an error.
    fn extern_decl(&mut self) -> Parsed<ExternDecl> {
        let start = self.expect(&Token::Extern, "`extern`")?;
        self.expect(&Token::Fn, "`fn` after `extern`")?;
        let tag = self.at(&Token::Hash) && self.adjacent(self.pos + 1);
        if tag {
            self.pos += 1;
        }
        let (id, id_span) = self.extern_id()?;
        self.expect(&Token::LParen, "`(`")?;
        if !self.at(&Token::RParen) {
            let span = self.span();
            self.diagnostics.push((
                span.start,
                Diagnostic::error("an `extern fn` takes no parameters")
                    .with_label(span, "parameter")
                    .with_note("a function of another pack reads no Seam parameter registers")
                    .with_help(
                        "pass values through globals bound with `in \"<holder> <objective>\"`",
                    ),
            ));
            return Err(Failed);
        }
        self.pos += 1;
        let ret = if self.eat(&Token::Arrow).is_some() {
            Some(self.type_expr()?)
        } else {
            None
        };
        let row = self.row()?;
        let mut cost = None;
        if self.eat(&Token::Cost).is_some() {
            self.expect(&Token::Le, "`<=` after `cost`")?;
            cost = Some(self.expect_int("the command budget")?);
        }
        if let Some(
            Token::LBrace
            | Token::When
            | Token::Requires
            | Token::Ensures
            | Token::Assume
            | Token::Cost,
        ) = self.peek()
            && !self.starts_line(self.pos)
        {
            let span = self.span();
            self.diagnostics.push((
                span.start,
                Diagnostic::error(
                    "an `extern fn` has no body and takes only its row and `cost <= N`",
                )
                .with_label(span, "not part of a declaration")
                .with_note("the function is defined by the other pack"),
            ));
            return Err(Failed);
        }
        let span = start.merge(self.prev_span());
        self.end_statement()?;
        Ok(ExternDecl {
            tag,
            id,
            id_span,
            ret,
            row,
            cost,
            span,
        })
    }

    /// The id of an `extern fn` or of a call to one: the adjacent run of
    /// tokens up to `(`, read from the source text, since its parts may be
    /// keywords (`ns:load`) or punctuation (`bs.math`, `my-pack`). The
    /// `#` of a tag is already consumed.
    fn extern_id(&mut self) -> Parsed<(String, Span)> {
        let Some(end) = self.extern_run(self.pos) else {
            return Err(self.error_here("a function of another pack, as in `ns:path` or `#ns:tag`"));
        };
        let span = self.span().merge(self.tokens[end - 1].1);
        self.pos = end;
        let text = &self.text[span.start as usize - self.base..span.end as usize - self.base];
        if !text.contains(':') || !seam_mc::parse::resource_syntax(text) {
            return Err(self.error(
                span,
                format!("`{text}` is not a function id: `namespace:path` in lower case"),
                "here",
            ));
        }
        Ok((text.to_owned(), span))
    }

    /// The end (exclusive) of the run of adjacent id tokens that starts at
    /// `start`, or `None` when it is empty. Only tokens whose text a
    /// resource location can hold join the run.
    fn extern_run(&self, start: usize) -> Option<usize> {
        let mut index = start;
        while let Some((token, span)) = self.tokens.get(index) {
            if index > start && !self.adjacent(index) {
                break;
            }
            if matches!(token, Token::LParen) {
                break;
            }
            let text = &self.text[span.start as usize - self.base..span.end as usize - self.base];
            let id_like = !text.is_empty()
                && text.bytes().all(|b| {
                    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-' | b'/' | b':')
                });
            if !id_like {
                break;
            }
            index += 1;
        }
        (index > start).then_some(index)
    }

    /// Whether a call of an `extern fn` starts here: `ns:path(` or
    /// `#ns:path(`, the id written without spaces and holding a `:`.
    fn starts_extern_call(&self) -> bool {
        let mut start = self.pos;
        if self.at(&Token::Hash) {
            if !self.adjacent(start + 1) {
                return false;
            }
            start += 1;
        }
        let Some(end) = self.extern_run(start) else {
            return false;
        };
        // A namespace holds neither `/` nor `..`: before the `:`, they are
        // the operators of `a/ns:f()` and `0..ns:f()`, and the call starts
        // after them.
        let colon = self.tokens[start..end]
            .iter()
            .position(|(token, _)| matches!(token, Token::Colon));
        let Some(colon) = colon else {
            return false;
        };
        let operator_first = self.tokens[start..start + colon]
            .iter()
            .any(|(token, _)| matches!(token, Token::Slash | Token::DotDot));
        !operator_first
            && matches!(self.tokens.get(end), Some((Token::LParen, _)))
            && !self.starts_line(end)
    }

    /// `#ns:path` or `ns:path` before `(`, as the callee of a call.
    fn extern_callee(&mut self) -> Parsed<Expr> {
        let start = self.span();
        let tag = self.eat(&Token::Hash).is_some();
        let (id, id_span) = self.extern_id()?;
        Ok(Expr::Extern {
            tag,
            id,
            span: start.merge(id_span),
        })
    }

    fn global(&mut self, location: Location) -> Parsed<GlobalDecl> {
        let start = self.span();
        self.pos += 1;
        let name = self.expect_ident("the variable name")?;
        let ty = if self.eat(&Token::Colon).is_some() {
            Some(self.type_expr()?)
        } else {
            None
        };
        let binding = match location {
            Location::Score => self.binding("the holder and objective the global lives in")?,
            Location::Nbt if self.at(&Token::In) => return Err(self.binding_on_nbt()),
            _ => None,
        };
        let init = if self.eat(&Token::Assign).is_some() {
            Some(self.rhs()?)
        } else {
            None
        };
        let span = start.merge(self.prev_span());
        self.end_statement()?;
        Ok(GlobalDecl {
            location,
            name,
            ty,
            binding,
            init,
            span,
        })
    }

    /// `enum Phase { Idle, Charge = 5, Laser, }`
    fn enum_decl(&mut self) -> Parsed<EnumDecl> {
        let start = self.expect(&Token::Enum, "`enum`")?;
        let name = self.expect_ident("the enum's name")?;
        self.expect(&Token::LBrace, "`{`")?;
        let mut variants = Vec::new();
        while !self.at_end() && !self.at(&Token::RBrace) {
            let variant_name = self.expect_ident("a variant name")?;
            let mut span = variant_name.span;
            let value = if self.eat(&Token::Assign).is_some() {
                let negative = self.eat(&Token::Minus).is_some();
                let Some(Token::Int(value)) = self.peek().cloned() else {
                    return Err(self.error_here("the variant's value, an integer"));
                };
                span = span.merge(self.span());
                self.pos += 1;
                Some(if negative { -value } else { value })
            } else {
                None
            };
            variants.push(Variant {
                name: variant_name,
                value,
                span,
            });
            if self.eat(&Token::Comma).is_none() && !self.at(&Token::RBrace) {
                return Err(self.error_here("`,` or `}`"));
            }
        }
        let end = self.expect(&Token::RBrace, "`}`")?;
        if variants.is_empty() {
            return Err(self.error(
                start.merge(end),
                "an `enum` needs at least one variant",
                "empty",
            ));
        }
        Ok(EnumDecl {
            name,
            variants,
            span: start.merge(end),
        })
    }

    fn const_decl(&mut self) -> Parsed<ConstDecl> {
        let start = self.span();
        self.pos += 1;
        let name = self.expect_ident("the constant's name")?;
        let ty = if self.eat(&Token::Colon).is_some() {
            Some(self.type_expr()?)
        } else {
            None
        };
        self.expect(&Token::Assign, "`=`")?;
        let init = self.expr()?;
        let span = start.merge(self.prev_span());
        self.end_statement()?;
        Ok(ConstDecl {
            name,
            ty,
            init,
            span,
        })
    }

    fn type_expr(&mut self) -> Parsed<TypeExpr> {
        let name = self.expect_ident("a type")?;
        if name.name == "Query" && self.at(&Token::Lt) {
            self.pos += 1;
            let inner = self.expect_ident("a class name inside `Query<...>`")?;
            self.expect(&Token::Gt, "`>`")?;
            return Ok(TypeExpr::Query(inner));
        }
        if self.eat(&Token::Question).is_some() {
            return Ok(TypeExpr::Optional(name));
        }
        Ok(TypeExpr::Named(name))
    }

    /// `ident`, or `ident:path/segments` written without spaces.
    fn resource(&mut self, expected: &str) -> Parsed<Resource> {
        let first = self.expect_ident(expected)?;
        if !(self.at(&Token::Colon) && self.adjacent(self.pos)) {
            return Ok(Resource {
                namespace: None,
                path: first.name,
                span: first.span,
            });
        }
        self.pos += 1;
        if !self.adjacent(self.pos) {
            return Err(self.error_here("a path right after `:`"));
        }
        let head = self.path_word("a path after `:`")?;
        let mut path = head.name;
        let mut end = head.span;
        while self.at(&Token::Slash) && self.adjacent(self.pos) {
            self.pos += 1;
            if !self.adjacent(self.pos) {
                return Err(self.error_here("a path segment right after `/`"));
            }
            let segment = self.path_word("a path segment")?;
            path.push('/');
            path.push_str(&segment.name);
            end = segment.span;
        }
        Ok(Resource {
            namespace: Some(first.name),
            path,
            span: first.span.merge(end),
        })
    }

    // Statements.

    fn block(&mut self) -> Parsed<Block> {
        let start = self.expect(&Token::LBrace, "`{`")?;
        let mut stmts = Vec::new();
        while !self.at_end() && !self.at(&Token::RBrace) {
            if self.eat(&Token::Semi).is_some() {
                continue;
            }
            match self.statement() {
                Ok(stmt) => stmts.push(stmt),
                Err(Failed) => self.recover_statement(),
            }
        }
        let end = self.expect(&Token::RBrace, "`}`")?;
        Ok(Block {
            stmts,
            span: start.merge(end),
        })
    }

    fn statement(&mut self) -> Parsed<Stmt> {
        let Some(token) = self.peek().cloned() else {
            return Err(self.error_here("a statement"));
        };
        // `ns:path()`, `#bs.math:sin()`: a call of an `extern fn`, whose
        // first word may be a command's name or a keyword (D47).
        if self.starts_extern_call() {
            return self.expression_statement();
        }
        match token {
            Token::Score => self.local(Location::Score),
            Token::Nbt => self.local(Location::Nbt),
            Token::Const => match self.peek_at(1) {
                Some(Token::If) => self.const_if_statement(),
                Some(Token::For) => self.const_for_statement(),
                _ => self.local(Location::Const),
            },
            Token::Let => {
                self.pos += 1;
                let name = self.expect_ident("a name")?;
                self.expect(&Token::Assign, "`=`")?;
                let init = self.expr()?;
                if matches!(
                    init,
                    Expr::Int(..) | Expr::Float(..) | Expr::Str(..) | Expr::Bool(..)
                ) {
                    let span = init.span();
                    self.diagnostics.push((
                        span.start,
                        Diagnostic::error("`let` names a world-side value, not data")
                            .with_label(span, "a literal")
                            .with_help(format!(
                                "write `score {0} = ...`, `nbt {0} = ...` or `const {0} = ...`; `let` is for queries, relations and `this`",
                                name.name
                            )),
                    ));
                    return Err(Failed);
                }
                self.end_statement()?;
                Ok(Stmt::Let { name, init })
            }
            Token::If => self.if_statement(),
            Token::Match => self.match_statement(),
            Token::For => self.for_statement(),
            Token::While => {
                self.pos += 1;
                let cond = self.expr()?;
                let body = self.block()?;
                Ok(Stmt::While { cond, body })
            }
            Token::At => {
                self.pos += 1;
                if self.eat(&Token::This).is_none() {
                    return Err(
                        self.error_here("`this`: only `at this { ... }` exists in this version")
                    );
                }
                let body = self.block()?;
                Ok(Stmt::AtThis(body))
            }
            Token::Positioned => {
                self.pos += 1;
                let coords = [self.coord()?, self.coord()?, self.coord()?];
                let body = self.block()?;
                Ok(Stmt::Positioned(coords, body))
            }
            Token::In => {
                self.pos += 1;
                let dim = self.resource("a dimension")?;
                let body = self.block()?;
                Ok(Stmt::In(dim, body))
            }
            Token::Return => {
                let span = self.span();
                self.pos += 1;
                // `return result of <command>` and `return success of
                // <command>` (syntax 6, D33): the game's `return run`.
                let value = if self.at_statement_end() {
                    None
                } else {
                    Some(self.rhs()?)
                };
                self.end_statement()?;
                Ok(Stmt::Return(value, span))
            }
            Token::Await => self.await_statement(),
            Token::Start => {
                self.pos += 1;
                let call = self.call_expr("`start`")?;
                self.end_statement()?;
                Ok(Stmt::Start(call))
            }
            // `cancel f` and `cancel b.f`: an owner has at most one
            // instance of a coroutine, so its name is enough (#138).
            Token::Cancel => {
                self.pos += 1;
                let target = self.expr()?;
                if !matches!(
                    target,
                    Expr::Call { .. } | Expr::Name(_) | Expr::Field { .. }
                ) {
                    return Err(self.error(
                        target.span(),
                        "`cancel` needs a coroutine such as `phase2` or `b.phase2`",
                        "not a coroutine",
                    ));
                }
                self.end_statement()?;
                Ok(Stmt::Cancel(target))
            }
            Token::Break => {
                let span = self.span();
                self.pos += 1;
                self.end_statement()?;
                Ok(Stmt::Break(span))
            }
            Token::Continue => {
                let span = self.span();
                self.pos += 1;
                self.end_statement()?;
                Ok(Stmt::Continue(span))
            }
            Token::Attach => {
                let start = self.span();
                self.pos += 1;
                let class = self.expect_ident("an entity class")?;
                let body = if self.at(&Token::LBrace) {
                    Some(self.block()?)
                } else {
                    None
                };
                let span = start.merge(self.prev_span());
                if body.is_none() {
                    self.end_statement()?;
                }
                Ok(Stmt::Attach { class, body, span })
            }
            Token::Detach => {
                let start = self.span();
                self.pos += 1;
                let class = self.expect_ident("an entity class")?;
                let span = start.merge(self.prev_span());
                self.end_statement()?;
                Ok(Stmt::Detach { class, span })
            }
            Token::Raw(line) => {
                let span = self.span();
                self.pos += 1;
                self.end_statement()?;
                Ok(Stmt::Unchecked(vec![line], span))
            }
            Token::RawBlock(text) => {
                let span = self.span();
                self.pos += 1;
                self.end_statement()?;
                Ok(Stmt::Unchecked(unchecked_lines(&text), span))
            }
            Token::Summon => {
                let constructor = matches!(
                    self.peek_at(1),
                    Some(Token::Ident(name))
                        if self.classes.contains(name)
                            || (!self.starts_line(self.pos + 2)
                                && matches!(self.peek_at(2), Some(Token::LBrace)))
                );
                if constructor {
                    self.summon_statement()
                } else {
                    self.command_statement()
                }
            }
            Token::Anchored => self.anchored_statement(),
            Token::Hash => Err(self.hash_comment()),
            Token::Tag | Token::Tick => self.command_statement(),
            Token::Ident(name) if is_vanilla_command(&name) && !self.operator_follows() => {
                self.command_statement()
            }
            // A word that is not a command, followed on its line by more
            // words rather than by what makes a language statement: a
            // misspelled command, most likely (#48).
            Token::Ident(name) if !is_vanilla_command(&name) && self.words_follow() => {
                let span = self.span();
                let help = match closest_command(&name) {
                    Some(command) => format!("did you mean `{command}`?"),
                    None => "a statement starts with a vanilla command, a keyword, a call or an assignment".to_owned(),
                };
                self.diagnostics.push((
                    span.start,
                    Diagnostic::error(format!("unknown command `{name}`"))
                        .with_label(span, "not a command of 26.3")
                        .with_help(help),
                ));
                Err(Failed)
            }
            _ => self.expression_statement(),
        }
    }

    /// Whether the token after the current one is on the same line and is
    /// none of the tokens that make a language statement of a leading
    /// name: an assignment operator, `(`, `.` or `[`, however spaced, or
    /// the end of the statement.
    fn words_follow(&self) -> bool {
        if self.starts_line(self.pos + 1) {
            return false;
        }
        !matches!(
            self.peek_at(1),
            None | Some(
                Token::Assign
                    | Token::PlusAssign
                    | Token::MinusAssign
                    | Token::StarAssign
                    | Token::SlashAssign
                    | Token::PercentAssign
                    | Token::LParen
                    | Token::Dot
                    | Token::LBracket
                    | Token::Semi
                    | Token::RBrace
            )
        )
    }

    /// Whether the token after the current one, on the same line, makes the
    /// statement a language statement rather than a vanilla command.
    /// `(`, `.` and `[` count only when written directly after the name.
    fn operator_follows(&self) -> bool {
        if self.starts_line(self.pos + 1) {
            return false;
        }
        match self.peek_at(1) {
            Some(
                Token::Assign
                | Token::PlusAssign
                | Token::MinusAssign
                | Token::StarAssign
                | Token::SlashAssign
                | Token::PercentAssign,
            ) => true,
            Some(Token::LParen | Token::Dot | Token::LBracket) => self.adjacent(self.pos + 1),
            _ => false,
        }
    }

    fn command_statement(&mut self) -> Parsed<Stmt> {
        let start = self.span().start as usize;
        let local = start - self.base;
        let end = self.base + command_end(self.text, local);
        let text = self.text[local..end - self.base].trim_end().to_owned();
        let span = Span::new(start, start + text.len());
        while !self.at_end() && (self.tokens[self.pos].1.start as usize) < end {
            self.pos += 1;
        }
        self.command_spans.push(Span::new(start, end));
        let splices = self.splices(&text, start)?;
        self.end_statement()?;
        Ok(Stmt::Command(CommandText { text, splices }, span))
    }

    /// The `${...}` splices of a command, each parsed as an expression
    /// whose spans point into the file (syntax 6.1).
    fn splices(&mut self, text: &str, start: usize) -> Parsed<Vec<Splice>> {
        let mut splices = Vec::new();
        let mut from = 0;
        while let Some(open) = text[from..].find("${") {
            let open = from + open;
            let Some(close) = text[open..].find('}') else {
                self.diagnostics.push((
                    (start + open) as u32,
                    Diagnostic::error("unclosed `${` in a command")
                        .with_label(Span::new(start + open, start + open + 2), "opened here"),
                ));
                return Err(Failed);
            };
            let close = open + close;
            let inner_start = start + open + 2;
            let inner = &text[open + 2..close];
            let lexed = lexer::lex(inner);
            if let Some(span) = lexed.errors.first() {
                let at = Span::new(
                    inner_start + span.start as usize,
                    inner_start + span.end as usize,
                );
                self.diagnostics.push((
                    at.start,
                    Diagnostic::error("unexpected character in `${...}`").with_label(at, "here"),
                ));
                return Err(Failed);
            }
            let tokens: Vec<(Token, Span)> = lexed
                .tokens
                .into_iter()
                .map(|(token, span)| {
                    (
                        token,
                        Span::new(
                            inner_start + span.start as usize,
                            inner_start + span.end as usize,
                        ),
                    )
                })
                .collect();
            if tokens.is_empty() {
                let at = Span::new(start + open, start + close + 1);
                self.diagnostics.push((
                    at.start,
                    Diagnostic::error("empty `${}` in a command").with_label(at, "here"),
                ));
                return Err(Failed);
            }
            let mut sub = Parser::new(self.text, tokens, self.base);
            let expr = sub.expr();
            let complete = sub.at_end();
            let rest = sub.span();
            self.diagnostics.append(&mut sub.diagnostics);
            let expr = expr?;
            if !complete {
                self.diagnostics.push((
                    rest.start,
                    Diagnostic::error("`${...}` holds one expression")
                        .with_label(rest, "unexpected here"),
                ));
                return Err(Failed);
            }
            // `dyn ${...}`: the word before the splice makes it dynamic.
            let dynamic = open >= 4
                && &text[open - 4..open] == "dyn "
                && (open == 4 || !text.as_bytes()[open - 5].is_ascii_alphanumeric());
            splices.push(Splice {
                start: if dynamic { open - 4 } else { open },
                end: close + 1,
                expr,
                dynamic,
            });
            from = close + 1;
        }
        Ok(splices)
    }

    fn local(&mut self, location: Location) -> Parsed<Stmt> {
        self.pos += 1;
        let name = self.expect_ident("a variable name")?;
        let ty = if self.eat(&Token::Colon).is_some() {
            Some(self.type_expr()?)
        } else {
            None
        };
        self.expect(&Token::Assign, "`=`")?;
        let init = self.rhs()?;
        self.end_statement()?;
        Ok(Stmt::Local {
            location,
            name,
            ty,
            init,
        })
    }

    /// `summon Boss { ... }`: the constructor of a class declared in this file.
    fn summon_statement(&mut self) -> Parsed<Stmt> {
        let start = self.span();
        self.pos += 1;
        let class = self.expect_ident("an entity class")?;
        let body = if self.at(&Token::LBrace) {
            Some(self.block()?)
        } else {
            None
        };
        let span = start.merge(self.prev_span());
        if body.is_none() {
            self.end_statement()?;
        }
        Ok(Stmt::Summon { class, body, span })
    }

    /// `anchored eyes { ... }`
    fn anchored_statement(&mut self) -> Parsed<Stmt> {
        self.pos += 1;
        let anchor = match self.peek() {
            Some(Token::Ident(name)) if name == "eyes" => Anchor::Eyes,
            Some(Token::Ident(name)) if name == "feet" => Anchor::Feet,
            _ => return Err(self.error_here("`eyes` or `feet`")),
        };
        self.pos += 1;
        let body = self.block()?;
        Ok(Stmt::Anchored(anchor, body))
    }

    /// The optional `at b` after a binding of `b`.
    fn at_suffix(&mut self, name: &Ident) -> Parsed<bool> {
        if self.eat(&Token::At).is_none() {
            return Ok(false);
        }
        let again = self.expect_ident("the bound name after `at`")?;
        if again.name != name.name {
            return Err(self.error(
                again.span,
                format!(
                    "expected `at {}`: only the bound entity's position can be taken",
                    name.name
                ),
                "not the bound name",
            ));
        }
        Ok(true)
    }

    /// The right side of `=`: an expression, or `result of <command>` and
    /// `success of <command>`, which run to the end of the line.
    fn rhs(&mut self) -> Parsed<Expr> {
        let kind = match (self.peek(), self.peek_at(1)) {
            (Some(Token::Ident(first)), Some(Token::Ident(second)))
                if second == "of"
                    && (first == "result" || first == "success")
                    && !self.starts_line(self.pos + 1) =>
            {
                Some(first == "success")
            }
            _ => None,
        };
        let Some(success) = kind else {
            return self.expr();
        };
        let start = self.span();
        self.pos += 2;
        if self.at_end() || self.starts_line(self.pos) {
            return Err(self.error_here("a vanilla command after `of`"));
        }
        let from = self.span().start as usize;
        let local = from - self.base;
        let end = self.base + command_end(self.text, local);
        let command = self.text[local..end - self.base].trim_end().to_owned();
        while !self.at_end() && (self.tokens[self.pos].1.start as usize) < end {
            self.pos += 1;
        }
        self.command_spans.push(Span::new(from, end));
        let span = start.merge(Span::new(from, from + command.len()));
        let splices = self.splices(&command, from)?;
        Ok(Expr::CommandResult {
            success,
            command: CommandText {
                text: command,
                splices,
            },
            span,
        })
    }

    fn if_statement(&mut self) -> Parsed<Stmt> {
        self.pos += 1;
        if self.eat(&Token::Let).is_some() {
            let name = self.expect_ident("a name to bind")?;
            self.expect(&Token::Assign, "`=`")?;
            let value = self.expr()?;
            let at = self.at_suffix(&name)?;
            let then = self.block()?;
            let otherwise = self.else_branch()?;
            return Ok(Stmt::IfLet {
                name,
                value,
                at,
                then,
                otherwise,
            });
        }
        let cond = self.expr()?;
        let then = self.block()?;
        let otherwise = self.else_branch()?;
        Ok(Stmt::If {
            cond,
            then,
            otherwise,
        })
    }

    /// `const if c { } else if d { } else { }`: `const` covers the chain,
    /// so a nested `else if` is a `ConstIf` too. No `if let` form.
    fn const_if_statement(&mut self) -> Parsed<Stmt> {
        let start = self.span();
        if self.at(&Token::Const) {
            self.pos += 1;
        }
        self.expect(&Token::If, "`if`")?;
        if self.at(&Token::Let) {
            let span = self.span();
            return Err(self.error(
                span,
                "`const if let` does not exist",
                "a `const if` takes a constant `bool`",
            ));
        }
        let cond = self.expr()?;
        let then = self.block()?;
        let otherwise = if self.eat(&Token::Else).is_none() {
            None
        } else if self.at(&Token::If) {
            let nested_start = self.span();
            let nested = self.const_if_statement()?;
            Some(Block {
                stmts: vec![nested],
                span: nested_start.merge(self.prev_span()),
            })
        } else {
            Some(self.block()?)
        };
        Ok(Stmt::ConstIf {
            cond,
            then,
            otherwise,
            span: start.merge(self.prev_span()),
        })
    }

    /// `const for i in a..b { }`: only a range; the bounds are checked to be
    /// constant.
    fn const_for_statement(&mut self) -> Parsed<Stmt> {
        let start = self.expect(&Token::Const, "`const`")?;
        self.expect(&Token::For, "`for`")?;
        let name = self.expect_ident("the loop variable")?;
        self.expect(&Token::In, "`in`")?;
        let from = self.expr()?;
        if self.eat(&Token::DotDot).is_none() {
            let span = from.span();
            return Err(self.error(
                span,
                "a `const for` runs over a range `a..b`",
                "not a range",
            ));
        }
        let to = self.expr()?;
        let body = self.block()?;
        Ok(Stmt::ConstFor {
            name,
            from,
            to,
            body,
            span: start.merge(self.prev_span()),
        })
    }

    /// `match expr { pattern, pattern => block ... }`
    fn match_statement(&mut self) -> Parsed<Stmt> {
        let start = self.expect(&Token::Match, "`match`")?;
        let scrutinee = self.expr()?;
        self.expect(&Token::LBrace, "`{`")?;
        let mut arms = Vec::new();
        while !self.at_end() && !self.at(&Token::RBrace) {
            if self.eat(&Token::Semi).is_some() || self.eat(&Token::Comma).is_some() {
                continue;
            }
            let arm_start = self.span();
            let mut patterns = vec![self.pattern()?];
            while self.eat(&Token::Comma).is_some() {
                patterns.push(self.pattern()?);
            }
            self.expect(&Token::FatArrow, "`=>`")?;
            let body = self.block()?;
            arms.push(Arm {
                patterns,
                body,
                span: arm_start.merge(self.prev_span()),
            });
        }
        let end = self.expect(&Token::RBrace, "`}`")?;
        if arms.is_empty() {
            return Err(self.error(
                start.merge(end),
                "a `match` needs at least one arm",
                "empty",
            ));
        }
        Ok(Stmt::Match {
            scrutinee,
            arms,
            span: start.merge(end),
        })
    }

    /// `_`, `Idle`, `Phase.Idle`, `5`, `-1`, `0..10`, `-5..5`
    fn pattern(&mut self) -> Parsed<Pattern> {
        let start = self.span();
        let negative = self.eat(&Token::Minus).is_some();
        match self.peek().cloned() {
            Some(Token::Int(value)) => {
                self.pos += 1;
                let low = if negative { -value } else { value };
                if self.eat(&Token::DotDot).is_some() {
                    let high_negative = self.eat(&Token::Minus).is_some();
                    let Some(Token::Int(high)) = self.peek().cloned() else {
                        return Err(self.error_here("the end of the range, an integer"));
                    };
                    self.pos += 1;
                    let high = if high_negative { -high } else { high };
                    return Ok(Pattern::Range(low, high, start.merge(self.prev_span())));
                }
                Ok(Pattern::Int(low, start.merge(self.prev_span())))
            }
            Some(Token::Ident(name)) if !negative => {
                let first = self.expect_ident("a pattern")?;
                if name == "_" {
                    return Ok(Pattern::Wildcard(first.span));
                }
                if self.at(&Token::Dot) && self.adjacent(self.pos) {
                    self.pos += 1;
                    let variant = self.expect_ident("a variant name after `.`")?;
                    return Ok(Pattern::Variant {
                        enum_name: Some(first),
                        name: variant,
                    });
                }
                Ok(Pattern::Variant {
                    enum_name: None,
                    name: first,
                })
            }
            _ => Err(self.error_here("a pattern: a variant, an integer, a range `a..b`, or `_`")),
        }
    }

    fn else_branch(&mut self) -> Parsed<Option<Block>> {
        if self.eat(&Token::Else).is_none() {
            return Ok(None);
        }
        if self.at(&Token::If) {
            let start = self.span();
            let nested = self.if_statement()?;
            let span = start.merge(self.prev_span());
            return Ok(Some(Block {
                stmts: vec![nested],
                span,
            }));
        }
        Ok(Some(self.block()?))
    }

    fn for_statement(&mut self) -> Parsed<Stmt> {
        self.pos += 1;
        let name = self.expect_ident("the loop variable")?;
        self.expect(&Token::In, "`in`")?;
        let first = self.expr()?;
        if self.eat(&Token::DotDot).is_some() {
            let to = self.expr()?;
            let body = self.block()?;
            return Ok(Stmt::ForRange {
                name,
                from: first,
                to,
                body,
            });
        }
        let at = self.at_suffix(&name)?;
        let body = self.block()?;
        Ok(Stmt::ForQuery {
            name,
            query: first,
            at,
            body,
        })
    }

    fn await_statement(&mut self) -> Parsed<Stmt> {
        let start = self.span();
        self.pos += 1;
        if self.eat(&Token::Until).is_some() {
            let cond = self.expr()?;
            self.end_statement()?;
            return Ok(Stmt::AwaitUntil(cond));
        }
        match self.peek().cloned() {
            Some(Token::Time(ticks)) => {
                let span = start.merge(self.span());
                self.pos += 1;
                self.end_statement()?;
                Ok(Stmt::AwaitTime(ticks, span))
            }
            // `await 40`: a number without its unit (#48).
            Some(Token::Int(_) | Token::Float(_)) => {
                let span = self.span();
                Err(self.error(span, "a wait needs a unit: `40t`, `2s` or `1d`", "no unit"))
            }
            _ => {
                let call = self.call_expr("`await`")?;
                self.end_statement()?;
                Ok(Stmt::AwaitCall(call))
            }
        }
    }

    fn call_expr(&mut self, after: &str) -> Parsed<Expr> {
        let expr = self.expr()?;
        if matches!(expr, Expr::Call { .. }) {
            Ok(expr)
        } else {
            Err(self.error(
                expr.span(),
                format!("{after} needs a call such as `phase2()`"),
                "not a call",
            ))
        }
    }

    fn expression_statement(&mut self) -> Parsed<Stmt> {
        let expr = self.expr()?;
        if let Some(op) = self.peek().and_then(assign_op)
            && !self.starts_line(self.pos)
        {
            self.pos += 1;
            if !is_place(&expr) {
                return Err(self.error(
                    expr.span(),
                    "cannot assign to this expression",
                    "only a variable, a field, or `name.field` can be assigned",
                ));
            }
            let value = self.rhs()?;
            self.end_statement()?;
            return Ok(Stmt::Assign {
                place: expr,
                op,
                value,
            });
        }
        self.end_statement()?;
        Ok(Stmt::Expr(expr))
    }

    // Expressions.

    fn expr(&mut self) -> Parsed<Expr> {
        // `dyn` covers the whole expression after it: `dyn a + b` is
        // `dyn (a + b)` (syntax 7).
        if let Some(Token::Dyn) = self.peek() {
            let start = self.span();
            self.pos += 1;
            let expr = self.expr_prec(PREC_OR)?;
            let span = start.merge(expr.span());
            return Ok(Expr::Dyn(Box::new(expr), span));
        }
        self.expr_prec(PREC_OR)
    }

    fn expr_prec(&mut self, min: u8) -> Parsed<Expr> {
        let mut lhs = self.unary()?;
        loop {
            if self.at_line_break() {
                break;
            }
            let Some((op, prec)) = self.peek().and_then(binary_op) else {
                break;
            };
            if prec < min {
                break;
            }
            self.pos += 1;
            let rhs = self.expr_prec(prec + 1)?;
            if prec == PREC_CMP
                && !self.at_line_break()
                && self.peek().and_then(comparison).is_some()
            {
                return Err(self.error_here("`&&` or `||`: comparisons cannot be chained"));
            }
            let span = lhs.span().merge(rhs.span());
            lhs = Expr::Binary {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
                span,
            };
        }
        Ok(lhs)
    }

    fn unary(&mut self) -> Parsed<Expr> {
        let start = self.span();
        match self.peek() {
            Some(Token::Minus) => {
                self.pos += 1;
                let expr = self.unary()?;
                let span = start.merge(expr.span());
                Ok(Expr::Unary {
                    op: UnaryOp::Neg,
                    expr: Box::new(expr),
                    span,
                })
            }
            Some(Token::Bang) => {
                self.pos += 1;
                let expr = self.unary()?;
                let span = start.merge(expr.span());
                Ok(Expr::Unary {
                    op: UnaryOp::Not,
                    expr: Box::new(expr),
                    span,
                })
            }
            _ => self.postfix(),
        }
    }

    fn postfix(&mut self) -> Parsed<Expr> {
        let mut expr = self.primary()?;
        loop {
            if self.at_line_break() {
                break;
            }
            match self.peek() {
                Some(Token::Dot) => {
                    self.pos += 1;
                    let name = self.expect_ident("a field or method name")?;
                    if self.at(&Token::LParen) && !self.at_line_break() {
                        let (args, end) = self.arguments()?;
                        let span = expr.span().merge(end);
                        let callee = Expr::Field {
                            base: Box::new(expr),
                            name,
                        };
                        expr = Expr::Call {
                            callee: Box::new(callee),
                            args,
                            span,
                        };
                    } else {
                        expr = Expr::Field {
                            base: Box::new(expr),
                            name,
                        };
                    }
                }
                Some(Token::LParen) => {
                    let (args, end) = self.arguments()?;
                    let span = expr.span().merge(end);
                    expr = Expr::Call {
                        callee: Box::new(expr),
                        args,
                        span,
                    };
                }
                Some(Token::LBracket) => {
                    self.pos += 1;
                    self.depth += 1;
                    let index = self.expr()?;
                    self.depth -= 1;
                    let end = self.expect(&Token::RBracket, "`]`")?;
                    let span = expr.span().merge(end);
                    expr = Expr::Index {
                        base: Box::new(expr),
                        index: Box::new(index),
                        span,
                    };
                }
                _ => break,
            }
        }
        Ok(expr)
    }

    fn arguments(&mut self) -> Parsed<(Vec<Expr>, Span)> {
        self.expect(&Token::LParen, "`(`")?;
        self.depth += 1;
        let mut args = Vec::new();
        while !self.at(&Token::RParen) {
            args.push(self.expr()?);
            if self.eat(&Token::Comma).is_none() {
                break;
            }
        }
        self.depth -= 1;
        let end = self.expect(&Token::RParen, "`)` or `,`")?;
        Ok((args, end))
    }

    fn primary(&mut self) -> Parsed<Expr> {
        let span = self.span();
        let Some(token) = self.peek().cloned() else {
            return Err(self.error_here("an expression"));
        };
        if self.starts_extern_call() {
            return self.extern_callee();
        }
        match token {
            Token::Int(value) => {
                self.pos += 1;
                Ok(Expr::Int(value, span))
            }
            Token::Float(value) => {
                self.pos += 1;
                Ok(Expr::Float(value, span))
            }
            Token::Str(value) => {
                self.pos += 1;
                Ok(Expr::Str(value, span))
            }
            Token::True => {
                self.pos += 1;
                Ok(Expr::Bool(true, span))
            }
            Token::False => {
                self.pos += 1;
                Ok(Expr::Bool(false, span))
            }
            Token::This => {
                self.pos += 1;
                Ok(Expr::This(span))
            }
            Token::Ident(name) => {
                self.pos += 1;
                Ok(Expr::Name(Ident { name, span }))
            }
            Token::Selector(var) => {
                self.pos += 1;
                self.selector(var, span)
            }
            Token::Old => {
                self.pos += 1;
                let (mut args, end) = self.arguments()?;
                if args.len() != 1 {
                    return Err(self.error(
                        span.merge(end),
                        "`old` takes exactly one expression",
                        "here",
                    ));
                }
                let inner = args.remove(0);
                Ok(Expr::Old(Box::new(inner), span.merge(end)))
            }
            Token::LParen => {
                self.pos += 1;
                self.depth += 1;
                let inner = self.expr()?;
                self.depth -= 1;
                self.expect(&Token::RParen, "`)`")?;
                Ok(inner)
            }
            Token::Relative(_) | Token::Local(_) => Err(self.error(
                span,
                "a coordinate is not an expression",
                "coordinates belong to `positioned` and to vanilla commands",
            )),
            Token::Time(_) => Err(self.error(
                span,
                "a time literal is not an expression",
                "times belong to `await`",
            )),
            _ => Err(self.error_here("an expression")),
        }
    }

    fn selector(&mut self, var: char, start: Span) -> Parsed<Expr> {
        let mut args = Vec::new();
        let mut end = start;
        if self.at(&Token::LBracket) && self.adjacent(self.pos) {
            self.pos += 1;
            self.depth += 1;
            while !self.at(&Token::RBracket) {
                args.push(self.selector_arg()?);
                if self.eat(&Token::Comma).is_none() {
                    break;
                }
            }
            self.depth -= 1;
            end = self.expect(&Token::RBracket, "`]` or `,`")?;
        }
        Ok(Expr::Selector {
            var,
            args,
            span: start.merge(end),
        })
    }

    fn selector_arg(&mut self) -> Parsed<SelectorArg> {
        if self.eat(&Token::Bang).is_some() {
            return Ok(SelectorArg::Not(
                self.expect_ident("a tag field after `!`")?,
            ));
        }
        // `nbt` and `tag` are keywords, but also vanilla selector keys.
        let ident_first = matches!(self.peek(), Some(Token::Ident(_) | Token::Nbt | Token::Tag));
        let double_comparison = self.peek_at(1).and_then(comparison).is_some()
            && matches!(self.peek_at(2), Some(Token::Ident(_)))
            && self.peek_at(3).and_then(comparison).is_some();
        if ident_first && !double_comparison {
            let key = match self.peek() {
                Some(token @ (Token::Nbt | Token::Tag)) => {
                    let key = Ident {
                        name: spelling(token).to_owned(),
                        span: self.span(),
                    };
                    self.pos += 1;
                    key
                }
                _ => self.expect_ident("a selector argument")?,
            };
            if self.eat(&Token::Assign).is_some() {
                // `x = X0 + 16`, `x = -(A)`: a constant expression on a
                // point key (#88) reads as `x == <expr>`; a bare literal or
                // name stays a vanilla value, as `limit = 1` does.
                let value_at = self.pos;
                let expression = match self.peek() {
                    Some(Token::LParen) => true,
                    Some(Token::Int(_) | Token::Float(_) | Token::Ident(_) | Token::Minus) => {
                        let mut look = self.pos + 1;
                        if matches!(self.peek(), Some(Token::Minus)) {
                            look += 1;
                        }
                        matches!(
                            self.tokens.get(look).map(|(token, _)| token),
                            Some(
                                Token::Plus
                                    | Token::Minus
                                    | Token::Star
                                    | Token::Slash
                                    | Token::Percent
                            )
                        )
                    }
                    _ => false,
                };
                if expression {
                    let value = self.expr_prec(PREC_ADD)?;
                    return Ok(SelectorArg::Compare {
                        key,
                        op: BinaryOp::Eq,
                        value: Box::new(value),
                    });
                }
                self.pos = value_at;
                let value = self.sel_value()?;
                return Ok(SelectorArg::Vanilla { key, value });
            }
            if let Some(op) = self.peek().and_then(comparison) {
                self.pos += 1;
                let value = self.expr_prec(PREC_ADD)?;
                return Ok(SelectorArg::Compare {
                    key,
                    op,
                    value: Box::new(value),
                });
            }
            return Ok(SelectorArg::Name(key));
        }
        let low = self.expr_prec(PREC_ADD)?;
        let low_op = self.comparison_op("a comparison")?;
        let key = self.expect_ident("the key of the double comparison")?;
        let high_op = self.comparison_op("a second comparison")?;
        let high = self.expr_prec(PREC_ADD)?;
        Ok(SelectorArg::Between {
            low: Box::new(low),
            low_op,
            key,
            high_op,
            high: Box::new(high),
        })
    }

    fn comparison_op(&mut self, expected: &str) -> Parsed<BinaryOp> {
        match self.peek().and_then(comparison) {
            Some(op) => {
                self.pos += 1;
                Ok(op)
            }
            None => Err(self.error_here(expected)),
        }
    }

    fn sel_value(&mut self) -> Parsed<SelValue> {
        let span = self.span();
        match self.peek().cloned() {
            Some(Token::Bang) => {
                self.pos += 1;
                Ok(SelValue::Not(Box::new(self.sel_value()?)))
            }
            Some(Token::Ident(_)) => {
                let resource = self.resource("a value")?;
                Ok(if resource.namespace.is_some() {
                    SelValue::Resource(resource)
                } else {
                    SelValue::Name(Ident {
                        name: resource.path,
                        span: resource.span,
                    })
                })
            }
            Some(Token::Int(value)) => {
                self.pos += 1;
                Ok(SelValue::Int(value))
            }
            Some(Token::Float(value)) => {
                self.pos += 1;
                Ok(SelValue::Float(value))
            }
            Some(Token::Str(value)) => {
                self.pos += 1;
                Ok(SelValue::Str(value))
            }
            Some(Token::Minus) => {
                self.pos += 1;
                match self.peek().cloned() {
                    Some(Token::Int(value)) => {
                        self.pos += 1;
                        Ok(SelValue::Int(-value))
                    }
                    Some(Token::Float(value)) => {
                        self.pos += 1;
                        Ok(SelValue::Float(-value))
                    }
                    _ => Err(self.error_here("a number after `-`")),
                }
            }
            Some(Token::LBrace) => {
                let start = span.start as usize - self.base;
                let Some(end) = balanced_end(self.text, start) else {
                    return Err(self.error(
                        span,
                        "unclosed `{` in a selector value",
                        "opened here",
                    ));
                };
                while !self.at_end() && (self.tokens[self.pos].1.start as usize) < self.base + end {
                    self.pos += 1;
                }
                Ok(SelValue::Nbt(self.text[start..end].to_owned()))
            }
            _ => Err(self.error_here("a selector value")),
        }
    }

    fn coord(&mut self) -> Parsed<Coord> {
        match self.peek().cloned() {
            Some(Token::Relative(offset)) => {
                self.pos += 1;
                Ok(Coord::Relative(offset.unwrap_or(0.0)))
            }
            Some(Token::Local(offset)) => {
                self.pos += 1;
                Ok(Coord::Local(offset.unwrap_or(0.0)))
            }
            Some(Token::Int(value)) => {
                self.pos += 1;
                Ok(Coord::Absolute(value as f64))
            }
            Some(Token::Float(value)) => {
                self.pos += 1;
                Ok(Coord::Absolute(value))
            }
            Some(Token::Minus) => {
                self.pos += 1;
                match self.peek().cloned() {
                    Some(Token::Int(value)) => {
                        self.pos += 1;
                        Ok(Coord::Absolute(-(value as f64)))
                    }
                    Some(Token::Float(value)) => {
                        self.pos += 1;
                        Ok(Coord::Absolute(-value))
                    }
                    _ => Err(self.error_here("a number after `-`")),
                }
            }
            _ => Err(self.error_here("a coordinate such as `~`, `~1` or `3`")),
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_resource_path_may_hold_a_keyword() {
        // `tick` and `load` are keywords of the language and words of ids.
        let module = parse_text(
            "namespace t\non Player.advancement minecraft:tick { }\non Player.advancement ns:load/in { }\n",
        )
        .unwrap_or_else(|_| panic!("parse"));
        assert_eq!(module.items.len(), 2);
    }

    use super::*;
    use seam_base::diag;

    fn parse_text(text: &str) -> Result<Module, Vec<Diagnostic>> {
        parse(&SourceFile::new("t.seam", text))
    }

    /// The statements of `fn f() { <text> }`.
    fn body(text: &str) -> Vec<Stmt> {
        let source = format!("namespace t\nfn f() {{\n{text}\n}}\n");
        let file = SourceFile::new("t.seam", source);
        let module = match parse(&file) {
            Ok(module) => module,
            Err(diagnostics) => panic!("{}", diag::render(&file, &diagnostics)),
        };
        match module.items.into_iter().next() {
            Some(Item::Fn(function)) => function.body.stmts,
            other => panic!("expected a function, got {other:?}"),
        }
    }

    fn errors(text: &str) -> Vec<String> {
        let source = format!("namespace t\nfn f() {{\n{text}\n}}\n");
        match parse_text(&source) {
            Ok(_) => Vec::new(),
            Err(diagnostics) => diagnostics.into_iter().map(|d| d.message).collect(),
        }
    }

    fn command(stmt: &Stmt) -> &str {
        match stmt {
            Stmt::Command(text, _) => &text.text,
            other => panic!("expected a command, got {other:?}"),
        }
    }

    #[test]
    fn enums_and_matches_parse() {
        let module =
            parse_text("namespace t\nenum Phase { Idle, Charge = 5, Laser, Last = -1, }\n")
                .unwrap();
        let Item::Enum(decl) = &module.items[0] else {
            panic!("an enum")
        };
        assert_eq!(decl.name.name, "Phase");
        let values: Vec<(&str, Option<i64>)> = decl
            .variants
            .iter()
            .map(|v| (v.name.name.as_str(), v.value))
            .collect();
        assert_eq!(
            values,
            [
                ("Idle", None),
                ("Charge", Some(5)),
                ("Laser", None),
                ("Last", Some(-1))
            ]
        );
        let stmts = body(
            "match phase {\n  Idle => { say a }\n  Phase.Charge, Laser => { say b }\n  _ => { say c }\n}\nmatch n { 0..10 => { say d } -5, 10 => { say e } }",
        );
        assert_eq!(stmts.len(), 2);
        let Stmt::Match { arms, .. } = &stmts[0] else {
            panic!("a match")
        };
        assert_eq!(arms.len(), 3);
        assert!(matches!(
            &arms[0].patterns[0],
            Pattern::Variant { enum_name: None, name } if name.name == "Idle"
        ));
        assert!(matches!(
            &arms[1].patterns[0],
            Pattern::Variant { enum_name: Some(e), name } if e.name == "Phase" && name.name == "Charge"
        ));
        assert_eq!(arms[1].patterns.len(), 2);
        assert!(matches!(arms[2].patterns[0], Pattern::Wildcard(_)));
        let Stmt::Match { arms, .. } = &stmts[1] else {
            panic!("a match")
        };
        assert!(matches!(arms[0].patterns[0], Pattern::Range(0, 10, _)));
        assert!(matches!(arms[1].patterns[0], Pattern::Int(-5, _)));
        assert!(matches!(arms[1].patterns[1], Pattern::Int(10, _)));
        assert!(
            errors("match n { }")
                .iter()
                .any(|m| m.contains("at least one arm"))
        );
        assert!(
            parse_text("namespace t\nenum E { }\n")
                .unwrap_err()
                .iter()
                .any(|d| d.message.contains("at least one variant"))
        );
    }

    #[test]
    fn commands_and_language_statements_are_told_apart() {
        let stmts = body("kill @s\nkill(this)\ntime = 5\ntime set day\ntag @s add x\nreload");
        assert_eq!(stmts.len(), 6);
        assert_eq!(command(&stmts[0]), "kill @s");
        assert!(matches!(&stmts[1], Stmt::Expr(Expr::Call { .. })));
        assert!(matches!(
            &stmts[2],
            Stmt::Assign {
                op: AssignOp::Set,
                ..
            }
        ));
        assert_eq!(command(&stmts[3]), "time set day");
        assert_eq!(command(&stmts[4]), "tag @s add x");
        assert_eq!(command(&stmts[5]), "reload");
    }

    #[test]
    fn a_command_stops_at_a_brace_or_a_semicolon() {
        let stmts = body("for b in @e[Boss] { kill @s }\nsay a; say {\"b\":1}");
        let Stmt::ForQuery {
            body, at: false, ..
        } = &stmts[0]
        else {
            panic!("expected a for loop, got {:?}", stmts[0]);
        };
        assert_eq!(command(&body.stmts[0]), "kill @s");
        assert_eq!(command(&stmts[1]), "say a");
        assert_eq!(command(&stmts[2]), "say {\"b\":1}");
    }

    #[test]
    fn a_command_keeps_snbt_arrays_and_nested_brackets() {
        let stmts = body("data modify storage s:x u set value [I; 1, 2]; say [{a:1}]");
        assert_eq!(
            command(&stmts[0]),
            "data modify storage s:x u set value [I; 1, 2]"
        );
        assert_eq!(command(&stmts[1]), "say [{a:1}]");
    }

    #[test]
    fn an_unknown_command_names_the_nearest_one() {
        let diagnostics = parse_text("namespace t\nfn f() {\nkil @s\n}\n").unwrap_err();
        assert_eq!(diagnostics[0].message, "unknown command `kil`");
        assert_eq!(diagnostics[0].help.as_deref(), Some("did you mean `kill`?"));
        let diagnostics = parse_text("namespace t\nfn f() {\ntellrwa @a \"hi\"\n}\n").unwrap_err();
        assert_eq!(
            diagnostics[0].help.as_deref(),
            Some("did you mean `tellraw`?")
        );
        let diagnostics = parse_text("namespace t\nfn f() {\nfrobnicate @s now\n}\n").unwrap_err();
        assert_eq!(diagnostics[0].message, "unknown command `frobnicate`");
        assert!(
            diagnostics[0]
                .help
                .as_deref()
                .is_some_and(|help| help.starts_with("a statement starts with")),
            "{diagnostics:?}"
        );
        // A name followed by what makes a language statement is not a command,
        // however it is spaced; a name alone on its line is an expression.
        assert_eq!(
            errors("x = 5\nf(1)\nb.hit(5)\nhit (5)\nx"),
            Vec::<String>::new()
        );
    }

    #[test]
    fn a_wait_without_a_unit_gets_the_hint() {
        assert_eq!(
            errors("await 40"),
            vec!["a wait needs a unit: `40t`, `2s` or `1d`".to_owned()]
        );
        assert_eq!(errors("await 2.5"), errors("await 40"));
    }

    #[test]
    fn function_at_item_level_points_at_fn() {
        let diagnostics = parse_text("namespace t\nfunction hit(x: int) { say hi }\n").unwrap_err();
        assert!(
            diagnostics[0].message.starts_with("expected an item"),
            "{diagnostics:?}"
        );
        assert_eq!(
            diagnostics[0].help.as_deref(),
            Some(
                "`fn hit(...)` declares a function; `function` is the vanilla command that calls one"
            )
        );
    }

    #[test]
    fn let_with_a_literal_gets_help() {
        let source = "namespace t\nfn f() {\nlet x = 5\n}\n";
        let Err(diagnostics) = parse_text(source) else {
            panic!()
        };
        assert_eq!(diagnostics.len(), 1);
        assert!(
            diagnostics[0]
                .help
                .as_deref()
                .unwrap_or("")
                .contains("score x = ..."),
            "{diagnostics:?}"
        );
    }
    #[test]
    fn a_hash_comment_line_gets_a_help() {
        let source = "namespace t\nfn f() {\n    # old comment\n    say hi\n}\n";
        let diagnostics = parse_text(source).unwrap_err();
        let first = &diagnostics[0];
        assert_eq!(first.message, "unexpected character", "{diagnostics:?}");
        assert_eq!(
            first.help.as_deref(),
            Some("a comment is `//` to the end of the line")
        );
        // `#` inside a line is a holder name gone wrong, not a comment.
        let diagnostics = parse_text("namespace t\nfn f() {\n    x = # 1\n}\n").unwrap_err();
        assert!(
            diagnostics.iter().all(|d| d.help.is_none()),
            "{diagnostics:?}"
        );
    }

    #[test]
    fn lexer_errors_inside_commands_are_not_reported() {
        let stmts = body("say it's #1 $x");
        assert_eq!(command(&stmts[0]), "say it's #1 $x");
        assert_eq!(
            errors("x = $"),
            vec![
                "unexpected character".to_owned(),
                "expected an expression, found `}`".to_owned()
            ]
        );
    }

    #[test]
    fn line_breaks_end_statements_unless_incomplete() {
        assert_eq!(body("x = 1 +\n 2\ny = 3").len(), 2);
        assert_eq!(body("f(\n 1,\n 2)\n").len(), 1);
        assert_eq!(body("a\n(b)").len(), 2);
        assert_eq!(body("x = 1; y = 2").len(), 2);
        // Two words on a line are a misspelled command (#48), not a
        // statement that forgot its line break.
        assert_eq!(errors("foo bar"), vec!["unknown command `foo`".to_owned()]);
        assert_eq!(
            errors("x = 1 2"),
            vec!["expected a line break or `;`, found `2`".to_owned()]
        );
    }

    #[test]
    fn comparisons_do_not_chain() {
        let messages = errors("if a < b < c { }");
        assert_eq!(messages.len(), 1);
        assert!(
            messages[0].contains("comparisons cannot be chained"),
            "{messages:?}"
        );
    }

    #[test]
    fn precedence_is_the_usual_one() {
        let stmts = body("x = a + b * c == d || !e && f");
        let Stmt::Assign { value, .. } = &stmts[0] else {
            panic!()
        };
        let Expr::Binary {
            op: BinaryOp::Or,
            lhs,
            rhs,
            ..
        } = value
        else {
            panic!("{value:?}")
        };
        let Expr::Binary {
            op: BinaryOp::Eq,
            lhs: sum,
            ..
        } = &**lhs
        else {
            panic!()
        };
        assert!(matches!(
            &**sum,
            Expr::Binary {
                op: BinaryOp::Add,
                ..
            }
        ));
        assert!(matches!(
            &**rhs,
            Expr::Binary {
                op: BinaryOp::And,
                ..
            }
        ));
    }

    #[test]
    fn selector_arguments_take_every_form() {
        let stmts = body(
            "let q = @e[Boss, !enraged, hp <= 100, 5 <= distance <= 10, MIN <= level <= MAX, limit = 1, sort = nearest, type = minecraft:zombie, nbt = {a:[1,2],b:\"}\"}]",
        );
        let Stmt::Let {
            init: Expr::Selector { var: 'e', args, .. },
            ..
        } = &stmts[0]
        else {
            panic!("{:?}", stmts[0]);
        };
        assert_eq!(args.len(), 9);
        assert!(matches!(&args[0], SelectorArg::Name(name) if name.name == "Boss"));
        assert!(matches!(&args[1], SelectorArg::Not(name) if name.name == "enraged"));
        assert!(
            matches!(&args[2], SelectorArg::Compare { key, op: BinaryOp::Le, .. } if key.name == "hp")
        );
        assert!(matches!(&args[3], SelectorArg::Between { key, .. } if key.name == "distance"));
        assert!(matches!(&args[4], SelectorArg::Between { key, .. } if key.name == "level"));
        assert!(matches!(
            &args[5],
            SelectorArg::Vanilla {
                value: SelValue::Int(1),
                ..
            }
        ));
        assert!(
            matches!(&args[6], SelectorArg::Vanilla { value: SelValue::Name(name), .. } if name.name == "nearest")
        );
        assert!(
            matches!(&args[7], SelectorArg::Vanilla { value: SelValue::Resource(r), .. } if r.path == "zombie")
        );
        assert!(
            matches!(&args[8], SelectorArg::Vanilla { value: SelValue::Nbt(text), .. } if text == "{a:[1,2],b:\"}\"}")
        );
    }

    #[test]
    fn unchecked_blocks_lose_their_common_indentation() {
        let stmts = body("```\n    a b\n      c d\n\n    e\n```\n`f g`");
        assert!(matches!(&stmts[0], Stmt::Unchecked(lines, _) if lines == &["a b", "  c d", "e"]));
        assert!(matches!(&stmts[1], Stmt::Unchecked(lines, _) if lines == &["f g"]));
    }

    #[test]
    fn context_blocks_and_loops() {
        let stmts = body(
            "at this { }\npositioned ~ ~1.5 -3 { }\nin minecraft:the_nether { }\nfor i in 0..10 { }\nfor p in @a at p { }\nwhile x { }\nawait 2s\nawait until x == 0\nstart f()\ncancel b.f()\nreturn\nreturn 1\nawait g(1)",
        );
        assert!(matches!(&stmts[0], Stmt::AtThis(_)));
        assert!(matches!(
            &stmts[1],
            Stmt::Positioned(
                [
                    Coord::Relative(0.0),
                    Coord::Relative(1.5),
                    Coord::Absolute(-3.0)
                ],
                _
            )
        ));
        assert!(
            matches!(&stmts[2], Stmt::In(dim, _) if dim.namespace.as_deref() == Some("minecraft") && dim.path == "the_nether")
        );
        assert!(matches!(&stmts[3], Stmt::ForRange { .. }));
        assert!(matches!(&stmts[4], Stmt::ForQuery { at: true, .. }));
        assert!(matches!(&stmts[5], Stmt::While { .. }));
        assert!(matches!(&stmts[6], Stmt::AwaitTime(40, _)));
        assert!(matches!(&stmts[7], Stmt::AwaitUntil(_)));
        assert!(matches!(&stmts[8], Stmt::Start(Expr::Call { .. })));
        assert!(matches!(&stmts[9], Stmt::Cancel(Expr::Call { .. })));
        assert!(matches!(&stmts[10], Stmt::Return(None, _)));
        assert!(matches!(&stmts[11], Stmt::Return(Some(_), _)));
        assert!(matches!(&stmts[12], Stmt::AwaitCall(Expr::Call { .. })));
    }

    #[test]
    fn cancel_takes_a_coroutine_name() {
        // #138: `cancel f` and `cancel b.f`, no argument list.
        let stmts = body("cancel f\ncancel b.f");
        assert!(matches!(&stmts[0], Stmt::Cancel(Expr::Name(_))));
        assert!(matches!(&stmts[1], Stmt::Cancel(Expr::Field { .. })));
        let errors = errors("cancel 1");
        assert!(
            errors
                .iter()
                .any(|e| e.contains("`cancel` needs a coroutine")),
            "{errors:?}"
        );
    }

    #[test]
    fn else_if_nests_into_the_else_block() {
        let stmts = body("if a { } else if b { } else { }");
        let Stmt::If {
            otherwise: Some(block),
            ..
        } = &stmts[0]
        else {
            panic!()
        };
        assert!(matches!(
            &block.stmts[0],
            Stmt::If {
                otherwise: Some(_),
                ..
            }
        ));
    }

    #[test]
    fn items_and_signatures() {
        let module = parse_text(
            "namespace t\nscore kills: int = 0\nnbt log: string\nconst MAX = 5\nentity Boss : minecraft:zombie {\n  score hp\n  tag enraged\n  nbt data: float\n  invariant hp >= 0\n  async fn go(n: int) -> int at this\n    requires n > 0\n    cost <= 3\n  { return n }\n}\nfn f() as Player at in minecraft:the_end { }\ntick { }\nload { }\n",
        )
        .unwrap_or_else(|d| panic!("{d:?}"));
        assert_eq!(module.items.len(), 7);
        let Item::Entity(entity) = &module.items[3] else {
            panic!()
        };
        assert!(matches!(&entity.parent, Some(Parent::Vanilla(r)) if r.path == "zombie"));
        assert_eq!(entity.fields.len(), 3);
        assert_eq!(entity.invariants.len(), 1);
        let method = &entity.methods[0];
        assert!(method.is_async);
        assert!(matches!(method.ret, Some(TypeExpr::Named(ref t)) if t.name == "int"));
        assert_eq!(method.row.at, Some(AtSyntax::This));
        assert_eq!(method.requires.len(), 1);
        assert_eq!(method.cost.map(|(n, _)| n), Some(3));
        let Item::Fn(free) = &module.items[4] else {
            panic!()
        };
        assert_eq!(
            free.row.this.as_ref().map(|i| i.name.as_str()),
            Some("Player")
        );
        assert_eq!(free.row.at, Some(AtSyntax::Some));
        assert_eq!(
            free.row.dim.as_ref().map(|d| d.path.as_str()),
            Some("the_end")
        );
        assert!(method.guard.is_none());
    }

    #[test]
    fn a_guard_comes_between_the_return_type_and_the_row() {
        let module = parse_text(
            "namespace t\nentity Grunt : minecraft:zombie {\n  score hp\n  tag stunned\n  fn attack() -> int when hp > 0 && !stunned at this cost <= 12 { return 1 }\n}\n",
        )
        .unwrap_or_else(|d| panic!("{d:?}"));
        let Item::Entity(entity) = &module.items[0] else {
            panic!()
        };
        let method = &entity.methods[0];
        assert!(matches!(
            &method.guard,
            Some(Expr::Binary {
                op: BinaryOp::And,
                ..
            })
        ));
        assert_eq!(method.row.at, Some(AtSyntax::This));
        assert_eq!(method.cost.map(|(n, _)| n), Some(12));
        // A function without a guard prints as it did before guards
        // existed, since the build id hashes this text.
        let plain = parse_text("namespace t\nfn f() { }\n").unwrap_or_else(|d| panic!("{d:?}"));
        assert!(!format!("{:?}", plain.items[0]).contains("guard"));
        assert!(format!("{method:?}").contains("guard: Some("));
    }

    #[test]
    fn a_handler_has_no_guard() {
        let error = parse_text(
            "namespace t\nentity Grunt : minecraft:zombie {\n  score hp\n  on change hp when hp > 0 { }\n}\n",
        )
        .expect_err("a guard on a handler");
        assert!(format!("{error:?}").contains("a handler has no `when` guard"));
    }

    #[test]
    fn summon_is_a_constructor_only_for_declared_classes() {
        let source = "namespace t\nentity Boss : minecraft:zombie { }\nfn f() at {\nsummon Boss { kill @s }\nsummon Boss\nsummon zombie ~ ~ ~\n}\n";
        let module = parse_text(source).unwrap_or_else(|d| panic!("{d:?}"));
        let Item::Fn(function) = &module.items[1] else {
            panic!()
        };
        let stmts = &function.body.stmts;
        assert!(
            matches!(&stmts[0], Stmt::Summon { class, body: Some(_), .. } if class.name == "Boss")
        );
        assert!(matches!(&stmts[1], Stmt::Summon { body: None, .. }));
        assert_eq!(command(&stmts[2]), "summon zombie ~ ~ ~");
    }

    #[test]
    fn field_defaults_bindings_with_at_and_anchors() {
        let source = "namespace t\nentity Boss : minecraft:zombie {\n  score hp: int = 500\n  nbt data: float = 1.5\n  tag enraged\n}\nfn f() at {\nif let a = this.attacker at a { } else { }\nanchored eyes { }\n}\n";
        let module = parse_text(source).unwrap_or_else(|d| panic!("{d:?}"));
        let Item::Entity(entity) = &module.items[0] else {
            panic!()
        };
        assert!(matches!(&entity.fields[0].default, Some(Expr::Int(500, _))));
        assert!(matches!(&entity.fields[1].default, Some(Expr::Float(_, _))));
        assert!(entity.fields[2].default.is_none());
        let Item::Fn(function) = &module.items[1] else {
            panic!()
        };
        assert!(matches!(
            &function.body.stmts[0],
            Stmt::IfLet {
                at: true,
                otherwise: Some(_),
                ..
            }
        ));
        assert!(matches!(
            &function.body.stmts[1],
            Stmt::Anchored(Anchor::Eyes, _)
        ));
    }

    #[test]
    fn extern_items_take_a_tag_a_row_a_return_and_a_cost() {
        let module = parse_text(
            "namespace t\nextern fn #bs.math:sin() cost <= 18\nextern fn old_pack:boss/death_effects() as Boss at this cost <= 12\nextern fn other:compute() -> int\nextern fn my-pack:load() at in minecraft:the_nether\n",
        )
        .unwrap_or_else(|d| panic!("{d:?}"));
        let decls: Vec<&ExternDecl> = module
            .items
            .iter()
            .map(|item| match item {
                Item::Extern(decl) => decl,
                other => panic!("expected an extern, got {other:?}"),
            })
            .collect();
        assert!(decls[0].tag);
        assert_eq!(decls[0].id, "bs.math:sin");
        assert_eq!(decls[0].target(), "#bs.math:sin");
        assert_eq!(decls[0].cost.map(|(n, _)| n), Some(18));
        assert!(!decls[1].tag);
        assert_eq!(decls[1].id, "old_pack:boss/death_effects");
        assert_eq!(
            decls[1].row.this.as_ref().map(|i| i.name.as_str()),
            Some("Boss")
        );
        assert_eq!(decls[1].row.at, Some(AtSyntax::This));
        assert!(matches!(decls[2].ret, Some(TypeExpr::Named(ref t)) if t.name == "int"));
        assert!(decls[2].cost.is_none());
        // A keyword inside the path, a hyphen in the namespace.
        assert_eq!(decls[3].id, "my-pack:load");
        assert_eq!(decls[3].row.at, Some(AtSyntax::Some));
        assert!(decls[3].row.dim.is_some());

        let error = |text: &str| -> String {
            let errors = parse_text(&format!("namespace t\n{text}\n")).expect_err(text);
            errors
                .into_iter()
                .map(|d| d.message)
                .collect::<Vec<_>>()
                .join("\n")
        };
        assert!(error("extern fn ns:x() { }").contains("has no body"));
        assert!(error("extern fn ns:x() requires 1 > 0").contains("has no body"));
        assert!(error("extern fn ns:x() cost <= 3 cost <= 4").contains("has no body"));
        assert!(error("extern fn ns:x(n: int)").contains("takes no parameters"));
        assert!(error("extern fn x()").contains("not a function id"));
        assert!(error("extern fn Ns:x()").contains("not a function id"));
    }

    #[test]
    fn a_resource_call_is_a_statement_not_a_command() {
        let stmts = body(
            "#bs.math:sin()\nns:x()\nbs.raycast:run()\nx = ns:f()\nscore r = other:compute() + 1\nfunction ns:x\ntag:load()",
        );
        let callee = |stmt: &Stmt| -> (bool, String) {
            let expr = match stmt {
                Stmt::Expr(expr) => expr,
                Stmt::Assign { value, .. } => value,
                Stmt::Local { init, .. } => match init {
                    Expr::Binary { lhs, .. } => lhs,
                    other => other,
                },
                other => panic!("expected a call, got {other:?}"),
            };
            match expr {
                Expr::Call { callee, args, .. } if args.is_empty() => match &**callee {
                    Expr::Extern { tag, id, .. } => (*tag, id.clone()),
                    other => panic!("expected an extern callee, got {other:?}"),
                },
                other => panic!("expected a call, got {other:?}"),
            }
        };
        assert_eq!(callee(&stmts[0]), (true, "bs.math:sin".to_owned()));
        assert_eq!(callee(&stmts[1]), (false, "ns:x".to_owned()));
        assert_eq!(callee(&stmts[2]), (false, "bs.raycast:run".to_owned()));
        assert_eq!(callee(&stmts[3]), (false, "ns:f".to_owned()));
        assert_eq!(callee(&stmts[4]), (false, "other:compute".to_owned()));
        assert_eq!(command(&stmts[5]), "function ns:x");
        assert_eq!(callee(&stmts[6]), (false, "tag:load".to_owned()));
        // A namespace holds no `/` and no `..`: the call starts after them.
        let stmts = body("for i in 0..o:u() { }\nx = a/o:f()");
        let Stmt::ForRange { from, to, .. } = &stmts[0] else {
            panic!("a range loop, got {:?}", stmts[0])
        };
        assert!(matches!(from, Expr::Int(0, _)));
        assert!(
            matches!(to, Expr::Call { callee, .. } if matches!(&**callee, Expr::Extern { id, .. } if id == "o:u"))
        );
        let Stmt::Assign {
            value: Expr::Binary { lhs, rhs, .. },
            ..
        } = &stmts[1]
        else {
            panic!("a division, got {:?}", stmts[1])
        };
        assert!(matches!(&**lhs, Expr::Name(name) if name.name == "a"));
        assert!(
            matches!(&**rhs, Expr::Call { callee, .. } if matches!(&**callee, Expr::Extern { id, .. } if id == "o:f"))
        );
        // A comment pasted from an mcfunction still gets its help.
        let source = "namespace t\nfn f() {\n# bs.math:sin()\n}\n";
        let errors = parse_text(source).expect_err("a `#` comment");
        assert!(errors[0].help.as_deref().unwrap_or("").contains("`//`"));
    }

    #[test]
    fn fields_and_globals_bind_a_physical_name() {
        let source = "namespace t\nscore sin_x: int in \"$sin.x bs.in\" = 0\nscore g in \"bs.out\"\nentity Boss : minecraft:zombie {\n  score hp: int in \"boss_hp\" = 500\n  tag enraged in \"boss.enraged\"\n  score plain\n}\n";
        let module = parse_text(source).unwrap_or_else(|d| panic!("{d:?}"));
        let Item::Global(sin_x) = &module.items[0] else {
            panic!()
        };
        assert_eq!(
            sin_x.binding.as_ref().map(|(n, _)| n.as_str()),
            Some("$sin.x bs.in")
        );
        assert!(sin_x.init.is_some());
        let Item::Global(g) = &module.items[1] else {
            panic!()
        };
        assert_eq!(g.binding.as_ref().map(|(n, _)| n.as_str()), Some("bs.out"));
        let Item::Entity(entity) = &module.items[2] else {
            panic!()
        };
        assert_eq!(
            entity.fields[0].binding.as_ref().map(|(n, _)| n.as_str()),
            Some("boss_hp")
        );
        assert!(matches!(&entity.fields[0].default, Some(Expr::Int(500, _))));
        assert_eq!(
            entity.fields[1].binding.as_ref().map(|(n, _)| n.as_str()),
            Some("boss.enraged")
        );
        // An unbound field or global prints as it did before bindings
        // existed, since the build id hashes this text.
        assert!(!format!("{:?}", entity.fields[2]).contains("binding"));
        assert!(format!("{:?}", entity.fields[0]).contains("binding: Some("));
        let plain =
            parse_text("namespace t\nscore k: int = 0\n").unwrap_or_else(|d| panic!("{d:?}"));
        assert!(!format!("{:?}", plain.items[0]).contains("binding"));

        for text in ["entity B { nbt d: int in \"x\" }", "nbt d: int in \"x\""] {
            let errors = parse_text(&format!("namespace t\n{text}\n")).expect_err(text);
            assert!(
                errors[0].message.contains("no physical name"),
                "{text}: {errors:?}"
            );
        }
        let errors = parse_text("namespace t\nentity B { score hp in boss_hp }\n")
            .expect_err("an unquoted name");
        assert!(errors[0].message.contains("in quotes"));
    }

    #[test]
    fn command_results_are_the_right_side_of_an_assignment() {
        let stmts = body(
            "score t = result of time query gametime\nok = success of execute if entity @s[tag=x]; y = 1",
        );
        assert!(
            matches!(&stmts[0], Stmt::Local { init: Expr::CommandResult { success: false, command, .. }, .. } if command.text == "time query gametime")
        );
        assert!(
            matches!(&stmts[1], Stmt::Assign { value: Expr::CommandResult { success: true, command, .. }, .. } if command.text == "execute if entity @s[tag=x]")
        );
        assert!(matches!(&stmts[2], Stmt::Assign { .. }));
    }

    #[test]
    fn a_missing_namespace_parses_as_none() {
        // The loader decides whether a file may leave it out (spec 3.10);
        // the checker refuses a program without one.
        let module = parse_text("fn f() { }").unwrap_or_else(|d| panic!("{d:?}"));
        assert!(module.namespace.is_none());
        assert_eq!(module.items.len(), 1);
    }

    #[test]
    fn imports_come_first_and_name_a_file() {
        let module =
            parse_text("namespace t\nimport \"waves\"\nimport \"lib/zone.seam\"\nscore a: int\n")
                .unwrap_or_else(|d| panic!("{d:?}"));
        let paths: Vec<&str> = module
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Import(decl) => Some(decl.path.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(paths, ["waves", "lib/zone.seam"]);
        let messages: Vec<String> = match parse_text("namespace t\nscore a: int\nimport \"x\"\n") {
            Ok(_) => Vec::new(),
            Err(diagnostics) => diagnostics.into_iter().map(|d| d.message).collect(),
        };
        assert!(
            messages
                .iter()
                .any(|m| m.contains("`import` goes at the top of the file")),
            "{messages:?}"
        );
    }

    #[test]
    fn errors_recover_at_the_next_line() {
        let messages = errors("x = \ny = 2\nz = (\nw = 3");
        assert_eq!(messages.len(), 2, "{messages:?}");
    }

    #[test]
    fn bad_assignment_targets_are_rejected() {
        let messages = errors("f() = 1");
        assert_eq!(
            messages,
            vec!["cannot assign to this expression".to_owned()]
        );
    }

    #[test]
    fn a_trailing_comment_ends_a_command_but_a_url_does_not() {
        // #84: ` //` after whitespace at depth 0 outside quotes starts a comment.
        let stmts = body(
            "effect give @s minecraft:speed 5 1 true // dash buff\ntellraw @a {\"text\":\"https://example.com/x\",\"color\":\"red\"} // link\nsay 'it''s // not a comment'\ntellraw @a [\"a //b\"]  //   c\n",
        );
        let texts: Vec<&str> = stmts
            .iter()
            .map(|stmt| match stmt {
                Stmt::Command(command, _) => command.text.as_str(),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(
            texts,
            [
                "effect give @s minecraft:speed 5 1 true",
                "tellraw @a {\"text\":\"https://example.com/x\",\"color\":\"red\"}",
                "say 'it''s // not a comment'",
                "tellraw @a [\"a //b\"]",
            ]
        );
    }

    #[test]
    fn a_point_key_takes_a_constant_expression() {
        // #88: `x = X0 + 16` reads as `x == X0 + 16`; `x = 0` stays a value.
        let stmts = body("let q = @e[x = X0 + 16, y = 64, z = -32, dx = 15.5, limit = 1]");
        let Stmt::Let {
            init: Expr::Selector { args, .. },
            ..
        } = &stmts[0]
        else {
            panic!("{:?}", stmts[0]);
        };
        assert!(
            matches!(&args[0], SelectorArg::Compare { key, op: BinaryOp::Eq, .. } if key.name == "x")
        );
        assert!(
            matches!(&args[1], SelectorArg::Vanilla { key, value: SelValue::Int(64) } if key.name == "y")
        );
        assert!(
            matches!(&args[2], SelectorArg::Vanilla { key, value: SelValue::Int(-32) } if key.name == "z")
        );
        assert!(
            matches!(&args[3], SelectorArg::Vanilla { key, value: SelValue::Float(f) } if key.name == "dx" && *f == 15.5)
        );
        assert!(
            matches!(&args[4], SelectorArg::Vanilla { key, value: SelValue::Int(1) } if key.name == "limit")
        );
    }

    #[test]
    fn const_if_and_const_for_are_statements_of_their_own() {
        // #18: `const` before `if` or `for` makes the statement compile-time;
        // before a name it is still a local.
        let stmts = body(
            "const k = 1\nconst for i in 0..k { }\nconst if k == 1 { } else if k == 2 { } else { }",
        );
        assert!(
            matches!(&stmts[0], Stmt::Local { location: Location::Const, name, .. } if name.name == "k")
        );
        assert!(
            matches!(&stmts[1], Stmt::ConstFor { name, from: Expr::Int(0, _), to: Expr::Name(to), .. } if name.name == "i" && to.name == "k")
        );
        let Stmt::ConstIf {
            otherwise: Some(otherwise),
            ..
        } = &stmts[2]
        else {
            panic!("{:?}", stmts[2]);
        };
        // `const` covers the whole chain.
        assert!(matches!(
            otherwise.stmts.as_slice(),
            [Stmt::ConstIf {
                otherwise: Some(_),
                ..
            }]
        ));
        // A plain `else if` after a plain `if` stays a run-time `if`.
        let stmts = body("if true { } else if false { }");
        let Stmt::If {
            otherwise: Some(otherwise),
            ..
        } = &stmts[0]
        else {
            panic!("{:?}", stmts[0]);
        };
        assert!(matches!(otherwise.stmts.as_slice(), [Stmt::If { .. }]));
    }

    #[test]
    fn a_const_for_runs_over_a_range() {
        let messages = errors("const for b in @e { }");
        assert!(
            messages
                .iter()
                .any(|m| m.contains("a `const for` runs over a range `a..b`")),
            "{messages:?}"
        );
        let messages = errors("const if let b = this.attacker { }");
        assert!(
            messages
                .iter()
                .any(|m| m.contains("`const if let` does not exist")),
            "{messages:?}"
        );
    }

    #[test]
    fn every_is_an_entry_with_a_time_and_a_word_otherwise() {
        let module = parse_text(
            "namespace t\nevery 1s { }\nevery 7t { }\nfn f(every: int) { score n = every }\n",
        )
        .unwrap_or_else(|d| panic!("{d:?}"));
        assert!(matches!(&module.items[0], Item::Every(20, ..)));
        assert!(matches!(&module.items[1], Item::Every(7, ..)));
        assert!(matches!(&module.items[2], Item::Fn(_)));
    }

    #[test]
    fn sweep_is_an_item_with_a_period_and_a_grace_and_a_word_otherwise() {
        let module = parse_text(
            "namespace t\nsweep every 1d\nsweep every 20t grace 1d\nfn f(sweep: int) { score n = sweep }\n",
        )
        .unwrap_or_else(|d| panic!("{d:?}"));
        assert!(matches!(
            &module.items[0],
            Item::Sweep(SweepDecl {
                period: (24_000, _),
                grace: None,
                ..
            })
        ));
        assert!(matches!(
            &module.items[1],
            Item::Sweep(SweepDecl {
                period: (20, _),
                grace: Some((24_000, _)),
                ..
            })
        ));
        assert!(matches!(&module.items[2], Item::Fn(_)));
        let failed = parse_text("namespace t\nsweep every 1d grace\n").unwrap_err();
        assert!(failed[0].message.contains("the grace"), "{failed:?}");
    }

    #[test]
    fn poll_every_follows_the_row_of_a_function() {
        let module = parse_text(
            "namespace t\nasync fn f() as Entity at this poll every 5s cost <= 9 { await 1t }\nfn poll(every: int) { }\nasync fn g() { }\n",
        )
        .unwrap_or_else(|d| panic!("{d:?}"));
        let Item::Fn(f) = &module.items[0] else {
            panic!("{:?}", module.items[0]);
        };
        assert!(matches!(f.poll, Some((100, _))));
        assert!(f.cost.is_some());
        let Item::Fn(g) = &module.items[2] else {
            panic!("{:?}", module.items[2]);
        };
        assert!(g.poll.is_none());
        // Only a function with `poll every` prints the field: the build id
        // of every other program stays (D49).
        assert!(format!("{f:?}").contains("poll: Some"));
        assert!(!format!("{g:?}").contains("poll"));
    }

    #[test]
    fn an_on_change_becomes_an_item_after_its_entity() {
        let module = parse_text(
            "namespace t\nentity G : minecraft:zombie {\n  score hp: int\n  on change hp at this cost <= 3 { }\n  fn f() { }\n  on change hp { }\n}\nfn on(change: int) { }\n",
        )
        .unwrap_or_else(|d| panic!("{d:?}"));
        assert!(matches!(&module.items[0], Item::Entity(g) if g.methods.len() == 1));
        let Item::Handler(first) = &module.items[1] else {
            panic!("{:?}", module.items[1]);
        };
        assert_eq!(first.class.name, "G");
        assert!(matches!(&first.filter, Some(HandlerFilter::Change(f)) if f.name == "hp"));
        assert!(first.at_this && first.cost.is_some());
        assert!(matches!(&module.items[2], Item::Handler(_)));
        assert!(matches!(&module.items[3], Item::Fn(_)));
        let messages: Vec<String> = match parse_text("namespace t\non change hp { }\n") {
            Ok(_) => Vec::new(),
            Err(d) => d.into_iter().map(|d| d.message).collect(),
        };
        assert!(
            messages
                .iter()
                .any(|m| m.contains("goes inside the `entity`")),
            "{messages:?}"
        );
    }

    #[test]
    fn scanned_handlers_take_a_criterion_or_a_trigger() {
        let module = parse_text(
            "namespace t\non Player.stat minecraft.custom:minecraft.jump at this { }\non Player.stat deathCount cost <= 2 { }\non trigger ready { }\non trigger menu(choice: int) at this cost <= 4 { }\nfn on(trigger: int) { }\n",
        )
        .unwrap_or_else(|d| panic!("{d:?}"));
        let handlers: Vec<&HandlerDecl> = module
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Handler(decl) => Some(decl),
                _ => None,
            })
            .collect();
        assert_eq!(handlers.len(), 4);
        assert!(
            matches!(&handlers[0].filter, Some(HandlerFilter::Criterion(text, _)) if text == "minecraft.custom:minecraft.jump")
        );
        assert!(handlers[0].at_this);
        assert!(
            matches!(&handlers[1].filter, Some(HandlerFilter::Criterion(text, _)) if text == "deathCount")
        );
        assert_eq!(handlers[1].cost.map(|(n, _)| n), Some(2));
        assert_eq!(handlers[2].class.name, "Player");
        assert_eq!(handlers[2].event.name, "trigger");
        assert!(
            matches!(&handlers[2].filter, Some(HandlerFilter::Trigger { name, param: None }) if name.name == "ready")
        );
        assert!(
            matches!(&handlers[3].filter, Some(HandlerFilter::Trigger { name, param: Some(p) }) if name.name == "menu" && p.name.name == "choice")
        );
        assert!(handlers[3].at_this && handlers[3].cost.is_some());
        let messages: Vec<String> = match parse_text("namespace t\non Player.stat { }\n") {
            Ok(_) => Vec::new(),
            Err(d) => d.into_iter().map(|d| d.message).collect(),
        };
        assert!(
            messages
                .iter()
                .any(|m| m.contains("the criterion of the stat")),
            "{messages:?}"
        );
    }

    #[test]
    fn handlers_take_their_filters_and_at_most_a_cost() {
        let module = parse_text(
            "namespace t\non Player.kill of Zombie at this cost <= 12 { }\non Player.killed by Zombie { }\non Player.consume minecraft:golden_apple { }\non Player.place #minecraft:logs { }\non Player.inventory { }\non Hero.dimension minecraft:the_nether { }\non Player.advancement minecraft:using_item `{\"item\": {}}` at this { }\non Player.advancement minecraft:shot_crossbow { }\n",
        )
        .unwrap_or_else(|d| panic!("{d:?}"));
        let handlers: Vec<&HandlerDecl> = module
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Handler(decl) => Some(decl),
                _ => None,
            })
            .collect();
        assert_eq!(handlers.len(), 8);
        assert!(matches!(&handlers[0].filter, Some(HandlerFilter::Of(c)) if c.name == "Zombie"));
        assert!(handlers[0].at_this && handlers[0].cost.map(|(n, _)| n) == Some(12));
        assert!(matches!(&handlers[1].filter, Some(HandlerFilter::By(c)) if c.name == "Zombie"));
        assert!(
            matches!(&handlers[2].filter, Some(HandlerFilter::Resource(r)) if r.render() == "minecraft:golden_apple")
        );
        assert!(
            matches!(&handlers[3].filter, Some(HandlerFilter::Tag(r)) if r.render() == "minecraft:logs")
        );
        assert!(handlers[4].filter.is_none());
        assert_eq!(handlers[5].class.name, "Hero");
        assert!(matches!(
            &handlers[6].filter,
            Some(HandlerFilter::Advancement { trigger, conditions: Some((json, _)) })
                if trigger.render() == "minecraft:using_item" && json.contains("item")
        ));
        assert!(matches!(
            &handlers[7].filter,
            Some(HandlerFilter::Advancement {
                conditions: None,
                ..
            })
        ));
        let messages: Vec<String> =
            match parse_text("namespace t\non Player.kill of Zombie at { }\n") {
                Ok(_) => Vec::new(),
                Err(d) => d.into_iter().map(|d| d.message).collect(),
            };
        assert!(
            messages.iter().any(|m| m.contains("row is fixed")),
            "{messages:?}"
        );
        let messages: Vec<String> =
            match parse_text("namespace t\non Player.kill of Zombie requires hp > 0 { }\n") {
                Ok(_) => Vec::new(),
                Err(d) => d.into_iter().map(|d| d.message).collect(),
            };
        assert!(
            messages.iter().any(|m| m.contains("only `cost <= N`")),
            "{messages:?}"
        );
    }
}
