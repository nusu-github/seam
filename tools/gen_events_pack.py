import json, pathlib, shutil
root = pathlib.Path("tools/packs/seam-test-events")
if root.exists(): shutil.rmtree(root)
def w(rel, text):
    p = root / rel; p.parent.mkdir(parents=True, exist_ok=True)
    p.write_text(text if isinstance(text, str) else json.dumps(text, indent=1), encoding="utf-8", newline="\n")
w("pack.mcmeta", {"pack": {"description": "seam event probes", "min_format": [121, 0], "max_format": [121, 0]}})
w("data/minecraft/tags/function/tick.json", {"values": ["ev:tick"]})
w("data/minecraft/tags/function/load.json", {"values": ["ev:init"]})
w("data/ev/function/init.mcfunction", """scoreboard objectives add ev dummy
scoreboard objectives add ev.kills dummy
scoreboard objectives add ev.joins dummy
scoreboard objectives add ev.deaths deathCount
scoreboard objectives add ev.jump minecraft.custom:minecraft.jump
scoreboard objectives add ev.leave minecraft.custom:minecraft.leave_game
scoreboard objectives add ev.kz minecraft.killed:minecraft.zombie
scoreboard objectives add ev.t trigger
scoreboard objectives add ev.hp health
scoreboard objectives add ev.pk playerKillCount
scoreboard objectives add ev.dmg minecraft.custom:minecraft.damage_dealt
scoreboard objectives add ev.taken minecraft.custom:minecraft.damage_taken
scoreboard objectives add ev.mined minecraft.mined:minecraft.grass_block
scoreboard objectives add ev.placed minecraft.used:minecraft.stone
scoreboard objectives add ev.sneak minecraft.custom:minecraft.sneak_time
scoreboard objectives add ev.walk minecraft.custom:minecraft.walk_one_cm
scoreboard objectives add ev.dt dummy
scoreboard objectives add ev.prev dummy
scoreboard players set #mode ev 0
""")
# ---- E1: player_killed_entity reward: row, timing, chain
w("data/ev/advancement/kill.json", {"criteria": {"k": {"trigger": "minecraft:player_killed_entity"}}, "rewards": {"function": "ev:on_kill"}})
w("data/ev/function/on_kill.mcfunction", """scoreboard players add @s ev.kills 1
summon marker ~ ~ ~ {Tags:["ev.at_kill"]}
execute store success score #kill.victim_alive ev if entity @e[tag=ev.Target,limit=1]
execute store success score #kill.victim_dt0 ev if entity @e[tag=ev.Target,limit=1,nbt={DeathTime:0s}]
execute store result score #kill.when ev run time query gametime
execute store success score #kill.in_ow ev if dimension minecraft:overworld
execute store success score #kill.s_is_player ev if entity @s[type=player]
execute store success score #kill.on_target ev on target run tag @s add ev.was_target
advancement revoke @s only ev:kill
function ev:count30
""")
w("data/ev/function/count30.mcfunction", "scoreboard players add #chain ev 1\n" * 30)
# ---- hurt triggers: the other entity through relations
w("data/ev/advancement/hurt_by.json", {"criteria": {"k": {"trigger": "minecraft:entity_hurt_player"}}, "rewards": {"function": "ev:on_hurt_by"}})
w("data/ev/function/on_hurt_by.mcfunction", """scoreboard players add #hurt_by ev 1
execute store success score #hurt_by.s_is_player ev if entity @s[type=player]
execute store success score #hurt_by.on_attacker ev on attacker run tag @s add ev.hit_me
execute store result score #hurt_by.hp ev run data get entity @s Health
execute store result score #hurt_by.when ev run time query gametime
advancement revoke @s only ev:hurt_by
""")
w("data/ev/advancement/hurt.json", {"criteria": {"k": {"trigger": "minecraft:player_hurt_entity"}}, "rewards": {"function": "ev:on_hurt"}})
w("data/ev/function/on_hurt.mcfunction", """scoreboard players add #hurt ev 1
execute store success score #hurt.on_target ev on target run tag @s add ev.i_hit
execute store result score #hurt.target_hp ev on target run data get entity @s Health
execute store result score #hurt.when ev run time query gametime
advancement revoke @s only ev:hurt
""")
# ---- other pushed triggers
for name, trig in [("placed", "minecraft:placed_block"), ("consume", "minecraft:consume_item"), ("using", "minecraft:using_item"),
                   ("used_on_block", "minecraft:item_used_on_block"), ("effects", "minecraft:effects_changed"), ("dim", "minecraft:changed_dimension"),
                   ("loc", "minecraft:location"), ("any_use", "minecraft:any_block_use"), ("enter", "minecraft:enter_block")]:
    w(f"data/ev/advancement/{name}.json", {"criteria": {"k": {"trigger": trig}}, "rewards": {"function": f"ev:on_{name}"}})
    w(f"data/ev/function/on_{name}.mcfunction", f"""scoreboard players add #{name} ev 1
execute if score #{name} ev matches ..2 run summon marker ~ ~ ~ {{Tags:["ev.at_{name}"]}}
execute store result score #{name}.when ev run time query gametime
execute store success score #{name}.in_ow ev if dimension minecraft:overworld
execute if score #{name}.revoke ev matches 1 run advancement revoke @s only ev:{name}
""")
# consume_item filtered to one custom item through its custom_data (the shape an `item` declaration would generate)
w("data/ev/advancement/consume_gold.json", {"criteria": {"k": {"trigger": "minecraft:consume_item", "conditions": {"item": {"items": "minecraft:golden_apple", "predicates": {"minecraft:custom_data": {"ev": "gold"}}}}}}, "rewards": {"function": "ev:on_consume_gold"}})
w("data/ev/function/on_consume_gold.mcfunction", "scoreboard players add #consume_gold ev 1\nadvancement revoke @s only ev:consume_gold\n")
w("data/ev/advancement/killed_player.json", {"criteria": {"k": {"trigger": "minecraft:entity_killed_player"}}, "rewards": {"function": "ev:on_killed_player"}})
w("data/ev/function/on_killed_player.mcfunction", "scoreboard players add #killed_player ev 1\nexecute store success score #killed_player.on_attacker ev on attacker run tag @s add ev.killer\n")
# tick trigger with a location predicate: a region
w("data/ev/advancement/region.json", {"criteria": {"k": {"trigger": "minecraft:tick", "conditions": {"player": {"type": "minecraft:entity_properties", "entity": "this", "predicate": {"location": {"position": {"z": {"min": 10, "max": 20}}}}}}}}, "rewards": {"function": "ev:on_region"}})
w("data/ev/function/on_region.mcfunction", "scoreboard players add #region ev 1\nexecute store result score #region.when ev run time query gametime\nexecute if score #region.revoke ev matches 1 run advancement revoke @s only ev:region\n")
# ---- inventory_changed fired three times in one tick?
w("data/ev/advancement/inv.json", {"criteria": {"k": {"trigger": "minecraft:inventory_changed"}}, "rewards": {"function": "ev:on_inv"}})
w("data/ev/function/on_inv.mcfunction", "scoreboard players add #inv ev 1\nexecute store result score #inv.when ev run time query gametime\nadvancement revoke @s only ev:inv\n")
w("data/ev/function/give3.mcfunction", "give @s minecraft:stone 1\ngive @s minecraft:stone 1\ngive @s minecraft:stone 1\nexecute store result score #give3.when ev run time query gametime\n")
# ---- tick trigger: join detection and per-tick firing
w("data/ev/advancement/tick_join.json", {"criteria": {"k": {"trigger": "minecraft:tick"}}, "rewards": {"function": "ev:on_tick_join"}})
w("data/ev/function/on_tick_join.mcfunction", "scoreboard players add @s ev.joins 1\nexecute store result score #join.when ev run time query gametime\nexecute if score @s ev.joins matches 1 store result score #join.first ev run time query gametime\nexecute if score #tick_join.revoke ev matches 1 run advancement revoke @s only ev:tick_join\n")
# ---- interaction entity
w("data/ev/advancement/interact.json", {"criteria": {"k": {"trigger": "minecraft:player_interacted_with_entity"}}, "rewards": {"function": "ev:on_interact"}})
w("data/ev/function/on_interact.mcfunction", "scoreboard players add #interact ev 1\nexecute store success score #interact.s_is_player ev if entity @s[type=player]\nexecute store success score #interact.on_target ev on target run tag @s add ev.interacted\nadvancement revoke @s only ev:interact\n")
# ---- enchantment effects
w("data/ev/enchantment/probe.json", {
  "description": "Probe", "supported_items": "minecraft:stick", "weight": 1, "max_level": 1,
  "min_cost": {"base": 1, "per_level_above_first": 0}, "max_cost": {"base": 1, "per_level_above_first": 0},
  "anvil_cost": 1, "slots": ["mainhand"],
  "effects": {
    "minecraft:post_attack": [{"enchanted": "attacker", "affected": "victim", "effect": {"type": "minecraft:run_function", "function": "ev:ench/hit_victim"}},
                              {"enchanted": "attacker", "affected": "attacker", "effect": {"type": "minecraft:run_function", "function": "ev:ench/hit_attacker"}}],
    "minecraft:tick": [{"effect": {"type": "minecraft:run_function", "function": "ev:ench/tick"}}],
    "minecraft:hit_block": [{"effect": {"type": "minecraft:run_function", "function": "ev:ench/block"}}],
    "minecraft:location_changed": [{"effect": {"type": "minecraft:run_function", "function": "ev:ench/move"}}]
  }})
