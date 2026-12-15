use std::fmt;

use actionable_error::Error;

#[derive(Debug)]
enum AppError {
    Transparent(Error),
    InAMessage(Error),
}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AppError::Transparent(error) => fmt::Display::fmt(error, f),
            AppError::InAMessage(error) => write!(f, "the order failed: {error}"),
        }
    }
}

#[test]
fn a_wrapper_that_displays_our_internal_error_hides_its_message() {
    let ours = || Error::internal("table orders is locked");

    assert_eq!(
        AppError::Transparent(ours()).to_string(),
        "Internal server error"
    );
    assert_eq!(
        AppError::InAMessage(ours()).to_string(),
        "the order failed: Internal server error"
    );
}
