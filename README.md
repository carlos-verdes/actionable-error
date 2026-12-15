# actionable-error

An error that says what its caller can do about it: its kind, and whether to retry. It carries what a developer needs to debug it: the operation, the context, the source and the location where it was made.

```rust
use actionable_error::{Error, ErrorKind};

let unavailable = Error::unavailable("Orders are unavailable")
    .with_operation("connect")
    .with_context("host", "localhost:5432");

assert_eq!(unavailable.kind(), ErrorKind::Unavailable);
assert!(unavailable.is_temporary());
```

The design is the one of [Stop Forwarding Errors, Start Designing Them](https://fast.github.io/blog/stop-forwarding-errors-start-designing-them/).

The minimum Rust version is 1.95.

To run the checks of CI before every push: `git config core.hooksPath .githooks`.
