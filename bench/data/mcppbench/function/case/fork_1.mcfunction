# Case 4: fork scan with 1 marker. Run fork/prep_1 first.
scoreboard players set #x mcppbench -1
scoreboard players set #sink mcppbench 0
scoreboard players operation #i mcppbench = #n mcppbench
function mcppbench:loop/fork_1
scoreboard players operation #iter.fork_1 mcppbench = #n mcppbench
scoreboard players operation #iter.fork_1 mcppbench -= #i mcppbench
scoreboard players operation #x mcppbench = #sink mcppbench
scoreboard players operation #res.fork_1 mcppbench = #x mcppbench
