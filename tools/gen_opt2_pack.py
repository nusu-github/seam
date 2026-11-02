"""Generate tools/packs/seam-test-opt2 (namespace `o2`): the second round of
lowering probes, compared in tools/scenarios/facts-opt-5..8.txt.

    python tools/gen_opt2_pack.py

Same layout as gen_opt_pack.py: `o2:v/<name>` is a variant, `o2:m/<name>`
measures its chain cost (cost = 997 - #c under max_command_sequence_length
1000), `o2:r/<name>` repeats it for timing and `o2:tick` dispatches on `#mode`.
Also writes tools/scenarios/facts-opt-6.txt (the timing run over entities).
"""
import json, pathlib, shutil

root = pathlib.Path("tools/packs/seam-test-opt2")
if root.exists():
    shutil.rmtree(root)


def w(rel, text):
    p = root / rel
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_text(text if isinstance(text, str) else json.dumps(text, indent=1), encoding="utf-8", newline="\n")


def fn(name, lines):
    w(f"data/o2/function/{name}.mcfunction", "".join(l + "\n" for l in lines))


def pred(name, body):
    w(f"data/o2/predicate/{name}.json", body)


w("pack.mcmeta", {"pack": {"description": "seam lowering probes 2", "min_format": [121, 0], "max_format": [121, 0]}})
w("data/minecraft/tags/function/tick.json", {"values": ["o2:tick"]})
w("data/minecraft/tags/function/load.json", {"values": ["o2:init"]})

objectives = ["o2", "o2.id", "f", "hp", "a", "a.prev", "px"]
fn("init", [f"scoreboard objectives add {o} dummy" for o in objectives] + ["scoreboard players set #mode o2 0", "scoreboard players set #g o2 1"])
fn("count1000", ["scoreboard players add #c o2 1"] * 1000)
fn("body3", ["scoreboard players add #b o2 1"] * 3)
fn("empty", [])
fn("noop", ["scoreboard players add #bulk o2 1"])
fn("cond_true", ["return 1"])
fn("cond_false", ["return 0"])
fn("cond_score", ["execute if score #g o2 matches 1 run return 1", "return 0"])

# ---- entities
#   o2.E: 100 markers at 0 -60 20; 10 of them (o2.M) have data:{hp:5} and f=1, the rest data:{hp:1}
#   o2.A: 100 armor stands at 20 -60 0; 10 hold a stick with custom_data {k:1} (o2.AM), the rest an apple
#   o2.R5: 5 markers at 0 -60 0 with o2.id, data:{id:n} and storage o2:e/<n> {x:1,y:2}
#   o2.N: noise markers at 0 -60 -20 (1000 per call)
fn("summon_e", ['summon marker ~ ~ ~ {Tags:["o2.E"],data:{hp:1}}'] * 90 +
               ['summon marker ~ ~ ~ {Tags:["o2.E","o2.M"],data:{hp:5}}'] * 10 +
               ["scoreboard players set @e[type=marker,tag=o2.E] f 0", "scoreboard players set @e[type=marker,tag=o2.M] f 1",
                "scoreboard players set @e[type=marker,tag=o2.E] a 1", "scoreboard players set @e[type=marker,tag=o2.E] a.prev 1"])
stand = '{Tags:["o2.A"%s],Marker:1b,Invisible:1b,NoGravity:1b,equipment:{mainhand:{id:"%s",count:1%s}}}'
fn("summon_a", ["summon armor_stand ~ ~ ~ " + stand % ("", "minecraft:apple", "")] * 90 +
               ["summon armor_stand ~ ~ ~ " + stand % (',"o2.AM"', "minecraft:stick", ',components:{"minecraft:custom_data":{k:1}}')] * 10 +
               ["scoreboard players set @e[type=armor_stand,tag=o2.A] f 0", "scoreboard players set @e[type=armor_stand,tag=o2.AM] f 1"])
