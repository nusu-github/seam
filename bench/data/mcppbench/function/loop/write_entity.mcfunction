data modify entity 6d637070-0000-0000-0000-000000000001 data.v set value 0
data modify entity 6d637070-0000-0000-0000-000000000001 data.v set value 1
scoreboard players remove #i mcppbench 1
execute if score #i mcppbench matches 1.. run function mcppbench:loop/write_entity
