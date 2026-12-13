use actionable_error::Error;

#[test]
fn the_source_of_std_error_walks_to_the_root_cause() {
    let error = Error::internal("top")
        .with_source(Error::unavailable("middle").with_source(Error::not_found("root")));

    let causes: Vec<String> =
        std::iter::successors(std::error::Error::source(&error), |cause| cause.source())
            .map(ToString::to_string)
            .collect();

    assert_eq!(causes, ["middle", "root"]);
}
