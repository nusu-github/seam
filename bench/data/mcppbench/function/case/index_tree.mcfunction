# Case 3: 4-level dispatch tree with static list[i] paths.
scoreboard players set #x mcppbench -1
scoreboard players set #sink mcppbench 0
scoreboard players set #j mcppbench 0
scoreboard players operation #i mcppbench = #n mcppbench
function mcppbench:loop/index_tree
scoreboard players operation #iter.index_tree mcppbench = #n mcppbench
scoreboard players operation #iter.index_tree mcppbench -= #i mcppbench
scoreboard players operation #res.index_tree mcppbench = #x mcppbench