fn("summon_r5", ['summon marker ~ ~ ~ {Tags:["o2.R5"]}'] * 5 + ["execute as @e[type=marker,tag=o2.R5] run function o2:setup_rec"])
fn("setup_rec.m", ["$data modify storage o2:e/$(id) r set value {x:$(id),y:2}"])
fn("summon_n", ['summon marker ~ ~ ~ {Tags:["o2.N"]}'] * 1000)
fn("summon_r", ['summon marker ~ ~ ~ {Tags:["o2.R"]}'] * 100 + ["execute as @e[type=marker,tag=o2.R] run function o2:setup_rec"])
fn("setup_rec", ["scoreboard players add #id o2 1", "scoreboard players operation @s o2.id = #id o2",
                 "execute store result entity @s data.id int 1 run scoreboard players get @s o2.id",
                 "function o2:setup_rec.m with entity @s data"])

variants = {}


def variant(name, lines, reps=100):
    fn(f"v/{name}", lines)
    variants[name] = reps


# ---- R1 record pieces, added one at a time over 5 entities (chain per entity = (cost - 2) / 5)
STORE = "execute store result storage o2:args id int 1 run scoreboard players get @s o2.id"
fn("v/rp.l", ["$data modify storage o2:cur rec set from storage o2:e/$(id) r"])
fn("v/rp.s", ["$data modify storage o2:e/$(id) r set from storage o2:cur rec"])
EXEC = "execute store result storage o2:cur rec.x int 1 run scoreboard players add #b o2 1"
pieces = {
    "rp0": [],
    "rp1": [STORE],
    "rp2": [STORE, "function o2:v/rp.l with storage o2:args"],
    "rp3": [STORE, "function o2:v/rp.l with storage o2:args", EXEC],
    "rp4": [STORE, "function o2:v/rp.l with storage o2:args", EXEC, "function o2:v/rp.s with storage o2:args"],
    "rp5": [STORE, "function o2:v/rp.l with storage o2:args", EXEC, EXEC, EXEC, "function o2:v/rp.s with storage o2:args"],
    "rp6": ["function o2:v/rp.l with entity @s data", EXEC, "function o2:v/rp.s with entity @s data"],
    "rp7": ["function o2:v/rp.l with entity @s data"],
    "rp8": ["function o2:v/rp.l with storage o2:args"],
}
for name, body in pieces.items():
    fn(f"v/{name}.0", body)
    variant(name, [f"execute as @e[type=marker,tag=o2.R5] run function o2:v/{name}.0"], reps=20)

# ---- R1b corrected record forms over 100 (misses) and 5 (hits) entities: per-statement macro vs load/save
for tag in ("R", "R5"):
    for S in (1, 3, 10):
        t = tag.lower()
        name = f"rl_mac_{S}_{t}"
        for j in range(S):
            fn(f"v/{name}.m{j}", ["$execute store result storage o2:e/$(id) r.x int 1 run scoreboard players add #b o2 1"])
        fn(f"v/{name}.0", [f"function o2:v/{name}.m{j} with entity @s data" for j in range(S)])
        variant(name, [f"execute as @e[type=marker,tag=o2.{tag}] run function o2:v/{name}.0"], reps=1)
        name = f"rl_ls_{S}_{t}"
        fn(f"v/{name}.0", ["function o2:v/rp.l with entity @s data"] + [EXEC] * S + ["function o2:v/rp.s with entity @s data"])
        variant(name, [f"execute as @e[type=marker,tag=o2.{tag}] run function o2:v/{name}.0"], reps=1)
        name = f"rl_sc_{S}_{t}"
        fn(f"v/{name}.0", ["scoreboard players add @s px 1"] * S)
        variant(name, [f"execute as @e[type=marker,tag=o2.{tag}] run function o2:v/{name}.0"], reps=1)

