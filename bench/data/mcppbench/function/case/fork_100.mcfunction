# Case 4: fork scan with 100 markers. Run fork/prep_100 first.
scoreboard players set #x mcppbench -1
scoreboard players set #sink mcppbench 0
scoreboard players operation #i mcppbench = #n mcppbench
function mcppbench:loop/fork_100
scoreboard players operation #iter.fork_100 mcppbench = #n mcppbench
scoreboard players operation #iter.fork_100 mcppbench -= #i mcppbench
scoreboard players operation #x mcppbench = #sink mcppbench
scoreboard players operation #res.fork_100 mcppbench = #x mcppbench
