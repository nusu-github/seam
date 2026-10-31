# Case 6: integer tree of the same size stored into a score.
scoreboard players set #x mcppbench -1
scoreboard players set #sink mcppbench 0
scoreboard players operation #i mcppbench = #n mcppbench
function mcppbench:loop/float_int_score
scoreboard players operation #iter.float_int_score mcppbench = #n mcppbench
scoreboard players operation #iter.float_int_score mcppbench -= #i mcppbench
scoreboard players operation #res.float_int_score mcppbench = #x mcppbench
