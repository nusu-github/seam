# Case 2: a*b > c through execute if predicate with int_value_check.
scoreboard players set #x mcppbench -1
scoreboard players set #sink mcppbench 0
scoreboard players operation #i mcppbench = #n mcppbench
function mcppbench:loop/cond_pred
scoreboard players operation #iter.cond_pred mcppbench = #n mcppbench
scoreboard players operation #iter.cond_pred mcppbench -= #i mcppbench
scoreboard players operation #x mcppbench = #sink mcppbench
scoreboard players operation #res.cond_pred mcppbench = #x mcppbench
