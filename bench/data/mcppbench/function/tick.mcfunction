# Idle unless sustain mode is on. Used only by the /tick sprint procedure.
execute if score #sustain mcppbench matches 1 run function mcppbench:sustain/run with storage mcppbench:s sustain
