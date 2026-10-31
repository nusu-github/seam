# Schedules every case on its own tick. Wait for the report before /debug stop.
execute unless entity 6d637070-0000-0000-0000-000000000001 run tellraw @a {text:"mcppbench: run /function mcppbench:setup first",color:"red"}
scoreboard players set #iter.empty mcppbench -1
scoreboard players set #iter.int_sb mcppbench -1
scoreboard players set #iter.int_compute_id mcppbench -1
scoreboard players set #iter.int_compute_inline mcppbench -1
scoreboard players set #iter.cond_sb mcppbench -1
scoreboard players set #iter.cond_pred mcppbench -1
scoreboard players set #iter.index_macro_hit mcppbench -1
scoreboard players set #iter.index_macro_miss mcppbench -1
scoreboard players set #iter.index_tree mcppbench -1
scoreboard players set #iter.fork_1 mcppbench -1
scoreboard players set #iter.fork_10 mcppbench -1
scoreboard players set #iter.fork_100 mcppbench -1
scoreboard players set #iter.fork_scan_100 mcppbench -1
scoreboard players set #iter.write_entity mcppbench -1
scoreboard players set #iter.write_storage mcppbench -1
scoreboard players set #iter.write_score mcppbench -1
scoreboard players set #iter.float_data mcppbench -1
scoreboard players set #iter.float_int_score mcppbench -1
scoreboard players set #iter.float_scaled_score mcppbench -1
scoreboard players set #res.empty mcppbench -1
scoreboard players set #res.int_sb mcppbench -1
scoreboard players set #res.int_compute_id mcppbench -1
scoreboard players set #res.int_compute_inline mcppbench -1
scoreboard players set #res.cond_sb mcppbench -1
scoreboard players set #res.cond_pred mcppbench -1
scoreboard players set #res.index_macro_hit mcppbench -1
scoreboard players set #res.index_macro_miss mcppbench -1
scoreboard players set #res.index_tree mcppbench -1
scoreboard players set #res.fork_1 mcppbench -1
scoreboard players set #res.fork_10 mcppbench -1
scoreboard players set #res.fork_100 mcppbench -1
scoreboard players set #res.fork_scan_100 mcppbench -1
scoreboard players set #res.write_entity mcppbench -1
scoreboard players set #res.write_storage mcppbench -1
scoreboard players set #res.write_score mcppbench -1
scoreboard players set #res.float_data mcppbench -1
scoreboard players set #res.float_int_score mcppbench -1
scoreboard players set #res.float_scaled_score mcppbench -1
schedule function mcppbench:case/empty 2t replace
schedule function mcppbench:case/int_sb 4t replace
schedule function mcppbench:case/int_compute_id 6t replace
schedule function mcppbench:case/int_compute_inline 8t replace
schedule function mcppbench:case/cond_sb 10t replace
schedule function mcppbench:case/cond_pred 12t replace
schedule function mcppbench:case/index_macro_hit 14t replace
schedule function mcppbench:case/index_macro_miss 16t replace
schedule function mcppbench:case/index_tree 18t replace
schedule function mcppbench:fork/prep_1 20t replace
schedule function mcppbench:case/fork_1 22t replace
schedule function mcppbench:fork/prep_10 24t replace
schedule function mcppbench:case/fork_10 26t replace
schedule function mcppbench:fork/prep_100 28t replace
schedule function mcppbench:case/fork_100 30t replace
schedule function mcppbench:case/fork_scan_100 32t replace
schedule function mcppbench:case/write_entity 34t replace
schedule function mcppbench:case/write_storage 36t replace
schedule function mcppbench:case/write_score 38t replace
schedule function mcppbench:case/float_data 40t replace
schedule function mcppbench:case/float_int_score 42t replace
schedule function mcppbench:case/float_scaled_score 44t replace
schedule function mcppbench:report 46t replace
