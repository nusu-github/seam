scoreboard players operation #x mcppbench = #a mcppbench
scoreboard players operation #x mcppbench *= #b mcppbench
scoreboard players operation #x mcppbench += #c mcppbench
scoreboard players remove #i mcppbench 1
execute if score #i mcppbench matches 1.. run function mcppbench:loop/int_sb
