use std::borrow::Cow;
use std::fmt;
use std::panic::Location;
use std::sync::Arc;

/// The result of an operation that fails with an [`Error`].
///
/// ```
/// use actionable_error::{Error, ErrorKind, Result};
///
/// fn find_user(id: u32) -> Result<&'static str> {
///     match id {
///         1 => Ok("Ada"),
///         _ => Err(Error::not_found("user not found")),
///     }
/// }
///
/// assert_eq!(find_user(1).unwrap(), "Ada");
/// assert_eq!(find_user(2).unwrap_err().kind(), ErrorKind::NotFound);
/// ```
pub type Result<T> = std::result::Result<T, Error>;

/// Categorizes errors by what the caller can do about them, not by their origin.
///
/// Whether to retry is the status of the error, not its kind: ask [`Error::is_temporary`].
///
/// A new kind breaks no caller: a `match` outside this crate needs a wildcard arm, so this one,
/// which names every kind of today, does not compile.
///
/// ```compile_fail,E0004
/// # use actionable_error::ErrorKind;
/// fn every_kind_of_today(kind: ErrorKind) {
///     match kind {
///         ErrorKind::NotFound
///         | ErrorKind::InvalidInput
///         | ErrorKind::Conflict
///         | ErrorKind::Unavailable
///         | ErrorKind::Internal
///         | ErrorKind::BusinessRuleViolation
///         | ErrorKind::Unauthorized
///         | ErrorKind::Forbidden
///         | ErrorKind::RateLimited
///         | ErrorKind::Busy => {}
///     }
/// }
/// ```
#[derive(Clone, Copy, PartialEq, Eq)]
#[deny(clippy::exhaustive_enums)]
#[non_exhaustive]
pub enum ErrorKind {
    /// The requested resource was not found.
    NotFound,
    /// Validation failed: the input must be fixed.
    InvalidInput,
    /// The request conflicts with the current state (e.g., optimistic concurrency check failed).
    Conflict,
    /// Something the service depends on failed or cannot be reached.
    Unavailable,
    /// An internal error occurred: it needs investigation, not another request.
    Internal,
    /// A business rule was violated: the request must change.
    BusinessRuleViolation,
    /// Authentication is required but missing or invalid.
    Unauthorized,
    /// The authenticated user doesn't have permission for this operation.
    Forbidden,
    /// Too many requests: the rate limit was exceeded.
    RateLimited,
    /// Nothing is broken: the service chose not to do this now (maintenance mode, the work is
    /// already running, a lock is held). The same request may succeed later.
    Busy,
}

impl fmt::Display for ErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            ErrorKind::NotFound => "Not Found",
            ErrorKind::Unauthorized => "Unauthorized",
            ErrorKind::Forbidden => "Forbidden",
            ErrorKind::RateLimited => "Rate Limited",
            ErrorKind::InvalidInput => "Invalid Input",
            ErrorKind::Internal => "Internal Error",
            ErrorKind::Conflict => "Conflict",
            ErrorKind::Unavailable => "Unavailable",
            ErrorKind::BusinessRuleViolation => "Business Rule Violation",
            ErrorKind::Busy => "Busy",
        };
        write!(f, "{}", s)
    }
}

impl ErrorKind {
    /// The status an error of this kind has unless its author says otherwise: `Conflict`,
    /// `Unavailable`, `RateLimited` and `Busy` are temporary (safe to retry), every other kind is
    /// permanent (don't retry).
    ///
    /// [`Error::new`] and the named constructors, such as [`Error::not_found`], give this status;
    /// [`Error::temporary`] and [`Error::permanent`] give another.
    pub fn usual_status(self) -> ErrorStatus {
        match self {
            ErrorKind::Conflict
            | ErrorKind::Unavailable
            | ErrorKind::RateLimited
            | ErrorKind::Busy => ErrorStatus::Temporary,
            ErrorKind::NotFound
            | ErrorKind::InvalidInput
            | ErrorKind::Internal
            | ErrorKind::BusinessRuleViolation
            | ErrorKind::Unauthorized
            | ErrorKind::Forbidden => ErrorStatus::Permanent,
        }
    }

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

/// Indicates whether an error is worth retrying.
///
/// ```
/// use actionable_error::{Error, ErrorKind, ErrorStatus};
///
/// assert_eq!(ErrorKind::Unavailable.usual_status(), ErrorStatus::Temporary);
///
/// let down = Error::unavailable("payment service down");
/// assert_eq!(down.status(), ErrorStatus::Temporary);
/// assert_eq!(down.persist().status(), ErrorStatus::Persistent);
/// ```
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ErrorStatus {
    /// Don't retry - the error is permanent (e.g., validation failure, not found)
    Permanent,
    /// Safe to retry - the error is temporary (e.g., network timeout, rate limit)
    Temporary,
    /// Was retried but still failing - escalate or give up. The code that retried a temporary
    /// error and gave up marks it with [`Error::persist`].
    Persistent,
}

impl fmt::Display for ErrorStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            ErrorStatus::Permanent => "Permanent",
            ErrorStatus::Temporary => "Temporary",
            ErrorStatus::Persistent => "Persistent",
        };
        write!(f, "{}", s)
    }
}

