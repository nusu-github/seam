# Run from chat with /function: the fixture and the force-loaded chunk use the executor's position.
scoreboard objectives add mcppbench dummy
scoreboard players set #n mcppbench 10000
scoreboard players set #a mcppbench 7
scoreboard players set #b mcppbench 6
scoreboard players set #c mcppbench 5
scoreboard players set #c16 mcppbench 16
scoreboard players set #k3 mcppbench 3
scoreboard players set #sustain mcppbench 0
gamerule max_command_sequence_length 2147483647
gamerule max_command_forks 2147483647
data modify storage mcppbench:s list set value [100,101,102,103,104,105,106,107,108,109,110,111,112,113,114,115]
data modify storage mcppbench:s args set value {i:0}
data modify storage mcppbench:s f set value -1.0f
data modify storage mcppbench:s v set value -1
forceload add ~ ~
kill @e[tag=mcppbench_fixture]
summon minecraft:marker ~ ~ ~ {UUID:[I;1835233392,0,0,1],Tags:["mcppbench_fixture"],data:{v:-1}}
function mcppbench:fork/prep_100
execute unless entity 6d637070-0000-0000-0000-000000000001 run tellraw @a {text:"mcppbench: fixture marker missing, see README",color:"red"}
execute if entity 6d637070-0000-0000-0000-000000000001 run tellraw @a {text:"mcppbench: setup done, N=10000"}
