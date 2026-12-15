//! What `Debug` prints for an error, its kind and its status: the report a developer reads.

use std::fmt;
use std::io;
use std::sync::Arc;

use crate::error::{Error, ErrorKind, ErrorStatus, TEXT_OF_AN_INTERNAL_ERROR};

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
        self.fmt_operation(f)?;
        self.fmt_context(f)?;
        self.fmt_location(f)?;
        self.fmt_attempts(f)?;
        self.fmt_last_wait(f)?;
        self.fmt_retry_after(f)?;
        self.fmt_causes(f)?;
        self.fmt_hint(f)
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

    fn fmt_attempts(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(attempts) = self.attempts() {
            writeln!(f, "  Attempts: {}", attempts)?;
        }
        Ok(())
    }

    fn fmt_last_wait(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(last_wait) = self.last_wait() {
            writeln!(f, "  Last wait: {:?}", last_wait)?;
        }
        Ok(())
    }

    fn fmt_retry_after(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(delay) = self.retry_after() {
            writeln!(f, "  Retry after: {:?}", delay)?;
        }
        Ok(())
    }

    fn fmt_causes(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        const MAX_PRINTED_CAUSES_OF_THE_SOURCE: usize = 5;

        let chain = std::iter::successors(std::error::Error::source(self), |&cause| cause.source());
        for (depth, cause) in chain.enumerate() {
            if depth > MAX_PRINTED_CAUSES_OF_THE_SOURCE {
                return writeln!(f, "  {}└─ ...", "  ".repeat(depth));
            }
            if let Some(ours) = as_our_own_type(cause) {
                return fmt_nested(&format!("{ours:?}"), depth, f);
            }
            if cause.to_string() == TEXT_OF_AN_INTERNAL_ERROR {
                let report = format!("{cause:?}");
                fmt_nested(&report, depth, f)?;
                if cause
                    .source()
                    .is_some_and(|next| already_prints(&report, next))
                {
                    return Ok(());
                }
            } else {
                fmt_in_one_line(cause, depth, f)?;
            }
        }
        Ok(())
    }

    fn fmt_hint(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(hint) = self.hint() {
            writeln!(f, "  {}", hint)?;
        }
        Ok(())
    }

    fn hint(&self) -> Option<&'static str> {
        let (temporary, retry_after) = match self.status() {
            ErrorStatus::RetryExhausted => {
                return Some("💡 Multiple retries failed, may need manual intervention")
            }
            ErrorStatus::Permanent => (false, None),
            ErrorStatus::Temporary { retry_after } => (true, retry_after),
        };
        let temporary_with_no_delay = temporary && retry_after.is_none();

        match self.kind() {
            ErrorKind::RateLimited => temporary_with_no_delay
                .then_some("💡 Wait before retrying, consider exponential backoff"),
            ErrorKind::Unavailable => {
                temporary_with_no_delay.then_some("💡 Safe to retry immediately")
            }
            ErrorKind::Busy => temporary.then_some("💡 Not now: try again later"),
            ErrorKind::NotFound => {
                (!temporary).then_some("💡 Verify the resource identifier is correct")
            }
            ErrorKind::Unauthorized => Some("💡 Check authentication credentials"),
            ErrorKind::Forbidden => Some("💡 Insufficient permissions for this operation"),
            ErrorKind::InvalidInput => Some("💡 Review and fix the request parameters"),
            ErrorKind::BusinessRuleViolation => {
                Some("💡 Review business logic and request parameters")
            }
            ErrorKind::Conflict | ErrorKind::Internal => None,
        }
    }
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