# ---- R2 nbt checks over 100 markers, 10 match
pred("hp5", {"type": "minecraft:entity_properties", "entity": "this", "predicate": {"nbt": "{data:{hp:5}}"}})
variant("nbt_ifdata", ["execute as @e[type=marker,tag=o2.E] if data entity @s {data:{hp:5}} run function o2:body3"], reps=1)
variant("nbt_sel", ["execute as @e[type=marker,tag=o2.E,nbt={data:{hp:5}}] run function o2:body3"], reps=1)
variant("nbt_pred", ["execute as @e[type=marker,tag=o2.E,predicate=o2:hp5] run function o2:body3"], reps=1)
variant("nbt_ifpred", ["execute as @e[type=marker,tag=o2.E] if predicate o2:hp5 run function o2:body3"], reps=1)
variant("nbt_cache", ["execute as @e[type=marker,tag=o2.E] store result score @s hp run data get entity @s data.hp",
                      "execute as @e[type=marker,tag=o2.E,scores={hp=5}] run function o2:body3"], reps=1)
variant("nbt_score", ["execute as @e[type=marker,tag=o2.E,scores={f=1}] run function o2:body3"], reps=1)

# ---- R3 item checks over 100 armor stands, 10 match
pred("stick", {"type": "minecraft:entity_properties", "entity": "this", "predicate": {"equipment": {"mainhand": {"items": "minecraft:stick"}}}})
variant("it_items", ["execute as @e[type=armor_stand,tag=o2.A] if items entity @s weapon.mainhand minecraft:stick run function o2:body3"], reps=1)
variant("it_cd", ["execute as @e[type=armor_stand,tag=o2.A] if items entity @s weapon.mainhand *[custom_data~{k:1}] run function o2:body3"], reps=1)
variant("it_data", ['execute as @e[type=armor_stand,tag=o2.A] if data entity @s {equipment:{mainhand:{id:"minecraft:stick"}}} run function o2:body3'], reps=1)
variant("it_pred", ["execute as @e[type=armor_stand,tag=o2.A,predicate=o2:stick] run function o2:body3"], reps=1)
variant("it_score", ["execute as @e[type=armor_stand,tag=o2.A,scores={f=1}] run function o2:body3"], reps=1)

# ---- R4 `every 5t`: counter in tick vs self-rescheduling `schedule`
fn("v/ev_body", ["scoreboard players set #t o2 0", "scoreboard players add #ev o2 1"])
variant("ev_cnt", ["scoreboard players add #t o2 1", "execute if score #t o2 matches 5.. run function o2:v/ev_body"], reps=1)
for i in range(100):
    fn(f"v/ev_body{i}", [f"scoreboard players set #t{i} o2 0", "scoreboard players add #ev o2 1"])
variant("ev_cnt100", sum(([f"scoreboard players add #t{i} o2 1", f"execute if score #t{i} o2 matches 5.. run function o2:v/ev_body{i}"] for i in range(100)), []), reps=1)
fn("sched/one", ["scoreboard players add #ev o2 1", "schedule function o2:sched/one 5t"])
fn("sched/one_1t", ["scoreboard players add #ev o2 1", "schedule function o2:sched/one_1t 1t"])
for i in range(100):
    fn(f"sched/s{i}", ["scoreboard players add #ev o2 1", f"schedule function o2:sched/s{i} 5t"])
fn("sched/start100", [f"function o2:sched/s{i}" for i in range(100)])
fn("sched/clear100", [f"schedule clear o2:sched/s{i}" for i in range(100)])

# ---- R5 `on change` of a score over 100 markers (no change happens)
fn("chg_fire", ["scoreboard players add #chg o2 1"])
fn("v/chg_fn.0", ["execute unless score @s a = @s a.prev run function o2:chg_fire", "scoreboard players operation @s a.prev = @s a"])
variant("chg_fn", ["execute as @e[type=marker,tag=o2.E] run function o2:v/chg_fn.0"], reps=1)
variant("chg_lines", ["execute as @e[type=marker,tag=o2.E] unless score @s a = @s a.prev run function o2:chg_fire",
                      "execute as @e[type=marker,tag=o2.E] run scoreboard players operation @s a.prev = @s a"], reps=1)

