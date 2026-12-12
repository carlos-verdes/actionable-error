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
    let source = || Error::internal("source");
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
        (line!(), Error::wrap(kind, status, "m", source())),
        (line!(), Error::wrap_permanent(kind, "m", source())),
        (line!(), Error::wrap_temporary(kind, "m", source())),
        (line!(), Error::wrap_internal("m", source())),
        (line!(), Error::wrap_unavailable("m", source())),
        (line!(), Error::wrap_conflict("m", source())),
    ];

    for (line, error) in made {
        assert_eq!(error.location().file(), file!());
        assert_eq!(error.location().line(), line);
    }
}
