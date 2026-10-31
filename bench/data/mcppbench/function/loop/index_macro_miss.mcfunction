scoreboard players add #j mcppbench 1
scoreboard players operation #j mcppbench %= #c16 mcppbench
execute store result storage mcppbench:s args.i int 1 run scoreboard players get #j mcppbench
function mcppbench:macro/index_miss with storage mcppbench:s args
scoreboard players remove #i mcppbench 1
execute if score #i mcppbench matches 1.. run function mcppbench:loop/index_macro_miss
