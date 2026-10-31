data modify storage mcppbench:s v set value 0
data modify storage mcppbench:s v set value 1
scoreboard players remove #i mcppbench 1
execute if score #i mcppbench matches 1.. run function mcppbench:loop/write_storage
