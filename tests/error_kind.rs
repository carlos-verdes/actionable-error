use actionable_error::{Error, ErrorKind};

fn what_the_caller_does(kind: ErrorKind) -> &'static str {
    match kind {
        ErrorKind::Conflict | ErrorKind::Unavailable | ErrorKind::RateLimited | ErrorKind::Busy => {
            "retry"
        }
        ErrorKind::NotFound
        | ErrorKind::InvalidInput
        | ErrorKind::BusinessRuleViolation
        | ErrorKind::Unauthorized
        | ErrorKind::Forbidden => "change the request",
        _ => "investigate",
    }
}

#[test]
fn a_match_on_the_kind_outside_the_crate_has_a_wildcard_arm() {
    assert_eq!(what_the_caller_does(Error::busy("m").kind()), "retry");
    assert_eq!(
        what_the_caller_does(Error::not_found("m").kind()),
        "change the request"
    );
    assert_eq!(
        what_the_caller_does(Error::internal("m").kind()),
        "investigate"
    );
}
