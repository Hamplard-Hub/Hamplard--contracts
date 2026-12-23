# Contract Benchmarks

Baseline CPU and memory measurements for the most write-heavy Hamplard
contract paths. These are regression baselines, not Stellar network fee
quotes: they use the Soroban host cost model from `soroban-sdk` 22 and the
test environment's default budget.

## Reproduce

```bash
cargo test -p hamplard benchmark _ -- --ignored --nocapture
```

Each test prints one line per measured invocation:

```text
BENCH \scenario\s cpu_instructions=\n memory_bytes=\n
```

The values below were recorded on 2026-10-20 with the workspace debug profile
on macOS. Budget counters are read immediately after the measured invocation,
so each row covers only that function call.

## Baseline

| Scenario | CPU instructions | Memory bytes |
|---|:--:|:--:|
| `enroll` (single course) | 1,219,412 | 207,220 |
| `batch_enroll` (10 courses) | 12,219,529 | 2,309,981 |
| `archive_course` (10 refunds) | 7,314,947 | 1,753,304 |
| `register_course` (50-course catalog) | 987,918 | 281,609 |

## Notes

- `batch_enroll` grows roughly linearly with the number of courses.
- `archive_course` contains one token refund and one history write per student.
- `register_course` contains the cost of appending to and persisting the
  on-chain course catalog, so a larger catalog increases the write size.
- Re-run the command after changing storage layout or hot-path logic and update
  this table when the change is intentional.

## Batch enrollment cost

The `regression_batch_enroll_cost` benchmark tracks the batch enrollment
path in isolation from the correctness test suite. It enrolls a batch at the
documented `MAX_BATCH_SIZE`, resets the host budget before the call, and asserts
that the measured cost stays within an explicit budget instead of relying on
implicit host limits. Run it with:

```bash
cargo test -p hamplard regression_batch_enroll_cost -- --ignored --nocapture
```

The test prints a `BOUDCH batch_enroll_cost` line with the measured CPU
and memory costs and fails if the cost exceeds the explicit budget assertion.
