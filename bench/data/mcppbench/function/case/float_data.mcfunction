# Case 6: float tree (sqrt, sin) written to storage. The leaf #i changes the value every iteration.
scoreboard players set #x mcppbench -1
scoreboard players set #sink mcppbench 0
data modify storage mcppbench:s f set value -1.0f
scoreboard players operation #i mcppbench = #n mcppbench
function mcppbench:loop/float_data
scoreboard players operation #iter.float_data mcppbench = #n mcppbench
scoreboard players operation #iter.float_data mcppbench -= #i mcppbench
execute store result score #x mcppbench run data get storage mcppbench:s f 1000
scoreboard players operation #res.float_data mcppbench = #x mcppbench
