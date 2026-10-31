execute store result score #x mcppbench run compute default float mcppbench:tree_float 100
scoreboard players remove #i mcppbench 1
execute if score #i mcppbench matches 1.. run function mcppbench:loop/float_scaled_score
