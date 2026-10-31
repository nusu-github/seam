scoreboard players add #j mcppbench 1
scoreboard players operation #j mcppbench %= #c16 mcppbench
function mcppbench:tree/n0_15
scoreboard players remove #i mcppbench 1
execute if score #i mcppbench matches 1.. run function mcppbench:loop/index_tree
