# Case 1: x = a*b + c as three scoreboard operations.
scoreboard players set #x mcppbench -1
scoreboard players set #sink mcppbench 0
scoreboard players operation #i mcppbench = #n mcppbench
function mcppbench:loop/int_sb
scoreboard players operation #iter.int_sb mcppbench = #n mcppbench
scoreboard players operation #iter.int_sb mcppbench -= #i mcppbench
scoreboard players operation #res.int_sb mcppbench = #x mcppbench
