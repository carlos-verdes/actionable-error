//! What `Debug` prints for an error, its kind and its status: the report a developer reads.

use std::fmt;
use std::io;
use std::sync::Arc;

use crate::error::{Error, ErrorKind, ErrorStatus};

const MAX_PRINTED_CAUSES_OF_THE_SOURCE: usize = 5;
const MAX_FOLLOWED_CAUSES: usize = 32;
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
        write!(f, "{}", PrintedCauses::of(self))
    }
}

struct PrintedCauses(Vec<PrintedCause>);

enum PrintedCause {
    Ours {
        report: String,
    },
    External {
        text: String,
        debug_with_our_report: Option<String>,
    },
}

impl PrintedCauses {
    fn of(error: &(dyn std::error::Error + 'static)) -> Self {
        let mut chain = Vec::new();
        for cause in causes_of(error).take(MAX_FOLLOWED_CAUSES) {
            chain.push(cause);
            if as_our_own_type(cause).is_some() {
                break;
            }
        }
        chain
            .into_iter()
            .rev()
            .fold(Self(Vec::new()), Self::with_the_cause_above)
    }

    fn with_the_cause_above(mut self, cause: &(dyn std::error::Error + 'static)) -> Self {
        let printed = if let Some(ours) = as_our_own_type(cause) {
            PrintedCause::Ours {
                report: format!("{ours:?}"),
            }
        } else {
            let debug = format!("{cause:?}");
            let holds_more = self.lacks_a_report_in(&debug);
            if holds_more && self.is_all_in(&debug) {
                self.0.clear();
            }
            PrintedCause::External {
                text: cause.to_string(),
                debug_with_our_report: holds_more.then_some(debug),
            }
        };
        self.0.insert(0, printed);
        self
    }

    fn lacks_a_report_in(&self, debug: &str) -> bool {
        holds_a_report_of_ours(debug)
            && holds_a_report_of_ours(
                &self
                    .reports()
                    .fold(without_indentation(debug), |left, report| {
                        left.replace(&without_indentation(report), "")
                    }),
            )
    }

    fn reports(&self) -> impl Iterator<Item = &str> {
        self.0.iter().filter_map(|cause| match cause {
            PrintedCause::Ours { report } => Some(report.as_str()),
            PrintedCause::External {
                debug_with_our_report,
                ..
            } => debug_with_our_report.as_deref(),
        })
    }

    fn is_all_in(&self, debug: &str) -> bool {
        without_indentation(debug).contains(&without_indentation(&self.to_string()))
    }
}

impl fmt::Display for PrintedCauses {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (depth, cause) in self.0.iter().enumerate() {
            if depth > MAX_PRINTED_CAUSES_OF_THE_SOURCE {
                return writeln!(f, "  {}{TRUNCATION_MARKER}", "  ".repeat(depth));
            }
            match cause {
                PrintedCause::Ours { report } => fmt_nested(report, depth, f)?,
                PrintedCause::External {
                    text,
                    debug_with_our_report,
                } => {
                    fmt_in_one_line(text, depth, f)?;
                    if let Some(debug) = debug_with_our_report {
                        fmt_indented(debug.lines(), depth, f)?;
                    }
                }
            }
        }
        Ok(())
    }
}

/// A report is told by its line `Status:` and, below it, its line `Location: file:line:column`.
fn holds_a_report_of_ours(debug: &str) -> bool {
    debug
        .lines()
        .map(str::trim_start)
        .skip_while(|line| !line.starts_with("Status: "))
        .filter_map(|line| line.strip_prefix("Location: "))
        .any(is_a_file_a_line_and_a_column)
}

fn is_a_file_a_line_and_a_column(location: &str) -> bool {
    let is_a_number = |part: &str| part.parse::<u32>().is_ok();
    let from_the_end: Vec<&str> = location.rsplitn(3, ':').collect();

    matches!(from_the_end[..], [column, line, _file] if is_a_number(column) && is_a_number(line))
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

fn without_indentation(report: &str) -> String {
    report.split_inclusive('\n').map(str::trim_start).collect()
}

fn fmt_nested(report: &str, depth: usize, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    let mut lines = report.lines();
    if depth == 0 {
        writeln!(f, "  Caused by:")?;
    } else {
        fmt_in_one_line(lines.next().unwrap_or_default(), depth, f)?;
    }
    fmt_indented(lines, depth, f)
}

fn fmt_in_one_line(text: &str, depth: usize, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    if depth == 0 {
        writeln!(f, "  Caused by: {text}")
    } else {
        writeln!(f, "  {}└─ {text}", "  ".repeat(depth))
    }
}

fn fmt_indented(
    lines: std::str::Lines<'_>,
    depth: usize,
    f: &mut fmt::Formatter<'_>,
) -> fmt::Result {
    let indent = if depth == 0 {
        "    ".to_string()
    } else {
        format!("  {}   ", "  ".repeat(depth))
    };
    for line in lines {
        writeln!(f, "{indent}{line}")?;
    }
    Ok(())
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
    struct Forwarding<E>(E);

    impl<E: std::error::Error> fmt::Display for Forwarding<E> {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            fmt::Display::fmt(&self.0, f)
        }
    }

    impl<E: std::error::Error> std::error::Error for Forwarding<E> {
        fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
            self.0.source()
        }
    }

