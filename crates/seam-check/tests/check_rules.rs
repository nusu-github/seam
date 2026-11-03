//! The rules of `docs/spec.md` 3.2 to 3.8, one scenario each: the checker
//! must reject the program with the expected message, or accept it.

use seam_base::diag;
use seam_base::source::SourceFile;
use seam_check::check;
use seam_syntax::parser::parse;

const BOSS: &str = "namespace t\nentity Boss : minecraft:zombie {\n  score hp: int = 100\n  tag enraged\n  fn hit(dmg: int) { hp = hp - dmg }\n  fn burst() at this { particle minecraft:flame ~ ~1 ~ 1 1 1 0 1 }\n  async fn phase2() { await 1t }\n}\n";

fn messages(body: &str) -> Vec<String> {
    let source = format!("{BOSS}{body}");
    let file = SourceFile::new("t.seam", source);
    let module = parse(&file).unwrap_or_else(|d| panic!("parse: {}", diag::render(&file, &d)));
    match check(&module) {
        Ok(_) => Vec::new(),
        Err(diagnostics) => diagnostics.into_iter().map(|d| d.message).collect(),
    }
}

fn rendered(body: &str) -> String {
    let source = format!("{BOSS}{body}");
    let file = SourceFile::new("t.seam", source);
    let module = parse(&file).unwrap_or_else(|d| panic!("parse: {}", diag::render(&file, &d)));
    match check(&module) {
        Ok(_) => String::new(),
        Err(diagnostics) => diag::render(&file, &diagnostics),
    }
}

fn accepts(body: &str) {
    let messages = messages(body);
    assert!(messages.is_empty(), "unexpected errors: {messages:?}");
}

fn rejects(body: &str, expected: &str) {
    let messages = messages(body);
    assert!(
        messages.iter().any(|m| m.contains(expected)),
        "expected a message containing {expected:?}, got {messages:?}"
    );
}

#[test]
fn tick_cannot_call_a_function_that_needs_a_position() {
    let output = rendered(
        "fn pulse() at { for b in @e[Boss, distance <= 10] { b.hit(5) } }\ntick { pulse() }\n",
    );
    assert!(
        output.contains("error: `pulse` requires a position, but `tick` has none"),
        "{output}"
    );
    assert!(
        output.contains("note: `pulse` declares `at` in its signature"),
        "{output}"
    );
    assert!(
        output.contains("help: give it one: `for p in @a at p { pulse() }`"),
        "{output}"
    );
    accepts(
        "fn pulse() at { for b in @e[Boss, distance <= 10] { b.hit(5) } }\ntick { for p in @a at p { pulse() } }\n",
    );
}

#[test]
fn a_fork_provides_the_executor_but_not_its_position() {
    rejects(
        "fn f() at { for b in @e[Boss] { b.burst() } }\n",
        "`burst` requires the executor's own position, but the position here belongs to something else",
    );
    accepts("fn f() at { for b in @e[Boss] at b { b.burst() } }\n");
    accepts("fn f() { for b in @e[Boss] at b { b.burst() } }\n");
}

#[test]
fn methods_resolve_fields_and_this() {
    accepts("entity Elite : Boss { fn rage() { enraged = true; hit(1); this.hp = 3 } }\n");
    rejects("fn f() { hp = 1 }\n", "unknown name `hp`");
    rejects(
        "fn f() { this.hp = 1 }\n",
        "`this` needs an executor, but `f` has none",
    );
    rejects(
        "fn f() as Player { this.hp = 1 }\n",
        "`Player` has no field `hp`",
    );
    rejects(
        "fn f() as Boss { enraged = 3 }\n",
        "cannot assign `int` to a `bool`",
    );
}

#[test]
fn values_have_locations_and_types() {
    rejects(
        "fn f() { score x = 1.5 }\n",
        "`float` cannot live in a `score`",
    );
    accepts("fn f() { nbt x = 1.5; nbt y = x * 2.0; score z = int(y) }\n");
    rejects(
        "fn f() { score x = 1 + 1.5 }\n",
        "`+` cannot combine `int` and `float`",
    );
    rejects(
        "fn f() { const k = count(@e[Boss]) }\n",
        "a `const` needs a constant initializer",
    );
    rejects(
        "fn f() { const k = 1; k = 2 }\n",
        "`k` is a constant and cannot be assigned",
    );
    rejects(
        "fn f() { let q = @e[Boss]; q = @a }\n",
        "names a world-side value and cannot be assigned",
    );
    rejects(
        "fn f() { let x = 1 + 1 }\n",
        "`let` names a world-side value",
    );
    rejects(
        "fn f() { if 1 { } }\n",
        "`if` needs `bool`, but this is `int`",
    );
    rejects("fn f(b: Boss) { }\n", "parameter `b` cannot be an entity");
    rejects(
        "fn f() -> float { return 1 }\n",
        "the return value needs `float`, but this is `int`",
    );
    accepts("fn f() -> float { return 1.5 }\n");
    rejects(
        "fn f() -> Boss { return 1 }\n",
        "a function returns a value, not an entity",
    );
}

#[test]
fn multiplicity_is_checked() {
    rejects(
        "fn f() as Boss { if let b = @e[Boss] { } }\n",
        "`if let` binds zero or one entity, but this is a query",
    );
    accepts("fn f() at { if let b = @e[Boss, limit = 1] { b.hit(1) } }\n");
    rejects(
        "fn f() { for b in @p { } }\n",
        "`for` iterates a query, but this is zero or one entity",
    );
    rejects(
        "fn f() { score n = @e[Boss].hp }\n",
        "cannot read `hp` of a query",
    );
    accepts("fn f() as Boss { if let a = this.attacker { let o = a.owner } }\n");
    rejects(
        "fn f() { if let a = this.attacker { } }\n",
        "`this` needs an executor",
    );
}

#[test]
fn selectors_need_positions_and_known_arguments() {
    rejects(
        "fn f() { score n = count(@e[Boss, distance <= 10]) }\n",
        "this selector needs a position, but `f` has none",
    );
    accepts(
        "fn f() at { score n = count(@e[Boss, distance <= 10, enraged, !enraged, hp <= 5, limit = 2]) }\n",
    );
    rejects(
        "fn f() { score n = count(@e[Boss, distance < 10]) }\n",
        "`<` and `>` are not available on `distance`",
    );
    rejects(
        "fn f() { score n = count(@e[Boss, hp != 5]) }\n",
        "`!=` is not available on scores",
    );
    rejects(
        "fn f() { score n = count(@e[Boss, flying]) }\n",
        "`flying` is neither a class nor a tag field of `Boss`",
    );
    rejects(
        "fn f() { score n = count(@e[Boss, enraged <= 1]) }\n",
        "`enraged` is a tag",
    );
    rejects(
        "fn f() { score n = count(@e[Boss, bogus = 1]) }\n",
        "unknown selector argument `bogus`",
    );
    rejects(
        "fn f() { kill @s }\n",
        "`kill @s` needs an executor, but `f` has none",
    );
    rejects(
        "fn f() as Boss { tp @s ~ ~1 ~ }\n",
        "`tp @s ~ ~1 ~` needs a position, but `f` has none",
    );
    accepts("fn f() as Boss at this { tp @s ~ ~1 ~ }\n");
}

#[test]
fn a_raw_selector_and_a_seam_selector_need_a_position_for_the_same_reason() {
    // #197: the reasons come from seam-mc, one per fact.
    use seam_mc::selector::{EXTENT_NEEDS_POSITION, NEAREST_NEEDS_POSITION, SORT_NEEDS_POSITION};
    let note = |body: &str| {
        let file = SourceFile::new("t.seam", format!("{BOSS}{body}"));
        let module = parse(&file).unwrap_or_else(|d| panic!("parse: {}", diag::render(&file, &d)));
        let diagnostics = check(&module).err().unwrap_or_default();
        let notes: Vec<String> = diagnostics
            .into_iter()
            .filter(|d| d.message.contains("needs a position"))
            .flat_map(|d| d.notes)
            .collect();
        notes
    };
    for (seam, raw, reason) in [
        ("@p", "@p", NEAREST_NEEDS_POSITION),
        ("@n", "@n", NEAREST_NEEDS_POSITION),
        (
            "@e[sort = nearest]",
            "@e[sort=nearest]",
            SORT_NEEDS_POSITION,
        ),
        (
            "@e[sort = furthest]",
            "@e[sort=furthest]",
            SORT_NEEDS_POSITION,
        ),
        (
            "@e[distance <= 5]",
            "@e[distance=..5]",
            EXTENT_NEEDS_POSITION,
        ),
    ] {
        assert_eq!(
            note(&format!("fn f() {{ score n = count({seam}) }}\n")),
            [reason]
        );
        assert_eq!(note(&format!("fn f() {{ kill {raw} }}\n")), [reason]);
    }
    accepts("fn f() { score n = count(@e[x = 0, y = 0, z = 0, distance <= 5]) }\n");
    accepts("fn f() { kill @e[x=0,y=0,z=0,distance=..5] }\n");
}

#[test]
fn coroutines_follow_the_async_rules() {
    rejects(
        "fn f() { await 1t }\n",
        "`await` is only allowed in an `async fn`",
    );
    rejects(
        "async fn f() as Boss { for b in @e[Boss] { await 1t } }\n",
        "`await` is only allowed where `this` is the coroutine's owner",
    );
    rejects(
        "async fn f() as Boss { at this { await 1t } }\n",
        "`await` cannot be inside `at this`",
    );
    rejects(
        "fn f() as Boss { phase2() }\n",
        "`phase2` is async and cannot be called directly",
    );
    rejects(
        "fn f() as Boss { start hit(1) }\n",
        "`start` needs an async function",
    );
    accepts("fn f() as Boss { start phase2(); cancel phase2() }\n");
    rejects(
        "async fn f() as Boss at { }\n",
        "an async function cannot require a bare `at` or `in`",
    );
    rejects(
        "async fn f() as Boss ensures true { }\n",
        "an async function cannot have `ensures`",
    );
    accepts("async fn f() as Boss { await 1t; burst(); await until hp == 0 }\n");
    rejects(
        "async fn f() as Boss { burst() }\n",
        "`burst` requires the executor's own position, but `f` has none",
    );
}

#[test]
fn contracts_and_returns() {
    accepts(
        "fn f(x: int) -> int requires x > 0 ensures result >= 0 && result == old(x) { return x }\n",
    );
    rejects(
        "fn f() { score y = old(1) }\n",
        "`old` is only allowed in `ensures`",
    );
    rejects(
        "fn f() ensures result == 1 { }\n",
        "`f` returns nothing, so there is no `result`",
    );
    rejects(
        "fn f() -> int { for b in @e[Boss] { return 1 } }\n",
        "`return` cannot leave a fork",
    );
    rejects(
        "fn f() -> int { return }\n",
        "`f` returns `int`, so `return` needs a value",
    );
    rejects("fn f() { return 1 }\n", "`f` returns nothing");
    rejects("fn f() requires 1 { }\n", "`requires` needs `bool`");
}

#[test]
fn summon_needs_a_position_and_a_vanilla_type() {
    rejects(
        "fn f() { summon Boss }\n",
        "`summon` needs a position, but `f` has none",
    );
    accepts("fn f() at { summon Boss { hp = 5; enraged = true; burst() } }\n");
    rejects(
        "entity Marker { }\nfn f() at { summon Marker }\n",
        "`Marker` has no vanilla entity type to summon",
    );
    rejects(
        "fn f() at { summon Boss { return } }\n",
        "`return` cannot leave a fork",
    );
}

#[test]
fn declarations_are_checked_once() {
    rejects("fn f() { }\nfn f() { }\n", "`f` is already declared");
    rejects(
        "entity A : B { }\nentity B : A { }\n",
        "inherits from itself",
    );
    rejects("fn count() { }\n", "`count` is a built-in function");
    rejects(
        "entity X : minecraft:zombie { nbt data: Boss }\n",
        "an `nbt` field holds a value, not an entity",
    );
    rejects(
        "score g: float\n",
        "a `score` holds an `int`, a `bool` or an enum",
    );
    rejects(
        "const K: int = 1.5\n",
        "`K` is declared `int`, but the initializer is `float`",
    );
    accepts("const K = 2 * 3\nscore g: int = K\nfn f() { g = K + 1 }\n");
}