for name in ["hit_victim", "hit_attacker", "tick", "block", "move"]:
    w(f"data/ev/function/ench/{name}.mcfunction", f"""scoreboard players add #e.{name} ev 1
execute if score #e.{name} ev matches ..2 run summon marker ~ ~ ~ {{Tags:["ev.at_{name}"]}}
execute store success score #e.{name}.player ev if entity @s[type=player]
execute store success score #e.{name}.zombie ev if entity @s[type=zombie]
execute store result score #e.{name}.when ev run time query gametime
""")
# ---- dialog
w("data/ev/dialog/shop.json", {"type": "minecraft:multi_action", "title": "Shop", "body": [{"type": "minecraft:plain_message", "contents": "Buy something?"}],
  "actions": [{"label": "Buy", "action": {"type": "minecraft:run_command", "command": "trigger ev.t set 1"}},
              {"label": "Sell", "action": {"type": "minecraft:run_command", "command": "function ev:on_sell"}}],
  "exit_action": {"label": "Close"}})
w("data/ev/function/on_sell.mcfunction", "scoreboard players add #sell ev 1\n")
# ---- E4: death watch for mobs
w("data/ev/function/deathwatch.mcfunction", """execute as @e[type=zombie,tag=ev.D] run scoreboard players add #dw.seen ev 1
execute as @e[type=zombie,tag=ev.D,nbt={DeathTime:1s}] run scoreboard players add #dw.dt1 ev 1
execute as @e[type=zombie,tag=ev.D,nbt={DeathTime:19s}] run scoreboard players add #dw.dt19 ev 1
execute as @e[type=zombie,tag=ev.D,nbt={DeathTime:20s}] run scoreboard players add #dw.dt20 ev 1
execute as @e[type=zombie,tag=ev.D] store result score @s ev.dt run data get entity @s DeathTime
execute as @e[type=zombie,tag=ev.D] if score @s ev.dt matches 1.. unless score @s ev.prev matches 1.. run scoreboard players add #dw.first ev 1
execute as @e[type=zombie,tag=ev.D] run scoreboard players operation @s ev.prev = @s ev.dt
execute as @e[type=zombie,tag=ev.D] store result score #dw.last_dt ev run data get entity @s DeathTime
execute as @e[type=zombie,tag=ev.D] store result score #dw.last_when ev run time query gametime
""")
# ---- E2: bulk tick-trigger advancements and scan equivalents
never = {"type": "minecraft:entity_properties", "entity": "this", "predicate": {"location": {"position": {"y": {"min": 1000}}}}}
w("data/ev/predicate/never.json", never)
for i in range(100):
    w(f"data/ev/advancement/bulk_never/t{i}.json", {"criteria": {"k": {"trigger": "minecraft:tick", "conditions": {"player": never}}}, "rewards": {"function": "ev:bulk_noop"}})
    w(f"data/ev/advancement/bulk_pass/t{i}.json", {"criteria": {"k": {"trigger": "minecraft:tick"}}, "rewards": {"function": f"ev:bulk_pass/r{i}"}})
    w(f"data/ev/function/bulk_pass/r{i}.mcfunction", f"scoreboard players add #bulk ev 1\nexecute if score #pass.revoke ev matches 1 run advancement revoke @s only ev:bulk_pass/t{i}\n")
