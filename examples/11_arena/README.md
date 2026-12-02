# 11 · The Clockwork Sanctum (`11_arena`)

A self-contained tactical wave and raid-boss arena written in five Seam files,
with no `for p in @a` loop in `tick` and no per-tick NBT access.

## Files

| File | Role |
|---|---|
| [`main.seam`](main.seam) | Root file (`namespace arena`), imports, `Stage` enum, `sweep every 1d grace 3d`, `load`, and the bounded `tick` entry point |
| [`zone.seam`](zone.seam) | Namespace-inheriting spatial module: `build_sanctum()` coroutine (`const for` + folded `cos`/`sin`) and `every 4t` arena-box and Pylon tower-soak checks |
| [`combat.seam`](combat.seam) | `Hero` (`buy_upgrade` contract, `phase_blink` dash-slash), `Grunt` (`when` guard, `on change hp` low-HP enrage), and `Orb` projectiles |
| [`boss.seam`](boss.seam) | `Boss` ("Chronos, the Clockwork Warden"), `Rift`, Phase 2 Aegis shield, `on change aegis` interrupt (`cancel cataclysm` -> `start stagger_window()`), and five attack coroutines |
| [`events.seam`](events.seam) | Action handlers (`kill`, `hurt`, `consume`, `using_item`, `player_hurt_entity`), scanned handlers (`join`, `leave`, `death`, `stat`, `trigger`), `every 1s` HUD clock, and `run_waves()` |

## Boss and player mechanics

- **Iron Chariot → Lunar Dynamo (`chariot_dynamo`)**: telegraphs a point-blank
  circle (`distance <= 5.0`) followed by a donut ring
  (`distance >= 5.0, distance <= 13.0`) whose inner eye is safe.
- **Cardinal → Intercardinal Cross (`cross_lasers`)**: telegraphs and fires four
  `+` beams along the cardinal axes, then rotates by 45 degrees (`const for`
  with folded `cos` and `sin`) for four `X` beams.
- **Gravity Well & Spiral Danmaku (`spiral_barrage`)**: pulls players inward and
  summons rotating rings of eight `Orb` projectiles across three waves.
- **Dimensional Rift (`judgement_cut`)**: baits a `Rift` marker under each
  player in the arena whose `erupt()` coroutine telegraphs for 15 ticks and
  detonates where the player stood.
- **Astral Cataclysm & Pylon Tower Soak (`cataclysm` / `stagger_window`)**: at
  half health (`on change hp`), the boss raises `aegis = 3` and channels
  `cataclysm`. Standing on the four cardinal Pylons (`every 4t` in `zone.seam`)
  or landing `phase_blink` drains `aegis`. When `aegis` reaches `0`,
  `on change aegis` runs `cancel cataclysm` and starts `stagger_window`,
  making the boss take double damage for 100 ticks.
- **Phase Blink (`phase_blink`)**: right-clicking the Astral Blink Apple fires
  `on Hero.advancement minecraft:using_item`, teleports the player forward, and
  re-anchors the execution position with `at this` for a landing shockwave.

## Building and running

```sh
seam build examples/11_arena/main.seam -o <world>/datapacks/arena
```

Run `/reload` in a world at `(0, 64, 0)` and start a match with `/trigger ready`
or `/trigger arena_menu set 1`. Use `/trigger arena_menu set 2` to buy a blade
upgrade (20 gold) and `/trigger arena_menu set 3` to restore dash charges.

## Whole-tick cost report

```sh
seam cost --tick examples/11_arena/main.seam
```

```text
ok: 44 items in namespace `arena` from 5 files, 7 classes, 6 functions
per tick
  _ev/scan                                          18 + 7*|@e[type=player,scores={arena.ev.death=1..}]| + 19*|@e[type=player,scores={arena.ev.leave=1..}]| + 5*|@e[type=player,scores={arena.ev.minecraft.custom+minecraft.jump=1..}]| + 65*|@e[type=player,scores={arena.t.arena_menu=..-1}]| + 65*|@e[type=player,scores={arena.t.arena_menu=1..}]| + 41*|@e[type=player,scores={arena.t.ready=1..}]| + 19*|@e[type=player]|
  on change                                         9 + |@a[tag=arena.Hero,distance=..16]|*|@e[type=wither_skeleton,tag=arena.Boss,scores={boss_hp=-2147483648..}]| + |@a[tag=arena.Hero,tag=in_arena]|*|@e[type=zombie,tag=arena.Grunt,scores={grunt_hp=-2147483648..}]| + 3*|@e[type=marker,tag=arena.Rift]|*|@e[type=wither_skeleton,tag=arena.Boss,scores={boss_hp=-2147483648..}]| + 31*|@e[type=wither_skeleton,tag=arena.Boss,scores={boss_aegis=-2147483648..}]| + 143*|@e[type=wither_skeleton,tag=arena.Boss,scores={boss_hp=-2147483648..}]| + 25*|@e[type=zombie,tag=arena.Grunt,scores={grunt_hp=-2147483648..}]|
  tick                                              7 + 8*|@e[type=marker,tag=arena.Orb]| + 5*|@e[type=zombie,tag=arena.Grunt,tag=!stunned,scores={grunt_hp=1..}]|
  ...
  every/0 (4t)                                      (73 + 3*|@a[tag=arena.Hero,tag=!in_arena,x=-16,y=62,z=-16,dx=32,dy=12,dz=32]| + 3*|@a[tag=arena.Hero,tag=in_arena]|) / 4
  every/1 (20t)                                     (15 + |@a[tag=arena.Hero,scores={dashes=..1}]|) / 20
  _rt/sweep (24000t)                                904 / 24000   (a world scan per missing id, 32 at most)
  ...
  chain limit                                       65536 (the default)
per event
  on change hp (Grunt)                              25 + |@a[tag=arena.Hero,tag=in_arena]|
  on change hp (Boss)                               143 + |@a[tag=arena.Hero,distance=..16]| + 3*|@e[type=marker,tag=arena.Rift]|
  on change aegis (Boss)                            31
  on Hero.kill of Grunt                             7
  on Hero.hurt by Grunt                             3
  on Hero.consume minecraft:golden_apple            4
  on Hero.advancement minecraft:using_item          44 + 5*|@e[type=zombie,tag=arena.Grunt,distance=..3.5,limit=4]|
  on Hero.advancement minecraft:player_hurt_entity  19 + 5*|@e[type=zombie,tag=arena.Grunt,distance=..4,limit=2]|
  on Player.join                                    11
  on Player.leave                                   2
  on Hero.death                                     4
  on Hero.stat minecraft.custom:minecraft.jump      2
  on trigger ready                                  41
  on trigger arena_menu                             65
```
