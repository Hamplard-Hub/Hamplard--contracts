# Instructor reputation score

Refund rate, dispute outcomes, and ratings are combined into one on-chain trust
signal. The contract stores the underlying counters per lead instructor and
exposes them through the read-only getter `get_instructor_reputation`.

## Stored stats

`InstructorReputationStats` is updated incrementally:

| Source | Field |
|---|---|
| `mark_completed` | `completions` |
| `process_refund`, `claim_refund`, archive refund | `refunds` |
| `resolve_arbitration` with `for_student = true` | `disputes_lost` |
| `rate_course` | `rating_sum`, `rating_count` |

Certificate issuance does not increment `completions` a second time. An
instructor-win arbitration resolution does not increment `disputes_lost`.

`rate_course(student, course_id, stars)` is allowed once per completed
enrollment. `stars` must be in `1..=5`. The same call updates the course
aggregate returned by `get_course_rating`.

## Formula

The score is an integer in basis points on `[0, 10_000]`. Let `C` =
completions, `R` = refunds, `D` = disputes lost, `S` = rating sum, and `N` =
rating count.

1. If `C = R = D = N = 0`, the instructor has no history and the score is `0`.
2. Completion component:
   - if `C + R = 0`, use the neutral value `5_000`
   - otherwise `min(10_000, C * 10_000 / (C + R))`
3. Rating component:
   - if `N = 0`, use the neutral value `5_000`
   - otherwise `min(10_000, S * 10_000 / (N * 5))`
4. Weighted base: `(completion_bps * 60 + rating_bps * 40) / 100`
5. Each lost dispute subtracts `250` bps, floored at `0`.

All products use `u64` intermediates. Division runs only when the denominator
is non-zero. Unrated instructors receive the neutral rating component so a
missing review sample neither rewards nor punishes them.

## Getter

`get_instructor_reputation(instructor)` returns `InstructorReputation`:

- `score`
- `completions`
- `refunds`
- `disputes_lost`
- `rating_sum`
- `rating_count`

The getter does not write storage, extend TTLs, or require authorization.
Unknown instructors return a zeroed record.
