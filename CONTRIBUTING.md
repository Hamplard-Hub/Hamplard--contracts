# Contributing

## Storage keys

`DataKey` is frozen. Add new storage-key variants to `DataKey2`, and when
`DataKey2` is full, add a `DataKey3`. Never move or rename a variant in any
storage-key enum: Soroban derives the on-chain key encoding from the enum, so
changing it can orphan existing contract data. The storage-key XDR regression
test must be updated only for intentional, reviewed changes.
