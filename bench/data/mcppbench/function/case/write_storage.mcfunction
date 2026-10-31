# Case 5: two writes per iteration to storage. Values alternate: an unchanged data modify writes nothing.
scoreboard players set #x mcppbench -1
scoreboard players set #sink mcppbench 0
data modify storage mcppbench:s v set value -1
scoreboard players operation #i mcppbench = #n mcppbench
function mcppbench:loop/write_storage
scoreboard players operation #iter.write_storage mcppbench = #n mcppbench
scoreboard players operation #iter.write_storage mcppbench -= #i mcppbench
execute store result score #x mcppbench run data get storage mcppbench:s v
scoreboard players operation #res.write_storage mcppbench = #x mcppbench
