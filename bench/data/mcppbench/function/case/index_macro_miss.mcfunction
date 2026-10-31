# Case 3: macro index, 16 arguments in rotation against an 8-entry cache (miss).
scoreboard players set #x mcppbench -1
scoreboard players set #sink mcppbench 0
scoreboard players set #j mcppbench 0
scoreboard players operation #i mcppbench = #n mcppbench
function mcppbench:loop/index_macro_miss
scoreboard players operation #iter.index_macro_miss mcppbench = #n mcppbench
scoreboard players operation #iter.index_macro_miss mcppbench -= #i mcppbench
scoreboard players operation #res.index_macro_miss mcppbench = #x mcppbench