w("data/ev/function/grant_then_read.mcfunction", "advancement grant @s only ev:kill\nscoreboard players operation #grant.kills_after ev = @s ev.kills\n")
w("data/ev/function/bulk_noop.mcfunction", "scoreboard players add #bulk ev 1\n")
w("data/ev/function/scan_never.mcfunction", "execute as @a if predicate ev:never run function ev:bulk_noop\n" * 100)
w("data/ev/function/scan_pass.mcfunction", "execute as @a run function ev:bulk_noop\n" * 100)
w("data/ev/function/revoke_never.mcfunction", "".join(f"advancement revoke @s only ev:bulk_never/t{i}\n" for i in range(100)))
w("data/ev/function/revoke_pass.mcfunction", "".join(f"advancement revoke @s only ev:bulk_pass/t{i}\n" for i in range(100)))
w("data/ev/function/grant_never.mcfunction", "".join(f"advancement grant @s only ev:bulk_never/t{i}\n" for i in range(100)))
w("data/ev/function/grant_pass.mcfunction", "".join(f"advancement grant @s only ev:bulk_pass/t{i}\n" for i in range(100)))
# ---- E10: shadow objective diff over N mobs (on change hp)
w("data/ev/function/diff.mcfunction", "execute unless score @s ev.dt = @s ev.prev run scoreboard players add #diff.fired ev 1\nscoreboard players operation @s ev.prev = @s ev.dt\n")
w("data/ev/function/shadow.mcfunction", "execute as @e[type=zombie,tag=ev.S] store result score @s ev.dt run data get entity @s Health\nexecute as @e[type=zombie,tag=ev.S] run function ev:diff\n")
w("data/ev/function/shadow_score.mcfunction", "execute as @e[type=zombie,tag=ev.S] run function ev:diff\n")
w("data/ev/function/shadow_nbt.mcfunction", "execute as @e[type=zombie,tag=ev.S,nbt={DeathTime:1s}] run scoreboard players add #diff.fired ev 1\n")
w("data/ev/function/summon100.mcfunction", "summon zombie ~ ~ ~ {Tags:[\"ev.S\"],NoAI:1b,Silent:1b,PersistenceRequired:1b}\n" * 100)
w("data/ev/function/tick.mcfunction", """execute if score #mode ev matches 1 run function ev:scan_never
execute if score #mode ev matches 2 run function ev:scan_pass
execute if score #mode ev matches 3 run function ev:deathwatch
execute if score #mode ev matches 4 run function ev:shadow
execute if score #mode ev matches 5 run function ev:shadow_score
execute if score #mode ev matches 6 run function ev:shadow_nbt
""")
print("pack written:", sum(1 for _ in root.rglob("*") if _.is_file()), "files")

ep_root = pathlib.Path("tools/packs/seam-test-epoch")
if ep_root.exists(): shutil.rmtree(ep_root)
def w_ep(rel, text):
    p = ep_root / rel; p.parent.mkdir(parents=True, exist_ok=True)
    p.write_text(text if isinstance(text, str) else json.dumps(text, indent=1), encoding="utf-8", newline="\n")
w_ep("pack.mcmeta", {"pack": {"description": "epoch probe", "min_format": [101, 1], "max_format": [101, 1]}})
w_ep("data/minecraft/tags/function/load.json", {"values": ["ep:load"]})
w_ep("data/ep/function/load.mcfunction", """scoreboard objectives add ep dummy
scoreboard players add #loads ep 1
execute store result score #present ep if entity @a
execute unless entity @a run scoreboard players add #epoch ep 1
""")