#[test]
fn a_run_time_value_in_a_plain_string_field_of_a_component_is_an_error() {
    // #127: 26.3 reads `text` as a string, so the array of a splice does
    // not parse there.
    rejects(
        "score hp: int\nfn f() { tellraw @a {\"text\":\"x ${hp}\"} }\n",
        "a run-time value cannot be spliced into this string of a text component",
    );
    rejects(
        "score hp: int\nfn f() { tellraw @a [\"\",{\"text\":\"a\",\"color\":\"${hp}\"}] }\n",
        "a run-time value cannot be spliced into this string of a text component",
    );
    accepts(
        "score hp: int\nfn f() { tellraw @a [\"\",\"x ${hp}\",{\"text\":\"a\",\"extra\":[\"${hp}\"]}] }\n",
    );
}

#[test]
fn a_string_constant_with_a_space_is_one_component_only_in_component_position() {
    // #129: a component argument reads it as a string; another argument
    // reads its words as they stand.
    accepts("const S = \"hello world\"\nfn f() { tellraw @a ${S} }\n");
    rejects(
        "const S = \"hello world\"\nfn f() { data modify storage t:x a set value ${S} }\n",
        "`world` is left over",
    );
}

#[test]
fn cancel_names_the_coroutine_and_needs_no_arguments() {
    // #138: an owner has at most one instance, so the name is enough.
    let program = "entity Elite : Boss {\n  async fn rage(n: int) { await 1t }\n}\n";
    accepts(&format!("{program}fn f() as Elite {{ cancel rage }}\n"));
    accepts(&format!(
        "{program}fn f() {{ for b in @e[Elite] {{ cancel b.rage }} }}\n"
    ));
    rejects(
        &format!("{program}fn f() as Elite {{ cancel hit }}\n"),
        "`cancel` needs an async function, but `hit` is not async",
    );
    rejects("fn f() { cancel nothing }\n", "unknown function `nothing`");
    let source = format!("{BOSS}{program}fn f() as Elite {{ cancel rage(5) }}\n");
    let file = SourceFile::new("t.seam", source);
    let checked = check(&parse(&file).unwrap()).unwrap();
    let warnings: Vec<String> = checked.warnings.into_iter().map(|d| d.message).collect();
    assert_eq!(warnings, ["`cancel` does not use the arguments of `rage`"]);
}

#[test]
fn a_bare_at_on_a_method_is_a_warning() {
    let source = format!("{BOSS}entity Elite : Boss {{ fn aura() at {{ }} }}\n");
    let file = SourceFile::new("t.seam", source);
    let module = parse(&file).unwrap();
    let checked = check(&module).unwrap();
    assert_eq!(checked.warnings.len(), 1);
    assert!(
        checked.warnings[0]
            .message
            .contains("a method usually means `at this`")
    );
}

#[test]
fn a_function_with_a_return_type_returns_on_every_path() {
    rejects(
        "fn f(x: int) -> int { if x > 0 { return 1 } }\n",
        "not every path ends in `return`",
    );
    accepts("fn f(x: int) -> int { if x > 0 { return 1 } else { return 0 } }\n");
    accepts("fn f(x: int) -> int { if x > 0 { return 1 }\n return 0 }\n");
}

#[test]
fn moving_to_an_entity_forgets_the_dimension() {
    // `execute at` moves the dimension to the entity's, wherever it is.
    rejects(
        "fn n() in minecraft:the_nether {}\nfn f() at in minecraft:the_nether { for b in @e[Boss] at b { n() } }\n",
        "requires dimension `minecraft:the_nether`, but the dimension is not known",
    );
    accepts(
        "fn n() in minecraft:the_nether {}\nfn f() at in minecraft:the_nether { for b in @e[Boss] { n() } }\n",
    );
    accepts(
        "fn n() in minecraft:the_nether {}\nfn f() at in minecraft:the_nether { positioned 0 64 0 { n() } }\n",
    );
}

#[test]
fn a_bounded_query_keeps_the_dimension_across_at() {
    // A selector with `distance`, `dx`/`dy`/`dz` or `x`/`y`/`z` matches only
    // entities in the execution dimension (2.2), so `at b` stays in it.
    accepts(
        "fn n() in minecraft:the_nether {}\nfn f() at in minecraft:the_nether { for b in @e[Boss, distance <= 10] at b { n() } }\n",
    );
    accepts(
        "fn n() in minecraft:the_nether {}\nfn f() at in minecraft:the_nether { for b in @e[Boss, 5 <= distance <= 10] at b { n() } }\n",
    );
    accepts(
        "fn n() in minecraft:the_nether {}\nfn f() at in minecraft:the_nether { if let b = @e[Boss, distance <= 10, limit = 1] at b { n() } }\n",
    );
    accepts(
        "fn n() in minecraft:the_nether {}\nfn f() at in minecraft:the_nether { for b in @e[Boss, dx = 4] at b { n() } }\n",
    );
    accepts(
        "fn n() in minecraft:the_nether {}\nfn f() in minecraft:the_nether { for b in @e[Boss, x = 0, y = 64, z = 0, dx = 4] at b { n() } }\n",
    );
    // A relation and an unbounded query may lead anywhere.
    rejects(
        "fn n() in minecraft:the_nether {}\nfn f() as Boss at in minecraft:the_nether { if let a = this.attacker at a { n() } }\n",
        "requires dimension `minecraft:the_nether`, but the dimension is not known",
    );
    rejects(
        "fn n() in minecraft:the_nether {}\nfn f() at in minecraft:the_nether { for b in @e[Boss, sort = nearest, limit = 1] at b { n() } }\n",
        "requires dimension `minecraft:the_nether`, but the dimension is not known",
    );
    // An unknown dimension stays unknown.
    rejects(
        "fn n() in minecraft:the_nether {}\nfn f() at { for b in @e[Boss, distance <= 10] at b { n() } }\n",
        "requires dimension `minecraft:the_nether`, but the dimension is not known",
    );
}

#[test]
fn commands_that_default_to_the_executor_need_one() {
    rejects("fn f() { kill }\n", "needs an executor");
    rejects("fn f() { summon zombie }\n", "needs a position");
    accepts("fn f() as Boss { kill }\n");
    accepts("fn f() at { summon zombie }\n");
}

#[test]
fn an_execute_prefix_provides_its_own_context() {
    // The four correct programs of #45.
    accepts("fn f() { execute as @e[type=zombie] run kill @s }\n");
    accepts("fn f() { execute positioned 0 0 0 run setblock ~ ~ ~ minecraft:stone }\n");
    accepts("fn f() { tellraw @a \"~ @s\" }\n");
    accepts("fn f() { execute as @e[type=zombie] at @s run setblock ~ ~ ~ minecraft:stone }\n");
    // What the prefix needs itself is still needed from the function.
    rejects(
        "fn f() { execute as @e[distance=..5] run say hi }\n",
        "needs a position, but `f` has none",
    );
    rejects(
        "fn f() { execute if entity @s run say hi }\n",
        "needs an executor, but `f` has none",
    );
    rejects(
        "fn f() { execute at @s run setblock ~ ~ ~ minecraft:stone }\n",
        "needs an executor, but `f` has none",
    );
    accepts("fn f() as Boss { execute at @s run setblock ~ ~ ~ minecraft:stone }\n");
    // A text component that names the executor resolves it.
    rejects(
        "fn f() { tellraw @a {\"selector\":\"@s\"} }\n",
        "needs an executor, but `f` has none",
    );
    // In a single-quoted SNBT string as well (#246).
    rejects(
        "fn f() { tellraw @a {selector:'@s'} }\n",
        "needs an executor, but `f` has none",
    );
    accepts("fn f() { tellraw @a {text:'@s'} }\n");
    // The label points at the word that raised the requirement.
    let output = rendered("fn f() { execute as @e[type=zombie] run tp @s ~ ~1 ~ }\n");
    assert!(
        output.contains("needs a position, but `f` has none"),
        "{output}"
    );
    assert!(output.contains("^ "), "{output}");
    assert!(!output.contains("^^^^^^^^^^"), "{output}");
}

#[test]
fn loop_exits_follow_the_rules() {
    accepts("score n: int\nfn f() { for i in 0..3 { if i == 1 { continue }\n n += i } }\n");
    accepts("score n: int\nfn f() { while n > 0 { n -= 1\n if n == 2 { break } } }\n");
    accepts("fn f() { for b in @e[Boss] { if b.hp == 0 { continue }\n b.hit(1) } }\n");
    rejects(
        "fn f() { break }\n",
        "`break` is only allowed inside a loop",
    );
    rejects(
        "fn f() { continue }\n",
        "`continue` is only allowed inside a loop",
    );
    rejects(
        "fn f() { for b in @e[Boss] { break } }\n",
        "`break` cannot stop a fork",
    );
    rejects(
        "entity Imp : minecraft:zombie {\n  async fn run() { for i in 0..3 { await 1t\n if i == 1 { continue } } }\n}\n",
        "`continue` is not supported in a loop that awaits",
    );
}

#[test]
fn an_if_let_body_may_return_but_not_await() {
    accepts("fn f() as Boss { if let a = this.attacker { return } }\n");
    rejects(
        "fn f() { for b in @e[Boss] { return } }\n",
        "`return` cannot leave a fork",
    );
    rejects(
        "entity Imp : minecraft:zombie {\n  async fn run() { if let a = this.attacker { await 1t } }\n}\n",
        "`await` is only allowed where `this` is the coroutine's owner",
    );
}

#[test]
fn attach_needs_an_executor_of_the_vanilla_type() {
    let adventurer = "entity Adventurer : Player {\n  score mana: int = 100\n}\n";
    accepts(&format!(
        "{adventurer}fn f() {{ for p in @a {{ attach Adventurer {{ mana = 5 }} }} }}\n"
    ));
    accepts(&format!(
        "{adventurer}fn f() {{ for p in @a {{ attach Adventurer\n detach Adventurer }} }}\n"
    ));
    accepts("entity Elite : Boss {}\nfn f() as Boss { attach Elite }\n");
    rejects(
        &format!("{adventurer}fn f() {{ attach Adventurer }}\n"),
        "`attach` needs an executor, but `f` has none",
    );
    rejects(
        &format!("{adventurer}fn f() as Boss {{ attach Adventurer }}\n"),
        "`attach Adventurer` can never apply",
    );
    rejects(
        "fn f() as Boss { attach Nothing }\n",
        "unknown entity class `Nothing`",
    );
    rejects(
        "entity Abstract {}\nfn f() as Boss { attach Abstract }\n",
        "has no vanilla entity type to match",
    );
}

#[test]
fn relations_narrow_to_a_class() {
    accepts("fn f() as Boss { if let p = this.attacker[Player] { kill @s } }\n");
    accepts("fn f() as Boss { if let b = this.attacker[Boss] { b.hit(1) } }\n");
    rejects(
        "fn f() as Boss { if let b = this[Boss] { kill @s } }\n",
        "narrows a relation, but this is `Boss`",
    );
    rejects(
        "fn f() as Boss { if let p = this.attacker[Player] { p.hit(1) } }\n",
        "has no method `hit`",
    );
}

#[test]
fn command_splices_are_expressions() {
    accepts(
        "const K = 7\nfn f(x: int) as Boss { scoreboard players set #a t.seam ${K}\n scoreboard players operation #a t.seam = ${x + hp} }\n",
    );
    // A place where the command wants a value is what the game would reject
    // (#13): the splice is named, not its placeholder.
    rejects(
        "fn f(x: int) as Boss { scoreboard players set #a t.seam ${x + hp} }\n",
        "`${x + hp}` is not an integer, which <score> takes",
    );
    rejects(
        "fn f() { scoreboard players set #a t.seam ${nothing} }\n",
        "unknown name `nothing`",
    );
    rejects(
        "fn f() { scoreboard players set #a t.seam ${hp} }\n",
        "unknown name `hp`",
    );
    rejects(
        "fn f() as Boss { say ${hit(1)} }\n",
        "this call returns nothing, so there is no value to splice",
    );
    parse_fails("fn f() { say ${} }\n", "empty `${}` in a command");
    parse_fails("fn f() { say ${1 +} }\n", "expected");
}

