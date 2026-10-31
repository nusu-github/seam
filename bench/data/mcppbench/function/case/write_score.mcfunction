# Case 5: two writes per iteration to a score, to match the NBT cases.
scoreboard players set #x mcppbench -1
scoreboard players set #sink mcppbench 0
scoreboard players set #v mcppbench -1
scoreboard players operation #i mcppbench = #n mcppbench
function mcppbench:loop/write_score
scoreboard players operation #iter.write_score mcppbench = #n mcppbench
scoreboard players operation #iter.write_score mcppbench -= #i mcppbench
scoreboard players operation #x mcppbench = #v mcppbench
scoreboard players operation #res.write_score mcppbench = #x mcppbench