impl ErrorStatus {
    fn emoji(self) -> &'static str {
        match self {
            ErrorStatus::Permanent => "\u{1F6D1}",
            ErrorStatus::Temporary => "\u{1F504}",
            ErrorStatus::Persistent => "\u{26D4}",
        }
    }
}

impl fmt::Debug for ErrorStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {self}", self.emoji())
    }
}

/// A flat, actionable error structure designed for both machine and human consumers.
///
/// This design follows the principles from: <https://fast.github.io/blog/stop-forwarding-errors-start-designing-them/>
///
/// Key principles:
/// - Categorize by action (ErrorKind), not by origin
/// - Make retryability explicit (ErrorStatus)
/// - Capture rich context for debugging
/// - Keep structure flat and queryable
///
/// # Error Chaining
///
/// `with_source()` attaches an `actionable_error::Error`, any other error type or an error that is
/// already boxed, and [`std::error::Error::source`] reads it. `Debug` prints every cause once: a
/// cause that is an `actionable_error::Error` in full, with its own operation, context and source,
/// and any other cause in one line, as it displays.
///
/// ```
/// # use actionable_error::Error;
/// let db_error = Error::unavailable("Database connection timeout")
///     .with_operation("connect")
///     .with_context("host", "localhost:5432");
///
/// let service_error = Error::internal("Failed to fetch user data")
///     .with_operation("get_user")
///     .with_context("user_id", "123")
///     .with_source(db_error);
///
/// // Also works with external errors (std::io::Error, etc.)
/// let io_err = std::io::Error::new(std::io::ErrorKind::NotFound, "config missing");
/// let config_error = Error::internal("Failed to read config")
///     .with_source(io_err);
///
/// // And with an error that is already boxed
/// let boxed: Box<dyn std::error::Error + Send + Sync> = Box::new(std::fmt::Error);
/// let report_error = Error::internal("Failed to write the report")
///     .with_source(boxed);
/// ```
pub struct Error {
    /// What kind of error occurred - guides the caller's response
    kind: ErrorKind,
    /// Whether this error is worth retrying
    status: ErrorStatus,
    /// Human-readable error message
    message: Cow<'static, str>,
    /// The operation that was being performed
    operation: Option<&'static str>,
    /// Additional context as key-value pairs
    context: Vec<(&'static str, String)>,
    /// The underlying error, if any (type-erased for flexibility)
    source: Option<Box<dyn std::error::Error + Send + Sync>>,
    /// Location where the error was created (file:line:column)
    location: &'static Location<'static>,
}

impl Error {
    /// Create an error of the given kind, with the [usual status](ErrorKind::usual_status) of that
    /// kind: what the constructor named for a kind, such as [`Error::not_found`], gives.
    ///
    /// ```
    /// # use actionable_error::{Error, ErrorKind};
    /// let kind = ErrorKind::Unavailable;
    /// let down = Error::new(kind, "payment service down");
    ///
    /// assert!(down.is_temporary());
    /// ```
    #[track_caller]
    pub fn new(kind: ErrorKind, message: impl Into<Cow<'static, str>>) -> Self {
        Self {
            kind,
            status: kind.usual_status(),
            message: message.into(),
            operation: None,
            context: Vec::new(),
            source: None,
            location: Location::caller(),
        }
    }