#[test]
fn a_run_time_value_cannot_be_spliced_inside_quoted_text() {
    // Outside a text component, `"HP: @s hp"` is what the player would
    // read (design 3.11).
    let output = rendered("fn f() as Boss { say \"HP: ${hp}\" }\n");
    assert!(
        output.contains(
            "error: `${...}` inside quoted text splices the place of the value, not the value"
        ),
        "{output}"
    );
    assert!(
        output.contains("displays a value only in a text component argument"),
        "{output}"
    );
    rejects(
        "nbt name: string = \"x\"\nfn f() as Boss { give @s diamond[custom_name=\"${name}\"] }\n",
        "inside quoted text",
    );
    rejects(
        "fn f() as Boss at this { summon zombie ~ ~ ~ {CustomName:\"${hp * 2}\"} }\n",
        "inside quoted text",
    );
    // `dyn` puts the value in; a constant folds to its text; an entity is a
    // selector, which a text component takes in a string; outside the
    // quotes a place is what the command wants.
    accepts("fn f() as Boss { say \"HP: dyn ${hp}\" }\n");
    accepts("const MAX = 500\nfn f() { say \"max dyn ${MAX} / ${MAX}\" }\n");
    accepts("fn f() as Boss { say \"${this}\" }\n");
    accepts(
        "fn f() as Boss { execute store result bossbar t:bar value run scoreboard players get ${hp} }\n",
    );
}

#[test]
fn a_splice_in_a_text_component_displays_its_value() {
    // In a text component argument the value is displayed (D26, #16): a
    // quoted string with splices, a splice in component position, in any
    // command the tree types as a component.
    accepts("fn f() as Boss { tellraw @a \"HP: ${hp}\" }\n");
    accepts("fn f() as Boss { tellraw @a {\"text\":\"\",\"extra\":[\"HP: ${hp * 2}\"]} }\n");
    accepts("nbt name: string = \"x\"\nfn f() { tellraw @a [\"${name}\"] }\n");
    accepts("fn f() as Boss { tellraw @a [\"\",{\"text\":\"HP: \",\"color\":\"red\"},${hp}] }\n");
    accepts("fn f() as Boss { title @a actionbar \"HP ${hp}\" }\n");
    accepts("fn f() as Boss { bossbar set t:bar name \"Boss ${hp}\" }\n");
    accepts("fn f() as Boss { scoreboard objectives modify hp displayname \"HP ${hp}\" }\n");
    accepts("fn f() as Boss { team modify red prefix \"[${hp}] \" }\n");
    accepts("fn f() as Boss { tellraw @a \"${this} and ${@e[Boss]}\" }\n");
    accepts(
        "fn f() as Boss { tellraw @a {\"score\":{\"name\":\"${this}\",\"objective\":\"hp\"}} }\n",
    );
    accepts(
        "fn f() as Boss { tellraw @a [\"\\\"quoted\\\" ${hp}\",{\"text\":\"\",\"bold\":true}] }\n",
    );
    // A field that takes a plain string cannot hold a component (#127).
    rejects(
        "fn f() as Boss { tellraw @a {\"text\":\"HP: ${hp * 2}\"} }\n",
        "a run-time value cannot be spliced into this string of a text component",
    );
    // Only JSON strings are interpolated.
    rejects(
        "fn f() as Boss { tellraw @a {text:'HP ${hp}'} }\n",
        "inside a single-quoted string is not interpolated",
    );
}

#[test]
fn commands_are_read_against_the_command_tree() {
    // The acceptance list of #13's first phase.
    rejects(
        "fn f() { tp @a @a }\n",
        "takes one entity, but `@a` may match several",
    );
    rejects(
        "fn f() { effect give @a notaneffect banana }\n",
        "`notaneffect` is not a mob effect of 26.3",
    );
    rejects("fn f() { give @a[limit=] diamond -3 }\n", "is not a limit");
    let output = rendered("fn f() at { summon minecraft:zombi ~ ~ ~ }\n");
    assert!(
        output.contains("error: `minecraft:zombi` is not an entity type of 26.3"),
        "{output}"
    );
    assert!(
        output.contains("help: did you mean `minecraft:zombie`?"),
        "{output}"
    );
    rejects(
        "fn f() at { particle minecraft:flme ~ ~ ~ }\n",
        "`minecraft:flme` is not a particle",
    );
    rejects(
        "fn f() { kill @e[nosuchkey=1] }\n",
        "`nosuchkey` is not a selector argument",
    );
    rejects(
        "fn f() as Boss { give @s minecraft:not_an_item 1 2 3 4 5 }\n",
        "is not an item of 26.3",
    );
    let output = rendered("fn f() { scoreboard players giv @a hp }\n");
    assert!(
        output.contains("`giv` is not a subcommand of `scoreboard players`")
            && output.contains("help: did you mean `get`?"),
        "{output}"
    );
    rejects("fn f() as Boss { tp @s ~ ~1 }\n", "needs 3 words");
    rejects("fn f() { execute as @e run }\n", "needs a command after it");
    // Other packs' names, other namespaces, tags and the data-driven
    // registries pass; so does what the tree cannot read.
    accepts("fn f() { scoreboard players add @a nosuchobj 1 }\n");
    accepts("fn f() { function nosuch:thing }\n");
    accepts("fn f() as Boss { enchant @s mypack:fire 1 }\n");
    accepts("fn f() as Boss { loot give @s loot minecraft:anything }\n");
    accepts("fn f() at { summon mypack:golem ~ ~ ~ }\n");
    accepts("fn f() { tellraw @a {\"text\":\"anything\",\"bogus\":1} }\n");
    // A `dyn` splice is consumed by shape only; an entity splice keeps its
    // multiplicity; a constant is read as its text.
    accepts("score n: int\nfn f() as Boss { tp @s dyn ${n} 0 0 }\n");
    rejects(
        "fn f() as Boss { tp @s ${@e[Boss]} }\n",
        "may match several",
    );
    accepts("fn f() as Boss { tp @s ${@e[Boss, limit = 1]} }\n");
    rejects(
        "const N = 0\nfn f() as Boss { give @s diamond ${N} }\n",
        "`${N}` is below the minimum 1",
    );
}

#[test]
fn a_function_argument_naming_this_program_is_resolved() {
    // The second phase of #13 (D25): a `function` in this namespace must
    // be declared, and its row must be provided where it runs.
    let output = rendered("fn f() { function t:boss/hti }\n");
    assert!(
        output.contains("error: `t:boss/hti` names no function of this program")
            && output.contains("help: did you mean `t:boss/hit`?"),
        "{output}"
    );
    rejects(
        "fn f() { function t:boss/new }\n",
        "names no function of this program",
    );
    let output = rendered("fn f() { function t:boss/hit }\n");
    assert!(
        output.contains(
            "error: `function t:boss/hit` needs an executor: `Boss.hit` is declared `as Boss`, but `f` has none"
        ),
        "{output}"
    );
    rejects(
        "fn f() as Boss { function t:boss/burst }\n",
        "`function t:boss/burst` needs a position: `Boss.burst` is declared `at`, but `f` has none",
    );
    // The prefix of the line provides, and so does the function's row; a
    // splice provides what its type says.
    accepts("fn f() { execute as @e[tag=t.Boss] run function t:boss/hit }\n");
    accepts("fn f() { execute as @e[tag=t.Boss] at @s run function t:boss/burst }\n");
    accepts("fn f() as Boss at this { function t:boss/burst }\n");
    accepts("fn f() { for b in @e[Boss] { execute as ${b} at ${b} run function t:boss/burst } }\n");
    accepts("fn g() { say hi }\nfn f() { execute if function t:g run function t:g }\n");
    accepts("fn g() { say hi }\nfn f() { schedule function t:g 1t }\n");
    // `schedule` runs the function as the server, whatever the prefix.
    rejects(
        "fn f() as Boss at this { schedule function t:boss/hit 1t }\n",
        "`function t:boss/hit` needs an executor: `Boss.hit` is declared `as Boss`, but it runs apart from this line",
    );
    // Other namespaces and tags are other packs' functions.
    accepts("fn f() { function other:boss/hit }\n");
    accepts("fn f() { function #t:things }\n");
    accepts("fn f() { function minecraft:boss/hit }\n");
}

#[test]
fn enums_live_in_scores_and_match_covers_them() {
    // D27: an enum is an `int` whose values are its variants; `match` arms
    // are disjoint and, without `_`, exhaustive; bare variant names belong
    // to `match` arms and selector comparisons.
    let header = "enum Phase { Idle, Charge = 5, Laser }\nentity Mob : minecraft:zombie {\n score phase: Phase = Phase.Idle\n fn step() {\n match phase { Idle => { phase = Phase.Charge } Charge, Laser => { phase = Phase.Idle } }\n }\n}\n";
    accepts(header);
    accepts(&format!(
        "{header}fn f() {{ kill ${{@e[Mob, phase == Idle]}} }}\n"
    ));
    accepts(&format!(
        "{header}fn f() {{ kill ${{@e[Mob, phase == Phase.Laser]}} }}\n"
    ));
    accepts(&format!(
        "{header}fn g() as Mob {{ if phase == Phase.Idle {{ phase = Phase.Laser }} }}\n"
    ));
    let output = rendered(&format!("{header}fn g() as Mob {{ phase = Charge }}\n"));
    assert!(
        output.contains("unknown name `Charge`") && output.contains("write `Phase.Charge`"),
        "{output}"
    );
    rejects(
        &format!("{header}fn g() as Mob {{ phase = Phase.Chrage }}\n"),
        "`Chrage` is not a variant of `Phase`",
    );
    rejects(
        &format!("{header}fn g() as Mob {{ phase = 5 }}\n"),
        "cannot assign `int` to a `Phase`",
    );
    // No arithmetic and no ordering; `int(e)` gives the value.
    accepts(&format!(
        "{header}fn g() as Mob {{ score n = int(phase) + 1 }}\n"
    ));
    rejects(
        &format!("{header}fn g() as Mob {{ phase = phase + 1 }}\n"),
        "`+` cannot combine `Phase` and `int`",
    );
    rejects(
        &format!("{header}fn g() as Mob {{ if phase < Phase.Laser {{ kill @s }} }}\n"),
        "`<` cannot combine `Phase` and `Phase`",
    );
    rejects(
        &format!("{header}fn g() as Mob {{ kill ${{@e[Mob, phase <= Laser]}} }}\n"),
        "compares with `==` only",
    );
    // Exhaustiveness and disjointness.
    rejects(
        &format!("{header}fn g() as Mob {{ match phase {{ Idle => {{ kill @s }} }} }}\n"),
        "does not cover `Charge`, `Laser`",
    );
    accepts(&format!(
        "{header}fn g() as Mob {{ match phase {{ Idle => {{ kill @s }} _ => {{ }} }} }}\n"
    ));
    rejects(
        &format!(
            "{header}fn g() as Mob {{ match phase {{ Idle => {{ kill @s }} Phase.Idle, Laser => {{ }} Charge => {{ }} }} }}\n"
        ),
        "overlaps an earlier arm",
    );
    rejects(
        &format!("{header}fn g() as Mob {{ match phase {{ 0 => {{ kill @s }} _ => {{ }} }} }}\n"),
        "matched by its variants, not by numbers",
    );
    rejects(
        &format!("{header}fn g() as Mob {{ match phase {{ Idl => {{ kill @s }} _ => {{ }} }} }}\n"),
        "`Idl` is not a variant of `Phase`",
    );
    rejects(
        "score n: int\nfn g() { match n { 0..10 => { say a } 5 => { say b } } }\n",
        "overlaps an earlier arm",
    );
    rejects(
        "score n: int\nfn g() { match n { 10..10 => { say a } } }\n",
        "holds no value",
    );
    rejects(
        "score n: int\nfn g() { match n { Idle => { say a } } }\n",
        "is a variant, but the value matched is an `int`",
    );
    accepts("score n: int\nfn g() { match n { 0..10 => { say a } 10, -1 => { say b } } }\n");
    rejects(
        "fn g() as Boss { match enraged { _ => { } } }\n",
        "`match` takes an `int` or an enum, but this is `bool`",
    );
    rejects(
        &format!("{header}async fn g() as Mob {{ match phase {{ _ => {{ await 1t }} }} }}\n"),
        "`await` inside a `match` arm is not supported",
    );
    // An enum lives wherever an `int` does; it has no multiplicity.
    accepts(&format!(
        "{header}score g: Phase = Phase.Laser\nconst P: Phase = Phase.Charge\nnbt q: Phase = Phase.Idle\nfn f() {{ g = P; q = g }}\n"
    ));
    rejects(
        &format!("{header}fn f() {{ score x: Phase? = Phase.Idle }}\n"),
        "has no `?` or `Query<...>` form",
    );
    rejects(
        "enum E { A, B = 0 }\n",
        "`B` and `A` have the same value, 0",
    );
    rejects(
        "enum E { A }\nentity E : minecraft:zombie { }\n",
        "`E` is already declared",
    );
}

