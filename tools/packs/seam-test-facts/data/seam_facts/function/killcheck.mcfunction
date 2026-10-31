# kill the executor, then see whether @s still resolves and keeps its score
kill @s
execute store success score #t seam if entity @s
execute store result score #u seam run scoreboard players get @s hp
execute store success score #v seam if score @s hp = @s hp
