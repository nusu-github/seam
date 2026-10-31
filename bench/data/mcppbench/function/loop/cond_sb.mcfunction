scoreboard players operation #t mcppbench = #a mcppbench
scoreboard players operation #t mcppbench *= #b mcppbench
execute if score #t mcppbench > #c mcppbench run scoreboard players add #sink mcppbench 1
scoreboard players remove #i mcppbench 1
execute if score #i mcppbench matches 1.. run function mcppbench:loop/cond_sb