# ---- R6 selector scans (10 of the 100 markers match; noise markers added by the scenario)
variant("sc_tag", ["execute if entity @e[tag=o2.M]"])
variant("sc_type_tag", ["execute if entity @e[type=marker,tag=o2.M]"])
variant("sc_limit1", ["execute if entity @e[type=marker,tag=o2.M,limit=1]"])
variant("sc_type", ["execute if entity @e[type=marker]"])
variant("sc_scores", ["execute if entity @e[type=marker,tag=o2.E,scores={f=1}]"])
variant("sc_dist", ["execute if entity @e[type=marker,tag=o2.M,x=0,y=-60,z=20,distance=..8]"])
variant("sc_n", ["execute if entity @n[type=marker,tag=o2.M]"])
variant("sc_as_fn", ["execute as @e[type=marker,tag=o2.M] run function o2:empty"], reps=10)

# ---- R7 globals: score vs storage, `if function`
variant("g_score_set", ["scoreboard players set #g o2 1"])
variant("g_stor_set", ["data modify storage o2:g v set value 1"])
variant("g_score_if", ["execute if score #g o2 matches 1 run scoreboard players add #b o2 1"])
variant("g_stor_if", ["execute if data storage o2:g {v:1} run scoreboard players add #b o2 1"])
variant("g_stor_get", ["execute store result score #b o2 run data get storage o2:g v"])
variant("g_fn_if", ["execute if function o2:cond_true run scoreboard players add #b o2 1"])
variant("g_fn_if_score", ["execute if function o2:cond_score run scoreboard players add #b o2 1"])

# ---- R8 players: 100 tick-trigger advancements per predicate kind, never passing; tick-function scans for comparison
kinds = {
    "nbt": {"type": "minecraft:entity_properties", "entity": "this", "predicate": {"nbt": "{seam_never:1b}"}},
    "items": {"type": "minecraft:entity_properties", "entity": "this", "predicate": {"equipment": {"mainhand": {"items": "minecraft:diamond"}}}},
    "score": {"type": "minecraft:entity_scores", "entity": "this", "scores": {"o2": {"min": 999}}},
    "loc": {"type": "minecraft:location_check", "predicate": {"position": {"y": {"min": 1000}}}},
}
for kind, p in kinds.items():
    pred(f"never_{kind}", p)
    for i in range(100):
        w(f"data/o2/advancement/never_{kind}/t{i}.json", {"criteria": {"k": {"trigger": "minecraft:tick", "conditions": {"player": p}}}, "rewards": {"function": "o2:noop"}})
    fn(f"adv/revoke_{kind}", [f"advancement revoke @s only o2:never_{kind}/t{i}" for i in range(100)])
    fn(f"adv/grant_{kind}", [f"advancement grant @s only o2:never_{kind}/t{i}" for i in range(100)])
variant("pl_nbt", ["execute as @a if data entity @s {seam_never:1b} run function o2:noop"] * 100, reps=1)
variant("pl_items", ["execute as @a if items entity @s weapon.mainhand minecraft:diamond run function o2:noop"] * 100, reps=1)
variant("pl_score", ["execute as @a[scores={o2=999..}] run function o2:noop"] * 100, reps=1)
variant("pl_pred_nbt", ["execute as @a if predicate o2:never_nbt run function o2:noop"] * 100, reps=1)

# ---- wrappers and tick dispatcher
tick = []
for n, (name, reps) in enumerate(variants.items(), start=1):
    fn(f"m/{name}", [f"function o2:v/{name}", "function o2:count1000"])
    fn(f"r/{name}", [f"function o2:v/{name}"] * reps)
    tick.append(f"execute if score #mode o2 matches {n} run function o2:r/{name}")