/// The parser rejects the program with a message containing `expected`.
fn parse_fails(body: &str, expected: &str) {
    let source = format!("{BOSS}{body}");
    let file = SourceFile::new("t.seam", source);
    let messages: Vec<String> = match parse(&file) {
        Ok(_) => panic!("expected a parse error containing {expected:?}"),
        Err(diagnostics) => diagnostics.into_iter().map(|d| d.message).collect(),
    };
    assert!(
        messages.iter().any(|m| m.contains(expected)),
        "expected a message containing {expected:?}, got {messages:?}"
    );
}

#[test]
fn await_inlines_an_async_callee_of_the_owner() {
    accepts("async fn f() as Boss { await phase2(); burst() }\n");
    accepts("async fn g() { await 1t }\nasync fn f() as Boss { await g() }\n");
    rejects(
        "fn f() as Boss { await phase2() }\n",
        "`await` is only allowed in an `async fn`",
    );
    rejects(
        "async fn f() as Boss { await hit(1) }\n",
        "`await` needs an async function, but `hit` is not async",
    );
    rejects(
        "async fn f() as Boss { let b = @e[Boss]\n await b.phase2() }\n",
        "`await` runs `phase2` as the coroutine's owner, not as another entity",
    );
    rejects(
        "async fn f() { await phase2() }\n",
        "unknown function `phase2`",
    );
    rejects("async fn s() { await s() }\n", "`s` awaits itself");
    rejects(
        "async fn g() { await h() }\nasync fn h() { await g() }\n",
        "`g` awaits itself through `h`",
    );
    rejects(
        "async fn f() as Boss { for i in 0..3 { await phase2(); break } }\n",
        "`break` is not supported in a loop that awaits",
    );
}

#[test]
fn a_position_used_after_the_executor_moved_is_a_warning() {
    // #20 (D28): `at this` takes the position when its block is entered;
    // a `tp @s` after that moves the entity, not the position.
    fn warnings(body: &str) -> Vec<String> {
        let source = format!("{BOSS}{body}");
        let file = SourceFile::new("t.seam", source);
        let module = parse(&file).unwrap();
        let checked =
            check(&module).unwrap_or_else(|d| panic!("errors: {}", diag::render(&file, &d)));
        checked.warnings.into_iter().map(|d| d.message).collect()
    }
    let moved = |command: &str| {
        vec![format!(
            "`@s` was moved by `{command}`, so the position is no longer the executor's"
        )]
    };
    let none: Vec<String> = Vec::new();
    // A relative coordinate, a call of a function declared `at`, a selector
    // with `distance`, a `summon`, a `function` line and a relative
    // `positioned` after the move warn, once per move.
    assert_eq!(
        warnings(
            "fn f() as Boss at this { tp @s ~ ~5 ~\n particle minecraft:flame ~ ~1 ~ 0 0 0 0 5\n particle minecraft:flame ~ ~2 ~ 0 0 0 0 5 }\n"
        ),
        moved("tp")
    );
    assert_eq!(
        warnings("fn f() as Boss at this { tp @s ~ ~5 ~\n burst() }\n"),
        moved("tp")
    );
    assert_eq!(
        warnings("fn f() as Boss at this { tp @s ~ ~5 ~\n for p in @a[distance <= 10] { } }\n"),
        moved("tp")
    );
    assert_eq!(
        warnings("fn f() as Boss at this { tp @s ~ ~5 ~\n summon Boss }\n"),
        moved("tp")
    );
    assert_eq!(
        warnings("fn f() as Boss at this { tp @s ~ ~5 ~\n function t:boss/burst }\n"),
        moved("tp")
    );
    assert_eq!(
        warnings("fn f() as Boss at this { tp @s ~ ~5 ~\n positioned ~ ~1 ~ { say hi } }\n"),
        moved("tp")
    );
    // `teleport`, `tp <location>` and `ride @s mount` move too.
    assert_eq!(
        warnings(
            "fn f() as Boss at this { teleport 0 64 0\n particle minecraft:flame ~ ~1 ~ 0 0 0 0 5 }\n"
        ),
        moved("teleport")
    );
    assert_eq!(
        warnings(
            "fn f() as Boss at this { ride @s mount @e[type=oak_boat,limit=1]\n particle minecraft:flame ~ ~1 ~ 0 0 0 0 5 }\n"
        ),
        moved("ride")
    );
    // A move inside `if`, `at this` or `positioned` reaches the statements
    // after the block; inside `for b in q at b` the position is `b`'s own
    // and `tp @s` moves `b`.
    assert_eq!(
        warnings(
            "fn f() as Boss at this { if enraged { tp @s ~ ~5 ~ }\n particle minecraft:flame ~ ~1 ~ 0 0 0 0 5 }\n"
        ),
        moved("tp")
    );
    assert_eq!(
        warnings(
            "fn f() as Boss at this { at this { tp @s ~ ~5 ~ }\n particle minecraft:flame ~ ~1 ~ 0 0 0 0 5 }\n"
        ),
        moved("tp")
    );
    assert_eq!(
        warnings(
            "fn f() as Boss at this { positioned 0 64 0 { tp @s ~ ~5 ~ }\n particle minecraft:flame ~ ~1 ~ 0 0 0 0 5 }\n"
        ),
        moved("tp")
    );
    assert_eq!(
        warnings(
            "fn f() { for b in @e[Boss] at b { tp @s ~ ~5 ~\n particle minecraft:flame ~ ~1 ~ 0 0 0 0 5 } }\n"
        ),
        moved("tp")
    );
    // After an `await` the continuation takes the owner's position afresh.
    assert_eq!(
        warnings(
            "async fn f() as Boss { await 1t\n tp @s 0 64 0\n particle minecraft:flame ~ ~1 ~ 0 0 0 0 5 }\n"
        ),
        moved("tp")
    );
    assert_eq!(
        warnings(
            "async fn f() as Boss { await 1t\n tp @s 0 64 0\n await 1t\n particle minecraft:flame ~ ~1 ~ 0 0 0 0 5 }\n"
        ),
        none
    );
    // No warning: `at this` re-enters the position; the line's own prefix
    // provides one; the position was not the executor's; another entity
    // moves; a `tp @s` in `for b in q` moves `b`, whose position this is
    // not; a `positioned` block takes its own position.
    assert_eq!(
        warnings(
            "fn f() as Boss at this { tp @s ~ ~5 ~\n at this { particle minecraft:flame ~ ~1 ~ 0 0 0 0 5 } }\n"
        ),
        none
    );
    assert_eq!(
        warnings(
            "fn f() as Boss at this { tp @s ~ ~5 ~\n execute at @s run particle minecraft:flame ~ ~1 ~ 0 0 0 0 5 }\n"
        ),
        none
    );
    assert_eq!(
        warnings(
            "fn f() as Boss at { tp @s 0 64 0\n particle minecraft:flame ~ ~1 ~ 0 0 0 0 5 }\n"
        ),
        none
    );
    assert_eq!(
        warnings(
            "fn f() as Boss at this { tp @e[tag=x] ~ ~5 ~\n particle minecraft:flame ~ ~1 ~ 0 0 0 0 5 }\n"
        ),
        none
    );
    assert_eq!(
        warnings(
            "fn f() as Boss at this { for b in @e[Boss] { tp @s ~ ~5 ~ }\n particle minecraft:flame ~ ~1 ~ 0 0 0 0 5 }\n"
        ),
        none
    );
    assert_eq!(
        warnings(
            "fn f() as Boss at this { tp @s ~ ~5 ~\n positioned 0 64 0 { particle minecraft:flame ~ ~1 ~ 0 0 0 0 5 } }\n"
        ),
        none
    );
    assert_eq!(
        warnings("fn f() as Boss at this { tp @s ~ ~5 ~\n say done }\n"),
        none
    );
    // Both lines are labelled, and the help says what to do.
    let source = format!(
        "{BOSS}fn f() as Boss at this {{ tp @s ~ ~5 ~\n particle minecraft:flame ~ ~1 ~ 0 0 0 0 5 }}\n"
    );
    let file = SourceFile::new("t.seam", source);
    let module = parse(&file).unwrap();
    let checked = check(&module).unwrap();
    let output = diag::render(&file, &checked.warnings);
    assert!(
        output.contains(
            "warning: `@s` was moved by `tp`, so the position is no longer the executor's"
        ) && output.contains("the executor moved here")
            && output.contains("measured from the position taken when `at this` was entered")
            && output.contains("help: wrap the statements after the `tp` in `at this { ... }`"),
        "{output}"
    );
}

#[test]
fn return_takes_a_command_result() {
    // D33: `return result of` is an `int`, `return success of` a `bool`.
    accepts("fn f() -> int { return result of time query gametime }\n");
    accepts("fn g() -> bool { return success of execute if entity @e[type=zombie] }\n");
    rejects(
        "fn f() -> bool { return result of time query gametime }\n",
        "the return value needs `bool`, but this is `int`",
    );
    rejects(
        "fn f() { return result of time query gametime }\n",
        "`f` returns nothing",
    );
}

#[test]
fn a_partly_spliced_argument_still_needs_its_position() {
    // A splice stands in for its own word only: `^ ^ ^${D}` needs a
    // position as `^ ^ ^5` does.
    rejects(
        "const D = 5\nfn f() as Boss { particle minecraft:flame ^ ^ ^${D} 0 0 0 0 10 }\n",
        "needs a position, but `f` has none",
    );
    accepts(
        "const D = 5\nfn f() as Boss at this { particle minecraft:flame ^ ^ ^${D} 0 0 0 0 10 }\n",
    );
}

#[test]
fn spatial_keys_take_one_number_and_an_origin_needs_no_position() {
    // #88: `x`, `y`, `z`, `dx`, `dy`, `dz` are single numbers, not ranges.
    rejects(
        "fn f() at { for b in @e[Boss, dx <= 4] { } }\n",
        "`dx` takes one number, as in `dx = 0`",
    );
    rejects(
        "fn f() at { for b in @e[Boss, 1 <= x <= 4] { } }\n",
        "`x` takes one number",
    );
    // A box with its own origin measures from that point: no `at` needed.
    accepts(
        "const X0 = 100\ntick { for b in @e[Boss, x = X0 + 16, y = 64, z = -32, dx = 15, dy = 10, dz = 15] { b.hit(1) } }\n",
    );
    accepts("tick { for p in @a[x = 0, y = 64, z = 0, distance <= 24] { } }\n");
    accepts("tick { for p in @a[x = 0.5, y = 64, z = -1.5, dx = 32.5] { } }\n");
    // Without all three, the executor's position is the origin.
    rejects(
        "tick { for b in @e[Boss, x = 0, y = 64, dx = 4] { } }\n",
        "this selector needs a position",
    );
    rejects(
        "tick { for b in @e[Boss, dx = 4] { } }\n",
        "this selector needs a position",
    );
    // The value is fixed at compile time.
    rejects(
        "score k: int\ntick { for b in @e[Boss, x = k, y = 0, z = 0] { } }\n",
        "is not a constant",
    );
    rejects(
        "score k: int\ntick { for b in @e[Boss, x = k + 1, y = 0, z = 0] { } }\n",
        "not a constant",
    );
    rejects(
        "tick { for b in @e[Boss, x = minecraft:stone, y = 0, z = 0] { } }\n",
        "`x` takes a number or a constant",
    );
}

#[test]
fn an_entity_coroutine_may_declare_at_this() {
    // #80: the body starts with the row every resume has.
    accepts(
        "entity Elite : Boss {\n  async fn launch() at this {\n    particle minecraft:flame ~ ~1 ~ 0 0 0 0 1\n    await 1t\n    for i in 0..3 { particle minecraft:flame ~ ~1 ~ 0 0 0 0 1; await 1t }\n  }\n}\nfn f() { for b in @e[Elite] { start b.launch() } }\n",
    );
    accepts(
        "async fn launch() as Boss at this { particle minecraft:flame ~ ~1 ~ 0 0 0 0 1; await 1t }\nfn f() { for b in @e[Boss] { start launch() } }\n",
    );
    rejects(
        "entity Elite : Boss {\n  async fn launch() at { await 1t }\n}\n",
        "an async function cannot require a bare `at` or `in`",
    );
    rejects(
        "async fn g() at this { await 1t }\n",
        "only an entity coroutine can declare `at this`",
    );
}

