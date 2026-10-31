data modify storage mcppbench:s f set compute default float mcppbench:tree_float
scoreboard players remove #i mcppbench 1
execute if score #i mcppbench matches 1.. run function mcppbench:loop/float_data
