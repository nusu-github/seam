# Case 4: same population as fork_100, selector matches nothing: scan cost alone.
scoreboard players set #x mcppbench -1
scoreboard players set #sink mcppbench 0
scoreboard players operation #i mcppbench = #n mcppbench
function mcppbench:loop/fork_scan_100
scoreboard players operation #iter.fork_scan_100 mcppbench = #n mcppbench
scoreboard players operation #iter.fork_scan_100 mcppbench -= #i mcppbench
scoreboard players operation #x mcppbench = #sink mcppbench
scoreboard players operation #res.fork_scan_100 mcppbench = #x mcppbench
