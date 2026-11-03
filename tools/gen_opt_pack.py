"""Generate tools/packs/seam-test-opt: lowering variants whose chain cost and
tick time are compared in tools/scenarios/facts-opt-*.txt.

    python tools/gen_opt_pack.py

Every variant is a function `opt:v/<name>`. `opt:m/<name>` measures its chain
cost (run it under `max_command_sequence_length 1000`: cost = 997 - #c, as
the entry call and the calls of `v/<name>` and `count1000` count 1 each), and
`opt:r/<name>` repeats it for the timing runs (`#mode` selects one in `opt:tick`).
"""
import json, pathlib, shutil

root = pathlib.Path("tools/packs/seam-test-opt")
if root.exists():
    shutil.rmtree(root)


def w(rel, text):
    p = root / rel
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_text(text if isinstance(text, str) else json.dumps(text, indent=1), encoding="utf-8", newline="\n")


def fn(name, lines):
    w(f"data/opt/function/{name}.mcfunction", "".join(l + "\n" for l in lines))


w("pack.mcmeta", {"pack": {"description": "seam lowering probes", "min_format": [121, 0], "max_format": [121, 0]}})
w("data/minecraft/tags/function/tick.json", {"values": ["opt:tick"]})
w("data/minecraft/tags/function/load.json", {"values": ["opt:init"]})
w("data/opt/predicate/f1.json", {"type": "minecraft:entity_scores", "entity": "this", "scores": {"f": 1}})

fn("init", [
    "scoreboard objectives add opt dummy", "scoreboard objectives add opt.id dummy", "scoreboard objectives add f dummy",
    *[f"scoreboard objectives add {s} dummy" for s in ["px", "py", "pz", "vx", "vy", "vz"]],
    "scoreboard players set #mode opt 0", "scoreboard players set #cond opt 1", "scoreboard players set #v opt 0",
    "scoreboard players set #a opt 1", "scoreboard players set #b3 opt 3", "scoreboard players set #c3 opt 1",
])
fn("count1000", ["scoreboard players add #c opt 1"] * 1000)
fn("body3", ["scoreboard players add #b opt 1"] * 3)
fn("body3b", ["scoreboard players add #bb opt 1"] * 3)
fn("body1", ["scoreboard players add #b opt 1"])
fn("empty", [])

variants = {}   # name -> (lines of opt:v/<name>, reps for timing, reps use #v cycling over k)


def variant(name, lines, reps=100, cycle=None):
    fn(f"v/{name}", lines)
    variants[name] = (reps, cycle)


# ---- X1 if / else
variant("if_a", ["execute if score #cond opt matches 1 run function opt:body3",
                 "execute unless score #cond opt matches 1 run function opt:body3b"])
variant("if_b", ["execute if score #cond opt matches 1 run return run function opt:body3",
                 "function opt:body3b"])
variant("if_c", ["execute if score #cond opt matches 1 run scoreboard players add #b opt 1"] * 3 +
                ["execute unless score #cond opt matches 1 run scoreboard players add #bb opt 1"] * 3)
variant("if_1fn", ["execute if score #cond opt matches 1 run function opt:body1"])
variant("if_1inl", ["execute if score #cond opt matches 1 run scoreboard players add #b opt 1"])

# ---- X2 dispatch over k arms
for k in (4, 16, 64):
    for i in range(k):
        fn(f"arm{k}/a{i}", ["scoreboard players add #b opt 1"] * 3)
    variant(f"sw_lin_{k}", [f"execute if score #v opt matches {i} run function opt:arm{k}/a{i}" for i in range(k)], reps=50, cycle=k)
    variant(f"sw_ret_{k}", [f"execute if score #v opt matches {i} run return run function opt:arm{k}/a{i}" for i in range(k)], reps=50, cycle=k)

    def node(lo, hi, name):
        if hi - lo == 1:
            return [f"function opt:arm{k}/a{lo}"]
        mid = (lo + hi) // 2
        fn(f"v/{name}.l", node(lo, mid, f"{name}.l"))
        fn(f"v/{name}.r", node(mid, hi, f"{name}.r"))
        return [f"execute if score #v opt matches {lo}..{mid - 1} run return run function opt:v/{name}.l",
                f"function opt:v/{name}.r"]
    variant(f"sw_tree_{k}", node(0, k, f"sw_tree_{k}"), reps=50, cycle=k)
    fn(f"v/sw_mac_{k}.m", [f"$function opt:arm{k}/a$(v)"])
    variant(f"sw_mac_{k}", ["execute store result storage opt:args v int 1 run scoreboard players get #v opt",
                            f"function opt:v/sw_mac_{k}.m with storage opt:args"], reps=50, cycle=k)

