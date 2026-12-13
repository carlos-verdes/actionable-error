use actionable_error::{Error, ErrorKind, ErrorStatus};

#[test]
fn location_gives_the_file_and_line_of_the_caller() {
    let line = line!() + 1;
    let error = Error::not_found("user not found");

    assert_eq!(error.location().file(), file!());
    assert_eq!(error.location().line(), line);
}

#[test]
fn debug_prints_the_location_as_file_line_column() {
    let line = line!() + 1;
    let error = Error::not_found("user not found");

    let column = error.location().column();
    let location = format!("  Location: {}:{line}:{column}\n", file!());
    assert!(format!("{error:?}").contains(&location));
}

#[test]
fn every_constructor_keeps_the_line_of_its_caller() {
    let (kind, status) = (ErrorKind::Internal, ErrorStatus::Permanent);
    let made = [
        (line!(), Error::new(kind, status, "m")),
        (line!(), Error::permanent(kind, "m")),
        (line!(), Error::temporary(kind, "m")),
        (line!(), Error::not_found("m")),
        (line!(), Error::invalid_input("m")),
        (line!(), Error::conflict("m")),
        (line!(), Error::unavailable("m")),
        (line!(), Error::internal("m")),
        (line!(), Error::business_rule_violation("m")),
        (line!(), Error::busy("m")),
        (line!(), Error::unauthorized("m")),
        (line!(), Error::forbidden("m")),
        (line!(), Error::rate_limited("m")),
    ];

    for (line, error) in made {
        assert_eq!(error.location().file(), file!());
        assert_eq!(error.location().line(), line);
    }
}

#[test]
fn an_error_with_a_source_keeps_the_line_where_it_was_made() {
    let source = Error::not_found("user not found");
    let line = line!() + 1;
    let error = Error::internal("profile not loaded").with_source(source);

    assert_eq!(error.location().file(), file!());
    assert_eq!(error.location().line(), line);
}
