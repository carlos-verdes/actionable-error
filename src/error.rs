use std::fmt;
use std::panic::Location;
use std::time::Duration;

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
/// A new kind is a breaking release, so that every `match` on the kind is asked to cover it. For
/// one, a library that answers HTTP gives each kind its status code:
///
/// ```
/// use actionable_error::{Error, ErrorKind};
///
/// fn status_code(kind: ErrorKind) -> u16 {
///     match kind {
///         ErrorKind::InvalidInput => 400,
///         ErrorKind::Unauthorized => 401,
///         ErrorKind::Forbidden => 403,
///         ErrorKind::NotFound => 404,
///         ErrorKind::Conflict => 409,
///         ErrorKind::BusinessRuleViolation => 422,
///         ErrorKind::RateLimited => 429,
///         ErrorKind::Internal => 500,
///         ErrorKind::Unavailable | ErrorKind::Busy => 503,
///     }
/// }
///
/// assert_eq!(status_code(Error::not_found("user not found").kind()), 404);
/// ```
#[derive(Clone, Copy, PartialEq, Eq)]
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
    /// `Unavailable`, `RateLimited` and `Busy` are temporary (worth retrying), every other kind is
    /// permanent (don't retry).
    ///
    /// [`Error::new`] and the named constructors, such as [`Error::not_found`], give this status;
    /// [`Error::temporary`], [`Error::permanent`] and [`Error::with_retry_after`] give another.
    pub fn default_status(self) -> ErrorStatus {
        match self {
            ErrorKind::Conflict
            | ErrorKind::Unavailable
            | ErrorKind::RateLimited
            | ErrorKind::Busy => ErrorStatus::Temporary { retry_after: None },
            ErrorKind::NotFound
            | ErrorKind::InvalidInput
            | ErrorKind::Internal
            | ErrorKind::BusinessRuleViolation
            | ErrorKind::Unauthorized
            | ErrorKind::Forbidden => ErrorStatus::Permanent,
        }
    }
}

/// Indicates whether an error is worth retrying.
///
/// ```
/// use actionable_error::{Error, ErrorKind, ErrorStatus};
///
/// assert_eq!(ErrorKind::NotFound.default_status(), ErrorStatus::Permanent);
///
/// let down = Error::unavailable("payment service down");
/// assert_eq!(down.status(), ErrorStatus::Temporary { retry_after: None });
/// assert_eq!(down.mark_retry_exhausted().status(), ErrorStatus::RetryExhausted);
/// ```
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ErrorStatus {
    /// Don't retry - the error is permanent (e.g., validation failure, not found)
    Permanent,
    /// Worth retrying - the error is temporary (e.g., network timeout, rate limit). Whether
    /// repeating the request is safe is for the caller to know.
    Temporary {
        /// How long to wait before a retry, when the author of the error said.
        retry_after: Option<Duration>,
    },
    /// Stop retrying - the error was worth retrying, it was retried, and the code that retried
    /// stopped and marked it with [`Error::mark_retry_exhausted`]. Unlike a permanent error, the
    /// same request may still succeed later.
    RetryExhausted,
}

impl fmt::Display for ErrorStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            ErrorStatus::Permanent => "Permanent",
            ErrorStatus::Temporary { .. } => "Temporary",
            ErrorStatus::RetryExhausted => "Retry Exhausted",
        };
        write!(f, "{}", s)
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
/// An error can be sent to and shared between threads.
///
/// # What a User May See
///
/// What `Display` prints may reach a user: the message, or a generic text for an internal error. So
/// a message holds nothing private, such as a host, a table or a query: those go in the context or
/// the source, which `Display` never prints.
///
/// `Debug` prints everything and is for a developer: it goes to a log, never to a user.
/// [`Error::message`] gives the real message of an internal error, so it is not for a user either.
/// Nor is the output of a tool that walks [`std::error::Error::source`]: it prints the text of
/// every cause.
///
/// ```
/// # use actionable_error::Error;
/// let error = Error::unavailable("orders are unavailable, try again later")
///     .with_context("host", "db-1.internal");
///
/// assert!(!error.to_string().contains("db-1.internal"));
/// assert!(format!("{error:?}").contains("db-1.internal"));
/// ```
///
/// A wrapper decides its own text. One that displays our error, as `#[error(transparent)]` or `{0}`
/// in its message does, still hides the message of an internal error; one whose `Display` prints
/// our `Debug` or [`Error::message`] shows it.
///
/// # Error Chaining
///
/// `with_source()` attaches an `actionable_error::Error`, any other error type or an error that is
/// already boxed, and [`std::error::Error::source`] reads it. `Debug` prints each cause: one that is
/// an `actionable_error::Error`, or a [`std::io::Error`] that holds one, in full, with its own
/// operation, context and source, and any other in one line, as it displays.
///
/// A wrapper that forwards `Display` and `source` to an `actionable_error::Error`, as
/// `#[error(transparent)]` of thiserror does, is printed with its own `Debug` when that error is
/// internal; when it is not, the wrapper shows its message but not its operation, context or
/// location.
///
/// Each cause is printed once, unless the `Debug` of such a wrapper leaves out a part of its causes:
/// the report then prints them below it.
///
/// ```
/// # use actionable_error::Error;
/// let db_error = Error::unavailable("User data is unavailable")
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
    message: String,
    /// The operation that was being performed
    operation: Option<&'static str>,
    /// Additional context as key-value pairs
    context: Vec<(&'static str, String)>,
    /// The underlying error, if any (type-erased for flexibility)
    source: Option<Box<dyn std::error::Error + Send + Sync>>,
    /// Location where the error was created (file:line:column)
    location: &'static Location<'static>,
    /// What the code that retries recorded, boxed to keep the error small
    retries: Option<Box<Retries>>,
}