#[test]
fn nbt_locals_and_storage_parameters_cannot_cross_an_await() {
    // #79, spec 3.8.
    rejects(
        "entity Elite : Boss {\n  async fn f() {\n    nbt v: float = 1.5\n    await 1t\n    nbt w: float = v\n  }\n}\n",
        "`v` is an `nbt` local",
    );
    rejects(
        "entity Elite : Boss {\n  async fn f(speed: float) {\n    await 1t\n    nbt w: float = speed\n  }\n}\n",
        "`speed` is a `float` parameter",
    );
    rejects(
        "entity Elite : Boss {\n  async fn f(name: string) {\n    for i in 0..3 { tellraw @a \"${name}\"; await 1t }\n  }\n}\n",
        "`name` is a `string` parameter",
    );
    accepts(
        "entity Elite : Boss {\n  async fn f(speed: float) {\n    score s = int(speed)\n    nbt v: float = 1.5\n    nbt w: float = v\n    await 1t\n    hp = s\n  }\n}\n",
    );
    // Declared and consumed between two awaits, inside a loop that awaits:
    // nothing survives a suspension (the shape of `examples/09_raytrace.seam`).
    accepts(
        "entity Elite : Boss {\n  async fn f() {\n    for i in 0..3 {\n      nbt v: float = float(i) * 0.5\n      nbt w: float = v + 1.0\n      hp = int(w)\n      await 1t\n    }\n  }\n}\n",
    );
    // Declared before the loop and read inside it: the second iteration
    // reads it after the first iteration's await.
    rejects(
        "entity Elite : Boss {\n  async fn f() {\n    nbt v: float = 1.5\n    for i in 0..3 {\n      hp = int(v)\n      await 1t\n    }\n  }\n}\n",
        "`v` is an `nbt` local",
    );
    // A `while` condition is re-read after the body's await.
    rejects(
        "entity Elite : Boss {\n  async fn f(s: string) {\n    while hp > 0 {\n      hp = hp - 1\n      await 1t\n      tellraw @a \"${s}\"\n    }\n  }\n}\n",
        "`s` is a `string` parameter",
    );
}

#[test]
fn an_awaited_poll_every_coroutine_is_a_warning() {
    // D49: `await f()` inlines `f` into the caller's instance, which its
    // `poll every` does not reach.
    let warnings = |body: &str| -> Vec<String> {
        let file = SourceFile::new("t.seam", format!("{BOSS}{body}"));
        let module = parse(&file).unwrap_or_else(|d| panic!("{}", diag::render(&file, &d)));
        let checked = check(&module).unwrap_or_else(|d| panic!("{}", diag::render(&file, &d)));
        checked.warnings.into_iter().map(|d| d.message).collect()
    };
    assert_eq!(
        warnings(
            "entity G : minecraft:zombie {\n async fn w() { await w2() }\n async fn w2() poll every 5s { await 10t }\n}\n"
        ),
        ["`w2` declares `poll every`, but `await w2()` runs it inside `w`, which does not"]
    );
    // A caller with its own poll covers the inlined waits.
    assert!(
        warnings(
            "entity G : minecraft:zombie {\n async fn w() poll every 5s { await w2() }\n async fn w2() poll every 5s { await 10t }\n}\n"
        )
        .is_empty()
    );
}

#[test]
fn handlers_belong_to_player_classes_and_take_the_right_filter() {
    // Events (D39): the game pushes a player's actions; a mob has none.
    accepts(
        "score k: int
on Player.kill of Boss at this { k = k + 1; particle minecraft:flame ~ ~1 ~ 0 0 0 0 1 }\n",
    );
    accepts(
        "entity Hero : Player { score coins: int }\non Hero.kill of Boss { coins = coins + 1 }\n",
    );
    accepts(
        "on Player.consume minecraft:golden_apple cost <= 6 { effect give @s minecraft:speed 10 1 }\n",
    );
    accepts(
        "on Player.place #minecraft:logs { }\non Player.inventory { }\non Player.dimension minecraft:the_nether { }\n",
    );
    accepts("on Player.advancement minecraft:using_item `{\"item\": {}}` { }\n");
    rejects(
        "on Boss.kill of Boss { }\n",
        "only a player class has events; `Boss` is a mob",
    );
    rejects("on Player.jump { }\n", "unknown event `Player.jump`");
    // The events the tick scans (#90).
    accepts(
        "entity Hero : Player { }\non Player.death at this { }\non Hero.death cost <= 9 { }\non Player.join { }\non Hero.leave { }\n",
    );
    accepts(
        "on Player.stat minecraft.custom:minecraft.jump { }\non Player.stat minecraft.killed:minecraft.zombie { }\non Player.stat minecraft.used:minecraft.stone { }\non Player.stat deathCount { }\non Player.stat teamkill.red { }\non Player.stat pack.kind:pack.thing { }\n",
    );
    accepts("on trigger ready { }\non trigger menu(choice: int) at this { score n = choice }\n");
    rejects("on Boss.death { }\n", "only a player class has events");
    rejects("on Player.death of Boss { }\n", "`death` takes no filter");
    rejects(
        "on Player.stat minecraft.custom:minecraft:jump { }\n",
        "is not a scoreboard criterion",
    );
    rejects(
        "on Player.stat minecraft.custom:minecraft.jumpp { }\n",
        "`jumpp` is not a custom stat of 26.3; did you mean `jump`?",
    );
    rejects(
        "on Player.stat minecraft.killed:minecraft.stone { }\n",
        "`stone` is not an entity type of 26.3",
    );
    rejects(
        "on Player.stat minecraft.nope:minecraft.stone { }\n",
        "is not a stat type",
    );
    rejects("on Player.stat health { }\n", "`health` is not a counter");
    rejects("on Player.stat dummy { }\n", "`dummy` is not a counter");
    rejects(
        "on Player.stat teamkill.pink { }\n",
        "`pink` is not a team color",
    );
    rejects(
        "on trigger ready { }\non trigger ready { }\n",
        "`on trigger ready` is declared twice",
    );
    rejects(
        "on trigger menu(v: float) { }\n",
        "a trigger's value is an `int`",
    );
    rejects(
        "on trigger Menu { }\n",
        "`on/trigger_Menu` cannot name a function",
    );
    rejects("fn fooBar() { }\n", "`fooBar` cannot name a function");
    // `every` (#92): the row of `tick`.
    accepts("score n: int\nevery 1s { n = n + 1 }\nevery 3t { for b in @e[Boss] { b.hit(1) } }\n");
    rejects("every 0t { }\n", "the period of `every` is at least `1t`");
    rejects("every 1s { await 1t }\n", "await");
    rejects("every 1s { b() }\nfn b() at { }\n", "requires");
    rejects("every 1s { tp @s ~ ~ ~ }\n", "");
    // `sweep every` (#22, D49): once, with `schedule` times.
    accepts("sweep every 1d\n");
    accepts("sweep every 10s grace 3d\n");
    rejects(
        "sweep every 1d\nsweep every 2d\n",
        "a program has at most one `sweep every`",
    );
    rejects(
        "sweep every 0t\n",
        "the period of `sweep every` is at least `1t`",
    );
    rejects(
        "sweep every 1s grace 0t\n",
        "the grace of `sweep every` is `1t` to `2147483646t`",
    );
    // A stamp is at most 2147483646 ticks old: the game time wraps.
    accepts("sweep every 1s grace 2147483646t\n");
    rejects(
        "sweep every 1s grace 2147483647t\n",
        "the grace of `sweep every` is `1t` to `2147483646t`",
    );
    // `poll every` (#56, D49): an entity coroutine that awaits.
    accepts(
        "entity G : minecraft:zombie { async fn w() at this poll every 5s { await 1t } }\nasync fn f() as Boss poll every 20t { await until hp < 10 }\n",
    );
    rejects(
        "entity G : minecraft:zombie { fn w() poll every 5s { } }\n",
        "only a coroutine can declare `poll every`",
    );
    rejects(
        "async fn g() poll every 5s { await 1t }\n",
        "only an entity coroutine can declare `poll every`",
    );
    rejects(
        "entity G : minecraft:zombie { async fn w() poll every 5s { } }\n",
        "a coroutine that never awaits has nothing to poll",
    );
    rejects(
        "entity G : minecraft:zombie { async fn w() poll every 0t { await 1t } }\n",
        "the period of `poll every` is at least `1t`",
    );
    // Among the clauses, in any order, once.
    accepts(
        "entity G : minecraft:zombie { async fn w() at this cost <= 50 poll every 5s requires true { await 1t } }\n",
    );
    assert!(
        parse(&SourceFile::new(
            "t.seam",
            format!("{BOSS}entity G : minecraft:zombie {{ async fn w() poll every 5s poll every 1s {{ await 1t }} }}\n")
        ))
        .is_err()
    );
    // `on change` (#91).
    accepts(
        "entity G : minecraft:zombie { score hp: int\n fn r() { }\n on change hp at this cost <= 9 { if hp < old(hp) { r() } }\n on change hp { score d = old(this.hp) }\n}\nentity E : G { on change hp { } }\n",
    );
    rejects(
        "entity G : minecraft:zombie { tag t\n on change t { } }\n",
        "`t` is a tag; `on change` watches a `score` field",
    );
    rejects(
        "entity G : minecraft:zombie { nbt n: int\n on change n { } }\n",
        "`n` is an `nbt` field",
    );
    rejects(
        "entity G : minecraft:zombie { on change hp { } }\n",
        "`G` has no field `hp`",
    );
    rejects(
        "entity G : minecraft:zombie { score hp: int\n score mp: int\n on change hp { score d = old(mp) } }\n",
        "in `on change hp`, `old` reads `hp`",
    );
    rejects(
        "entity G : minecraft:zombie { score hp: int\n on change hp { for g in @e[G] { score d = old(hp) } } }\n",
        "another entity is the executor here",
    );
    rejects(
        "entity G : minecraft:zombie { score hp: int\n on change hp { score hp = 3\n score d = old(hp) } }\n",
        "in `on change hp`, `old` reads `hp`",
    );
    rejects(
        "entity G : minecraft:zombie { score hp: int\n on change hp { await 1t } }\n",
        "await",
    );
    rejects(
        "entity G : minecraft:zombie { score hp: int\n fn f() { score d = old(hp) } }\n",
        "`old` is only allowed in `ensures` and in `on change`",
    );
    rejects("on Player.trigger { }\n", "unknown event `Player.trigger`");
    rejects(
        "load { scoreboard objectives add x minecraft.custom:minecraft:jump }\n",
        "is not a scoreboard criterion",
    );
    rejects(
        "on Player.kill minecraft:zombie { }\n",
        "`kill` takes `of <Class>`",
    );
    rejects(
        "on Player.inventory of Boss { }\n",
        "`inventory` takes no filter",
    );
    rejects(
        "on Player.consume of Boss { }\n",
        "`consume` takes an item id or `#tag`",
    );
    rejects("on Player.kill of Nobody { }\n", "`Nobody` is not a class");
    // A handler is not a coroutine.
    rejects(
        "on Player.kill of Boss { await 1t }\n",
        "`await` is only allowed in an `async fn`",
    );
    // The row is `{ this: Class, at: this }`: a method that needs the
    // executor's position is callable, and `~` needs no block.
    accepts("on Player.kill of Boss { particle minecraft:flame ~ ~1 ~ 0 0 0 0 1 }\n");
}

const GRUNT: &str = "namespace t\nconst LIMIT = 50\nscore limit: int\nenum Phase { One, Two }\nentity Grunt : minecraft:zombie {\n  score hp: int = 20\n  score other: int\n  score angry: bool\n  score phase: Phase\n  tag stunned\n  nbt mana: float\n";

/// The guard tests the checker records for the one `when` function of
/// `members` (inside `Grunt`) and `items` (after it).
fn guard_of(members: &str, items: &str) -> Result<Vec<seam_check::GuardTest>, Vec<String>> {
    let source = format!("{GRUNT}{members}}}\n{items}");
    let file = SourceFile::new("t.seam", source);
    let module = parse(&file).unwrap_or_else(|d| panic!("parse: {}", diag::render(&file, &d)));
    match check(&module) {
        Ok(checked) => {
            let mut guards: Vec<_> = checked.guards.values().cloned().collect();
            assert_eq!(guards.len(), 1, "one guarded function");
            Ok(guards.remove(0))
        }
        Err(diagnostics) => Err(diagnostics.into_iter().map(|d| d.message).collect()),
    }
}