/// A `next` with the generic text is another wrapper of our error, and the report holds the `Debug`
/// of that wrapper in place of the text.
fn already_prints(report: &str, next: &(dyn std::error::Error + 'static)) -> bool {
    let text = match as_our_own_type(next) {
        Some(ours) => ours.message().to_string(),
        None => next.to_string(),
    };
    let headline = text.lines().next().unwrap_or_default();
    headline == TEXT_OF_AN_INTERNAL_ERROR || report.contains(headline)
}

fn fmt_nested(report: &str, depth: usize, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    let mut lines = report.lines();
    let indent = if depth == 0 {
        writeln!(f, "  Caused by:")?;
        "    ".to_string()
    } else {
        let arrow_indent = "  ".repeat(depth + 1);
        if let Some(headline) = lines.next() {
            writeln!(f, "{arrow_indent}└─ {headline}")?;
        }
        format!("{arrow_indent}   ")
    };
    for line in lines {
        writeln!(f, "{indent}{line}")?;
    }
    Ok(())
}

/// Printed with `Display`: the `Debug` of an external error may print its own causes again.
fn fmt_in_one_line(
    cause: &(dyn std::error::Error + 'static),
    depth: usize,
    f: &mut fmt::Formatter<'_>,
) -> fmt::Result {
    if depth == 0 {
        writeln!(f, "  Caused by: {cause}")
    } else {
        writeln!(f, "  {}└─ {cause}", "  ".repeat(depth))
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
    fn debug_prints_the_delay_before_a_retry_between_the_location_and_the_causes() {
        let err = Error::rate_limited("quota exceeded")
            .with_retry_after(Duration::from_secs(30))
            .with_source(std::io::Error::other("429 from upstream"));

        let expected = [
            "🔄 ⏱️ Rate Limited quota exceeded",
            &format!("  Location: {}", err.location()),
            "  Retry after: 30s",
            "  Caused by: 429 from upstream",
            "",
        ]
        .join("\n");
        assert_eq!(format!("{err:?}"), expected);
    }

    #[test]
    fn debug_prints_no_delay_before_a_retry_for_an_error_that_carries_none() {
        let err = Error::rate_limited("quota exceeded");

        assert!(!format!("{err:?}").contains("Retry after:"));
    }

    #[test]
    fn debug_prints_the_attempts_and_the_last_wait_with_the_lines_of_the_error() {
        let err = Error::unavailable("the database is down")
            .with_attempts(3)
            .with_last_wait(Duration::from_millis(400))
            .with_retry_after(Duration::from_secs(30))
            .with_source(std::io::Error::other("connection refused"));

        let expected = [
            "🔄 ⚠️ Unavailable the database is down",
            &format!("  Location: {}", err.location()),
            "  Attempts: 3",
            "  Last wait: 400ms",
            "  Retry after: 30s",
            "  Caused by: connection refused",
            "",
        ]
        .join("\n");
        assert_eq!(format!("{err:?}"), expected);
    }

    #[test]
    fn debug_prints_no_attempts_and_no_last_wait_for_an_error_that_has_none() {
        let debug = format!("{:?}", Error::unavailable("the database is down"));

        assert!(!debug.contains("Attempts:"));
        assert!(!debug.contains("Last wait:"));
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
    fn debug_hints_that_retries_failed_for_a_retry_exhausted_unavailable_error() {
        let debug = format!(
            "{:?}",
            Error::unavailable("payment service down").mark_retry_exhausted()
        );

        assert!(debug.contains("⛔ ⚠️ Unavailable payment service down"));
        assert!(debug.contains("💡 Multiple retries failed, may need manual intervention"));
    }

    #[test]
    fn our_error_given_already_boxed_is_still_printed_nested() {
        let db_error = Error::unavailable("connection timeout");
        let db_location = db_error.location();
        let boxed: Box<dyn std::error::Error + Send + Sync> = Box::new(db_error);
        let service_error = Error::internal("query failed").with_source(boxed);

        let expected = [
            "🛑 💥 Internal Error query failed",
            &format!("  Location: {}", service_error.location()),
            "  Caused by:",
            "    🔄 ⚠️ Unavailable connection timeout",
            &format!("      Location: {db_location}"),
            "      💡 Safe to retry immediately",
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
        // Debug includes emoji hints
        assert!(debug.contains("💡"));
    }

    #[test]
    fn test_error_kind_debug_with_emoji() {
        assert!(format!("{:?}", ErrorKind::NotFound).contains("🔍"));
        assert!(format!("{:?}", ErrorKind::Internal).contains("💥"));
        assert!(format!("{:?}", ErrorKind::InvalidInput).contains("❌"));
        assert!(format!("{:?}", ErrorKind::Conflict).contains("⚔"));
        assert!(format!("{:?}", ErrorKind::Unavailable).contains("⚠"));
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
    fn a_retry_exhausted_error_of_any_kind_hints_that_retries_failed() {
        for err in every_kind_with_every_status() {
            let hinted = format!("{err:?}").contains("💡 Multiple retries failed");

            assert_eq!(hinted, err.is_retry_exhausted(), "\n{err:?}");
        }
    }

    #[test]
    fn only_a_temporary_error_is_hinted_to_retry() {
        let hints_to_retry = [
            "💡 Wait before retrying",
            "💡 Safe to retry immediately",
            "💡 Not now: try again later",
        ];

        for err in every_kind_with_every_status() {
            let debug = format!("{err:?}");
            let hinted = hints_to_retry.iter().any(|hint| debug.contains(hint));

            assert!(!hinted || err.is_temporary(), "\n{debug}");
        }
    }

    #[test]
    fn an_unavailable_error_that_says_when_to_retry_is_not_hinted_to_retry_immediately() {
        let err = Error::unavailable("payment service down");
        assert!(format!("{err:?}").contains("💡 Safe to retry immediately"));

        let err = err.with_retry_after(Duration::from_secs(30));
        assert!(!format!("{err:?}").contains("💡"), "\n{err:?}");
    }

    #[test]
    fn a_rate_limited_error_that_says_when_to_retry_is_not_hinted_to_back_off() {
        let err = Error::rate_limited("quota exceeded");
        assert!(format!("{err:?}").contains("💡 Wait before retrying"));

        let err = err.with_retry_after(Duration::from_secs(30));
        assert!(!format!("{err:?}").contains("💡"), "\n{err:?}");
    }

    #[test]
    fn only_a_permanent_not_found_error_is_hinted_to_verify_the_identifier() {
        for err in every_kind_with_every_status() {
            let hinted = format!("{err:?}").contains("💡 Verify the resource identifier");
            let permanent_not_found = err.kind() == ErrorKind::NotFound && err.is_permanent();

            assert_eq!(hinted, permanent_not_found, "\n{err:?}");
        }
    }

    #[test]
    fn a_busy_error_hints_to_try_again_later() {
        let debug = format!("{:?}", Error::busy("maintenance in progress"));

        assert!(debug.contains("⏳ Busy maintenance in progress"));
        assert!(debug.contains("💡 Not now: try again later"));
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
            format!("  Location: {}", err.location()),
            "  Caused by: request failed".to_string(),
            "    └─ 🔄 ⚠️ Unavailable connection timeout".to_string(),
            "         Context:".to_string(),
            "           • host: db:5432".to_string(),
            format!("         Location: {ours_location}"),
            "         Caused by:".to_string(),
            "           🛑 🔍 Not Found ROOT".to_string(),
            format!("             Location: {}", root_location.unwrap()),
            "             💡 Verify the resource identifier is correct".to_string(),
            "         💡 Safe to retry immediately".to_string(),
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
            &format!("  Location: {}", err.location()),
            "  Caused by:",
            "    🛑 💥 Internal Error card not charged",
            "      Operation: charge",
            &format!("      Location: {ours_location}"),
            "  💡 Safe to retry immediately",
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
    struct Forwarding(Error);

    impl fmt::Display for Forwarding {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            fmt::Display::fmt(&self.0, f)
        }
    }

    impl std::error::Error for Forwarding {
        fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
            std::error::Error::source(&self.0)
        }
    }

    #[test]
    fn a_wrapper_that_forwards_to_our_internal_error_is_printed_with_its_own_debug() {
        let ours = Error::internal("card not charged")
            .with_operation("charge")
            .with_source(an_external_error_with_causes(1));
        let ours_location = ours.location();
        let err = Error::unavailable("payments are unavailable").with_source(Forwarding(ours));

        let expected = [
            "🔄 ⚠️ Unavailable payments are unavailable",
            &format!("  Location: {}", err.location()),
            "  Caused by:",
            "    Forwarding(🛑 💥 Internal Error card not charged",
            "      Operation: charge",
            &format!("      Location: {ours_location}"),
            "      Caused by: level 1",
            "        └─ root",
            "    )",
            "  💡 Safe to retry immediately",
            "",
        ]
        .join("\n");
        assert_eq!(format!("{err:?}"), expected);
        assert_eq!(err.to_string(), "payments are unavailable");
    }

    #[test]
    fn each_cause_is_printed_once_below_a_wrapper_that_forwards_to_our_internal_error() {
        let causes_of_ours: [fn() -> Error; 4] = [
            || Error::internal("OURS").with_source(a_chain_of_our_own_type_down_to_root()),
            || Error::internal("OURS").with_source(Forwarding(Error::internal("ROOT"))),
            || Error::internal("OURS").with_source(io::Error::other(Error::internal("ROOT"))),
            || {
                Error::internal("OURS").with_source(ExternalError {
                    msg: "request failed".into(),
                    cause: Some(Box::new(Error::internal("ROOT"))),
                })
            },
        ];

        for ours in causes_of_ours {
            let immediate = Error::internal("top").with_source(Forwarding(ours()));
            let in_an_io_error =
                Error::internal("top").with_source(io::Error::other(Forwarding(ours())));
            let below_an_external_error = Error::internal("top").with_source(ExternalError {
                msg: "gateway failed".into(),
                cause: Some(Box::new(Forwarding(ours()))),
            });

            for err in [immediate, in_an_io_error, below_an_external_error] {
                let debug = format!("{err:?}");
                assert_eq!(debug.matches("OURS").count(), 1, "\n{debug}");
                assert_eq!(debug.matches("ROOT").count(), 1, "\n{debug}");
            }
        }
    }

    #[test]
    fn the_causes_that_the_debug_of_a_wrapper_hides_are_still_printed() {
        struct Opaque(Forwarding);

        impl fmt::Debug for Opaque {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.debug_struct("Opaque").finish_non_exhaustive()
            }
        }

        impl fmt::Display for Opaque {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                fmt::Display::fmt(&self.0, f)
            }
        }

        impl std::error::Error for Opaque {
            fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
                self.0.source()
            }
        }

        let ours = Error::internal("OURS").with_source(an_external_error_with_causes(1));
        let err = Error::internal("top").with_source(Opaque(Forwarding(ours)));

        let expected = [
            "🛑 💥 Internal Error top",
            &format!("  Location: {}", err.location()),
            "  Caused by:",
            "    Opaque { .. }",
            "    └─ level 1",
            "      └─ root",
            "",
        ]
        .join("\n");
        assert_eq!(format!("{err:?}"), expected);
    }

    #[test]
    fn debug_prints_a_source_of_our_own_type_with_its_context_and_hint() {
        let db_error = Error::unavailable("connection timeout").with_context("host", "db:5432");
        let db_location = db_error.location();
        let service_error = Error::internal("query failed").with_source(db_error);

        let expected = [
            "🛑 💥 Internal Error query failed",
            &format!("  Location: {}", service_error.location()),
            "  Caused by:",
            "    🔄 ⚠️ Unavailable connection timeout",
            "      Context:",
            "        • host: db:5432",
            &format!("      Location: {db_location}"),
            "      💡 Safe to retry immediately",
            "",
        ]
        .join("\n");
        assert_eq!(format!("{service_error:?}"), expected);
    }
}
