# Makes exactly 100 tagged markers exist, at the fixture's position.
kill @e[tag=mcppbench_marker]
execute as 6d637070-0000-0000-0000-000000000001 at @s run function mcppbench:fork/summon_100
