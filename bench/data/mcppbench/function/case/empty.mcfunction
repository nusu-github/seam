# Loop overhead only: counter and recursion. Subtract from every other case.
scoreboard players set #x mcppbench -1
scoreboard players set #sink mcppbench 0
scoreboard players operation #i mcppbench = #n mcppbench
function mcppbench:loop/empty
scoreboard players operation #iter.empty mcppbench = #n mcppbench
scoreboard players operation #iter.empty mcppbench -= #i mcppbench
scoreboard players operation #res.empty mcppbench = #x mcppbench
