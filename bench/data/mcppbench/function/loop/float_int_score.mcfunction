execute store result score #x mcppbench run compute default integer mcppbench:tree_int
scoreboard players remove #i mcppbench 1
execute if score #i mcppbench matches 1.. run function mcppbench:loop/float_int_score
