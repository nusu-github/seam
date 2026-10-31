# /function mcppbench:sustain/start {case:"int_sb"} runs that case once per tick.
$data modify storage mcppbench:s sustain.case set value "$(case)"
scoreboard players set #sustain mcppbench 1