# ---- X3 fork filtering: 100 markers `opt.E`, 10 of them with f = 1
fn("v/fk_body.0", ["execute if score @s f matches 1 run function opt:body3"])
variant("fk_body", ["execute as @e[type=marker,tag=opt.E] run function opt:v/fk_body.0"], reps=1)
variant("fk_mod", ["execute as @e[type=marker,tag=opt.E] if score @s f matches 1 run function opt:body3"], reps=1)
variant("fk_sel", ["execute as @e[type=marker,tag=opt.E,scores={f=1}] run function opt:body3"], reps=1)
variant("fk_pred", ["execute as @e[type=marker,tag=opt.E,predicate=opt:f1] run function opt:body3"], reps=1)
variant("fk_ifpred", ["execute as @e[type=marker,tag=opt.E] if predicate opt:f1 run function opt:body3"], reps=1)

# ---- X4 counted loops, 100 iterations of one command
fn("v/lp_cur.h", ["execute if score #i opt matches ..99 run function opt:v/lp_cur.b",
                  "execute unless score #i opt matches ..99 run function opt:empty"])
fn("v/lp_cur.b", ["scoreboard players add #b opt 1", "scoreboard players add #i opt 1", "function opt:v/lp_cur.h"])
variant("lp_cur", ["scoreboard players set #i opt 0", "function opt:v/lp_cur.h"], reps=10)
fn("v/lp_tail.b", ["scoreboard players add #b opt 1", "scoreboard players add #i opt 1",
                   "execute if score #i opt matches ..99 run function opt:v/lp_tail.b"])
variant("lp_tail", ["scoreboard players set #i opt 0", "function opt:v/lp_tail.b"], reps=10)
variant("lp_unroll", ["scoreboard players add #b opt 1"] * 100, reps=10)
fn("v/lp_x4.b", ["scoreboard players add #b opt 1"] * 4 + ["scoreboard players add #i opt 4",
                 "execute if score #i opt matches ..99 run function opt:v/lp_x4.b"])
variant("lp_x4", ["scoreboard players set #i opt 0", "function opt:v/lp_x4.b"], reps=10)

# ---- X5 entity records: markers `opt.R` (100) and `opt.R5` (5) with opt.id and storage opt:e/<id> {x,y}
fn("setup_rec.m", ["$data modify storage opt:e/$(id) x set value 1", "$data modify storage opt:e/$(id) y set value 2"])
fn("setup_rec", ["scoreboard players add #id opt 1", "scoreboard players operation @s opt.id = #id opt",
                 "execute store result storage opt:args id int 1 run scoreboard players get @s opt.id",
                 "function opt:setup_rec.m with storage opt:args"])
for tag in ("R", "R5"):
    for S in (1, 3, 10):
        name = f"rec_mac_{S}_{tag.lower()}"
        body = []
        for j in range(S):
            fn(f"v/{name}.m{j}", ["$execute store result score #b opt run data get storage opt:e/$(id) x"])
            body += ["execute store result storage opt:args id int 1 run scoreboard players get @s opt.id",
                     f"function opt:v/{name}.m{j} with storage opt:args"]
        fn(f"v/{name}.0", body)
        variant(name, [f"execute as @e[type=marker,tag=opt.{tag}] run function opt:v/{name}.0"], reps=1)
        name = f"rec_load_{S}_{tag.lower()}"
        fn(f"v/{name}.l", ["$data modify storage opt:cur rec set from storage opt:e/$(id)"])
        fn(f"v/{name}.s", ["$data modify storage opt:e/$(id) set from storage opt:cur rec"])
        fn(f"v/{name}.0", ["execute store result storage opt:args id int 1 run scoreboard players get @s opt.id",
                           f"function opt:v/{name}.l with storage opt:args"] +
                          ["execute store result score #b opt run data get storage opt:cur rec.x"] * S +
                          [f"function opt:v/{name}.s with storage opt:args"])
        variant(name, [f"execute as @e[type=marker,tag=opt.{tag}] run function opt:v/{name}.0"], reps=1)
        name = f"rec_score_{S}_{tag.lower()}"
        fn(f"v/{name}.0", ["scoreboard players operation #b opt = @s px"] * S)
        variant(name, [f"execute as @e[type=marker,tag=opt.{tag}] run function opt:v/{name}.0"], reps=1)

