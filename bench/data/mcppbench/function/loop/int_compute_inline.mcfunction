execute store result score #x mcppbench run compute default integer {type:"minecraft:add",inputs:[{type:"minecraft:mul",inputs:[{type:"minecraft:score",target:{type:"minecraft:fixed",name:"#a"},score:"mcppbench"},{type:"minecraft:score",target:{type:"minecraft:fixed",name:"#b"},score:"mcppbench"}]},{type:"minecraft:score",target:{type:"minecraft:fixed",name:"#c"},score:"mcppbench"}]}
scoreboard players remove #i mcppbench 1
execute if score #i mcppbench matches 1.. run function mcppbench:loop/int_compute_inline
