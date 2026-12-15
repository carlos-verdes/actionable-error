use std::thread;

use actionable_error::Error;

fn can_be_sent_to_and_shared_between_threads<T: Send + Sync + 'static>() {}

#[test]
fn an_error_can_be_sent_to_and_shared_between_threads() {
    can_be_sent_to_and_shared_between_threads::<Error>();
}

#[test]
fn an_error_made_on_one_thread_reads_the_same_on_another() {
    let line = line!() + 1;
    let made = thread::spawn(|| Error::not_found("user not found").with_context("user_id", 42));
    let error = made.join().unwrap();

    assert_eq!(error.message(), "user not found");
    assert_eq!(error.context(), [("user_id", "42".to_string())]);
    assert_eq!(error.location().file(), file!());
    assert_eq!(error.location().line(), line);
}