# ---- X8 three conditions: three `if score` vs one inline all_of predicate
def check(name, test):
    return '{type:"minecraft:int_value_check",value:{type:"minecraft:score",target:{type:"minecraft:fixed",name:"%s"},score:"opt"},test:%s}' % (name, test)
variant("cond3_score", ["execute if score #a opt matches 1.. if score #b3 opt matches ..5 if score #c3 opt matches 1 run function opt:body3"])
variant("cond3_pred", ['execute if predicate {type:"minecraft:all_of",terms:[%s,%s,%s]} run function opt:body3'
                       % (check("#a", "{min:1}"), check("#b3", "{max:5}"), check("#c3", "1"))])

# ---- X13 accumulate 7 fields over 100 markers: one fork with a 7-line body vs 7 forks
fields = ["px", "py", "pz", "vx", "vy", "vz"]
fn("v/sum_fn.0", ["scoreboard players add #seen opt 1"] + [f"scoreboard players operation #s_{s} opt += @s {s}" for s in fields])
variant("sum_fn", ["execute as @e[type=marker,tag=opt.E] run function opt:v/sum_fn.0"], reps=1)
variant("sum_lines", ["execute store result score #seen opt if entity @e[type=marker,tag=opt.E]"] +
                     [f"execute as @e[type=marker,tag=opt.E] run scoreboard players operation #s_{s} opt += @s {s}" for s in fields], reps=1)

# ---- unit costs of the pieces a record statement is made of
variant("u_store", ["execute store result storage opt:args id int 1 run scoreboard players get #v opt"])
fn("v/u_mac_data.m", ["$data modify storage opt:cur rec set value {x:$(id)}"])
variant("u_mac_data", ["function opt:v/u_mac_data.m with storage opt:args"])
fn("v/u_mac_exec.m", ["$execute store result score #b opt run data get storage opt:cur rec.x"])
variant("u_mac_exec", ["function opt:v/u_mac_exec.m with storage opt:args"])
variant("u_plain_data", ["data modify storage opt:cur rec set value {x:1}"])
variant("u_plain_exec", ["execute store result score #b opt run data get storage opt:cur rec.x"])
fn("v/u_fn_data.f", ["data modify storage opt:cur rec set value {x:1}"])
variant("u_fn_data", ["function opt:v/u_fn_data.f"])
# ---- a chain longer than the default limit, after the pack raised the gamerule itself
variant("big70k", ["function opt:count1000"] * 70, reps=1)
fn("raise_limit", ["gamerule max_command_sequence_length 1000000"])

# ---- measurement wrappers, timing reps, tick dispatcher
tick = []
for n, (name, (reps, cycle)) in enumerate(variants.items(), start=1):
    fn(f"m/{name}", [f"function opt:v/{name}", "function opt:count1000"])
    lines = []
    for r in range(reps):
        if cycle:
            lines.append(f"scoreboard players set #v opt {r % cycle}")
        lines.append(f"function opt:v/{name}")
    fn(f"r/{name}", lines)
    tick.append(f"execute if score #mode opt matches {n} run function opt:r/{name}")
fn("tick", tick)
fn("summon_e", ["summon marker ~ ~ ~ {Tags:[\"opt.E\"]}"] * 100)
fn("summon_r", ["summon marker ~ ~ ~ {Tags:[\"opt.R\"]}"] * 100 + ["summon marker ~ ~ ~ {Tags:[\"opt.R5\"]}"] * 5)
modes = {name: n for n, name in enumerate(variants, start=1)}
w("modes.json", modes)
print("pack written:", sum(1 for _ in root.rglob("*") if _.is_file()), "files;", len(variants), "variants")
print(" ".join(f"{n}={v}" for v, n in modes.items()))
