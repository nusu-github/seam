scoreboard players set #v mcppbench 0
scoreboard players set #v mcppbench 1
scoreboard players remove #i mcppbench 1
execute if score #i mcppbench matches 1.. run function mcppbench:loop/write_score
