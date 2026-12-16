# actionable-error

An error that says what its caller can do about it: its kind, and whether to retry. It carries what a developer needs to debug it: the operation, the context, the source and the location where it was made.

## Create

```rust
use actionable_error::{Error, ErrorKind};

let error = Error::not_found("order not found")
    .with_operation("find_order")
    .with_context("order", 42);

assert_eq!(error.kind(), ErrorKind::NotFound);
assert!(error.is_permanent());
```

Choose the kind by what the caller can do, not by what failed. The kind gives the status: a missing order is permanent, an unavailable service is temporary.

The message may reach a user, so private details go in the context.

## What a user and a developer see

The same error has two texts. `Display` is for a user: it prints the message, or a generic text when the error is internal. `Debug` is for a developer: it prints everything, so it goes to a log.

```rust
use actionable_error::Error;

let error = Error::internal("the order has no customer")
    .with_operation("send_invoice")
    .with_context("order", 42);

let user_sees = format!("{error}");
assert_eq!(user_sees, "Internal server error");

let developer_sees = format!("{error:?}");
let location = error.location(); // such as src/invoices.rs:12:17
assert_eq!(
    developer_sees,
    format!(
        "\
🛑 💥 Internal Error the order has no customer
  Status: permanent
  Operation: send_invoice
  Context:
    • order: 42
  Location: {location}
"
    )
);
```

## Wrap

Each layer makes its own error, with its own operation and context, and gives the error below as its source:

```rust
use actionable_error::{Error, Result};

fn load_orders() -> Result<Vec<String>> {
    Err(Error::unavailable("orders are unavailable")
        .with_operation("load_orders")
        .with_context("host", "db-1"))
}

fn add_item_to_basket(sku: &str) -> Result<()> {
    let _orders = load_orders().map_err(|error| {
        Error::unavailable("the item was not added, try again later")
            .with_operation("add_item_to_basket")
            .with_context("sku", sku)
            .with_source(error)
    })?;
    Ok(())
}

let error = add_item_to_basket("A-42").unwrap_err();

let location = error.location();
let location_below = load_orders().unwrap_err().location();
assert_eq!(
    format!("{error:?}"),
    format!(
        "\
🔄 ⚠️ Unavailable the item was not added, try again later
  Status: temporary
  Operation: add_item_to_basket
  Context:
    • sku: A-42
  Location: {location}
  Caused by:
    🔄 ⚠️ Unavailable orders are unavailable
      Status: temporary
      Operation: load_orders
      Context:
        • host: db-1
      Location: {location_below}
"
    )
);
```

The caller acts on the kind and the status of the new error, so choose them for your caller: they are not copied from the source.

A function with no operation of its own to report adds its context to the same error and returns it:

```rust
use actionable_error::{Error, Result};

fn find_customer(id: u32) -> Result<String> {
    Err(Error::not_found("customer not found").with_context("customer", id))
}

fn customer_of_order(order: u32) -> Result<String> {
    find_customer(7).map_err(|error| error.with_context("order", order))
}

let error = customer_of_order(42).unwrap_err();

assert_eq!(
    error.context(),
    [("customer", "7".to_string()), ("order", "42".to_string())]
);
```

An error of another library is a source too:

```rust
use actionable_error::{Error, Result};

fn read_port(text: &str) -> Result<u16> {
    text.parse().map_err(|error| {
        Error::invalid_input("the port is not a number")
            .with_operation("read_port")
            .with_context("port", text)
            .with_source(error)
    })
}

let error = read_port("80a").unwrap_err();

let location = error.location();
assert_eq!(
    format!("{error:?}"),
    format!(
        "\
🛑 ❌ Invalid Input the port is not a number
  Status: permanent
  Operation: read_port
  Context:
    • port: 80a
  Location: {location}
  Caused by: invalid digit found in string
"
    )
);
```

## With an error type of your own

Most apps need none. If yours has one, make our error its source, and the report prints ours in full below it. With [thiserror](https://docs.rs/thiserror):

```rust
use actionable_error::Error;

#[derive(Debug, thiserror::Error)]
enum CheckoutError {
    #[error("payment failed")]
    Payment(#[from] Error),
}

let ours = Error::unavailable("the bank is unavailable").with_operation("charge_card");
let error = Error::internal("checkout failed").with_source(CheckoutError::from(ours));

let report = format!("{error:?}");
assert!(report.contains("Caused by: payment failed"));
assert!(report.contains("Operation: charge_card"));
```

`#[source]` and a field named `source` do the same. `#[error(transparent)]` does not: it skips our error, and the report loses its operation, context and location.

## Decide

Match on the kind for what your code can handle:

```rust
use actionable_error::{Error, ErrorKind, Result};

fn customer_or_guest(customer: Result<String>) -> Result<String> {
    match customer {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok("guest".to_string()),
        other => other,
    }
}

let missing = Err(Error::not_found("customer not found"));
assert_eq!(customer_or_guest(missing).unwrap(), "guest");
```

Read the status to retry. This crate counts and waits for nothing itself: your loop does, and records it in the error.

```rust
use actionable_error::{Error, Result};
use std::thread::sleep;
use std::time::Duration;

fn up_to_three_times<T>(request: impl Fn() -> Result<T>) -> Result<T> {
    let mut attempts = 1;
    let mut last_wait = Duration::ZERO;
    loop {
        let error = match request() {
            Ok(value) => return Ok(value),
            Err(error) => error.with_attempts(attempts).with_last_wait(last_wait),
        };
        if !error.is_temporary() {
            return Err(error);
        }
        if attempts == 3 {
            return Err(error.mark_retry_exhausted());
        }
        last_wait = error.retry_after().unwrap_or(Duration::from_millis(100));
        sleep(last_wait);
        attempts += 1;
    }
}

let error = up_to_three_times(|| -> Result<()> {
    Err(Error::unavailable("orders are unavailable").with_retry_after(Duration::from_millis(5)))
})
.unwrap_err();

assert!(error.is_retry_exhausted());
assert!(format!("{error:?}").contains("Status: retry exhausted after 3 attempts, last wait 5ms"));
```

A temporary error is worth retrying, but only you know whether repeating the request is safe.

## More

- The design is the one of [Stop Forwarding Errors, Start Designing Them](https://fast.github.io/blog/stop-forwarding-errors-start-designing-them/).
- The minimum Rust version is 1.95.
- To run the checks of CI before every push: `git config core.hooksPath .githooks`.
