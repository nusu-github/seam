execute as @e[tag=mcppbench_absent] run scoreboard players add #sink mcppbench 1
scoreboard players remove #i mcppbench 1
execute if score #i mcppbench matches 1.. run function mcppbench:loop/fork_scan_100
