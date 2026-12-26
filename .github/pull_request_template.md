## Summary

<!-- One or two sentences describing what this PR does and why. -->

## Related issues

<!-- Link issues this PR closes or relates to, e.g. Closes #123 -->

## Changelog

<!--
  Add one line to CHANGELOG.md under the [Unreleased] section before submitting.
  Pick the right subsection — Added, Changed, Fixed, Breaking Changes, or
  Storage Migration Required — and write the entry in past tense.

  Example:
    ### Fixed
    - `process_refund` no longer double-counts the platform fee on partial refunds (#456).

  If this PR has no user-visible effect (e.g. a pure test or docs change),
  write "No changelog entry needed" here and leave CHANGELOG.md unchanged.
-->

- [ ] I have added a line to the `[Unreleased]` section of `CHANGELOG.md`,
      or this PR has no user-visible effect.

## Testing

<!-- Describe what tests cover this change, or why no new tests are needed. -->

## Breaking changes / migration notes

<!--
  If this PR changes a public function signature, event payload, error code,
  or on-chain storage layout, describe the impact and any migration steps.
  Otherwise delete this section.
-->

## Checklist

- [ ] `cargo test` passes locally.
- [ ] New or changed entry points have `mock_auths` coverage asserting the
      required signers.
- [ ] Storage-layout changes are documented under **Storage Migration Required**
      in `CHANGELOG.md`.
- [ ] Event-payload changes are documented under **Breaking Changes** in
      `CHANGELOG.md`.