fn score(field: &str, low: Option<i32>, high: Option<i32>) -> seam_check::GuardTest {
    seam_check::GuardTest::Score {
        field: field.to_owned(),
        low,
        high,
    }
}

fn tag(field: &str, set: bool) -> seam_check::GuardTest {
    seam_check::GuardTest::Tag {
        field: field.to_owned(),
        set,
    }
}

#[test]
fn a_guard_becomes_selector_tests() {
    let guard = |members: &str| guard_of(members, "").unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        guard("  fn attack() when hp > 0 && !stunned at this { }\n"),
        vec![score("hp", Some(1), None), tag("stunned", false)]
    );
    // Tests of one field intersect, a constant may stand on the left, and
    // `this.` is optional.
    assert_eq!(
        guard(
            "  fn f() -> int when this.hp <= 100 && 5 <= hp && hp < LIMIT && stunned { return 1 }\n"
        ),
        vec![score("hp", Some(5), Some(49)), tag("stunned", true)]
    );
    assert_eq!(
        guard("  fn f() -> bool when angry && phase == Phase.Two { return true }\n"),
        vec![
            score("angry", Some(1), Some(1)),
            score("phase", Some(1), Some(1))
        ]
    );
    assert_eq!(
        guard("  fn f() when angry == false { }\n"),
        vec![score("angry", Some(0), Some(0))]
    );
    assert_eq!(
        guard_of("", "fn f() when hp == 3 as Grunt { }\n").unwrap_or_else(|e| panic!("{e:?}")),
        vec![score("hp", Some(3), Some(3))]
    );
}

#[test]
fn a_guard_is_what_a_selector_can_test() {
    let rejects = |members: &str, items: &str, expected: &str| {
        let messages = guard_of(members, items).expect_err("an error");
        assert!(
            messages.iter().any(|m| m.contains(expected)),
            "expected a message containing {expected:?}, got {messages:?}"
        );
    };
    rejects(
        "  async fn f() when hp > 0 { await 1t }\n",
        "",
        "an `async fn` cannot have a `when` guard",
    );
    rejects(
        "",
        "fn f() when hp > 0 { }\n",
        "has no `this` for its `when` guard",
    );
    rejects(
        "  fn f() -> float when hp > 0 { return 1.0 }\n",
        "",
        "not `float`",
    );
    rejects(
        "  fn f() when hp > 0 || stunned { }\n",
        "",
        "`||` is not available",
    );
    rejects("  fn f() when hp != 0 { }\n", "", "`!=` is not available");
    rejects("  fn f() when !(hp > 0) { }\n", "", "negates a `tag` field");
    rejects("  fn f() when !angry { }\n", "", "negates a `tag` field");
    rejects(
        "  fn f() when mana > 0.5 { }\n",
        "",
        "`mana` is an `nbt` field",
    );
    rejects("  fn f() when hp > other { }\n", "", "with a constant");
    rejects(
        "  fn f() when hp > limit { }\n",
        "",
        "known only at run time",
    );
    rejects("  fn f(hp: int) when hp > 0 { }\n", "", "with a constant");
    rejects("  fn f() when hp > 5 && hp < 3 { }\n", "", "never holds");
    rejects("  fn f() when stunned && !stunned { }\n", "", "never holds");
    rejects("  fn f() when hp > 0 && alive { }\n", "", "`alive`");
    rejects("  fn f() when hp { }\n", "", "`when` needs `bool`");
}

/// The errors and the warnings of a program, rendered; a program with
/// errors has no warnings to show.
fn diagnosed(body: &str) -> String {
    let source = format!("{BOSS}{body}");
    let file = SourceFile::new("t.seam", source);
    let module = parse(&file).unwrap_or_else(|d| panic!("parse: {}", diag::render(&file, &d)));
    match check(&module) {
        Ok(checked) => diag::render(&file, &checked.warnings),
        Err(diagnostics) => diag::render(&file, &diagnostics),
    }
}

