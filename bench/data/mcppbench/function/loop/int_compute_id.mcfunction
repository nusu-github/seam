execute store result score #x mcppbench run compute default integer mcppbench:a_mul_b_add_c
scoreboard players remove #i mcppbench 1
execute if score #i mcppbench matches 1.. run function mcppbench:loop/int_compute_id