    /// Create a permanent error (don't retry) of a kind that is [usually](ErrorKind::usual_status)
    /// temporary: a conflict that no retry settles, such as a name that is already taken.
    ///
    /// ```
    /// # use actionable_error::{Error, ErrorKind};
    /// let taken = Error::permanent(ErrorKind::Conflict, "the name is already taken");
    ///
    /// assert!(taken.is_permanent());
    /// ```
    #[track_caller]
    pub fn permanent(kind: ErrorKind, message: impl Into<Cow<'static, str>>) -> Self {
        Self {
            status: ErrorStatus::Permanent,
            ..Self::new(kind, message)
        }
    }

    /// Create a temporary error (safe to retry) of a kind that is [usually](ErrorKind::usual_status)
    /// permanent: a read just after a write, where the read model is behind, is not found yet.
    ///
    /// ```
    /// # use actionable_error::{Error, ErrorKind};
    /// let behind = Error::temporary(ErrorKind::NotFound, "the order is not in the read model yet");
    ///
    /// assert!(behind.is_temporary());
    /// ```
    #[track_caller]
    pub fn temporary(kind: ErrorKind, message: impl Into<Cow<'static, str>>) -> Self {
        Self {
            status: ErrorStatus::Temporary,
            ..Self::new(kind, message)
        }
    }

    /// Create a "not found" error.
    #[track_caller]
    pub fn not_found(message: impl Into<Cow<'static, str>>) -> Self {
        Self::new(ErrorKind::NotFound, message)
    }

    /// Create an "invalid input" error.
    #[track_caller]
    pub fn invalid_input(message: impl Into<Cow<'static, str>>) -> Self {
        Self::new(ErrorKind::InvalidInput, message)
    }

    /// Create a "conflict" error (e.g., optimistic concurrency failure).
    #[track_caller]
    pub fn conflict(message: impl Into<Cow<'static, str>>) -> Self {
        Self::new(ErrorKind::Conflict, message)
    }

    /// Create an "unavailable" error (something the service depends on failed or cannot be reached).
    #[track_caller]
    pub fn unavailable(message: impl Into<Cow<'static, str>>) -> Self {
        Self::new(ErrorKind::Unavailable, message)
    }

    /// Create an "internal" error (unexpected, needs investigation).
    #[track_caller]
    pub fn internal(message: impl Into<Cow<'static, str>>) -> Self {
        Self::new(ErrorKind::Internal, message)
    }

    /// Create a "business rule violation" error.
    #[track_caller]
    pub fn business_rule_violation(message: impl Into<Cow<'static, str>>) -> Self {
        Self::new(ErrorKind::BusinessRuleViolation, message)
    }

    /// Create a "busy" error: nothing is broken, and the same request may succeed later.
    ///
    /// The message is the reason the service does not do it now.
    #[track_caller]
    pub fn busy(reason: impl Into<Cow<'static, str>>) -> Self {
        Self::new(ErrorKind::Busy, reason)
    }

    /// Create an "unauthorized" error (authentication missing or invalid).
    #[track_caller]
    pub fn unauthorized(message: impl Into<Cow<'static, str>>) -> Self {
        Self::new(ErrorKind::Unauthorized, message)
    }

    /// Create a "forbidden" error (authenticated, but without permission).
    #[track_caller]
    pub fn forbidden(message: impl Into<Cow<'static, str>>) -> Self {
        Self::new(ErrorKind::Forbidden, message)
    }

    /// Create a "rate limited" error (too many requests).
    #[track_caller]
    pub fn rate_limited(message: impl Into<Cow<'static, str>>) -> Self {
        Self::new(ErrorKind::RateLimited, message)
    }

    /// Set the operation being performed when the error occurred.
    pub fn with_operation(mut self, operation: &'static str) -> Self {
        self.operation = Some(operation);
        self
    }

    /// Add context as a key-value pair.
    pub fn with_context(mut self, key: &'static str, value: impl fmt::Display) -> Self {
        self.context.push((key, value.to_string()));
        self
    }

    /// Attach a source error: an `actionable_error::Error`, any other error type or an error that
    /// is already boxed, as in [Error Chaining](Error#error-chaining).
    pub fn with_source(
        mut self,
        source: impl Into<Box<dyn std::error::Error + Send + Sync>>,
    ) -> Self {
        self.source = Some(source.into());
        self
    }