fn("tick", tick)
modes = {name: n for n, name in enumerate(variants, start=1)}
w("modes.json", modes)
print("pack written:", sum(1 for _ in root.rglob("*") if _.is_file()), "files;", len(variants), "variants")
print(" ".join(f"{n}={v}" for v, n in modes.items()))

# ---- facts-opt-6.txt: timing over entities (two sprints per mode, the second counts)
SETUP = """# Timing round 2: record pieces, nbt/item checks, on-change, scans with 100 -> 1100 -> 5100 markers, globals
forceload add -32 -32 32 32
!wait 2
gamerule advance_time false
gamerule spawn_mobs false
kill @e[type=!player]
scoreboard players reset * o2
scoreboard players set #mode o2 0
scoreboard players set #g o2 1
execute positioned 0 -60 20 run function o2:summon_e
execute positioned 20 -60 0 run function o2:summon_a
execute positioned 0 -60 0 run function o2:summon_r5
execute positioned -20 -60 0 run function o2:summon_r
scoreboard players reset #id o2
execute if entity @e[type=marker,tag=o2.M]
!expect Count: 10
execute if entity @e[type=armor_stand,tag=o2.AM]
!expect Count: 10
execute if entity @e[type=marker,tag=o2.R5]
!expect Count: 5
execute if entity @e[type=marker,tag=o2.R]
!expect Count: 100
data get storage o2:e/3
data get entity @e[type=marker,tag=o2.R,limit=1,sort=nearest] data
"""


def sprint(mode, wait=6, ticks=3000):
    return f"scoreboard players set #mode o2 {mode}\ntick sprint {ticks}\n!wait {wait}\ntick sprint {ticks}\n!wait {wait}\n"


def group(prefix):
    return [n for n in variants if n.startswith(prefix)]


s = SETUP + "# A: baseline\n" + sprint(0, 5)
s += "# B: record pieces over 5 entities (x20 per tick)\n" + "".join(sprint(modes[n]) for n in group("rp"))
s += "# B2: corrected record forms, 100 entities (misses) and 5 (hits)\n" + "".join(sprint(modes[n], 12, 2000) for n in group("rl_"))
s += "# C: nbt checks, 100 markers\n" + "".join(sprint(modes[n]) for n in group("nbt_"))
s += "# D: item checks, 100 armor stands\n" + "".join(sprint(modes[n]) for n in group("it_"))
s += "# E: on change, 100 markers\n" + "".join(sprint(modes[n]) for n in group("chg_"))
s += "# F: globals and if function (x100 per tick)\n" + "".join(sprint(modes[n]) for n in group("g_"))
s += "# G: scans with 100 markers (x100 per tick)\n" + "".join(sprint(modes[n]) for n in group("sc_"))
s += "# H: scans with 1100 markers\nexecute positioned 0 -60 -20 run function o2:summon_n\n!wait 1\n" + sprint(0) + "".join(sprint(modes[n], 10, 2000) for n in group("sc_"))
s += "# I: scans with 5100 markers\n" + "execute positioned 0 -60 -20 run function o2:summon_n\n" * 4 + "!wait 1\nexecute if entity @e[type=marker,tag=o2.N]\n!expect Count: 5000\n" + sprint(0) + "".join(sprint(modes[n], 14, 2000) for n in group("sc_"))
s += "# J: nbt checks again with 5100 markers in the world\n" + sprint(modes["nbt_sel"], 14, 2000) + sprint(modes["nbt_score"], 14, 2000) + sprint(modes["chg_fn"], 14, 2000)
s += "kill @e[type=marker,tag=o2.N]\n" + sprint(0)
pathlib.Path("tools/scenarios/facts-opt-6.txt").write_text(s, encoding="utf-8", newline="\n")
print("scenario written: tools/scenarios/facts-opt-6.txt")
