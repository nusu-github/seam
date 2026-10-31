# Benchmark results

Procedure and case descriptions are in [README.md](README.md).

- Date:
- Game version:
- Machine (CPU, RAM, Java version):
- Procedure (A `/debug` or B `/tick sprint`):
- Runs per case (median recorded):

`Per iteration` is `(total(case) - total(empty)) / N`.

| Case | N | Total time (ms) | Per iteration minus empty loop (µs) | Notes |
|---|---|---|---|---|
| `empty` | | | | Baseline |
| `int_sb` | | | | |
| `int_compute_id` | | | | |
| `int_compute_inline` | | | | |
| `cond_sb` | | | | |
| `cond_pred` | | | | |
| `index_macro_hit` | | | | |
| `index_macro_miss` | | | | |
| `index_tree` | | | | |
| `fork_1` | | | | |
| `fork_10` | | | | |
| `fork_100` | | | | |
| `fork_scan_100` | | | | |
| `write_entity` | | | | Two writes per iteration |
| `write_storage` | | | | Two writes per iteration |
| `write_score` | | | | Two writes per iteration |
| `float_data` | | | | |
| `float_int_score` | | | | |
| `float_scaled_score` | | | | |
