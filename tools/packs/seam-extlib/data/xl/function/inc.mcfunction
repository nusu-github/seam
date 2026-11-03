# Reads and writes its register: $acc + 1, returned
scoreboard players add $acc xl.io 1
return run scoreboard players get $acc xl.io
