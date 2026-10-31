# Case 1: x = a*b + c as one /compute with an inline provider.
scoreboard players set #x mcppbench -1
scoreboard players set #sink mcppbench 0
scoreboard players operation #i mcppbench = #n mcppbench
function mcppbench:loop/int_compute_inline
scoreboard players operation #iter.int_compute_inline mcppbench = #n mcppbench
scoreboard players operation #iter.int_compute_inline mcppbench -= #i mcppbench
scoreboard players operation #res.int_compute_inline mcppbench = #x mcppbench
