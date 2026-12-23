# Event Conventions

The contract currently publishes events inline in
[`contracts/hamplard/src/lib.rs`](../contracts/hamplard/src/lib.rs). There is no
separate event-helper module. The `publish(topics, data)` call at each emission
is the authoritative definition of that event's schema.

## Event schemas

Event names are the symbols in the first position of the topics tuple. Topics
and data are event-specific: topic tuples may have different lengths, and the
data tuple's field types and order vary by event. Consumers must decode each
event according to its own schema; they must not assume every event repeats a
resource ID, includes an actor address, or includes a ledger sequence.

The existing topics and data are part of the contract's public interface.
Changes to an event name, topic tuple, data tuple, field order, or field type
can break indexers and clients. Preserve existing schemas unless an intentional
breaking change is approved, and update the relevant event assertions or
snapshots when a schema changes.

## Adding or changing an event

- Keep the event name descriptive and stable.
- Make the topics useful for the event's intended filtering needs; do not
  assume there is one universal topic layout.
- Keep the data tuple explicit and stable for that event.
- Add or update a test that verifies the topics and data emitted by the
  affected contract operation.
- Keep this document aligned with the actual publishing behavior in
  `lib.rs`; the call site is the source of truth for the exact tuple.