    #[derive(Debug)]
    struct AddsATextAndSkipsItsCause<E>(E);

    impl<E: std::error::Error> fmt::Display for AddsATextAndSkipsItsCause<E> {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, "basket: {}", self.0)
        }
    }

    impl<E: std::error::Error> std::error::Error for AddsATextAndSkipsItsCause<E> {
        fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
            self.0.source()
        }
    }

    #[derive(Debug)]
    struct GivesItsCause<E>(E);

    impl<E: std::error::Error> fmt::Display for GivesItsCause<E> {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("checkout failed")
        }
    }

    impl<E: std::error::Error + 'static> std::error::Error for GivesItsCause<E> {
        fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
            Some(&self.0)
        }
    }

    #[test]
    fn our_error_of_any_kind_held_by_a_wrapper_is_printed_in_full_and_once() {
        type Boxed = Box<dyn std::error::Error + Send + Sync>;
        let wrappers = [
            (
                "forwarding",
                (|ours| Box::new(Forwarding(ours))) as fn(Error) -> Boxed,
            ),
            ("with a text added", |ours| {
                Box::new(AddsATextAndSkipsItsCause(ours))
            }),
            ("two wrappers", |ours| {
                Box::new(Forwarding(Forwarding(ours)))
            }),
            ("a wrapper that gives a forwarding one", |ours| {
                Box::new(GivesItsCause(Forwarding(ours)))
            }),
            ("a wrapper that gives our error", |ours| {
                Box::new(GivesItsCause(ours))
            }),
            ("a forwarding one around one that gives our error", |ours| {
                Box::new(Forwarding(GivesItsCause(ours)))
            }),
            ("in an Arc", |ours| Box::new(Arc::new(Forwarding(ours)))),
            ("in a Box", |ours| Box::new(Box::new(Forwarding(ours)))),
            ("in an io::Error", |ours| {
                Box::new(io::Error::other(Forwarding(ours)))
            }),
            ("an io::Error in an Arc", |ours| {
                Box::new(Arc::new(io::Error::other(ours)))
            }),
        ];

        for (name, wrap) in wrappers {
            for kind in [ErrorKind::Internal, ErrorKind::Unavailable] {
                let other = Error::conflict("OTHER").with_context("version", 5);
                let ours = Error::new(kind, "OURS")
                    .with_operation("charge")
                    .with_context("host", "db-1")
                    .with_source(other);
                let headline = format!("{kind:?} OURS\n");
                let location = format!("Location: {}\n", ours.location());
                let debug = format!("{:?}", Error::internal("top").with_source(wrap(ours)));

                for part in [
                    headline.as_str(),
                    "Operation: charge",
                    "host: db-1",
                    &location,
                    "OTHER",
                    "version: 5",
                ] {
                    assert_eq!(debug.matches(part).count(), 1, "{name}: {part}\n{debug}");
                }
            }
        }
    }

    #[test]
    fn the_text_that_a_wrapper_adds_is_printed_above_its_debug() {
        let ours = Error::conflict("card expired").with_operation("charge");
        let ours_location = ours.location();
        let err = Error::internal("top").with_source(AddsATextAndSkipsItsCause(ours));

        let expected = [
            "🛑 💥 Internal Error top",
            "  Status: permanent",
            &format!("  Location: {}", err.location()),
            "  Caused by: basket: card expired",
            "    AddsATextAndSkipsItsCause(🔄 ⚔️ Conflict card expired",
            "      Status: temporary",
            "      Operation: charge",
            &format!("      Location: {ours_location}"),
            "    )",
            "",
        ]
        .join("\n");
        assert_eq!(format!("{err:?}"), expected);
    }

    #[test]
    fn a_wrapper_that_gives_our_error_is_printed_in_one_line_above_our_error() {
        let ours = Error::conflict("card expired");
        let ours_location = ours.location();
        let err = Error::internal("top").with_source(GivesItsCause(ours));

        let expected = [
            "🛑 💥 Internal Error top",
            "  Status: permanent",
            &format!("  Location: {}", err.location()),
            "  Caused by: checkout failed",
            "    └─ 🔄 ⚔️ Conflict card expired",
            "         Status: temporary",
            &format!("         Location: {ours_location}"),
            "",
        ]
        .join("\n");
        assert_eq!(format!("{err:?}"), expected);
    }

    #[test]
    fn an_external_error_that_holds_no_report_of_ours_is_printed_in_one_line() {
        struct DebugIsItsText(&'static str);

        impl fmt::Debug for DebugIsItsText {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "DEBUG {}", self.0)
            }
        }

        impl fmt::Display for DebugIsItsText {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.0)
            }
        }

        impl std::error::Error for DebugIsItsText {}

        for text in [
            "Internal server error",
            "Status: permanent, Location: src/main.rs:1:2",
            "redirected\nStatus: 302\nLocation: /login",
            "delayed\nStatus: waiting\nLocation: 10:30",
        ] {
            let debug = format!(
                "{:?}",
                Error::internal("top").with_source(DebugIsItsText(text))
            );

            assert!(
                debug.ends_with(&format!("  Caused by: {text}\n")),
                "\n{debug}"
            );
        }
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
            .with_source(Forwarding(Error::conflict("card expired")));

        assert_eq!(format!("{err:#?}"), format!("{err:?}"));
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
            "  Status: temporary",
            &format!("  Location: {}", err.location()),
            "  Caused by: Internal server error",
            "    Forwarding(🛑 💥 Internal Error card not charged",
            "      Status: permanent",
            "      Operation: charge",
            &format!("      Location: {ours_location}"),
            "      Caused by: level 1",
            "        └─ root",
            "    )",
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

    /// Forwards to our error, with a `Debug` of its own.
    struct WithDebug(Error, fn(&Error, &mut fmt::Formatter<'_>) -> fmt::Result);

    impl fmt::Debug for WithDebug {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            (self.1)(&self.0, f)
        }
    }

    impl fmt::Display for WithDebug {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            fmt::Display::fmt(&self.0, f)
        }
    }

    impl std::error::Error for WithDebug {
        fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
            std::error::Error::source(&self.0)
        }
    }

    fn opaque(_: &Error, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Opaque { .. }")
    }

    fn with_the_word_timeout(_: &Error, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Http { status: 500, timeout: 30 }")
    }

    fn the_text_of_each_cause(ours: &Error, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{ours}")?;
        causes_of(ours).try_for_each(|cause| write!(f, ": {cause}"))
    }

    fn the_headline(ours: &Error, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(format!("{ours:?}").lines().next().unwrap())
    }

    #[test]
    fn the_causes_that_the_debug_of_a_wrapper_hides_are_still_printed() {
        let ours = Error::internal("OURS").with_source(an_external_error_with_causes(1));
        let err = Error::internal("top").with_source(WithDebug(ours, opaque));

        let expected = [
            "🛑 💥 Internal Error top",
            "  Status: permanent",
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
    fn our_error_is_printed_below_a_wrapper_whatever_the_debug_of_the_wrapper_prints() {
        let wrapper_debugs = [
            ("opaque", opaque as fn(&Error, &mut fmt::Formatter<'_>) -> _),
            ("the word timeout", with_the_word_timeout),
            ("the text of each cause", the_text_of_each_cause),
            ("the headline", the_headline),
        ];
        let places = [
            (
                "the next cause",
                (|ours| Error::internal("timeout").with_source(ours)) as fn(Error) -> Error,
            ),
            ("in a wrapper", |ours| {
                Error::internal("timeout").with_source(Forwarding(ours))
            }),
            ("below an external cause", |ours| {
                Error::internal("timeout").with_source(ExternalError {
                    msg: "timeout".into(),
                    cause: Some(Box::new(ours)),
                })
            }),
            ("below another wrapper", |ours| {
                let inner = Error::internal("timeout").with_source(ours);
                Error::internal("timeout").with_source(WithDebug(inner, opaque))
            }),
        ];

        let mut hidden = Vec::new();
        for (debug_name, wrapper_debug) in wrapper_debugs {
            for (place_name, place) in places {
                for kind in [ErrorKind::Internal, ErrorKind::Unavailable] {
                    let ours = Error::new(kind, "timeout").with_context("host", "db-1");
                    let location = ours.location();
                    let debug = format!(
                        "{:?}",
                        Error::internal("top").with_source(WithDebug(place(ours), wrapper_debug))
                    );

                    let shown = debug.contains("host: db-1")
                        && debug.contains(&format!("Location: {location}\n"));
                    if !shown {
                        hidden.push(format!("{debug_name}, {place_name}, {kind}"));
                    }
                }
            }
        }
        assert!(hidden.is_empty(), "{hidden:#?}");
    }

    #[test]
    fn an_external_cause_is_printed_unless_the_debug_of_the_wrapper_prints_it_as_a_cause() {
        let ours_without_its_causes = |ours: &Error, f: &mut fmt::Formatter<'_>| {
            let report = format!("{ours:?}");
            let (without_causes, _) = report.split_once("  Caused by:").unwrap();
            write!(f, "Http {{ timeout: 30, error: {without_causes}}}")
        };
        let ours = Error::unavailable("OURS").with_source(io::Error::other("timeout"));
        let wrapper = WithDebug(ours, ours_without_its_causes);
        let debug = format!("{:?}", Error::internal("top").with_source(wrapper));

        assert!(debug.contains("Http { timeout: 30"), "\n{debug}");
        assert!(debug.contains("└─ timeout\n"), "\n{debug}");
    }

    #[test]
    fn a_long_chain_below_a_wrapper_is_printed_once_with_its_truncation_marker() {
        let ours = Error::internal("OURS").with_source(an_external_error_with_causes(8));
        let debug = format!("{:?}", Error::internal("top").with_source(Forwarding(ours)));

        for part in ["OURS", "level 8", "level 3", "└─ ..."] {
            assert_eq!(debug.matches(part).count(), 1, "{part}\n{debug}");
        }
    }

    #[test]
    fn each_of_many_nested_wrappers_is_printed_once() {
        let mut err = Error::internal("ROOT");
        for _ in 0..9 {
            err = Error::internal("timeout").with_source(Forwarding(err));
        }
        let debug = format!("{err:?}");

        assert_eq!(debug.matches("ROOT").count(), 1, "\n{debug}");
    }

    #[test]
    fn our_error_too_deep_to_be_printed_below_a_wrapper_leaves_a_truncation_marker() {
        let mut deep = ExternalError {
            msg: "external".into(),
            cause: Some(Box::new(Error::unavailable("ROOT"))),
        };
        for _ in 0..8 {
            deep = ExternalError {
                msg: "external".into(),
                cause: Some(Box::new(deep)),
            };
        }
        let ours = Error::internal("OURS").with_source(deep);
        let wrapper = WithDebug(ours, the_text_of_each_cause);
        let debug = format!("{:?}", Error::internal("top").with_source(wrapper));

        assert!(debug.contains("└─ ...\n"), "\n{debug}");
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