#[derive(Default)]
struct Retries {
    attempts: Option<u32>,
    last_wait: Option<Duration>,
}

impl Error {
    /// Create an error of the given kind, with the [default status](ErrorKind::default_status) of
    /// that kind: what the constructor named for a kind, such as [`Error::not_found`], gives.
    ///
    /// The message may be any text [a user may see](Error#what-a-user-may-see). When the text comes
    /// from another error, [`Error::with_source`] keeps that error whole and
    /// [`Error::with_context`] holds a detail, so the message can say what this code was doing.
    ///
    /// ```
    /// # use actionable_error::{Error, ErrorKind};
    /// let refused = std::io::Error::other("connection refused");
    /// let down = Error::new(ErrorKind::Unavailable, "could not charge the card")
    ///     .with_context("order", 42)
    ///     .with_source(refused);
    ///
    /// assert!(down.is_temporary());
    /// ```
    #[track_caller]
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            status: kind.default_status(),
            message: message.into(),
            operation: None,
            context: Vec::new(),
            source: None,
            location: Location::caller(),
            retries: None,
        }
    }

    /// Create a permanent error (don't retry) of a kind that is temporary
    /// [by default](ErrorKind::default_status): a conflict that no retry settles, such as a name
    /// that is already taken.
    ///
    /// ```
    /// # use actionable_error::{Error, ErrorKind};
    /// let taken = Error::permanent(ErrorKind::Conflict, "the name is already taken");
    ///
    /// assert!(taken.is_permanent());
    /// ```
    #[track_caller]
    pub fn permanent(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            status: ErrorStatus::Permanent,
            ..Self::new(kind, message)
        }
    }

    /// Create a temporary error (worth retrying) of a kind that is permanent
    /// [by default](ErrorKind::default_status): a read just after a write, where the read model is
    /// behind, is not found yet.
    ///
    /// ```
    /// # use actionable_error::{Error, ErrorKind};
    /// let behind = Error::temporary(ErrorKind::NotFound, "the order is not ready yet");
    ///
    /// assert!(behind.is_temporary());
    /// ```
    #[track_caller]
    pub fn temporary(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            status: ErrorStatus::Temporary { retry_after: None },
            ..Self::new(kind, message)
        }
    }

    /// Create a "not found" error.
    #[track_caller]
    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::NotFound, message)
    }

    /// Create an "invalid input" error.
    #[track_caller]
    pub fn invalid_input(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::InvalidInput, message)
    }

    /// Create a "conflict" error (e.g., optimistic concurrency failure).
    #[track_caller]
    pub fn conflict(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Conflict, message)
    }

    /// Create an "unavailable" error (something the service depends on failed or cannot be reached).
    #[track_caller]
    pub fn unavailable(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Unavailable, message)
    }

    /// Create an "internal" error (unexpected, needs investigation).
    #[track_caller]
    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Internal, message)
    }

    /// Create a "business rule violation" error.
    #[track_caller]
    pub fn business_rule_violation(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::BusinessRuleViolation, message)
    }

    /// Create a "busy" error: nothing is broken, and the same request may succeed later.
    ///
    /// The message is the reason the service does not do it now.
    #[track_caller]
    pub fn busy(reason: impl Into<String>) -> Self {
        Self::new(ErrorKind::Busy, reason)
    }

    /// Create an "unauthorized" error (authentication missing or invalid).
    #[track_caller]
    pub fn unauthorized(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Unauthorized, message)
    }

    /// Create a "forbidden" error (authenticated, but without permission).
    #[track_caller]
    pub fn forbidden(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Forbidden, message)
    }

    /// Create a "rate limited" error (too many requests).
    #[track_caller]
    pub fn rate_limited(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::RateLimited, message)
    }

    /// Set the operation being performed when the error occurred.
    pub fn with_operation(mut self, operation: &'static str) -> Self {
        self.operation = Some(operation);
        self
    }

    /// Add context as a key-value pair: a detail for a developer, which
    /// [`Display` never prints](Error#what-a-user-may-see).
    pub fn with_context(mut self, key: &'static str, value: impl fmt::Display) -> Self {
        self.context.push((key, value.to_string()));
        self
    }

    /// Attach a source error: an `actionable_error::Error`, any other error type or an error that
    /// is already boxed, as in [Error Chaining](Error#error-chaining).
    ///
    /// A text is accepted too, but give the error itself when there is one: only that can be asked
    /// which error it was.
    pub fn with_source(
        mut self,
        source: impl Into<Box<dyn std::error::Error + Send + Sync>>,
    ) -> Self {
        self.source = Some(source.into());
        self
    }

    /// Say how long to wait before a retry, which makes the error temporary whatever its status was:
    /// the author who gives a delay says the error is worth retrying.
    ///
    /// Code that adds a delay to an error it did not make asks [`Error::is_temporary`] first.
    ///
    /// An error of any kind may carry one: a rate limit, a maintenance window, or a read model that
    /// is behind its write, with an estimate of when it catches up.
    ///
    /// ```
    /// # use actionable_error::Error;
    /// use std::time::Duration;
    ///
    /// let limited = Error::rate_limited("quota exceeded, retry after 30 seconds")
    ///     .with_retry_after(Duration::from_secs(30));
    /// let maintenance = Error::busy("maintenance for the next 15 minutes")
    ///     .with_retry_after(Duration::from_secs(15 * 60));
    /// let behind = Error::not_found("the order is not ready yet")
    ///     .with_retry_after(Duration::from_millis(200));
    ///
    /// assert_eq!(limited.retry_after(), Some(Duration::from_secs(30)));
    /// assert_eq!(maintenance.retry_after(), Some(Duration::from_secs(15 * 60)));
    /// assert_eq!(behind.retry_after(), Some(Duration::from_millis(200)));
    /// assert!(behind.is_temporary());
    /// ```
    pub fn with_retry_after(mut self, delay: Duration) -> Self {
        self.status = ErrorStatus::Temporary {
            retry_after: Some(delay),
        };
        self
    }

    /// Record how many attempts were made so far, the failed one included: for the code that
    /// retries, to decide whether to wait longer or to stop.
    ///
    /// A new error starts with no attempts and no [last wait](Error::with_last_wait), so the code
    /// that retries gives them to each new error. This crate counts nothing and waits for nothing,
    /// and the status of the error does not change.
    ///
    /// ```
    /// use actionable_error::{Error, Result};
    /// use std::time::Duration;
    ///
    /// // The policy is this code's own: three attempts, and each wait twice the last one.
    /// fn next_wait(error: Error) -> Result<Duration> {
    ///     if error.attempts().unwrap_or_default() >= 3 {
    ///         return Err(error.mark_retry_exhausted());
    ///     }
    ///     Ok(match error.last_wait() {
    ///         None => Duration::from_millis(200),
    ///         Some(last_wait) => last_wait.saturating_mul(2),
    ///     })
    /// }
    ///
    /// let down = || Error::unavailable("orders are unavailable");
    ///
    /// let first = next_wait(down().with_attempts(1)).unwrap();
    /// assert_eq!(first, Duration::from_millis(200));
    ///
    /// let second = next_wait(down().with_attempts(2).with_last_wait(first)).unwrap();
    /// assert_eq!(second, Duration::from_millis(400));
    ///
    /// let gave_up = next_wait(down().with_attempts(3).with_last_wait(second)).unwrap_err();
    /// assert!(gave_up.is_retry_exhausted());
    /// ```
    pub fn with_attempts(mut self, attempts: u32) -> Self {
        self.retries.get_or_insert_default().attempts = Some(attempts);
        self
    }

    /// Record how long the caller waited before the last attempt, from which the code that retries
    /// can work out a longer wait, as in [`Error::with_attempts`].
    ///
    /// A new error starts with none, so the code that retries gives it to each new error. The
    /// status of the error does not change.
    pub fn with_last_wait(mut self, last_wait: Duration) -> Self {
        self.retries.get_or_insert_default().last_wait = Some(last_wait);
        self
    }

    /// Mark a temporary error as retry exhausted: for the code that retried it and stopped.
    ///
    /// An error that is permanent, or already retry exhausted, is returned unchanged. This crate
    /// retries nothing itself, and nothing else gives this status. The delay given with
    /// [`Error::with_retry_after`] is dropped; the attempts and the last wait are kept.
    ///
    /// ```
    /// # use actionable_error::Error;
    /// let down = Error::unavailable("payment service down");
    /// // retried, and it still fails
    /// let gave_up = down.mark_retry_exhausted();
    ///
    /// assert!(gave_up.is_retry_exhausted());
    /// ```
    pub fn mark_retry_exhausted(mut self) -> Self {
        if self.is_temporary() {
            self.status = ErrorStatus::RetryExhausted;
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
        matches!(self.status, ErrorStatus::Temporary { .. })
    }

    /// Check if this error is permanent (don't retry).
    pub fn is_permanent(&self) -> bool {
        self.status == ErrorStatus::Permanent
    }

    /// Check if this error is retry exhausted (was retried, and the code that retried stopped).
    pub fn is_retry_exhausted(&self) -> bool {
        self.status == ErrorStatus::RetryExhausted
    }

    /// Get how long to wait before a retry, when the author of the error said: any temporary
    /// error may carry it, with [`Error::with_retry_after`], and no other error does.
    pub fn retry_after(&self) -> Option<Duration> {
        match self.status {
            ErrorStatus::Temporary { retry_after } => retry_after,
            ErrorStatus::Permanent | ErrorStatus::RetryExhausted => None,
        }
    }

    /// Get how many attempts were made so far, when the code that retries said.
    pub fn attempts(&self) -> Option<u32> {
        self.retries.as_ref()?.attempts
    }

    /// Get how long the caller waited before the last attempt, when the code that retries said.
    pub fn last_wait(&self) -> Option<Duration> {
        self.retries.as_ref()?.last_wait
    }

    /// Get the message, which `Display` hides for an internal error: it is
    /// [not for a user](Error#what-a-user-may-see).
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
    /// Call the constructor in a closure, as in
    /// `map_err(|e| Error::unavailable("orders are unavailable").with_source(e))`: passed by name,
    /// `map_err(Error::unavailable)`, it gives a location inside the standard library.
    pub fn location(&self) -> &'static Location<'static> {
        self.location
    }
}

