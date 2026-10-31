# Case 3: macro index, same argument every iteration (cache hit).
scoreboard players set #x mcppbench -1
scoreboard players set #sink mcppbench 0
scoreboard players set #j mcppbench 0
scoreboard players operation #i mcppbench = #n mcppbench
function mcppbench:loop/index_macro_hit
scoreboard players operation #iter.index_macro_hit mcppbench = #n mcppbench
scoreboard players operation #iter.index_macro_hit mcppbench -= #i mcppbench
scoreboard players operation #res.index_macro_hit mcppbench = #x mcppbench