#[test]
fn a_player_selector_with_nbt_in_tick_is_an_error() {
    // #96 (D46): the game serializes every player the selector tests.
    insta::assert_snapshot!(diagnosed("tick { for p in @a[nbt = {SelectedItem:{}}] { } }\n"), @"
    error: a player's NBT is serialized every tick here
      --> t.seam:9:20
      |
    9 | tick { for p in @a[nbt = {SelectedItem:{}}] { } }
      |                    ^^^ serializes the player
      |
      = note: the game serializes the whole player for every read or write: 9 µs, plus 0.3 µs per unlocked recipe (over 500 µs with every recipe unlocked)
      = note: this runs every tick: `tick`
      = help: keep the value in a `score` or `tag` field, or test items with `execute if items`
    ");
}

#[test]
fn a_player_nbt_read_reached_from_tick_is_an_error() {
    // Through a call, and through a `function` line under `execute as @a`.
    insta::assert_snapshot!(diagnosed(
        "entity Hero : Player { fn held() { data get entity @s SelectedItem } }\ntick { for h in @a[Hero] { h.held() } }\n"
    ), @"
    error: a player's NBT is serialized every tick here
      --> t.seam:9:52
      |
    9 | entity Hero : Player { fn held() { data get entity @s SelectedItem } }
      |                                                    ^^ serializes the player
      |
      = note: the game serializes the whole player for every read or write: 9 µs, plus 0.3 µs per unlocked recipe (over 500 µs with every recipe unlocked)
      = note: this runs every tick: `tick` → `Hero.held`
      = help: keep the value in a `score` or `tag` field, or test items with `execute if items`
    ");
    insta::assert_snapshot!(diagnosed(
        "fn look() { execute as @a if data entity @s SelectedItem run say held }\nfn update() { look() }\ntick { update() }\n"
    ), @"
    error: a player's NBT is serialized every tick here
      --> t.seam:9:42
      |
    9 | fn look() { execute as @a if data entity @s SelectedItem run say held }
      |                                          ^^ serializes the player
      |
      = note: the game serializes the whole player for every read or write: 9 µs, plus 0.3 µs per unlocked recipe (over 500 µs with every recipe unlocked)
      = note: this runs every tick: `tick` → `update` → `look`
      = help: keep the value in a `score` or `tag` field, or test items with `execute if items`
    ");
}

#[test]
fn every_second_or_slower_turns_the_player_error_into_a_warning() {
    insta::assert_snapshot!(diagnosed(
        "every 1s { execute as @a if data entity @s SelectedItem run say held }\n"
    ), @"
    warning: a player's NBT is serialized periodically here
      --> t.seam:9:41
      |
    9 | every 1s { execute as @a if data entity @s SelectedItem run say held }
      |                                         ^^ serializes the player
      |
      = note: the game serializes the whole player for every read or write: 9 µs, plus 0.3 µs per unlocked recipe (over 500 µs with every recipe unlocked)
      = note: this runs periodically: `every 1s`
      = note: an `every` of 20 ticks or more runs at most once a second, so this is a warning and not an error
      = help: keep the value in a `score` or `tag` field, or test items with `execute if items`
    ");
    assert!(
        diagnosed("every 5t { execute as @a if data entity @s SelectedItem run say held }\n")
            .starts_with("error: a player's NBT is serialized every tick here"),
    );
}

#[test]
fn an_nbt_field_in_on_change_is_a_warning_once_per_field() {
    insta::assert_snapshot!(diagnosed(
        "entity Mage : minecraft:evoker {\n  score hp: int\n  nbt mana: float\n  on change hp { mana += 1.0\n if mana > 10.0 { mana = 0.0 } }\n}\n"
    ), @"
    warning: the `nbt` field `mana` is accessed every tick through a macro
       --> t.seam:12:18
       |
    12 |   on change hp { mana += 1.0
       |                  ^^^^ a macro call on the entity's record
    13 |  if mana > 10.0 { mana = 0.0 } }
       |     ----          ---- and here
       |     |              
       |     and here
       |
       = note: each statement that reads or writes an `nbt` field calls a macro on the entity's record: about 2 µs per entity, 6 µs above 8 entities, since a macro function caches only its 8 most recent argument sets
       = note: this runs every tick: `on change hp` of `Mage`
       = help: keep per-tick state in a `score` or `tag` field
    ");
}

#[test]
fn a_mob_nbt_read_in_an_await_until_condition_is_a_warning() {
    insta::assert_snapshot!(diagnosed(
        "fn low() -> bool as Boss { return success of execute if data entity @s {Health:5f} }\nasync fn wait_low() as Boss { await until low() }\n"
    ), @"
    warning: an entity's NBT is serialized every tick here
      --> t.seam:9:69
      |
    9 | fn low() -> bool as Boss { return success of execute if data entity @s {Health:5f} }
      |                                                                     ^^ serializes the entity
      |
      = note: the game serializes the whole entity for every read or write: about 3 µs per entity, where a score is 0.3 µs
      = note: this runs every tick: the `await until` condition of `wait_low` → `low`
      = help: keep per-tick state in a `score` or `tag` field
    ");
}

#[test]
fn nbt_outside_per_tick_code_has_no_price_tag() {
    // An advancement handler, `load`, a function no per-tick unit calls, an
    // unchecked line, an `nbt` local, and a coroutine only started.
    let quiet = [
        "on Player.kill of Boss { data get entity @s SelectedItem }\n",
        "load { execute as @a if data entity @s SelectedItem run say held }\n",
        "fn f() as Player { data get entity @s SelectedItem }\n",
        "tick { for p in @a { `data get entity @s SelectedItem` } }\n",
        "tick { nbt x: float = 1.0\n x = x * 2.0 }\n",
        "entity Hero : Player { async fn g() { await 1t\n data get entity @s SelectedItem } }\ntick { for h in @a[Hero] { start h.g() } }\n",
        "on Player.death { data get entity @s SelectedItem }\n",
        "tick { execute if entity @a[name='a,nbt=1'] run say x }\n",
    ];
    for body in quiet {
        assert_eq!(diagnosed(body), "", "{body}");
    }
}

#[test]
fn a_const_for_unrolls_constant_bounds_without_await_or_break() {
    accepts("fn f() { const for i in 0..4 { score x = i * 2 } }\n");
    accepts("const N = 3\nfn f() { const for i in -N..N { const k = i + 1\n score x = k } }\n");
    rejects(
        "fn f() as Boss { const for i in 0..hp { } }\n",
        "a `const for` needs constant bounds",
    );
    rejects(
        "fn f() { const for i in 0..4097 { } }\n",
        "this `const for` makes 4097 copies of its body; the limit is 4096",
    );
    accepts("fn f() { const for i in 0..4096 { } }\n");
    rejects(
        "entity E : minecraft:zombie { async fn g() { const for i in 0..2 { await 1t } } }\n",
        "`await` is not allowed in a `const for`",
    );
    rejects(
        "fn f() { const for i in 0..2 { break } }\n",
        "`break` cannot leave a `const for`",
    );
    rejects(
        "fn f() { const for i in 0..2 { continue } }\n",
        "`continue` cannot leave a `const for`",
    );
    // A run-time loop inside is its own loop; `return` is allowed.
    accepts("fn f() { const for i in 0..2 { while true { break } } }\n");
    accepts("fn f() -> int { const for i in 0..2 { return i } return 0 }\n");
    rejects(
        "fn f() { const for i in 0..2 { i = 3 } }\n",
        "`i` is a constant and cannot be assigned",
    );
}

#[test]
fn a_const_if_keeps_one_branch() {
    // The other branch is not checked when the condition folds here.
    accepts(
        "const DEBUG = false\nfn f() { const if DEBUG { nowhere = 1 } else { score x = 1 } }\n",
    );
    accepts(
        "const MODE = \"a\"\nfn f() { const if MODE == \"a\" { score x = 1 } else if MODE == \"b\" { unknown() } }\n",
    );
    rejects(
        "fn f() as Boss { const if hp > 0 { } }\n",
        "a `const if` needs a constant condition",
    );
    // Per copy, both branches are checked.
    rejects(
        "fn f() { const for i in 0..2 { const if i == 0 { nowhere = 1 } } }\n",
        "unknown name `nowhere`",
    );
    rejects(
        "entity E : minecraft:zombie { async fn g() { const if true { await 1t } } }\n",
        "`await` is not allowed in a `const if`",
    );
    // A `const if` that returns in the branch it keeps returns.
    accepts("fn f() -> int { const if true { return 1 } }\n");
    rejects(
        "fn f() -> int { const if false { return 1 } }\n",
        "not every path ends in `return`",
    );
}

#[test]
fn constants_fold_floats_and_built_ins() {
    accepts(
        "const A = sqrt(2.0) * sin(1.0) + pow(2.0, 0.5)\nconst B = int(round(A))\nconst C = max(1, 2) + abs(-3)\nconst D = avg(1.0, 2.0, 4.0)\n",
    );
    accepts("fn f() { const k = float(3) * 0.5\n nbt x: float = k }\n");
    rejects(
        "const A = sqrt(-1.0)\n",
        "this constant `float` is not finite",
    );
    rejects(
        "const A = int(pow(10.0, 38.0) * 10.0)\n",
        "this constant `float` is not finite",
    );
    rejects("const A = int(30000000000.0)\n", "outside the `int` range");
    rejects(
        "const A = 2147483647 + 1\n",
        "this constant overflows `int`",
    );
    rejects("const A = 1 / 0\n", "division by zero in a constant");
    rejects(
        "fn f() { const k = 1.0 / 0.0 }\n",
        "this constant `float` is not finite",
    );
    rejects(
        "fn f() { const k = pow(0.0, 0.0) }\n",
        "this constant `float` is not finite",
    );
}

#[test]
fn global_constants_are_read_in_any_order() {
    accepts("const A = B * 2.0\nconst B = 1.5\nfn f() { nbt x: float = A }\n");
    rejects(
        "const A = B + 1\nconst B = A + 1\n",
        "the value of `A` depends on itself",
    );
    rejects("const A = A\n", "the value of `A` depends on itself");
    rejects("const A = NOPE\n", "a `const` needs a constant initializer");
}

#[test]
fn per_copy_constants_stand_in_selectors_and_splices() {
    accepts(
        "fn f() at { const for i in 0..4 { const dx = cos(float(i)) * 3.0\n particle minecraft:flame ~${dx} ~0.5 ~${i} 0 0 0 0 1\n score n = count(@e[x = i * 16, y = 0, z = 0, distance <= 1])\n score m = count(@e[x = i, y = 0, z = 0, dx = 1]) } }\n",
    );
    accepts("fn f() { const for i in 0..3 { tellraw @a \"i=${i}\" } }\n");
}

#[test]
fn a_function_id_and_a_limit_take_known_constants() {
    rejects(
        "fn f1() { }\nfn f2() { }\nfn a() { const for i in 1..3 { function t:f${i} } }\n",
        "a `function` id cannot hold a constant of a `const for`",
    );
    accepts("const K = 1\nfn f1() { }\nfn a() { function t:f${K} }\n");
    rejects(
        "fn a() { score n = count(@e[limit = nosuch]) }\n",
        "unknown name `nosuch`",
    );
    rejects(
        "fn a() as Boss { score n = count(@e[limit = hp]) }\n",
        "`limit` takes an `int` constant",
    );
    rejects(
        "fn a() { score n = count(@e[limit = 0]) }\n",
        "`limit` is at least 1",
    );
    rejects(
        "const Z = 0\nfn a() { score n = count(@e[limit = Z]) }\n",
        "`limit` is at least 1",
    );
    accepts("fn a() { const for i in 1..3 { score n = count(@e[limit = i]) } }\n");
    rejects(
        "const BIG = 400000000000000000000000000000000000000.0\n",
        "this `float` literal is outside the `f32` range",
    );
}

#[test]
fn a_field_and_a_global_constant_do_not_share_a_name() {
    rejects(
        "const hp2 = 5
entity Elite : minecraft:zombie { score hp2: int }
",
        "`hp2` is both a global `const` and a field of `Elite`",
    );
    rejects(
        "entity Elite : minecraft:zombie { nbt r: float }
const r = 2.5
",
        "`r` is both a global `const` and a field of `Elite`",
    );
    let output = rendered(
        "const hp = 5
",
    );
    assert!(
        output.contains("declared again here, as a global `const`"),
        "{output}"
    );
    assert!(output.contains("first declared here"), "{output}");
    rejects(
        "fn a() { score n = count(@e[limit = 3000000000]) }
",
        "`limit` is at most 2147483647",
    );
    rejects(
        "fn a() { kill @e[limit=+1] }
",
        "is not a limit: a whole number from 1 to 2147483647",
    );
    rejects(
        "fn a() { kill @e[limit=3000000000] }
",
        "is not a limit: a whole number from 1 to 2147483647",
    );
}

/// The warnings of a program that checks.
fn extern_warnings(body: &str) -> Vec<String> {
    let source = format!("{BOSS}{body}");
    let file = SourceFile::new("t.seam", source);
    let module = parse(&file).unwrap_or_else(|d| panic!("parse: {}", diag::render(&file, &d)));
    let checked = check(&module).unwrap_or_else(|d| panic!("{}", diag::render(&file, &d)));
    checked
        .warnings
        .iter()
        .map(|w| diag::render(&file, std::slice::from_ref(w)))
        .collect()
}

#[test]
fn an_extern_is_called_with_its_declared_row() {
    // Issue #35: the call check of 3.2 against the declared row.
    accepts(
        "extern fn ns:other() at this cost <= 12\nfn f() as Boss at this cost <= 20 { ns:other() }\n",
    );
    let output = rendered("extern fn ns:other() at this cost <= 12\ntick { ns:other() }\n");
    assert!(
        output.contains(
            "error: `ns:other` requires the executor's own position, but `tick` has none"
        ),
        "{output}"
    );
    assert!(output.contains("declared here by `extern fn`"), "{output}");
    assert!(
        output.contains("note: `ns:other` declares `at this`"),
        "{output}"
    );
    rejects(
        "extern fn #bs.x:y() as Boss\nfn f() { #bs.x:y() }\n",
        "`#bs.x:y` requires an executor of class `Boss`, but `f` has none",
    );
    accepts("extern fn #bs.x:y() as Boss\nfn f() { for b in @e[Boss] { #bs.x:y() } }\n");
    // A tag and a function of the same id are two declarations.
    accepts("extern fn ns:x()\nextern fn #ns:x()\nfn f() { ns:x()\n #ns:x() }\n");
    // `-> int` gives a value; without it the call is a statement.
    accepts("extern fn other:compute() -> int\nfn f() { score r = other:compute() + 1 }\n");
    rejects(
        "extern fn other:compute()\nfn f() { score r = other:compute() }\n",
        "`nothing` cannot live in a `score`",
    );
}

#[test]
fn an_extern_is_declared_once_outside_the_program() {
    let output = rendered("fn f() { ns:x() }\n");
    assert!(output.contains("error: `ns:x` is not declared"), "{output}");
    assert!(
        output.contains("help: declare it, `extern fn ns:x() [row] [cost <= N]`, or call it unchecked with `function ns:x`"),
        "{output}"
    );
    rejects("extern fn t:f()\n", "`t:f` is in this program's namespace");
    rejects(
        "extern fn ns:x()\nextern fn ns:x() cost <= 3\n",
        "`ns:x` is already declared",
    );
    rejects(
        "extern fn ns:x() -> bool\n",
        "an `extern fn` returns `int` or nothing",
    );
    rejects(
        "extern fn ns:x() as Nobody\n",
        "unknown class `Nobody` after `as`",
    );
    rejects(
        "extern fn ns:x()\nasync fn f() { start ns:x() }\n",
        "`ns:x` is an `extern fn`, which is never async",
    );
    rejects(
        "extern fn ns:x()\nasync fn f() { await ns:x() }\n",
        "`ns:x` is an `extern fn`, which is never async",
    );
}

#[test]
fn a_bare_function_line_naming_a_declared_extern_warns() {
    let warnings = extern_warnings(
        "extern fn ns:other() at this cost <= 12\nfn f() at {\nfunction ns:other\nexecute as @a run function ns:other\n}\n",
    );
    // Only the line that is `function <id>` alone: `ns:other()` is that
    // line, checked.
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(
        warnings[0].contains(
            "warning: `function ns:other` calls a declared `extern fn` without its checks"
        ),
        "{}",
        warnings[0]
    );
    assert!(warnings[0].contains("declared here by `extern fn`"));
    assert!(warnings[0].contains("help: call it as `ns:other()`"));
    // A tag.
    let warnings = extern_warnings("extern fn #bs.math:sin()\nfn f() { function #bs.math:sin }\n");
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("call it as `#bs.math:sin()`"));
    // A line that would mean something else as `<id>()`: a prefix, a
    // condition, `result of`, macro arguments, a detached call; and an
    // undeclared function, which behaves as before.
    assert!(
        extern_warnings(
            "extern fn #bs.raycast:run()\nfn f() at {\nexecute if function #bs.raycast:run run say hi\nscore r = result of function #bs.raycast:run\nfunction #bs.raycast:run {with:{max_distance:10}}\nfunction #bs.raycast:run with storage t:x y\nschedule function #bs.raycast:run 1t\nfunction other:undeclared\n}\n"
        )
        .is_empty()
    );
}

#[test]
fn physical_names_are_checked() {
    accepts(
        "score sin_x: int in \"$sin.x bs.in\"\nscore g in \"bs.out\"\nentity Mob : minecraft:husk { score hp in \"mob_hp\"\n tag hit in \"mob.hit\" }\nfn f() { sin_x = g }\n",
    );
    // Two classes may share a physical name: the entity tells them apart.
    accepts(
        "entity A : minecraft:husk { score x in \"shared\" }\nentity B : minecraft:husk { score y in \"shared\" }\n",
    );
    rejects(
        "entity Mob : minecraft:husk { score hp in \"bad name\" }\n",
        "`bad name` is not an objective name",
    );
    rejects(
        "entity Mob : minecraft:husk { tag t in \"a,b\" }\n",
        "`a,b` is not an entity tag name",
    );
    rejects(
        "entity Mob : minecraft:husk { score hp in \"t.seam\" }\n",
        "`t.seam` belongs to the compiler",
    );
    rejects(
        "entity Mob : minecraft:husk { tag t in \"t.Boss\" }\n",
        "`t.Boss` belongs to the compiler",
    );
    rejects("score g in \"#g t.id\"\n", "`t.id` belongs to the compiler");
    rejects(
        "score g in \"@s x\"\n",
        "`@s` is not a score holder of one score",
    );
    rejects(
        "score g in \"* x\"\n",
        "`*` is not a score holder of one score",
    );
    rejects("score g in \"a b c\"\n", "`a b c` is not a score");
    // The holder is written unescaped into SNBT.
    rejects("score g in \"a\\\"b x\"\n", "holds a quote or a backslash");
    rejects("score g in \"a\\\\b x\"\n", "holds a quote or a backslash");
    // A subclass's redeclaration is the parent's field: same kind, type
    // and objective.
    rejects(
        "entity A : minecraft:zombie { score hp: int in \"x\" }\nentity B : A { score hp: int = 5 }\n",
        "`hp` redeclares an inherited field with another objective or tag",
    );
    rejects(
        "entity A : minecraft:zombie { score a: int in \"x\" }\nentity B : A { score a: int in \"y\" }\n",
        "`a` redeclares an inherited field with another objective or tag",
    );
    rejects(
        "entity Elite : Boss { score hp: bool }\n",
        "`hp` redeclares an inherited field with another type",
    );
    rejects(
        "entity Elite : Boss { tag hp }\n",
        "`hp` redeclares an inherited field with another kind of field",
    );
    accepts("entity Elite : Boss { score hp: int = 5 }\n");
    accepts(
        "entity A : minecraft:zombie { score hp: int in \"x\" }\nentity B : A { score hp: int in \"x\" = 5 }\n",
    );
    // One class chain, one value per name.
    rejects(
        "entity Elite : Boss { score power in \"hp\" }\n",
        "`hp` and `power` both live in `hp`",
    );
    rejects(
        "score a in \"#x ext\"\nscore b in \"#x ext\"\n",
        "`a` and `b` both live in `#x ext`",
    );
    // The objective alone keeps the holder `#<name>`.
    accepts("score a in \"ext\"\nscore b in \"ext\"\n");
}

#[test]
fn a_started_coroutine_pays_for_its_first_segment_in_the_caller() {
    // `start` runs the coroutine up to its first wait in the caller's chain.
    insta::assert_snapshot!(diagnosed(
        "entity Hero : Player { async fn g() { data get entity @s SelectedItem\n await 1t\n data get entity @s Inventory } }\ntick { for h in @a[Hero] { start h.g() } }\n"
    ), @"
    error: a player's NBT is serialized every tick here
      --> t.seam:9:55
      |
    9 | entity Hero : Player { async fn g() { data get entity @s SelectedItem
      |                                                       ^^ serializes the player
      |
      = note: the game serializes the whole player for every read or write: 9 µs, plus 0.3 µs per unlocked recipe (over 500 µs with every recipe unlocked)
      = note: this runs every tick: `tick` → `start Hero.g`
      = help: keep the value in a `score` or `tag` field, or test items with `execute if items`
    ");
}

#[test]
fn a_start_runs_only_what_comes_before_each_branch_awaits() {
    // As the lowering splits a coroutine: after an `await` of any kind, in a
    // loop or a branch, and inside an awaited coroutine after its own wait.
    for body in [
        "entity Hero : Player { async fn g() { while true { await 20t\n data get entity @s SelectedItem } } }\ntick { for h in @a[Hero] { start h.g() } }\n",
        "entity Hero : Player { score c: int\n async fn g() { if c > 0 { await 20t } else { await 40t }\n data get entity @s SelectedItem } }\ntick { for h in @a[Hero] { start h.g() } }\n",
        "entity Hero : Player { async fn g() { await until true\n data get entity @s SelectedItem } }\ntick { for h in @a[Hero] { start h.g() } }\n",
        "entity Hero : Player { async fn g() { await 0t\n data get entity @s SelectedItem } }\ntick { for h in @a[Hero] { start h.g() } }\n",
        "entity Hero : Player { async fn w() { await 5t\n data get entity @s Inventory }\n async fn g() { await w() } }\ntick { for h in @a[Hero] { start h.g() } }\n",
    ] {
        assert_eq!(diagnosed(body), "", "{body}");
    }
    // Before the wait, in the first iteration or in the awaited coroutine,
    // the read runs in the caller's chain.
    for body in [
        "entity Hero : Player { async fn g() { while true { data get entity @s SelectedItem\n await 1t } } }\ntick { for h in @a[Hero] { start h.g() } }\n",
        "entity Hero : Player { score c: int\n async fn g() { if c > 0 { data get entity @s SelectedItem\n await 20t } } }\ntick { for h in @a[Hero] { start h.g() } }\n",
        "entity Hero : Player { async fn w() { data get entity @s Inventory\n await 5t }\n async fn g() { await w() } }\ntick { for h in @a[Hero] { start h.g() } }\n",
        "entity Hero : Player { score c: int\n async fn g() { if c > 0 { await 20t }\n data get entity @s SelectedItem } }\ntick { for h in @a[Hero] { start h.g() } }\n",
        "entity Hero : Player { score c: int\n async fn g() { while c > 0 { await 20t }\n data get entity @s SelectedItem } }\ntick { for h in @a[Hero] { start h.g() } }\n",
        "entity Hero : Player { score c: int\n async fn g() { for i in 0..c { await 1t }\n data get entity @s SelectedItem } }\ntick { for h in @a[Hero] { start h.g() } }\n",
        "entity Hero : Player { score c: int\n async fn w() { if c > 0 { await 5t } }\n async fn g() { await w()\n data get entity @s SelectedItem } }\ntick { for h in @a[Hero] { start h.g() } }\n",
        "entity Hero : Player { score c: int\n async fn g() { if c > 0 { await 5t } else { score x: int = 1 }\n data get entity @s SelectedItem } }\ntick { for h in @a[Hero] { start h.g() } }\n",
    ] {
        assert!(
            diagnosed(body).starts_with("error: a player's NBT is serialized every tick here"),
            "{body}"
        );
    }
}

#[test]
fn the_forms_that_serialize_a_player_in_per_tick_code() {
    let error = "error: a player's NBT is serialized every tick here";
    for body in [
        "entity Hero : Player { fn f() { execute if entity @s run return run data get entity @s SelectedItem } }\ntick { for h in @a[Hero] { h.f() } }\n",
        "fn show() { say hi }\nentity Hero : Player { fn f() { function t:show with entity @s SelectedItem } }\ntick { for h in @a[Hero] { h.f() } }\n",
        "const N: int = 3\ntick { execute as @a[nbt={foodLevel:${N}}] run say hi }\n",
        "tick { execute if entity @a[name='{',nbt={a:1b}] run say x }\n",
        "fn look() as Player { data get entity @s SelectedItem }\non Player.advancement minecraft:using_item { look() }\n",
        "on Player.advancement minecraft:tick { data get entity @s SelectedItem }\n",
    ] {
        assert!(
            diagnosed(body).starts_with(error),
            "{body}\n{}",
            diagnosed(body)
        );
    }
    // A summoned entity is never a player.
    let summoned = diagnosed(
        "tick { execute positioned 0 64 0 summon minecraft:zombie run data merge entity @s {NoAI:1b} }\n",
    );
    assert!(
        summoned.starts_with("warning: an entity's NBT") && !summoned.contains("may be a player"),
        "{summoned}"
    );
}

#[test]
fn an_nbt_field_cannot_be_tested_by_a_selector() {
    rejects(
        "entity Mage : minecraft:evoker { nbt mana: int }\ntick { for m in @e[Mage, mana > 1] { say hi } }\n",
        "`mana` is an `nbt` field, which a selector cannot test",
    );
}

#[test]
fn a_spliced_selector_with_arguments_is_the_spliced_entity() {
    // `${b}[...]` names `b`, not the executor whose placeholder is `@s` too.
    let mob = diagnosed(
        "entity Hero : Player { score xp: int }\ntick { for b in @e[Boss] { for h in @a[Hero] { execute if entity ${b}[nbt={a:1b}] } } }\n",
    );
    assert!(mob.starts_with("warning: an entity's NBT"), "{mob}");
    let player = diagnosed(
        "entity Hero : Player { score xp: int }\ntick { for h in @a[Hero] { for b in @e[Boss] { data get entity ${h}[tag=x] SelectedItem } } }\n",
    );
    assert!(player.starts_with("error: a player's NBT"), "{player}");
}

#[test]
fn what_waits_on_every_path_ends_the_first_segment_and_nothing_else() {
    // A `function` line that runs a coroutine runs its first segment only,
    // as `start` does; an `await f()` of a coroutine that always waits ends
    // the caller's first segment.
    for body in [
        "entity Hero : Player { async fn g() { await 20t\n data get entity @s SelectedItem } }\ntick { for h in @a[Hero] { function t:hero/g } }\n",
        "entity Hero : Player { async fn w() { await 5t }\n async fn g() { await w()\n data get entity @s SelectedItem } }\ntick { for h in @a[Hero] { start h.g() } }\n",
    ] {
        assert_eq!(diagnosed(body), "", "{body}");
    }
}

#[test]
fn constants_and_messages_are_read_for_nbt_as_written() {
    let error = "error: a player's NBT is serialized every tick here";
    for body in [
        "const V = \"@a\"\ntick { execute if entity ${V}[nbt={a:1b}] run say x }\n",
        "const S = \"@a[nbt={a:1b}]\"\ntick { execute if entity ${S} run say x }\n",
        "tick { say @a[nbt={a:1b}] }\n",
        "tick { tellraw @a {\"selector\":\"@a[nbt={a:1b}]\"} }\n",
    ] {
        let output = diagnosed(body);
        assert!(output.starts_with(error), "{body}\n{output}");
    }
    rejects(
        "entity Mage : minecraft:evoker { nbt mana: int }\nload { for m in @e[Mage, mana] { } }\n",
        "`mana` is an `nbt` field, which a selector cannot test",
    );
}

#[test]
fn the_first_segment_follows_returns_loops_and_awaited_coroutines() {
    let start = "\ntick { for h in @a[Hero] { start h.g() } }\n";
    // No read here runs in the chain that `start` runs.
    for hero in [
        // A branch that returns and one that waits.
        "entity Hero : Player { score c: int\n async fn g() { if c > 0 { return } else { await 5t }\n data get entity @s SelectedItem } }",
        // An awaited coroutine declared after the one that awaits it.
        "entity Hero : Player { async fn g() { await w()\n data get entity @s SelectedItem }\n async fn w() { await v() }\n async fn v() { await 5t } }",
        // The same coroutine awaited in both branches.
        "entity Hero : Player { score c: int\n async fn w() { await 5t }\n async fn g() { if c > 0 { await w() } else { await w() }\n data get entity @s SelectedItem } }",
        // A loop that runs at least once and always waits.
        "entity Hero : Player { async fn g() { for i in 0..3 { await 1t }\n data get entity @s SelectedItem } }",
        "entity Hero : Player { async fn g() { while true { await 1t }\n data get entity @s SelectedItem } }",
    ] {
        let body = format!("{hero}{start}");
        assert_eq!(diagnosed(&body), "", "{body}");
    }
    // An awaited coroutine that can return before its wait continues the
    // caller in the same chain.
    let body = format!(
        "entity Hero : Player {{ score c: int\n async fn w() {{ if c > 0 {{ return }}\n await 5t }}\n async fn g() {{ await w()\n data get entity @s SelectedItem }} }}{start}"
    );
    assert!(
        diagnosed(&body).starts_with("error: a player's NBT is serialized every tick here"),
        "{body}"
    );
}

#[test]
fn only_text_components_and_messages_have_selectors_to_read() {
    // NBT data that holds a component is not one the game resolves.
    for body in [
        "tick { data modify storage t:s msg set value {\"selector\":\"@a[nbt={OnGround:1b}]\"} }\n",
        "tick { function t:f {name:\"@a[nbt={OnGround:1b}]\"} }\nfn f() { }\n",
    ] {
        assert_eq!(diagnosed(body), "", "{body}");
    }
    // Each `@` of a message.
    let output = diagnosed("tick { say mail me@home@a[nbt={OnGround:1b}] }\n");
    assert!(
        output.starts_with("error: a player's NBT is serialized every tick here"),
        "{output}"
    );
}

#[test]
fn nbt_loaded_into_a_block_or_an_entity_resolves_its_components() {
    let error = "error: a player's NBT is serialized every tick here";
    for body in [
        "tick { summon minecraft:text_display 0 64 0 {text:{\"selector\":\"@a[nbt={OnGround:1b}]\"}} }\n",
        "tick { data merge block 0 64 0 {front_text:{messages:[{\"selector\":\"@a[nbt={OnGround:1b}]\"},\"\",\"\",\"\"]}} }\n",
        "tick { say @a[name=\"a]b\",nbt={OnGround:1b}] }\n",
    ] {
        let output = diagnosed(body);
        assert!(output.starts_with(error), "{body}\n{output}");
    }
}

#[test]
fn awaits_of_this_and_exits_from_attach_and_summon_are_followed() {
    let start = "\ntick { for h in @a[Hero] { start h.g() } }\n";
    // `await this.v()` of a coroutine declared later waits.
    let body = format!(
        "entity Hero : Player {{\n async fn g() {{ await w()\n data get entity @s SelectedItem }}\n async fn w() {{ await this.v() }}\n async fn v() {{ await 5t }} }}{start}"
    );
    assert_eq!(diagnosed(&body), "", "{body}");
    // A `return` in an `attach` body of an awaited coroutine, and a `break`
    // in a `summon` body, reach the read in the starting chain.
    for body in [
        format!(
            "entity Elite : Player {{ score lvl: int }}\nentity Hero : Player {{\n async fn w() {{ attach Elite {{ return }}\n await 5t }}\n async fn g() {{ await w()\n data get entity @s SelectedItem }} }}{start}"
        ),
        format!(
            "entity Hero : Player {{ score c: int\n async fn g() {{ while true {{ at this {{ summon Boss {{ break }} }} }}\n data get entity @s SelectedItem\n await 5t }} }}{start}"
        ),
    ] {
        assert!(
            diagnosed(&body).starts_with("error: a player's NBT is serialized every tick here"),
            "{body}\n{}",
            diagnosed(&body)
        );
    }
}

#[test]
fn a_const_if_is_followed_like_an_if_for_the_first_segment() {
    // D46 with D48: a `const if` whose branches all return ends the first
    // segment as an `if` with an `else` does.
    let body = "const FAST = 1\nentity Hero : Player { score c: int\n async fn g() { const if FAST > 0 { return } else { return }\n data get entity @s SelectedItem } }\ntick { for h in @a[Hero] { start h.g() } }\n";
    assert_eq!(diagnosed(body), "", "{body}");
}