/// What `Display` prints for an internal error in place of its message.
pub(crate) const TEXT_OF_AN_INTERNAL_ERROR: &str = "Internal server error";

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.kind == ErrorKind::Internal {
            write!(f, "{TEXT_OF_AN_INTERNAL_ERROR}")
        } else {
            write!(f, "{}", self.message)
        }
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
    fn an_error_with_no_operation_set_has_none_and_debug_prints_no_operation() {
        let err = Error::not_found("user not found");

        assert_eq!(err.operation(), None);
        assert!(!format!("{:?}", err).contains("Operation:"));
    }

    #[test]
    fn an_error_is_small_enough_that_clippy_warns_no_caller_of_a_large_err_variant() {
        const RESULT_LARGE_ERR_THRESHOLD: usize = 128;

        assert!(std::mem::size_of::<Error>() < RESULT_LARGE_ERR_THRESHOLD);
    }

    #[test]
    fn a_message_may_be_any_text() {
        let string = format!("user {} not found", 123);
        let borrowed: &str = &string;
        let other = Error::not_found(borrowed);

        let kind = ErrorKind::Internal;
        let made = [
            Error::new(kind, borrowed),
            Error::permanent(kind, &string),
            Error::temporary(kind, other.message()),
            Error::new(kind, string),
        ];

        for err in made {
            assert_eq!(err.message(), "user 123 not found");
        }
    }

    #[test]
    fn a_string_given_as_the_message_is_not_copied() {
        let message = String::from("user not found");
        let text = message.as_ptr();

        assert_eq!(Error::not_found(message).message().as_ptr(), text);
    }

    #[test]
    fn test_temporary_error() {
        let err = Error::unavailable("database connection failed");

        assert_eq!(err.kind(), ErrorKind::Unavailable);
        assert!(err.is_temporary());
        assert!(!err.is_permanent());
    }

    #[test]
    fn the_constructor_named_for_a_kind_gives_that_kind_and_its_default_status() {
        use ErrorKind::*;
        use ErrorStatus::Permanent;

        let temporary = ErrorStatus::Temporary { retry_after: None };
        let string = String::from("m");
        let borrowed: &str = &string;
        let every_kind = [
            (Error::not_found(borrowed), NotFound, Permanent),
            (Error::invalid_input(borrowed), InvalidInput, Permanent),
            (Error::conflict(borrowed), Conflict, temporary),
            (Error::unavailable(borrowed), Unavailable, temporary),
            (Error::internal(borrowed), Internal, Permanent),
            (
                Error::business_rule_violation(borrowed),
                BusinessRuleViolation,
                Permanent,
            ),
            (Error::unauthorized(borrowed), Unauthorized, Permanent),
            (Error::forbidden(borrowed), Forbidden, Permanent),
            (Error::rate_limited(borrowed), RateLimited, temporary),
            (Error::busy(borrowed), Busy, temporary),
        ];

        for (err, kind, default_status) in every_kind {
            assert_eq!(err.message(), "m");
            assert_eq!(kind.default_status(), default_status);
            assert_eq!(err.kind(), kind);
            assert_eq!(err.status(), default_status);
            assert_eq!(Error::new(kind, "m").status(), default_status);
        }
    }

    #[test]
    fn the_author_of_an_error_may_give_a_status_that_is_not_the_default_of_its_kind() {
        let behind = Error::temporary(ErrorKind::NotFound, "not in the read model yet");
        let taken = Error::permanent(ErrorKind::Conflict, "the name is already taken");

        assert_eq!(
            behind.status(),
            ErrorStatus::Temporary { retry_after: None }
        );
        assert_eq!(taken.status(), ErrorStatus::Permanent);
    }

    #[test]
    fn a_temporary_error_marked_retry_exhausted_is_retry_exhausted() {
        let err = Error::unavailable("payment service down").mark_retry_exhausted();

        assert_eq!(err.status(), ErrorStatus::RetryExhausted);
        assert!(err.is_retry_exhausted());
        assert!(!err.is_temporary());
    }

    #[test]
    fn a_permanent_error_marked_retry_exhausted_stays_permanent() {
        let err = Error::not_found("user not found").mark_retry_exhausted();

        assert_eq!(err.status(), ErrorStatus::Permanent);
        assert!(!err.is_retry_exhausted());
    }

    #[test]
    fn a_retry_exhausted_error_marked_again_stays_retry_exhausted() {
        let err = Error::unavailable("payment service down")
            .mark_retry_exhausted()
            .mark_retry_exhausted();

        assert_eq!(err.status(), ErrorStatus::RetryExhausted);
    }

    #[test]
    fn mark_retry_exhausted_keeps_everything_but_the_status_and_the_delay_before_a_retry() {
        let temporary = Error::unavailable("payment service down")
            .with_operation("charge")
            .with_context("order", 42)
            .with_source(Error::internal("connection refused"));
        let location = temporary.location();

        let marked = temporary.mark_retry_exhausted();

        assert_eq!(marked.kind(), ErrorKind::Unavailable);
        assert_eq!(marked.message(), "payment service down");
        assert_eq!(marked.operation(), Some("charge"));
        assert_eq!(marked.context(), [("order", "42".to_string())]);
        assert!(format!("{:?}", marked.source()).contains("connection refused"));
        assert_eq!(marked.location(), location);
    }

    #[test]
    fn an_error_carries_no_delay_before_a_retry_by_default() {
        let made = [
            Error::new(ErrorKind::RateLimited, "m"),
            Error::temporary(ErrorKind::NotFound, "m"),
            Error::rate_limited("m"),
            Error::busy("m"),
            Error::unavailable("m"),
        ];

        for err in made {
            assert_eq!(err.retry_after(), None);
        }
    }

    #[test]
    fn a_temporary_error_of_any_kind_keeps_the_delay_before_a_retry() {
        let delay = Duration::from_secs(30);
        let temporary = [
            Error::rate_limited("m"),
            Error::busy("m"),
            Error::unavailable("m"),
            Error::temporary(ErrorKind::NotFound, "m"),
        ];

        for err in temporary {
            let err = err.with_retry_after(delay);

            assert_eq!(err.retry_after(), Some(delay));
            assert!(err.is_temporary());
        }
    }

    #[test]
    fn a_permanent_error_given_a_delay_before_a_retry_becomes_temporary_and_keeps_it() {
        let delay = Duration::from_millis(200);
        let err = Error::not_found("not in the read model yet").with_retry_after(delay);

        assert!(err.is_temporary());
        assert_eq!(err.retry_after(), Some(delay));
    }

    #[test]
    fn a_retry_exhausted_error_given_a_delay_before_a_retry_becomes_temporary_and_keeps_it() {
        let delay = Duration::from_secs(30);
        let err = Error::unavailable("payment service down")
            .mark_retry_exhausted()
            .with_retry_after(delay);

        assert!(err.is_temporary());
        assert_eq!(err.retry_after(), Some(delay));
    }

    #[test]
    fn mark_retry_exhausted_drops_the_delay_before_a_retry() {
        let err = Error::rate_limited("quota exceeded")
            .with_retry_after(Duration::from_secs(30))
            .mark_retry_exhausted();

        assert!(err.is_retry_exhausted());
        assert_eq!(err.retry_after(), None);
    }

    #[test]
    fn an_error_has_no_attempts_and_no_last_wait_by_default() {
        let err = Error::unavailable("the database is down");

        assert!(err.retries.is_none());
        assert_eq!(err.attempts(), None);
        assert_eq!(err.last_wait(), None);
    }

    #[test]
    fn an_error_of_any_status_keeps_its_attempts_its_last_wait_and_its_status() {
        let last_wait = Duration::from_millis(400);
        let every_status = [
            Error::not_found("m"),
            Error::unavailable("m"),
            Error::unavailable("m").with_retry_after(Duration::from_secs(30)),
            Error::unavailable("m").mark_retry_exhausted(),
        ];

        for err in every_status {
            let status = err.status();
            let err = err.with_attempts(3).with_last_wait(last_wait);

            assert_eq!(err.attempts(), Some(3));
            assert_eq!(err.last_wait(), Some(last_wait));
            assert_eq!(err.status(), status);
        }
    }

    #[test]
    fn mark_retry_exhausted_keeps_the_attempts_and_the_last_wait() {
        let last_wait = Duration::from_millis(400);
        let err = Error::unavailable("the database is down")
            .with_attempts(3)
            .with_last_wait(last_wait)
            .mark_retry_exhausted();

        assert!(err.is_retry_exhausted());
        assert_eq!(err.attempts(), Some(3));
        assert_eq!(err.last_wait(), Some(last_wait));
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

        let err = Error::internal("Failed to store event").with_source(boxed);

        assert_eq!(
            err.source().map(ToString::to_string).as_deref(),
            Some("disk full")
        );
    }

    #[test]
    fn a_text_can_be_a_source_and_debug_prints_it_as_the_cause() {
        let string = String::from("disk full");
        let borrowed: &str = &string;

        let made = [
            Error::internal("Failed to store event").with_source(borrowed),
            Error::internal("Failed to store event").with_source(string),
        ];

        for err in made {
            assert_eq!(
                err.source().map(ToString::to_string).as_deref(),
                Some("disk full")
            );
            assert!(format!("{err:?}").contains("\n  Caused by: disk full\n"));
        }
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
    fn display_hides_the_message_of_an_internal_error_and_debug_prints_every_detail() {
        let err = Error::internal("database connection pool exhausted")
            .with_operation("acquire_connection")
            .with_context("pool", "primary");

        assert_eq!(format!("{}", err), "Internal server error");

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
    fn a_busy_error_is_temporary_and_carries_its_reason() {
        let err = Error::busy("maintenance in progress");

        assert_eq!(err.kind(), ErrorKind::Busy);
        assert!(err.is_temporary());
        assert_eq!(format!("{}", err), "maintenance in progress");
    }

    #[test]
    fn a_busy_kind_displays_plainly_and_debugs_with_its_emoji() {
        assert_eq!(format!("{}", ErrorKind::Busy), "Busy");
        assert_eq!(format!("{:?}", ErrorKind::Busy), "⏳ Busy");
    }

    #[test]
    fn test_error_status_display_no_emoji() {
        assert_eq!(format!("{}", ErrorStatus::Permanent), "Permanent");
        for retry_after in [None, Some(Duration::from_secs(30))] {
            assert_eq!(
                format!("{}", ErrorStatus::Temporary { retry_after }),
                "Temporary"
            );
        }
        assert_eq!(
            format!("{}", ErrorStatus::RetryExhausted),
            "Retry Exhausted"
        );
    }
}
