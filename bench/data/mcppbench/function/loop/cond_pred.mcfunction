execute if predicate mcppbench:a_mul_b_gt_c run scoreboard players add #sink mcppbench 1
scoreboard players remove #i mcppbench 1
execute if score #i mcppbench matches 1.. run function mcppbench:loop/cond_pred