    /// Mark a temporary error as persistent: for the code that retried it and gave up.
    ///
    /// A permanent or persistent error is returned unchanged. This crate retries nothing itself,
    /// and nothing else makes a persistent error.
    ///
    /// ```
    /// # use actionable_error::Error;
    /// let down = Error::unavailable("payment service down");
    /// // retried, and it still fails
    /// let gave_up = down.persist();
    ///
    /// assert!(gave_up.is_persistent());
    /// ```
    pub fn persist(mut self) -> Self {
        if self.status == ErrorStatus::Temporary {
            self.status = ErrorStatus::Persistent;
        }
        self
    }

    /// Get the error kind.
    pub fn kind(&self) -> ErrorKind {
        self.kind
    }

    /// Get the error status.
    pub fn status(&self) -> ErrorStatus {
        self.status
    }

    /// Check if this error is temporary (worth retrying).
    pub fn is_temporary(&self) -> bool {
        self.status == ErrorStatus::Temporary
    }

    /// Check if this error is permanent (don't retry).
    pub fn is_permanent(&self) -> bool {
        self.status == ErrorStatus::Permanent
    }

    /// Check if this error is persistent (was retried and still fails).
    pub fn is_persistent(&self) -> bool {
        self.status == ErrorStatus::Persistent
    }

    /// Get the message, which `Display` hides for an internal error.
    pub fn message(&self) -> &str {
        &self.message
    }

    /// Get the operation being performed, if one was set.
    pub fn operation(&self) -> Option<&'static str> {
        self.operation
    }

    /// Get the context key-value pairs.
    pub fn context(&self) -> &[(&'static str, String)] {
        &self.context
    }

    /// Get the location where the error was created.
    ///
    /// Call the constructor in a closure, `map_err(|m| Error::unavailable(m))`: passed by name,
    /// `map_err(Error::unavailable)`, it gives a location inside the standard library.
    pub fn location(&self) -> &'static Location<'static> {
        self.location
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.kind == ErrorKind::Internal {
            write!(f, "Internal server error")
        } else {
            write!(f, "{}", self.message)
        }
    }
}

impl fmt::Debug for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.fmt_headline(f)?;
        self.fmt_operation(f)?;
        self.fmt_context(f)?;
        self.fmt_location(f)?;
        self.fmt_causes(f)?;
        self.fmt_hint(f)
    }
}

