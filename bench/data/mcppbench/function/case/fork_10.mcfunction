# Case 4: fork scan with 10 markers. Run fork/prep_10 first.
scoreboard players set #x mcppbench -1
scoreboard players set #sink mcppbench 0
scoreboard players operation #i mcppbench = #n mcppbench
function mcppbench:loop/fork_10
scoreboard players operation #iter.fork_10 mcppbench = #n mcppbench
scoreboard players operation #iter.fork_10 mcppbench -= #i mcppbench
scoreboard players operation #x mcppbench = #sink mcppbench
scoreboard players operation #res.fork_10 mcppbench = #x mcppbench
