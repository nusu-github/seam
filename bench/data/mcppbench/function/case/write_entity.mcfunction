# Case 5: two writes per iteration to marker NBT. Values alternate: an unchanged data modify writes nothing.
scoreboard players set #x mcppbench -1
scoreboard players set #sink mcppbench 0
data modify entity 6d637070-0000-0000-0000-000000000001 data.v set value -1
scoreboard players operation #i mcppbench = #n mcppbench
function mcppbench:loop/write_entity
scoreboard players operation #iter.write_entity mcppbench = #n mcppbench
scoreboard players operation #iter.write_entity mcppbench -= #i mcppbench
execute store result score #x mcppbench run data get entity 6d637070-0000-0000-0000-000000000001 data.v
scoreboard players operation #res.write_entity mcppbench = #x mcppbench