impl Error {
    fn fmt_headline(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "{} {:?} {}",
            self.status.emoji(),
            self.kind,
            self.message
        )
    }

    fn fmt_operation(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(operation) = self.operation {
            writeln!(f, "  Operation: {}", operation)?;
        }
        Ok(())
    }

    fn fmt_context(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if !self.context.is_empty() {
            writeln!(f, "  Context:")?;
            for (key, value) in &self.context {
                writeln!(f, "    • {}: {}", key, value)?;
            }
        }
        Ok(())
    }

    fn fmt_location(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "  Location: {}", self.location)
    }

    fn fmt_causes(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        const MAX_PRINTED_CAUSES_OF_THE_SOURCE: usize = 5;

        let chain = std::iter::successors(std::error::Error::source(self), |&cause| cause.source());
        for (depth, cause) in chain.enumerate() {
            if depth > MAX_PRINTED_CAUSES_OF_THE_SOURCE {
                return writeln!(f, "  {}└─ ...", "  ".repeat(depth));
            }
            match as_our_own_type(cause) {
                Some(ours) => return fmt_cause_of_our_own_type(ours, depth, f),
                None => fmt_external_cause(cause, depth, f)?,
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
        match (self.kind, self.status) {
            (_, ErrorStatus::Persistent) => {
                Some("💡 Multiple retries failed, may need manual intervention")
            }
            (ErrorKind::RateLimited, ErrorStatus::Temporary) => {
                Some("💡 Wait before retrying, consider exponential backoff")
            }
            (ErrorKind::Unavailable, ErrorStatus::Temporary) => {
                Some("💡 Safe to retry immediately")
            }
            (ErrorKind::Busy, ErrorStatus::Temporary) => Some("💡 Not now: try again later"),
            (ErrorKind::NotFound, ErrorStatus::Permanent) => {
                Some("💡 Verify the resource identifier is correct")
            }
            (ErrorKind::Unauthorized, _) => Some("💡 Check authentication credentials"),
            (ErrorKind::Forbidden, _) => Some("💡 Insufficient permissions for this operation"),
            (ErrorKind::InvalidInput, _) => Some("💡 Review and fix the request parameters"),
            (ErrorKind::BusinessRuleViolation, _) => {
                Some("💡 Review business logic and request parameters")
            }
            _ => None,
        }
    }
}

fn as_our_own_type<'a>(cause: &'a (dyn std::error::Error + 'static)) -> Option<&'a Error> {
    cause
        .downcast_ref::<Error>()
        .or_else(|| cause.downcast_ref::<Arc<Error>>().map(AsRef::as_ref))
        .or_else(|| cause.downcast_ref::<Box<Error>>().map(AsRef::as_ref))
}

/// Its own `Debug` holds the rest of its chain, so it ends the walk of the causes.
fn fmt_cause_of_our_own_type(
    cause: &Error,
    depth: usize,
    f: &mut fmt::Formatter<'_>,
) -> fmt::Result {
    let report = format!("{cause:?}");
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
fn fmt_external_cause(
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

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.source
            .as_ref()
            .map(|e| e.as_ref() as &(dyn std::error::Error + 'static))
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error as _;

    use super::*;

    #[test]
    fn test_error_creation() {
        let err = Error::not_found("user not found")
            .with_operation("fetch_user")
            .with_context("user_id", "123");

        assert_eq!(err.kind(), ErrorKind::NotFound);
        assert_eq!(err.status(), ErrorStatus::Permanent);
        assert!(err.is_permanent());
        assert!(!err.is_temporary());
        assert_eq!(err.operation(), Some("fetch_user"));
        assert_eq!(err.context().len(), 1);
    }

    #[test]
    fn a_fixed_message_and_no_context_ask_for_no_memory() {
        let kind = ErrorKind::Internal;
        let made = [
            Error::new(kind, "m"),
            Error::permanent(kind, "m"),
            Error::temporary(kind, "m"),
            Error::not_found("m"),
            Error::invalid_input("m"),
            Error::conflict("m"),
            Error::unavailable("m"),
            Error::internal("m"),
            Error::business_rule_violation("m"),
            Error::busy("m"),
            Error::unauthorized("m"),
            Error::forbidden("m"),
            Error::rate_limited("m"),
        ];

        for err in made {
            assert!(matches!(err.message, Cow::Borrowed("m")));
            assert_eq!(err.context.capacity(), 0);
            assert!(err.source.is_none());
        }
    }

    #[test]
    fn an_error_with_no_operation_set_has_none_and_debug_prints_no_operation() {
        let err = Error::not_found("user not found");

        assert_eq!(err.operation(), None);
        assert!(!format!("{:?}", err).contains("Operation:"));
    }

    #[test]
    fn a_string_is_still_a_message() {
        let err = Error::not_found(format!("user {} not found", 123));

        assert_eq!(format!("{}", err), "user 123 not found");
    }

    #[test]
    fn test_temporary_error() {
        let err = Error::unavailable("database connection failed");

        assert_eq!(err.kind(), ErrorKind::Unavailable);
        assert!(err.is_temporary());
        assert!(!err.is_permanent());
    }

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
    fn the_constructor_named_for_a_kind_gives_that_kind_and_its_usual_status() {
        use ErrorKind::*;
        use ErrorStatus::{Permanent, Temporary};

        let every_kind = [
            (Error::not_found("m"), NotFound, Permanent),
            (Error::invalid_input("m"), InvalidInput, Permanent),
            (Error::conflict("m"), Conflict, Temporary),
            (Error::unavailable("m"), Unavailable, Temporary),
            (Error::internal("m"), Internal, Permanent),
            (
                Error::business_rule_violation("m"),
                BusinessRuleViolation,
                Permanent,
            ),
            (Error::unauthorized("m"), Unauthorized, Permanent),
            (Error::forbidden("m"), Forbidden, Permanent),
            (Error::rate_limited("m"), RateLimited, Temporary),
            (Error::busy("m"), Busy, Temporary),
        ];

        for (err, kind, usual_status) in every_kind {
            assert_eq!(kind.usual_status(), usual_status);
            assert_eq!(err.kind(), kind);
            assert_eq!(err.status(), usual_status);
            assert_eq!(Error::new(kind, "m").status(), usual_status);
        }
    }

    #[test]
    fn the_author_of_an_error_may_give_a_status_that_is_not_the_usual_one_of_its_kind() {
        let behind = Error::temporary(ErrorKind::NotFound, "not in the read model yet");
        let taken = Error::permanent(ErrorKind::Conflict, "the name is already taken");

        assert_eq!(behind.status(), ErrorStatus::Temporary);
        assert_eq!(taken.status(), ErrorStatus::Permanent);
    }

    #[test]
    fn a_temporary_error_persisted_is_persistent() {
        let err = Error::unavailable("payment service down").persist();

        assert_eq!(err.status(), ErrorStatus::Persistent);
        assert!(err.is_persistent());
        assert!(!err.is_temporary());
    }

    #[test]
    fn a_permanent_error_persisted_stays_permanent() {
        let err = Error::not_found("user not found").persist();

        assert_eq!(err.status(), ErrorStatus::Permanent);
        assert!(!err.is_persistent());
    }

    #[test]
    fn a_persistent_error_persisted_stays_persistent() {
        let err = Error::unavailable("payment service down")
            .persist()
            .persist();

        assert_eq!(err.status(), ErrorStatus::Persistent);
    }

    #[test]
    fn persist_keeps_everything_but_the_status() {
        let temporary = Error::unavailable("payment service down")
            .with_operation("charge")
            .with_context("order", 42)
            .with_source(Error::internal("connection refused"));
        let location = temporary.location();

        let persistent = temporary.persist();

        assert_eq!(persistent.kind(), ErrorKind::Unavailable);
        assert_eq!(persistent.message(), "payment service down");
        assert_eq!(persistent.operation(), Some("charge"));
        assert_eq!(persistent.context(), [("order", "42".to_string())]);
        assert!(format!("{:?}", persistent.source()).contains("connection refused"));
        assert_eq!(persistent.location(), location);
    }

    #[test]
    fn debug_hints_that_retries_failed_for_a_persistent_unavailable_error() {
        let debug = format!("{:?}", Error::unavailable("payment service down").persist());

        assert!(debug.contains("⛔ ⚠️ Unavailable payment service down"));
        assert!(debug.contains("💡 Multiple retries failed, may need manual intervention"));
    }

    #[test]
    fn an_error_of_our_own_type_can_be_a_source() {
        let original = Error::not_found("item not found").with_context("item_id", "456");

        let wrapped = Error::internal("Failed to retrieve item")
            .with_operation("get_item")
            .with_source(original);

        assert_eq!(wrapped.kind(), ErrorKind::Internal);
        assert_eq!(wrapped.status(), ErrorStatus::Permanent);
        assert!(wrapped.source().is_some());
        let source = wrapped.source().unwrap();
        assert!(source.to_string().contains("item not found"));
    }

    #[test]
    fn an_error_that_is_already_boxed_can_be_a_source() {
        let boxed: Box<dyn std::error::Error + Send + Sync> =
            Box::new(std::io::Error::other("disk full"));

        let err = Error::internal("Failed to persist event").with_source(boxed);

        assert_eq!(
            err.source().map(ToString::to_string).as_deref(),
            Some("disk full")
        );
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
    fn a_source_of_our_own_type_keeps_its_operation_and_context() {
        let api_error = Error::unavailable("Service down")
            .with_operation("call_api")
            .with_context("service", "payment-api");

        let wrapped = Error::internal("Payment processing failed")
            .with_operation("process_payment")
            .with_source(api_error);

        // Verify the error chain is preserved
        assert!(wrapped.source().is_some());
        let source = wrapped.source().unwrap();

        // The source should be an actionable_error::Error with full information
        assert!(source.to_string().contains("Service down"));
        // Debug output contains full context
        let source_debug = format!("{:?}", source);
        assert!(source_debug.contains("call_api"));
        assert!(source_debug.contains("payment-api"));
    }

    #[test]
    fn an_external_error_can_be_a_source() {
        let io_err = std::io::Error::new(std::io::ErrorKind::NotFound, "config.json not found");

        let wrapped = Error::internal("Failed to load configuration")
            .with_operation("load_config")
            .with_source(io_err);

        assert!(wrapped.source().is_some());
        let source = wrapped.source().unwrap();
        assert!(source.to_string().contains("config.json not found"));
    }

    #[test]
    fn test_internal_error_display_is_generic() {
        let err = Error::internal("database connection pool exhausted")
            .with_operation("acquire_connection")
            .with_context("pool", "primary");

        // Display hides the real message to avoid leaking internals to users
        assert_eq!(format!("{}", err), "Internal server error");
        // Debug still exposes the full details for developers
        let debug = format!("{:?}", err);
        assert!(debug.contains("database connection pool exhausted"));
        assert!(debug.contains("acquire_connection"));
        assert!(debug.contains("primary"));
    }

    #[test]
    fn message_gives_the_message_display_hides_for_an_internal_error() {
        let err = Error::internal("database connection pool exhausted");

        assert_eq!(err.message(), "database connection pool exhausted");
        assert_eq!(format!("{}", err), "Internal server error");
    }

    #[test]
    fn test_non_internal_error_display_shows_message() {
        assert_eq!(
            format!("{}", Error::not_found("order 42 not found")),
            "order 42 not found"
        );
        assert_eq!(
            format!("{}", Error::invalid_input("email is required")),
            "email is required"
        );
        assert_eq!(
            format!("{}", Error::conflict("version mismatch")),
            "version mismatch"
        );
        assert_eq!(
            format!("{}", Error::unavailable("payment service down")),
            "payment service down"
        );
    }

    #[test]
    fn test_display_shows_only_message() {
        let err = Error::not_found("user not found")
            .with_operation("fetch_user")
            .with_context("user_id", "123");

        let display = format!("{}", err);
        assert_eq!(display, "user not found");
        // Display must NOT contain debug-only details
        assert!(!display.contains("Operation:"));
        assert!(!display.contains("Location:"));
        assert!(!display.contains("Context:"));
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
    fn test_error_kind_display_no_emoji() {
        assert_eq!(format!("{}", ErrorKind::NotFound), "Not Found");
        assert_eq!(format!("{}", ErrorKind::Internal), "Internal Error");
        assert_eq!(format!("{}", ErrorKind::InvalidInput), "Invalid Input");
        assert_eq!(format!("{}", ErrorKind::Conflict), "Conflict");
        assert_eq!(
            format!("{}", ErrorKind::BusinessRuleViolation),
            "Business Rule Violation"
        );
    }

    #[test]
    fn test_error_kind_debug_with_emoji() {
        assert!(format!("{:?}", ErrorKind::NotFound).contains("🔍"));
        assert!(format!("{:?}", ErrorKind::Internal).contains("💥"));
        assert!(format!("{:?}", ErrorKind::InvalidInput).contains("❌"));
        assert!(format!("{:?}", ErrorKind::Conflict).contains("⚔"));
        assert!(format!("{:?}", ErrorKind::Unavailable).contains("⚠"));
    }

    #[test]
    fn a_busy_error_is_temporary_and_carries_its_reason() {
        let err = Error::busy("maintenance in progress");

        assert_eq!(err.kind(), ErrorKind::Busy);
        assert_eq!(err.status(), ErrorStatus::Temporary);
        assert!(err.is_temporary());
        assert_eq!(format!("{}", err), "maintenance in progress");
    }

    #[test]
    fn a_busy_kind_displays_plainly_and_debugs_with_its_emoji() {
        assert_eq!(format!("{}", ErrorKind::Busy), "Busy");
        assert_eq!(format!("{:?}", ErrorKind::Busy), "⏳ Busy");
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
                Error::temporary(kind, "m").persist(),
            ]
        })
        .collect()
    }

    #[test]
    fn a_persistent_error_of_any_kind_hints_that_retries_failed() {
        for err in every_kind_with_every_status() {
            let hinted = format!("{err:?}").contains("💡 Multiple retries failed");

            assert_eq!(hinted, err.is_persistent(), "\n{err:?}");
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
    fn test_error_status_display_no_emoji() {
        assert_eq!(format!("{}", ErrorStatus::Permanent), "Permanent");
        assert_eq!(format!("{}", ErrorStatus::Temporary), "Temporary");
        assert_eq!(format!("{}", ErrorStatus::Persistent), "Persistent");
    }

    #[test]
    fn test_error_status_debug_with_emoji() {
        assert!(format!("{:?}", ErrorStatus::Permanent).contains("🛑"));
        assert!(format!("{:?}", ErrorStatus::Temporary).contains("🔄"));
        assert!(format!("{:?}", ErrorStatus::Persistent).contains("⛔"));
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

        let err = Error::internal("Failed to persist event")
            .with_operation("persist")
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
