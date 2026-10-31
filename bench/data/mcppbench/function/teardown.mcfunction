execute at 6d637070-0000-0000-0000-000000000001 run forceload remove ~ ~
kill @e[tag=mcppbench_marker]
kill @e[tag=mcppbench_fixture]
gamerule max_command_sequence_length 65536
gamerule max_command_forks 65536
scoreboard objectives remove mcppbench
data remove storage mcppbench:s list
data remove storage mcppbench:s args
data remove storage mcppbench:s f
data remove storage mcppbench:s v
data remove storage mcppbench:s sustain
