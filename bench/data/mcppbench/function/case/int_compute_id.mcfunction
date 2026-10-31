# Case 1: x = a*b + c as one /compute with a registered provider.
scoreboard players set #x mcppbench -1
scoreboard players set #sink mcppbench 0
scoreboard players operation #i mcppbench = #n mcppbench
function mcppbench:loop/int_compute_id
scoreboard players operation #iter.int_compute_id mcppbench = #n mcppbench
scoreboard players operation #iter.int_compute_id mcppbench -= #i mcppbench
scoreboard players operation #res.int_compute_id mcppbench = #x mcppbench
