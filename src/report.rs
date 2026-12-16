//! What `Debug` prints for an error, its kind and its status: the report a developer reads.

use std::fmt;
use std::io;
use std::sync::Arc;

use crate::error::{Error, ErrorKind, ErrorStatus};

const MAX_PRINTED_CAUSES_OF_THE_SOURCE: usize = 5;
const TRUNCATION_MARKER: &str = "└─ ...";

impl ErrorKind {
    fn emoji(self) -> &'static str {
        match self {
            ErrorKind::NotFound => "\u{1F50D}",
            ErrorKind::Unauthorized => "\u{1F512}",
            ErrorKind::Forbidden => "\u{1F6AB}",
            ErrorKind::RateLimited => "\u{23F1}\u{FE0F}",
            ErrorKind::InvalidInput => "\u{274C}",
            ErrorKind::Internal => "\u{1F4A5}",
            ErrorKind::Conflict => "\u{2694}\u{FE0F}",
            ErrorKind::Unavailable => "\u{26A0}\u{FE0F}",
            ErrorKind::BusinessRuleViolation => "\u{1F4CB}",
            ErrorKind::Busy => "\u{23F3}",
        }
    }
}

impl fmt::Debug for ErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {self}", self.emoji())
    }
}

impl ErrorStatus {
    fn emoji(self) -> &'static str {
        match self {
            ErrorStatus::Permanent => "\u{1F6D1}",
            ErrorStatus::Temporary { .. } => "\u{1F504}",
            ErrorStatus::RetryExhausted => "\u{26D4}",
        }
    }
}

impl fmt::Debug for ErrorStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {self}", self.emoji())
    }
}

impl fmt::Debug for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.fmt_headline(f)?;
        self.fmt_status(f)?;
        self.fmt_operation(f)?;
        self.fmt_context(f)?;
        self.fmt_location(f)?;
        self.fmt_causes(f)
    }
}

impl Error {
    fn fmt_headline(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "{} {:?} {}",
            self.status().emoji(),
            self.kind(),
            self.message()
        )
    }

    fn fmt_status(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (status, before_attempts, retry_after) = match self.status() {
            ErrorStatus::Permanent => ("permanent", ", ", None),
            ErrorStatus::Temporary { retry_after } => ("temporary", ", ", retry_after),
            ErrorStatus::RetryExhausted => ("retry exhausted", " after ", None),
        };

        write!(f, "  Status: {status}")?;
        if let Some(attempts) = self.attempts() {
            let noun = if attempts == 1 { "attempt" } else { "attempts" };
            write!(f, "{before_attempts}{attempts} {noun}")?;
        }
        if let Some(last_wait) = self.last_wait() {
            write!(f, ", last wait {last_wait:?}")?;
        }
        if let Some(delay) = retry_after {
            write!(f, ", retry after {delay:?}")?;
        }
        writeln!(f)
    }

    fn fmt_operation(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(operation) = self.operation() {
            writeln!(f, "  Operation: {}", operation)?;
        }
        Ok(())
    }

    fn fmt_context(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if !self.context().is_empty() {
            writeln!(f, "  Context:")?;
            for (key, value) in self.context() {
                writeln!(f, "    • {}: {}", key, value)?;
            }
        }
        Ok(())
    }

    fn fmt_location(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "  Location: {}", self.location())
    }

    fn fmt_causes(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (depth, cause) in causes_of(self).enumerate() {
            if depth > MAX_PRINTED_CAUSES_OF_THE_SOURCE {
                return writeln!(f, "  {}{TRUNCATION_MARKER}", "  ".repeat(depth));
            }
            if let Some(ours) = as_our_own_type(cause) {
                return fmt_nested(&format!("{ours:?}"), depth, f);
            }
            fmt_in_one_line(&cause.to_string(), depth, f)?;
        }
        Ok(())
    }
}

fn causes_of<'a>(
    error: &'a (dyn std::error::Error + 'static),
) -> impl Iterator<Item = &'a (dyn std::error::Error + 'static)> {
    std::iter::successors(error.source(), |&cause| cause.source())
}

