"""Generate tools/packs/seam-test-events2 (namespace `e2`): the advancement
condition shapes the layer-1 event lowering (#89) will emit, so that the
26.3 server says which spellings parse and which fire.

    python tools/gen_events2_pack.py
    python tools/mcserver.py run server-carpet tools/scenarios/facts-events-9.txt --pack tools/packs/seam-test-events2

Round 1 (2026-11-02) established the frame: `conditions.player`,
`conditions.entity` and `conditions.location` each take ONE loot condition
object keyed by `type` (the `loot_condition_type` registry): a bare entity
predicate fails with "No key type", a list with "Not a JSON object", and the
`condition` key of older versions is not read. So the shapes below wrap every
predicate in `{"type": "minecraft:entity_properties", "entity": "this",
"predicate": {...}}` or `{"type": "minecraft:block_state_property", ...}`.
Round 2 (same day) found that the entity predicate's `type` now names the
sub-predicate type (registry `entity_sub_predicate_type`), so the entity type
filter is `entity_type`; that `entity_tags` is a field of the entity
predicate; and that `block_state_property` is no longer a loot condition
type, so a block filter is `location_check` over a `block` predicate. One
advancement that fails to parse aborts the server start ("Failed to load
datapacks, can't proceed"), so every shape below is one expected to parse.
Round 3 asks which of them fire, and the firing order of two advancements on
one action.
"""
import json, pathlib, shutil

root = pathlib.Path("tools/packs/seam-test-events2")
if root.exists(): shutil.rmtree(root)


def w(rel, text):
    p = root / rel
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_text(text if isinstance(text, str) else json.dumps(text, indent=1), encoding="utf-8", newline="\n")


w("pack.mcmeta", {"pack": {"description": "seam event condition probes", "min_format": [121, 0], "max_format": [121, 0]}})
w("data/minecraft/tags/function/load.json", {"values": ["e2:init"]})
w("data/e2/function/init.mcfunction", "scoreboard objectives add e2 dummy\n")

HERO_TAG = "e2.Hero"


def entity(predicate):
    """A loot condition over the context's `this` entity."""
    return {"type": "minecraft:entity_properties", "entity": "this", "predicate": predicate}


def block(name):
    """A loot condition over the context's block: an id or a `#tag`."""
    return {"type": "minecraft:location_check", "predicate": {"block": {"blocks": name}}}


def adv(name, trigger, conditions=None):
    """An advancement whose reward counts `#<name>` in `e2`, records the firing
    order, and revokes itself so it can fire again."""
    criteria = {"k": {"trigger": trigger}}
    if conditions is not None:
        criteria["k"]["conditions"] = conditions
    w(f"data/e2/advancement/{name}.json", {"criteria": criteria, "rewards": {"function": f"e2:on_{name}"}})
    w(f"data/e2/function/on_{name}.mcfunction", f"""scoreboard players add #{name} e2 1
data modify storage e2:probe order append value "{name}"
advancement revoke @s only e2:{name}
""")


# --- the player's class on `conditions.player` -------------------------------
adv("k_plain", "minecraft:player_killed_entity", {"player": entity({"entity_type": "minecraft:player"})})
adv("k_nbt", "minecraft:player_killed_entity", {"player": entity({"nbt": f'{{Tags:["{HERO_TAG}"]}}'})})
# hypothetical spellings for scoreboard tags in an entity predicate
adv("k_tags_field", "minecraft:player_killed_entity", {"player": entity({"entity_tags": {"all_of": [HERO_TAG]}})})
# a scoreboard test on the player, the shape a `when`-like filter could use
adv("k_score", "minecraft:player_killed_entity",
    {"player": {"type": "minecraft:entity_scores", "entity": "this", "scores": {"e2": {"min": 1, "max": 1}}}})
# two conditions joined
adv("k_all", "minecraft:player_killed_entity",
    {"player": {"type": "minecraft:all_of", "terms": [entity({"entity_type": "minecraft:player"}), entity({"entity_tags": {"all_of": [HERO_TAG]}})]}})

# --- the victim on `conditions.entity` -----------------------------------------
adv("v_type", "minecraft:player_killed_entity", {"entity": entity({"entity_type": "minecraft:zombie"})})
adv("v_tag_nbt", "minecraft:player_killed_entity", {"entity": entity({"entity_type": "minecraft:zombie", "nbt": '{Tags:["e2.Target"]}'})})
adv("v_tags_field", "minecraft:player_killed_entity", {"entity": entity({"entity_type": "minecraft:zombie", "entity_tags": {"all_of": ["e2.Target"]}})})
adv("v_type_tag", "minecraft:player_killed_entity", {"entity": entity({"entity_type": "#minecraft:zombies"})})
# an unconditioned one, to count every kill
adv("k_any", "minecraft:player_killed_entity")

# --- firing order of two advancements on one action: `order_a` / `order_b`
# share the trigger with `k_any`; the storage list says who ran first.
adv("order_b", "minecraft:player_killed_entity")
adv("order_a", "minecraft:player_killed_entity")

# --- placed_block / item_used_on_block: `location` ---------------------------
adv("placed_stone", "minecraft:placed_block", {"location": block("minecraft:stone")})
adv("placed_dirt", "minecraft:placed_block", {"location": block("minecraft:dirt")})
adv("placed_tag", "minecraft:placed_block", {"location": block("#minecraft:stone_ore_replaceables")})
adv("placed_any", "minecraft:placed_block")
adv("use_on_table", "minecraft:item_used_on_block", {"location": block("minecraft:crafting_table")})
adv("use_on_stone", "minecraft:item_used_on_block", {"location": block("minecraft:stone")})
adv("use_on_any", "minecraft:item_used_on_block")

# --- changed_dimension: `to` ------------------------------------------------------
adv("dim_nether", "minecraft:changed_dimension", {"to": "minecraft:the_nether"})
adv("dim_end", "minecraft:changed_dimension", {"to": "minecraft:the_end"})
adv("dim_any", "minecraft:changed_dimension")

# --- consume_item with an item filter, the shape `on Player.consume <item>` emits
adv("eat_apple", "minecraft:consume_item", {"item": {"items": "minecraft:golden_apple"}})
adv("eat_bread", "minecraft:consume_item", {"item": {"items": "minecraft:bread"}})
adv("eat_tag", "minecraft:consume_item", {"item": {"items": "#minecraft:meat"}})
adv("eat_custom", "minecraft:consume_item",
    {"item": {"items": "minecraft:golden_apple", "predicates": {"minecraft:custom_data": {"grapnel": 1}}}})

# --- using_item while eating: does the item predicate, and its custom_data
# sub-predicate, apply to this trigger as it does to consume_item?
adv("use_any", "minecraft:using_item")
adv("use_apple", "minecraft:using_item", {"item": {"items": "minecraft:golden_apple"}})
adv("use_custom", "minecraft:using_item",
    {"item": {"items": "minecraft:golden_apple", "predicates": {"minecraft:custom_data": {"grapnel": 1}}}})

print("pack written:", sum(1 for _ in root.rglob("*") if _.is_file()), "files")
