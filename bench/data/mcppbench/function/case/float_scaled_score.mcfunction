# Case 6: the float tree scaled by 100 and stored into a score.
scoreboard players set #x mcppbench -1
scoreboard players set #sink mcppbench 0
scoreboard players operation #i mcppbench = #n mcppbench
function mcppbench:loop/float_scaled_score
scoreboard players operation #iter.float_scaled_score mcppbench = #n mcppbench
scoreboard players operation #iter.float_scaled_score mcppbench -= #i mcppbench
scoreboard players operation #res.float_scaled_score mcppbench = #x mcppbench