/// An `io::Error` is opened, since its `source` skips the error it holds.
fn as_our_own_type<'a>(cause: &'a (dyn std::error::Error + 'static)) -> Option<&'a Error> {
    if let Some(io_error) = cause.downcast_ref::<io::Error>() {
        return as_our_own_type(io_error.get_ref()?);
    }
    cause
        .downcast_ref::<Error>()
        .or_else(|| cause.downcast_ref::<Arc<Error>>().map(AsRef::as_ref))
        .or_else(|| cause.downcast_ref::<Box<Error>>().map(AsRef::as_ref))
}

fn fmt_nested(report: &str, depth: usize, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    let mut lines = report.lines();
    let indent = if depth == 0 {
        writeln!(f, "  Caused by:")?;
        "    ".to_string()
    } else {
        fmt_in_one_line(lines.next().unwrap_or_default(), depth, f)?;
        format!("  {}   ", "  ".repeat(depth))
    };
    for line in lines {
        writeln!(f, "{indent}{line}")?;
    }
    Ok(())
}

fn fmt_in_one_line(text: &str, depth: usize, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    if depth == 0 {
        writeln!(f, "  Caused by: {text}")
    } else {
        writeln!(f, "  {}└─ {text}", "  ".repeat(depth))
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn debug_prints_the_message_the_operation_and_every_context_pair() {
        let err = Error::conflict("version mismatch")
            .with_operation("update_aggregate")
            .with_context("stream_id", "urn:user:123")
            .with_context("expected_version", "5");

        let debug = format!("{:?}", err);

        assert!(debug.contains("version mismatch"));
        assert!(debug.contains("Operation: update_aggregate"));
        assert!(debug.contains("stream_id: urn:user:123"));
        assert!(debug.contains("expected_version: 5"));
    }

    #[test]
    fn debug_prints_the_status_right_under_the_headline() {
        let err = Error::unavailable("the database is down")
            .with_operation("connect")
            .with_context("host", "db:5432")
            .with_attempts(3)
            .with_last_wait(Duration::from_millis(400))
            .with_retry_after(Duration::from_secs(30))
            .with_source(std::io::Error::other("connection refused"));

        let expected = [
            "🔄 ⚠️ Unavailable the database is down",
            "  Status: temporary, 3 attempts, last wait 400ms, retry after 30s",
            "  Operation: connect",
            "  Context:",
            "    • host: db:5432",
            &format!("  Location: {}", err.location()),
            "  Caused by: connection refused",
            "",
        ]
        .join("\n");
        assert_eq!(format!("{err:?}"), expected);
    }

    #[test]
    fn the_status_line_holds_each_value_that_was_given_and_no_other() {
        let permanent = || Error::not_found("m");
        let temporary = || Error::unavailable("m");
        let retry_exhausted = || Error::unavailable("m").mark_retry_exhausted();
        let wait = Duration::from_millis(400);
        let delay = Duration::from_secs(30);

        for (err, line) in [
            (permanent(), "permanent"),
            (permanent().with_attempts(1), "permanent, 1 attempt"),
            (permanent().with_attempts(2), "permanent, 2 attempts"),
            (
                permanent().with_last_wait(wait),
                "permanent, last wait 400ms",
            ),
            (
                permanent().with_attempts(2).with_last_wait(wait),
                "permanent, 2 attempts, last wait 400ms",
            ),
            (temporary(), "temporary"),
            (temporary().with_attempts(1), "temporary, 1 attempt"),
            (temporary().with_attempts(2), "temporary, 2 attempts"),
            (
                temporary().with_last_wait(wait),
                "temporary, last wait 400ms",
            ),
            (
                temporary().with_retry_after(delay),
                "temporary, retry after 30s",
            ),
            (
                temporary()
                    .with_attempts(2)
                    .with_last_wait(wait)
                    .with_retry_after(delay),
                "temporary, 2 attempts, last wait 400ms, retry after 30s",
            ),
            (retry_exhausted(), "retry exhausted"),
            (
                retry_exhausted().with_attempts(1),
                "retry exhausted after 1 attempt",
            ),
            (
                retry_exhausted().with_attempts(3),
                "retry exhausted after 3 attempts",
            ),
            (
                retry_exhausted().with_last_wait(wait),
                "retry exhausted, last wait 400ms",
            ),
            (
                retry_exhausted().with_attempts(3).with_last_wait(wait),
                "retry exhausted after 3 attempts, last wait 400ms",
            ),
        ] {
            let expected = format!("  Status: {line}");

            assert_eq!(format!("{err:?}").lines().nth(1), Some(expected.as_str()));
        }
    }

    #[test]
    fn debug_prints_every_error_of_a_chain_of_our_own_type() {
        let db_error = Error::unavailable("connection timeout")
            .with_operation("connect_to_db")
            .with_context("host", "localhost:5432");
        let query_error = Error::unavailable("Failed to query user data").with_source(db_error);
        let service_error = Error::internal("User service unavailable")
            .with_operation("get_user_profile")
            .with_context("request_id", "abc-123")
            .with_source(query_error);

        let debug = format!("{:?}", service_error);

        assert!(debug.contains("User service unavailable"));
        assert!(debug.contains("Operation: get_user_profile"));
        assert!(debug.contains("request_id: abc-123"));
        assert!(debug.contains("Caused by:"));
        assert!(debug.contains("Failed to query user data"));
        assert!(debug.contains("connection timeout"));
    }

    #[test]
    fn our_error_given_already_boxed_is_still_printed_nested() {
        let db_error = Error::unavailable("connection timeout");
        let db_location = db_error.location();
        let boxed: Box<dyn std::error::Error + Send + Sync> = Box::new(db_error);
        let service_error = Error::internal("query failed").with_source(boxed);

        let expected = [
            "🛑 💥 Internal Error query failed",
            "  Status: permanent",
            &format!("  Location: {}", service_error.location()),
            "  Caused by:",
            "    🔄 ⚠️ Unavailable connection timeout",
            "      Status: temporary",
            &format!("      Location: {db_location}"),
            "",
        ]
        .join("\n");
        assert_eq!(format!("{service_error:?}"), expected);
    }

    #[test]
    fn test_debug_shows_full_details() {
        let err = Error::not_found("user not found")
            .with_operation("fetch_user")
            .with_context("user_id", "123");

        let debug = format!("{:?}", err);
        assert!(debug.contains("user not found"));
        assert!(debug.contains("Operation: fetch_user"));
        assert!(debug.contains("user_id: 123"));
        assert!(debug.contains("Location:"));
        assert!(debug.contains("Status: permanent"));
    }

    #[test]
    fn test_error_kind_debug_with_emoji() {
        assert!(format!("{:?}", ErrorKind::NotFound).contains("🔍"));
        assert!(format!("{:?}", ErrorKind::Internal).contains("💥"));
        assert!(format!("{:?}", ErrorKind::InvalidInput).contains("❌"));
        assert!(format!("{:?}", ErrorKind::Conflict).contains("⚔"));
        assert!(format!("{:?}", ErrorKind::Unavailable).contains("⚠"));
        assert!(format!("{:?}", ErrorKind::Busy).contains("⏳"));
    }

    fn every_kind_with_every_status() -> Vec<Error> {
        [
            ErrorKind::NotFound,
            ErrorKind::InvalidInput,
            ErrorKind::Conflict,
            ErrorKind::Unavailable,
            ErrorKind::Internal,
            ErrorKind::BusinessRuleViolation,
            ErrorKind::Unauthorized,
            ErrorKind::Forbidden,
            ErrorKind::RateLimited,
            ErrorKind::Busy,
        ]
        .into_iter()
        .flat_map(|kind| {
            [
                Error::permanent(kind, "m"),
                Error::temporary(kind, "m"),
                Error::temporary(kind, "m").mark_retry_exhausted(),
                Error::temporary(kind, "m").with_retry_after(Duration::from_secs(30)),
            ]
        })
        .collect()
    }

    #[test]
    fn no_error_of_any_kind_with_any_status_is_given_a_hint() {
        for err in every_kind_with_every_status() {
            assert!(!format!("{err:?}").contains("💡"), "\n{err:?}");
        }
    }

    #[test]
    fn test_error_status_debug_with_emoji() {
        assert!(format!("{:?}", ErrorStatus::Permanent).contains("🛑"));
        for retry_after in [None, Some(Duration::from_secs(30))] {
            assert_eq!(
                format!("{:?}", ErrorStatus::Temporary { retry_after }),
                "🔄 Temporary"
            );
        }
        assert_eq!(
            format!("{:?}", ErrorStatus::RetryExhausted),
            "⛔ Retry Exhausted"
        );
    }

    #[derive(Debug)]
    struct ExternalError {
        msg: String,
        cause: Option<Box<dyn std::error::Error + Send + Sync>>,
    }

    impl fmt::Display for ExternalError {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, "{}", self.msg)
        }
    }

    impl std::error::Error for ExternalError {
        fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
            self.cause.as_ref().map(|e| e.as_ref() as _)
        }
    }

    #[test]
    fn test_debug_chain_walk_shows_external_nested_causes() {
        // Two-level external error chain: mid wraps root
        let root = ExternalError {
            msg: "root: disk full".into(),
            cause: None,
        };
        let mid = ExternalError {
            msg: "mid: write failed".into(),
            cause: Some(Box::new(root)),
        };

        let err = Error::internal("Failed to store event")
            .with_operation("store")
            .with_source(mid);

        let debug = format!("{:?}", err);

        // Immediate source visible via "Caused by:"
        assert!(debug.contains("mid: write failed"));
        // Root cause visible via the chain walk (└─ link)
        assert!(debug.contains("root: disk full"));
        assert!(debug.contains("└─"));
    }

    fn an_external_error_with_causes(causes: u32) -> ExternalError {
        if causes == 0 {
            ExternalError {
                msg: "root".into(),
                cause: None,
            }
        } else {
            ExternalError {
                msg: format!("level {causes}"),
                cause: Some(Box::new(an_external_error_with_causes(causes - 1))),
            }
        }
    }

    #[test]
    fn five_causes_are_printed_in_full_with_no_truncation_marker() {
        let err =
            Error::internal("top-level failure").with_source(an_external_error_with_causes(5));

        let expected = [
            "🛑 💥 Internal Error top-level failure",
            "  Status: permanent",
            &format!("  Location: {}", err.location()),
            "  Caused by: level 5",
            "    └─ level 4",
            "      └─ level 3",
            "        └─ level 2",
            "          └─ level 1",
            "            └─ root",
            "",
        ]
        .join("\n");
        assert_eq!(format!("{err:?}"), expected);
    }

    #[test]
    fn a_sixth_cause_is_replaced_by_the_truncation_marker() {
        let err =
            Error::internal("top-level failure").with_source(an_external_error_with_causes(6));

        let expected = [
            "🛑 💥 Internal Error top-level failure",
            "  Status: permanent",
            &format!("  Location: {}", err.location()),
            "  Caused by: level 6",
            "    └─ level 5",
            "      └─ level 4",
            "        └─ level 3",
            "          └─ level 2",
            "            └─ level 1",
            "              └─ ...",
            "",
        ]
        .join("\n");
        assert_eq!(format!("{err:?}"), expected);
    }

    fn a_chain_of_our_own_type_down_to_root() -> Error {
        Error::internal("a")
            .with_source(Error::unavailable("b").with_source(Error::not_found("ROOT")))
    }

    #[test]
    fn each_cause_is_printed_once_when_our_error_is_a_source_through_an_arc() {
        let shared = std::sync::Arc::new(a_chain_of_our_own_type_down_to_root());
        let debug = format!("{:?}", Error::internal("top").with_source(shared));

        assert_eq!(debug.matches("ROOT").count(), 1, "\n{debug}");
    }

    #[test]
    fn each_cause_is_printed_once_when_our_error_is_a_source_through_a_box() {
        let boxed = Box::new(a_chain_of_our_own_type_down_to_root());
        let debug = format!("{:?}", Error::internal("top").with_source(boxed));

        assert_eq!(debug.matches("ROOT").count(), 1, "\n{debug}");
    }

    #[test]
    fn our_error_as_the_cause_of_an_external_error_is_printed_nested_and_ends_the_walk() {
        let ours = Error::unavailable("connection timeout")
            .mark_retry_exhausted()
            .with_context("host", "db:5432")
            .with_source(Error::not_found("ROOT"));
        let ours_location = ours.location();
        let root_location = std::error::Error::source(&ours)
            .and_then(|root| root.downcast_ref::<Error>())
            .map(Error::location);
        let external = ExternalError {
            msg: "request failed".into(),
            cause: Some(Box::new(ours)),
        };
        let err = Error::internal("top").with_source(external);

        let expected = [
            "🛑 💥 Internal Error top".to_string(),
            "  Status: permanent".to_string(),
            format!("  Location: {}", err.location()),
            "  Caused by: request failed".to_string(),
            "    └─ ⛔ ⚠️ Unavailable connection timeout".to_string(),
            "         Status: retry exhausted".to_string(),
            "         Context:".to_string(),
            "           • host: db:5432".to_string(),
            format!("         Location: {ours_location}"),
            "         Caused by:".to_string(),
            "           🛑 🔍 Not Found ROOT".to_string(),
            "             Status: permanent".to_string(),
            format!("             Location: {}", root_location.unwrap()),
            String::new(),
        ]
        .join("\n");
        assert_eq!(format!("{err:?}"), expected);
    }

    #[test]
    fn our_error_inside_an_io_error_is_printed_in_full_and_once_wherever_the_io_error_is() {
        let holders: [fn(Error) -> io::Error; 4] = [
            |ours| io::Error::other(ours),
            |ours| io::Error::other(io::Error::other(ours)),
            |ours| io::Error::other(Arc::new(ours)),
            |ours| io::Error::other(Box::new(ours)),
        ];
        let places: [fn(io::Error) -> Error; 2] = [
            |held| Error::internal("top").with_source(held),
            |held| {
                Error::internal("top").with_source(ExternalError {
                    msg: "request failed".into(),
                    cause: Some(Box::new(held)),
                })
            },
        ];

        for kind in [ErrorKind::Internal, ErrorKind::Unavailable] {
            for hold in holders {
                for place in places {
                    let ours = Error::new(kind, "card not charged")
                        .with_operation("charge")
                        .with_context("order", 42)
                        .with_source(Error::not_found("ROOT"));
                    let location = format!("Location: {}\n", ours.location());

                    let debug = format!("{:?}", place(hold(ours)));

                    for part in [
                        "card not charged",
                        "Operation: charge",
                        "order: 42",
                        &location,
                        "ROOT",
                    ] {
                        assert_eq!(debug.matches(part).count(), 1, "{part}\n{debug}");
                    }
                }
            }
        }
    }

    #[test]
    fn our_error_inside_an_io_error_is_printed_nested() {
        let ours = Error::internal("card not charged").with_operation("charge");
        let ours_location = ours.location();
        let err =
            Error::unavailable("payments are unavailable").with_source(io::Error::other(ours));

        let expected = [
            "🔄 ⚠️ Unavailable payments are unavailable",
            "  Status: temporary",
            &format!("  Location: {}", err.location()),
            "  Caused by:",
            "    🛑 💥 Internal Error card not charged",
            "      Status: permanent",
            "      Operation: charge",
            &format!("      Location: {ours_location}"),
            "",
        ]
        .join("\n");
        assert_eq!(format!("{err:?}"), expected);
    }

    #[test]
    fn an_io_error_that_does_not_hold_our_error_is_printed_as_it_displays() {
        let held = io::Error::other(an_external_error_with_causes(1));
        let err = Error::internal("top").with_source(io::Error::other(held));

        let expected = [
            "🛑 💥 Internal Error top",
            "  Status: permanent",
            &format!("  Location: {}", err.location()),
            "  Caused by: level 1",
            "    └─ root",
            "",
        ]
        .join("\n");
        assert_eq!(format!("{err:?}"), expected);

        let no_error_held =
            Error::internal("top").with_source(io::Error::from(io::ErrorKind::NotFound));
        assert!(format!("{no_error_held:?}").contains("  Caused by: entity not found\n"));
    }

    /// What `#[error(transparent)]` of thiserror writes.
    #[derive(Debug)]
    struct Transparent<E>(E);

    impl<E: std::error::Error> fmt::Display for Transparent<E> {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            fmt::Display::fmt(&self.0, f)
        }
    }

    impl<E: std::error::Error> std::error::Error for Transparent<E> {
        fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
            self.0.source()
        }
    }

    /// What `#[error("checkout failed")]` and `#[source]` of thiserror write.
    #[derive(Debug)]
    struct CheckoutFailed {
        source: Error,
    }

    impl fmt::Display for CheckoutFailed {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("checkout failed")
        }
    }

    impl std::error::Error for CheckoutFailed {
        fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
            Some(&self.source)
        }
    }

    #[derive(Debug)]
    struct MyError<E>(E);

    impl<E> fmt::Display for MyError<E> {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("my error")
        }
    }

    impl<E: std::error::Error + 'static> std::error::Error for MyError<E> {
        fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
            Some(&self.0)
        }
    }

    #[test]
    fn a_wrapper_whose_source_is_our_error_is_printed_in_one_line_above_our_error_in_full() {
        let ours = Error::conflict("card expired")
            .with_operation("charge")
            .with_context("card", "4242");
        let ours_location = ours.location();
        let err = Error::internal("top").with_source(CheckoutFailed { source: ours });

        let expected = [
            "🛑 💥 Internal Error top",
            "  Status: permanent",
            &format!("  Location: {}", err.location()),
            "  Caused by: checkout failed",
            "    └─ 🔄 ⚔️ Conflict card expired",
            "         Status: temporary",
            "         Operation: charge",
            "         Context:",
            "           • card: 4242",
            &format!("         Location: {ours_location}"),
            "",
        ]
        .join("\n");
        assert_eq!(format!("{err:?}"), expected);
    }

    #[test]
    fn our_error_is_printed_in_full_below_a_generic_wrapper_that_gives_it() {
        let ours = || Error::internal("OURS").with_operation("charge");
        let reports = [
            Error::internal("top").with_source(MyError(ours())),
            Error::internal("top").with_source(MyError(Arc::new(ours()))),
            Error::internal("top").with_source(MyError(Box::new(ours()))),
            Error::internal("top").with_source(MyError(io::Error::other(ours()))),
            Error::internal("top").with_source(MyError(MyError(ours()))),
        ]
        .map(|err| format!("{err:?}"));

        for report in reports {
            assert!(report.contains("  Caused by: my error\n"), "\n{report}");
            assert!(
                report.contains("└─ 🛑 💥 Internal Error OURS\n"),
                "\n{report}"
            );
            assert_eq!(report.matches("OURS").count(), 1, "\n{report}");
            assert_eq!(report.matches("Operation: charge").count(), 1, "\n{report}");
        }
    }

    #[test]
    fn a_transparent_wrapper_is_printed_with_its_own_text_and_the_source_of_our_error() {
        let ours = Error::internal("card not charged")
            .with_operation("charge")
            .with_source(an_external_error_with_causes(1));
        let err = Error::unavailable("payments are unavailable").with_source(Transparent(ours));

        let expected = [
            "🔄 ⚠️ Unavailable payments are unavailable",
            "  Status: temporary",
            &format!("  Location: {}", err.location()),
            "  Caused by: Internal server error",
            "    └─ level 1",
            "      └─ root",
            "",
        ]
        .join("\n");
        assert_eq!(format!("{err:?}"), expected);
    }

    #[test]
    fn a_source_that_gives_itself_ends_with_the_truncation_marker() {
        #[derive(Debug)]
        struct GivesItself;

        impl fmt::Display for GivesItself {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("again")
            }
        }

        impl std::error::Error for GivesItself {
            fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
                Some(self)
            }
        }

        let debug = format!("{:?}", Error::internal("top").with_source(GivesItself));

        assert!(debug.ends_with("└─ ...\n"), "\n{debug}");
    }

    #[test]
    fn the_alternate_debug_of_our_error_is_the_same_report() {
        let err = Error::internal("top")
            .with_context("order", 42)
            .with_source(Transparent(Error::conflict("card expired")));

        assert_eq!(format!("{err:#?}"), format!("{err:?}"));
    }

    #[test]
    fn debug_prints_a_source_of_our_own_type_with_its_context() {
        let db_error = Error::unavailable("connection timeout").with_context("host", "db:5432");
        let db_location = db_error.location();
        let service_error = Error::internal("query failed").with_source(db_error);

        let expected = [
            "🛑 💥 Internal Error query failed",
            "  Status: permanent",
            &format!("  Location: {}", service_error.location()),
            "  Caused by:",
            "    🔄 ⚠️ Unavailable connection timeout",
            "      Status: temporary",
            "      Context:",
            "        • host: db:5432",
            &format!("      Location: {db_location}"),
            "",
        ]
        .join("\n");
        assert_eq!(format!("{service_error:?}"), expected);
    }
}
